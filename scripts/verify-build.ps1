param(
    [Parameter(Mandatory = $true)][string]$Root
)
$ErrorActionPreference = 'Stop'
$Root = [IO.Path]::GetFullPath($Root)
$build = Join-Path $Root 'build.bat'
$offline = Join-Path $Root 'prepare_offline.bat'
$cargo = Join-Path $Root 'Cargo.toml'
$live = Join-Path $Root 'scripts\build-live.ps1'
$packager = Join-Path $Root 'scripts\package-release.ps1'

foreach ($file in @($build, $offline, $cargo, $live, $packager)) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) {
        throw "Required build file is missing: $file"
    }
}
$b = [IO.File]::ReadAllText($build)
$o = [IO.File]::ReadAllText($offline)
$c = [IO.File]::ReadAllText($cargo)
if ($b -notmatch '(?i)build-live\.ps1') { throw 'build.bat does not use the live-output runner' }
if ($b -notmatch '(?i)goto\s+build') { throw 'build.bat worker entry point is missing' }
if ($b -notmatch '(?i)cargo\s+metadata\s+--locked') { throw 'Build must validate Cargo.lock against Cargo.toml before compilation' }
if ($b -notmatch '(?i)cargo\s+generate-lockfile(?:\s+--offline)?') { throw 'Build must repair a missing or stale Cargo.lock before locked compilation' }
if ($b -notmatch '(?i)cargo\s+test\s+--release\s+--locked') { throw 'Locked release test step is missing' }
if ($b -notmatch '(?i)cargo\s+fmt\s+--all\s*\r?\n' -or $b -notmatch '(?i)cargo\s+fmt\s+--all\s+--\s+--check') { throw 'Build must auto-format sources and then verify formatting' }
if ($o -notmatch '(?i)cargo\s+fmt\s+--all\s*\r?\n' -or $o -notmatch '(?i)cargo\s+fmt\s+--all\s+--\s+--check') { throw 'Offline preparation must auto-format sources and then verify formatting' }
if ($b -notmatch '(?i)cargo\s+test\s+--release\s+--locked') { throw 'Locked release test step is missing' }
if ($b -notmatch '(?i)cargo\s+build\s+--release\s+--locked') { throw 'Locked release build step is missing' }
if ($b -match '(?i)type\s+"%BUILD_LOG%"') { throw 'Build log is replayed after already being streamed live' }
if ($b -notmatch '(?i)package-release\.ps1') { throw 'Build must use the dedicated PowerShell packaging script' }
$packagerText = [IO.File]::ReadAllText($packager)
if ($packagerText -notmatch '(?i)portable-staging' -or
    $packagerText -notmatch '(?i)Copy-Item\s+-LiteralPath\s+\$exe\s+-Destination\s+\(Join-Path\s+\$stage\s+''snapshot\.exe''\)' -or
    $packagerText -notmatch '(?i)Compress-Archive\s+-Path\s+\(Join-Path\s+\$stage\s+''\*''\)\s+-DestinationPath\s+\$portableZip') {
    throw 'Portable archive must stage snapshot.exe and PORTABLE_README.md at its root'
}
if ([IO.File]::ReadAllText($packager) -notmatch '(?i)WriteAllLines\(\$manifest,\s*\[string\[\]\]\$lines,\s*\[Text\.Encoding\]::ASCII\)') { throw 'Checksum manifest must be written as ASCII, not UTF-16' }
if ($packagerText -notmatch '(?i)\$ErrorActionPreference\s*=\s*''Stop''') {
    throw 'Packaging script must stop on non-terminating PowerShell errors'
}
if ($packagerText -notmatch '(?i)Set-StrictMode\s+-Version\s+Latest') {
    throw 'Packaging script must enable strict PowerShell mode'
}
if ($b -notmatch '(?i)Cargo\.lock') { throw 'Source archive must include Cargo.lock' }
if ($o -notmatch '(?i)cargo\s+generate-lockfile') { throw 'Offline preparation does not generate Cargo.lock' }
if ($o -notmatch '(?i)cargo\s+vendor\s+--locked') { throw 'Offline preparation does not vendor the locked dependency graph' }
if ($o -notmatch '(?i)cargo\s+test\s+--release\s+--locked\s+--offline') { throw 'Offline preparation does not run release tests offline' }
if ($o -notmatch '(?i)cargo\s+build\s+--release\s+--locked\s+--offline') { throw 'Offline preparation does not verify a release build offline' }
if ($o -notmatch '(?i)build-live\.ps1') { throw 'Offline preparation does not use live output/log capture' }
if ($c -notmatch '(?m)^rust-version\s*=') { throw 'Rust minimum version is not declared' }

# Execute the actual live runner against a tiny child BAT. This verifies the
# same code path used by the real build, including native stderr and exit status.
$runner = Get-Content -LiteralPath $live -Raw
if ($runner -notmatch '(?i)Tee-Object' -or $runner -notmatch '(?i)LASTEXITCODE' -or
    $runner -notmatch "(?i)ErrorActionPreference\s*=\s*'Continue'" -or
    $runner -notmatch '(?i)WorkerArgument') {
    throw 'Live runner must tee output, tolerate native stderr and preserve exit code'
}
$tempRoot = Join-Path ([IO.Path]::GetTempPath()) ('snapshot-live-' + [guid]::NewGuid().ToString('N'))
$tempLog = Join-Path $tempRoot 'runner.log'
$tempBat = Join-Path $tempRoot 'child.bat'
New-Item -ItemType Directory -Path $tempRoot -Force | Out-Null
try {
    $batText = '@echo off' + [Environment]::NewLine + 'echo SNAPSHOT_STDOUT_TEST' + [Environment]::NewLine + 'echo SNAPSHOT_STDERR_TEST 1>&2' + [Environment]::NewLine + 'exit /b 7' + [Environment]::NewLine
    [IO.File]::WriteAllText($tempBat, $batText, [Text.Encoding]::ASCII)
    & (Join-Path $PSHOME 'powershell.exe') -NoProfile -ExecutionPolicy Bypass -File $live -BatchPath $tempBat -LogPath $tempLog
    $runnerExit = $LASTEXITCODE
    $logged = if (Test-Path -LiteralPath $tempLog) { Get-Content -LiteralPath $tempLog -Raw } else { '' }
    if ($runnerExit -ne 7) { throw "Live runner returned $runnerExit instead of child exit code 7" }
    if ($logged -notmatch 'SNAPSHOT_STDOUT_TEST') { throw 'Live runner did not log child stdout' }
    if ($logged -notmatch 'SNAPSHOT_STDERR_TEST') { throw 'Live runner did not log child stderr' }
}
finally {
    Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
}
# Run the real packager against an isolated fixture. This catches PowerShell
# parsing/runtime failures and validates the produced ZIP and SHA256 manifest
# before the actual compilation is allowed to start.
Add-Type -AssemblyName System.IO.Compression.FileSystem
$packageRoot = Join-Path ([IO.Path]::GetTempPath()) ('snapshot-package-' + [guid]::NewGuid().ToString('N'))
$packageDist = Join-Path $packageRoot 'dist'
try {
    New-Item -ItemType Directory -Path $packageDist -Force | Out-Null
    foreach ($directory in @('src', 'tests', 'scripts')) {
        New-Item -ItemType Directory -Path (Join-Path $packageRoot $directory) -Force | Out-Null
    }
    [IO.File]::WriteAllText((Join-Path $packageRoot 'src\app.rs'), 'fixture-app')
    [IO.File]::WriteAllText((Join-Path $packageRoot 'tests\core_tests.rs'), 'fixture-test')
    foreach ($fileName in @(
        '.gitignore', '.gitattributes', 'Cargo.toml', 'Cargo.lock',
        'rust-toolchain.toml', 'README.md', 'CHANGELOG.md', 'LICENSE',
        'SNAPSHOT_2.0_SPEC.md', 'AUDIT_STATUS.md', 'build.bat',
        'prepare_offline.bat', 'PORTABLE_README.md'
    )) {
        [IO.File]::WriteAllText((Join-Path $packageRoot $fileName), "fixture")
    }
    Copy-Item -LiteralPath $packager -Destination (Join-Path $packageRoot 'scripts\package-release.ps1')
    [IO.File]::WriteAllText((Join-Path $packageDist 'snapshot.exe'), 'fixture-executable')
    [IO.File]::WriteAllText((Join-Path $packageDist 'PORTABLE_README.md'), 'fixture-readme')
    [IO.File]::WriteAllText((Join-Path $packageDist 'TEST_REPORT.txt'), 'fixture-test-report')

    & (Join-Path $PSHOME 'powershell.exe') -NoProfile -ExecutionPolicy Bypass -File (Join-Path $packageRoot 'scripts\package-release.ps1') -Root $packageRoot
    $packageExit = $LASTEXITCODE
    if ($packageExit -ne 0) { throw "Packaging fixture failed with exit code $packageExit" }

    $portableFixture = Join-Path $packageDist 'snapshot-portable.zip'
    if (-not (Test-Path -LiteralPath $portableFixture -PathType Leaf)) {
        throw 'Packaging fixture did not create snapshot-portable.zip'
    }
    $fixtureArchive = [IO.Compression.ZipFile]::OpenRead($portableFixture)
    try {
        $fixtureEntries = @($fixtureArchive.Entries | ForEach-Object { $_.FullName })
        foreach ($requiredEntry in @('snapshot.exe', 'PORTABLE_README.md')) {
            if ($fixtureEntries -notcontains $requiredEntry) {
                throw "Packaging fixture ZIP is missing root entry: $requiredEntry"
            }
        }
        if ($fixtureEntries | Where-Object { $_ -match '/' }) {
            throw 'Packaging fixture ZIP contains unexpected nested paths'
        }
    }
    finally {
        $fixtureArchive.Dispose()
    }

    $sourceFixture = [IO.Compression.ZipFile]::OpenRead((Join-Path $packageDist 'snapshot-source.zip'))
    try {
        $sourceFixtureEntries = @($sourceFixture.Entries | ForEach-Object { $_.FullName })
        foreach ($requiredEntry in @('.gitignore', '.gitattributes', 'Cargo.toml', 'Cargo.lock')) {
            if ($sourceFixtureEntries -notcontains $requiredEntry) {
                throw "Source fixture ZIP is missing required entry: $requiredEntry"
            }
        }
    }
    finally { $sourceFixture.Dispose() }

    $fixtureManifest = Get-Content -LiteralPath (Join-Path $packageDist 'SHA256SUMS.txt') -Raw
    $fixtureHash = (Get-FileHash -LiteralPath (Join-Path $packageDist 'snapshot.exe') -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($fixtureManifest -notmatch [regex]::Escape("$fixtureHash  snapshot.exe")) {
        throw 'Packaging fixture SHA256 manifest does not match snapshot.exe'
    }
}
finally {
    if (Test-Path -LiteralPath $packageRoot) {
        Remove-Item -LiteralPath $packageRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Write-Host 'BUILD SCRIPT AUDIT: PASS (build contracts + live-output regression + real packaging fixture)'
