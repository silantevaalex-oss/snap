param(
    [Parameter(Mandatory = $true)][string]$BatchPath,
    [Parameter(Mandatory = $true)][string]$LogPath
)
$ErrorActionPreference = 'Stop'
$BatchPath = [IO.Path]::GetFullPath($BatchPath)
$LogPath = [IO.Path]::GetFullPath($LogPath)
$command = 'call "{0}" --build' -f $BatchPath
# Merge stderr/stdout, stream each line to the console and the durable log.
& $env:ComSpec /d /s /c $command 2>&1 | Tee-Object -FilePath $LogPath
$exitCode = $LASTEXITCODE
if ($null -eq $exitCode) { $exitCode = 1 }
exit [int]$exitCode
