<#
.SYNOPSIS
Khởi chạy phép thử máy sạch U2 trong Windows Sandbox và chờ file kết quả.

.EXAMPLE
powershell -ExecutionPolicy Bypass -File scripts/u2-sandbox/run-u2-sandbox.ps1 `
  -InstallerPath E:\liva-data\u2-cpu\Lyra_1.0.0_x64-setup.exe `
  -OutDir E:\liva-data\u2-sandbox-out\cpu
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$InstallerPath,

    [Parameter(Mandatory = $true)]
    [string]$OutDir,

    [int]$TimeoutSeconds = 420
)

$ErrorActionPreference = 'Stop'
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

$wsbExe = Join-Path $env:SystemRoot 'System32\WindowsSandbox.exe'
if (-not (Test-Path $wsbExe)) {
    Write-Error "Không thấy $wsbExe — cần bật tính năng Windows Sandbox (Containers-DisposableClientVM)."
    exit 2
}

$resolvedInstaller = (Resolve-Path $InstallerPath).Path
if (-not (Test-Path $resolvedInstaller -PathType Leaf)) {
    Write-Error "Không thấy file bộ cài: $InstallerPath"
    exit 2
}

$scriptDir = $PSScriptRoot
$templatePath = Join-Path $scriptDir 'u2-clean-test.wsb.template'
if (-not (Test-Path $templatePath)) {
    Write-Error "Không thấy file mẫu WSB: $templatePath"
    exit 2
}

# Tạo thư mục out sạch và thư mục stage nằm NGOÀI out (tránh map lồng nhau ReadOnly trong ReadWrite).
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$resolvedOut = (Resolve-Path $OutDir).Path
$stageDir = "${resolvedOut}_installer_stage"
if (Test-Path $stageDir) { Remove-Item -Path $stageDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
Copy-Item -Path $resolvedInstaller -Destination (Join-Path $stageDir (Split-Path $resolvedInstaller -Leaf)) -Force

$doneFlag = Join-Path $resolvedOut 'DONE.flag'
if (Test-Path $doneFlag) { Remove-Item -Path $doneFlag -Force }

function Escape-Xml([string]$s) {
    return [System.Security.SecurityElement]::Escape($s)
}

$wsbContent = [System.IO.File]::ReadAllText($templatePath, $utf8NoBom)
$wsbContent = $wsbContent.Replace('{{INSTALLER_DIR}}', (Escape-Xml $stageDir))
$wsbContent = $wsbContent.Replace('{{SCRIPT_DIR}}', (Escape-Xml $scriptDir))
$wsbContent = $wsbContent.Replace('{{OUT_DIR}}', (Escape-Xml $resolvedOut))

$wsbPath = Join-Path $resolvedOut 'u2-run.wsb'
[System.IO.File]::WriteAllText($wsbPath, $wsbContent, $utf8NoBom)

Write-Host "u2-sandbox: khởi chạy Windows Sandbox với $wsbPath (hạn ${TimeoutSeconds}s)..."
$proc = Start-Process -FilePath $wsbExe -ArgumentList "`"$wsbPath`"" -PassThru

$sw = [System.Diagnostics.Stopwatch]::StartNew()
while (-not (Test-Path $doneFlag)) {
    if ($sw.Elapsed.TotalSeconds -ge $TimeoutSeconds) {
        Write-Error "u2-sandbox: quá hạn ${TimeoutSeconds}s mà chưa thấy $doneFlag."
        exit 1
    }
    Start-Sleep -Seconds 5
}

# Đợi tiến trình WindowsSandbox đóng sau shutdown /s /t 0.
$waitClose = 0
while (-not $proc.HasExited -and $waitClose -lt 30) {
    Start-Sleep -Seconds 1
    $waitClose++
}

# Dọn thư mục bản sao tạm bộ cài (giữ lại toàn bộ kết quả).
Remove-Item -Path $stageDir -Recurse -Force -ErrorAction SilentlyContinue

Write-Host "u2-sandbox: hoàn tất sau $([math]::Round($sw.Elapsed.TotalSeconds, 1))s."
Write-Host "  Báo cáo : $(Join-Path $resolvedOut 'sandbox_report.txt')"
Write-Host "  Tóm tắt : $(Join-Path $resolvedOut 'sandbox_summary.json')"
Write-Host "  EventLog: $(Join-Path $resolvedOut 'event_viewer_application.txt')"
exit 0
