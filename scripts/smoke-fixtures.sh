#!/usr/bin/env bash
# Build the SCORM .zip fixtures used by the on-device smoke runbook (docs/SMOKE.md).
# The app loads packages as .zip with imsmanifest.xml at the root, so each fixture
# directory is zipped from inside (no top-level folder). Output defaults to a temp
# dir; pass a directory as $1 to override. Requires `zip` (Git Bash/WSL on Windows,
# or use the PowerShell Compress-Archive note in docs/SMOKE.md).
set -euo pipefail

out="${1:-${TMPDIR:-/tmp}}"
root="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p "$out"
out="$(cd "$out" && pwd)" # absolutize: each zip runs from inside its fixture dir

zip_fixture() { # <fixture-subdir> <output-name>
  local dir="$root/fixtures/$1" name="$2"
  if [ ! -f "$dir/imsmanifest.xml" ]; then
    echo "error: $dir/imsmanifest.xml not found" >&2
    exit 1
  fi
  rm -f "$out/$name"
  ( cd "$dir" && zip -qr "$out/$name" . )
  echo "  $out/$name"
}

echo "Smoke fixtures (load via Conformica -> Load package...):"
zip_fixture hostile hostile.zip                       # LCH-02b isolation probe SCO
zip_fixture selftest/suspend-resume session.zip       # full init -> suspend -> resume -> terminate
zip_fixture scorm12/minimal minimal.zip               # a minimal clean package
zip_fixture scorm12/background-files background-files.zip # LCH-01 a lesson that loads its own files in the background
zip_fixture scorm2004/multi-sco multi-sco.zip         # S20-07 3-SCO continue walk -> 3 sessions
zip_fixture scorm12/finish-on-close finish-on-close.zip # LCH-04 a lesson that saves and finishes as it closes
zip_fixture selftest/asks-to-leave asks-to-leave.zip  # LCH-04 a lesson that asks "Leave this page?"
