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

# Each Polar program's symbols and line tables, apart from the program (docs/plans/runtime-attestation/minimal-images.md,
# step 1). A program is built with line tables and a build ID: the linker leaves a 32-byte build-ID note zero, and at
# install it is filled with the SHA-256 of the whole program as linked, as the linker itself would with SHA-1, which is
# all GNU ld offers (and FIPS no longer approves). Then its debug information is copied into the
# `debug` output, at lib/debug/.build-id/<first two hex digits>/<the rest>.debug, the place debuggers look for it by
# build ID, and the program is stripped of all of it, keeping only a link naming the file. No image takes the `debug`
# output: an image takes a derivation's `out` alone.
{ pkgs }:
let
  tools = pkgs.binutils-unwrapped;
  readelf = "${tools}/bin/readelf";
  objcopy = "${tools}/bin/objcopy";
  strip = "${tools}/bin/strip";
  buildId = file: ''$(${readelf} -n "${file}" | sed -n 's/.*Build ID: \([0-9a-f]*\).*/\1/p')'';
  placeholder = "0000000000000000000000000000000000000000000000000000000000000000";
in
{
  inherit placeholder;

  # Run after cargo's install, for every ELF program in $out/bin. A program without a build ID stops the build: its
  # debug file could not be found again.
  split = ''
    mkdir -p "$debug"
    for program in "$out"/bin/*; do
      [ -f "$program" ] && [ ! -L "$program" ] || continue
      head -c 4 "$program" | grep -q 'ELF' || continue
      if [ "${buildId "$program"}" != "${placeholder}" ]; then
        echo "debug-split: $program was not linked with the placeholder build ID" >&2
        exit 1
      fi
      # The note as GNU ld writes it: name size 4, descriptor size 32, type 3 (NT_GNU_BUILD_ID), "GNU\0", the ID.
      id=$(sha256sum "$program" | cut -d' ' -f1)
      printf '\x04\x00\x00\x00\x20\x00\x00\x00\x03\x00\x00\x00GNU\x00' > note
      printf "$(echo "$id" | sed 's/../\\x&/g')" >> note
      ${objcopy} --update-section .note.gnu.build-id=note "$program"
      rm note
      [ "${buildId "$program"}" = "$id" ] || { echo "debug-split: $program's build ID was not written" >&2; exit 1; }
      dir="$debug/lib/debug/.build-id/''${id:0:2}"
      mkdir -p "$dir"
      # Compressed: a debug file is about a fifth of its size so, and debuggers and polar-symbolize read it as it is.
      ${objcopy} --only-keep-debug --compress-debug-sections=zlib "$program" "$dir/''${id:2}.debug"
      ${strip} --strip-all "$program"
      ${objcopy} --add-gnu-debuglink="$dir/''${id:2}.debug" "$program"
      echo "debug-split: $(basename "$program") build ID $id"
    done
  '';

  # A derivation proving the split held for every program of `packages`: each has a SHA-256 build ID and no symbols or
  # debug sections, and its debug file has the same build ID, the symbols and the line tables.
  check = name: packages: pkgs.runCommand "polar-debug-split-check-${name}" { } ''
    fail() { echo "FAIL: $*" >&2; exit 1; }
    ${pkgs.lib.concatMapStrings (p: ''
      for program in ${p.out}/bin/*; do
        [ -f "$program" ] && [ ! -L "$program" ] || continue
        head -c 4 "$program" | grep -q 'ELF' || continue
        id="${buildId "$program"}"
        [ "''${#id}" = 64 ] || fail "$program has no SHA-256 build ID"
        [ "$id" != "${placeholder}" ] || fail "$program kept the placeholder build ID"
        sections=$(${readelf} -S -W "$program")
        echo "$sections" | grep -q ' \.symtab ' && fail "$program keeps its symbol table"
        # .debug_gdb_scripts is loaded with the program (rustc names gdb's Rust pretty-printers there): no debug information.
        echo "$sections" | grep ' \.debug_' | grep -vq ' \.debug_gdb_scripts ' && fail "$program keeps debug sections"
        echo "$sections" | grep -q ' \.gnu_debuglink ' || fail "$program names no debug file"
        file=${p.debug}/lib/debug/.build-id/''${id:0:2}/''${id:2}.debug
        [ -f "$file" ] || fail "$program: no debug file at $file"
        [ "$(${readelf} -n "$file" | sed -n 's/.*Build ID: \([0-9a-f]*\).*/\1/p')" = "$id" ] \
          || fail "$file is not $program's"
        debugSections=$(${readelf} -S -W "$file")
        echo "$debugSections" | grep -q ' \.symtab ' || fail "$file has no symbol table"
        echo "$debugSections" | grep -q ' \.debug_line ' || fail "$file has no line tables"
        echo "ok: $(basename "$program") $id"
      done
    '') packages}
    touch $out
  '';
}
