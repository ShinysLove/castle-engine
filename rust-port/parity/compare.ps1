param(
    [string] $Fpc = 'fpc',
    [string] $RustAnything = 'rust-anything',
    [string[]] $FpcOptions = @()
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$castle = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$manifest = Join-Path $castle 'rust-port/Cargo.toml'
$build = Join-Path $PSScriptRoot 'build'
$target = Join-Path $build 'cargo'
if ($env:CARGO_TARGET_DIR) {
    $target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:CARGO_TARGET_DIR)
}
New-Item -ItemType Directory -Path $build -Force | Out-Null

Push-Location $castle
try {
    & $Fpc @FpcOptions '@castle-fpc.cfg' "-FE$build" "-FU$build" rust-port/parity/bounds_reference.lpr
    cargo build --locked --manifest-path $manifest --target-dir $target --bin bounds-probe

    Set-Location $PSScriptRoot
    & $RustAnything app record . --no-traps --inputs bounds.jsonl -- ./build/bounds_reference.exe
    $probe = (Join-Path $target 'debug/bounds-probe.exe').Replace('\', '/')
    & $RustAnything app replay . --build ('"' + $probe + '"')
}
finally {
    Pop-Location
}
