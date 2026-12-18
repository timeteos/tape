$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    if (!$env:TAPE_RELEASE_TAG -and $env:CI_COMMIT_BRANCH -eq 'main' -and $env:CI_PIPELINE_IID) {
        $versionDate = if ($env:CI_PIPELINE_CREATED_AT) {
            $env:CI_PIPELINE_CREATED_AT.Substring(0, 10).Replace('-', '.')
        } else {
            [DateTime]::UtcNow.ToString('yyyy.MM.dd')
        }
        $version = if ($env:TAPE_RELEASE_VERSION) {
            $env:TAPE_RELEASE_VERSION
        } else {
            "$versionDate-$env:CI_PIPELINE_IID"
        }
        $env:TAPE_RELEASE_TAG = "v$version"
    }
    if (!$env:TAPE_COMMIT_SHA -and $env:CI_COMMIT_SHA) {
        $env:TAPE_COMMIT_SHA = $env:CI_COMMIT_SHA
    }
    if (!$env:GPUI_FXC_PATH -and !(Get-Command fxc.exe -ErrorAction SilentlyContinue)) {
        $sdk = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
        $fxc = Get-ChildItem -Path "$sdk/*/x64/fxc.exe" -ErrorAction SilentlyContinue |
            Sort-Object -Property { [version]$_.Directory.Parent.Name } -Descending |
            Select-Object -First 1
        if (!$fxc) {
            throw 'Windows SDK fxc.exe is required. Set GPUI_FXC_PATH to its absolute path.'
        }
        $env:GPUI_FXC_PATH = $fxc.FullName
    }

    $hostTarget = rustc -vV | Where-Object { $_ -eq 'host: x86_64-pc-windows-msvc' }
    if ($LASTEXITCODE -ne 0 -or !$hostTarget) { throw 'An x86-64 MSVC Rust toolchain is required.' }
    cargo build --release --locked -p tape --bin tape --no-default-features
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $exe = (Resolve-Path -LiteralPath (Join-Path $targetDir 'release/tape.exe')).ProviderPath
    $actualVersion = & $exe --version
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    if ($env:TAPE_RELEASE_TAG -and $actualVersion -ne "tape $env:TAPE_RELEASE_TAG") {
        throw "The executable reports '$actualVersion' instead of 'tape $env:TAPE_RELEASE_TAG'."
    }
    Write-Output $actualVersion
    New-Item -ItemType Directory -Path 'dist' -Force | Out-Null
    Copy-Item -LiteralPath $exe -Destination 'dist/tape-windows-x86_64.exe' -Force
} finally {
    Pop-Location
}
