# cargo-nix-plans

Build a Rust workspace with Nix one derivation per crate, from a *plan*: the build Cargo would make, recorded once and
checked against Cargo's own unit graph, so that a change to one crate rebuilds that crate and what depends on it, and
nothing else.

It is two things:

- **The recorder**, `cargo-nix-plans` (`packages.<system>.default`): records the plan of a Cargo build (`record`), checks
  it against Cargo's unit graph of the same sources (`validate`), compares a build's inventory with its base's (`guard`),
  and joins a workspace's analyses and test runs into findings and results (`analyse`, `tests`, `judge`,
  `judge-tests`).
- **The Nix that builds from a plan** (`lib`), unbound, for a flake to bind to its own workspace:
  - `narrow`: each crate's build sees only its own crates and the workspace crates it depends on;
  - `vendor`: the workspace's lock, vendored, an output hash for each git dependency;
  - `buildPlan`: the plans, their validation, the crate-by-crate build, analyses and test runs, given a toolchain, the
    build's settings and tools, and the recorder;
  - `debugSplit`: a program's debug information kept apart from it.

Each file's head, under `nix/`, says what it takes.

## Use

```nix
inputs.cargo-nix-plans.url = "github:daveman1010221/cargo-nix-plans";
inputs.cargo-nix-plans.inputs.nixpkgs.follows = "nixpkgs";
```

then bind `cargo-nix-plans.lib` to your workspace, with `cargo-nix-plans.packages.${system}.default` as the recorder.
Cargo's unit graph is nightly's: build with a nightly toolchain (the flake's `devShells.default` has one).

A crate may declare what its tests need in a `tests.dhall`, in the type `test-needs.dhall` gives; a test that skips for
want of one prints `polar-test-skipped: <what>`, the marker `tested` reads.

## Origin

Taken from [Polar](https://github.com/cmu-sei/Polar), whose builds it makes, at `1f0c2bb1d`: its `src/agents/polar-build-plan`
and `narrow.nix`, `vendor.nix`, `build-plan.nix` and `debug-split.nix`. Copyright 2026 Carnegie Mellon University,
licensed under a MIT (SEI)-style license (`license.txt`). [DISTRIBUTION STATEMENT A] Approved for public release and
unlimited distribution. DM26-0670.
