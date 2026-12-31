# ACE Tool
#
# Copyright 2026 Carnegie Mellon University.
#
# NO WARRANTY. THIS CARNEGIE MELLON UNIVERSITY AND SOFTWARE ENGINEERING INSTITUTE MATERIAL IS
# FURNISHED ON AN "AS-IS" BASIS. CARNEGIE MELLON UNIVERSITY MAKES NO WARRANTIES OF ANY KIND, EITHER
# EXPRESSED OR IMPLIED, AS TO ANY MATTER INCLUDING, BUT NOT LIMITED TO, WARRANTY OF FITNESS FOR
# PURPOSE OR MERCHANTABILITY, EXCLUSIVITY, OR RESULTS OBTAINED FROM USE OF THE MATERIAL. CARNEGIE
# MELLON UNIVERSITY DOES NOT MAKE ANY WARRANTY OF ANY KIND WITH RESPECT TO FREEDOM FROM PATENT,
# TRADEMARK, OR COPYRIGHT INFRINGEMENT.
#
# Licensed under a MIT (SEI)-style license, please see license.txt or contact permission@sei.cmu.edu
# for full terms.
#
# [DISTRIBUTION STATEMENT A] This material has been approved for public release and unlimited
# distribution.  Please see Copyright notice for non-US Government use and distribution.
#
# This Software includes and/or makes use of Third-Party Software each subject to its own license.
#
# DM26-0670



# The workspace's vendored crates, each a derivation of its own (docs/plans/build-what-changed/crate-derivations.md,
# "No crane"): a crate's build is given that crate alone, found by its name and version, so a change to the lock rebuilds
# only the crates it changes. A crate from a registry is fetched by the checksum the lock holds and unpacked; a crate
# from git is taken from its repository at the commit the lock pins, fetched by the hash it is given here, with the
# values it inherits from its own workspace written in. And the vendor directory Cargo reads when a build is recorded:
# every crate linked under its name and version, and Cargo's configuration naming it.
#
# What each crate is made of follows nixpkgs' importCargoLock (pkgs/build-support/rust/import-cargo-lock.nix, MIT),
# which keeps its crates to itself; the output for a crate is the same.
#
# `gitTrees` gives a git source's tree, by the source as the lock names it, in place of fetching it: a workspace that
# depends on a repository its builds cannot reach (Polar's own crates, from its SSH server, in a workspace built
# elsewhere) takes that repository's tree from where it already has it, as a flake input. The tree is the repository's
# at the commit the lock pins; nothing here checks that it is.
{ pkgs, lib, lockFile, gitOutputHashes, gitTrees ? { } }:
let
  lock = builtins.fromTOML (builtins.readFile lockFile);
  packages = lib.filter (p: p ? source) lock.package;
  registries."registry+https://github.com/rust-lang/crates.io-index" = "https://static.crates.io/crates";
  replaceWorkspaceValues = pkgs.writers.writePython3 "replace-workspace-values" {
    libraries = with pkgs.python3Packages; [ tomli tomli-w ];
    flakeIgnore = [ "E501" "W503" ];
  } (builtins.readFile (pkgs.path + "/pkgs/build-support/rust/replace-workspace-values.py"));

  # A git source: its repository, how the lock names its commit (rev, tag, or branch), and the commit.
  parseGit = source:
    let parts = builtins.match "git\\+([^?]+)(\\?(rev|tag|branch)=(.*))?#(.*)" source;
    in if parts == null then null else {
      url = builtins.head parts;
      type = builtins.elemAt parts 2;
      value = builtins.elemAt parts 3;
      sha = builtins.elemAt parts 4;
    };

  fromRegistry = p:
    let tarball = pkgs.fetchurl {
      name = "crate-${p.name}-${p.version}.tar.gz";
      url = "${registries.${p.source}}/${p.name}/${p.version}/download";
      sha256 = p.checksum or (throw "src/agents/vendor.nix: ${p.name} ${p.version} has no checksum in the lock");
    };
    in pkgs.runCommand "${p.name}-${p.version}" { } ''
      mkdir $out
      tar xf "${tarball}" -C $out --strip-components=1
      printf '{"files":{},"package":"${tarball.outputHash}"}' > "$out/.cargo-checksum.json"
    '';

  fromGit = p:
    let
      git = parseGit p.source;
      tree = gitTrees.${p.source} or (pkgs.fetchgit {
        inherit (git) url;
        rev = git.sha;
        sha256 = gitOutputHashes.${p.source}
          or (throw "src/agents/vendor.nix: no output hash for the git dependency ${p.source} (workspace.nix, gitOutputHashes)");
      });
      metadata = "${pkgs.cargo}/bin/cargo metadata --format-version 1 --no-deps --manifest-path";
      jq = "${pkgs.jq}/bin/jq";
    in pkgs.runCommand "${p.name}-${p.version}" { } ''
      tree=${tree}
      if [[ -f $tree/Cargo.toml ]]; then
        crateCargoTOML=$(${metadata} $tree/Cargo.toml | ${jq} -r '.packages[] | select(.name == "${p.name}") | .manifest_path')
      fi
      if [[ -z $crateCargoTOML ]]; then
        for manifest in $(find $tree -name "Cargo.toml"); do
          crateCargoTOML=$(${metadata} "$manifest" | ${jq} -r '.packages[] | select(.name == "${p.name}") | .manifest_path' || :)
          [[ -n $crateCargoTOML ]] && break
        done
        [[ -n $crateCargoTOML ]] || { echo "no crate ${p.name}-${p.version} in $tree" >&2; exit 1; }
      fi
      cp -prL "$(dirname $crateCargoTOML)" "$out"
      chmod u+w $out
      if grep -q workspace "$out/Cargo.toml"; then
        chmod u+w "$out/Cargo.toml"
        ${replaceWorkspaceValues} "$out/Cargo.toml" "$(${metadata} $crateCargoTOML | ${jq} -r .workspace_root)/Cargo.toml"
      fi
      printf '{"files":{},"package":null}' > "$out/.cargo-checksum.json"
      gitPartsValue=$(${pkgs.python3}/bin/python3 -c "import sys, urllib.parse; print(urllib.parse.unquote(sys.argv[1]))" ${lib.escapeShellArg (toString git.value)})
      cat > $out/.cargo-config <<CONFIG
      [source."${p.source}"]
      git = "${git.url}"
      ${lib.optionalString (git.type != null) "${git.type} = \"$gitPartsValue\""}
      replace-with = "vendored-sources"
      CONFIG
    '';

  crateOf = p:
    if registries ? ${p.source} then fromRegistry p
    else if parseGit p.source != null then fromGit p
    else throw "src/agents/vendor.nix: cannot vendor ${p.name} ${p.version} from ${p.source}";

  # Each vendored crate by its name and version, as Cargo names its directory in the vendor directory.
  crates = lib.listToAttrs (map (p: { name = "${p.name}-${p.version}"; value = crateOf p; }) packages);
  # A vendor directory of `chosen` crates, and Cargo's configuration naming it (`directory = "cargo-vendor-dir"`, relative
  # to where Cargo runs). It holds no lock: a build's is its workspace's own, pruned (narrow.nix, `writeIn`), and the whole
  # lock here would make every build again, the recorder's and so every plan's, on any change to it (2026-12-22).
  dirOf = name: chosen: pkgs.runCommand name { } ''
    mkdir -p $out/.cargo
    cat > $out/.cargo/config.toml <<CONFIG
    [source.crates-io]
    replace-with = "vendored-sources"

    [source.vendored-sources]
    directory = "cargo-vendor-dir"
    CONFIG
    declare -A seen
    ${lib.concatStrings (lib.mapAttrsToList (n: c: ''
      ln -s ${c} $out/${n}
      if [ -e ${c}/.cargo-config ]; then
        key=$(sed 's/\[source\."\(.*\)"\]/\1/; t; d' < ${c}/.cargo-config)
        if [[ -z ''${seen[$key]:-} ]]; then seen[$key]=1; cat ${c}/.cargo-config >> $out/.cargo/config.toml; fi
      fi
    '') chosen)}
  '';
in {
  inherit crates;
  # The whole lock's vendor directory.
  dir = dirOf "cargo-vendor-dir" crates;
  # The vendor directory of the crates a pruned lock (its text) names, and no other: what a narrowed workspace's
  # recording and build are given, so that evaluating one plan (the recorder's own, which every other plan waits on)
  # fetches nothing a crate outside its closure depends on. With the whole lock's, a new git dependency anywhere stopped
  # the gather step, which may build nothing it has not yet brought in (2026-12-01: neo4rs at a new commit).
  dirFor = lockText:
    let
      named = map (p: "${p.name}-${p.version}") ((builtins.fromTOML lockText).package or [ ]);
    in dirOf "cargo-vendor-dir" (lib.filterAttrs (n: _: lib.elem n named) crates);
}
