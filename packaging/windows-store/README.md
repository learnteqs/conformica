# Microsoft Store package

The Store signs MSIX packages for free, so people can install Conformica on Windows without a SmartScreen warning. An `.exe` or `.msi` sent to the Store would have to be signed with our own certificate, and Tauri's bundler makes only those two. So the MSIX is made here with the Windows SDK's own tools.

| File | What it is |
|---|---|
| `AppxManifest.xml` | The package manifest, as a template |
| `build-msix.ps1` | Packs an already built `conformica.exe` into an MSIX |
| `test-msix.ps1` | Installs the package on a CI machine, starts the app, closes it and removes it |
| `listing.md` | The text for the Store page and the submission form |

`.github/workflows/windows-store.yml` runs the two scripts and then `scripts/windows-store-submit.mjs`, which sends the package to Microsoft. It is separate from the release workflow.

## Sending an update to the Store

Publishing a GitHub release that isn't a pre-release does it. The workflow builds the package from the release's tag and sends it through [Microsoft's Store submission API](https://learn.microsoft.com/windows/uwp/monetize/manage-app-submissions). Microsoft certifies it, signs it and puts it live. If the API refuses it, the run fails and says why; if certification fails, Microsoft writes to the account's contact.

The update takes three things from this repository, and keeps everything else as it is in Partner Center:

| In the Store | Where it comes from |
|---|---|
| Package | the release's tag |
| "What's new in this version" | the opening paragraph of the version's section in `CHANGELOG.md`, so every section needs one |
| Description | `listing.md` |

To send a version by hand, open **Actions → windows-store → Run workflow** on `main` and enter a released version. With **Send it to Microsoft** unticked, the run only makes the package and checks the connection. The package is also on the run's page as **conformica-msix-store**.

- A version that the Store already has, or an older one, is not sent.
- **An update that is already open in Partner Center stops the run.** Submit or delete the draft there, or wait for certification, and run it again.
- **Don't edit an update that the workflow sent.** Microsoft then no longer accepts changes to it through the API. Pictures and other fields can be changed in Partner Center after it is live.

## Setting it up, once

The workflow signs in with a Microsoft Entra application that belongs to the Store account.

1. In Partner Center, under **Account settings → Tenants**, associate the organisation's Microsoft Entra ID.
2. Under **Account settings → User management → Microsoft Entra applications**, create an application with the **Manager** role, and add a key to it.
3. In GitHub, add three secrets to the `release` environment: `MICROSOFT_STORE_TENANT_ID`, `MICROSOFT_STORE_CLIENT_ID` and `MICROSOFT_STORE_CLIENT_SECRET` (the key). If the environment limits which branches and tags may use it, allow `main` and `v*` tags.

Until they are there, the workflow makes the package and sends nothing. The key expires on the date that Partner Center shows beside it. Add a new one before then and replace `MICROSOFT_STORE_CLIENT_SECRET`.

## What is different in the packaged app

- **"Open With":** the Tools menu item is refused here, with the reason. It would register the path of the package's program folder, which changes with every update.
- **Settings and cache:** Windows keeps new files in the user's AppData in the package's own folder, and removes them when the app is uninstalled.
- **WebView2:** the package can't install the runtime as the setup files do. Windows 11 includes it, and most Windows 10 computers have it already. The listing says that the app needs it.
- **Updates:** they come from the Store.
