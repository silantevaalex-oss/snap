param(
    [Parameter(Mandatory = $true)][string]$Root
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Root = [IO.Path]::GetFullPath($Root)
Push-Location $Root
try {
    $dist = Join-Path $Root 'dist'
    if (-not (Test-Path -LiteralPath $dist -PathType Container)) {
        New-Item -ItemType Directory -Path $dist -Force | Out-Null
    }

    $sourceItems = @(
        '.gitignore', '.gitattributes', 'Cargo.toml', 'Cargo.lock',
        'rust-toolchain.toml', 'src', 'tests', 'scripts',
        'README.md', 'CHANGELOG.md', 'LICENSE', 'SNAPSHOT_2.0_SPEC.md',
        'AUDIT_STATUS.md', 'build.bat', 'prepare_offline.bat',
        'PORTABLE_README.md'
    )
    foreach ($item in $sourceItems) {
        if (-not (Test-Path -LiteralPath (Join-Path $Root $item))) {
            throw "Missing source archive item: $item"
        }
    }
    $sourceZip = Join-Path $dist 'snapshot-source.zip'
    if (Test-Path -LiteralPath $sourceZip) { Remove-Item -LiteralPath $sourceZip -Force }
    Compress-Archive -Path $sourceItems -DestinationPath $sourceZip -Force

    $exe = Join-Path $dist 'snapshot.exe'
    $readme = Join-Path $dist 'PORTABLE_README.md'
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'snapshot.exe is missing' }
    if (-not (Test-Path -LiteralPath $readme -PathType Leaf)) { throw 'PORTABLE_README.md is missing' }

    $stage = Join-Path $dist 'portable-staging'
    $portableZip = Join-Path $dist 'snapshot-portable.zip'
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
    if (Test-Path -LiteralPath $portableZip) { Remove-Item -LiteralPath $portableZip -Force }
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    try {
        Copy-Item -LiteralPath $exe -Destination $stage -Force
        Copy-Item -LiteralPath $readme -Destination $stage -Force
        Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $portableZip -Force
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $archive = [IO.Compression.ZipFile]::OpenRead($portableZip)
        try {
            $entries = @($archive.Entries | ForEach-Object { $_.FullName })
            foreach ($requiredEntry in @('snapshot.exe', 'PORTABLE_README.md')) {
                if ($entries -notcontains $requiredEntry) {
                    throw "Portable archive is missing root entry: $requiredEntry"
                }
            }
            if ($entries | Where-Object { $_ -match '/' }) {
                throw 'Portable archive contains nested paths; files must be at the archive root'
            }
        }
        finally {
            $archive.Dispose()
        }
    }
    finally {
        if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
    }

    $offlineZip = Join-Path $dist 'snapshot-offline-dependencies.zip'
    if ((Test-Path -LiteralPath (Join-Path $Root 'vendor') -PathType Container) -and
        (Test-Path -LiteralPath (Join-Path $Root '.cargo\config.toml') -PathType Leaf)) {
        if (Test-Path -LiteralPath $offlineZip) { Remove-Item -LiteralPath $offlineZip -Force }
        Compress-Archive -Path @('Cargo.lock', 'vendor', '.cargo') -DestinationPath $offlineZip -Force
    }

    $names = @('snapshot.exe', 'PORTABLE_README.md', 'snapshot-portable.zip', 'snapshot-source.zip', 'TEST_REPORT.txt')
    if (Test-Path -LiteralPath $offlineZip -PathType Leaf) { $names += 'snapshot-offline-dependencies.zip' }
    $lines = foreach ($name in $names) {
        $file = Join-Path $dist $name
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing release artifact: $name" }
        $hash = Get-FileHash -LiteralPath $file -Algorithm SHA256
        '{0}  {1}' -f $hash.Hash.ToLowerInvariant(), $name
    }
    $manifest = Join-Path $dist 'SHA256SUMS.txt'
    [IO.File]::WriteAllLines($manifest, [string[]]$lines, [Text.Encoding]::ASCII)
    Write-Host 'Packaging and SHA256 manifest: PASS'
}
finally {
    Pop-Location
}
