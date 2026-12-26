param(
    [ValidateSet("test", "snapshot", "run", "release", "toolbox", "restore")]
    [string]$Action = "toolbox"
)

$ErrorActionPreference = "Stop"
$env:PATH = [Environment]::GetEnvironmentVariable("Path","Machine") + ";" + [Environment]::GetEnvironmentVariable("Path","User") + ";$env:USERPROFILE\.cargo\bin"

# Point host build scripts to rustup's self-contained GNU GCC while target compiles cleanly to x86_64-pc-windows-gnullvm
$selfGcc = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained\x86_64-w64-mingw32-gcc.exe"
if (Test-Path $selfGcc) {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = $selfGcc
}

function Restore-NativeTaskbar {
    $exe = "target\x86_64-pc-windows-gnullvm\debug\blj-launcher.exe"
    if (!(Test-Path $exe)) {
        $exe = "target\x86_64-pc-windows-gnullvm\release\blj-launcher.exe"
    }
    if (Test-Path $exe) {
        & $exe --restore
    }
}

switch ($Action) {
    "test"     { cargo test }
    "snapshot" { cargo run -p blj-launcher -- --snapshot snapshots }
    "toolbox"  {
        cargo build --release -p blj-xaml-tap
        cargo run -p blj-toolbox
    }
    "restore"  { Restore-NativeTaskbar }
    "run"      {
        try { cargo run -p blj-launcher }
        finally { Restore-NativeTaskbar }
    }
    "release"  {
        try { cargo run -p blj-launcher --release }
        finally { Restore-NativeTaskbar }
    }
}
