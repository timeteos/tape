$ErrorActionPreference = 'Stop'

# Newest Windows SDK copy of an x64 tool, unless one is on PATH.
function Find-SdkTool([string]$name) {
    $onPath = Get-Command $name -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
    $sdk = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
    $tool = Get-ChildItem -Path "$sdk/*/x64/$name" -ErrorAction SilentlyContinue |
        Sort-Object -Property { [version]$_.Directory.Parent.Name } -Descending |
        Select-Object -First 1
    if (!$tool) { throw "The Windows SDK's $name is required." }
    $tool.FullName
}

# MSIX versions are four numbers up to 65535, and the Store requires the last
# to be 0: v2026.12.18-123 becomes 2026.1218.123.0.
function Get-PackageVersion([string]$tag) {
    $parts = if ($tag -match '^v(\d+)\.(\d+)\.(\d+)-(\d+)$') {
        @([int]$Matches[1], ([int]$Matches[2] * 100 + [int]$Matches[3]), [int]$Matches[4])
    } elseif ($tag -match '^v(\d+)\.(\d+)\.(\d+)$') {
        @([int]$Matches[1], [int]$Matches[2], [int]$Matches[3])
    } elseif (!$tag) {
        @(0, 0, 0)
    } else {
        throw "Cannot derive a package version from release tag '$tag'."
    }
    if ($parts | Where-Object { $_ -gt 65535 }) {
        throw "Release tag '$tag' does not fit in an MSIX version."
    }
    ($parts + 0) -join '.'
}

function Invoke-Tool([string]$tool) {
    & $tool @args
    if ($LASTEXITCODE -ne 0) { throw "$(Split-Path -Leaf $tool) failed with exit code $LASTEXITCODE." }
}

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
    if (!$env:GPUI_FXC_PATH) {
        $env:GPUI_FXC_PATH = Find-SdkTool 'fxc.exe'
    }
    $packageVersion = Get-PackageVersion $env:TAPE_RELEASE_TAG
    $makepri = Find-SdkTool 'makepri.exe'
    $makeappx = Find-SdkTool 'makeappx.exe'

    $hostTarget = rustc -vV | Where-Object { $_ -eq 'host: x86_64-pc-windows-msvc' }
    if ($LASTEXITCODE -ne 0 -or !$hostTarget) { throw 'An x86-64 MSVC Rust toolchain is required.' }
    cargo build --release --locked -p tape --bin tape --no-default-features
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $exe = (Resolve-Path -LiteralPath (Join-Path $targetDir 'release/tape.exe')).ProviderPath
    New-Item -ItemType Directory -Path 'dist/store' -Force | Out-Null
    Copy-Item -LiteralPath $exe -Destination 'dist/tape-windows-x86_64.exe' -Force

    # Microsoft Store package, left unsigned: the Store signs it. It stays out
    # of dist/'s top level, which the release job publishes.
    $layout = Join-Path (Resolve-Path -LiteralPath $targetDir).ProviderPath 'msix'
    $priConfig = "$layout-priconfig.xml"
    if (Test-Path -LiteralPath $layout) { Remove-Item -LiteralPath $layout -Recurse -Force }
    New-Item -ItemType Directory -Path $layout | Out-Null
    Copy-Item -LiteralPath $exe -Destination (Join-Path $layout 'tape.exe')
    Copy-Item -LiteralPath 'apps/desktop/windows/Assets' -Destination (Join-Path $layout 'Assets') -Recurse
    $manifest = (Get-Content -Raw -LiteralPath 'apps/desktop/windows/AppxManifest.xml').Replace('__VERSION__', $packageVersion)
    [IO.File]::WriteAllText((Join-Path $layout 'AppxManifest.xml'), $manifest)

    # One resources.pri indexes the logos' scale and target-size variants.
    Invoke-Tool $makepri createconfig /cf $priConfig /dq en-US /pv 10.0.0 /o
    $config = [xml](Get-Content -Raw -LiteralPath $priConfig)
    $packaging = $config.resources.SelectSingleNode('packaging')
    if ($packaging) { [void]$config.resources.RemoveChild($packaging) }
    $config.Save($priConfig)
    Invoke-Tool $makepri new /pr $layout /cf $priConfig /mn (Join-Path $layout 'AppxManifest.xml') /of (Join-Path $layout 'resources.pri') /o

    $msix = Join-Path (Resolve-Path -LiteralPath 'dist/store').ProviderPath 'tape-windows-x86_64.msix'
    Invoke-Tool $makeappx pack /d $layout /p $msix /o
    Write-Output "Store package $packageVersion"

    # Checked last, so that both files are in the job's artifacts even if it
    # fails. The CI runner (Windows Server Core, no dcomp.dll) can't start
    # tape.exe, so these checks read the file instead.
    if ($env:TAPE_RELEASE_TAG) {
        $contents = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
        if (!$contents.Contains($env:TAPE_RELEASE_TAG)) {
            throw "tape.exe does not contain its release tag $env:TAPE_RELEASE_TAG."
        }
    }
    # Every DLL that tape.exe imports must come with Windows 10 2004:
    # otherwise Windows won't start it, without an error message.
    $dumpbin = & "${env:ProgramFiles(x86)}/Microsoft Visual Studio/Installer/vswhere.exe" -latest -products * `
        -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1
    if (!$dumpbin) { throw "Visual Studio's dumpbin.exe is required." }
    $imports = Invoke-Tool $dumpbin /nologo /dependents $exe |
        ForEach-Object { if ($_ -match '^\s+(\S+\.dll)\s*$') { $Matches[1].ToLowerInvariant() } } |
        Sort-Object -Unique
    if (!$imports) { throw 'dumpbin listed no DLLs imported by tape.exe.' }
    $windowsDlls = @(
        'advapi32.dll', 'bcrypt.dll', 'bcryptprimitives.dll', 'comctl32.dll', 'd3d11.dll', 'dcomp.dll',
        'dwmapi.dll', 'dwrite.dll', 'dxgi.dll', 'gdi32.dll', 'icuuc.dll', 'imm32.dll', 'iphlpapi.dll',
        'kernel32.dll', 'mmdevapi.dll', 'ntdll.dll', 'ole32.dll', 'oleaut32.dll', 'shell32.dll',
        'uiautomationcore.dll', 'user32.dll', 'userenv.dll', 'winmm.dll', 'ws2_32.dll',
        # Not part of Windows: see the commented crt-static in .cargo/config.toml.
        'vcruntime140.dll'
    )
    $unknown = $imports | Where-Object { $_ -notlike 'api-ms-win-*' -and $windowsDlls -notcontains $_ }
    if ($unknown) { throw "tape.exe imports DLLs that may not come with Windows: $($unknown -join ', ')." }
    Write-Output "tape.exe imports $($imports.Count) Windows DLLs."
} finally {
    Pop-Location
}
