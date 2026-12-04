# Chạy tự động bên trong Windows Sandbox (LogonCommand) cho thẻ C3b (SANDBOX-U2 / QD-U2-SANDBOX)
# và C36b (QD-C36: kiểm chứng bản CUDA trên môi trường không có driver NVIDIA bằng -HideNvCuda).
# Mục tiêu: kiểm chứng bộ cài NSIS của LIVA trên máy Windows sạch thật (không VC++ redist cài sẵn,
# không mạng khi Networking=Disable; ghi lại cả trạng thái GPU/nvcuda.dll thực tế trong Sandbox).

param(
    [switch]$HideNvCuda
)

$ErrorActionPreference = 'Continue'
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

$installerDir = 'C:\Users\WDAGUtilityAccount\Desktop\installer'
$outDir = 'C:\Users\WDAGUtilityAccount\Desktop\out'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

$reportLines = [System.Collections.Generic.List[string]]::new()
function Log([string]$line) {
    $ts = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    $reportLines.Add("[$ts] $line")
}

function Flush-Report {
    [System.IO.File]::WriteAllText(
        (Join-Path $outDir 'sandbox_report.txt'),
        ($reportLines -join "`r`n") + "`r`n",
        $utf8NoBom
    )
}

function Get-RuntimeState([string]$phase) {
    Log "=== $phase ==="
    $state = [ordered]@{}

    $vcKeys = @(
        'HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64',
        'HKLM:\SOFTWARE\WOW6432Node\Microsoft\VisualStudio\14.0\VC\Runtimes\x64'
    )
    $vcReg = @()
    foreach ($k in $vcKeys) {
        if (Test-Path $k) {
            $p = Get-ItemProperty $k -ErrorAction SilentlyContinue
            $vcReg += "$k => Installed=$($p.Installed) Version=$($p.Version)"
            Log "VC_REG: $k => Installed=$($p.Installed) Version=$($p.Version)"
        } else {
            $vcReg += "$k => ABSENT"
            Log "VC_REG: $k => ABSENT"
        }
    }
    $state['vc_registry'] = $vcReg

    $sys32Dlls = @('msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll', 'DirectML.dll', 'nvcuda.dll')
    $sys32Found = [ordered]@{}
    foreach ($d in $sys32Dlls) {
        $fp = Join-Path 'C:\Windows\System32' $d
        if (Test-Path $fp) {
            $fi = Get-Item $fp
            $info = "PRESENT Size=$($fi.Length) FileVersion=$($fi.VersionInfo.FileVersion)"
        } else {
            $info = 'ABSENT'
        }
        $sys32Found[$d] = $info
        Log "SYS32 $d : $info"
    }
    $state['system32_dlls'] = $sys32Found

    $wv2Guid = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    $wv2Keys = @(
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$wv2Guid",
        "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$wv2Guid",
        "HKCU:\Software\Microsoft\EdgeUpdate\Clients\$wv2Guid"
    )
    $wv2Reg = @()
    foreach ($k in $wv2Keys) {
        if (Test-Path $k) {
            $p = Get-ItemProperty $k -ErrorAction SilentlyContinue
            $wv2Reg += "$k => pv=$($p.pv) name=$($p.name)"
            Log "WV2_REG: $k => pv=$($p.pv) name=$($p.name)"
        } else {
            $wv2Reg += "$k => ABSENT"
            Log "WV2_REG: $k => ABSENT"
        }
    }
    $state['webview2_registry'] = $wv2Reg

    return $state
}

$summary = [ordered]@{
    started_utc = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    os = $null
    gpus = @()
    pre_install = $null
    installer = $null
    post_install = $null
    install_dir = $null
    install_files = @()
    launch = $null
    event_errors_count = 0
}

try {
    Log '=== SANDBOX ENVIRONMENT ==='
    $os = Get-CimInstance Win32_OperatingSystem
    $summary['os'] = "$($os.Caption) $($os.Version) Build $($os.BuildNumber)"
    Log "OS: $($summary['os'])"
    $gpus = Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name) (Driver=$($_.DriverVersion))" }
    $summary['gpus'] = @($gpus)
    foreach ($g in $gpus) { Log "GPU: $g" }
    $nvSmi = Get-Command nvidia-smi -ErrorAction SilentlyContinue
    Log "nvidia-smi: $(if ($nvSmi) { $nvSmi.Source } else { 'ABSENT' })"

    $summary['pre_install'] = Get-RuntimeState 'PRE-INSTALL STATE'
    if ($HideNvCuda) {
        Log '=== HIDE NVCUDA (SANDBOX-ONLY, QD-C36) ==='
        if ($env:USERNAME -ne 'WDAGUtilityAccount') {
            throw "REFUSED: -HideNvCuda chỉ được phép chạy bên trong Windows Sandbox (USERNAME=WDAGUtilityAccount), không bao giờ chạy trên máy chủ thật (hiện tại: $env:USERNAME)"
        }
        $nvTargets = @(
            'C:\Windows\System32\nvcuda.dll',
            'C:\Windows\System32\nvcuda64.dll'
        )
        $hideResults = [ordered]@{}
        foreach ($nvPath in $nvTargets) {
            if (Test-Path $nvPath) {
                $backupPath = "$nvPath.disabled-c36"
                & takeown /f $nvPath /a 2>&1 | Out-Null
                & icacls $nvPath /grant 'Administrators:F' 2>&1 | Out-Null
                try {
                    Move-Item -Path $nvPath -Destination $backupPath -Force -ErrorAction Stop
                    $stillThere = Test-Path $nvPath
                    $hideResults[$nvPath] = if ($stillThere) { 'STILL_PRESENT' } else { 'RENAMED_OK' }
                    Log "HIDE_NVCUDA $nvPath => $($hideResults[$nvPath])"
                } catch {
                    $hideResults[$nvPath] = "ERROR: $($_.Exception.Message)"
                    Log "HIDE_NVCUDA $nvPath => $($hideResults[$nvPath])"
                }
            } else {
                $hideResults[$nvPath] = 'ALREADY_ABSENT'
                Log "HIDE_NVCUDA $nvPath => ALREADY_ABSENT"
            }
        }
        $summary['hide_nvcuda'] = $hideResults
        $summary['after_hide_nvcuda'] = Get-RuntimeState 'POST-HIDE-NVCUDA STATE'
    }
    Flush-Report

    Log '=== LOCATE & RUN INSTALLER (/S) ==='
    $setup = Get-ChildItem -Path $installerDir -Filter '*-setup.exe' -File -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $setup) {
        throw "Không thấy *-setup.exe trong $installerDir"
    }
    $hash = (Get-FileHash -Algorithm SHA256 -Path $setup.FullName).Hash.ToLower()
    Log "INSTALLER: $($setup.Name) Size=$($setup.Length) SHA256=$hash"

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $instProc = Start-Process -FilePath $setup.FullName -ArgumentList '/S' -Wait -PassThru
    $sw.Stop()
    Log "INSTALLER_EXIT=$($instProc.ExitCode) DURATION_MS=$($sw.ElapsedMilliseconds)"
    $summary['installer'] = [ordered]@{
        name = $setup.Name
        bytes = $setup.Length
        sha256 = $hash
        exit_code = $instProc.ExitCode
        duration_ms = $sw.ElapsedMilliseconds
    }

    $summary['post_install'] = Get-RuntimeState 'POST-INSTALL STATE'
    Flush-Report

    Log '=== LOCATE INSTALL DIR ==='
    $candidateDirs = @(
        (Join-Path $env:LOCALAPPDATA 'Lyra'),
        (Join-Path $env:LOCALAPPDATA 'Programs\Lyra'),
        (Join-Path $env:ProgramFiles 'Lyra')
    )
    $appExe = $null
    foreach ($d in $candidateDirs) {
        if (Test-Path $d) {
            $found = Get-ChildItem -Path $d -Filter '*.exe' -File -ErrorAction SilentlyContinue |
                Where-Object { $_.Name -notmatch 'uninstall' } | Select-Object -First 1
            if ($found) { $appExe = $found; break }
        }
    }
    if (-not $appExe) {
        $appExe = Get-ChildItem -Path $env:LOCALAPPDATA -Include 'liva-desktop.exe', 'Lyra.exe' -Recurse -Depth 3 -File -ErrorAction SilentlyContinue |
            Select-Object -First 1
    }

    if ($appExe) {
        $installDir = $appExe.DirectoryName
        $summary['install_dir'] = $installDir
        Log "INSTALL_DIR: $installDir"
        Log "APP_EXE: $($appExe.FullName) Size=$($appExe.Length)"

        $filesList = Get-ChildItem -Path $installDir -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object {
            $rel = $_.FullName.Substring($installDir.Length).TrimStart('\')
            $fv = $_.VersionInfo.FileVersion
            $entry = "$rel | Size=$($_.Length) | FileVersion=$fv"
            Log "  FILE: $entry"
            $entry
        }
        $summary['install_files'] = @($filesList)

        $requiredVcrt = @('msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll')
        $vcrtCheck = [ordered]@{}
        foreach ($dll in $requiredVcrt) {
            $dllPath = Join-Path $installDir $dll
            if (Test-Path $dllPath) {
                $fi = Get-Item $dllPath
                $vcrtCheck[$dll] = "PRESENT Size=$($fi.Length) FileVersion=$($fi.VersionInfo.FileVersion)"
            } else {
                $vcrtCheck[$dll] = 'MISSING'
            }
            Log "BUNDLED_VCRT $dll : $($vcrtCheck[$dll])"
        }
        $summary['bundled_vcrt_check'] = $vcrtCheck
        Flush-Report

        Log '=== LAUNCH APP & WAIT 30 SECONDS ==='
        $stdoutLog = Join-Path $outDir 'app_stdout.txt'
        $stderrLog = Join-Path $outDir 'app_stderr.txt'
        # Dùng ProcessStartInfo + Process::Start để giữ SafeProcessHandle từ lúc CreateProcessW:
        # tránh lỗi Start-Process -PassThru của PowerShell 5.1 làm mất ExitCode (null) khi tiến trình
        # chết ngay trong trình nạp PE (ví dụ 0xC0000135 / -1073741515 thiếu nvcuda.dll).
        $psi = [System.Diagnostics.ProcessStartInfo]::new()
        $psi.FileName = $appExe.FullName
        $psi.WorkingDirectory = $installDir
        $psi.UseShellExecute = $false
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $appProc = [System.Diagnostics.Process]::Start($psi)
        $outTask = $appProc.StandardOutput.ReadToEndAsync()
        $errTask = $appProc.StandardError.ReadToEndAsync()
        Log "LAUNCHED PID=$($appProc.Id)"
        $exitedEarly = $appProc.WaitForExit(30000)
        $appProc.Refresh()

        $alive = (-not $exitedEarly) -and (-not $appProc.HasExited)
        $exitCode = if ($alive) { $null } else { $appProc.ExitCode }
        $exitHex = if ($null -ne $exitCode) { ('0x{0:X8}' -f ($exitCode -band 0xFFFFFFFFL)) } else { $null }
        $wsMb = if ($alive) { [math]::Round($appProc.WorkingSet64 / 1MB, 1) } else { $null }
        $winTitle = if ($alive) { $appProc.MainWindowTitle } else { '' }
        $wv2Procs = @(Get-Process -Name 'msedgewebview2' -ErrorAction SilentlyContinue)
        $livaProcs = @(Get-Process | Where-Object { $_.ProcessName -match 'liva|lyra' } | ForEach-Object { "$($_.ProcessName)(PID=$($_.Id),WS=$([math]::Round($_.WorkingSet64/1MB,1))MB)" })

        Log "AFTER_30S: ALIVE=$alive EXIT_CODE=$exitCode ($exitHex) WS_MB=$wsMb TITLE='$winTitle' WV2_PROCS=$($wv2Procs.Count)"
        Log "MATCHING_PROCS: $($livaProcs -join ', ')"
        $summary['launch'] = [ordered]@{
            exe = $appExe.FullName
            pid = $appProc.Id
            alive_after_30s = $alive
            exit_code = $exitCode
            exit_code_hex = $exitHex
            working_set_mb = $wsMb
            main_window_title = $winTitle
            webview2_process_count = $wv2Procs.Count
            matching_processes = $livaProcs
        }

        if ($alive) {
            try { $appProc.Kill() } catch {}
            $null = $appProc.WaitForExit(5000)
        }
        $null = $outTask.Wait(3000)
        $null = $errTask.Wait(3000)
        $stdoutText = if ($outTask.IsCompleted) { $outTask.Result } else { '' }
        $stderrText = if ($errTask.IsCompleted) { $errTask.Result } else { '' }
        [System.IO.File]::WriteAllText($stdoutLog, $stdoutText, $utf8NoBom)
        [System.IO.File]::WriteAllText($stderrLog, $stderrText, $utf8NoBom)
        $appProc.Dispose()
    } else {
        Log 'ERROR: Không tìm thấy file exe đã cài trong LOCALAPPDATA hoặc Program Files.'
        $summary['launch'] = [ordered]@{ error = 'installed_exe_not_found' }
    }

    Log '=== APPLICATION EVENT VIEWER (ERRORS/WARNINGS) ==='
    $events = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; Level = 1, 2, 3 } -MaxEvents 40 -ErrorAction SilentlyContinue
    $evOut = [System.Collections.Generic.List[string]]::new()
    if ($events) {
        $summary['event_errors_count'] = @($events).Count
        foreach ($ev in $events) {
            $msg = ($ev.Message -replace '\r?\n', ' ')
            $evOut.Add("[$($ev.TimeCreated.ToString('o'))] Level=$($ev.LevelDisplayName) Id=$($ev.Id) Provider=$($ev.ProviderName) :: $msg")
        }
    } else {
        $evOut.Add('(Không có lỗi/cảnh báo nào trong Application Event Log)')
    }
    [System.IO.File]::WriteAllText(
        (Join-Path $outDir 'event_viewer_application.txt'),
        ($evOut -join "`r`n") + "`r`n",
        $utf8NoBom
    )
    Log "EVENT_VIEWER_ENTRIES=$($summary['event_errors_count'])"

    Log '=== COPY LIVA LOGS IF PRESENT ==='
    $logRoots = @(
        (Join-Path $env:LOCALAPPDATA 'com.liva.cognitive-os'),
        (Join-Path $env:APPDATA 'com.liva.cognitive-os'),
        (Join-Path $env:LOCALAPPDATA 'LIVA'),
        (Join-Path $env:APPDATA 'LIVA'),
        (Join-Path $env:LOCALAPPDATA 'Lyra\logs')
    )
    $dstLogs = Join-Path $outDir 'liva_logs'
    $copiedCount = 0
    foreach ($lr in $logRoots) {
        if (Test-Path $lr) {
            $foundLogs = Get-ChildItem -Path $lr -Filter '*.log' -Recurse -File -ErrorAction SilentlyContinue
            foreach ($lf in $foundLogs) {
                New-Item -ItemType Directory -Force -Path $dstLogs | Out-Null
                Copy-Item -Path $lf.FullName -Destination (Join-Path $dstLogs "$($copiedCount)_$($lf.Name)") -Force
                Log "COPIED_LOG: $($lf.FullName) ($($lf.Length) bytes)"
                $copiedCount++
            }
        }
    }
    Log "COPIED_LOGS_COUNT=$copiedCount"
} catch {
    Log "FATAL_EXCEPTION: $($_.Exception.Message)"
    Log $_.ScriptStackTrace
    $summary['fatal_error'] = $_.Exception.Message
} finally {
    $summary['finished_utc'] = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    Flush-Report
    [System.IO.File]::WriteAllText(
        (Join-Path $outDir 'sandbox_summary.json'),
        ($summary | ConvertTo-Json -Depth 6),
        $utf8NoBom
    )
    [System.IO.File]::WriteAllText(
        (Join-Path $outDir 'DONE.flag'),
        "DONE $($summary['finished_utc'])`r`n",
        $utf8NoBom
    )
    Start-Sleep -Seconds 2
    shutdown.exe /s /t 0 /f
}
