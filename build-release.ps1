# Builds the installer to give to others, without the names of folders on this PC, which Rust otherwise writes
# into the program. With -Quick it builds only the program, much faster, for trying a change.
param([switch]$Quick)
$profileName = if ($Quick) { 'quick' } else { 'release' }
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$flags = @("--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$(rustc --print sysroot)=rust", "--remap-path-prefix=$PSScriptRoot=tephra")
# Set CARGO_TARGET_DIR to build elsewhere, for example while the last build is open: it starts itself again for some tools.
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'src-tauri/target' }
$before = $env:CARGO_ENCODED_RUSTFLAGS, $env:CFLAGS, $env:CXXFLAGS
Push-Location $PSScriptRoot
try {
    # Cargo expects this character between flags, so that paths can hold spaces.
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1F
    # The voice library is C++, whose compiler has its own switch for this.
    $env:CFLAGS = $env:CXXFLAGS = "/d1trimfile:$HOME\"
    if ($Quick) { npx tauri build --no-bundle '--' --profile quick } else { npx tauri build @args }
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS, $env:CFLAGS, $env:CXXFLAGS = $before
    Pop-Location
}
$bytes = [IO.File]::ReadAllBytes((Join-Path $target "$profileName/tephra.exe"))
$found = foreach ($encoding in [Text.Encoding]::Latin1, [Text.Encoding]::Unicode) {
    [regex]::Matches($encoding.GetString($bytes), [regex]::Escape($env:USERNAME), 'IgnoreCase').Count
}
if (($found | Measure-Object -Sum).Sum) { Write-Error "The program contains your user name $($found -join ' + ') times."; exit 1 }
'No local paths in the program.'
if (-not $Quick) { Get-ChildItem (Join-Path $target 'release/bundle/nsis/*.exe') | Select-Object Name, @{ n = 'MB'; e = { [math]::Round($_.Length / 1MB, 1) } } }
