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



# Builds planned by Cargo and run one action per crate (docs/plans/build-what-changed/crate-derivations.md): the
# environment recording and every action share, the recording of a program's build (`record`), and the plan made into
# derivations (`fromPlan`).
#
# A build does not depend on the directory it runs in: Polar's build pods run Nix without its sandbox, so a build's
# directory is its own. A plan holds the root it was recorded at; each action puts its own directory in that root's
# place, an edit of paths alone; and Cargo's trim-paths has rustc write paths relative to the sources and the vendored
# crates, so what is built is the same wherever it was.
args@{ pkgs, lib, toolchain, recorder, vendor, narrowing, settings, tools, debugSplit, inputs ? [ ], lintConfig ? null, restrictionLints ? [ ], dependenciesByFeature ? [ ], shareWith ? [ ], testTools ? [ ] }:
let
  # What every recording and every action is given: the build's settings (its target, flags, compilers, the platform
  # version), paths trimmed, no build's own output path in what it links or in the C compiler's seed.
  environment = settings // {
    CARGO_PROFILE_RELEASE_TRIM_PATHS = "all";
    NIX_NO_SELF_RPATH = true;
    NIX_OUTPATH_USED_AS_RANDOM_SEED = "polar-build-plan";
  };
  nativeBuildInputs = tools ++ [ toolchain ];
  # The libraries the build links against (the GPU programs' system OpenSSL, say); none for the build's own settings.
  buildInputs = inputs;
  # C compiled by a build script is the same wherever it is built too: each C compiler the build is given (each wrapper
  # reads its flags under its own name) maps the build's root to `.`, as trim-paths has rustc do. GCC leaves the map out
  # of the switches it records, so it leaves no path behind either.
  mapC = let salts = lib.unique (map (c: c.suffixSalt) (lib.filter (c: c ? suffixSalt) (tools ++ [ pkgs.stdenv.cc ])));
    in lib.concatMapStrings (salt: ''
      export NIX_CFLAGS_COMPILE_${salt}="''${NIX_CFLAGS_COMPILE_${salt}:-} -ffile-prefix-map=$ROOT=."
    '') salts;
  vendorDir = "cargo-vendor-dir";
  # Where a crate is analysed, and its tests compiled and run: the workspace at its place in its repository, so a file its
  # compile reads beyond the workspace is where the repository has it (narrow.nix, `readsOf`).
  repoRoot = "$NIX_BUILD_TOP/${lib.concatStringsSep "/" ([ "repo" ] ++ lib.optional (narrowing.place != "") narrowing.place)}";
  # What every run of a test binary is made from but its name and script (docs/plans/build-tests.md, part one): the fixed
  # set of tools tests run (`testTools`), and nothing of the compile's environment, made once as each action's shape is.
  runShape = (pkgs.stdenvNoCC.mkDerivation {
    name = "test-run";
    nativeBuildInputs = testTools;
    dontUnpack = true; dontConfigure = true; dontFixup = true;
    buildPhase = "";
    installPhase = "true";
  }).drvAttrs;
  # How long one run of a test binary may take, in seconds (`$bound`), past which it is stopped and every test it had not
  # finished is named unfinished (docs/plans/build-tests.md, "Bounds from the machine"): 2,400 thread-seconds, shared by
  # the threads the run is given ($threads, the cores the build's store gives it), counted up to four. The work is about
  # four times the most one run was measured to do: credentials-agent-consumer's library tests, 156 s on four threads
  # (624 thread-seconds) in a cold build on the development cluster (2026-12-20, build-tests.claude.md, T2 and T7). Given
  # fewer threads a run is given longer, as a small build pod runs it more slowly; given more than four it is bounded as
  # with four (600 s), since its slowest tests are no quicker for them.
  runBound = ''
    counted=$threads
    [ "$counted" -le 4 ] || counted=4
    bound=$(( 2400 / counted ))
  '';

  # What a plan is recorded from: the narrowed workspace with the crates compiled for the build machine as written, and
  # every other crate a stand-in, its manifest as it is and an empty file for each of its targets, so that Cargo plans
  # it as it would and nothing of its code reaches the plan's inputs.
  plannedFrom = crates: { real ? narrowing.forTheMachine crates }:
    let
      w = narrowing.workspaceOf crates;
    # Named `source`, as the whole workspace's source is, so a recording runs where a build would. Its root manifest is
    # the narrowed one, never the whole: a plan changes with what its crates read, not with the rest of the workspace.
    in pkgs.runCommand "source" { } (''
      mkdir -p $out
      cp ${w.manifestFile} $out/Cargo.toml
    '' + lib.concatMapStrings (m: if lib.elem m real then ''
      mkdir -p $out/${m}
      cp -r ${narrowing.crateSrc m}/${m}/. $out/${m}/
    '' else ''
      mkdir -p $out/${m}
      cp ${narrowing.manifestFile m} $out/${m}/Cargo.toml
      ${lib.concatMapStrings (f: "mkdir -p $(dirname $out/${m}/${f}); touch $out/${m}/${f}\n") (narrowing.targetFiles m)}
    '') w.closure);

  # The crates `crates` (workspace members) and their workspace, with the vendored crates where Cargo reads them; for a
  # recording, what its plan is recorded from.
  # `standIns`: every crate a stand-in, none compiled for the build machine as written (what an SBOM is made from).
  workspace = crates: { forPlan ? false, standIns ? false }:
    let
      w = narrowing.workspaceOf crates;
      # The vendored crates of the narrowed workspace's own pruned lock, and no others (vendor.nix, dirFor).
      vendored = vendor.dirFor w.lock;
    in {
      src = if standIns then plannedFrom crates { real = [ ]; }
        else if forPlan then plannedFrom crates { }
        else w.src;
      postPatch = w.writeIn;
      configurePhase = ''
        runHook preConfigure
        mkdir -p .cargo ${vendorDir}
        cp -a ${vendored}/. ${vendorDir}/
        cp ${vendored}/.cargo/config.toml .cargo/config.toml
        export HOME=$TMPDIR CARGO_HOME=$TMPDIR/cargo-home
        ROOT=$PWD
        ${mapC}
        runHook postConfigure
      '';
    };

  # A program's build, with the arguments its package gives Cargo (its packages, binaries, and features).
  # Cargo's command, `build` for a program and `check` for what analysis checks (analysis-per-plan.md).
  cargoRun = command: cargoArgs: "cargo ${command} -Ztrim-paths --release --offline ${cargoArgs}";
  cargoBuild = cargoRun "build";

  # What a plain Cargo build makes, in the same environment: what a plan's build must equal.
  plain = { name, crates, cargoArgs }: pkgs.stdenv.mkDerivation (environment // workspace crates { } // {
    name = "${name}-cargo";
    inherit nativeBuildInputs buildInputs;
    buildPhase = cargoBuild cargoArgs;
    installPhase = ''
      mkdir -p $out
      find target/${settings.CARGO_BUILD_TARGET}/release -maxdepth 1 -type f -executable -exec cp {} $out/ \;
    '';
    dontFixup = true;
  });

  # The plan of a build with `cargoArgs`, recorded in the workspace of `crates`, with Cargo's own log of the build
  # (`cargo-build.json`, what the pipeline reads of which programs a build linked and which crates it compiled).
  # `extraEnv` is a program's own settings (its package's, beyond the build's), which its own crates are given.
  record = { name, crates, cargoArgs, forPlan ? true, extraEnv ? { }, command ? "build" }:
    pkgs.stdenv.mkDerivation (environment // extraEnv // workspace crates { inherit forPlan; } // {
      name = "${name}-plan";
      inherit buildInputs;
      nativeBuildInputs = nativeBuildInputs ++ [ recorder ];
      buildPhase = ''
        ${lib.getExe recorder} record --root "$PWD" --out "$TMPDIR/plan.json" --keep "$TMPDIR/recording" -- \
          ${cargoRun command cargoArgs} --message-format json-render-diagnostics > "$TMPDIR/cargo-build.json"
      '';
      installPhase = "mkdir -p $out; cp $TMPDIR/plan.json $TMPDIR/cargo-build.json $out/";
      dontFixup = true;
    });

  # Several plans of the same crates recorded in one derivation, one after another in one target directory, each to
  # $out/<name>/ as `record` writes it (docs/plans/build-what-changed/crate-derivations.md, "Record once per package"):
  # what the build machine compiles and what build scripts print are done once and reused by the commands after
  # (`cargo-nix-plans record --reuse`), and each plan is the one it would be recorded alone.
  recordAll = { name, crates, plans, forPlan ? true }:
    pkgs.stdenv.mkDerivation (environment // workspace crates { inherit forPlan; } // {
      name = "${name}-plans";
      inherit buildInputs;
      nativeBuildInputs = nativeBuildInputs ++ [ recorder ];
      buildPhase = lib.concatMapStrings (p: ''
        mkdir -p "$TMPDIR/out/${p.name}"
        ${lib.getExe recorder} record --root "$PWD" --out "$TMPDIR/out/${p.name}/plan.json" \
          --keep "$TMPDIR/recording-${p.name}" --reuse "$TMPDIR/reuse" -- \
          ${cargoRun p.command p.cargoArgs} --message-format json-render-diagnostics > "$TMPDIR/out/${p.name}/cargo-build.json"
      '') plans;
      installPhase = "cp -r $TMPDIR/out $out";
      dontFixup = true;
    });

  # Cargo's unit graph of the sources being built, which it gives without compiling and without running a build script:
  # what a plan is checked against. It reads no plan, so a build makes it before any plan is recorded
  # (docs/plans/nix-toolstack/build-pod.md, "The plan": the validation split).
  unitGraph = { name, crates, cargoArgs, command ? "build" }: pkgs.stdenv.mkDerivation (environment // workspace crates { } // {
    name = "${name}-unit-graph";
    inherit buildInputs nativeBuildInputs;
    buildPhase = "${cargoRun command cargoArgs} --unit-graph -Z unstable-options > $TMPDIR/unit-graph.json";
    installPhase = "mkdir -p $out; cp $TMPDIR/unit-graph.json $out/";
    dontFixup = true;
  });
  # The SBOMs of `crates` (workspace members, every member by default) and of every crate each depends on
  # (docs/plans/nix-toolstack/sboms-as-derivations.md): cargo-cyclonedx over the workspace as a plan is recorded from it,
  # every member a stand-in (its manifest, and an empty file for each of its targets) and the vendored crates where Cargo
  # reads them. What an SBOM says is Cargo's resolution, read from the manifests and the lock alone, so they are made
  # again only when those change or a target is added or taken away: each `<package>.cdx.json` in $out, as cargo-cyclonedx
  # names it beside the package's manifest. Its command, and the cargo-cyclonedx it runs, are in its derivation, so how
  # the SBOMs were made is on record with them. `real` gives the members' sources as written instead, to show the
  # stand-ins make the same SBOMs.
  sboms = { name ? "polar", crates ? narrowing.members, real ? false }:
    pkgs.stdenv.mkDerivation (workspace crates { standIns = !real; } // {
      name = "${name}-sboms";
      nativeBuildInputs = [ toolchain pkgs.cargo-cyclonedx ];
      buildPhase = "CARGO_NET_OFFLINE=true cargo cyclonedx -f json";
      installPhase = ''
        mkdir -p $out
        find . -name '*.cdx.json' -not -path './${vendorDir}/*' -exec cp {} $out/ \;
      '';
      dontFixup = true;
    });
  # Whether a plan is the build Cargo would make of the sources being built: its unit graph (`unitGraph`) against the
  # plan (cargo-nix-plans validate), a function of the two alone. Quick, and a program's build is not given out without
  # it; it fails naming what differs.
  validate = { name, crates, cargoArgs, plan, command ? "build" }:
    let graph = unitGraph { inherit name crates cargoArgs command; };
    in pkgs.runCommand "${name}-plan-validated" { nativeBuildInputs = [ recorder ]; passthru.unitGraph = graph; } ''
      ${lib.getExe recorder} validate --plan ${plan} --unit-graph ${graph}/unit-graph.json
      mkdir -p $out; cp ${graph}/unit-graph.json $out/
    '';

  fromPlan = plan: fromPlanWith { inherit plan; };
  # `own` are the program's own crates (workspace members), which alone are given `extraEnv`, its package's settings: a
  # setting a package gives is its own crates', and the crates it shares with other programs stay shared.
  # `declared`: what the package's tests are declared to need (its tests.dhall, as `cargo-nix-plans declarations` reads
  # it), so each test run skips the tests declared (`tests`); `reads`, the directories outside the crate each test binary
  # reads (the same file), which its run is given.
  fromPlanWith = { plan, own ? [ ], extraEnv ? { }, table ? null, declared ? [ ], reads ? [ ] }:
    let
      # Read without the store paths the file names (its linker, its vendored crates): an action is given each through
      # the environment and the vendored crates, never through the plan.
      p = builtins.fromJSON (builtins.unsafeDiscardStringContext (builtins.readFile plan));
      root = p.root;
      # A recorded string with the recorded root made this build's own, quoted for the shell.
      # The plan's strings carry no context (read so, above), so they are split by the primitive, its pattern made once.
      rootPattern = lib.escapeRegex root;
      q = s: lib.concatStringsSep "\"$ROOT\"" (map lib.escapeShellArg (builtins.filter builtins.isString (builtins.split rootPattern s)));
      units = lib.listToAttrs (map (u: { name = u.key; value = u; }) p.units);
      runs = lib.listToAttrs (map (r: { name = r.key; value = r; }) p.runs);
      isMacro = u: lib.elem "proc-macro" u.crate_types;
      isLib = u: lib.any (t: t == "lib" || t == "rlib") u.crate_types && !(isMacro u);
      vendored = "${root}/${vendorDir}/";
      # A crate's own files, and nothing else: a vendored crate by its name and version, a workspace crate by its path.
      placeSource = dir:
        if lib.hasPrefix vendored "${dir}/" then
          let n = lib.removePrefix vendored dir; in ''
            mkdir -p "$ROOT/${vendorDir}"
            ln -sfn ${vendor.crates.${n}} "$ROOT/${vendorDir}/${n}"
          ''
        else
          let rel = lib.removePrefix "${root}/" dir; in ''
            mkdir -p ${q dir}
            cp -r --no-preserve=mode ${narrowing.crateSrc rel}/${rel}/. ${q dir}/
          '';
      # A crate analysed: its sources, and every file its compile reads beyond them (narrow.nix, `readsOf`), each where
      # the repository has it, the workspace being at its place within it (narrow.nix, `place`).
      placeRead = dir: let
        rel = lib.removePrefix "${root}/" dir;
        repo = toString narrowing.repoRoot;
      in placeSource dir + lib.concatMapStrings (f: let at = lib.removePrefix "${repo}/" (toString f); in ''
        mkdir -p "$NIX_BUILD_TOP/repo/${dirOf at}"
        cp --no-preserve=mode ${f} "$NIX_BUILD_TOP/repo/${at}"
      '') (narrowing.readsOf rel);
      closure = u: lib.sort (a: b: a.key < b.key) (map (x: units.${x.key}) (builtins.genericClosure {
        startSet = map (d: { key = d.unit; }) u.deps;
        operator = x: map (d: { key = d.unit; }) units.${x.key}.deps;
      }));
      # The build-script runs a call is given: those whose output it names, as the plan says (worked out when the plan
      # was made, not by each build of it).
      named = keys: map (k: runs.${k}) keys;
      # A build script's run may write the directory it ran in into what it makes (the `cargo:` lines it prints, a
      # pkg-config file naming its prefix): what it keeps names the build's root by a placeholder, and what places it
      # puts its own root back. A path in a binary it makes would be a run that depends on where it ran, so it fails.
      placeholder = "@POLAR_BUILD_ROOT@";
      unroot = dir: ''
        { grep -rlIF -- "$ROOT" ${dir} || true; } | while read -r f; do sed -i "s|$ROOT|${placeholder}|g" "$f"; done
        if grep -rlaF -- "$ROOT" ${dir}; then echo "a build script's run left the build's root in a binary it made" >&2; exit 1; fi
      '';
      reroot = dir: ''
        { grep -rlIF -- ${placeholder} ${dir} || true; } | while read -r f; do sed -i "s|${placeholder}|$ROOT|g" "$f"; done
      '';
      # A variable a shell cannot export (an integration test's CARGO_BIN_EXE_<binary>, whose binary's name has a `-`) is
      # given to the compiler by `env` on its command line instead (`withEnv`).
      shellName = k: builtins.match "[A-Za-z_][A-Za-z0-9_]*" k != null;
      exports = env: lib.concatStrings (lib.mapAttrsToList (k: v: "export ${k}=${q v}\n") (lib.filterAttrs (k: _: shellName k) env));
      withEnv = env: let rest = lib.filterAttrs (k: _: !(shellName k)) env; in
        lib.optionalString (rest != { }) "env ${lib.concatStringsSep " " (lib.mapAttrsToList (k: v: q "${k}=${v}") rest)} ";
      # A library is compiled twice, once for its metadata and once for its code, and what links its code links against
      # libraries compiled against its metadata: the two compiles must give the same metadata, byte for byte, or the
      # link cannot load it. A crate that compiles differently each time (a proc macro or a build script whose output
      # changes from run to run) is found here, named, before anything is linked with it, never worked around
      # (the maintainer, 2026-11-29: "I want to know about dumb shit like this, not hide it").
      sameTwice = d: lib.concatMapStrings (f: ''
        if ! cmp -s ${meta.${d.key}}/${f} ${code.${d.key}}/${f}; then
          echo "cargo-nix-plans: ${d.crate_name} (${lib.removePrefix "${root}/" d.crate_dir}) does not compile to the same metadata twice (${f}): its compile is not deterministic; look for a proc macro or build script whose output changes from run to run" >&2
          exit 1
        fi
      '') (lib.filter (lib.hasSuffix ".rmeta") (kept d));
      # `lints`: a lint links nothing, so it is given each library it depends on by its metadata alone, and checks
      # nothing of it; only a proc macro's or a build script's code, which runs, is given whole. Else a program's
      # dependencies are each checked to compile to the same metadata twice (`sameTwice`).
      links = u: lib.any (a: lib.hasPrefix "--emit=" a && lib.hasInfix "link" a) u.args;
      # What a unit's setup says of each crate of its closure, worked out once for each crate: every unit above a crate
      # names it, so worked out where it is named, it is worked out again for each of them (evaluation-cost.md).
      libs = lib.mapAttrs (_: isLib) units;
      macros = lib.mapAttrs (_: isMacro) units;
      placedOf = k: drv: let dir = q units.${k}.out_dir; in ''
          mkdir -p ${dir}
          for f in ${drv}/*; do ln -sf "$f" ${dir}/; done
        '';
      placedCode = lib.mapAttrs (k: _: (entry k).placedCode) units;
      placedMeta = lib.mapAttrs (k: _: (entry k).placedMeta) (lib.filterAttrs (_: isLib) units);
      placedChecked = lib.mapAttrs (k: _: (entry k).placedChecked) (lib.filterAttrs (_: isLib) units);
      # `reads`: the crate is given every file its compile reads beyond its sources, at the repository's place (a lint's,
      # and a test's, whose fixtures an `include_str!` names).
      setupWith = { lints ? false, reads ? lints }: u: let
        # A program or a build script links, so it takes its dependencies' code; a library compiles against their
        # metadata, and takes a proc macro's code, which the compiler loads; a lint that links nothing takes every
        # library's metadata (`lints`). What is asked of the unit is asked once, not for each crate it is given.
        metaOnly = lints && !(links u);
        unitIsLib = isLib u;
        placed = d: let k = d.key; in
          if libs.${k} && (metaOnly || (unitIsLib && !macros.${k})) then placedMeta.${k}
          else if !lints && !unitIsLib && libs.${k} then placedChecked.${k}
          else placedCode.${k};
      in ''
        ROOT="${if reads then repoRoot else "$NIX_BUILD_TOP/source"}"
        mkdir -p "$ROOT"
        ${if reads then placeRead u.crate_dir else placeSource u.crate_dir}
        ${lib.concatMapStrings placed (closure u)}
        ${lib.concatMapStrings (o: ''
          mkdir -p ${q o.out_dir}; cp -r --no-preserve=mode ${run.${o.key}}/out/. ${q o.out_dir}/
          ${reroot (q o.out_dir)}
        '') (named u.runs)}
        mkdir -p ${q u.out_dir}
        ${exports u.env}
        export NUM_JOBS=$NIX_BUILD_CORES
        ${mapC}
        cd ${q u.cwd}
      '';
      setup = setupWith { };
      # Every action is the derivation Nixpkgs' general builder makes of the same attributes but its name and what it runs:
      # the builder is asked once for each environment, and each action is that derivation with its own name and script
      # (evaluation-cost.md, step 2). Asked for each action, its own work was most of what is left of evaluating a build;
      # the derivations are the same, byte for byte. A unit's script is a file, made the same way: placing a large crate's
      # dependencies is longer than one environment string may be.
      shapeOf = extra: (pkgs.stdenv.mkDerivation (environment // extra // {
        name = "action";
        inherit nativeBuildInputs buildInputs;
        dontUnpack = true; dontConfigure = true; dontFixup = true;
        buildPhase = "";
        installPhase = "true";
      })).drvAttrs;
      ownShape = shapeOf extraEnv;
      otherShape = shapeOf { };
      scriptShape = (pkgs.writeText "script.sh" "").drvAttrs;
      script = name: text: "source ${builtins.derivation (scriptShape // { name = "${name}.sh"; inherit text; })}";
      ownDirs = map (m: "${root}/${m}") own;
      envFor = dir: if lib.elem dir ownDirs then ownShape else otherShape;
      actionWith = shape: name: commands: builtins.derivation (shape // { inherit name; buildPhase = script name commands; });
      # What a crate's action keeps of what rustc wrote: not its dependency-information file, which names its inputs by
      # where this build ran and which only Cargo reads.
      kept = u: lib.filter (f: !(lib.hasSuffix ".d" f)) u.outputs;
      # A test binary (docs/plans/build-tests.md): libtest's harness, compiled with `--test`, or a test with a main of its
      # own (`harness = false`), which the plan names a test too (src/plan.rs). Its compile is given what it reads beyond its
      # sources, as a lint's is: the fixtures its tests include. A library or program a test plan compiles is compiled as a
      # program's build compiles it, so the two share it.
      isTest = u: lib.elem "test" u.crate_types;
      unitDrv = kind: u: extra: actionWith (envFor u.crate_dir) "${kind}-${u.crate_name}" (setupWith { reads = isTest u; } u + ''
        ${withEnv u.env}rustc ${lib.concatMapStringsSep " " q u.args} ${extra}
        mkdir -p $out
        for f in ${lib.escapeShellArgs (kept u)}; do [ -e ${q u.out_dir}/$f ] && cp ${q u.out_dir}/$f $out/; done
        ${lib.optionalString (kind == "meta") "rm -f $out/*.rlib"}
      '');
      # Each crate's actions as this plan makes them, and what a setup says of it (`placed`).
      here = lib.mapAttrs (k: u: rec {
        code = unitDrv "code" u "";
        meta = unitDrv "meta" u "-Zno-codegen";
        placedCode = placedOf k code;
        placedMeta = placedOf k meta;
        placedChecked = placedCode + sameTwice u;
      }) units;
      code = lib.mapAttrs (k: _: (entry k).code) units;
      meta = lib.mapAttrs (k: _: (entry k).meta) (lib.filterAttrs (_: isLib) units);
      # Plans evaluated together share each crate they have alike (`fromPlansShared`, evaluation-cost.md): a crate's actions
      # are taken from the table its identity names, made by whichever plan of them came first. Its identity is a digest
      # of everything its actions are made from, not Cargo's name for it, which two plans can give to different calls (a
      # package's own crates are its plan's primary package, and nothing else's): the plan's root, the crate's whole
      # record as recorded, the identities of the crates and build-script runs it is given, and the environment its
      # package's own crates are given, where they are given one. An action made from it is made from nothing else, so
      # two plans share it only when they would make the same derivation. Nothing is taken out to share more: every plan
      # is recorded at the same root, and a record that differed only by its root would not be the same everywhere a
      # script uses it.
      ownTag = dir: if extraEnv != { } && lib.elem dir ownDirs then digest extraEnv else "";
      identity = x: builtins.hashString "sha256" (builtins.toJSON x);
      ids = lib.mapAttrs (_: u: "unit-" + identity {
        inherit root; own = ownTag u.crate_dir;
        unit = u // { deps = map (d: d // { unit = ids.${d.unit}; }) u.deps; runs = map (r: runIds.${r}) u.runs; };
      }) units;
      runIds = lib.mapAttrs (_: r: "run-" + identity {
        inherit root; own = ownTag r.crate_dir;
        run = r // { script = ids.${r.script}; runs = map (x: runIds.${x}) r.runs; };
      }) runs;
      entry = k: if table == null then here.${k} else table.${ids.${k}} or here.${k};
      shared = lib.mapAttrsToList (k: id: { name = id; value = here.${k}; }) ids
        ++ lib.mapAttrsToList (k: id: { name = id; value = runHere.${k}; }) runIds;
      # Each of the package's own units linted by Clippy's driver, from its recorded call, against its dependencies'
      # metadata (analysis-per-plan.md, step 2): what it said (rustc's JSON: its lints, and the crates it was given and did
      # not use) and its exit, failing nothing; `cargo-nix-plans analyse` joins them into the package's findings. The
      # workspace's Clippy configuration is where Clippy looks for it, above the crate. Every unit is given the restriction
      # lints (restriction-lints.txt); `analyse` holds a package's own code to them, not its tests or build script.
      lint = lib.mapAttrs (_: u: actionWith (envFor u.crate_dir) "lint-${u.crate_name}" (setupWith { lints = true; } u + ''
        ${lib.optionalString (lintConfig != null) "cp ${lintConfig} \"$ROOT/clippy.toml\""}
        set +e
        ${withEnv u.env}clippy-driver ${lib.concatMapStringsSep " " q u.args} -D warnings ${lib.concatMapStringsSep " " (l: "-D ${l}") restrictionLints} 2> $TMPDIR/lints
        status=$?
        set -e
        mkdir -p $out
        cp $TMPDIR/lints $out/lints
        echo $status > $out/status
      '')) (lib.filterAttrs (_: u: lib.elem u.crate_dir ownDirs) units);
      # Each of the package's own units compiled as its plan says, by the compiler alone, failing nothing: what it said and its
      # exit, as `lint` keeps them. A feature set's check (analysis-per-plan.md, step 3): does the package compile with it.
      checked = lib.mapAttrs (_: u: actionWith (envFor u.crate_dir) "check-${u.crate_name}" (setupWith { lints = true; } u + ''
        set +e
        ${withEnv u.env}rustc ${lib.concatMapStringsSep " " q u.args} 2> $TMPDIR/lints
        status=$?
        set -e
        mkdir -p $out
        cp $TMPDIR/lints $out/lints
        echo $status > $out/status
      '')) (lib.filterAttrs (_: u: lib.elem u.crate_dir ownDirs) units);
      # Each of the package's own test binaries run (docs/plans/build-tests.md, part one, step 2), failing nothing, as a
      # lint's run fails nothing: where Cargo runs it, in its crate's directory, among the crate's every file as the
      # repository has it (narrow.nix, `crateFiles`: its fixtures and its property tests' regression files), the directories
      # outside the crate it is declared to read (`reads`), the package's own programs where its compile names them
      # (CARGO_BIN_EXE_*), and the environment its compile was given, with this
      # run's root, which is its compile's. It keeps libtest's report of every test (`events.jsonl`), its list of them
      # (`list`), what the run wrote beside them (`output`) and its exit (`status`), which `cargo-nix-plans tests` joins.
      # As many test threads as cores the store gives the derivation. A binary with its own harness is run as it is, its
      # exit its one result. Each is named by its target as Cargo selects it (`--lib`, `--bin <name>`, `--test <name>`:
      # the stem of its file under tests/), as cargo-nix-plans's `Target` reads it: `"lib"`, `{ bin = …; }`,
      # `{ test = …; }`; so a library and a file tests/lib.rs are two runs. Each test the package declares to need what the
      # build cannot give (`declared`) is skipped, by its name as the run lists it (libtest's `--exact --skip`), and a
      # binary declared whole is run with every test skipped, so its list is kept and its run ends as libtest ends one;
      # one with its own harness declared is not run at all. In the build a test that lacks what it needs fails
      # (POLAR_TESTS_IN_BUILD, polar-test-needs): every test run here is given what it needs or declared.
      mainOf = u: lib.findFirst (a: lib.hasSuffix ".rs" a && !(lib.hasPrefix "-" a)) "" u.args;
      targetOf = u: let s = mainOf u; base = baseNameOf s; in
        if u.env ? CARGO_TARGET_TMPDIR then { test = if base == "main.rs" then baseNameOf (dirOf s) else lib.removeSuffix ".rs" base; }
        else if u.env ? CARGO_BIN_NAME then { bin = u.env.CARGO_BIN_NAME; }
        else "lib";
      labelOf = t: if t == "lib" then "lib" else if t ? bin then "bin-${t.bin}" else "test-${t.test}";
      declaredFor = t: lib.filter (d: d.target == t) declared;
      # The tests the run skips: every test it lists under a prefix declared (`a` covers `a` and `a::b`, never `ab`), or
      # every test when the whole binary is declared. Read from the run's own list, so a declaration matches what it names.
      skipsOf = ds: let whole = lib.any (d: d.within == [ ]) ds; prefixes = lib.concatMap (d: d.within) ds; in
        lib.optionalString (ds != [ ]) ''
          prefixes=(${lib.escapeShellArgs prefixes})
          while IFS= read -r line; do
            case "$line" in *": test"|*": bench") ;; *) continue ;; esac
            n="''${line%: *}"
            ${if whole then ''skips+=(--skip "$n")'' else ''
              for p in "''${prefixes[@]}"; do
                if [ "$n" = "$p" ] || [ "''${n#"$p::"}" != "$n" ]; then skips+=(--skip "$n"); break; fi
              done
            ''}
          done < $out/list
          [ "''${#skips[@]}" -eq 0 ] || skips=(--exact "''${skips[@]}")
        '';
      # The directories outside its crate a test binary reads as it runs, as its crate's tests.dhall names them from the
      # workspace's root (`reads`): each a directory of the repository, given whole where the repository has it, in one
      # source of their own, so the run is kept by exactly what they hold. A single file is read with include_str! or
      # include_bytes! (its compile is given it, `readsOf`), so one named here is refused, as is one outside the repository.
      readsFor = t: lib.unique (lib.concatMap (r: r.paths) (lib.filter (r: r.target == t) reads));
      workspaceRoot = if narrowing.place == "" then narrowing.repoRoot else narrowing.repoRoot + "/${narrowing.place}";
      readDir = p: let at = workspaceRoot + "/${p}"; said = "src/agents/build-plan.nix: a test's read `${p}`"; in
        if !(lib.path.hasPrefix narrowing.repoRoot at) then throw "${said} leads out of the repository"
        else if !(builtins.pathExists at) then throw "${said} names nothing in the repository"
        else if builtins.readFileType at != "directory" then throw "${said} is a file: read it with include_str! or include_bytes!"
        else at;
      placeReads = paths: lib.optionalString (paths != [ ]) ''
        cp -r --no-preserve=mode ${lib.fileset.toSource {
          root = narrowing.repoRoot;
          fileset = lib.fileset.unions (map readDir paths);
        }}/. "$NIX_BUILD_TOP/repo/"
      '';
      executableOf = u: lib.findFirst (f: !(lib.hasSuffix ".rmeta" f))
        (throw "src/agents/build-plan.nix: ${u.key} writes no executable") (kept u);
      ownPrograms = lib.filter (u: lib.elem u.crate_dir ownDirs && u.crate_types == [ "bin" ]
        && !(lib.hasPrefix "build_script_" u.crate_name) && !(lib.hasInfix "/examples/" "/${mainOf u}")) p.units;
      programNamed = n: lib.findFirst (u: (u.env.CARGO_BIN_NAME or u.crate_name) == n) null ownPrograms;
      placePrograms = u: lib.concatStrings (lib.mapAttrsToList (k: v:
        let b = programNamed (lib.removePrefix "CARGO_BIN_EXE_" k); in lib.optionalString (b != null) ''
          mkdir -p "$(dirname ${q v})"
          ln -sfn ${code.${b.key}}/${executableOf b} ${q v}
        '') (lib.filterAttrs (k: _: lib.hasPrefix "CARGO_BIN_EXE_" k) u.env));
      tests = lib.mapAttrs (k: u:
        let
          rel = lib.removePrefix "${root}/" u.crate_dir;
          target = targetOf u;
          declaredHere = declaredFor target;
          libtest = lib.elem "--test" u.args;
          name = "test-run-${u.env.CARGO_PKG_NAME or u.crate_name}-${labelOf target}";
          run = "${withEnv u.env}${code.${k}}/${executableOf u}";
        in {
          inherit target;
          harness = if libtest then "libtest" else "own";
          drv = builtins.derivation (runShape // {
            inherit name;
            buildPhase = script name (''
              ROOT="${repoRoot}"
              mkdir -p "$ROOT/${rel}"
              ${placeReads (readsFor target)}
              cp -r --no-preserve=mode ${narrowing.crateFiles rel}/${rel}/. "$ROOT/${rel}/"
              ${placePrograms u}
              ${exports u.env}
              export POLAR_TESTS_IN_BUILD=1
              ${lib.optionalString (u.env ? CARGO_TARGET_TMPDIR) "mkdir -p \"$CARGO_TARGET_TMPDIR\""}
              cd "$ROOT/${rel}"
              threads=''${NIX_BUILD_CORES:-0}
              [ "$threads" -gt 0 ] || threads=$(nproc)
              ${runBound}
              mkdir -p $out
              touch $out/output
              echo "$bound" > $out/bound
              began=$SECONDS
              set +e
            '' + (if libtest then ''
              timeout --kill-after=30 "$bound" ${run} --list --format terse > $out/list 2>> $out/output
              skips=()
              ${skipsOf declaredHere}
              timeout --kill-after=30 "$bound" ${run} -Z unstable-options --format json --report-time --show-output \
                --test-threads "$threads" "''${skips[@]}" > $out/events.jsonl 2>> $out/output
              status=$?
            '' else if declaredHere != [ ] then ''
              echo ${lib.escapeShellArg "not run: declared to need ${lib.concatMapStringsSep ", "
                (d: lib.concatStrings (lib.mapAttrsToList (k: v: "${k} ${v}") d.need)) declaredHere}"} > $out/output
              status=0
            '' else ''
              timeout --kill-after=30 "$bound" ${run} > $out/output 2>&1
              status=$?
            '') + ''
              # timeout's own exit, once the run passed its bound: the tests it had not finished are named unfinished.
              [ "$status" -ne 124 ] || echo "polar: the run was stopped at its time bound of $bound s" >> $out/output
              echo "$status" > $out/status
              echo $(( SECONDS - began )) > $out/took
              set -e
            '');
          });
        }) (lib.filterAttrs (_: u: lib.elem u.crate_dir ownDirs && isTest u) units);
      run = lib.mapAttrs (k: _: if table == null then runHere.${k} else table.${runIds.${k}} or runHere.${k}) runs;
      runHere = lib.mapAttrs (_: r: let s = units.${r.script}; in actionWith (envFor r.crate_dir) "run-${baseNameOf r.crate_dir}" (
        setup { crate_dir = r.crate_dir; deps = [ ]; runs = r.runs; env = r.env; cwd = r.cwd; out_dir = r.out_dir; } + ''
          # What it prints goes to the build's log, not its output: Cargo read it when the build was recorded, and a script
          # that compiles C in parallel (cc-rs) prints its lines in no fixed order.
          ${code.${r.script}}/${s.crate_name} ${lib.escapeShellArgs r.args}
          mkdir -p $out/out
          cp -r ${q r.out_dir}/. $out/out/
          ${unroot "$out"}
        '')) runs;
      program = name: code.${(lib.findFirst (u: u.crate_name == name && lib.elem "bin" u.crate_types)
        (throw "src/agents/build-plan.nix: the plan has no program ${name}") p.units).key};
      # The programs the build makes: each binary of the build's own packages (Cargo marks them CARGO_PRIMARY_PACKAGE),
      # by its unit, the file rustc writes, and the name Cargo gives it.
      programs = map (u: { inherit (u) key; file = u.crate_name; name = u.env.CARGO_BIN_NAME or u.crate_name; })
        (lib.filter (u: lib.elem "bin" u.crate_types && !(lib.hasPrefix "build_script_" u.crate_name)
          && (u.env.CARGO_PRIMARY_PACKAGE or "") == "1") p.units);
      # What guard compares (cargo-nix-plans guard): each action's derivation, a digest of Cargo's call, the crate's own
      # source, what it is built from and the runs it is given, and its package and features. Made when the build is
      # evaluated; nothing is built for it.
      plain = s: builtins.unsafeDiscardStringContext s;
      sourceOf = dir: plain (if lib.hasPrefix vendored "${dir}/" then "${vendor.crates.${lib.removePrefix vendored dir}}"
        else "${narrowing.crateSrc (lib.removePrefix "${root}/" dir)}");
      digest = x: builtins.hashString "sha256" (plain (builtins.toJSON x));
      packageOf = env: "${env.CARGO_PKG_NAME or ""}@${env.CARGO_PKG_VERSION or ""}";
      featuresOf = u: let a = u.args; in lib.sort (x: y: x < y) (lib.unique (lib.concatMap (i:
        let m = builtins.match "feature=\"(.*)\"" (builtins.elemAt a (i + 1));
        in lib.optional (builtins.elemAt a i == "--cfg" && m != null) (builtins.head m)) (lib.range 0 (builtins.length a - 2))));
      inventory = {
        units = lib.mapAttrs (k: u: {
          code = plain code.${k}.drvPath;
          meta = if meta ? ${k} then plain meta.${k}.drvPath else null;
          call = digest { inherit (u) args env cwd; };
          source = sourceOf u.crate_dir;
          deps = lib.unique (map (d: d.unit) u.deps);
          runs = u.runs;
          package = packageOf u.env;
          crate = u.crate_name;
          features = featuresOf u;
          host = u.for_build_machine;
        }) units;
        runs = lib.mapAttrs (k: r: {
          drv = plain run.${k}.drvPath;
          call = digest { inherit (r) args env cwd; };
          source = sourceOf r.crate_dir;
          script = r.script;
          runs = r.runs;
          package = packageOf r.env;
        }) runs;
      };
    in { inherit code meta lint checked tests run program programs inventory shared; };
  # Plans evaluated together, each crate they have alike evaluated once for all of them (`fromPlanWith`'s `table`): the
  # table is every plan's crates by identity, and each plan takes its crates from it.
  fromPlansShared = calls:
    let
      results = map (c: fromPlanWith (c // { inherit table; })) calls;
      table = builtins.listToAttrs (lib.concatMap (r: r.shared) results);
    in results;
  # A program built from its recorded plan, with the plan's validation beside it: the plan is read from the derivation that
  # records it, which the registry holds when nothing it is recorded from has changed.
  programOf = { name, crates, cargoArgs, program }:
    let plan = "${record { inherit name crates cargoArgs; }}/plan.json";
    in {
      program = (fromPlan plan).program program;
      inventory = (fromPlan plan).inventory;
      validated = validate { inherit name crates cargoArgs plan; };
    };

  # A program's build, built from its plan, with the outputs a program's build has had: `out` with its programs in bin/,
  # `cargolog` with Cargo's own log of the build, as recorded, and `debug` with each program's debug file
  # (debug-split.nix). Its plan's validation and its inventory beside it.
  package = { name, crates, cargoArgs, extraEnv ? { }, version ? "0.0.0" }:
    let
      recorded = record { inherit name crates cargoArgs extraEnv; };
      plan = "${recorded}/plan.json";
      g = fromPlanWith { inherit plan extraEnv; own = crates; table = packagesTable; };
    in pkgs.runCommand "${name}-${version}" {
      pname = name;
      inherit version;
      outputs = [ "out" "cargolog" "debug" ];
      passthru = {
        inherit plan recorded;
        inherit (g) inventory;
        validated = validate { inherit name crates cargoArgs plan; };
        narrowedTo = (narrowing.workspaceOf crates).closure;
        # How its plan is evaluated, for a binding to give back as one of `shareWith`.
        call = { inherit plan extraEnv; own = crates; builder = builderTag; };
      };
    } (''
      mkdir -p $out/bin $cargolog
      cp ${recorded}/cargo-build.json $cargolog/cargo-build.json
    '' + lib.concatMapStrings (b: ''
      cp ${g.code.${b.key}}/${b.file} $out/bin/${b.name}
      chmod u+w $out/bin/${b.name}
    '') g.programs + debugSplit.split);
  # A package's analysis (analysis-per-plan.md): its check plan (Cargo's check of all its targets with all its features),
  # each of its own units linted from it, and their results joined by `cargo-nix-plans analyse` into its findings,
  # `findings.json`, with what people read of them, `report`. Its findings are kept whatever they are, so a package that
  # found something is not analysed again until something it reads changes; its `verdict` fails, saying what it found,
  # when it found anything. `declared` is the package's dependencies by kind, as its code names them.
  #
  # `sets` are the feature sets cargo hack's --feature-powerset checks the package with (workspace.nix, featureSetsOf; null
  # for a package with none, checked with its defaults): each its own check plan, its units compiled by the compiler
  # alone, and a set the package does not compile with is one of its findings (analysis-per-plan.md, step 3).
  # Every package this builder makes, evaluated together when its binding gives their calls back (`shareWith`, each a
  # package's passthru `call`): a crate the programs have alike is evaluated once for all of them (`fromPlansShared`).
  # A builder shares only among the packages it makes itself: one under other settings makes other derivations.
  builderTag = builtins.hashString "sha256" (builtins.unsafeDiscardStringContext (builtins.toJSON {
    inherit settings; tools = map toString tools; inputs = map toString inputs;
  }));
  packagesTable = let mine = lib.filter (c: c.builder == builderTag) shareWith; in
    if mine == [ ] then null
    else builtins.listToAttrs (lib.concatMap (c: (fromPlanWith { inherit (c) plan own extraEnv; table = packagesTable; }).shared) mine);
  # A package's plan evaluated as `package` evaluates it, from its `call`. A function, not the table: a binding that walks
  # this builder's attributes must not reach the table, which is made from what that walk finds.
  fromPackageCall = c: fromPlanWith { inherit (c) plan own extraEnv; table = packagesTable; };
  analysis = spec: let a = analysisWith (map fromPlanWith a.calls) spec; in a.found;
  # Every package's analysis, by its name, their plans evaluated together (`fromPlansShared`): a crate the packages have
  # alike is evaluated once for all of them, not once for each package and each of its feature sets.
  analyses = specs:
    let
      parts = lib.imap0 (i: spec: analysisWith (lib.sublist (builtins.elemAt starts i) (builtins.length (calls i)) results) spec) specs;
      calls = i: (builtins.elemAt parts i).calls;
      starts = lib.foldl' (at: i: at ++ [ (lib.last at + builtins.length (calls i)) ]) [ 0 ] (lib.range 0 (builtins.length specs - 1));
      results = fromPlansShared (lib.concatMap (a: a.calls) parts);
    in lib.listToAttrs (lib.imap0 (i: spec: { inherit (spec) name; value = (builtins.elemAt parts i).found; }) specs);
  # A package's analysis, its plans evaluated as `results` says: the check plan's first, then each feature set's. `needs`
  # are its tests' declared needs (cargo-nix-plans's `Declaration`s, as JSON), which its test runs skip and its results
  # name; `reads`, the directories outside its crate its test binaries read (`Read`s), which their runs are given.
  analysisWith = results: { name, crate, declared, sets ? [ ], needs ? [ ], reads ? [ ] }:
    let
      cargoArgs = "-p ${name} --all-targets --all-features";
      argsOf = set: "-p ${name}" + lib.optionalString (set != null) (" --no-default-features"
        + lib.optionalString (set != [ ]) " --features ${lib.concatStringsSep "," set}");
      # Its tests' plan (docs/plans/build-tests.md, part one, step 1): Cargo's build of its tests with all its features, as
      # it is checked, so no test is left out by a feature; in release, as every program is built (`cargoRun`). Its test
      # targets (`--tests`: its library's, its programs', and each under tests/), not its documentation's, which no
      # recording can hold (rustdoc compiles and runs them in one, and Cargo's unit graph of a plain `cargo test --no-run`
      # names them, so no plan of it would agree with Cargo's), nor its examples, which its check plan checks.
      testArgs = "-p ${name} --no-run --tests --all-features";
      # The package's check plan, every feature set's, and its tests', recorded in one derivation (`recordAll`); the tests'
      # last, so the plans before it are recorded after the same commands as they were before it was.
      recordings = recordAll {
        name = "analysis-${name}";
        crates = [ crate ];
        plans = [ { name = "check-${name}"; inherit cargoArgs; command = "check"; } ]
          ++ lib.imap0 (i: set: { name = "hack-${name}-${toString i}"; cargoArgs = argsOf set; command = "check"; }) sets
          ++ [ { name = "test-${name}"; cargoArgs = testArgs; command = "test"; } ];
      };
      plan = "${recordings}/check-${name}";
      testPlan = "${recordings}/test-${name}";
      calls = [ { plan = "${plan}/plan.json"; own = [ crate ]; } ]
        ++ lib.imap0 (i: _: { plan = "${recordings}/hack-${name}-${toString i}/plan.json"; own = [ crate ]; }) sets
        ++ [ { plan = "${testPlan}/plan.json"; own = [ crate ]; declared = needs; inherit reads; } ];
      g = builtins.head results;
      combination = i: set:
        let
          args = argsOf set;
          recorded = "${recordings}/hack-${name}-${toString i}";
        in {
          features = if set == null then "(default)" else lib.concatStringsSep "," set;
          plan = recorded;
          validated = validate { name = "hack-${name}-${toString i}"; crates = [ crate ]; cargoArgs = args; plan = "${recorded}/plan.json"; command = "check"; };
          units = (builtins.elemAt results (i + 1)).checked;
        };
      combinations = lib.imap0 combination sets;
      input = pkgs.writeText "analysis-${name}.json" (builtins.toJSON {
        package = name;
        plan = "${plan}/plan.json";
        inherit declared;
        units = lib.mapAttrs (_: d: "${d}") g.lint;
        restricted = restrictionLints;
        # The dependencies given for their features (dependencies-by-feature.txt): never found unused.
        by_feature = dependenciesByFeature;
        combinations = map (c: {
          inherit (c) features;
          plan = "${c.plan}/plan.json";
          units = lib.mapAttrs (_: d: "${d}") c.units;
        }) combinations;
      });
      # Its tests' runs joined into its results (docs/plans/build-tests.md, part one, step 3): `results.json`, every test's
      # outcome, and `report`, what people read of them; made whatever the tests said, so a package whose tests failed is
      # not run again until something a run reads changes, and judged with every other's (`cargo-nix-plans judge-tests`,
      # the flake's .#testsJudged). It fails only when the runs cannot be read.
      testRuns = (lib.last results).tests;
      testInput = pkgs.writeText "tests-${name}.json" (builtins.toJSON {
        package = name;
        runs = lib.mapAttrsToList (_: r: { inherit (r) target harness; out = "${r.drv}"; }) testRuns;
        # What its tests are declared to need (build-tests.md, part one, step 4), read from the crate's own tests.dhall
        # (workspace.nix, `testNeedsOf`): each declared test is named as not run, and a declaration naming none is stale;
        # so is a read naming no test binary of the package.
        declared = needs;
        inherit reads;
      });
      tested = pkgs.runCommand "tests-${name}" {
        nativeBuildInputs = [ recorder ];
        passthru = {
          plan = testPlan;
          runs = lib.mapAttrs (_: r: r.drv) testRuns;
          validated = validate { name = "test-${name}"; crates = [ crate ]; cargoArgs = testArgs; plan = "${testPlan}/plan.json"; command = "test"; };
        };
      } ''
        mkdir -p $out
        ${lib.getExe recorder} tests ${testInput} > $out/results.json 2> $out/report
      '';
      found = pkgs.runCommand "analysis-${name}" {
        nativeBuildInputs = [ recorder ];
        passthru = {
          inherit plan verdict;
          # Its tests' results, from the test plan recorded with its others (build-tests.md).
          tests = tested;
          # Each feature set's plan and validation, which the plan step records and validates with the rest.
          powerset = map (c: { inherit (c) plan validated; }) combinations;
          validated = validate { name = "check-${name}"; crates = [ crate ]; inherit cargoArgs; plan = "${plan}/plan.json"; command = "check"; };
        };
      } ''
        mkdir -p $out
        ${lib.getExe recorder} analyse ${input} > $out/findings.json 2> $out/report || touch $out/found
      '';
      verdict = pkgs.runCommand "analysis-${name}-verdict" { } ''
        if [ -e ${found}/found ]; then cat ${found}/report >&2; exit 1; fi
        touch $out
      '';
    in { inherit found calls; };

  # The same, under other settings: a program that is built otherwise than the build's own settings say (another target,
  # other flags, an optimised or hardened build) has its plan recorded, and every action of it made, under its own, with
  # its own tools and the libraries it links against. Its crates are shared with every other program built under the
  # same settings, and with none built otherwise (the maintainer, 2026-11-29: "I'd like to be able to keep separate
  # settings for some tasks").
  withSettings = { settings ? args.settings, tools ? args.tools, inputs ? args.inputs or [ ] }:
    import ./build-plan.nix (args // { inherit settings tools inputs; });
in { inherit record plain unitGraph sboms validate fromPlan fromPlanWith fromPlansShared programOf package analysis analyses environment settings withSettings builderTag fromPackageCall; }
