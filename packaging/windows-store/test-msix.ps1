# Installs an MSIX on a CI machine, starts the app, checks that its window opens and
# that it closes cleanly, then removes it.
#
# Windows installs only signed packages, so this signs a COPY with a certificate made
# for the run. It adds that certificate to the machine's trusted list and needs admin
# rights, so run it only on a throwaway machine.
param([Parameter(Mandatory)] [string] $Msix, [string] $SdkVersion = "10.0.26100.0")
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true

$work = Join-Path ([IO.Path]::GetTempPath()) "conformica-msix-test"
New-Item -ItemType Directory -Force $work | Out-Null
$copy = "$work/signed.msix"
Copy-Item $Msix $copy

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $copy))
$reader = [IO.StreamReader]::new($zip.GetEntry("AppxManifest.xml").Open())
$identity = ([xml]$reader.ReadToEnd()).Package.Identity
$reader.Dispose(); $zip.Dispose()

$cert = New-SelfSignedCertificate -Type Custom -Subject $identity.Publisher -KeyUsage DigitalSignature `
  -CertStoreLocation Cert:\CurrentUser\My `
  -TextExtension "2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}"
Export-Certificate -Cert $cert -FilePath "$work/test.cer" | Out-Null
Import-Certificate "$work/test.cer" -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
$signtool = "${env:ProgramFiles(x86)}/Windows Kits/10/bin/$SdkVersion/x64/signtool.exe"
& $signtool sign /fd SHA256 /sha1 $cert.Thumbprint $copy

Add-AppxPackage $copy
$package = Get-AppxPackage $identity.Name
try {
  Start-Process "shell:AppsFolder\$($package.PackageFamilyName)!Conformica"
  $app = $null
  foreach ($attempt in 1..30) {
    Start-Sleep 1
    $app = Get-Process conformica -ErrorAction SilentlyContinue | Where-Object MainWindowTitle -eq "Conformica"
    if ($app) { break }
  }
  if (-not $app) { throw "The Conformica window did not open within 30 seconds." }
  if (-not $app.Path.StartsWith($package.InstallLocation)) { throw "Started from $($app.Path), not from the package." }
  [void] $app.CloseMainWindow()
  if (-not $app.WaitForExit(15000)) { throw "Conformica did not close within 15 seconds." }
  Write-Output "Installed, opened and closed $($package.PackageFullName)"
} finally {
  Get-Process conformica -ErrorAction SilentlyContinue | Stop-Process -Force
  Remove-AppxPackage $package.PackageFullName
}
