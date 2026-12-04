<#
.SYNOPSIS
  Build the files of the local update test stand (README.md here): three versions of the app,
  each as an MSI and a Setup.exe, built with a test update configuration, plus signed test
  catalogs for the scenarios.

.DESCRIPTION
  Run from the repository root on Windows, with everything packaging/windows/package.ps1 needs.
  The MSIs are unsigned unless sign.ps1 finds signing secrets; the stand configuration
  (`allowUnsigned: true`) accepts that. It uses a fresh test catalog key and serves
  from https://localhost:5443/. Never ship these builds: their configuration is refused by the
  release workflow and they trust only the test key in the output.

  Output, in -Out (default dist\stand):
    config.json                      the embedded update configuration
    keys\                            the test catalog key pair (test only) and a second, wrong key
    server\<productId>\pilot\catalog.json   the first scenario's catalog (01), served as is
    server\<productId>\packages\...         the MSIs the catalogs point to
    catalogs\NN-*.json               every scenario's catalog, copied over pilot\catalog.json in turn
    setup\                           the Setup.exe of each version (first install)
    tools\deskwerk-update-tool.exe   for new catalogs on the stand machine

.EXAMPLE
  pwsh crates/update/stand/build-stand.ps1 -App docs
#>
param(
  [Parameter(Mandatory = $true)] [ValidateSet('docs', 'sheets')] [string] $App,
  [string] $Out = 'dist\stand',
  [string[]] $Versions = @('0.90.1', '0.90.2', '0.90.3')
)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
Set-Location $Root

# Output goes to the host, so functions return only what they return.
function Invoke-Native([string] $What, [scriptblock] $Block) {
  Write-Host "==> $What"
  & $Block | Out-Host
  if ($LASTEXITCODE -ne 0) { throw "$What failed with exit code $LASTEXITCODE" }
}

$Title = (Get-Culture).TextInfo.ToTitleCase($App)
$ProductId = "pro.winapps.deskwerk.$App"
$Exe = "deskwerk-$App.exe"
$InstallDirKey = if ($App -eq 'docs') { 'Software\DeskwerkDocs' } else { 'Software\Deskwerk\Sheets' }
$Wxs = Get-Content -Raw (Join-Path $Root "packaging\windows\deskwerk-$App.wxs")
if ($Wxs -notmatch 'UpgradeCode="([0-9A-Fa-f-]{36})"') { throw "no UpgradeCode in deskwerk-$App.wxs" }
$UpgradeCode = '{' + $Matches[1].ToUpperInvariant() + '}'

$Out = [IO.Path]::GetFullPath((Join-Path $Root $Out))
Remove-Item -Recurse -Force $Out -ErrorAction SilentlyContinue
$Keys = Join-Path $Out 'keys'
$Server = Join-Path $Out "server\$ProductId"
$Catalogs = Join-Path $Out 'catalogs'
$Setups = Join-Path $Out 'setup'
$Tools = Join-Path $Out 'tools'
$Work = Join-Path $Out 'work'
foreach ($d in $Keys, $Server, (Join-Path $Server 'pilot'), $Catalogs, $Setups, $Tools, $Work) { New-Item -ItemType Directory -Force -Path $d | Out-Null }

# ---- the tool, keys and configuration ----------------------------------------------------------
Invoke-Native 'cargo build deskwerk-update-tool' { cargo build --locked --release -p deskwerk-update --bin deskwerk-update-tool }
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'target' }
Copy-Item (Join-Path $TargetDir 'release\deskwerk-update-tool.exe') $Tools
$Tool = Join-Path $Tools 'deskwerk-update-tool.exe'

$Private = Join-Path $Keys 'stand-1.p8.pem'
$Public = Join-Path $Keys 'stand-1.pub.pem'
Invoke-Native 'keygen' { & $Tool keygen --private $Private --public $Public }
Invoke-Native 'keygen (wrong key)' { & $Tool keygen --private (Join-Path $Keys 'wrong.p8.pem') --public (Join-Path $Keys 'wrong.pub.pem') }

$Config = Join-Path $Out 'config.json'
$cfg = [ordered]@{
  productId       = $ProductId
  appName         = "Deskwerk $Title"
  exeName         = $Exe
  baseUrl         = "https://localhost:5443/$ProductId/"
  channel         = 'pilot'
  minWindowsBuild = 17763
  installDirKey   = $InstallDirKey
  upgradeCodes    = [ordered]@{ x64 = $UpgradeCode }
  keys            = [ordered]@{ 'stand-1' = ((Get-Content -Raw $Public) -replace "`r", '') }
  publishers      = @()
  test            = $true
  allowUnsigned   = $true
}
[IO.File]::WriteAllText($Config, ($cfg | ConvertTo-Json -Depth 5))
Invoke-Native 'check-config' { & $Tool check-config $Config }

# ---- one build per version ---------------------------------------------------------------------
$CargoToml = Join-Path $Root 'Cargo.toml'
$OriginalToml = [IO.File]::ReadAllText($CargoToml)
$OriginalLock = [IO.File]::ReadAllText((Join-Path $Root 'Cargo.lock'))
$Msis = @{}
try {
  foreach ($v in $Versions) {
    $section = $false
    $lines = foreach ($line in $OriginalToml -split "`n") {
      if ($line -match '^\s*\[') { $section = ($line.Trim() -eq '[workspace.package]') }
      elseif ($section -and $line -match '^\s*version\s*=') { $line = "version = `"$v`"" }
      $line
    }
    [IO.File]::WriteAllText($CargoToml, ($lines -join "`n"))
    Invoke-Native "cargo update --workspace ($v)" { cargo update --workspace }

    $dist = Join-Path $Work $v
    $env:DIST = $dist
    $env:DESKWERK_UPDATE_CONFIG = $Config
    pwsh -NoProfile -File (Join-Path $Root 'packaging\windows\package.ps1') -Arch x64
    if ($LASTEXITCODE -ne 0) { throw "package.ps1 failed for $v" }

    $msi = Get-Item (Join-Path $dist "deskwerk-$App-$v-windows-x64.msi")
    $packages = Join-Path $Server "packages\$v"
    New-Item -ItemType Directory -Force -Path $packages | Out-Null
    Copy-Item $msi.FullName $packages
    Copy-Item (Join-Path $dist "deskwerk-$App-setup-$v-windows-x64.exe") $Setups
    $Msis[$v] = Join-Path $packages $msi.Name
    Invoke-Native "package-info $v" { & $Tool package-info $Msis[$v] }
  }
} finally {
  [IO.File]::WriteAllText($CargoToml, $OriginalToml)
  [IO.File]::WriteAllText((Join-Path $Root 'Cargo.lock'), $OriginalLock)
  Remove-Item Env:\DIST, Env:\DESKWERK_UPDATE_CONFIG -ErrorAction SilentlyContinue
}

# ---- catalogs ----------------------------------------------------------------------------------
function Url([string] $v) { "packages/$v/" + (Split-Path -Leaf $Msis[$v]) }
function New-Catalog([string] $Name, [int] $ReleaseId, [string] $Version, [string] $Msi, [string] $Url, [string[]] $Extra = @(), [string] $Key = $Private) {
  $manifest = Join-Path $Work "$Name.manifest.json"
  $catalog = Join-Path $Catalogs "$Name.json"
  $notes = @('--note', "en=Test update to $Version.", '--note', "ru=Тестовое обновление до $Version.", '--note', "de=Testaktualisierung auf $Version.", '--note', "fr=Mise a jour de test vers $Version.")
  Invoke-Native "manifest $Name" { & $Tool manifest --config $Config --release-id $ReleaseId --version $Version --package "x64=$Msi=$Url" @notes @Extra --out $manifest }
  Invoke-Native "sign $Name" { & $Tool sign --key $Key --key-id stand-1 --payload $manifest --out $catalog }
  return $catalog
}

$v1, $v2, $v3 = $Versions
# 01: an optional update from the first to the second version.
$c01 = New-Catalog '01-optional' 10 $v2 $Msis[$v2] (Url $v2)
# 02: an older releaseId after 01 was seen: refused as a rollback, nothing offered.
New-Catalog '02-rollback' 5 $v2 $Msis[$v2] (Url $v2) | Out-Null
# 03: signed with a key the app does not trust (same key id): refused.
New-Catalog '03-wrong-key' 11 $v3 $Msis[$v3] (Url $v3) -Key (Join-Path $Keys 'wrong.p8.pem') | Out-Null
# 04: the URL serves an MSI of the right size with one byte changed: the hash check refuses it.
$wrong = Join-Path $Server "packages\$v3-wrong"
New-Item -ItemType Directory -Force -Path $wrong | Out-Null
$bytes = [IO.File]::ReadAllBytes($Msis[$v3])
$bytes[[int]($bytes.Length / 2)] = $bytes[[int]($bytes.Length / 2)] -bxor 0xFF
[IO.File]::WriteAllBytes((Join-Path $wrong (Split-Path -Leaf $Msis[$v3])), $bytes)
New-Catalog '04-wrong-hash' 12 $v3 $Msis[$v3] ("packages/$v3-wrong/" + (Split-Path -Leaf $Msis[$v3])) | Out-Null
# 05: a mandatory update to the third version.
New-Catalog '05-mandatory' 13 $v3 $Msis[$v3] (Url $v3) @('--mandatory', 'en=This test update is required.', '--mandatory', 'ru=Это тестовое обновление обязательно.') | Out-Null

foreach ($c in Get-ChildItem $Catalogs -Filter '*.json') {
  if ($c.Name -eq '03-wrong-key.json') {
    & $Tool verify --config $Config --catalog $c.FullName
    if ($LASTEXITCODE -eq 0) { throw '03-wrong-key verified with the stand key' }
  } else {
    Invoke-Native "verify $($c.Name)" { & $Tool verify --config $Config --catalog $c.FullName }
  }
}
Copy-Item $c01 (Join-Path $Server 'pilot\catalog.json')
Copy-Item (Join-Path $PSScriptRoot 'README.md') $Out
Remove-Item -Recurse -Force $Work
Get-ChildItem -Recurse -File $Out | Select-Object @{ n = 'Path'; e = { $_.FullName.Substring($Out.Length + 1) } }, Length | Format-Table -AutoSize
