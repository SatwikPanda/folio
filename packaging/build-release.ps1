param(
    [string]$Tag = "",
    [switch]$SkipBuild,
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Root)) {
    $Root = (Get-Location).Path
}

function Find-IsccExe {
    $fromPath = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    if ($fromPath -and (Test-Path -LiteralPath $fromPath.Source)) {
        return $fromPath.Source
    }

    $candidates = @(
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe",
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
    )

    foreach ($candidate in $candidates) {
        if (-not [string]::IsNullOrWhiteSpace($candidate) -and (Test-Path -LiteralPath $candidate)) {
            return $candidate
        }
    }

    return $null
}

function Find-FxcExe {
    if (-not [string]::IsNullOrWhiteSpace($env:GPUI_FXC_PATH) -and (Test-Path -LiteralPath $env:GPUI_FXC_PATH)) {
        return $env:GPUI_FXC_PATH
    }

    $fromPath = Get-Command "fxc.exe" -ErrorAction SilentlyContinue
    if ($fromPath -and (Test-Path -LiteralPath $fromPath.Source)) {
        return $fromPath.Source
    }

    $kitRoots = @(
        "C:\Program Files (x86)\Windows Kits\10\bin",
        "C:\Program Files\Windows Kits\10\bin"
    )
    foreach ($root in $kitRoots) {
        if (-not (Test-Path -LiteralPath $root)) { continue }
        $versions = Get-ChildItem -LiteralPath $root -Directory -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending
        foreach ($ver in $versions) {
            foreach ($arch in @("x64", "x86", "arm64")) {
                $candidate = Join-Path $ver.FullName "$arch\fxc.exe"
                if (Test-Path -LiteralPath $candidate) {
                    return $candidate
                }
            }
        }
    }

    return $null
}

Push-Location $Root
try {
    $cargoToml = Get-Content -LiteralPath (Join-Path $Root "Cargo.toml") -Raw
    $verMatch = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $verMatch.Success) {
        throw "Failed to parse version from Cargo.toml"
    }
    $cargoVersion = $verMatch.Groups[1].Value

    if ([string]::IsNullOrWhiteSpace($Tag)) {
        $Tag = "v$cargoVersion"
    } else {
        $Tag = $Tag.Trim()
    }

    $strippedTag = $Tag.TrimStart("v", "V")
    if ($strippedTag -match '^\d+\.\d+\.\d+(\.\d+)?$') {
        $installerVersion = $strippedTag
    } else {
        $installerVersion = $cargoVersion
    }

    if (-not $SkipTests) {
        Write-Host "Running unit tests (cargo test --locked)..." -ForegroundColor Cyan
        & cargo test --locked
        if ($LASTEXITCODE -ne 0) {
            throw "cargo test --locked failed with exit code $LASTEXITCODE"
        }
    }

    if (-not $SkipBuild) {
        $fxcExe = Find-FxcExe
        if ($fxcExe -and [string]::IsNullOrWhiteSpace($env:GPUI_FXC_PATH)) {
            $env:GPUI_FXC_PATH = $fxcExe
            Write-Host "Using fxc.exe: $fxcExe" -ForegroundColor DarkGray
        }
        Write-Host "Building release binary (cargo build --release --locked)..." -ForegroundColor Cyan
        & cargo build --release --locked
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release --locked failed with exit code $LASTEXITCODE"
        }
    }

    $exeSrc = Join-Path $Root "target\release\prism-local.exe"
    if (-not (Test-Path -LiteralPath $exeSrc)) {
        throw "Release binary not found at $exeSrc"
    }

    $isccExe = Find-IsccExe
    if (-not $isccExe) {
        throw "Inno Setup compiler (ISCC.exe) not found. Install Inno Setup 6 (e.g. winget install JRSoftware.InnoSetup) and retry."
    }

    $distDir = Join-Path $Root "dist"
    $stageDir = Join-Path $distDir "stage"
    if (Test-Path -LiteralPath $stageDir) {
        Remove-Item -LiteralPath $stageDir -Recurse -Force
    }
    New-Item -ItemType Directory -Path $stageDir -Force | Out-Null

    $issPath = Join-Path $Root "packaging\prism-local.iss"
    Write-Host "Compiling Windows installer with $isccExe (version=$installerVersion, tag=$Tag)..." -ForegroundColor Cyan
    & $isccExe "/DMyAppVersion=$installerVersion" "/DMyAppTag=$Tag" $issPath
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC.exe failed with exit code $LASTEXITCODE"
    }

    $setupName = "prism-local-$Tag-windows-x86_64-setup.exe"
    $setupPath = Join-Path $distDir $setupName
    if (-not (Test-Path -LiteralPath $setupPath)) {
        throw "Expected installer was not generated at $setupPath"
    }

    $exeDistName = "prism-local.exe"
    $exeDistPath = Join-Path $distDir $exeDistName
    Copy-Item -LiteralPath $exeSrc -Destination $exeDistPath -Force

    Copy-Item -LiteralPath $exeSrc -Destination (Join-Path $stageDir "prism-local.exe") -Force
    Copy-Item -LiteralPath (Join-Path $Root "README.md") -Destination (Join-Path $stageDir "README.md") -Force
    $changelogSrc = Join-Path $Root "changelog\changelog.md"
    if (Test-Path -LiteralPath $changelogSrc) {
        $changelogStage = Join-Path $stageDir "changelog"
        New-Item -ItemType Directory -Path $changelogStage -Force | Out-Null
        Copy-Item -LiteralPath $changelogSrc -Destination (Join-Path $changelogStage "changelog.md") -Force
    }

    $videosSrc = Join-Path $Root "assets\videos"
    if (Test-Path -LiteralPath $videosSrc) {
        $mp4Files = Get-ChildItem -LiteralPath $videosSrc -Filter "*.mp4" -File -ErrorAction SilentlyContinue
        if ($mp4Files) {
            $videosStage = Join-Path $stageDir "assets\videos"
            New-Item -ItemType Directory -Path $videosStage -Force | Out-Null
            foreach ($mp4 in $mp4Files) {
                Copy-Item -LiteralPath $mp4.FullName -Destination (Join-Path $videosStage $mp4.Name) -Force
            }
            Write-Host "Bundling $($mp4Files.Count) onboarding video(s) into portable zip..." -ForegroundColor Cyan
        }
    }

    $eloquentSrc = Join-Path $Root "runtime\eloquent"
    if (Test-Path -LiteralPath $eloquentSrc) {
        Write-Host "Bundling Eloquent offline GPU runtime from $eloquentSrc..." -ForegroundColor Cyan
        $eloquentStage = Join-Path $stageDir "eloquent"
        Copy-Item -LiteralPath $eloquentSrc -Destination $eloquentStage -Recurse -Force
    }

    $zipName = "prism-local-$Tag-windows-x86_64.zip"
    $zipPath = Join-Path $distDir $zipName
    Compress-Archive -Path "$stageDir\*" -DestinationPath $zipPath -CompressionLevel Fastest -Force
    Remove-Item -LiteralPath $stageDir -Recurse -Force

    $checksums = @()
    foreach ($file in @($setupName, $zipName, $exeDistName)) {
        $hash = (Get-FileHash -LiteralPath (Join-Path $distDir $file) -Algorithm SHA256).Hash.ToLowerInvariant()
        $checksums += "$hash  $file"
    }
    $checksumsPath = Join-Path $distDir "SHA256SUMS.txt"
    $checksums | Set-Content -LiteralPath $checksumsPath -Encoding utf8

    Write-Host ""
    Write-Host "Release artifacts ready in $distDir`:" -ForegroundColor Green
    Write-Host "  - $setupName"
    Write-Host "  - $zipName"
    Write-Host "  - $exeDistName"
    Write-Host "  - SHA256SUMS.txt"
} finally {
    Pop-Location
}
