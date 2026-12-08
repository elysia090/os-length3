param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Facts,
    [switch]$LinkedMedium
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
    $receipt.desktopImage = $Exe
    $receipt.desktopStartingFileTimeUtc = [DateTime]::UtcNow.ToFileTimeUtc().ToString()
    if ($LinkedMedium) {
        $receipt.tokenComparison = 'requested-uac-linked-medium'
        $desktop = [StockWebViewProcess]::new($Exe, (Get-Location).ProviderPath, $true)
        # The constructor has verified the actual suspended child, not just the selected token.
        $receipt.tokenComparison = 'verified-uac-linked-medium'
    } else {
        $desktop = [StockWebViewProcess]::new($Exe, (Get-Location).ProviderPath)
    }
    $receipt.desktopIntegrity = $desktop.DesktopIntegrity
    $receipt.desktopPid = $desktop.Pid
    Save-Facts
    $code = $desktop.Run()
    $receipt.desktopExitCode = '0x{0:x8}' -f $code
    $receipt.desktopExitedFileTimeUtc = [DateTime]::UtcNow.ToFileTimeUtc().ToString()
    Save-Facts
    exit $code
} catch {
    $receipt.error = $_.Exception.Message
    Save-Facts
    throw
} finally {
    if ($null -ne $desktop) { $desktop.Dispose() }
}
