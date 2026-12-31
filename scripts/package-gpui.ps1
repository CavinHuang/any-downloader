param(
    [string]$OutDir = ".smoke/dist",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$NativeDir = Join-Path $RepoRoot "native-ui"
$ResolvedOut = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $RepoRoot $OutDir }

# Read package version from native-ui/Cargo.toml
$CargoToml = Get-Content (Join-Path $NativeDir "Cargo.toml") -Raw
if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "Could not parse version from native-ui/Cargo.toml"
}

if (-not $SkipBuild) {
    Push-Location $NativeDir
    try {
        cargo +1.100.1 build --release --locked
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release --locked failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

$Candidates = @()
if ($env:CARGO_TARGET_DIR) {
    $Candidates += Join-Path $env:CARGO_TARGET_DIR "release\anything-native-preview.exe"
}
$Candidates += Join-Path $NativeDir "target\release\anything-native-preview.exe"
$ExePath = $Candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $ExePath) {
    throw "Could not find built anything-native-preview.exe (checked: $($Candidates -join ', '))"
}

$VerInfo = (Get-Item $ExePath).VersionInfo
if ([string]::IsNullOrWhiteSpace($VerInfo.ProductName) -or [string]::IsNullOrWhiteSpace($VerInfo.FileVersion)) {
    throw "Missing embedded Windows FileVersionInfo on $ExePath"
}

$StageDir = Join-Path $ResolvedOut "_stage"
$ExtStageDir = Join-Path $StageDir "anything-downloader-extension"
if (Test-Path $ResolvedOut) {
    Remove-Item -Recurse -Force $ResolvedOut
}
New-Item -ItemType Directory -Force -Path $ResolvedOut, $ExtStageDir | Out-Null

# Pack browser extension (excluding test fixtures)
Copy-Item -Path (Join-Path $RepoRoot "extension\*") -Destination $ExtStageDir -Recurse -Force
Get-ChildItem -Path $ExtStageDir -Recurse -Directory -Filter "fixtures" | Remove-Item -Recurse -Force
$ExtZip = Join-Path $ResolvedOut "anything-downloader-extension.zip"
Compress-Archive -Path "$ExtStageDir\*" -DestinationPath $ExtZip -Force

# Assemble portable GPUI preview package
$BundleStage = Join-Path $StageDir "bundle"
New-Item -ItemType Directory -Force -Path $BundleStage | Out-Null
Copy-Item -Path $ExePath -Destination (Join-Path $BundleStage "anything-native-preview.exe") -Force
Copy-Item -Path (Join-Path $NativeDir "README.md") -Destination (Join-Path $BundleStage "README.md") -Force
Copy-Item -Path $ExtZip -Destination (Join-Path $BundleStage "anything-downloader-extension.zip") -Force
$License = Get-ChildItem -Path $RepoRoot -File -Filter "LICENSE*" | Select-Object -First 1
if ($License) {
    Copy-Item -Path $License.FullName -Destination (Join-Path $BundleStage $License.Name) -Force
}

$PkgName = "Anything-GPUI-v$Version-windows-x64.zip"
$PkgPath = Join-Path $ResolvedOut $PkgName
Compress-Archive -Path "$BundleStage\*" -DestinationPath $PkgPath -Force

# Compute checksums and isolated preview manifest
$ExeHash = (Get-FileHash -Algorithm SHA256 $ExePath).Hash
$PkgHash = (Get-FileHash -Algorithm SHA256 $PkgPath).Hash
$ExtHash = (Get-FileHash -Algorithm SHA256 $ExtZip).Hash
$PkgBytes = (Get-Item $PkgPath).Length
$ExeBytes = (Get-Item $ExePath).Length

@(
    "$ExeHash  anything-native-preview.exe"
    "$ExtHash  anything-downloader-extension.zip"
    "$PkgHash  $PkgName"
) | Set-Content -Encoding utf8 (Join-Path $ResolvedOut "SHA256SUMS.txt")

$Manifest = [ordered]@{
    version = $Version
    channel = "gpui-preview"
    target = "windows-x86_64"
    product_name = $VerInfo.ProductName
    file_version = $VerInfo.FileVersion
    artifact = $PkgName
    size_bytes = $PkgBytes
    sha256 = $PkgHash
    executable_size_bytes = $ExeBytes
    executable_sha256 = $ExeHash
    extension_zip = "anything-downloader-extension.zip"
    extension_sha256 = $ExtHash
    requires_minisign_before_release = $true
}
$Manifest | ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8 (Join-Path $ResolvedOut "gpui-preview-manifest.json")

Remove-Item -Recurse -Force $StageDir
Write-Host "Packaged $PkgPath ($PkgBytes bytes, SHA256 $PkgHash)"
