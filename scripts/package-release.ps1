param(
    [switch]$SkipBuild,
    [string]$OutDir = ""
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

# Parse workspace version from Cargo.toml
$cargoToml = Get-Content (Join-Path $RepoRoot "Cargo.toml") -Raw
if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "Could not parse workspace version from Cargo.toml"
}

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $RepoRoot "target\dist\v$Version"
}
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

Write-Host "==> Packaging Keystone v$Version -> $OutDir" -ForegroundColor Cyan

if (-not $SkipBuild) {
    if (Test-Path "C:\msys64\ucrt64\bin") {
        $env:PATH = "C:\msys64\ucrt64\bin;" + $env:PATH
    }
    Write-Host "==> Running workspace tests..." -ForegroundColor Cyan
    cargo test --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }

    Write-Host "==> Building release binary..." -ForegroundColor Cyan
    cargo build -p keystone --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }
}

$ReleaseExe = Join-Path $RepoRoot "target\release\keystone.exe"
if (-not (Test-Path $ReleaseExe)) {
    throw "Release binary not found at $ReleaseExe"
}

$Makensis = "C:\Program Files (x86)\NSIS\makensis.exe"
if (-not (Test-Path $Makensis)) {
    $cmd = Get-Command makensis -ErrorAction SilentlyContinue
    if ($cmd) { $Makensis = $cmd.Source } else { throw "NSIS makensis.exe not found" }
}

$SetupName = "Keystone_${Version}_x64-setup.exe"
$SetupPath = Join-Path $OutDir $SetupName
$NsiScript = Join-Path $RepoRoot "packaging\windows\keystone.nsi"
$IconPath  = Join-Path $RepoRoot "resources\icons\icon.ico"
$ReadmePath = Join-Path $RepoRoot "README.md"

Write-Host "==> Compiling NSIS installer ($SetupName)..." -ForegroundColor Cyan
& $Makensis `
    "/INPUTCHARSET" "UTF8" `
    "/DPRODUCT_VERSION=$Version" `
    "/DBINARY_PATH=$ReleaseExe" `
    "/DICON_PATH=$IconPath" `
    "/DREADME_PATH=$ReadmePath" `
    "/DOUT_FILE=$SetupPath" `
    $NsiScript
if ($LASTEXITCODE -ne 0) { throw "makensis failed" }

# Portable binary + ZIP
$PortableExe = Join-Path $OutDir "keystone.exe"
Copy-Item $ReleaseExe $PortableExe -Force

$ZipStage = Join-Path $OutDir "_zip_stage"
Remove-Item $ZipStage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Path $ZipStage -Force | Out-Null
Copy-Item $ReleaseExe (Join-Path $ZipStage "keystone.exe")
Copy-Item $ReadmePath (Join-Path $ZipStage "README.md")
$ZipName = "keystone-v${Version}-windows-x86_64.zip"
$ZipPath = Join-Path $OutDir $ZipName
Remove-Item $ZipPath -Force -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $ZipStage "*") -DestinationPath $ZipPath
Remove-Item $ZipStage -Recurse -Force

# Compute SHA-256 checksums
$SetupSha = (Get-FileHash $SetupPath -Algorithm SHA256).Hash.ToLower()
$PortableSha = (Get-FileHash $PortableExe -Algorithm SHA256).Hash.ToLower()
$ZipSha = (Get-FileHash $ZipPath -Algorithm SHA256).Hash.ToLower()
$SetupSize = (Get-Item $SetupPath).Length

# Generate latest.json for Keystone's in-app auto-updater
$BaseDl = "https://github.com/ALiingg/Keystone/releases/download/v$Version"
$LatestJson = [ordered]@{
    version          = $Version
    pub_date         = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    notes            = "Keystone v$Version — Windows NSIS Installer & Auto-Updater, StyledText VT100 Terminal, Multi-Tab DB Studio & Native MCP Server."
    installer_url    = "$BaseDl/$SetupName"
    installer_sha256 = $SetupSha
    installer_size   = $SetupSize
    portable_url     = "$BaseDl/keystone.exe"
    portable_sha256  = $PortableSha
} | ConvertTo-Json -Depth 4

$ManifestPath = Join-Path $OutDir "latest.json"
[System.IO.File]::WriteAllText($ManifestPath, $LatestJson, (New-Object System.Text.UTF8Encoding($false)))

Write-Host ""
Write-Host "=== Release Artifacts Ready (v$Version) ===" -ForegroundColor Green
Write-Host "  Installer : $SetupPath ($([math]::Round($SetupSize / 1MB, 2)) MB) SHA256=$SetupSha"
Write-Host "  Portable  : $PortableExe SHA256=$PortableSha"
Write-Host "  Zip       : $ZipPath SHA256=$ZipSha"
Write-Host "  Manifest  : $ManifestPath"
