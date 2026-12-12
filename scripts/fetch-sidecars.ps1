<#
.SYNOPSIS
    VoxForge-RS v2.1 Windows 사이드카 엔진 및 격리 ONNX Runtime DLL 수집 스크립트.
    각 엔진은 DLL(ggml.dll, onnxruntime.dll 등) 충돌을 원천 차단하기 위해
    src-tauri/resources/engines/<engine>/ 독립 폴더에 배치됩니다.
#>
param(
    [switch]$LegacyCpu,
    [switch]$SkipFfmpeg,
    [switch]$SkipLlama,
    [switch]$SkipCrispAsr,
    [switch]$SkipOrt
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$EnginesRoot = Join-Path $RepoRoot "src-tauri\resources\engines"
$TempDir = Join-Path $env:TEMP "voxforge_sidecars_dl"

New-Item -ItemType Directory -Force -Path $EnginesRoot | Out-Null
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

function Download-And-Extract($Url, $ZipName, $ExtractDir) {
    $zipPath = Join-Path $TempDir $ZipName
    $maxAttempts = 4
    $downloaded = $false
    for ($attempt = 1; $attempt -le $maxAttempts; $attempt++) {
        try {
            Write-Host "[VoxForge] Downloading $ZipName (attempt $attempt/$maxAttempts) ..."
            Invoke-WebRequest -Uri $Url -OutFile $zipPath -UseBasicParsing -TimeoutSec 120
            $downloaded = $true
            break
        } catch {
            Write-Warning "[VoxForge] Download attempt $attempt failed for $ZipName : $($_.Exception.Message)"
            if ($attempt -lt $maxAttempts) {
                Start-Sleep -Seconds (5 * $attempt)
            }
        }
    }
    if (-not $downloaded) {
        throw "Failed to download $ZipName from $Url after $maxAttempts attempts."
    }
    if (Test-Path $ExtractDir) { Remove-Item -Recurse -Force $ExtractDir }
    Expand-Archive -Path $zipPath -DestinationPath $ExtractDir -Force
}

# 1. FFmpeg & FFprobe (정적 단일 exe, 외부 DLL 의존성 없음)
if (-not $SkipFfmpeg) {
    $ffTarget = Join-Path $EnginesRoot "ffmpeg"
    New-Item -ItemType Directory -Force -Path $ffTarget | Out-Null
    $ffExtract = Join-Path $TempDir "ffmpeg"
    Download-And-Extract `
        "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip" `
        "ffmpeg-win64.zip" `
        $ffExtract
    Get-ChildItem -Path $ffExtract -Recurse -Include "ffmpeg.exe","ffprobe.exe" | ForEach-Object {
        Copy-Item $_.FullName -Destination $ffTarget -Force
    }
    Write-Host "[OK] FFmpeg -> $ffTarget"
}

# 2. llama.cpp CPU Windows x64 (b13171, companion ggml/llama DLL 포함 격리 배치)
if (-not $SkipLlama) {
    $llamaTarget = Join-Path $EnginesRoot "llama-cpu"
    New-Item -ItemType Directory -Force -Path $llamaTarget | Out-Null
    $llamaExtract = Join-Path $TempDir "llama-cpu"
    Download-And-Extract `
        "https://github.com/ggml-org/llama.cpp/releases/download/b13171/llama-b13171-bin-win-cpu-x64.zip" `
        "llama-b13171-win-cpu-x64.zip" `
        $llamaExtract
    Get-ChildItem -Path $llamaExtract -Recurse -Include "llama-server.exe","*.dll" | ForEach-Object {
        Copy-Item $_.FullName -Destination $llamaTarget -Force
    }
    Write-Host "[OK] llama-server (CPU) -> $llamaTarget"
}

# 3. CrispASR (Cohere Transcribe 2 Nano/2B GGUF CPU 엔진 — -LegacyCpu 시 non-AVX2 빌드 수집)
if (-not $SkipCrispAsr) {
    $asrTarget = Join-Path $EnginesRoot "crispasr-cpu"
    New-Item -ItemType Directory -Force -Path $asrTarget | Out-Null
    $asrExtract = Join-Path $TempDir "crispasr-cpu"
    $asrAsset = if ($LegacyCpu) { "crispasr-windows-x86_64-cpu-legacy.zip" } else { "crispasr-windows-x86_64-cpu.zip" }
    Download-And-Extract `
        "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.59/$asrAsset" `
        $asrAsset `
        $asrExtract
    Get-ChildItem -Path $asrExtract -Recurse -Include "*.exe","*.dll" | ForEach-Object {
        Copy-Item $_.FullName -Destination $asrTarget -Force
    }
    Write-Host "[OK] CrispASR ($asrAsset) -> $asrTarget"
}

# 4. 격리 ONNX Runtime DLL (System32 구버전 충돌 차단)
if (-not $SkipOrt) {
    $ortTarget = Join-Path $EnginesRoot "ort"
    New-Item -ItemType Directory -Force -Path $ortTarget | Out-Null
    $ortExtract = Join-Path $TempDir "ort"
    Download-And-Extract `
        "https://github.com/microsoft/onnxruntime/releases/download/v1.31.1/onnxruntime-win-x64-1.31.1.zip" `
        "onnxruntime-win-x64-1.31.1.zip" `
        $ortExtract
    Get-ChildItem -Path $ortExtract -Recurse -Include "onnxruntime.dll","onnxruntime_providers_shared.dll" | ForEach-Object {
        Copy-Item $_.FullName -Destination $ortTarget -Force
    }
    Write-Host "[OK] ONNX Runtime DLL -> $ortTarget"
}

Remove-Item -Recurse -Force $TempDir -ErrorAction SilentlyContinue
Write-Host "[VoxForge] 모든 Windows 사이드카 엔진 준비 완료!"
