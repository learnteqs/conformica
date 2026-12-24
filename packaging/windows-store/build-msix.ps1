# Packs an already built conformica.exe into an MSIX for the Microsoft Store.
#
#   npm run tauri build -- --no-bundle
#   ./packaging/windows-store/build-msix.ps1 -Version 1.0.0 -IdentityName ... -Publisher ... -PublisherDisplayName ...
#
# Tauri's bundler makes .exe and .msi installers only, so this uses the Windows SDK's
# own tools. The package is not signed: the Store signs it after certification.
param(
  [Parameter(Mandatory)] [string] $Version,              # X.Y.Z; the Store reserves the fourth number
  [Parameter(Mandatory)] [string] $IdentityName,         # Partner Center: Package/Identity/Name
  [Parameter(Mandatory)] [string] $Publisher,            # Partner Center: Package/Identity/Publisher (CN=...)
  [Parameter(Mandatory)] [string] $PublisherDisplayName, # Partner Center: Package/Properties/PublisherDisplayName
  [string] $OutDir = "msix-out",
  [string] $SdkVersion = "10.0.26100.0"
)
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true

if ($Version -notmatch '^[1-9]\d*\.\d+\.\d+$') {
  throw "Version '$Version' must be three numbers and not start with 0, like 1.0.0."
}

$root = Resolve-Path "$PSScriptRoot/../.."
$exe = "$root/src-tauri/target/release/conformica.exe"
$sdk = "${env:ProgramFiles(x86)}/Windows Kits/10/bin/$SdkVersion/x64"
foreach ($needed in $exe, "$sdk/makeappx.exe", "$sdk/makepri.exe") {
  if (-not (Test-Path $needed)) { throw "Not found: $needed" }
}

New-Item -ItemType Directory -Force $OutDir | Out-Null
$work = Join-Path (Resolve-Path $OutDir) "work"
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
$layout = "$work/layout"
$assets = "$layout/Assets"
New-Item -ItemType Directory -Force $assets | Out-Null

Copy-Item $exe $layout
Copy-Item "$root/LICENSE" "$layout/LICENSE.txt"

# Tiles, drawn from the app icon. At 16 px the full icon blurs, so the simpler favicon
# is used there, as in icon.ico.
Push-Location $root
npx tauri icon src-tauri/icons/icon.svg -o "$work/icons" -p 24 -p 32 -p 44 -p 48 -p 50 -p 88 -p 100 -p 150 -p 256 -p 300
npx tauri icon site/favicon.svg -o "$work/icons" -p 16
Pop-Location
function Copy-Tile([int] $size, [string] $name) {
  Copy-Item "$work/icons/${size}x${size}.png" "$assets/$name.png"
}
Copy-Tile 50 "StoreLogo.scale-100"
Copy-Tile 100 "StoreLogo.scale-200"
Copy-Tile 150 "Square150x150Logo.scale-100"
Copy-Tile 300 "Square150x150Logo.scale-200"
Copy-Tile 44 "Square44x44Logo.scale-100"
Copy-Tile 88 "Square44x44Logo.scale-200"
# The taskbar and Start list use these; "unplated" stops Windows drawing its own tile behind.
foreach ($size in 16, 24, 32, 48, 256) {
  Copy-Tile $size "Square44x44Logo.targetsize-$size"
  Copy-Tile $size "Square44x44Logo.targetsize-${size}_altform-unplated"
  Copy-Tile $size "Square44x44Logo.targetsize-${size}_altform-lightunplated"
}

$manifest = Get-Content -Raw "$PSScriptRoot/AppxManifest.xml"
$values = @{
  Version = "$Version.0"; IdentityName = $IdentityName
  Publisher = $Publisher; PublisherDisplayName = $PublisherDisplayName
}
foreach ($key in $values.Keys) {
  $manifest = $manifest.Replace("`$($key)", [Security.SecurityElement]::Escape($values[$key]))
}
Set-Content -Encoding utf8 "$layout/AppxManifest.xml" $manifest

# The resource index is what makes Windows pick the right tile size. Its <packaging>
# section would split it per scale, which only works in a bundle, so it is removed.
$priConfig = "$work/priconfig.xml"
& "$sdk/makepri.exe" createconfig /cf $priConfig /dq en-US /o
$xml = [xml](Get-Content -Raw $priConfig)
$packaging = $xml.SelectSingleNode("/resources/packaging")
if ($packaging) { [void] $packaging.ParentNode.RemoveChild($packaging) }
$xml.Save($priConfig)
& "$sdk/makepri.exe" new /pr $layout /cf $priConfig /mn "$layout/AppxManifest.xml" /of "$layout/resources.pri" /o

$msix = Join-Path (Resolve-Path $OutDir) "Conformica_${Version}_x64.msix"
& "$sdk/makeappx.exe" pack /d $layout /p $msix /o
Remove-Item -Recurse -Force $work
Write-Output "Made $msix"
