param(
    [string]$TargetDir = "",
    [switch]$Force
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Root)) {
    $Root = (Get-Location).Path
}

if ([string]::IsNullOrWhiteSpace($TargetDir)) {
    $TargetDir = Join-Path $Root "runtime\eloquent"
}

$LiteRtVersion = "0.21.0"
$ModelFileName = "gemma-4-E2B-it.litertlm"
$ModelExpectedBytes = 2481831936
$ModelUrl = "https://huggingface.co/litert-community/gemma-4-E2B-it-litert-lm/resolve/main/$ModelFileName"

New-Item -ItemType Directory -Path $TargetDir -Force | Out-Null

$requiredDlls = @("litert-lm.dll", "dxcompiler.dll", "dxil.dll")
$dllsMissing = $Force -or (@($requiredDlls | Where-Object { -not (Test-Path -LiteralPath (Join-Path $TargetDir $_)) }).Count -gt 0)

if ($dllsMissing) {
    Write-Host "Fetching litert-lm-api $LiteRtVersion Windows x64 wheel metadata from PyPI..." -ForegroundColor Cyan
    $pypiMeta = Invoke-RestMethod -Uri "https://pypi.org/pypi/litert-lm-api/$LiteRtVersion/json"
    $wheelEntry = $pypiMeta.urls | Where-Object { $_.filename -like "*win_amd64.whl" } | Select-Object -First 1
    if (-not $wheelEntry) {
        throw "Could not locate win_amd64 wheel for litert-lm-api $LiteRtVersion on PyPI."
    }

    $tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("prism-eloquent-" + [System.Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null
    try {
        $whlPath = Join-Path $tmpDir $wheelEntry.filename
        Write-Host "Downloading $($wheelEntry.filename)..." -ForegroundColor Cyan
        & curl.exe -fL --retry 3 --retry-delay 2 -o $whlPath $wheelEntry.url
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to download $($wheelEntry.url) (curl exit code $LASTEXITCODE)"
        }

        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $zip = [System.IO.Compression.ZipFile]::OpenRead($whlPath)
        try {
            foreach ($dllName in $requiredDlls) {
                $entryPath = "litert_lm/$dllName"
                $entry = $zip.Entries | Where-Object { $_.FullName -eq $entryPath } | Select-Object -First 1
                if (-not $entry) {
                    throw "Expected DLL '$entryPath' not found inside $($wheelEntry.filename)"
                }
                $destPath = Join-Path $TargetDir $dllName
                Write-Host "Extracting $dllName -> $destPath" -ForegroundColor DarkGray
                [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $destPath, $true)
            }
        } finally {
            $zip.Dispose()
        }
    } finally {
        if (Test-Path -LiteralPath $tmpDir) {
            Remove-Item -LiteralPath $tmpDir -Recurse -Force
        }
    }
} else {
    Write-Host "LiteRT-LM runtime DLLs already present in $TargetDir" -ForegroundColor Green
}

$modelPath = Join-Path $TargetDir $ModelFileName
$modelValid = $false
if (-not $Force -and (Test-Path -LiteralPath $modelPath)) {
    $actualSize = (Get-Item -LiteralPath $modelPath).Length
    if ($actualSize -eq $ModelExpectedBytes) {
        $modelValid = $true
        Write-Host "$ModelFileName already present ($actualSize bytes)." -ForegroundColor Green
    } else {
        Write-Host "Existing $ModelFileName is $actualSize bytes (expected $ModelExpectedBytes bytes); resuming download..." -ForegroundColor Yellow
    }
}

if (-not $modelValid) {
    Write-Host "Downloading $ModelFileName (~2.48 GB) from Hugging Face..." -ForegroundColor Cyan
    & curl.exe -fL -C - --retry 5 --retry-delay 3 -o $modelPath $ModelUrl
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to download $ModelUrl (curl exit code $LASTEXITCODE)"
    }
    $downloadedSize = (Get-Item -LiteralPath $modelPath).Length
    if ($downloadedSize -ne $ModelExpectedBytes) {
        Write-Warning "Downloaded $ModelFileName size is $downloadedSize bytes (expected $ModelExpectedBytes bytes)."
    } else {
        Write-Host "Downloaded $ModelFileName successfully ($downloadedSize bytes)." -ForegroundColor Green
    }
}

Write-Host ""
Write-Host "Eloquent offline GPU runtime ready in: $TargetDir" -ForegroundColor Green
Get-ChildItem -LiteralPath $TargetDir | Select-Object Name, @{Name="SizeMB";Expression={[math]::Round($_.Length / 1MB, 2)}} | Format-Table -AutoSize
