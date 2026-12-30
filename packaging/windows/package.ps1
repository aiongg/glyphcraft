<#
.SYNOPSIS
  Build, sign and package GlyphCraft for Windows.

.DESCRIPTION
  Produces, in $env:DIST (default: dist/release):
    glyphcraft-<version>-windows-<arch>.msi            per-machine installer (WiX v5)
    glyphcraft-<version>-windows-<arch>-portable.zip   both programs + licences, to run without installing

  Both hold the app (glyphcraft.exe) and the command line (glyphcraft-cli.exe).

  The binaries link the C runtime statically (+crt-static), so neither the MSI nor the portable
  zip needs the Visual C++ redistributable. Signing is delegated to sign.ps1 (skipped with a
  warning when no signing secrets are set).

  Needs: Rust (MSVC toolchain + the target), the Windows SDK (rc.exe, signtool.exe),
  and WiX v5: dotnet tool install --global wix --version 5.0.2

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
$Version = $env:GLYPHCRAFT_VERSION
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
$Repo = if ($env:GITHUB_REPOSITORY) { $env:GITHUB_REPOSITORY } else { 'aiongg/glyphcraft' }

$Target = switch ($Arch) { 'x64' { 'x86_64-pc-windows-msvc' } 'x86' { 'i686-pc-windows-msvc' } 'arm64' { 'aarch64-pc-windows-msvc' } }
$Dist = if ($env:DIST) { $env:DIST } else { Join-Path $Root 'dist\release' }
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'target' }
New-Item -ItemType Directory -Force -Path $Dist | Out-Null

if (-not $env:GLYPHCRAFT_BUILD_SHA) { $env:GLYPHCRAFT_BUILD_SHA = (git -C $Root rev-parse HEAD 2>$null) }
# Compiled into `glyphcraft-cli -v --version`.
$env:GLYPHCRAFT_BUILD_COMMIT = $env:GLYPHCRAFT_BUILD_SHA

Write-Output "GlyphCraft $Version for Windows $Arch ($Target)"

if (-not $SkipBuild) {
  # Static CRT: no VC++ redistributable needed. Scoped to the target so host build scripts and
  # proc-macros are unaffected.
  $flagVar = 'CARGO_TARGET_' + ($Target.ToUpper() -replace '-', '_') + '_RUSTFLAGS'
  [Environment]::SetEnvironmentVariable($flagVar, '-C target-feature=+crt-static')
  # Fail the build (rather than warn) if the icon/VERSIONINFO can't be embedded.
  $env:GLYPHCRAFT_REQUIRE_WINRES = '1'
  Invoke-Native "cargo build ($Target)" { cargo build --release --locked -p glyphcraft -p glyphcraft-cli --target $Target }
}

$Bin = Join-Path $TargetDir "$Target\release"

# Check the binary's PE headers before packaging. Machine (COFF header) must match -Arch, so an
# x64 build can never ship labelled arm64. Subsystem (optional header): 2 = Windows GUI,
# 3 = console. The app must be GUI, so that no console window opens with it; the command line is a console program.
function Get-PeHeader([string] $Path) {
  $bytes = [System.IO.File]::ReadAllBytes($Path)
  $pe = [BitConverter]::ToInt32($bytes, 0x3C)
  return @{ Machine = [BitConverter]::ToUInt16($bytes, $pe + 4); Subsystem = [BitConverter]::ToUInt16($bytes, $pe + 0x5C) }
}
$Machine = switch ($Arch) { 'x64' { 0x8664 } 'x86' { 0x14C } 'arm64' { 0xAA64 } }
foreach ($check in @(@('glyphcraft.exe', 2), @('glyphcraft-cli.exe', 3))) {
  $h = Get-PeHeader (Join-Path $Bin $check[0])
  if ($h.Machine -ne $Machine) { throw "$($check[0]) is for machine 0x$('{0:X}' -f $h.Machine), expected 0x$('{0:X}' -f $Machine) ($Arch)" }
  if ($h.Subsystem -ne $check[1]) { throw "$($check[0]) has PE subsystem $($h.Subsystem), expected $($check[1])" }
  Write-Output "ok $($check[0]): $Arch, PE subsystem $($h.Subsystem)"
}
$Stage = Join-Path $TargetDir "windows-package\$Arch"
Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Stage | Out-Null
Copy-Item (Join-Path $Bin 'glyphcraft.exe'), (Join-Path $Bin 'glyphcraft-cli.exe') $Stage
# The licences travel beside the programs in both distributions.
foreach ($f in 'LICENSE-MIT', 'LICENSE-APACHE', 'LICENSE-W3C.txt', 'NOTICE') {
  Copy-Item (Join-Path $Root $f) $Stage
}
Push-Location $Root
try {
  Invoke-Native 'third-party licences' {
    cargo run --quiet --locked -p glyphcraft-licenses -- --platform $Target --out (Join-Path $Stage 'THIRD-PARTY-LICENSES.txt')
  }
}
finally { Pop-Location }

# The handbook, in handbook\ beside the programs. Without mdBook the packages are made without it, and the app shows no way
# into it.
if (Get-Command mdbook -ErrorAction SilentlyContinue) {
  Push-Location $Root
  try {
    Invoke-Native 'handbook' { cargo run --quiet --locked -p glyphcraft-features-check --bin build-handbook -- $Stage }
  }
  finally { Pop-Location }
} else {
  Write-Warning 'mdbook is not installed: the packages are without the handbook'
}

# The fonts for every script, in fonts\ beside the programs: the folder GLYPHCRAFT_FONTS names, as `cargo fonts` made it.
if ($env:GLYPHCRAFT_FONTS) {
  $Fonts = Join-Path $Stage 'fonts'
  New-Item -ItemType Directory -Force $Fonts | Out-Null
  $Table = Join-Path $env:GLYPHCRAFT_FONTS 'characters.tsv'
  Copy-Item $Table, (Join-Path $env:GLYPHCRAFT_FONTS 'LICENSE-*.txt') $Fonts
  Get-Content $Table | ForEach-Object { Copy-Item (Join-Path $env:GLYPHCRAFT_FONTS ($_ -split "`t")[0]) $Fonts }
} else {
  Write-Warning 'GLYPHCRAFT_FONTS is not set: the packages are without the fonts for every script'
}

& (Join-Path $PSScriptRoot 'sign.ps1') (Join-Path $Stage 'glyphcraft.exe') (Join-Path $Stage 'glyphcraft-cli.exe')

# ---- MSI ---------------------------------------------------------------------------------------
$Msi = Join-Path $Dist "glyphcraft-$Version-windows-$Arch.msi"
Invoke-Native 'wix build' {
  wix build (Join-Path $PSScriptRoot 'glyphcraft.wxs') -arch $Arch `
    (Join-Path $PSScriptRoot 'installer-ui.wxs') `
    -d "Version=$MsiVersion" -d "BinDir=$Stage" -d "Repo=$Repo" -d "IconPath=$(Join-Path $Root 'assets\app-icon\glyphcraft.ico')" `
    -o $Msi
}
# Inspect the built MSI, not just the XML, before signing/publishing it. In a child process, so
# its Windows Installer database handle is gone before signtool opens the MSI.
Invoke-Native 'test-msi' { & (Get-Process -Id $PID).Path -NoProfile -File (Join-Path $PSScriptRoot 'test-msi.ps1') $Msi }
# wix writes its debug symbols (.wixpdb) next to the MSI; keep them out of the release assets.
Remove-Item -Force -ErrorAction SilentlyContinue ([IO.Path]::ChangeExtension($Msi, '.wixpdb'))
& (Join-Path $PSScriptRoot 'sign.ps1') $Msi

# ---- portable zip ------------------------------------------------------------------------------
$Portable = Join-Path $TargetDir "windows-package\glyphcraft-$Version-windows-$Arch-portable"
Remove-Item -Recurse -Force $Portable -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Portable | Out-Null
Copy-Item (Join-Path $Stage '*') $Portable -Recurse
Copy-Item (Join-Path $Root 'README.md') $Portable
Copy-Item (Join-Path $PSScriptRoot 'portable.txt') $Portable
$Zip = Join-Path $Dist "glyphcraft-$Version-windows-$Arch-portable.zip"
Remove-Item -Force $Zip -ErrorAction SilentlyContinue
Compress-Archive -Path $Portable -DestinationPath $Zip

# Smoke-test the programs when this machine can run them. An ARM64 build made on an x64 runner can't run here. The app
# is a GUI program, so its output is redirected to a file rather than read from the pipeline.
$HostArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
if ($Arch -ne 'arm64' -or $HostArch -eq 'arm64') {
  foreach ($name in 'glyphcraft', 'glyphcraft-cli') {
    $Out = Join-Path ([IO.Path]::GetTempPath()) "$name-version-$([IO.Path]::GetRandomFileName()).txt"
    $p = Start-Process (Join-Path $Stage "$name.exe") -ArgumentList '--version' -Wait -PassThru -NoNewWindow -RedirectStandardOutput $Out
    $Printed = "$(Get-Content -Raw -LiteralPath $Out)".Trim()
    Remove-Item -Force $Out -ErrorAction SilentlyContinue
    if ($p.ExitCode -ne 0 -or $Printed -notmatch "^$name ") { throw "$name --version exited $($p.ExitCode), printed '$Printed'" }
    Write-Output "ok $name --version: $Printed"
  }
} else {
  Write-Output "skipping --version: an $Arch build doesn't run on this $HostArch machine"
}
Get-Item $Msi, $Zip | Format-Table Name, Length
