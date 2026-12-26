<#
.SYNOPSIS
  Builds a verified, self-contained Windows release of BLJ_Win:
    1. Runs all unit tests (glass-engine, search-index, win-context)
    2. Compiles optimized release blj-launcher.exe (LTO, stripped, no console window)
    3. Runs headless GPU Liquid Glass & APCA legibility snapshot QA
    4. Compiles self-extracting zero-admin BLJ_Win-Setup.exe (embeds blj-launcher.exe)
    5. Packages dist\BLJ_Win-Setup.exe and dist\BLJ_Win-Portable.zip
#>

$ErrorActionPreference = "Stop"
$env:PATH = [Environment]::GetEnvironmentVariable("Path","Machine") + ";" + [Environment]::GetEnvironmentVariable("Path","User") + ";$env:USERPROFILE\.cargo\bin"

$selfGcc = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained\x86_64-w64-mingw32-gcc.exe"
if (Test-Path $selfGcc) {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = $selfGcc
}

Write-Host "`n[1/5] Running unit tests..." -ForegroundColor Cyan
cargo test
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "`n[2/6] Building Win11 XAML Visual Tree TAP (blj_xaml_tap.dll) & BLJ Glass Shell..." -ForegroundColor Cyan
cargo build --release -p blj-xaml-tap
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build --release --manifest-path "blj-shell\Cargo.toml"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "`n[3/6] Building release blj-toolbox.exe (embedding blj_xaml_tap.dll)..." -ForegroundColor Cyan
cargo build --release -p blj-toolbox
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$releaseDir = "target\x86_64-pc-windows-gnullvm\release"
$toolboxExe = Join-Path $releaseDir "blj-toolbox.exe"

Write-Host "`n[4/6] Running BLJ Tools GPU snapshot QA..." -ForegroundColor Cyan
& $toolboxExe --snapshot snapshots\11_toolbox_showcase.png
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "`n[5/6] Building standalone zero-admin BLJ-Tools-Setup.exe (embedding payload)..." -ForegroundColor Cyan
cargo build --release -p blj-setup --features embed-payload
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "`n[6/6] Packaging dist artifacts..." -ForegroundColor Cyan
New-Item -ItemType Directory -Force -Path "dist" | Out-Null
$setupOut = "dist\BLJ-Tools-Setup.exe"
Copy-Item (Join-Path $releaseDir "blj-setup.exe") $setupOut -Force

$portableDir = "dist\portable_staging"
if (Test-Path $portableDir) { Remove-Item -Recurse -Force $portableDir }
New-Item -ItemType Directory -Force -Path $portableDir | Out-Null
Copy-Item $toolboxExe $portableDir -Force
foreach ($sm in @("blj-shell\target\x86_64-pc-windows-gnullvm\release\blj-shell.exe", "blj-shell\target\release\blj-shell.exe")) {
    if (Test-Path $sm) { Copy-Item $sm $portableDir -Force; break }
}
Copy-Item "README.md" $portableDir -Force
$portableZip = "dist\BLJ-Tools-Portable.zip"
if (Test-Path $portableZip) { Remove-Item -Force $portableZip }
Compress-Archive -Path "$portableDir\*" -DestinationPath $portableZip
Remove-Item -Recurse -Force $portableDir

$toolboxMb = [math]::Round((Get-Item $toolboxExe).Length / 1MB, 2)
$setupMb = [math]::Round((Get-Item $setupOut).Length / 1MB, 2)
$zipMb = [math]::Round((Get-Item $portableZip).Length / 1MB, 2)

Write-Host "`n=== BLJ Tools Release Build Complete ===" -ForegroundColor Green
Write-Host "  blj-toolbox.exe           : $toolboxMb MB"
Write-Host "  dist\BLJ-Tools-Setup.exe  : $setupMb MB (1-click user-space installer)"
Write-Host "  dist\BLJ-Tools-Portable.zip : $zipMb MB (portable bundle)"
