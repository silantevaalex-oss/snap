param(
    [Parameter(Mandatory = $true)][string]$BatchPath,
    [Parameter(Mandatory = $true)][string]$LogPath
)

# Windows PowerShell 5.1 represents native stderr lines as ErrorRecords.
# Treat those records as build output, not terminating PowerShell failures.
$ErrorActionPreference = 'Continue'
$BatchPath = [IO.Path]::GetFullPath($BatchPath)
$LogPath = [IO.Path]::GetFullPath($LogPath)
$command = 'call "{0}" --build' -f $BatchPath

try {
    & $env:ComSpec /d /s /c $command 2>&1 |
        ForEach-Object {
            if ($_ -is [System.Management.Automation.ErrorRecord]) {
                $_.ToString()
            }
            else {
                [string]$_
            }
        } |
        Tee-Object -FilePath $LogPath
    # Capture immediately after the native-command pipeline. Tee-Object must
    # not mask cmd.exe's exit status.
    $exitCode = $LASTEXITCODE
    if ($null -eq $exitCode) { $exitCode = 1 }
}
catch {
    $_ | Out-String | Write-Host
    $exitCode = 1
}

exit [int]$exitCode
