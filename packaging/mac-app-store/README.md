# Mac App Store package

The Mac App Store takes a `.pkg`, signed with two certificates of its own, with an app that runs in Apple's App Sandbox. The `.dmg` on the releases page is neither, so the Store version is made here from the same code. The normal release doesn't change.

The Store version is for Macs with Apple silicon only, with macOS 12 or later. Apple allows that if the app requires at least macOS 12 and has never supported Intel Macs in the Store. The `.dmg` stays universal. Intel support could be added to the Store version later, but not taken away again.

| File | What it is |
|---|---|
| `tauri.conf.json` | What the Store build adds to the app's normal configuration |
| `entitlements.plist` | What the app may do in the sandbox, each with its reason |
| `test-sandbox.sh` | Runs the app in the sandbox on a CI machine: opens a course, saves a report, quits |
| `build-pkg.sh` | Signs the app and packs it into the `.pkg` |
| `listing.md` | The text for the Store page and the submission form |

`.github/workflows/mac-app-store.yml` runs the two scripts. It uploads nothing to Apple.

## Once: certificates, profile and secrets

In [Certificates, Identifiers & Profiles](https://developer.apple.com/account/resources), as the Account Holder or an Admin:

1. Register the App ID `com.learnteq.conformica` (explicit, no capabilities).
2. Make an **Apple Distribution** and a **Mac Installer Distribution** certificate, and export both with their private keys from Keychain Access into one `.p12` file with a password.
3. Make a **Mac App Store Connect** profile for the App ID and the Apple Distribution certificate, and download it.

In GitHub, under **Settings → Environments → release**, add three secrets:

| Secret | Value |
|---|---|
| `MAC_APP_STORE_CERTIFICATE` | The `.p12` file as base64 (`base64 -i certificates.p12 \| pbcopy`) |
| `MAC_APP_STORE_CERTIFICATE_PASSWORD` | Its password |
| `MAC_APP_STORE_PROVISIONING_PROFILE` | The profile as base64 |

The `APPLE_*` secrets next to them are for the normal release. The certificates and the profile expire; a new profile is needed with each new Apple Distribution certificate.

## For each version

1. In App Store Connect, add the version with the number of the GitHub release that has the same code.
2. In GitHub, open **Actions → mac-app-store → Run workflow** and enter that number.
3. When the run is done, download **conformica-mac-app-store** from its page, unzip it, and send the `.pkg` with Apple's [Transporter](https://apps.apple.com/app/transporter/id1450874784) app. No API key is needed.
4. When Apple has processed the build, choose it on the version's page and submit it for review.

A build can be sent only once. To send a version again, run the workflow again: each run has its own build number (`CFBundleVersion`).

## What is different in the sandbox

- **Files:** the app can read only what the user picks, drops on the window or opens it with, and can write only where the user saves a report. The unpacked course, the recent list and the web view's cache are in the app's own container.
- **Recent packages:** the app keeps a bookmark from macOS with each entry, because the path alone gives no access after a restart (`src-tauri/src/mac.rs`).
- **Network:** WKWebView stays blank without the outgoing network entitlement, even for the app's own files. A course's requests, pictures, scripts and pages can't reach the internet, as in every version.
- **WebRTC:** the other macOS version turns it off with a WebKit setting that Apple doesn't document. This one is built without it and removes the feature from every page and frame with a script, which is the weaker of the two (`src-tauri/src/webrtc.rs`).
- **Local server:** the app doesn't start it here. SCORM doesn't use it, listening needs an entitlement of its own, and Apple refuses entitlements without a use. Bring it back, with `com.apple.security.network.server`, when xAPI and cmi5 need it.
- **Updates:** they come from the Store.
