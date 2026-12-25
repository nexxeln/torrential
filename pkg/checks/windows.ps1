# What has to be run on Windows before the Blood torrential can replace 0.8.1 there. Run it in dist\windows, which
# pkg/release.sh windows wrote on another machine, after release.ps1 there:
#   windows.ps1            everything but the login service. It installs torrential for this user as install.ps1 does, so run
#                          it on a machine where torrential is not in use, such as a CI runner
#   windows.ps1 -Service   also adds, runs and removes the task that starts the engine at login
# It stops at the first thing that fails.
param([switch]$Service)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
function Say([string]$what) { Write-Host "`n== $what" }
function Must([string]$what) { if ($LASTEXITCODE -ne 0) { throw "$what failed with $LASTEXITCODE" } }

$zip = 'dist\torrential-x86_64-pc-windows-msvc.zip'
$home_ = Join-Path ([IO.Path]::GetTempPath()) "torrential-check-$([guid]::NewGuid())"
$env:TORRENTIAL_HOME = $home_

Say 'the parts only Windows has'
& dist\checks.exe
Must 'checks.exe'

Say 'the zip holds the program and its licence'
Expand-Archive $zip "$home_\zip"
$exe = "$home_\zip\torrential.exe"
if (-not (Test-Path "$home_\zip\LICENSE")) { throw 'no LICENSE' }
if (-not (Select-String -Quiet 'Mozilla Public License' "$home_\zip\THIRD-PARTY-NOTICES")) { throw 'no notice of Mozilla''s certificates' }
& $exe --version
Must '--version'

Say 'an engine starts, serves the web app, and stops'
& $exe status
Must 'status'
$status = & $exe engine status --json | ConvertFrom-Json
if ($status.engine -ne 'running') { throw "the engine is $($status.engine)" }
$page = Invoke-WebRequest -UseBasicParsing "$($status.address)/"
if ($page.Content -notmatch '<html') { throw 'it serves no web app' }
& $exe doctor
& $exe engine stop
Must 'engine stop'

Say 'the agent skill is linked with a junction, and goes'
$profile_ = $env:USERPROFILE
$env:USERPROFILE = "$home_\person"
try {
  New-Item -ItemType Directory -Force "$home_\person\.claude" | Out-Null
  & $exe skill install
  Must 'skill install'
  $links = Get-ChildItem -Recurse -Force "$home_\person" | Where-Object { $_.LinkType -eq 'Junction' }
  if (-not $links) { throw 'there is no junction' }
  & $exe skill uninstall
  Must 'skill uninstall'
  if (Get-ChildItem -Recurse -Force "$home_\person" | Where-Object { $_.LinkType -eq 'Junction' }) { throw 'the junction stays' }
} finally { $env:USERPROFILE = $profile_ }
Remove-Item Env:TORRENTIAL_HOME

Say 'install.ps1 installs this build over a running one'
$server = Start-Process python -ArgumentList '-m', 'http.server', '8765', '--bind', '127.0.0.1', '--directory', 'dist' -PassThru
foreach ($try in 1..150) {
  $probe = New-Object Net.Sockets.TcpClient
  try { $probe.Connect('127.0.0.1', 8765); break } catch { Start-Sleep -Milliseconds 200 } finally { $probe.Dispose() }
}
$dir = "$env:LOCALAPPDATA\Programs\torrential"
try {
  $env:TORRENTIAL_DOWNLOAD_URL = 'http://127.0.0.1:8765'
  .\install.ps1
  .\install.ps1
  $path = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames')
  if (($path -split ';') -notcontains $dir) { throw "$dir is not on the user's PATH: $path" }
  $status = & "$dir\torrential.exe" engine status --json | ConvertFrom-Json
  if ($status.engine -ne 'running') { throw "the engine is $($status.engine)" }
} finally { Stop-Process $server }

if ($Service) {
  Say 'Task Scheduler starts the engine at login'
  & "$dir\torrential.exe" engine install
  Must 'engine install'
  & schtasks /Query /TN "torrential engine"
  Must 'schtasks /Query'
  # The task starts it by itself, a little later.
  $until = (Get-Date).AddSeconds(30)
  do {
    Start-Sleep -Milliseconds 200
    $status = & "$dir\torrential.exe" engine status --json | ConvertFrom-Json
  } until ($status.engine -eq 'running' -or (Get-Date) -gt $until)
  if ($status.engine -ne 'running') { throw "30 s after the task started, the engine is $($status.engine)" }
  & "$dir\torrential.exe" engine uninstall
  Must 'engine uninstall'
  & schtasks /Query /TN "torrential engine" 2>$null
  if ($LASTEXITCODE -eq 0) { throw 'the task stays' }
  $status = & "$dir\torrential.exe" engine status --json | ConvertFrom-Json
  if ($status.engine -ne 'stopped') { throw 'the engine the task started stays' }
  $global:LASTEXITCODE = 0
}
& "$dir\torrential.exe" engine stop
Must 'engine stop'
# The next engine deletes the program that install.ps1 moved aside.
& "$dir\torrential.exe" status | Out-Null
if (Test-Path "$dir\torrential.old") { throw 'torrential.old stays after the program that ran from it stopped' }
& "$dir\torrential.exe" engine stop
Remove-Item -Recurse -Force $home_
Say 'all of it passed'
