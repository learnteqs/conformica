# Publishing to winget

winget is the package manager that comes with Windows. Its public list is the
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) repository: each
version of an app is three small files there, added by pull request. Once Microsoft
has merged ours, Conformica installs with:

```
winget install Learnteq.Conformica
```

## After each full release

Do this once the release is **published**; the files carry its download address and
checksum. Skip alphas and betas.

1. **Make the files.** Actions → **winget** → **Run workflow**, with the version
   (e.g. `1.0.0`). The run fills in [`packaging/winget/`](../packaging/winget), checks
   the result with winget, scans the installer with Microsoft Defender, and installs and
   uninstalls Conformica on a Windows machine.
2. **Download `winget-<version>`** from the bottom of the finished run and unzip it. It
   holds a folder called `Learnteq`.
3. **Upload the folder** to `manifests/l/` in your own fork of winget-pkgs: open
   `https://github.com/<your account>/winget-pkgs/upload/master/manifests/l` and drag
   `Learnteq` in. Update the fork first (**Sync fork**) if it isn't new.
4. **Open the pull request** against `microsoft/winget-pkgs`, titled
   `New package: Learnteq.Conformica version 1.0.0` the first time and
   `New version: Learnteq.Conformica version <version>` after that. One version per pull
   request, and nothing but the three files.

Microsoft's checks report on the pull request. The first time, a bot also asks for
Microsoft's contributor agreement. If a check fails, its label is explained in the
[validation failure guide](https://github.com/microsoft/winget-pkgs/blob/master/doc/ValidationFailureGuide.md).

## Why it is set up this way

- **The setup `.exe`, not the `.msi`.** The `.exe` installs for the current user and
  needs no administrator rights. The `.msi` installs for the whole machine, so it does,
  and it can't carry a pre-release version number.
- **The installer isn't signed.** winget-pkgs has no signing rule, but every installer is
  virus-scanned and run on a test machine, and a new unsigned file is more likely to be
  held up there. If that happens, `Validation-Defender-Error` and
  `Binary-Validation-Error` are answered by
  [sending the file to Microsoft](https://www.microsoft.com/wdsi/filesubmission) as a
  false positive.
- **By hand, not automatic.** A workflow could open the pull request too, with
  [WinGet Releaser](https://github.com/vedantmgoyal9/winget-releaser) or
  [wingetcreate](https://github.com/microsoft/winget-create), once a first version is
  listed. Both need a classic personal access token with the `public_repo` scope, which
  can write to every public repository its account can write to. Releases are too rare to
  be worth keeping one.
