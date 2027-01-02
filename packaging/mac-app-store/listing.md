# Mac App Store listing

The text for each field in App Store Connect. Keep it in step with the README when what the app supports changes. Apple's limits are in brackets.

## App information

- **Name** (30): Conformica
- **Subtitle** (30): SCORM course package tester
- **Primary category:** Developer Tools
- **Secondary category:** Education
- **Content rights:** the publisher's to answer. The app has no third-party content of its own; it shows the course file that the user opens.
- **License agreement:** Apple's standard one

## Pricing and availability

- **Price:** Free
- **Availability:** all countries and regions

## Version page

**Promotional text** (170)

> Open a SCORM package, watch every call it makes to the LMS, and see where it follows the standard and where it breaks it. Everything stays on your Mac.

**Description** (4,000)

> Conformica tests e-learning course packages on your own Mac. Open a SCORM package, watch every conversation it has with the learning management system (LMS), and see exactly where it follows the standard and where it breaks it.
>
> It is for anyone who builds, buys, sells or hosts e-learning and has to answer one question: will this package work, and does it follow the standard?
>
> WHAT IT DOES
> - Opens a SCORM .zip package, detects its version and checks its manifest.
> - Runs the course against an LMS built into the app, with a made-up learner whose details you can edit.
> - Shows every API call live, with its result and error code, and lets you search and filter them.
> - Shows the course's data values as they change, and which call changed them.
> - Follows courses with several lessons from one to the next.
> - Lists what it found by severity, with the rule behind each finding.
> - Saves a report as a web page or as JSON, to share or to keep.
>
> SUPPORTED STANDARDS
> SCORM 1.2 and SCORM 2004. The app does not run SCORM 2004 sequencing rules, and says so when a package uses them. It does not support xAPI, cmi5 or AICC.
>
> REQUIREMENTS
> A Mac with Apple silicon and macOS 12 or later.
>
> PRIVATE BY DESIGN
> Everything runs on your Mac. There is no account, no upload and no telemetry, and the course runs with its internet access blocked.
>
> OPEN SOURCE
> Conformica is open source under the MIT License. The source code is at github.com/learnteqs/conformica, where you can also report a problem or suggest an improvement.
>
> Conformica is an independent tool. It is not affiliated with or endorsed by ADL, and its report is not an official SCORM certification.

**Keywords** (100 bytes, commas without spaces)

> scorm,elearning,lms,course,package,validator,conformance,debug,inspect,training,imsmanifest,api

- **Support URL:** https://github.com/learnteqs/conformica/issues
- **Marketing URL:** https://learnteqs.github.io/conformica/
- **Copyright:** 2026 Learnteq Solutions

### Screenshots

PNG without transparency, 1440 × 900 (1280 × 800, 2560 × 1600 and 2880 × 1800 are accepted too), one to ten. They must show the version being submitted and only the made-up packages in `fixtures/`, never a real course.

1. A SCORM 1.2 course running, with the live call log.
2. A course with several lessons.
3. The findings for a package that breaks rules.

## App Privacy

- **Privacy policy URL:** https://github.com/learnteqs/conformica/blob/main/PRIVACY.md
- **Data collection:** the publisher's to answer. Apple counts data as collected when it leaves the device and is kept. The app sends nothing anywhere: no account, telemetry, advertising or update check.

## App Review information

**Attachment:** a small SCORM package, made from the files in `fixtures/selftest/scorm12` (select them and compress them to a `.zip`, with `imsmanifest.xml` at its top level).

**Sign-in required:** no

**Notes** (4,000 bytes)

> Conformica checks SCORM course packages (.zip files that a learning management system plays). No account or sign-in is needed, and the app works offline.
>
> To test it, use the attached package:
> 1. Open Conformica, choose File > Open package..., and choose the attached .zip (or drop it on the window).
> 2. The course runs in the middle of the window. Its calls to the LMS appear in the log below it, and the result, "Conformant", at the right.
> 3. Choose File > Export report as HTML... to save the report.
>
> Why the app needs its entitlements:
> - com.apple.security.files.user-selected.read-write: to read the package that the user picks and to save the report where the user chooses.
> - com.apple.security.files.bookmarks.app-scope: to open a package from the Recent list again after the app was restarted.
> - com.apple.security.network.client: WKWebView, which shows the app's window and the course, loads no content in the sandbox without it. The app makes no request to the internet, and the course is blocked from making any by a content security policy.
>
> The privacy policy is in the app under Conformica > Privacy Policy. The app has no in-app purchases, and it downloads no code.

## Age rating and export compliance

Both questionnaires are the publisher's to answer. Facts that bear on them:

- The app is a utility and not a game. It has no content of its own beyond its interface, no chat, no sharing between users, no purchases, no advertising, no web browsing and no location use. It shows whatever course file the user opens from their own Mac.
- The app doesn't encrypt anything and opens no encrypted connection. It uses SHA-256 to fingerprint a package. An encrypted `.zip` is refused, not decrypted.
