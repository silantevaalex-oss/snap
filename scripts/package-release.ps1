param(
    [Parameter(Mandatory = $true)][string]$Root
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Root = [IO.Path]::GetFullPath($Root)
Push-Location $Root
try {
    $dist = Join-Path $Root 'dist'
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    $exe = Join-Path $dist 'snapshot.exe'
    $readme = Join-Path $Root 'PORTABLE_README.md'
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'snapshot.exe is missing' }
    if (-not (Test-Path -LiteralPath $readme -PathType Leaf)) { throw 'PORTABLE_README.md is missing' }

    $stage = Join-Path $dist 'portable-staging'
    $zipNext = Join-Path $dist 'snapshot-portable.zip.next'
    $zipFinal = Join-Path $dist 'snapshot-portable.zip'
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
    if (Test-Path -LiteralPath $zipNext) { Remove-Item -LiteralPath $zipNext -Force }
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'snapshot.exe') -Force
    Copy-Item -LiteralPath $readme -Destination (Join-Path $stage 'README.txt') -Force
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zipNext -CompressionLevel Optimal

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($zipNext)
    try {
        $entries = @($archive.Entries | ForEach-Object { $_.FullName })
        foreach ($required in @('snapshot.exe', 'README.txt')) {
            if ($entries -notcontains $required) { throw "Portable package missing $required" }
        }
        if ($entries.Count -ne 2) { throw 'Portable package contains unexpected files' }
    } finally { $archive.Dispose() }

    Move-Item -LiteralPath $zipNext -Destination $zipFinal -Force
    Remove-Item -LiteralPath $stage -Recurse -Force
    Write-Host 'Windows executable and portable ZIP: PASS'
}
finally {
    if (Test-Path -LiteralPath (Join-Path $Root 'dist\portable-staging')) {
        Remove-Item -LiteralPath (Join-Path $Root 'dist\portable-staging') -Recurse -Force
    }
    Pop-Location
}
