-- ACE Tool
--
-- Copyright 2026 Carnegie Mellon University.
--
-- NO WARRANTY. THIS CARNEGIE MELLON UNIVERSITY AND SOFTWARE ENGINEERING INSTITUTE MATERIAL IS
-- FURNISHED ON AN "AS-IS" BASIS. CARNEGIE MELLON UNIVERSITY MAKES NO WARRANTIES OF ANY KIND, EITHER
-- EXPRESSED OR IMPLIED, AS TO ANY MATTER INCLUDING, BUT NOT LIMITED TO, WARRANTY OF FITNESS FOR
-- PURPOSE OR MERCHANTABILITY, EXCLUSIVITY, OR RESULTS OBTAINED FROM USE OF THE MATERIAL. CARNEGIE
-- MELLON UNIVERSITY DOES NOT MAKE ANY WARRANTY OF ANY KIND WITH RESPECT TO FREEDOM FROM PATENT,
-- TRADEMARK, OR COPYRIGHT INFRINGEMENT.
--
-- Licensed under a MIT (SEI)-style license, please see license.txt or contact
-- permission@sei.cmu.edu for full terms.
--
-- [DISTRIBUTION STATEMENT A] This material has been approved for public release and unlimited
-- distribution.  Please see Copyright notice for non-US Government use and distribution.
--
-- This Software includes and/or makes use of Third-Party Software each subject to its own license.
--
-- DM26-0670

-- What a crate's tests need that a build cannot give them yet (docs/plans/build-tests.md, part one, step 4), declared in
-- a `tests.dhall` beside the crate's manifest, of this type:
--
--   let T = ../test-needs.dhall
--   in  T::{ needs = [ T.needs.service "neo4j" (T.Target.Test "graph_write") T.whole ] }
--
-- A declared test is not run in the build (its run is given `--skip` for it) and every build names it, with its need; a
-- declaration that names no test fails the build, so none goes stale. A program a test runs is never a need: the build
-- gives it the program (build-plan.nix, `testTools`).
--
-- What a test binary reads outside its crate as it runs is declared here too, when it is a directory:
--
--   in  T::{ reads = [ T.read (T.Target.Test "reader") [ "build-orchestrator/report/fuzz/seeds" ] ] }
--
-- The binary's run is given each directory whole, where the repository has it, and is run again when what it holds
-- changes; a read naming no test binary of the package fails the build. A single file is read with `include_str!` or
-- `include_bytes!` instead, so the test's compile has it and nobody lists it.
--
--   Need    a service (a graph database, an OCI registry), or something of the machine (a Nix store, a GPU, a model,
--           a kernel feature): one word, as the build names it.
--   Target  the test binary, as Cargo selects it: `cargo test --lib`, `--bin <name>`, `--test <name>`.
--   within  libtest paths in the binary (`graph::tests::writes` covers itself and every test under it; `graph` never
--           covers `graphs`); none, the whole binary.
--   paths   directories a binary reads, each named from the workspace's root (this file's directory):
--           `polar-projection/examples`; `.`, the workspace itself; `../../infra/seeds`, the repository's.
let Need = < Service : Text | Machine : Text >

let Target = < Lib | Bin : Text | Test : Text >

let Declaration = { need : Need, target : Target, within : List Text }

let Read = { target : Target, paths : List Text }

-- Every test of the binary.
let whole = [] : List Text

let declare =
      \(need : Need) ->
      \(target : Target) ->
      \(within : List Text) ->
        { need, target, within } : Declaration

in  { Need
    , Target
    , Declaration
    , Read
    , whole
    , needs =
      { service = \(s : Text) -> declare (Need.Service s)
      , machine = \(m : Text) -> declare (Need.Machine m)
      }
    , read = \(target : Target) -> \(paths : List Text) -> { target, paths } : Read
    , Type = { needs : List Declaration, reads : List Read }
    , default = { needs = [] : List Declaration, reads = [] : List Read }
    }
