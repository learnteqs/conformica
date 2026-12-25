# Privacy policy

_Last updated: 25 December 2026_

This policy covers the Conformica desktop app on Windows, macOS and Linux, from any source: the Microsoft Store, the Mac App Store, GitHub, Homebrew or your own build. Conformica is an open-source initiative by Learnteq Solutions.

**Conformica does not send your data anywhere.** It has no account, no telemetry, no advertising and no update check, and neither Learnteq Solutions nor anyone else receives anything from it.

## What the app uses, and where it stays

Everything below stays on your computer.

| What | Why | How long |
|---|---|---|
| The course package you open | To inspect and run it. It is unpacked into a temporary folder. | Deleted when you open another package or close the app. If the app crashes, it is deleted the next time the app starts. |
| The learner ID and name in the launch settings | To play the part of a learner for the course. They start with made-up values, and you can change them. | Held in memory until you close the app. |
| The calls and values that the course exchanges with the app | To show them to you and check them against the SCORM rules. | Held in memory until you open another package or close the app. |
| A list of up to ten recently opened packages: file path, name, format and last result. In the Mac App Store version also the data macOS needs to let the app open the file again. | So you can open them again quickly. | Kept in the app's settings folder until newer ones replace them or you delete the file. |
| Reports that you export | Because you asked for them. A report includes the package's name and what the course did, and can include the learner ID and name. | Kept where you save them, until you delete them. |

A course package is made by someone else. Conformica runs it with rules that are meant to stop it from connecting to the internet while you test it.

## The web view

Conformica shows its window with the web view that comes with your system: Microsoft Edge WebView2 on Windows, WebKit on macOS and Linux. The web view keeps its own cache on your computer. Microsoft updates WebView2 separately from Conformica, and WebView2 may send Microsoft diagnostic data under your Windows settings and the [Microsoft Privacy Statement](https://privacy.microsoft.com/privacystatement). Conformica does not receive that data.

## Your choices

There is nothing for us to show, correct or delete, because we hold nothing about you. To remove what is on your computer, delete your exported reports and uninstall the app. The Microsoft Store version's settings and cache go with it. After removing any other version, you can also delete the `com.learnteq.conformica` folders in your user profile's application data. The Mac App Store version keeps everything in one folder, `~/Library/Containers/com.learnteq.conformica`.

If you download Conformica, or report a problem on GitHub, the site you use (such as GitHub, the Microsoft Store or the Mac App Store) handles your data under its own privacy policy.

## Changes and contact

If a later version changes any of this, we will update this page in the same release. Its history is public in this repository. For questions, write to contact@learnteq.com.
