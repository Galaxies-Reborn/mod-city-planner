#Requires -Version 7.4
[CmdletBinding()]
param([string]$HostExe)
$ErrorActionPreference = 'Stop'
$game = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
if (!(Test-Path -LiteralPath (Join-Path $game '.local/content-packs/pre-cu.json'))) {
    throw 'Prepare the pre-CU retail content pack for this installation in SWG Config Tool.'
}
Push-Location -LiteralPath $game
try {
    & (Join-Path $PSScriptRoot 'Start-FrontierCity.ps1') -HostExe $HostExe
    & (Join-Path $PSScriptRoot 'city-planner.exe') --frontier-city
    exit $LASTEXITCODE
} finally { Pop-Location }
