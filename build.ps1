param(
    [switch]$Release,
    [switch]$Run,
    [string]$ShadersDir = ""
)

$ErrorActionPreference = "Stop"

if (Test-Path "C:\msys64\ucrt64\bin") {
    $env:PATH = "C:\msys64\ucrt64\bin;" + $env:PATH
}

if ($ShadersDir -ne "") {
    $env:GPUI_SHADERS_DIR = $ShadersDir
} elseif (-not $env:GPUI_SHADERS_DIR) {
    $localShaders = Join-Path $PSScriptRoot "target\gpui-shaders"
    $siblingShaders = Join-Path (Split-Path $PSScriptRoot -Parent) "cliplite-rs\target\gpui-shaders"
    if (Test-Path $localShaders) {
        $env:GPUI_SHADERS_DIR = $localShaders
    } elseif (Test-Path $siblingShaders) {
        $env:GPUI_SHADERS_DIR = $siblingShaders
    }
}

Push-Location $PSScriptRoot
try {
    if ($Release) {
        cargo build --release -p keystone
        $bin = Join-Path $PSScriptRoot "target\release\keystone.exe"
    } else {
        cargo build -p keystone
        $bin = Join-Path $PSScriptRoot "target\debug\keystone.exe"
    }
    Write-Host "Build succeeded: $bin" -ForegroundColor Green
    if ($Run) {
        Start-Process -FilePath $bin
    }
} finally {
    Pop-Location
}
