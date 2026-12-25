#!/usr/bin/env bash
# Signs a built Conformica.app for the Mac App Store and packs it into a .pkg.
# Usage: build-pkg.sh <Conformica.app> <output.pkg>
#
# Reads from the environment:
#   CERTIFICATE           base64 of a .p12 with both certificates and their private keys:
#                         "Apple Distribution" (signs the app) and
#                         "Mac Installer Distribution" (signs the .pkg)
#   CERTIFICATE_PASSWORD  the .p12's password
#   PROVISIONING_PROFILE  base64 of the "Mac App Store Connect" provisioning profile
#
# It works on a copy of the app, and in a keychain of its own that it deletes at the end.
set -euo pipefail

app="$1"
pkg="$2"
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
keychain="$work/store.keychain-db"
search_list=()
while read -r entry; do search_list+=("$entry"); done < <(security list-keychains -d user | tr -d '"')
cleanup() {
  security list-keychains -d user -s "${search_list[@]}"
  security delete-keychain "$keychain" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

fail() {
  echo "::error::$1" >&2
  exit 1
}

for name in CERTIFICATE CERTIFICATE_PASSWORD PROVISIONING_PROFILE; do
  [ -n "${!name:-}" ] || fail "$name is empty. Are the three MAC_APP_STORE secrets set? See packaging/mac-app-store/README.md."
done

# The profile says which team and app the package is for.
printf '%s' "$PROVISIONING_PROFILE" | base64 -D > "$work/embedded.provisionprofile"
security cms -D -i "$work/embedded.provisionprofile" -o "$work/profile.plist" 2>/dev/null ||
  fail "The provisioning profile can't be read. Copy it into the secret again."
profile() { /usr/libexec/PlistBuddy -c "Print :$1" "$work/profile.plist"; }
team="$(profile TeamIdentifier:0)"
app_id="$(profile Entitlements:com.apple.application-identifier)"
bundle_id="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist")"
[ "$app_id" = "$team.$bundle_id" ] ||
  fail "The provisioning profile is for $app_id, and this app is $team.$bundle_id."
if profile ProvisionedDevices >/dev/null 2>&1; then
  fail "The provisioning profile is for testing on named devices. Make one of the type Mac App Store Connect."
fi

keychain_password="$(uuidgen)"
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
security list-keychains -d user -s "$keychain" "${search_list[@]}" # codesign looks only there
printf '%s' "$CERTIFICATE" | base64 -D > "$work/certificates.p12"
security import "$work/certificates.p12" -k "$keychain" -P "$CERTIFICATE_PASSWORD" \
  -T /usr/bin/codesign -T /usr/bin/productbuild >/dev/null ||
  fail "The certificate file can't be opened. Check that the password secret belongs to it."
security set-key-partition-list -S apple-tool:,apple: -s -k "$keychain_password" "$keychain" >/dev/null

# The certificates by their names, which also start this way on Apple's older types.
identity() { # <what it is> <name pattern>
  local hash
  hash="$(security find-identity "$keychain" | grep -E "\"($2): " | head -1 | awk '{print $2}' || true)"
  [ -n "$hash" ] || fail "The certificate file has no $1 certificate with its private key. Export both certificates into one file."
  echo "$hash"
}
app_identity="$(identity 'Apple Distribution' 'Apple Distribution|3rd Party Mac Developer Application')"
installer_identity="$(identity 'Mac Installer Distribution' '3rd Party Mac Developer Installer|Mac Installer Distribution')"

# The profile must name the certificate that signs the app, or Apple refuses the upload.
count=0
while /usr/libexec/PlistBuddy -x -c "Print :DeveloperCertificates:$count" "$work/profile.plist" 2>/dev/null |
  sed -n '/<data>/,/<\/data>/p' | grep -v 'data>' | base64 -D > "$work/certificate.der" && [ -s "$work/certificate.der" ]; do
  [ "$(shasum "$work/certificate.der" | awk '{print toupper($1)}')" != "$app_identity" ] || matched=yes
  count=$((count + 1))
done
[ "${matched:-}" = yes ] ||
  fail "The provisioning profile was made for another certificate than the Apple Distribution one in the file. Edit the profile, choose that certificate and download it again."

# The sandbox entitlements, plus the two that tie the app to the team.
cp "$here/entitlements.plist" "$work/entitlements.plist"
plutil -insert 'com\.apple\.application-identifier' -string "$app_id" "$work/entitlements.plist"
plutil -insert 'com\.apple\.developer\.team-identifier' -string "$team" "$work/entitlements.plist"

signed="$work/Conformica.app"
cp -R "$app" "$signed"
cp "$work/embedded.provisionprofile" "$signed/Contents/embedded.provisionprofile"
xattr -cr "$signed" # Apple refuses files that carry the download flag
codesign --force --sign "$app_identity" --keychain "$keychain" \
  --entitlements "$work/entitlements.plist" "$signed"
codesign --verify --strict --verbose=2 "$signed"
codesign --display --entitlements - --xml "$signed" 2>/dev/null | plutil -p -

mkdir -p "$(dirname "$pkg")"
productbuild --component "$signed" /Applications --sign "$installer_identity" \
  --keychain "$keychain" "$pkg"
pkgutil --check-signature "$pkg" || true # its exit code also covers trust, which is Apple's to judge
echo "Made $pkg"
