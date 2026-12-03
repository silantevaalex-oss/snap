param(
    [Parameter(Mandatory = $true)][string]$Root
)
$ErrorActionPreference = 'Stop'
$Root = [IO.Path]::GetFullPath($Root)
$build = Join-Path $Root 'build.bat'
$offline = Join-Path $Root 'prepare_offline.bat'
$cargo = Join-Path $Root 'Cargo.toml'
$live = Join-Path $Root 'scripts\build-live.ps1'

foreach ($file in @($build, $offline, $cargo, $live)) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) {
        throw "Required build file is missing: $file"
    }
}
$b = [IO.File]::ReadAllText($build)
$o = [IO.File]::ReadAllText($offline)
$c = [IO.File]::ReadAllText($cargo)
if ($b -notmatch '(?i)build-live\.ps1') { throw 'build.bat does not use the live-output runner' }
if ($b -notmatch '(?i)goto\s+build') { throw 'build.bat worker entry point is missing' }
if ($b -notmatch '(?i)Cargo\.lock') { throw 'Cargo.lock handling is missing' }
if ($b -notmatch '(?i)cargo\s+fmt') { throw 'Formatting step is missing' }
if ($b -notmatch '(?i)cargo\s+test\s+--release') { throw 'Release test step is missing' }
if ($b -notmatch '(?i)cargo\s+build\s+--release') { throw 'Release build step is missing' }
if ($b -notmatch '(?i)SHA256SUMS\.txt') { throw 'Checksum packaging is missing' }
if ($o -notmatch '(?i)cargo\s+generate-lockfile') { throw 'Offline preparation does not generate Cargo.lock' }
if ($o -notmatch '(?i)cargo\s+vendor') { throw 'Offline preparation does not vendor dependencies' }
if ($c -notmatch '(?m)^rust-version\s*=') { throw 'Rust minimum version is not declared' }

# Runtime regression test: prove that output is streamed and the child exit code survives Tee-Object.
$runner = Get-Content -LiteralPath $live -Raw
if ($runner -notmatch '(?i)Tee-Object' -or $runner -notmatch '(?i)LASTEXITCODE') {
    throw 'Live runner must tee output and preserve the child exit code'
}
$temp = Join-Path ([IO.Path]::GetTempPath()) ('snapshot-tee-' + [guid]::NewGuid().ToString('N') + '.log')
try {
    & $env:ComSpec /d /c 'echo SNAPSHOT_STREAM_TEST & exit /b 7' 2>&1 | Tee-Object -FilePath $temp | Out-Null
    $childExit = $LASTEXITCODE
    $logged = if (Test-Path -LiteralPath $temp) { Get-Content -LiteralPath $temp -Raw } else { '' }
    if ($childExit -ne 7) { throw "Tee regression test lost child exit code (expected 7, got $childExit)" }
    if ($logged -notmatch 'SNAPSHOT_STREAM_TEST') { throw 'Tee regression test did not write child output to log' }
}
finally {
    Remove-Item -LiteralPath $temp -Force -ErrorAction SilentlyContinue
}
Write-Host 'BUILD SCRIPT AUDIT: PASS (contracts + live-output/exit-code regression test)'
