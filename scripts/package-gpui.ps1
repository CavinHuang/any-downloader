param(
    [string]$OutDir = ".smoke/dist",
    [switch]$SkipBuild,
    [switch]$SkipInstaller,
    [switch]$RequireInstaller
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

if ($Version -match '^(\d+)\.(\d+)\.(\d+)') {
    $ViVersion = "$($Matches[1]).$($Matches[2]).$($Matches[3]).0"
} else {
    $ViVersion = "0.9.0.0"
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

# Optional isolated per-user NSIS preview installer (never executed here)
$InstallerName = $null
$InstallerBytes = $null
$InstallerHash = $null
if (-not $SkipInstaller) {
    $NsisCandidates = @()
    $NsisCmd = Get-Command makensis -ErrorAction SilentlyContinue
    if ($NsisCmd) {
        $NsisCandidates += $NsisCmd.Source
    }
    if ($env:LOCALAPPDATA) {
        $NsisCandidates += (Join-Path $env:LOCALAPPDATA "tauri\NSIS\makensis.exe")
    }
    $NsisCandidates += "C:\Program Files (x86)\NSIS\makensis.exe"
    $NsisCandidates += "C:\Program Files\NSIS\makensis.exe"
    $Makensis = $NsisCandidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1

    if (-not $Makensis) {
        if ($RequireInstaller) {
            throw "makensis.exe not found (checked: $($NsisCandidates -join ', '))"
        }
        Write-Host "Skipping NSIS installer: makensis.exe not found."
    } else {
        $NsiScript = Join-Path $RepoRoot "scripts\gpui-installer.nsi"
        $IconFile = Join-Path $RepoRoot "src-tauri\icons\icon.ico"
        $CandidateName = "Anything-GPUI-v$Version-windows-x64-setup.exe"
        $InstallerPath = Join-Path $ResolvedOut $CandidateName
        $NsisArgs = @(
            "/V3",
            "/NOCD",
            "-DPRODUCT_VERSION=$Version",
            "-DVI_VERSION=$ViVersion",
            "-DSTAGE_DIR=$BundleStage",
            "-DICON_FILE=$IconFile",
            "-DOUT_FILE=$InstallerPath"
        )
        if ($License) {
            $NsisArgs += "-DHAS_LICENSE=1"
            $NsisArgs += "-DLICENSE_FILE=$($License.Name)"
        }
        $NsisArgs += $NsiScript
        & $Makensis @NsisArgs
        if ($LASTEXITCODE -ne 0) {
            throw "makensis.exe failed with exit code $LASTEXITCODE"
        }
        if (-not (Test-Path $InstallerPath)) {
            throw "Expected installer was not produced: $InstallerPath"
        }
        $InstItem = Get-Item $InstallerPath
        if ($InstItem.Length -le 1MB) {
            throw "Installer size looks unexpectedly small ($($InstItem.Length) bytes): $InstallerPath"
        }
        if ([string]::IsNullOrWhiteSpace($InstItem.VersionInfo.ProductName)) {
            throw "Missing embedded VersionInfo.ProductName on $InstallerPath"
        }
        $InstallerName = $CandidateName
        $InstallerBytes = $InstItem.Length
        $InstallerHash = (Get-FileHash -Algorithm SHA256 $InstallerPath).Hash
        Write-Host "Packaged installer $InstallerPath ($InstallerBytes bytes, SHA256 $InstallerHash)"
    }
}

# Compute checksums and isolated preview manifest
$ExeHash = (Get-FileHash -Algorithm SHA256 $ExePath).Hash
$PkgHash = (Get-FileHash -Algorithm SHA256 $PkgPath).Hash
$ExtHash = (Get-FileHash -Algorithm SHA256 $ExtZip).Hash
$PkgBytes = (Get-Item $PkgPath).Length
$ExeBytes = (Get-Item $ExePath).Length

$Checksums = @(
    "$ExeHash  anything-native-preview.exe"
    "$ExtHash  anything-downloader-extension.zip"
    "$PkgHash  $PkgName"
)
if ($InstallerName) {
    $Checksums += "$InstallerHash  $InstallerName"
}
$Checksums | Set-Content -Encoding utf8 (Join-Path $ResolvedOut "SHA256SUMS.txt")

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
    installer_artifact = $InstallerName
    installer_size_bytes = $InstallerBytes
    installer_sha256 = $InstallerHash
    requires_minisign_before_release = $true
}
$Manifest | ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8 (Join-Path $ResolvedOut "gpui-preview-manifest.json")

Remove-Item -Recurse -Force $StageDir
Write-Host "Packaged $PkgPath ($PkgBytes bytes, SHA256 $PkgHash)"
