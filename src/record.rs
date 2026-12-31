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

//! What recording writes, one line of JSON for each thing Cargo does (docs/plans/build-what-changed/crate-derivations.md,
//! "Record"): each call to rustc, as Cargo made it, and each run of a build script, with what Cargo gave it and what it
//! printed. And what recording does in rustc's place for a crate it does not compile: each output Cargo expects is
//! written empty, the dependency-information file Cargo reads after every call is written, and rustc's word that each
//! output is written is given, so Cargo goes on as it would; nothing in the recording reads those outputs.

use crate::call::{Compile, Emit};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

/// One thing Cargo did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "line", rename_all = "snake_case", deny_unknown_fields)]
pub enum Line {
    /// A call to rustc that compiles a crate.
    Compile {
        /// rustc's arguments, as Cargo gave them, rustc's own name not among them.
        args: Vec<String>,
        cwd: String,
        /// What Cargo set or changed in rustc's environment, against the one Cargo itself was run in.
        env: BTreeMap<String, String>,
        /// Whether it was compiled for real (a build script, a proc macro, and what they are built from).
        compiled: bool,
        /// Where the crate's sources really are (a vendored crate's own store path, through the vendor directory).
        manifest_dir_real: String,
    },
    /// A run of a build script.
    Run {
        /// The script as Cargo ran it.
        script: String,
        args: Vec<String>,
        cwd: String,
        env: BTreeMap<String, String>,
        /// What it printed, which Cargo reads for what it says of the crate's compile.
        stdout: String,
        status: i32,
        manifest_dir_real: String,
    },
}

/// What recording sets in Cargo's environment, so it is never taken for Cargo's own.
pub const OURS: &str = "CARGO_NIX_PLANS_";

/// What in `now` differs from `base`, the environment Cargo was started in, other than recording's own settings.
pub fn changed(
    base: &BTreeMap<String, String>,
    now: impl Iterator<Item = (String, String)>,
) -> BTreeMap<String, String> {
    now.filter(|(k, v)| !k.starts_with(OURS) && base.get(k) != Some(v))
        .collect()
}

/// rustc's word, on standard error, that it has written `path` (what Cargo waits for to start the crates that depend on
/// a library's metadata).
pub fn artifact_message(path: &str, emit: Emit) -> String {
    serde_json::json!({ "$message_type": "artifact", "artifact": path, "emit": emit.to_string() })
        .to_string()
}

/// Writes, in place of a compile recording does not run, what Cargo expects of it: each output empty and its
/// dependency-information file naming the crate's root, and returns rustc's messages for them, to be given as rustc
/// gives them when it is asked to.
pub fn stand_in(c: &Compile) -> io::Result<Vec<String>> {
    fs::create_dir_all(&c.out_dir)?;
    let mut messages = Vec::new();
    for o in c.outputs() {
        let path = Path::new(&c.out_dir).join(&o.file);
        let path_text = path.to_string_lossy().to_string();
        if o.emit == Emit::DepInfo {
            let source = c.source.clone().unwrap_or_default();
            fs::write(&path, format!("{path_text}: {source}\n\n{source}:\n"))?;
        } else {
            fs::write(&path, b"")?;
        }
        if c.artifact_messages {
            messages.push(artifact_message(&path_text, o.emit));
        }
    }
    Ok(messages)
}

#[cfg(test)]
mod tests;
