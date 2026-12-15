<#
.SYNOPSIS
    Add (or remove) the "Search French subtitles" entry of the Explorer folder menu.

.DESCRIPTION
    Writes per-user keys only (HKCU, no administrator rights): one for a
    right-click on a folder, one for a right-click inside a folder. Both run
    Invoke-FetchSubs.ps1 with PowerShell 7 on that folder. On Windows 11 the
    entry is under "Show more options" (Shift+F10), like every classic verb.

.PARAMETER Uninstall
    Remove the entry instead of adding it.

.EXAMPLE
    .\Install-ExplorerMenu.ps1

.EXAMPLE
    .\Install-ExplorerMenu.ps1 -Uninstall
#>
[CmdletBinding()]
param(
    [switch] $Uninstall
)

$ErrorActionPreference = 'Stop'
$label = 'Search French subtitles (fetch-subs)'
$keys = @(
    'HKCU:\Software\Classes\Directory\shell\FetchSubs',
    'HKCU:\Software\Classes\Directory\Background\shell\FetchSubs'
)

if ($Uninstall) {
    foreach ($key in $keys) {
        if (Test-Path -LiteralPath $key) { Remove-Item -LiteralPath $key -Recurse -Force }
    }
    Write-Host 'Explorer entry removed.'
    return
}

$pwsh = (Get-Command -Name pwsh -ErrorAction Stop).Source
$launcher = Join-Path -Path $PSScriptRoot -ChildPath 'Invoke-FetchSubs.ps1'
$command = "`"$pwsh`" -NoProfile -ExecutionPolicy Bypass -File `"$launcher`" -Folder `"%V`""
foreach ($key in $keys) {
    New-Item -Path $key -Value $label -Force | Out-Null
    New-ItemProperty -LiteralPath $key -Name 'Icon' -Value $pwsh -Force | Out-Null
    New-Item -Path "$key\command" -Value $command -Force | Out-Null
}
Write-Host "Explorer entry added: right-click a film folder > Show more options > $label"
