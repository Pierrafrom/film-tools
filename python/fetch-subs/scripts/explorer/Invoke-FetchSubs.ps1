<#
.SYNOPSIS
    Explorer menu entry: search French subtitles for the right-clicked folder.

.DESCRIPTION
    Loads the OPENSUBTITLES_* user variables (Explorer may have started before
    they were set), then runs `fetch-subs --folder` on the folder: a film folder
    plans that film only, a library or a collection plans all of it. The plan
    is shown and confirmed exactly as in a normal run, and the window stays
    open at the end so the report can be read.

.PARAMETER Folder
    Folder chosen in Explorer.

.PARAMETER DryRun
    Show the plan only.

.PARAMETER NoPause
    Close without waiting for Enter (for tests and scripted use).

.EXAMPLE
    .\Invoke-FetchSubs.ps1 -Folder 'C:\Users\me\Videos\Films\Heat (1995)' -DryRun
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string] $Folder,
    [switch] $DryRun,
    [switch] $NoPause
)

$ErrorActionPreference = 'Stop'
$repository = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$userVariables = @(
    'OPENSUBTITLES_API_KEY',
    'OPENSUBTITLES_USERNAME',
    'OPENSUBTITLES_PASSWORD',
    'ORGANIZE_FILMS_LIBRARY'
)

# Explorer quotes "%V"; a drive root such as D:\ arrives as D:" (escaped quote).
$Folder = $Folder.TrimEnd('"')
$exitCode = 2
try {
    foreach ($name in $userVariables) {
        $value = [Environment]::GetEnvironmentVariable($name, 'User')
        if ($value) { Set-Item -Path "Env:$name" -Value $value }
    }
    $uv = Get-Command -Name uv -ErrorAction SilentlyContinue
    if (-not $uv) {
        Write-Host 'uv is not on PATH: see docs/setup.md in fetch-subs.' -ForegroundColor Red
    }
    else {
        $arguments = @('run', '--project', $repository, 'fetch-subs', '--folder', $Folder)
        if ($DryRun) { $arguments += '--dry-run' }
        & $uv.Source @arguments
        $exitCode = $LASTEXITCODE
    }
}
finally {
    if (-not $NoPause) { Read-Host -Prompt 'Press Enter to close' | Out-Null }
}
exit $exitCode
