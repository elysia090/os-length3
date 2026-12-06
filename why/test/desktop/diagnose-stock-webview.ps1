# Opt-in, GitHub-hosted Windows diagnostic only. Never counts as the stock WebView2 UI qualification.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Evidence,
    [ValidateRange(1,120)][int]$Seconds = 75,
    [string]$StartupProbe
)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_ACTIONS -ne 'true') { throw 'Use a disposable GitHub-hosted Windows x64 runner.' }
if (Test-Path -LiteralPath $Evidence) { throw 'Use a new evidence directory.' }
$evidencePath = [IO.Directory]::CreateDirectory($Evidence).FullName

function Read-FailFast([string]$Log) {
    $exception = [ordered]@{ ready = $false; complete = $false; code = $null; subcode = $null; stack = @() }
    if (-not (Test-Path -LiteralPath $Log -PathType Leaf)) { return $exception }
    $section = ''
    foreach ($line in [IO.File]::ReadLines($Log)) {
        switch ($line.Trim()) {
            'WHY_CDB_ARMED' { $exception.ready = $true; continue }
            'WHY_CDB_EXCEPTION' { $section = 'exception'; continue }
            'WHY_CDB_STACK' { if ($section -eq 'exception') { $section = 'stack' }; continue }
            'WHY_CDB_END' { if ($section -eq 'stack') { $exception.complete = $true }; return $exception }
        }
        if ($section -eq 'exception') {
            if ($line -match '^\s*ExceptionCode:\s+([0-9a-f]{8})\b') { $exception.code = '0x' + $Matches[1] }
            if ($line -match '^\s*Parameter\[0\]:\s+((?:[0-9a-f]{8}\x60)?[0-9a-f]{1,16})(?![0-9a-f\x60])') {
                $exception.subcode = '0x' + ($Matches[1] -replace '\x60')
            }
        } elseif ($section -eq 'stack' -and $exception.stack.Count -lt 12 -and
            $line -match '^\s*[0-9a-f]{2}\s+([^\\/\r\n]{1,200})\s*$') { $exception.stack += $Matches[1].Trim() }
    }
    return $exception
}

function Read-RustStartup([string]$Log, [int]$DesktopPid) {
    $startup = [ordered]@{ armed = $false; panic = $null }
    if (-not (Test-Path -LiteralPath $Log -PathType Leaf)) { return $startup }
    if ((Get-Item -LiteralPath $Log).Length -gt 512) { throw 'Oversize Rust startup probe receipt.' }
    $lines = [IO.File]::ReadAllLines($Log)
    if ($lines.Length -lt 1 -or $lines.Length -gt 2 -or $lines[0] -cne ("armed{0}{1}" -f [char]9, $DesktopPid)) {
        throw 'Invalid Rust startup probe PID or receipt shape.'
    }
    $startup.armed = $true
    if ($lines.Length -eq 2) {
        $fields = '^panic\t(rust-panic|tauri-webview2|tauri-create-webview|tauri-create-window|tauri-ready-setup|builder-runtime|builder-plugin|builder-io|builder-other)\t(-|why/desktop/src/main\.rs|(?:(?:tauri-2\.12\.7|tauri-runtime-2\.12\.4|tauri-runtime-wry-2\.12\.5|wry-0\.57\.1|tao-0\.37\.2)/src|library/(?:std|core)/src)/(?:[a-zA-Z0-9_-]+/)*[a-zA-Z0-9_-]+\.rs)\t([0-9]{1,9})\t([0-9]{1,9})\t(-|0x[0-9a-f]{8})$'
        if ($lines[1] -cnotmatch $fields) { throw 'Invalid Rust startup probe record.' }
        $startup.panic = [ordered]@{ kind = $Matches[1]; source = $Matches[2]; line = [int]$Matches[3]; column = [int]$Matches[4]; hresult = $Matches[5] }
    }
    return $startup
}

$receipt = [ordered]@{ diagnosticOnly = $true; checkout = $env:GITHUB_SHA }
$desktop = $stock = $debugger = $log = $rustLog = $null
$code = 1
try {
    $cdb = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Debuggers\x64\cdb.exe'
    if (-not (Test-Path -LiteralPath $cdb -PathType Leaf)) { throw 'The preinstalled Windows SDK x64 CDB is absent; nothing was installed.' }
    $receipt.cdbVersion = (Get-Item -LiteralPath $cdb).VersionInfo.FileVersion
    $exePath = (Resolve-Path -LiteralPath $Exe).ProviderPath
    if ((Split-Path -Leaf $exePath) -ine 'why-desktop.exe') { throw 'Expected the stock why-desktop.exe.' }
    $sidecar = Join-Path (Split-Path -Parent $exePath) 'why.exe'
    if ($StartupProbe) {
        $receipt.probeOnly = $true
        $receipt.ordinaryDesktopSha256 = (Get-FileHash -LiteralPath $exePath).Hash
        $exePath = (Resolve-Path -LiteralPath $StartupProbe).ProviderPath
        if ((Split-Path -Leaf $exePath) -ine 'why-desktop.exe' -or
            (Get-FileHash -LiteralPath $exePath).Hash -eq $receipt.ordinaryDesktopSha256) {
            throw 'Expected a separate diagnostic why-desktop.exe, not the ordinary stock build.'
        }
    }
    $scratch = & node -e "process.stdout.write(require('node:fs').mkdtempSync(require('node:path').join(require('node:os').tmpdir(), 'why-webview2-')))"
    if ($LASTEXITCODE -ne 0 -or -not $scratch) { throw 'Could not create the smoke test scratch directory.' }
    $programs = [IO.Directory]::CreateDirectory((Join-Path $scratch 'app')).FullName
    $app = Join-Path $programs (Split-Path -Leaf $exePath)
    $peer = Join-Path $programs 'why.exe'
    Copy-Item -LiteralPath $exePath -Destination $app
    Copy-Item -LiteralPath $sidecar -Destination $peer
    $receipt.desktopSha256 = (Get-FileHash -LiteralPath $app).Hash
    $receipt.sidecarSha256 = (Get-FileHash -LiteralPath $peer).Hash
    if ($receipt.desktopSha256 -ne (Get-FileHash -LiteralPath $exePath).Hash -or
        $receipt.sidecarSha256 -ne (Get-FileHash -LiteralPath $sidecar).Hash) { throw 'Staged stock binaries do not match.' }

    # Same child environment as webview2.ts; these changes are private to this PowerShell process and its children.
    Get-ChildItem Env: | Where-Object Name -Match '^(WHY_|WEBVIEW2_)' | ForEach-Object {
        [Environment]::SetEnvironmentVariable($_.Name, $null, 'Process')
    }
    $env:WHY_HOME = Join-Path $scratch 'home'
    $env:WHY_REPOS = Join-Path $env:WHY_HOME 'repos'
    $env:WHY_KEYRING = 'off'
    $env:WHY_LANG = 'en'
    $env:WEBVIEW2_USER_DATA_FOLDER = [IO.Directory]::CreateDirectory((Join-Path $scratch 'save')).FullName
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-address=127.0.0.1 --remote-debugging-port=0 --lang=en-US'
    if ($StartupProbe) {
        $rustLog = Join-Path $scratch 'rust-startup-private.txt'
        $env:WHY_STARTUP_RECEIPT = $rustLog
    }

    $commands = Join-Path $scratch 'cdb-start.txt'
    $log = Join-Path $scratch 'cdb-private.log'
    $stderr = Join-Path $scratch 'cdb-private.err'
    [IO.File]::WriteAllText($commands, @'
sxd -c2 ".echo WHY_CDB_EXCEPTION; .exr -1; .echo WHY_CDB_STACK; kcn 0n12; .echo WHY_CDB_END; gn" 0xc0000409
.echo WHY_CDB_ARMED
g
'@)
    Add-Type -Path (Join-Path $PSScriptRoot 'StockWebViewProcess.cs')
    $receipt.runnerIntegrity = [StockWebViewProcess]::RunnerIntegrity()
    $desktop = [StockWebViewProcess]::new($app, $scratch) # Created suspended; verifies the actual medium-integrity token.
    $stock = Get-Process -Id $desktop.Pid
    $null = $stock.Handle # Hold the exact process through debugger exit; no PID search or child debugging.
    $receipt.desktopPid = $desktop.Pid
    $receipt.desktopIntegrity = $desktop.DesktopIntegrity
    $receipt.session = $stock.SessionId

    # -pb avoids an injected breakpoint thread in the suspended child; -pr resumes it. -pd leaves it to our launcher.
    $cdbArgs = @('-pb', '-pr', '-pd', '-G', '-noshell', '-nosqm', '-netsyms:no', '-y', ('"{0}"' -f $programs),
        '-cf', ('"{0}"' -f $commands), '-p', [string]$desktop.Pid)
    $debugger = Start-Process -FilePath $cdb -ArgumentList $cdbArgs -WorkingDirectory $scratch -NoNewWindow -PassThru -RedirectStandardOutput $log -RedirectStandardError $stderr
    if (-not $debugger.WaitForExit($Seconds * 1000)) { throw "Debugger did not finish within $Seconds seconds; no qualification." }
    $debugger.WaitForExit() # Flush redirected output after the bounded wait has confirmed exit.
    $receipt.debuggerExitCode = $debugger.ExitCode
    if (-not $stock.WaitForExit(2000)) { throw 'Debugger ended but the owned desktop is still running.' }
    $code = $stock.ExitCode
    $receipt.desktopExitCode = '0x{0:x8}' -f $code
    if ($code -eq 0) { throw 'Desktop exited without the fail-fast under diagnosis; no qualification.' }
} catch {
    $receipt.error = $_.Exception.Message
    if ($code -eq 0) { $code = 1 }
} finally {
    if ($debugger -and -not $debugger.HasExited) {
        try { $debugger.Kill(); $null = $debugger.WaitForExit(2000) }
        catch { $receipt.debuggerCleanup = 'Could not confirm the test debugger stopped.' }
    }
    if ($desktop) { $desktop.Dispose() }
    if ($stock) { $stock.Dispose() }
    if ($log) { $receipt.failFast = Read-FailFast $log }
    if ($rustLog -and $receipt.desktopPid) {
        try { $receipt.rustStartup = Read-RustStartup $rustLog $receipt.desktopPid }
        catch { $receipt.rustStartup = @{ error = 'Invalid or unreadable Rust startup probe receipt.' } }
    }
    # The debugger's private output is never printed or kept in the CI artifact.
    $json = $receipt | ConvertTo-Json -Depth 4
    $name = if ($StartupProbe) { 'rust-startup-probe.json' } else { 'stock-fail-fast.json' }
    [IO.File]::WriteAllText((Join-Path $evidencePath $name), $json)
    Write-Output $json
}
exit $code
