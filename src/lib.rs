/*
   ACE Tool

   Copyright 2026 Carnegie Mellon University.

   NO WARRANTY. THIS CARNEGIE MELLON UNIVERSITY AND SOFTWARE ENGINEERING INSTITUTE MATERIAL IS
   FURNISHED ON AN "AS-IS" BASIS. CARNEGIE MELLON UNIVERSITY MAKES NO WARRANTIES OF ANY KIND, EITHER
   EXPRESSED OR IMPLIED, AS TO ANY MATTER INCLUDING, BUT NOT LIMITED TO, WARRANTY OF FITNESS FOR
   PURPOSE OR MERCHANTABILITY, EXCLUSIVITY, OR RESULTS OBTAINED FROM USE OF THE MATERIAL. CARNEGIE
   MELLON UNIVERSITY DOES NOT MAKE ANY WARRANTY OF ANY KIND WITH RESPECT TO FREEDOM FROM PATENT,
   TRADEMARK, OR COPYRIGHT INFRINGEMENT.

   Licensed under a MIT (SEI)-style license, please see license.txt or contact
   permission@sei.cmu.edu for full terms.

   [DISTRIBUTION STATEMENT A] This material has been approved for public release and unlimited
   distribution.  Please see Copyright notice for non-US Government use and distribution.

   This Software includes and/or makes use of Third-Party Software each subject to its own license.

   DM26-0670
*/

//! Builds planned by the language's own tool, run by Polar as one action per crate
//! (docs/plans/build-what-changed/crate-derivations.md): Cargo's calls recorded (`record`), read (`call`), and made into
//! a plan (`plan`), which Nix makes into derivations.

/// What a test prints when it skips, as read from a test run's output (`tested`): the marker a workspace's own test
/// helper prints, so the two must say it the same.
pub mod test_needs;
pub mod analysis;
pub mod baseline;
pub mod call;
/// The recorder's program, whole: what a binary's `main` runs.
pub mod cli;
pub mod guard;
pub mod lock;
pub mod needed;
pub mod plan;
pub mod record;
pub mod tested;
pub mod validate;
