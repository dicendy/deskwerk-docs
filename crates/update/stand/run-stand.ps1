<#
.SYNOPSIS
  Run the update scenarios on the stand built by build-stand.ps1, without anyone at the screen:
  for a disposable Windows machine (the CI runner), never a person's computer.

.DESCRIPTION
  Needs an elevated PowerShell 7 and Python 3. It trusts a fresh test CA for localhost in the
  machine's root store (removed at the end), serves the stand over HTTPS with serve.py, installs
  the first version for the current user, and drives the installed app with
  `--deskwerk-update-selftest` (src/selftest.rs) through every catalog:

    01 optional   offered, downloaded, installed by the helper; the new version confirms
    02 rollback   an older releaseId: refused
    03 wrong key  refused
    04 wrong hash offered, the download is refused
    05 mandatory  downloaded on its own after the check, installed
    setup         Setup.exe of the first version (quiet), then an update over it, uninstall
    machine       the first version for everyone (ALLUSERS=1), updated in place

  Every selftest report, the helper and msiexec logs and summary.txt go to -Results. The exit
  code is the number of failed checks.

.EXAMPLE
  pwsh crates/update/stand/run-stand.ps1 -App docs
#>
param(
  [Parameter(Mandatory = $true)] [ValidateSet('docs', 'sheets')] [string] $App,
  [string] $Stand = 'dist\stand',
  [string] $Results = 'dist\stand-results',
  [int] $Port = 5443
)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
Set-Location $Root
$Stand = [IO.Path]::GetFullPath((Join-Path $Root $Stand))
$Results = [IO.Path]::GetFullPath((Join-Path $Root $Results))
Remove-Item -Recurse -Force $Results -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Results | Out-Null

$Title = (Get-Culture).TextInfo.ToTitleCase($App)
$Name = "Deskwerk $Title"
$ProductId = "pro.winapps.deskwerk.$App"
$Exe = "deskwerk-$App.exe"
$InstallDirKey = if ($App -eq 'docs') { 'Software\DeskwerkDocs' } else { 'Software\Deskwerk\Sheets' }
$Server = Join-Path $Stand "server\$ProductId"
$Catalog = Join-Path $Server 'pilot\catalog.json'
$StateDir = Join-Path $env:LOCALAPPDATA "Deskwerk\Updates\$ProductId"
$Versions = Get-ChildItem (Join-Path $Server 'packages') -Directory | Where-Object Name -NotMatch '-wrong$' |
  ForEach-Object Name | Sort-Object { [version]$_ }
$v1, $v2, $v3 = $Versions
$Msi = @{}
foreach ($v in $Versions) { $Msi[$v] = (Get-ChildItem (Join-Path $Server "packages\$v") -Filter '*.msi').FullName }

$script:Failed = 0
$Summary = [Collections.Generic.List[string]]::new()
function Note([string] $Line) { Write-Host $Line; $Summary.Add($Line) }
function Check([string] $What, [bool] $Ok, [string] $Detail = '') {
  if (-not $Ok) { $script:Failed++ }
  Note ("{0} {1}{2}" -f ($(if ($Ok) { 'PASS' } else { 'FAIL' }), $What, $(if ($Detail) { " ($Detail)" } else { '' })))
}

# ---- what Windows has registered ---------------------------------------------------------------
# Products of the family as Windows lists them in Apps. The Uninstall entry of a per-user MSI is
# under HKLM too, so the scope comes from the install folder the MSI registers (InstallDir).
function Get-InstallScope {
  foreach ($h in @(@{ Scope = 'user'; Hive = 'HKCU:' }, @{ Scope = 'machine'; Hive = 'HKLM:' })) {
    $dir = (Get-ItemProperty "$($h.Hive)\$InstallDirKey" -Name InstallDir -ErrorAction SilentlyContinue).InstallDir
    if ($dir -and (Test-Path (Join-Path $dir $Exe))) { return $h.Scope }
  }
  return 'none'
}
function Get-Installed {
  $scope = Get-InstallScope
  $keys = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
  Get-ItemProperty $keys -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq $Name -and $_.PSChildName -match '^\{' } |
    ForEach-Object { [pscustomobject]@{ Scope = $scope; Version = $_.DisplayVersion; ProductCode = $_.PSChildName } }
}
function Get-InstalledExe {
  foreach ($hive in 'HKCU:', 'HKLM:') {
    $dir = (Get-ItemProperty "$hive\$InstallDirKey" -Name InstallDir -ErrorAction SilentlyContinue).InstallDir
    if ($dir -and (Test-Path (Join-Path $dir $Exe))) { return (Join-Path $dir $Exe) }
  }
  return $null
}
function Describe-Installed { (@(Get-Installed) | ForEach-Object { "$($_.Version)/$($_.Scope)" }) -join ', ' }

# ---- the app's selftest ------------------------------------------------------------------------
$script:Run = 0
function Invoke-Selftest([string] $Label, [string] $Mode = 'check') {
  $script:Run++
  $report = Join-Path $Results ('{0:D2}-{1}.json' -f $script:Run, $Label)
  $exe = Get-InstalledExe
  if (-not $exe) { Check "$Label`: installed app found" $false; return $null }
  $p = Start-Process -FilePath $exe -ArgumentList '--deskwerk-update-selftest', "`"$report`"", $Mode -Wait -PassThru
  if (-not (Test-Path $report)) { Check "$Label`: selftest report" $false "exit code $($p.ExitCode)"; return $null }
  $r = Get-Content -Raw $report | ConvertFrom-Json
  Note ("     {0} {1} -> {2}" -f $Label, $Mode, (($r.steps | ForEach-Object { "$($_.step)=$($_.status)$(if ($_.version) { " $($_.version)" })$(if ($_.failure) { " $($_.failure): $($_.message)" })$(if ($_.result) { " $($_.result.outcome) $($_.result.version)" })" }) -join '; '))
  if ($p.ExitCode -ne 0) { Check "$Label`: selftest exit code" $false "$($p.ExitCode)" }
  return $r
}
function Step($Report, [string] $Name) { if ($Report) { $Report.steps | Where-Object step -EQ $Name | Select-Object -First 1 } }

# After `install`: the app has exited, the helper waits for it, runs msiexec, starts the new
# version and writes last-result.json.
function Wait-Helper([string] $Label) {
  $result = Join-Path $StateDir 'last-result.json'
  $deadline = (Get-Date).AddSeconds(420)
  while ((Get-Date) -lt $deadline -and -not (Test-Path $result)) { Start-Sleep -Seconds 2 }
  Check "$Label`: the helper finished" (Test-Path $result)
  Start-Sleep -Seconds 2
}

function Use-Catalog([string] $File) { Copy-Item (Join-Path $Stand "catalogs\$File") $Catalog -Force; Note "-- catalog $File" }

function Uninstall-All {
  foreach ($p in @(Get-Installed)) {
    $log = Join-Path $Results "uninstall-$($p.Version).log"
    $u = Start-Process msiexec.exe -ArgumentList '/x', $p.ProductCode, '/qn', '/norestart', '/L*v', "`"$log`"" -Wait -PassThru
    Note "     uninstalled $($p.Version)/$($p.Scope): exit code $($u.ExitCode)"
  }
}

# ---- HTTPS for localhost -------------------------------------------------------------------------
$sha256 = [Security.Cryptography.HashAlgorithmName]::SHA256
$p256 = [Security.Cryptography.ECCurve+NamedCurves]::nistP256
$now = [DateTimeOffset]::UtcNow
$caKey = [Security.Cryptography.ECDsa]::Create($p256)
$caReq = [Security.Cryptography.X509Certificates.CertificateRequest]::new('CN=Deskwerk update stand test CA', $caKey, $sha256)
$caReq.CertificateExtensions.Add([Security.Cryptography.X509Certificates.X509BasicConstraintsExtension]::new($true, $true, 0, $true))
$caReq.CertificateExtensions.Add([Security.Cryptography.X509Certificates.X509KeyUsageExtension]::new([Security.Cryptography.X509Certificates.X509KeyUsageFlags]'KeyCertSign, CrlSign', $true))
$ca = $caReq.CreateSelfSigned($now.AddHours(-1), $now.AddDays(1))
$leafKey = [Security.Cryptography.ECDsa]::Create($p256)
$leafReq = [Security.Cryptography.X509Certificates.CertificateRequest]::new('CN=localhost', $leafKey, $sha256)
$leafReq.CertificateExtensions.Add([Security.Cryptography.X509Certificates.X509BasicConstraintsExtension]::new($false, $false, 0, $true))
$leafReq.CertificateExtensions.Add([Security.Cryptography.X509Certificates.X509KeyUsageExtension]::new([Security.Cryptography.X509Certificates.X509KeyUsageFlags]'DigitalSignature', $true))
$eku = [Security.Cryptography.OidCollection]::new()
$eku.Add([Security.Cryptography.Oid]::new('1.3.6.1.5.5.7.3.1')) | Out-Null
$leafReq.CertificateExtensions.Add([Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]::new($eku, $false))
$san = [Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder]::new()
$san.AddDnsName('localhost')
$san.AddIpAddress([Net.IPAddress]::Loopback)
$leafReq.CertificateExtensions.Add($san.Build())
$serial = [byte[]]::new(16)
[Security.Cryptography.RandomNumberGenerator]::Fill($serial)
$serial[0] = $serial[0] -band 0x7F
$leaf = $leafReq.Create($ca, $now.AddHours(-1), $now.AddHours(20), $serial)
$CertDir = Join-Path $Results 'tls'
New-Item -ItemType Directory -Force -Path $CertDir | Out-Null
[IO.File]::WriteAllText((Join-Path $CertDir 'server.pem'), $leaf.ExportCertificatePem() + "`n" + $ca.ExportCertificatePem() + "`n")
[IO.File]::WriteAllText((Join-Path $CertDir 'server.key'), $leafKey.ExportPkcs8PrivateKeyPem() + "`n")
$caPublic = [Security.Cryptography.X509Certificates.X509Certificate2]::new($ca.Export([Security.Cryptography.X509Certificates.X509ContentType]::Cert))
$store = [Security.Cryptography.X509Certificates.X509Store]::new('Root', 'LocalMachine')
$store.Open('ReadWrite'); $store.Add($caPublic); $store.Close()

$serverProc = $null
try {
  $py = (Get-Command python -ErrorAction SilentlyContinue).Source
  if (-not $py) { $py = (Get-Command py).Source }
  $serverProc = Start-Process -FilePath $py -ArgumentList '-I', "`"$(Join-Path $PSScriptRoot 'serve.py')`"", '--root', "`"$(Join-Path $Stand 'server')`"",
    '--cert', "`"$(Join-Path $CertDir 'server.pem')`"", '--key', "`"$(Join-Path $CertDir 'server.key')`"", '--port', $Port `
    -PassThru -NoNewWindow -RedirectStandardOutput (Join-Path $Results 'server.out.log') -RedirectStandardError (Join-Path $Results 'server.err.log')
  $up = $false
  foreach ($i in 1..30) {
    try { Invoke-WebRequest -UseBasicParsing "https://localhost:$Port/$ProductId/pilot/catalog.json" | Out-Null; $up = $true; break } catch { Start-Sleep -Seconds 1 }
  }
  Check 'HTTPS server with the test CA trusted' $up
  if (-not $up) { throw 'the stand server did not start' }

  Remove-Item -Recurse -Force $StateDir -ErrorAction SilentlyContinue
  Uninstall-All

  # ---- the first version, for this user, from the MSI ----------------------------------------
  Note "-- install $v1 (MSI, quiet, this user)"
  $i = Start-Process msiexec.exe -ArgumentList '/i', "`"$($Msi[$v1])`"", '/qn', '/norestart', '/L*v', "`"$(Join-Path $Results "install-$v1.log")`"" -Wait -PassThru
  $inst = @(Get-Installed)
  Check "install $v1 for this user" ($i.ExitCode -eq 0 -and $inst.Count -eq 1 -and $inst[0].Version -eq $v1 -and $inst[0].Scope -eq 'user') "exit code $($i.ExitCode); $(Describe-Installed); $(Get-InstalledExe)"

  # ---- 01: optional update, installed by the helper ------------------------------------------
  Use-Catalog '01-optional.json'
  $r = Invoke-Selftest '01-check'
  $s = Step $r 'check'
  Check '01: offered, optional' ($s.status -eq 'available' -and $s.version -eq $v2 -and -not $s.mandatory)
  $r = Invoke-Selftest '01-install' 'install'
  Check '01: downloaded and checked' ((Step $r 'download').status -eq 'ready')
  Check '01: handed to the helper' ((Step $r 'install').status -eq 'installing')
  Wait-Helper '01'
  $r = Invoke-Selftest '01-after'
  $s = Step $r 'start'
  Check "01: $v2 installed and confirmed its start" ($s.status -eq 'finished' -and $s.result.outcome -eq 'healthy' -and $s.result.version -eq $v2) "$($s.result.outcome): $($s.result.message)"
  $inst = @(Get-Installed)
  Check "01: one registration, $v2, this user" ($inst.Count -eq 1 -and $inst[0].Version -eq $v2 -and $inst[0].Scope -eq 'user') (Describe-Installed)
  Check '01: a check after it finds nothing newer' ((Step $r 'check').status -eq 'up_to_date')

  # ---- 02, 03: refused catalogs ---------------------------------------------------------------
  Use-Catalog '02-rollback.json'
  $s = Step (Invoke-Selftest '02-check') 'check'
  Check '02: an older releaseId is refused' ($s.status -eq 'failed' -and $s.failure -eq 'rejected') $s.message
  Use-Catalog '03-wrong-key.json'
  $s = Step (Invoke-Selftest '03-check') 'check'
  Check '03: a catalog signed with another key is refused' ($s.status -eq 'failed' -and $s.failure -eq 'rejected') $s.message

  # ---- 04: the server's MSI is not the catalog's ----------------------------------------------
  Use-Catalog '04-wrong-hash.json'
  $r = Invoke-Selftest '04-download' 'download'
  Check "04: $v3 offered" ((Step $r 'check').status -eq 'available')
  $s = Step $r 'download'
  Check '04: the download is refused by its SHA-256' ($s.status -eq 'failed' -and $s.failure -eq 'download' -and $s.message -match 'SHA-256') $s.message
  Check "04: still $v2" (((@(Get-Installed) | ForEach-Object Version) -join ',') -eq $v2) (Describe-Installed)

  # ---- 05: mandatory ---------------------------------------------------------------------------
  Use-Catalog '05-mandatory.json'
  $r = Invoke-Selftest '05-install' 'install'
  $s = Step $r 'check'
  Check '05: mandatory, downloaded on its own after the check' ($s.status -eq 'ready' -and $s.mandatory -and $s.version -eq $v3) "$($s.status)"
  Check '05: handed to the helper' ((Step $r 'install').status -eq 'installing')
  Wait-Helper '05'
  $r = Invoke-Selftest '05-after'
  $s = Step $r 'start'
  Check "05: $v3 installed and confirmed its start" ($s.status -eq 'finished' -and $s.result.outcome -eq 'healthy' -and $s.result.version -eq $v3) "$($s.result.outcome): $($s.result.message)"
  $inst = @(Get-Installed)
  Check "05: one registration, $v3, this user" ($inst.Count -eq 1 -and $inst[0].Version -eq $v3 -and $inst[0].Scope -eq 'user') (Describe-Installed)

  # ---- Setup.exe: first install, then an update over it ---------------------------------------
  Uninstall-All
  Check 'uninstall leaves no registration' (@(Get-Installed).Count -eq 0) (Describe-Installed)
  Remove-Item -Recurse -Force $StateDir -ErrorAction SilentlyContinue
  $setup = Get-ChildItem (Join-Path $Stand 'setup') -Filter "*-$v1-*.exe" | Select-Object -First 1
  Note "-- $($setup.Name) /quiet"
  $b = Start-Process $setup.FullName -ArgumentList '/quiet', '/norestart', '/log', "`"$(Join-Path $Results "setup-$v1.log")`"" -Wait -PassThru
  $inst = @(Get-Installed)
  Check "Setup.exe installs $v1" ($b.ExitCode -eq 0 -and $inst.Count -eq 1 -and $inst[0].Version -eq $v1) "exit code $($b.ExitCode); $(Describe-Installed)"
  $bundles = @(Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue |
      Where-Object { $_.BundleProviderKey -or $_.BundleUpgradeCode } | Where-Object { $_.DisplayName -like "$Name*" })
  Note "     Setup.exe left $($bundles.Count) bundle registration(s) in Apps"
  Use-Catalog '05-mandatory.json'
  $r = Invoke-Selftest 'setup-update' 'install'
  Check "after Setup.exe: $v3 offered and ready" ((Step $r 'check').status -eq 'ready')
  if ((Step $r 'install').status -eq 'installing') {
    Wait-Helper 'setup'
    $s = Step (Invoke-Selftest 'setup-after') 'start'
    Check "after Setup.exe: $v3 installed over it" ($s.status -eq 'finished' -and $s.result.outcome -eq 'healthy' -and $s.result.version -eq $v3) "$($s.result.outcome): $($s.result.message)"
    $inst = @(Get-Installed)
    Check "after Setup.exe: one registration, $v3" ($inst.Count -eq 1 -and $inst[0].Version -eq $v3) (Describe-Installed)
  } else {
    Check 'after Setup.exe: handed to the helper' $false
  }
  # ---- for everyone: MSI with ALLUSERS=1, the helper updates it in place ---------------------
  Uninstall-All
  Remove-Item -Recurse -Force $StateDir -ErrorAction SilentlyContinue
  Note "-- install $v1 (MSI, quiet, ALLUSERS=1)"
  $i = Start-Process msiexec.exe -ArgumentList '/i', "`"$($Msi[$v1])`"", '/qn', '/norestart', 'ALLUSERS=1', '/L*v', "`"$(Join-Path $Results "install-$v1-machine.log")`"" -Wait -PassThru
  $inst = @(Get-Installed)
  Check "install $v1 for everyone" ($i.ExitCode -eq 0 -and $inst.Count -eq 1 -and $inst[0].Version -eq $v1 -and $inst[0].Scope -eq 'machine') "exit code $($i.ExitCode); $(Describe-Installed); $(Get-InstalledExe)"
  Use-Catalog '05-mandatory.json'
  $r = Invoke-Selftest 'machine-update' 'install'
  if ((Step $r 'install').status -eq 'installing') {
    Wait-Helper 'machine'
    $s = Step (Invoke-Selftest 'machine-after') 'start'
    Check "for everyone: $v3 installed" ($s.status -eq 'finished' -and $s.result.outcome -eq 'healthy' -and $s.result.version -eq $v3) "$($s.result.outcome): $($s.result.message)"
    $inst = @(Get-Installed)
    Check "for everyone: one registration, $v3, still for everyone" ($inst.Count -eq 1 -and $inst[0].Version -eq $v3 -and $inst[0].Scope -eq 'machine') "$(Describe-Installed); $(Get-InstalledExe)"
  } else {
    Check 'for everyone: handed to the helper' $false
  }
  Uninstall-All
  Check 'final uninstall leaves no registration' (@(Get-Installed).Count -eq 0) (Describe-Installed)
} catch {
  $script:Failed++
  Note "FAIL stand error: $_"
} finally {
  if ($serverProc -and -not $serverProc.HasExited) { Stop-Process -Id $serverProc.Id -Force }
  $store = [Security.Cryptography.X509Certificates.X509Store]::new('Root', 'LocalMachine')
  $store.Open('ReadWrite'); $store.Remove($caPublic); $store.Close()
  Remove-Item -Recurse -Force $CertDir -ErrorAction SilentlyContinue
  if (Test-Path $StateDir) { Copy-Item -Recurse (Join-Path $StateDir 'logs') (Join-Path $Results 'update-logs') -ErrorAction SilentlyContinue }
  Note "== $script:Failed failed check(s)"
  [IO.File]::WriteAllLines((Join-Path $Results 'summary.txt'), $Summary)
}
exit $script:Failed
