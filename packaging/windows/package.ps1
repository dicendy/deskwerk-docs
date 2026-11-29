<#
.SYNOPSIS
  Build, sign and package Deskwerk Docs for Windows.

.DESCRIPTION
  Produces, in $env:DIST (default: dist/release):
    deskwerk-docs-<version>-windows-<arch>.msi            installer (WiX v5), one dual-scope package: for the
                                                      current user by default, no admin rights (#39);
                                                      "Everyone on this computer" installs per machine
    deskwerk-docs-<version>-windows-<arch>-portable.zip   deskwerk-docs.exe + deskwerk-docs-cli.exe, the document icon,
                                                          the licence files and the bundled Language packs

  The binaries link the C runtime statically (+crt-static), so neither the MSI nor the portable
  zip needs the Visual C++ redistributable. Signing is delegated to sign.ps1 (skipped with a
  warning when no signing secrets are set).

  Needs: Rust (MSVC toolchain + the target), the Windows SDK (rc.exe, signtool.exe),
  and WiX v5 with its UI and Util extensions (installer dialogs, "Launch Deskwerk Docs" on finish):
    dotnet tool install --global wix --version 5.0.2
    wix extension add -g WixToolset.UI.wixext/5.0.2
    wix extension add -g WixToolset.Util.wixext/5.0.2

.EXAMPLE
  pwsh packaging/windows/package.ps1 -Arch x64
  pwsh packaging/windows/package.ps1 -Arch x86 -SkipBuild
  pwsh packaging/windows/package.ps1 -Arch arm64     # cross-compiled; needs the MSVC ARM64 build tools
#>
param(
  [ValidateSet('x64', 'x86', 'arm64')] [string] $Arch = 'x64',
  [switch] $SkipBuild
)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path

function Invoke-Native([string] $What, [scriptblock] $Block) {
  Write-Output "==> $What"
  & $Block
  if ($LASTEXITCODE -ne 0) { throw "$What failed with exit code $LASTEXITCODE" }
}

# The version lives in one place: [workspace.package] version in the root Cargo.toml.
$Version = $env:DESKWERK_DOCS_VERSION
if (-not $Version) {
  $inPkg = $false
  foreach ($line in Get-Content (Join-Path $Root 'Cargo.toml')) {
    if ($line -match '^\s*\[') { $inPkg = ($line.Trim() -eq '[workspace.package]'); continue }
    if ($inPkg -and $line -match '^\s*version\s*=\s*"([^"]+)"') { $Version = $Matches[1]; break }
  }
}
if (-not $Version) { throw 'could not read [workspace.package] version from Cargo.toml' }
# MSI ProductVersion is numeric (major.minor.build); pre-release tags are dropped there.
$MsiVersion = ($Version -split '-')[0]

$Target = switch ($Arch) { 'x64' { 'x86_64-pc-windows-msvc' } 'x86' { 'i686-pc-windows-msvc' } 'arm64' { 'aarch64-pc-windows-msvc' } }
$Dist = if ($env:DIST) { $env:DIST } else { Join-Path $Root 'dist\release' }
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'target' }
New-Item -ItemType Directory -Force -Path $Dist | Out-Null

if (-not $env:DESKWERK_DOCS_BUILD_SHA) { $env:DESKWERK_DOCS_BUILD_SHA = (git -C $Root rev-parse HEAD 2>$null) }
if (-not $env:DESKWERK_DOCS_BUILD_DATE) { $env:DESKWERK_DOCS_BUILD_DATE = (Get-Date).ToUniversalTime().ToString('yyyy-MM-dd') }

Write-Output "Deskwerk Docs $Version for Windows $Arch ($Target)"

if (-not $SkipBuild) {
  # Static CRT: no VC++ redistributable needed. Scoped to the target so host build scripts and
  # proc-macros are unaffected.
  $flagVar = 'CARGO_TARGET_' + ($Target.ToUpper() -replace '-', '_') + '_RUSTFLAGS'
  [Environment]::SetEnvironmentVariable($flagVar, '-C target-feature=+crt-static')
  # Fail the build (rather than warn) if the icon/VERSIONINFO can't be embedded.
  $env:DESKWERK_DOCS_REQUIRE_WINRES = '1'
  Invoke-Native "cargo build ($Target)" { cargo build --release --locked -p deskwerk-docs -p deskwerk-docs-cli --target $Target }
}

$Bin = Join-Path $TargetDir "$Target\release"

# Check both binaries' PE headers before packaging. Machine (COFF header) must match -Arch, so an
# x64 build can never ship labelled arm64. Subsystem (optional header): 2 = Windows GUI, 3 = console.
# The app must be GUI (no console window opens with it); the CLI must stay console so its output
# reaches the terminal.
function Get-PeHeader([string] $Path) {
  $bytes = [System.IO.File]::ReadAllBytes($Path)
  $pe = [BitConverter]::ToInt32($bytes, 0x3C)
  return @{ Machine = [BitConverter]::ToUInt16($bytes, $pe + 4); Subsystem = [BitConverter]::ToUInt16($bytes, $pe + 0x5C) }
}
$Machine = switch ($Arch) { 'x64' { 0x8664 } 'x86' { 0x14C } 'arm64' { 0xAA64 } }
foreach ($check in @(@('deskwerk-docs.exe', 2), @('deskwerk-docs-cli.exe', 3))) {
  $h = Get-PeHeader (Join-Path $Bin $check[0])
  if ($h.Machine -ne $Machine) { throw "$($check[0]) is for machine 0x$('{0:X}' -f $h.Machine), expected 0x$('{0:X}' -f $Machine) ($Arch)" }
  if ($h.Subsystem -ne $check[1]) { throw "$($check[0]) has PE subsystem $($h.Subsystem), expected $($check[1])" }
  Write-Output "ok $($check[0]): $Arch, PE subsystem $($h.Subsystem)"
}
$Stage = Join-Path $TargetDir "windows-package\$Arch"
Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Stage | Out-Null
Copy-Item (Join-Path $Bin 'deskwerk-docs.exe'), (Join-Path $Bin 'deskwerk-docs-cli.exe') $Stage

& (Join-Path $PSScriptRoot 'sign.ps1') (Join-Path $Stage 'deskwerk-docs.exe') (Join-Path $Stage 'deskwerk-docs-cli.exe')
# The document icon of the Word, RTF and ODT ProgIds (deskwerk-docs.wxs), installed next to the exe.
Copy-Item (Join-Path $Root 'assets\app-icon\document.ico') (Join-Path $Stage 'deskwerk-docs-document.ico')

# Required notices ship in every MSI, independently of optional craft-fonts.
$AppNotices = Join-Path $Stage 'app-notices'
New-Item -ItemType Directory -Force -Path $AppNotices | Out-Null
Copy-Item -LiteralPath (Join-Path $Root 'LICENSE-MIT'), (Join-Path $Root 'LICENSE-APACHE'), (Join-Path $Root 'NOTICE'), (Join-Path $Root 'ATTRIBUTION.md') -Destination $AppNotices
# The font pack (assets\webfonts) is built into deskwerk-docs.exe: ship its licences and manifest.
$FontPackLicences = Join-Path $AppNotices 'font-pack-licences'
New-Item -ItemType Directory -Force -Path $FontPackLicences | Out-Null
Copy-Item -Path (Join-Path $Root 'assets\webfonts\licenses\*.txt'), (Join-Path $Root 'assets\webfonts\manifest.tsv') -Destination $FontPackLicences

# ---- bundled Language packs ---------------------------------------------------------------------
# German and French spelling offline from the first start: craft-i18n's archives, unmodified and
# checked against packaging\language-packs.tsv (as packaging/language-packs.sh does elsewhere). The
# app seeds them into its font store from language-packs\ next to the exe (crates\engine\src\packs\bundled.rs).
$PacksRoot = Join-Path $Stage 'language-packs-root'
$Packs = Join-Path $PacksRoot 'language-packs'
$PackCache = Join-Path $TargetDir 'language-packs'
New-Item -ItemType Directory -Force -Path $Packs, $PackCache | Out-Null
$PackBase = 'https://github.com/storytold/craft-i18n/releases/download/language-packs-2/'
function Test-Pack([string] $Path, [string] $Sha, [int64] $Size) {
  return (Test-Path -LiteralPath $Path) -and ((Get-Item -LiteralPath $Path).Length -eq $Size) -and
    ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant() -eq $Sha)
}
foreach ($line in Get-Content (Join-Path $Root 'packaging\language-packs.tsv')) {
  if (-not $line.Trim() -or $line.StartsWith('#')) { continue }
  $locale, $sha, $size = $line -split "`t"
  $cached = Join-Path $PackCache "$locale.tar.zst"
  if (-not (Test-Pack $cached $sha $size)) {
    $part = "$cached.part"
    Invoke-WebRequest -Uri "$PackBase$locale.tar.zst" -OutFile $part -MaximumRetryCount 5 -RetryIntervalSec 5
    if (-not (Test-Pack $part $sha $size)) {
      Remove-Item -Force $part
      throw "$locale.tar.zst is not the pinned archive (expected $size bytes, sha256 $sha)"
    }
    Move-Item -Force $part $cached
  }
  Copy-Item -LiteralPath $cached -Destination $Packs
}
Copy-Item -LiteralPath (Join-Path $Root 'packaging\language-packs-README.txt') -Destination (Join-Path $Packs 'README.txt')

# ---- font notices for the MSI ------------------------------------------------------------------
# The portable ZIP already carries these notices; stage the complete files before MSI creation too.
$Docs = Join-Path $Stage 'font-licences'
New-Item -ItemType Directory -Force -Path $Docs | Out-Null
$HasCraftFontLicences = 0
if ($env:CRAFT_FONTS_DIR) {
  foreach ($ofl in Get-ChildItem -Path (Join-Path $env:CRAFT_FONTS_DIR 'fonts\*\OFL.txt') -File -ErrorAction SilentlyContinue) {
    Copy-Item -LiteralPath $ofl.FullName -Destination (Join-Path $Docs "OFL-$($ofl.Directory.Name).txt")
    $HasCraftFontLicences = 1
  }
}
# ---- end font notices for the MSI --------------------------------------------------------------

# ---- MSI ---------------------------------------------------------------------------------------
# The installer shows no licence page (installer-ui.wxi): the licence texts are installed as plain
# files next to the app (app-notices above).

# One MSI from one dual-scope source (see deskwerk-docs.wxs and install-policy.wxi): per user by default into
# %LOCALAPPDATA%\Programs\Deskwerk\Docs (#39), per machine into Program Files\Deskwerk on request.
# The plain name is the one every sibling app, the launcher and the shared windows-arm64 workflow expect.
$Msi = Join-Path $Dist "deskwerk-docs-$Version-windows-$Arch.msi"
Invoke-Native "wix build" {
  wix build (Join-Path $PSScriptRoot 'deskwerk-docs.wxs') -arch $Arch `
    -ext WixToolset.UI.wixext -ext WixToolset.Util.wixext `
    -d "Version=$MsiVersion" -d "BinDir=$Stage" -d "IconPath=$(Join-Path $Root 'assets\app-icon\deskwerk-docs.ico')" `
    -d "AppNoticesDir=$AppNotices" -d "DocsDir=$Docs" -d "HasCraftFontLicences=$HasCraftFontLicences" -d "Scope=perUserOrMachine" `
    -d "LanguagePacksDir=$PacksRoot" `
    -o $Msi
}
# Check the compiled scope, path and registration contract before signing.
$shell = (Get-Process -Id $PID).Path
& $shell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'check-install-policy.ps1') -MsiPath $Msi
if ($LASTEXITCODE -ne 0) { throw "Compiled installer policy failed for $Msi." }
# wix writes its debug symbols (.wixpdb) next to the MSI; keep them out of the release assets.
Remove-Item -Force -ErrorAction SilentlyContinue ([IO.Path]::ChangeExtension($Msi, '.wixpdb'))
& (Join-Path $PSScriptRoot 'sign.ps1') $Msi

# ---- portable zip ------------------------------------------------------------------------------
$Portable = Join-Path $TargetDir "windows-package\deskwerk-docs-$Version-windows-$Arch-portable"
Remove-Item -Recurse -Force $Portable -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Portable | Out-Null
Copy-Item (Join-Path $Stage '*.exe') $Portable
Copy-Item (Join-Path $Stage 'deskwerk-docs-document.ico') $Portable
foreach ($f in 'README.md', 'LICENSE', 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'ATTRIBUTION.md') {
  $p = Join-Path $Root $f
  if (Test-Path $p) { Copy-Item $p $Portable }
}
# Builds made with craft-fonts (CRAFT_FONTS_DIR) embed its fonts: ship their licences.
if ($env:CRAFT_FONTS_DIR) {
  foreach ($ofl in Get-ChildItem -Path (Join-Path $env:CRAFT_FONTS_DIR 'fonts\*\OFL.txt') -ErrorAction SilentlyContinue) {
    Copy-Item $ofl.FullName (Join-Path $Portable "OFL-$($ofl.Directory.Name).txt")
  }
}
Copy-Item -Recurse -Path $FontPackLicences -Destination $Portable
Copy-Item -Recurse -Path $Packs -Destination $Portable
$Zip = Join-Path $Dist "deskwerk-docs-$Version-windows-$Arch-portable.zip"
Remove-Item -Force $Zip -ErrorAction SilentlyContinue
Compress-Archive -Path $Portable -DestinationPath $Zip

# Smoke-test the CLI when this machine can run it. An ARM64 build made on an x64 runner can't run
# here; .github/workflows/windows-arm64.yml installs and runs it on ARM64 instead.
$HostArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
if ($Arch -ne 'arm64' -or $HostArch -eq 'arm64') {
  Invoke-Native 'deskwerk-docs-cli --version' { & (Join-Path $Stage 'deskwerk-docs-cli.exe') --version }
} else {
  Write-Output "skipping deskwerk-docs-cli --version: an $Arch build doesn't run on this $HostArch machine"
}
Get-Item $Msi, $Zip | Format-Table Name, Length
