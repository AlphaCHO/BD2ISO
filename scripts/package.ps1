#requires -Version 7.0
# The active Cargo workspace is native/. Build and test that workspace only.
param([string] $ReleaseTag)

$ErrorActionPreference = 'Stop'
& (Join-Path (Split-Path -Parent $PSScriptRoot) 'native\scripts\package.ps1') @PSBoundParameters
