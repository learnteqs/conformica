#!/usr/bin/env bash
# Runs a built Conformica.app in the App Sandbox on a CI machine: opens a course with
# the File menu, saves its report as JSON and as HTML, and quits. Usage: test-sandbox.sh <Conformica.app>
#
# The copy it runs is signed for this machine only, with the Store version's sandbox
# entitlements. It types and clicks through System Events, so don't run it on a Mac
# that is in use, and it needs the Accessibility permission, which GitHub's machines have.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
app="$work/Conformica.app"
courses="$HOME/conformica-sandbox-test" # outside the app's container
report="$courses/selftest.report.json"
data="$HOME/Library/Containers/com.learnteq.conformica/Data"

fail() {
  echo "::error::$1"
  exit 1
}

# Apple refuses undocumented settings, so this one is only in the other versions (webrtc.rs).
! grep -q peerConnectionEnabled "$1/Contents/MacOS/conformica" || fail "The app was built without the feature mac-app-store."

mkdir -p "$courses"
rm -f "$courses"/selftest*
(cd "$here/../../fixtures/selftest/scorm12" && zip -qr "$courses/selftest.zip" .)
cp -R "$1" "$app"
codesign --force --sign - --entitlements "$here/entitlements.plist" "$app"

events() { osascript -e "tell application \"System Events\" to $1" >/dev/null; }
menu() {
  events "tell (first process whose unix id is $pid) to set frontmost to true"
  sleep 1
  events "tell (first process whose unix id is $pid) to click menu item \"$1\" of menu \"File\" of menu bar 1"
  sleep 3
}
go_to() { # in an open or save dialog: type a path, then press the default button
  events 'keystroke "g" using {command down, shift down}'
  sleep 2
  events "keystroke \"$1\""
  sleep 1
  events 'key code 36'
  sleep 2
  events 'key code 36'
}

open -n -F "$app"
sleep 8
pid="$(pgrep -f "$app/Contents/MacOS/conformica")" || fail "The app doesn't start in the sandbox."
[ -d "$data" ] || fail "The app doesn't run in the sandbox."

menu "Open package..."
go_to "$courses/selftest.zip"
sleep 8
menu "Export report as JSON..."
go_to "$courses"
sleep 3
[ -s "$report" ] || fail "No report was saved."
tier="$(plutil -extract verdict.tier raw "$report")"
[ "$tier" = conformant ] || fail "The self-test course reads $tier, not conformant."
menu "Export report as HTML..."
go_to "$courses"
sleep 3
grep -q "<html" "$courses/selftest.report.html" || fail "No HTML report was saved."

events 'keystroke "q" using command down'
sleep 3
! kill -0 "$pid" 2>/dev/null || fail "The app didn't quit."
[ -z "$(find "$data/tmp/conformica" -name 'pkg-*' 2>/dev/null)" ] || fail "The unpacked course is still there after quitting."
rm -rf "$courses" "$work"
echo "In the sandbox: started, ran a course ($tier), saved its report as JSON and HTML, quit and cleaned up."
