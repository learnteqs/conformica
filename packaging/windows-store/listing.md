# Microsoft Store listing

The text for each field in Partner Center, in the order of its submission pages. Keep it in step with the README when what the app supports changes.

The `windows-store` workflow sends the **Description** below with every update, so change it here and not in Partner Center. It takes "What's new in this version" from the changelog's opening paragraph for the version. The other fields stay as they are in Partner Center.

## Pricing and availability

- **Markets:** all
- **Audience:** public
- **Base price:** Free
- **Free trial:** none

## Properties

- **Category:** Developer tools
- **Subcategory:** Utilities
- **Privacy policy URL:** https://github.com/learnteqs/conformica/blob/main/PRIVACY.md
- **Website:** https://learnteqs.github.io/conformica/
- **Support contact:** contact@learnteq.com
- **Minimum hardware:** keyboard, mouse

## Store listing (English, United States)

**Product name:** Conformica

**Short description**

> Test SCORM 1.2 and SCORM 2004 course packages on your own computer. Conformica runs the course, shows every call it makes to the LMS, and tells you where it follows the standard and where it breaks it. Free, open source, and nothing is uploaded.

**Description** (the Store wants anything the app depends on named near the start)

> Conformica is a local-first conformance lab for e-learning content. Open a course package, watch every conversation it has with the learning management system (LMS), and see exactly where it follows the SCORM standard and where it breaks it.
>
> Conformica needs the Microsoft Edge WebView2 Runtime, which is part of Windows 11 and is already on most Windows 10 computers.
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
> SCORM 1.2 and SCORM 2004. The app does not run SCORM 2004 sequencing rules, and says so when a package uses them. xAPI, cmi5 and AICC are planned and are not supported yet.
>
> PRIVATE BY DESIGN
> Everything runs on your computer. There is no account, no upload and no telemetry, and the course runs with its internet access blocked.
>
> FREE AND OPEN SOURCE
> Conformica is free under the MIT licence. The source code is at github.com/learnteqs/conformica, where you can also report a problem or suggest an improvement.
>
> Conformica is an independent tool. It is not affiliated with or endorsed by ADL, and its report is not an official SCORM certification.

**Product features**

- Checks SCORM 1.2 and SCORM 2004 packages
- Live log of every call between the course and the LMS
- Live view of the course's data values
- Findings grouped by severity, each with its rule
- Editable test learner
- Courses with several lessons
- Reports as a web page or JSON
- Works offline, with no account

**Keywords** (at most seven): SCORM, SCORM 1.2, SCORM 2004, e-learning, conformance, course testing, LMS

**Copyright:** © 2026 Learnteq Solutions

**Additional license terms:** MIT License. https://github.com/learnteqs/conformica/blob/main/LICENSE

**Developed by:** Learnteq Solutions

### Images

Screenshots are PNG, at least 1366 × 768. One is required and four or more are recommended. They must show the version being submitted and only the made-up packages in `fixtures/`, never a real course.

1. A SCORM 1.2 course running, with the live call log. Caption: "Watch every call a course makes, as it happens."
2. A course with several lessons. Caption: "Walk through multi-lesson courses, one session per lesson."
3. The findings for a package that breaks rules. Caption: "See what breaks the standard, and which rule it breaks."
4. A saved report, open in a browser. Caption: "Save a report to share or to keep."

**1:1 app tile icon**, 300 × 300 (recommended): `npx tauri icon src-tauri/icons/icon.svg -o store-images -p 300`.

## Submission options

**Why the app needs `runFullTrust`** (at most 500 characters)

> Conformica is an ordinary Win32 desktop app (Tauri: Rust with a WebView2 window), packaged as an MSIX. It needs runFullTrust to run as a normal desktop app: to open the course package that the user picks or drops on the window, unpack it into a temporary folder, show it in WebView2, and save a report where the user chooses. It also runs a small server on 127.0.0.1 for its own use. It asks for no administrator rights and installs no drivers or services.

**Notes for certification**

> No account or sign-in is needed, and the app works offline.
>
> To test it, you need a SCORM course package, which is a .zip file with imsmanifest.xml at its top level. To make a small one, download the source code from https://github.com/learnteqs/conformica, open the folder fixtures/selftest/scorm12, select the files inside it and compress them to a .zip.
>
> 1. Start Conformica and choose Load package, or drop the .zip on the window.
> 2. The course runs in the middle of the window. Its calls appear in the log, and the result at the side.
> 3. Choose File > Export report as HTML... to save a report.
>
> The app requires the Microsoft Edge WebView2 Runtime.

## Age ratings

The questionnaire is the publisher's to answer. Facts that bear on it: the app is a utility and not a game; it has no content of its own beyond its interface; it has no chat, no sharing between users, no purchases, no advertising and no location use; it shows whatever course file the user opens from their own computer.
