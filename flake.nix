# cargo-nix-plans
#
# Copyright 2026 Carnegie Mellon University. Licensed under a MIT (SEI)-style license: see license.txt.
# [DISTRIBUTION STATEMENT A] This material has been approved for public release and unlimited distribution. DM26-0670
#
# Plans of Cargo builds, crate by crate, for building a Rust workspace with Nix one derivation per crate: the recorder
# (`cargo-nix-plans`), which records the plan of a Cargo build and checks it against Cargo's unit graph, guards it, and
# reads its analyses and tests; and the Nix that builds from a plan (`lib`), unbound, for a flake to bind to its own
# workspace. Taken from Polar (github.com/cmu-sei/Polar), whose builds it is.
{
  description = "Plans of Cargo builds, crate by crate, recorded and checked, for building a Rust workspace with Nix";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay.url = "github:oxalica/rust-overlay";
    rust-overlay.inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs = { self, nixpkgs, rust-overlay }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system:
        f (import nixpkgs { inherit system; overlays = [ rust-overlay.overlays.default ]; }));
      # The toolchain the recorder is built and tested with, a workspace's builds use: Cargo's unit graph, which a plan
      # is checked against, is nightly's.
      toolchainOf = pkgs: pkgs.rust-bin.nightly.latest.default.override { extensions = [ "rust-src" "rust-std" ]; };
      recorderOf = pkgs:
        let toolchain = toolchainOf pkgs; in
        (pkgs.makeRustPlatform { cargo = toolchain; rustc = toolchain; }).buildRustPackage {
          pname = "cargo-nix-plans";
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
          src = pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ./tests ./test-needs.dhall ];
          };
          cargoLock = {
            lockFile = ./Cargo.lock;
            outputHashes."serde_dhall-0.13.0" = "sha256-Db8xOCbAWPmSB8tn4loWPV3FLXGqcjzAaqqAYO8ar6Q=";
          };
          # Its tests build small workspaces with Cargo itself, and read their unit graphs.
          nativeCheckInputs = [ toolchain ];
          meta = {
            description = "Records and checks plans of Cargo builds, crate by crate";
            license = pkgs.lib.licenses.mit;
            mainProgram = "cargo-nix-plans";
          };
        };
    in
    {
      packages = forAll (pkgs: rec {
        cargo-nix-plans = recorderOf pkgs;
        default = cargo-nix-plans;
      });

      checks = forAll (pkgs: { cargo-nix-plans = recorderOf pkgs; });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell { packages = [ (toolchainOf pkgs) pkgs.stdenv.cc ]; };
      });

      # The Nix that builds a workspace from its plans, unbound (each file's head says what it takes): `narrow` takes the
      # workspace's root and its place in its repository; `vendor` its lock and an output hash for each git dependency;
      # `buildPlan` the toolchain, the build's settings and tools, and the recorder (packages.<system>.cargo-nix-plans);
      # `debugSplit` nothing but pkgs. As Polar's lib.planBuilder had them.
      lib = {
        narrow = import ./nix/narrow.nix;
        vendor = import ./nix/vendor.nix;
        buildPlan = import ./nix/build-plan.nix;
        debugSplit = import ./nix/debug-split.nix;
      };
    };
}
