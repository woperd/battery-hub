param(
    [switch]$Release,
    [switch]$Run,
    [switch]$Probe,
    [switch]$Test
)
# Build helper for this machine:
#  - the workspace path contains Cyrillic characters, which the mingw linker cannot handle,
#    so the target dir is placed in an ASCII-only location;
#  - the rustup mingw sysroot has no assembler (as.exe) needed by dlltool for raw-dylib,
#    so a small binutils copy in %LOCALAPPDATA%\bh-toolchain\bin is put on PATH.
$ErrorActionPreference = "Continue"
$tc = Join-Path $env:USERPROFILE ".rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained"
$msys = Join-Path $env:LOCALAPPDATA "bh-toolchain\bin"
$target = Join-Path $env:LOCALAPPDATA "bh-target"
$env:Path = (Join-Path $env:USERPROFILE ".cargo\bin") + ";" + $msys + ";" + $tc + ";" + $env:Path
$env:CARGO_TARGET_DIR = $target

$cargoArgs = @()
if ($Release) { $cargoArgs += "--release" }
Set-Location $PSScriptRoot
if ($Test) {
    & cargo test
    exit $LASTEXITCODE
}
& cargo build @cargoArgs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$profile = if ($Release) { "release" } else { "debug" }
$exe = Join-Path $target "$profile\battery-hub-rs.exe"
if ($Probe) {
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    & $exe --probe
} elseif ($Run) {
    & $exe
}
