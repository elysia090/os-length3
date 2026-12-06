param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Facts
)

$ErrorActionPreference = 'Stop'
$runtime = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
$receipt = [ordered]@{
    session = (Get-Process -Id $PID).SessionId
    runtimeMachine = Get-ItemPropertyValue -Path "HKLM:\SOFTWARE\WOW6432Node\$runtime" -Name pv -ErrorAction SilentlyContinue
    runtimeUser = Get-ItemPropertyValue -Path "HKCU:\SOFTWARE\$runtime" -Name pv -ErrorAction SilentlyContinue
}

function Save-Facts {
    # Keep a complete diagnostic even when the launcher fails before creating the GUI.
    [IO.File]::WriteAllText($Facts + '.tmp', ($receipt | ConvertTo-Json -Compress))
    Move-Item -LiteralPath ($Facts + '.tmp') -Destination $Facts -Force
}

$desktop = $null
try {
    Add-Type -Path (Join-Path $PSScriptRoot 'StockWebViewProcess.cs')
    $receipt.runnerIntegrity = [StockWebViewProcess]::RunnerIntegrity()
    $desktop = [StockWebViewProcess]::new($Exe, (Get-Location).ProviderPath)
    $receipt.desktopIntegrity = $desktop.DesktopIntegrity
    $receipt.desktopPid = $desktop.Pid
    Save-Facts
    exit ($desktop.Run())
} catch {
    $receipt.error = $_.Exception.Message
    Save-Facts
    throw
} finally {
    if ($null -ne $desktop) { $desktop.Dispose() }
}
