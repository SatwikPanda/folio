param(
    [switch]$Release,
    [switch]$Restart
)

$ErrorActionPreference = "Stop"

$Root = $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Root)) {
    $Root = (Get-Location).Path
}

$DxVersion = "v0.7.10"
$ToolsDir = Join-Path $Root "target\tools"

function Ensure-DxCli {
    $onPath = Get-Command dx -ErrorAction SilentlyContinue
    if ($onPath) {
        return $onPath.Source
    }

    $localDx = Join-Path $ToolsDir "dx.exe"
    if (Test-Path -LiteralPath $localDx) {
        return $localDx
    }

    $arch = if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq [System.Runtime.InteropServices.Architecture]::Arm64) {
        "aarch64-pc-windows-msvc"
    } else {
        "x86_64-pc-windows-msvc"
    }
    $zipName = "dx-$arch.zip"
    $url = "https://github.com/DioxusLabs/dioxus/releases/download/$DxVersion/$zipName"

    Write-Host "Dioxus CLI (dx) not found. Downloading $DxVersion ($arch)..." -ForegroundColor Yellow
    New-Item -ItemType Directory -Path $ToolsDir -Force | Out-Null
    $zipPath = Join-Path $ToolsDir $zipName
    try {
        Invoke-WebRequest -Uri $url -OutFile $zipPath -UseBasicParsing
        Expand-Archive -Path $zipPath -DestinationPath $ToolsDir -Force
        Remove-Item -LiteralPath $zipPath -Force -ErrorAction SilentlyContinue
    } catch {
        Write-Host "Failed to download dx from $url" -ForegroundColor Red
        Write-Host "Install manually via: cargo binstall dioxus-cli" -ForegroundColor Yellow
        Write-Host "Or fall back to restart-based dev mode via: .\dev.ps1 -Restart" -ForegroundColor Yellow
        throw
    }

    $found = Get-ChildItem -Path $ToolsDir -Filter "dx.exe" -Recurse | Select-Object -First 1
    if (-not $found) {
        throw "Downloaded archive did not contain dx.exe"
    }
    return $found.FullName
}

function Import-MsvcEnv {
    if ($env:LIB -and ($env:LIB -match "Windows Kits")) {
        return
    }
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path -LiteralPath $vswhere)) {
        return
    }
    $vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ([string]::IsNullOrWhiteSpace($vsPath)) {
        return
    }
    $vcvars = Join-Path $vsPath "VC\Auxiliary\Build\vcvars64.bat"
    if (-not (Test-Path -LiteralPath $vcvars)) {
        return
    }
    $lines = cmd /c "`"$vcvars`" >nul 2>&1 && set"
    foreach ($line in $lines) {
        if ($line -match "^(LIB|LIBPATH|INCLUDE|PATH|WindowsSdkDir|WindowsSDKVersion|VCToolsInstallDir)=(.*)$") {
            [System.Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], "Process")
        }
    }
}

if (-not $Release -and -not $Restart) {
    $dxExe = Ensure-DxCli
    Import-MsvcEnv
    # Workaround for upstream dioxus-cli v0.7.10 bug: cached libdeps-*.a skips writing rlibs-*.txt,
    # causing rust-lld to drop libstd/libcore on subsequent launches.
    Get-ChildItem -Path (Join-Path $Root "target") -Filter "libdeps-*.a" -Recurse -ErrorAction SilentlyContinue |
        Remove-Item -Force -ErrorAction SilentlyContinue
    Write-Host "Starting Prism true in-process hot-reload via Subsecond ($dxExe)..." -ForegroundColor Cyan
    Write-Host "UI edits & assets/ changes patch live without reopening the window." -ForegroundColor Green
    Write-Host "Use '.\dev.ps1 -Restart' after structural changes (Cargo.toml, struct fields, enums)." -ForegroundColor DarkGray

    Push-Location $Root
    try {
        & $dxExe serve --hot-patch --desktop --features hot-reload --profile hot-dev --skip-assets --open false
        exit $LASTEXITCODE
    } finally {
        Pop-Location
    }
}

$ProfileDir = if ($Release) { "release" } else { "debug" }
$BuiltExe = Join-Path $Root ("target\" + $ProfileDir + "\prism-local.exe")
$RunDir = Join-Path $Root "target\dev-run"
$WatchDirs = @(
    (Join-Path $Root "src"),
    (Join-Path $Root "assets")
)
$WatchFiles = @(
    (Join-Path $Root "Cargo.toml")
)

$env:CARGO_TERM_COLOR = "always"

function Get-SourceFingerprint {
    $entries = New-Object System.Collections.Generic.List[string]
    foreach ($dir in $WatchDirs) {
        if (Test-Path -LiteralPath $dir) {
            foreach ($filePath in [System.IO.Directory]::EnumerateFiles($dir, "*", [System.IO.SearchOption]::AllDirectories)) {
                try {
                    $info = [System.IO.FileInfo]::new($filePath)
                    $entries.Add("$($info.FullName)|$($info.LastWriteTimeUtc.Ticks)|$($info.Length)")
                } catch {
                }
            }
        }
    }
    foreach ($filePath in $WatchFiles) {
        if (Test-Path -LiteralPath $filePath) {
            try {
                $info = [System.IO.FileInfo]::new($filePath)
                $entries.Add("$($info.FullName)|$($info.LastWriteTimeUtc.Ticks)|$($info.Length)")
            } catch {
            }
        }
    }
    $entries.Sort([System.StringComparer]::Ordinal)
    return ($entries -join "`n")
}

function Stop-RunningPrism {
    param(
        [System.Diagnostics.Process]$Process
    )
    if ($null -eq $Process) {
        return
    }
    try {
        if (-not $Process.HasExited) {
            Stop-Process -Id $Process.Id -Force -ErrorAction SilentlyContinue
            try {
                $Process.WaitForExit(3000) | Out-Null
            } catch {
            }
        }
    } catch {
    }
}

function Clear-OldRunCopies {
    param(
        [string]$KeepPath
    )
    if (-not (Test-Path -LiteralPath $RunDir)) {
        return
    }
    Get-ChildItem -LiteralPath $RunDir -Filter "prism-local-*.exe" -File -ErrorAction SilentlyContinue | ForEach-Object {
        if ($_.FullName -ne $KeepPath) {
            Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
        }
    }
}

function Invoke-BuildAndRestart {
    param(
        [ref]$ProcessRef
    )

    $timestamp = Get-Date -Format "HH:mm:ss"
    $modeLabel = if ($Release) { "release" } else { "debug" }
    Write-Host "[$timestamp] Building Prism ($modeLabel)..." -ForegroundColor Cyan

    Push-Location $Root
    try {
        if ($Release) {
            & cargo build --release
        } else {
            & cargo build
        }
        $exitCode = $LASTEXITCODE
    } finally {
        Pop-Location
    }

    if ($exitCode -ne 0) {
        Write-Host "[$(Get-Date -Format 'HH:mm:ss')] Build failed (exit code $exitCode). Keeping current window running; waiting for next save..." -ForegroundColor Red
        return
    }

    if (-not (Test-Path -LiteralPath $BuiltExe)) {
        Write-Host "[$(Get-Date -Format 'HH:mm:ss')] Expected binary not found at $BuiltExe" -ForegroundColor Red
        return
    }

    if (-not (Test-Path -LiteralPath $RunDir)) {
        New-Item -ItemType Directory -Path $RunDir -Force | Out-Null
    }

    $shadowExe = Join-Path $RunDir ("prism-local-" + [DateTime]::UtcNow.Ticks + ".exe")
    Copy-Item -LiteralPath $BuiltExe -Destination $shadowExe -Force

    Stop-RunningPrism -Process $ProcessRef.Value
    $ProcessRef.Value = $null
    Clear-OldRunCopies -KeepPath $shadowExe

    $proc = Start-Process -FilePath $shadowExe -WorkingDirectory $Root -PassThru
    $ProcessRef.Value = $proc
    Write-Host "[$(Get-Date -Format 'HH:mm:ss')] Prism running (PID $($proc.Id)). Watching src/, assets/, Cargo.toml... [r: rebuild, q: quit]" -ForegroundColor Green
}

$runningProc = $null
$lastFingerprint = Get-SourceFingerprint

Write-Host "Prism dev restart-watcher started. Press 'r' to force rebuild, 'q' or Ctrl+C to stop." -ForegroundColor Yellow

try {
    Invoke-BuildAndRestart -ProcessRef ([ref]$runningProc)

    while ($true) {
        Start-Sleep -Milliseconds 200

        $manualRebuild = $false
        try {
            if ([Console]::KeyAvailable) {
                $key = [Console]::ReadKey($true)
                if ($key.Key -eq [ConsoleKey]::Q) {
                    Write-Host "Stopping dev watcher..." -ForegroundColor Yellow
                    break
                } elseif ($key.Key -eq [ConsoleKey]::R) {
                    $manualRebuild = $true
                }
            }
        } catch {
        }

        if ($manualRebuild) {
            $lastFingerprint = Get-SourceFingerprint
            Invoke-BuildAndRestart -ProcessRef ([ref]$runningProc)
            continue
        }

        $current = Get-SourceFingerprint
        if ($current -ne $lastFingerprint) {
            # Wait briefly so atomic multi-file / editor saves settle before compiling.
            Start-Sleep -Milliseconds 250
            $settled = Get-SourceFingerprint
            while ($settled -ne $current) {
                $current = $settled
                Start-Sleep -Milliseconds 200
                $settled = Get-SourceFingerprint
            }

            $lastFingerprint = $settled
            Invoke-BuildAndRestart -ProcessRef ([ref]$runningProc)
        }
    }
} finally {
    Stop-RunningPrism -Process $runningProc
    Clear-OldRunCopies -KeepPath ""
}
