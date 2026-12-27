#requires -Version 7.0
# Development only. The resulting EXE has no PowerShell dependency.
param([string] $ReleaseTag)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Invoke-BdCargo([string[]] $Arguments) {
    & $cargo @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "cargo $($Arguments -join ' ') failed with exit code $LASTEXITCODE"
    }
}

function Get-BdReleaseDirectory([string] $ParentPath, [string] $Leaf) {
    $path = Join-Path $ParentPath $Leaf
    $directory = [IO.Directory]::CreateDirectory($path)
    if ($directory.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Refusing to write through a release directory link at $path"
    }
    return $directory.FullName
}

$workspace = Split-Path -Parent $PSScriptRoot
$repo = Split-Path -Parent $workspace
$originalPath = $env:Path
$originalHome = $env:CARGO_HOME
Push-Location -LiteralPath $workspace
try {
    $env:Path = @(
        $originalPath
        if ($env:CARGO_HOME) { Join-Path $env:CARGO_HOME 'bin' }
        Join-Path $HOME '.cargo\bin'
        [Environment]::GetEnvironmentVariable('Path', 'Machine')
    ) -join ';'
    if (-not $env:CARGO_HOME) {
        $env:CARGO_HOME = Join-Path $workspace 'target\cargo-home'
    }
    $cargo = (Get-Command cargo.exe -CommandType Application).Source
    $target = 'x86_64-pc-windows-msvc'
    $readme = Join-Path $workspace 'README.md'
    $license = Join-Path $repo 'LICENSE'
    if (-not (Test-Path -LiteralPath $readme -PathType Leaf)) {
        throw "Missing native release instructions at $readme"
    }

    $meta = Invoke-BdCargo @('metadata', '--locked', '--offline', '--format-version', '1') | ConvertFrom-Json
    foreach ($pkg in $meta.packages) {
        if ($null -ne $pkg.source -or $pkg.id -notin $meta.workspace_members) {
            throw "Unexpected dependency outside this workspace: $($pkg.name)"
        }
        if ($pkg.license -cne 'MIT') { throw "Unexpected license for $($pkg.name)" }
    }
    $app = @($meta.packages | Where-Object name -CEQ 'bd2iso')
    if ($app.Count -ne 1) { throw 'Expected exactly one bd2iso package.' }
    $version = $app[0].version
    if ($PSBoundParameters.ContainsKey('ReleaseTag') -and
        ($ReleaseTag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$' -or $ReleaseTag -cne "v$version")) {
        throw "Release tag must match v$version."
    }
    $identity = [xml](Get-Content -LiteralPath 'crates\bd2iso\assets\app.manifest' -Raw)
    if ($identity.assembly.assemblyIdentity.version -cne "$version.0" -or
        (Get-Content -LiteralPath $readme -TotalCount 1) -cne "# BD2ISO $version for Windows x64") {
        throw 'Keep the Windows manifest and native README version in sync with bd2iso/Cargo.toml.'
    }
    $name = "BD2ISO-$version-windows-x64"

    Invoke-BdCargo @('tree', '--workspace', '--locked', '--offline')
    Invoke-BdCargo @('fmt', '--all', '--check')
    Invoke-BdCargo @('clippy', '--workspace', '--locked', '--offline', '--all-targets', '--', '-D', 'warnings')
    Invoke-BdCargo @('test', '--workspace', '--locked', '--offline')

    # The independent ISO comparison utility is outside the Cargo workspace.
    $qaTests = Join-Path $meta.target_directory 'compare-tests.exe'
    & rustfmt --edition 2024 --check qa/compare.rs
    if ($LASTEXITCODE -ne 0) { throw 'QA formatting failed.' }
    & rustc --edition 2024 --test -D warnings qa/compare.rs -o $qaTests
    if ($LASTEXITCODE -ne 0) { throw 'QA compilation failed.' }
    & $qaTests
    if ($LASTEXITCODE -ne 0) { throw 'QA tests failed.' }

    Invoke-BdCargo @('build', '--release', '--locked', '--offline', '--target', $target, '--package', 'bd2iso', '--bin', 'BD2ISO')

    $binary = Join-Path $meta.target_directory "$target\release\BD2ISO.exe"
    # Catch environment overrides which turned off the static CRT selection.
    # A PE import name is ASCII and NUL terminated.
    $image = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($binary))
    if ($image -match '(?i)(?:VCRUNTIME\d+(?:_\d+)?|MSVCP\d+|api-ms-win-crt-[\w-]+|ucrtbase)\.dll\x00') {
        throw 'Unexpected runtime dependency. Check native/.cargo/config.toml and RUSTFLAGS.'
    }
    $notice = & $binary --license | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $notice.spdx -cne 'MIT' -or
        $notice.license -cne (Get-Content -LiteralPath $license -Raw -Encoding utf8)) {
        throw 'Standalone executable license differs from LICENSE.'
    }
    $sources = [ordered]@{ 'BD2ISO.exe' = $binary; 'README.md' = $readme; 'LICENSE' = $license }
    $dist = Get-BdReleaseDirectory (Get-BdReleaseDirectory $repo 'dist') 'native'
    $bundle = Get-BdReleaseDirectory $dist $name
    $zipPath = Join-Path $dist "$name.zip"
    $checksumPath = Join-Path $dist 'SHA256SUMS.txt'
    # Repackaging replaces only the known release files.
    foreach ($entry in Get-ChildItem -LiteralPath $bundle -Force) {
        if ($entry.PSIsContainer -or $entry.LinkType -or $entry.Name -cnotin $sources.Keys) {
            throw "Unexpected entry in the destination bundle: $($entry.FullName)"
        }
    }
    foreach ($path in @($zipPath, $checksumPath)) {
        if ((Test-Path -LiteralPath $path) -and (Get-Item -LiteralPath $path -Force).LinkType) {
            throw "Release target must not be a link: $path"
        }
    }

    # Build and verify an allowlisted ZIP before publishing anything under dist.
    $stage = Join-Path $workspace ('target\package-' + [Guid]::NewGuid().ToString('N'))
    [void][IO.Directory]::CreateDirectory($stage)
    $tempZip = Join-Path $stage "$name.zip"
    $archive = [IO.Compression.ZipFile]::Open($tempZip, 'Create')
    try {
        foreach ($leaf in $sources.Keys) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $sources[$leaf], $leaf, 'Optimal')
        }
    } finally {
        $archive.Dispose()
    }
    $expanded = Join-Path $stage 'unpacked'
    [IO.Compression.ZipFile]::ExtractToDirectory($tempZip, $expanded)
    foreach ($leaf in $sources.Keys) {
        $actual = Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $expanded $leaf)
        $expected = Get-FileHash -Algorithm SHA256 -LiteralPath $sources[$leaf]
        if ($actual.Hash -ne $expected.Hash) { throw "ZIP verification failed for $leaf" }
    }

    $exeHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $binary).Hash.ToLowerInvariant()
    $zipHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $tempZip).Hash.ToLowerInvariant()
    $manifest = Join-Path $stage 'SHA256SUMS.txt'
    Set-Content -LiteralPath $manifest -Encoding ascii -Value @(
        "$exeHash  BD2ISO.exe"
        "$zipHash  $name.zip"
    )
    foreach ($leaf in $sources.Keys) {
        [IO.File]::Move((Join-Path $expanded $leaf), (Join-Path $bundle $leaf), $true)
    }
    [IO.File]::Move($tempZip, $zipPath, $true)
    [IO.File]::Move($manifest, $checksumPath, $true)
    [IO.Directory]::Delete($expanded, $false)
    [IO.Directory]::Delete($stage, $false)
    Write-Output "Verified release in $dist"
} finally {
    $env:Path = $originalPath
    $env:CARGO_HOME = $originalHome
    Pop-Location
}
