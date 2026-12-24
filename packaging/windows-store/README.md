# Microsoft Store package

The Store signs MSIX packages for free, so people can install Conformica on Windows without a SmartScreen warning. An `.exe` or `.msi` sent to the Store would have to be signed with our own certificate, and Tauri's bundler makes only those two. So the MSIX is made here with the Windows SDK's own tools.

| File | What it is |
|---|---|
| `AppxManifest.xml` | The package manifest, as a template |
| `build-msix.ps1` | Packs an already built `conformica.exe` into an MSIX |
| `test-msix.ps1` | Installs the package on a CI machine, starts the app, closes it and removes it |
| `listing.md` | The text for the Store page and the submission form |

`.github/workflows/windows-store.yml` runs the two scripts. It is separate from the release workflow, and it does not publish anything.

## Making a package for the Store

1. In Partner Center, open the app's **Product identity** page. It shows three values: `Package/Identity/Name`, `Package/Identity/Publisher` and `Package/Properties/PublisherDisplayName`.
2. In GitHub, open **Actions → windows-store → Run workflow**. Enter the version and the three values exactly as shown, capitals and punctuation included.
3. When the run is done, download **conformica-msix-store** from the run's page and unzip it. Upload the `.msix` on the submission's **Packages** page. It is not signed, and that is right: the Store signs it.

Use the version of the GitHub release with the same code. The Store accepts an update only if its version is higher than the last one.

## What is different in the packaged app

- **"Open With":** the Tools menu item is refused here, with the reason. It would register the path of the package's program folder, which changes with every update.
- **Settings and cache:** Windows keeps new files in the user's AppData in the package's own folder, and removes them when the app is uninstalled.
- **WebView2:** the package can't install the runtime as the setup files do. Windows 11 includes it, and most Windows 10 computers have it already. The listing says that the app needs it.
- **Updates:** they come from the Store.
