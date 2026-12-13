# Windows PowerShell 5.1. Run powershell.exe -NoProfile -File .\tests\save_manager.ps1
# from tools\vice-city. Only synthetic saves in a fresh temporary installation are used.
$ErrorActionPreference = 'Stop'
$backend = Join-Path (Split-Path -Parent $PSScriptRoot) 'save-manager.ps1'
if (![IO.File]::Exists($backend)) { throw "Missing $backend" }

function Assert-Fixture($ok, [string]$message) {
    if (!$ok) { throw $message }
}
function Assert-Rejected([scriptblock]$action, [string]$label) {
    try { $null = & $action } catch { return }
    throw "Accepted an invalid operation ($label)"
}
function Write-FixtureFile([string]$path, [string]$text) {
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
    [IO.File]::WriteAllText($path, $text)
}
function Get-FixtureDigest([string]$folder) {
    $files = foreach ($part in 'saves','storage') {
        $sub = Join-Path $folder $part
        foreach ($file in [IO.Directory]::GetFiles($sub,'*','AllDirectories')) {
            $file.Substring($folder.Length) + '=' + (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
        }
    }
    ($files | Sort-Object) -join '|'
}

$sandbox = Join-Path ([IO.Path]::GetTempPath()) ('vice-saves-' + [guid]::NewGuid().ToString('N'))
if (Test-Path -LiteralPath $sandbox) { throw 'Fixture directory already exists' }
$Root = Join-Path $sandbox ('LARP ' + [char]0x00e9 + ' [test]')
[void][IO.Directory]::CreateDirectory($Root)
try {
    . $backend
    $live = Join-Path $Root 'data\7952987A'
    $vault = Join-Path $Root 'save-archives'
    $slot = 'saves\user\game\SARC0000~aaaaaaaaaaaaaaaa\v1\0'
    $storageFile = 'storage\settings\settings.xml'
    $title = 'Chapter 1: ' + [char]0x6771 + ' / save *?'
    $notes = "Before the race. 50% complete.`nNight drive & rain."
    Write-FixtureFile "$live\settings.ini" 'resolution = 1920x1080'
    Write-FixtureFile "$Root\controls.ini" 'jump = J'
    Write-FixtureFile "$Root\cache\marker" 'cached'
    Assert-Fixture ($null -eq (Get-LiveSaveInfo)) 'Reported missing data as a live save'
    Assert-Rejected { New-SaveArchive -Name 'Missing pair' -Notes '' } 'missing data'
    Write-FixtureFile "$live\$slot" 'progress A'
    Assert-Rejected { New-SaveArchive -Name 'Partial pair' -Notes '' } 'missing storage'
    Write-FixtureFile "$live\$storageFile" 'world A'
    Write-FixtureFile "$live\saves\user\game\SARC0015~bbbbbbbbbbbbbbbb\v3\manifest" 'slot 15'
    [void][IO.Directory]::CreateDirectory("$live\storage\empty")
    $stamp = [DateTime]::UtcNow.AddDays(-2)
    [IO.File]::SetLastWriteTimeUtc("$live\$slot", $stamp)
    $stamp = [IO.File]::GetLastWriteTimeUtc("$live\$slot")
    $digestA = Get-FixtureDigest $live
    $info = Get-LiveSaveInfo
    Assert-Fixture ($info.Files -eq 3 -and $info.Bytes -eq 24) 'Incorrect file count or size'
    Assert-Fixture ($info.Slots -contains 'SARC0000' -and $info.Slots -contains 'SARC0015') 'Missing slot labels'
    Assert-Fixture ([bool]$info.LastWriteUtc) 'Missing last save timestamp'
    Assert-Rejected { New-SaveArchive -Name '  ' -Notes '' } 'blank name'
    Assert-Rejected { New-SaveArchive -Name ('x' * 101) -Notes '' } 'name limit'
    Assert-Rejected { New-SaveArchive -Name 'Long' -Notes ('x' * 1001) } 'note limit'
    $manual = New-SaveArchive -Name $title -Notes $notes
    Assert-Fixture ($manual.Id -cmatch '^[0-9a-fA-F]{32}$' -and !$manual.Automatic) 'Bad manual archive identity'
    $first = Join-Path $vault $manual.Id
    Assert-Fixture ((Get-FixtureDigest $first) -eq $digestA) 'Archive omitted or changed data'
    $second = New-SaveArchive -Name $title -Notes 'Same name, different checkpoint'
    Assert-Fixture ($second.Id -ne $manual.Id) 'Same name overwrote a previous archive'
    $edited = Rename-SaveArchive -Id $manual.Id -Name '..\Outside / 100%: [2]' -Notes $notes
    $entry = Get-SaveArchives | Where-Object Id -eq $manual.Id
    Assert-Fixture ($entry.Name -ceq '..\Outside / 100%: [2]' -and $entry.Notes -ceq $notes) 'Rename or notes did not persist'
    Assert-Fixture ($edited.Id -eq $manual.Id -and $entry.CreatedUtc -eq $manual.CreatedUtc) 'Rename changed archive identity'
    Assert-Fixture ((Get-FixtureDigest $first) -eq $digestA -and !(Test-Path -LiteralPath "$Root\Outside")) 'Display name escaped or moved the archive'
    foreach ($n in 3..17) { $newest = New-SaveArchive -Name "Run $n" -Notes '' }
    $archives = @(Get-SaveArchives)
    Assert-Fixture ($archives.Count -eq 17 -and $archives[0].Id -eq $newest.Id) 'Expected 17 archives, newest first'
    Assert-Fixture (($archives | Where-Object Id -eq $second.Id).Name -ceq $title) 'Unicode or punctuation changed on reload'
    Write-Output 'PASS paired saves, display names, metadata, notes and 17 independent archives'

    Write-FixtureFile "$live\$slot" 'progress B'
    Write-FixtureFile "$live\$storageFile" 'world B'
    Write-FixtureFile "$live\storage\extra" 'later state'
    $digestB = Get-FixtureDigest $live
    $backup = Restore-SaveArchive -Id $manual.Id
    Assert-Fixture ($backup.Automatic -and $backup.Id -ne $manual.Id) 'Missing pre-restore backup'
    Assert-Fixture ((Get-FixtureDigest (Join-Path $vault $backup.Id)) -eq $digestB) 'Backup differs from active pair'
    Assert-Fixture ((Get-FixtureDigest $live) -eq $digestA) 'Restore merged or mixed two saves'
    Assert-Fixture ([IO.File]::GetLastWriteTimeUtc("$live\$slot") -eq $stamp) 'Lost original save timestamp'
    Assert-Fixture ([IO.Directory]::Exists("$live\storage\empty")) 'Lost empty directories'
    $undo = Restore-SaveArchive -Id $backup.Id
    Assert-Fixture ($undo.Automatic -and (Get-FixtureDigest $live) -eq $digestB) 'Could not undo restore'
    Write-Output 'PASS exact paired restore, automatic backup and undo'

    foreach ($badId in '..','..\data\7952987A','*','not-an-id') {
        Assert-Rejected { Restore-SaveArchive -Id $badId } 'unsafe restore ID'
        Assert-Rejected { Rename-SaveArchive -Id $badId -Name 'Test' -Notes '' } 'unsafe rename ID'
    }
    Write-FixtureFile "$vault\$($second.Id)\$slot" 'progress Z'
    Assert-Rejected { Restore-SaveArchive -Id $second.Id } 'same-size data corruption'
    Write-FixtureFile "$vault\$($second.Id)\archive.json" '{invalid'
    $broken = Get-SaveArchives | Where-Object Id -eq $second.Id
    Assert-Fixture ([bool]$broken.Error) 'Unreadable metadata should flag only the affected archive'
    Assert-Rejected { Restore-SaveArchive -Id $second.Id } 'corrupt metadata'
    Write-FixtureFile "$Root\launcher.ini" "x`r`nadvanced = FOO=1;LARP_DATA_DIR=$sandbox\other"
    Assert-Fixture ([bool](Get-SaveBlocker)) 'Missed explicit data root'
    Assert-Rejected { Restore-SaveArchive -Id $manual.Id } 'data override'
    Write-FixtureFile "$Root\launcher.ini" "x`r`nadvanced = DATA_DIR=$sandbox\other"
    Assert-Rejected { New-SaveArchive -Name 'Wrong data' -Notes '' } 'unprefixed data override'
    Write-FixtureFile "$Root\launcher.ini" "x`r`nadvanced = none"
    Assert-Fixture (!(Get-SaveBlocker)) 'Normal install remains blocked'
    $lockHandle = [IO.File]::Open("$vault\.save-manager.lock", 'OpenOrCreate','ReadWrite','None')
    try { Assert-Rejected { Restore-SaveArchive -Id $manual.Id } 'concurrent operation' }
    finally { $lockHandle.Dispose() }
    Assert-Fixture ((Get-FixtureDigest $live) -eq $digestB) 'Rejected restore affected live data'
    Write-Output 'PASS invalid IDs, corrupt data, broken metadata, data overrides and concurrent access'

    # Fail once between the two installation moves. Original folders must return as a pair.
    & {
        $injection = @{ triggered = $false; target = "$live\storage" }
        function Move-SaveDirectory([string]$Source, [string]$Destination) {
            if (!$injection.triggered -and $Destination -eq $injection.target) {
                $injection.triggered = $true
                throw 'Injected storage move failure'
            }
            [IO.Directory]::Move($Source, $Destination)
        }
        Assert-Rejected { Restore-SaveArchive -Id $manual.Id } 'failed second move'
        Assert-Fixture $injection.triggered 'Rollback test missed the second move'
    }
    Assert-Fixture ((Get-FixtureDigest $live) -eq $digestB) 'Failed restore lost or mixed live data'
    Assert-Fixture ((Get-FixtureDigest $first) -eq $digestA) 'Failed restore affected source'
    Assert-Fixture ([IO.File]::ReadAllText("$live\settings.ini") -eq 'resolution = 1920x1080') 'Settings changed'
    Assert-Fixture ([IO.File]::ReadAllText("$Root\controls.ini") -eq 'jump = J') 'Controls changed'
    Assert-Fixture ([IO.File]::ReadAllText("$Root\cache\marker") -eq 'cached') 'Cache changed'
    Write-Output 'PASS failed second move rolls back both folders, settings and cache remain intact'

    [IO.Directory]::Move("$live\storage", "$sandbox\old-storage")
    Assert-Rejected { Restore-SaveArchive -Id $manual.Id } 'partial active pair'
    Assert-Fixture ([IO.File]::ReadAllText("$live\$slot") -eq 'progress B') 'Overwrote partial data'
    [IO.Directory]::Move("$live\saves", "$sandbox\old-saves")
    $countBefore = @(Get-SaveArchives).Count
    $emptyRestore = Restore-SaveArchive -Id $manual.Id
    Assert-Fixture ($null -eq $emptyRestore -and @(Get-SaveArchives).Count -eq $countBefore) 'Backed up missing data'
    Assert-Fixture ((Get-FixtureDigest $live) -eq $digestA) 'Restore into an empty installation failed'
    Write-Output 'PASS partial data protected and empty installation recovered'

    # Simulate closing the launcher mid-restore. Future operations must protect recovery data.
    $pending = "$vault\.restore-pending\previous\saves\marker"
    Write-FixtureFile $pending 'recover me'
    Assert-Fixture ([bool](Get-SaveRestoreWarning)) 'Interrupted restore was ignored'
    Assert-Rejected { Restore-SaveArchive -Id $backup.Id } 'pending restore'
    Assert-Rejected { New-SaveArchive -Name 'Blocked' } 'pending recovery'
    Assert-Fixture ([IO.File]::ReadAllText($pending) -eq 'recover me') 'Damaged recovery files'
    Assert-Fixture ((Get-FixtureDigest $live) -eq $digestA) 'Modified active files while recovery was pending'
    Write-Output 'PASS incomplete restore marker protects recovery files'
} finally {
    # Only remove the fresh, uniquely named fixture directly under the temporary directory.
    $resolved = (Resolve-Path -LiteralPath $sandbox).Path
    if ($resolved -eq $sandbox -and (Split-Path -Parent $resolved) -eq [IO.Path]::GetTempPath().TrimEnd('\') -and
        (Split-Path -Leaf $resolved) -match '^vice-saves-[a-f0-9]{32}$') {
        [IO.Directory]::Delete($resolved,$true)
    }
}
