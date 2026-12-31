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


# The workspace as one crate's build sees it (docs/plans/build-what-changed.md): the crates it builds, the workspace
# crates they depend on, followed through their dependencies in turn, and nothing else. Read from the Cargo manifests and
# the lock when the flake is evaluated, so nothing is listed by hand and a new crate is found as the others are; and
# nothing is built to work it out.
#
# A build of some crates (`workspaceOf`) sees a workspace of only those crates: its source is their files and the root
# manifest; the root manifest's members, and the lock, narrowed to them, are written in at build time (the full lock is
# not among its inputs). So a change to a crate changes the builds of the crates that depend on it and no others, and a
# dependency added for one agent rebuilds that agent only.
#
# Which crates a build makes is read from its `cargoExtraArgs`: each `-p`/`--package`, and the package each `--bin`
# belongs to. `--locked` is dropped from a narrowed build: its lock is the workspace's, pruned here, and Cargo may drop
# what the pruning kept but the narrower workspace does not reach.
#
# `place` is where the workspace is in its repository (Polar's is src/agents), so what a crate's compile reads beyond the
# workspace is found where the repository has it (`readsOf`, `repoRoot`), and analysed where it was (build-plan.nix).
{ lib, root, extras ? [ ], place ? "src/agents" }:
let
  # The workspace's place, as path segments: "./src//agents/" is src/agents, and "" or "." the repository's root.
  placeParts = lib.filter (s: s != "" && s != ".") (lib.splitString "/" place);
  # A crate's sources as Cargo reads them: its manifests and lock, its Rust, and its TOML. The files crane's
  # commonCargoSources gave, so the sources of every crate are what they were.
  cargoSources = dir: lib.fileset.fileFilter
    (f: f.name == "Cargo.toml" || f.name == "Cargo.lock" || f.hasExt "rs" || f.hasExt "toml") dir;

  rootManifestText = builtins.readFile (root + "/Cargo.toml");
  rootManifest = builtins.fromTOML rootManifestText;
  members = rootManifest.workspace.members;
  workspaceDeps = rootManifest.workspace.dependencies or { };

  # A crate's manifest, by its directory: a declared member, or a path dependency inside the workspace, which Cargo
  # makes a member all the same.
  manifest = m: builtins.fromTOML (builtins.readFile (root + "/${m}/Cargo.toml"));
  manifests = lib.genAttrs members manifest;
  manifestOf = m: manifests.${m} or (manifest m);
  nameOf = m: (manifestOf m).package.name;
  memberNamed = lib.listToAttrs (map (m: { name = nameOf m; value = m; }) members);

  # "a/b/../c" -> "a/c": a path dependency, relative to its crate, as a member's path.
  normalize = p:
    lib.concatStringsSep "/" (lib.foldl'
      (acc: part: if part == "." || part == "" then acc else if part == ".." then lib.init acc else acc ++ [ part ])
      [ ]
      (lib.splitString "/" p));

  tablesOf = t:
    let kinds = x: [ (x.dependencies or { }) (x.dev-dependencies or { }) (x.build-dependencies or { }) ];
    in kinds t ++ lib.concatMap kinds (lib.attrValues (t.target or { }));

  # The member a dependency of `m` is, when it is one: by its path, or by the workspace's when it is inherited.
  memberOf = m: name: spec:
    if !builtins.isAttrs spec then null
    else if spec ? path then normalize "${m}/${spec.path}"
    else if spec.workspace or false then
      (let w = workspaceDeps.${name} or null; in if builtins.isAttrs w && w ? path then normalize w.path else null)
    else null;

  # What a program is built from: normal and build dependencies, never its tests' (dev-dependencies).
  buildTablesOf = t:
    let kinds = x: [ (x.dependencies or { }) (x.build-dependencies or { }) ];
    in kinds t ++ lib.concatMap kinds (lib.attrValues (t.target or { }));
  dependsOnIn = tables: m:
    lib.filter (d: d != null && builtins.pathExists (root + "/${d}/Cargo.toml"))
      (lib.concatMap (table: lib.mapAttrsToList (memberOf m) table) (tables (manifestOf m)));
  dependsOn = dependsOnIn tablesOf;

  closureIn = depends: start: map (x: x.key) (builtins.genericClosure {
    startSet = map (m: { key = m; }) start;
    operator = x: map (d: { key = d; }) (depends x.key);
  });
  # Every crate a build of `start` must load: what it is built from and what its tests use, since Cargo reads each path
  # dependency's manifest, of whatever kind.
  closureOf = closureIn dependsOn;
  # What a build of `start` compiles into a program.
  buildClosureOf = closureIn (dependsOnIn buildTablesOf);

  # The binaries a member makes: those its manifest names, src/main.rs as the package's own, and each of src/bin.
  binsOf = m:
    let
      t = manifests.${m};
      dir = root + "/${m}";
      binDir = dir + "/src/bin";
      own = lib.optional (builtins.pathExists (dir + "/src/main.rs")) t.package.name;
      found = lib.optionals (builtins.pathExists binDir) (lib.mapAttrsToList
        (n: kind: if kind == "directory" then n else lib.removeSuffix ".rs" n)
        (lib.filterAttrs (n: kind: kind == "directory" || lib.hasSuffix ".rs" n) (builtins.readDir binDir)));
    in map (b: b.name) (t.bin or [ ]) ++ own ++ found;
  memberOfBin = lib.listToAttrs (lib.concatMap (m: map (b: { name = b; value = m; }) (binsOf m)) members);

  # The members a build makes, from its `cargoExtraArgs`; none (it is left whole) for `--workspace` or no crate named.
  built = args:
    let
      words = lib.filter (w: w != "") (lib.splitString " " (args.cargoExtraArgs or ""));
      pick = acc: ws:
        if ws == [ ] then acc
        else
          let w = builtins.head ws; rest = builtins.tail ws; next = if rest == [ ] then null else builtins.head rest;
          in if w == "--workspace" then null
          else if (w == "-p" || w == "--package") && next != null then pick (acc ++ [ memberNamed.${next} ]) (builtins.tail rest)
          else if w == "--bin" && next != null then pick (acc ++ [ memberOfBin.${next} ]) (builtins.tail rest)
          else pick acc rest;
      picked = pick [ ] words;
    in if picked == null then [ ] else lib.unique picked;

  # The lock, pruned to what `crates` reach through it.
  lockText = builtins.readFile (root + "/Cargo.lock");
  lockParts = lib.splitString "\n[[package]]\n" lockText;
  lockHeader = builtins.head lockParts;
  packages = (builtins.fromTOML lockText).package;
  keyOf = p: "${p.name} ${p.version}";
  byName = lib.groupBy (p: p.name) packages;
  byKey = lib.listToAttrs (map (p: { name = keyOf p; value = p; }) packages);
  # A lock names a dependency "name", or "name version", or "name version (source)" where one name has several.
  depKey = s:
    let parts = lib.splitString " " s;
    in if builtins.length parts == 1 then keyOf (builtins.head byName.${s}) else "${builtins.elemAt parts 0} ${builtins.elemAt parts 1}";
  memberKey = m: keyOf (lib.findFirst (p: !(p ? source)) null byName.${nameOf m});
  reached = crates: lib.listToAttrs (map (x: { name = x.key; value = true; }) (builtins.genericClosure {
    startSet = map (m: { key = memberKey m; }) crates;
    operator = x: map (k: { key = k; }) (map depKey (byKey.${x.key}.dependencies or [ ]));
  }));
  # Each of the lock's blocks with its package's key, read once for every pruning of it.
  lockBlocks = map (block: { key = keyOf (builtins.fromTOML "[package]\n${block}").package; inherit block; })
    (builtins.tail lockParts);
  prunedLock = crates:
    let keep = reached crates;
    in lib.concatStringsSep "\n[[package]]\n" ([ lockHeader ]
      ++ map (b: b.block) (lib.filter (b: keep ? ${b.key}) lockBlocks));

  # The workspace dependencies `crates` name (`x.workspace = true`, in any of their dependency tables, a target's too).
  workspaceDepsNamed = crates:
    let
      tablesOf = t: [ (t.dependencies or { }) (t.dev-dependencies or { }) (t.build-dependencies or { }) ];
      tables = t: tablesOf t ++ lib.concatMap tablesOf (lib.attrValues (t.target or { }));
      named = m: lib.concatMap
        (table: lib.attrNames (lib.filterAttrs (_: v: builtins.isAttrs v && (v.workspace or false)) table))
        (tables (manifestOf m));
    in lib.listToAttrs (map (n: { name = n; value = true; }) (lib.concatMap named crates));

  # The root manifest narrowed to `crates`: its members to them, its workspace dependencies to those they name (and none
  # of that section's comments), and its patches to the crates their lock still holds from the patched source, since a
  # patch of a crate nothing narrowed reaches is one Cargo would go and fetch, from a pod with no way out. A patch puts a
  # git or path source in a registry crate's place, so the lock holds it from a source not the registry; a crate of the
  # same name held only from the registry (ring's getrandom 0.2 beside the patched 0.3) does not keep the patch. So what is recorded from it changes with
  # the root manifest only where `crates` read it (docs/plans/build-what-changed/crate-derivations.md, "a plan is a
  # derivation recorded from only what it depends on").
  narrowedManifest = crates:
    let
      held = lib.listToAttrs (map (k: { name = byKey.${k}.name; value = true; })
        (lib.filter (k: !(lib.hasPrefix "registry+" (byKey.${k}.source or ""))) (lib.attrNames (reached crates))));
      named = workspaceDepsNamed crates;
      keepLine = state: line:
        let
          header = builtins.match "^[[]([A-Za-z0-9_.-]+)[]].*" line;
          section = if header != null then builtins.head header else state.section;
          key = builtins.match "^([A-Za-z0-9_-]+) *=.*" line;
          unpatched = lib.hasPrefix "patch." section && header == null && key != null && !(held ? ${builtins.head key});
          unnamed = section == "workspace.dependencies" && header == null
            && (if key != null then !(named ? ${builtins.head key}) else true);
        in { inherit section; lines = state.lines ++ lib.optional (!(unpatched || unnamed)) line; };
      patched = lib.concatStringsSep "\n"
        (lib.foldl' keepLine { section = ""; lines = [ ]; } (lib.splitString "\n" rootManifestText)).lines;
      around = lib.splitString "members = [" patched;
      after = lib.splitString "]" (builtins.elemAt around 1);
    in assert lib.assertMsg (builtins.length around == 2) "src/agents/narrow.nix: the root manifest names `members = [` once";
    builtins.head around
    + "members = [\n${lib.concatMapStrings (m: "    \"${m}\",\n") (lib.filter (m: manifests ? ${m}) crates)}]"
    + lib.concatStringsSep "]" (builtins.tail after);

  # A narrowed workspace of `crates`: its source (their files and the root manifest), and its narrowed manifest and pruned
  # lock, written in at build time.
  workspaceOf = crates:
    let
      closure = lib.sort (a: b: a < b) (closureOf crates);
      lock = prunedLock closure;
      manifestFile = builtins.toFile "Cargo.toml" (narrowedManifest closure);
      lockFile = builtins.toFile "Cargo.lock" lock;
      src = lib.fileset.toSource {
        inherit root;
        # The root manifest is not among them: the narrowed one is written in (`writeIn`).
        fileset = lib.fileset.unions (map (m: cargoSources (root + "/${m}")) closure
          ++ lib.filter (e: lib.any (m: lib.hasPrefix (toString (root + "/${m}") + "/") (toString e)) closure) extras);
      };
      writeIn = ''
        rm -f Cargo.toml Cargo.lock
        cp ${manifestFile} Cargo.toml
        cp ${lockFile} Cargo.lock
        chmod u+w Cargo.toml Cargo.lock
      '';
    in { inherit closure src writeIn lock manifestFile; };

  # One crate's own files, so what is made from them changes when they do, and never with another crate of the workspace.
  crateSrc = m:
    let dir = toString (root + "/${m}");
    in lib.fileset.toSource {
      inherit root;
      fileset = lib.fileset.unions ([ (cargoSources (root + "/${m}")) ]
        ++ lib.filter (e: lib.hasPrefix (dir + "/") (toString e)) extras);
    };
  # A member's every file as the repository has it, not only what Cargo compiles (docs/plans/build-tests.md, part one): what
  # its tests are run among, their fixtures and their property tests' regression files with them. A member whose directory
  # holds another member's (polar-custody holds polar-custody/daemon) is given its own files alone.
  crateFiles = m:
    let
      dir = root + "/${m}";
      nested = lib.filter (o: lib.hasPrefix "${m}/" o) members;
    in lib.fileset.toSource {
      inherit root;
      fileset = lib.fileset.difference dir (lib.fileset.unions (map (o: root + "/${o}") nested));
    };
  # What a build's plan is recorded from (docs/plans/build-what-changed/crate-derivations.md, "Plans are kept"): the
  # crates compiled for the build machine (proc macros, crates with a build script, build dependencies, and what each of
  # them is built from), which recording compiles and runs and so needs as written; every other crate of the workspace
  # is a stand-in (build-plan.nix), which recording never reads.
  hasBuildScript = m: let b = (manifestOf m).package.build or null;
    in if builtins.isString b then true else if b == false then false else builtins.pathExists (root + "/${m}/build.rs");
  isProcMacro = m: (manifestOf m).lib.proc-macro or false;
  buildDepsOf = dependsOnIn (t: [ (t.build-dependencies or { }) ] ++ map (x: x.build-dependencies or { }) (lib.attrValues (t.target or { })));
  forTheMachine = crates:
    let closure = (workspaceOf crates).closure;
    in lib.unique (buildClosureOf (lib.filter (m: hasBuildScript m || isProcMacro m) closure ++ lib.concatMap buildDepsOf closure));
  # A crate as Cargo sees it without its code: its manifest, and the files its targets are found by, each named as it is
  # (src/lib.rs, src/main.rs, src/bin/, examples/, tests/, benches/, and the paths its manifest names).
  manifestFile = m: root + "/${m}/Cargo.toml";
  targetFiles = m:
    let
      t = manifestOf m;
      dir = root + "/${m}";
      exists = rel: builtins.pathExists (dir + "/${rel}");
      under = rel: if !exists rel then [ ] else lib.concatLists (lib.mapAttrsToList (n: kind:
        if kind == "directory" then lib.optional (exists "${rel}/${n}/main.rs") "${rel}/${n}/main.rs"
        else lib.optional (lib.hasSuffix ".rs" n) "${rel}/${n}") (builtins.readDir (dir + "/${rel}")));
      named = lib.filter builtins.isString (map (x: x.path or null)
        ([ (t.lib or { }) ] ++ t.bin or [ ] ++ t.example or [ ] ++ t.test or [ ] ++ t.bench or [ ]));
      # Its build script, which Cargo requires of a package that `links` a native library, even to read its metadata. A
      # crate with one is never a stand-in in a plan's recording (forTheMachine), only in the SBOMs' (build-plan.nix).
      script = let b = t.package.build or null; in if builtins.isString b then b else "build.rs";
    in lib.unique (lib.filter exists ([ "src/lib.rs" "src/main.rs" ] ++ named ++ lib.optional (hasBuildScript m) script)
      ++ lib.concatMap under [ "src/bin" "examples" "tests" "benches" ]);

  # A program's Cargo arguments as its plan is recorded with them: each package it makes named with `-p`, since a build
  # named only by `--bin` resolves features across every member of its workspace, crates its tests alone reach among
  # them (polar-test-graph's test containers, say), and its program is built with features none of its own crates asks
  # for (2026-11-27). Without `--locked`: its lock is the workspace's, pruned here, and Cargo may drop what the pruning
  # kept but the narrower workspace does not reach.
  narrow = args:
    let crates = built args;
    in if crates == [ ] then args else args // {
      cargoExtraArgs = lib.concatStringsSep " " (
        (if lib.any (w: w == "-p" || w == "--package") (lib.splitString " " (args.cargoExtraArgs or "")) then [ ]
         else map (m: "-p ${nameOf m}") crates)
        ++ lib.filter (w: w != "--locked") (lib.splitString " " (args.cargoExtraArgs or "")));
    };
  # What a crate's compile reads beyond its Rust sources, as its sources name it (analysis-per-plan.md): each literal
  # path in an `include_str!`, `include_bytes!`, `include!` or `#[path]`, resolved from the file that names it, and the
  # same of every Rust file reached so; a fixture a test includes, the lock a crate embeds, another crate's test support.
  # Computed from the sources, so nothing is listed by hand; a path that does not exist is left out, and the compile
  # that reads it says so. Paths may lead out of the workspace (the repository's seeds and flake lock).
  repoRoot = if placeParts == [ ] then root else root + "/${lib.concatMapStringsSep "/" (_: "..") placeParts}";
  namedBy = file:
    let
      text = builtins.readFile file;
      grab = re: lib.concatMap (x: if builtins.isList x then [ (lib.last x) ] else [ ]) (builtins.split re text);
      rels = grab ''(include_str|include_bytes|include)![(][[:space:]]*"([^"]+)"''
        ++ grab ''#[[]path[[:space:]]*=[[:space:]]*"([^"]+)"[]]'';
    in lib.filter builtins.pathExists (map (r: dirOf file + "/${r}") (lib.filter (r: !(lib.hasPrefix "/" r)) rels));
  # Each member's, read once for every plan that analyses it; anything else as it is asked for.
  readsOf = m: readsOfMember.${m} or (readsFrom m);
  readsOfMember = lib.genAttrs members readsFrom;
  readsFrom = m:
    let
      sources = lib.filter (f: lib.hasSuffix ".rs" (toString f)) (lib.filesystem.listFilesRecursive (root + "/${m}"));
      reached = builtins.genericClosure {
        startSet = map (f: { key = toString f; path = f; }) sources;
        operator = x: map (f: { key = toString f; path = f; })
          (if lib.hasSuffix ".rs" x.key then namedBy x.path else [ ]);
      };
      inSources = lib.listToAttrs (map (f: { name = toString f; value = true; }) sources);
    in map (x: x.path) (lib.filter (x: !(inSources ? ${x.key})) reached);

  # What analysing member `m` reads (docs/plans/build-what-changed.md): the sources of its closure, as its narrowed build
  # sees them, the lock pruned to that closure, and the lint configuration that reaches it (the workspace's clippy.toml
  # and each of its crates' own, and the restriction lints). A key that changes when any of those does and only then: a build analyses the crates
  # whose key a successful build of its branch did not already analyse.
  analysisKey = m:
    let
      closure = lib.sort (a: b: a < b) (closureOf [ m ]);
      w = workspaceOf [ m ];
      lints = lib.filter builtins.pathExists ([ (root + "/clippy.toml") (root + "/restriction-lints.txt") ]
        ++ map (c: root + "/${c}/clippy.toml") closure);
    in builtins.hashString "sha256"
      "${w.src}\n${builtins.hashString "sha256" (prunedLock closure)}\n${lib.concatMapStrings (f: builtins.hashFile "sha256" f + "\n") lints}";

  # Every member's key, by its package's name.
  analysisKeys = lib.listToAttrs (map (m: { name = nameOf m; value = analysisKey m; }) members);
in
{
  inherit narrow built closureOf analysisKeys workspaceOf crateSrc crateFiles forTheMachine manifestFile manifestOf targetFiles nameOf cargoSources members;
  inherit readsOf repoRoot;
  place = lib.concatStringsSep "/" placeParts;
}
