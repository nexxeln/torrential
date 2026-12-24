# Builds the Windows release zip and its .sha256 from the LLVM IR that pkg/release.sh windows wrote into this folder, and
# the program that checks the Windows parts:
#   release.ps1   writes dist\torrential-x86_64-pc-windows-msvc.zip, its .sha256 and dist\checks.exe
# Run it in a Developer PowerShell for Visual Studio. It needs the C++ build tools, a Windows SDK, and clang 19 or newer with
# lld-link and llvm-rc: set LLVM to the folder of its programs if clang is not on the PATH.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$asset = "torrential-$target.zip"
$llvm = if ($env:LLVM) { $env:LLVM } else { Split-Path (Get-Command clang).Source }
$clang = Join-Path $llvm 'clang'
New-Item -ItemType Directory -Force -Path dist | Out-Null
$dist = (Resolve-Path dist).Path

# Compiles the IR folder $name and links it as $exe. Blood links with the shared C runtime. The static one keeps the program
# off the Visual C++ runtime, which a fresh Windows may lack.
function Build([string]$name, [string]$exe) {
  Push-Location (Join-Path $PSScriptRoot $name)
  try {
    $manifest = Get-Content MANIFEST.txt
    function Flags([string]$key) {
      $line = $manifest | Where-Object { $_.StartsWith("${key}: ") } | Select-Object -First 1
      $line.Substring($key.Length + 2).Trim().Replace('-fms-runtime-lib=dll', '-fms-runtime-lib=static') -split '\s+'
    }
    $cflags = Flags 'cflags'
    $native = Flags 'native-cflags'
    Remove-Item -Recurse -Force .obj -ErrorAction SilentlyContinue
    New-Item -ItemType Directory .obj | Out-Null
    # The .ll files, and the C files, each on a line of the manifest with its size and hash.
    $sources = foreach ($line in $manifest) {
      if ($line -match '^([0-9]{4}-\S+\.ll) [0-9]') { [pscustomobject]@{ File = $Matches[1]; Flags = $cflags } }
      elseif ($line -match '^native-src: (\S+) [0-9]') { [pscustomobject]@{ File = $Matches[1]; Flags = $native } }
    }
    $objects = @()
    foreach ($source in $sources) {
      $object = ".obj/$($objects.Count).obj"
      & $clang -c @($source.Flags) $source.File -o $object
      if ($LASTEXITCODE -ne 0) { throw "cannot compile $name/$($source.File)" }
      $objects += $object
    }
    # UTF-8 and long paths, as Blood's own link embeds.
    Set-Content -Encoding ascii .obj/manifest.rc '1 24 "torrential.manifest"'
    Copy-Item (Join-Path $PSScriptRoot 'torrential.manifest') .obj
    Push-Location .obj
    try { & (Join-Path $llvm 'llvm-rc') /FO manifest.res manifest.rc } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'cannot compile the manifest' }
    [IO.File]::WriteAllLines((Join-Path (Get-Location) '.obj/objects.rsp'), [string[]]($objects + '.obj/manifest.res'))
    $libs = 'kernel32', 'synchronization', 'bcrypt', 'ws2_32', 'advapi32', 'iphlpapi', 'ole32', 'shell32', 'user32', 'uuid',
      'legacy_stdio_definitions', 'libcmt', 'libucrt', 'libvcruntime' | ForEach-Object { "-l$_" }
    & $clang "--target=$target" -fms-runtime-lib=static -fuse-ld=lld '-Wl,/Brepro' '-Wl,/NODEFAULTLIB:msvcrt' '-Wl,/STACK:8388608' '-Wl,/OPT:REF' '-Wl,/OPT:SAFEICF' '-Wl,/DEBUG:NONE' '-Wl,/MANIFEST:NO' -o $exe '@.obj/objects.rsp' @libs
    if ($LASTEXITCODE -ne 0) { throw "cannot link $name" }
  } finally { Pop-Location }
  $imports = & dumpbin /dependents $exe | Out-String
  if ($imports -match '(?i)vcruntime|msvcp') { throw "$exe links the Visual C++ runtime: $imports" }
}

$stage = Join-Path ([IO.Path]::GetTempPath()) "torrential-release-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $stage | Out-Null
Build 'cli' (Join-Path $stage 'torrential.exe')
Build 'checks' (Join-Path $dist 'checks.exe')
Copy-Item LICENSE, THIRD-PARTY-NOTICES $stage
Remove-Item -Force "dist\$asset" -ErrorAction SilentlyContinue
Compress-Archive -Path "$stage\*" -DestinationPath "dist\$asset"
Remove-Item -Recurse -Force $stage

$hash = (Get-FileHash -Algorithm SHA256 "dist\$asset").Hash.ToLower()
# The same line sha256sum writes, so every release's .sha256 reads alike.
[IO.File]::WriteAllText((Join-Path $dist "$asset.sha256"), "$hash  $asset`n")
Get-Content "dist\$asset.sha256"
