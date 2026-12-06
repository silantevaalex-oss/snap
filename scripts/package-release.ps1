param(
    [Parameter(Mandatory = $true)][string]$Root
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Root = [IO.Path]::GetFullPath($Root)
Push-Location $Root
$dist = Join-Path $Root 'dist'
$stageRoot = Join-Path $dist 'release-staging'
try {
    if (-not (Test-Path -LiteralPath $dist -PathType Container)) {
        New-Item -ItemType Directory -Path $dist -Force | Out-Null
    }
    if (Test-Path -LiteralPath $stageRoot) { Remove-Item -LiteralPath $stageRoot -Recurse -Force }
    New-Item -ItemType Directory -Path $stageRoot -Force | Out-Null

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

    $exeFinal = Join-Path $dist 'snapshot.exe'
    $exeNext = Join-Path $dist 'snapshot.exe.next'
    $exe = if (Test-Path -LiteralPath $exeNext -PathType Leaf) { $exeNext } else { $exeFinal }
    $readme = Join-Path $Root 'PORTABLE_README.md'
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'snapshot.exe candidate is missing' }
    if (-not (Test-Path -LiteralPath $readme -PathType Leaf)) { throw 'PORTABLE_README.md is missing' }
    if (-not (Test-Path -LiteralPath (Join-Path $dist 'TEST_REPORT.txt') -PathType Leaf)) { throw 'TEST_REPORT.txt is missing' }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $sourceZip = Join-Path $stageRoot 'snapshot-source.zip'
    $sourceStage = Join-Path $stageRoot 'source-staging'
    New-Item -ItemType Directory -Path $sourceStage -Force | Out-Null
    foreach ($item in $sourceItems) {
        $sourcePath = Join-Path $Root $item
        $targetPath = Join-Path $sourceStage $item
        if (Test-Path -LiteralPath $sourcePath -PathType Container) {
            Copy-Item -LiteralPath $sourcePath -Destination $targetPath -Recurse -Force
        } else {
            $targetParent = Split-Path -Parent $targetPath
            if (-not (Test-Path -LiteralPath $targetParent)) { New-Item -ItemType Directory -Path $targetParent -Force | Out-Null }
            Copy-Item -LiteralPath $sourcePath -Destination $targetPath -Force
        }
    }
    [IO.Compression.ZipFile]::CreateFromDirectory(
        $sourceStage, $sourceZip, [IO.Compression.CompressionLevel]::Optimal, $false
    )
    $sourceArchive = [IO.Compression.ZipFile]::OpenRead($sourceZip)
    try {
        $sourceEntries = @($sourceArchive.Entries | ForEach-Object { $_.FullName.Replace('\', '/') })
        foreach ($requiredEntry in @('.gitignore', '.gitattributes', 'Cargo.toml', 'Cargo.lock', 'src/app.rs', 'tests/core_tests.rs')) {
            if ($sourceEntries -notcontains $requiredEntry) { throw "Source archive is missing: $requiredEntry" }
        }
    }
    finally { $sourceArchive.Dispose() }

    $stage = Join-Path $stageRoot 'portable-staging'
    $portableZip = Join-Path $stageRoot 'snapshot-portable.zip'
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'snapshot.exe') -Force
    Copy-Item -LiteralPath $readme -Destination $stage -Force
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $portableZip -Force

    $archive = [IO.Compression.ZipFile]::OpenRead($portableZip)
    try {
        $entries = @($archive.Entries | ForEach-Object { $_.FullName })
        foreach ($requiredEntry in @('snapshot.exe', 'PORTABLE_README.md')) {
            if ($entries -notcontains $requiredEntry) { throw "Portable archive is missing root entry: $requiredEntry" }
        }
        if ($entries | Where-Object { $_ -match '/' }) {
            throw 'Portable archive contains nested paths; files must be at the archive root'
        }
    }
    finally { $archive.Dispose() }

    $offlineZip = Join-Path $stageRoot 'snapshot-offline-dependencies.zip'
    $hasOffline = (Test-Path -LiteralPath (Join-Path $Root 'vendor') -PathType Container) -and
        (Test-Path -LiteralPath (Join-Path $Root '.cargo\config.toml') -PathType Leaf)
    if ($hasOffline) {
        Compress-Archive -Path @('Cargo.lock', 'vendor', '.cargo') -DestinationPath $offlineZip -Force
    }

    $names = @('snapshot.exe', 'PORTABLE_README.md', 'snapshot-portable.zip', 'snapshot-source.zip', 'TEST_REPORT.txt')
    if ($hasOffline) { $names += 'snapshot-offline-dependencies.zip' }
    $lines = foreach ($name in $names) {
        $file = switch ($name) {
            'snapshot.exe' { $exe }
            'snapshot-portable.zip' { $portableZip }
            'snapshot-source.zip' { $sourceZip }
            'snapshot-offline-dependencies.zip' { $offlineZip }
            default { Join-Path $dist $name }
        }
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing release artifact: $name" }
        $hash = Get-FileHash -LiteralPath $file -Algorithm SHA256
        '{0}  {1}' -f $hash.Hash.ToLowerInvariant(), $name
    }
    $manifest = Join-Path $stageRoot 'SHA256SUMS.txt'
    [IO.File]::WriteAllLines($manifest, [string[]]$lines, [Text.Encoding]::ASCII)

    # Publish only after every archive and checksum has been created and verified.
    if ($exe -eq $exeNext) { Move-Item -LiteralPath $exeNext -Destination $exeFinal -Force }
    Move-Item -LiteralPath $sourceZip -Destination (Join-Path $dist 'snapshot-source.zip') -Force
    Move-Item -LiteralPath $portableZip -Destination (Join-Path $dist 'snapshot-portable.zip') -Force
    if ($hasOffline) {
        Move-Item -LiteralPath $offlineZip -Destination (Join-Path $dist 'snapshot-offline-dependencies.zip') -Force
    } elseif (Test-Path -LiteralPath (Join-Path $dist 'snapshot-offline-dependencies.zip')) {
        Remove-Item -LiteralPath (Join-Path $dist 'snapshot-offline-dependencies.zip') -Force
    }
    Move-Item -LiteralPath $manifest -Destination (Join-Path $dist 'SHA256SUMS.txt') -Force
    Write-Host 'Packaging and SHA256 manifest: PASS'
}
finally {
    if (Test-Path -LiteralPath $stageRoot) { Remove-Item -LiteralPath $stageRoot -Recurse -Force }
    Pop-Location
}
