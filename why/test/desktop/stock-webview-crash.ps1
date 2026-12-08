# A CI diagnostic, not a second launch. Read only App Error metadata for the process this smoke run started.
param([Parameter(Mandatory)][string]$Evidence)
$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $Evidence -PathType Container)) {
    Write-Output 'No WebView2 evidence directory: no stock process can be identified.'
    return
}

function Crash($file) {
    $launch = Get-Content -LiteralPath $file.FullName -Raw | ConvertFrom-Json
    $row = [ordered]@{
        launch = $file.Name
        processId = $launch.desktopPid
        launchSession = $launch.session
        exitCode = $launch.desktopExitCode
        status = 'no abnormal desktop exit recorded'
        events = @()
    }
    if (-not $launch.desktopPid -or -not $launch.desktopImage -or -not $launch.desktopStartingFileTimeUtc -or
        -not $launch.desktopExitedFileTimeUtc -or $launch.desktopExitCode -notmatch '^0x[89a-f][0-9a-f]{7}$') { return $row }

    # Resolve only the test's own staged image. WER can use the long spelling of a launch path with RUNNER~1.
    $longImage = & node -e "try { process.stdout.write(require('node:fs').realpathSync.native(process.argv[1])); } catch {}" -- $launch.desktopImage
    $row.imageResolution = if (-not $longImage) { 'unavailable' } elseif ($longImage -ieq $launch.desktopImage) { 'same' } else { 'long name differs' }

    $start = [DateTime]::FromFileTimeUtc([long]$launch.desktopStartingFileTimeUtc)
    $exit = [DateTime]::FromFileTimeUtc([long]$launch.desktopExitedFileTimeUtc)
    $until = $exit.AddSeconds(8) # The event may be delivered shortly after the process exits.
    $filter = @{LogName = 'Application'; ProviderName = 'Application Error'; Id = 1000;
        StartTime = $start; EndTime = $until}
    $row.status = 'no matching Application Error 1000'
    do {
        $queryErrors = @()
        $reports = @(Get-WinEvent -FilterHashtable $filter -MaxEvents 64 -ErrorAction SilentlyContinue -ErrorVariable queryErrors)
        $other = @($queryErrors | Where-Object { $_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound,*' })
        if ($other.Count) {
            $row.status = 'Application log query failed'
            $row.queryError = $other[0].FullyQualifiedErrorId
            break
        }
        $counts = [ordered]@{ pid = 0; exitCode = 0; creationWindow = 0; image = 0 }
        $row.matchCounts = $counts
        $row.events = @(foreach ($event in $reports) {
            $details = @{}
            foreach ($field in ([xml]($event.ToXml())).Event.EventData.Data) {
                $name = $field.GetAttribute('Name')
                if ($name) { $details[$name] = $field.InnerText }
            }
            # Execution.ProcessID in the header belongs to the reporter, not the crashed program.
            $faultPid = if ($details.ProcessId -match '^0x[0-9a-f]{1,8}$') {
                [Convert]::ToUInt32($details.ProcessId.Substring(2), 16)
            } elseif ($details.ProcessId -match '^[0-9]{1,10}$') { [long]$details.ProcessId }
            else { continue }
            if ($faultPid -ne $launch.desktopPid) { continue }
            $counts.pid += 1
            if (($details.ExceptionCode -replace '^0x') -ne ($launch.desktopExitCode -replace '^0x')) { continue }
            $counts.exitCode += 1
            if ($details.ProcessCreationTime -notmatch '^0x[0-9a-f]{1,15}$') { continue }
            $born = [DateTime]::FromFileTimeUtc([Convert]::ToInt64($details.ProcessCreationTime.Substring(2), 16))
            if ($born -lt $start -or $born -gt $exit) { continue }
            $counts.creationWindow += 1
            $imageMatch = if ($details.AppPath -ieq $launch.desktopImage) { 'launched' }
                elseif ($longImage -and $details.AppPath -ieq $longImage) { 'long name' }
                else { continue }
            $counts.image += 1
            [ordered]@{
                imageMatch = $imageMatch
                recordId = $event.RecordId
                eventAtUtc = $event.TimeCreated.ToUniversalTime().ToString('o')
                processCreatedAtUtc = $born.ToString('o')
                exceptionCode = $details.ExceptionCode
                module = $details.ModuleName
                moduleVersion = $details.ModuleVersion
                moduleTimeStamp = $details.ModuleTimeStamp
                faultOffset = $details.FaultingOffset
            }
        })
        if ($row.events.Count) { $row.status = 'matched'; break }
        if ([DateTime]::UtcNow -lt $until) { Start-Sleep -Milliseconds 400 }
    } while ([DateTime]::UtcNow -lt $until)
    return $row
}

$crashes = @(Get-ChildItem -LiteralPath $Evidence -Filter '*-launch.json' -File | ForEach-Object { Crash $_ })
$out = ConvertTo-Json -InputObject $crashes -Depth 5
[IO.File]::WriteAllText((Join-Path (Resolve-Path -LiteralPath $Evidence).ProviderPath 'windows-crash.json'), $out)
Write-Output $out
