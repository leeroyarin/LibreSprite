# Heartbeat helper for the Pixelee Studio migration. See MIGRATION.md section 3.
# Every interval it reads the agent's progress note and, under the shared lock,
# appends a HEARTBEAT entry and moves the task record's heartbeat deadline.
# A note older than the stall limit gets a STALLED entry and no deadline update,
# so peers see the missed deadline and the normal takeover rules apply.
param(
    [Parameter(Mandatory)][ValidatePattern('^A[1-4]$')][string]$Lane,
    [Parameter(Mandatory)][string]$Session,
    [Parameter(Mandatory)][ValidatePattern('^[A-Z]\d\d$')][string]$Task,
    [Parameter(Mandatory)][string]$ClaimId,
    [int]$IntervalSeconds = 300,
    [int]$StallMinutes = 15
)
$ErrorActionPreference = 'Stop'
$migration = $PSScriptRoot
$log = Join-Path $migration "status\$Lane.md"
$note = Join-Path $migration "status\.$Lane-progress"
$record = Join-Path $migration "tasks\$Task.md"
$utf8 = New-Object System.Text.UTF8Encoding $false
$who = if ($Session -like "$Lane-*") { $Session } else { "$Lane-$Session" }
Push-Location $migration
try { $gitDir = git rev-parse --path-format=absolute --git-common-dir } finally { Pop-Location }
if ($LASTEXITCODE -ne 0) { throw 'Run this from the migration repository.' }
$lockPath = Join-Path $gitDir 'pixelee-migration.lock'

function Format-Time([datetime]$time) { $time.ToString('yyyy-MM-ddTHH:mm:sszzz') }

function Invoke-Locked([scriptblock]$Action) {
    for ($attempt = 0; ; $attempt++) {
        try { $lock = [IO.File]::Open($lockPath, 'OpenOrCreate', 'ReadWrite', 'None'); break }
        catch [IO.IOException] { if ($attempt -ge 60) { throw }; Start-Sleep -Seconds 1 }
    }
    try { & $Action } finally { $lock.Dispose() }
}

function Get-Field([string]$text, [string]$name) {
    if ($text -match "(?m)^- ${name}:[ \t]*([^\r\n]*)") { $Matches[1].Trim() } else { '' }
}

function Add-Entry([string]$event, [string]$message) {
    $line = '{0} | {1} | {2} | {3}-{4} | claim {5} | {6}' -f (Format-Time (Get-Date)), $who, $Task, $event, [guid]::NewGuid(), $ClaimId, ($message -replace '\|', '/')
    [IO.File]::AppendAllText($log, $line + "`n", $utf8)
}

$started = Get-Date
while ($true) {
    $stop = Invoke-Locked {
        $text = [IO.File]::ReadAllText($record, $utf8)
        if ((Get-Field $text 'Claim ID') -ne $ClaimId -or (Get-Field $text 'Status') -notin 'Taken', 'Assistance required') {
            return $true
        }
        $progress = $null
        $written = $started
        if (Test-Path $note) {
            $progress = ([IO.File]::ReadAllText($note, $utf8) -replace '\s+', ' ').Trim()
            $written = (Get-Item $note).LastWriteTime
            if ($progress -eq 'STOP') { return $true }
        }
        if (((Get-Date) - $written).TotalMinutes -gt $StallMinutes) {
            $last = if ($progress) { " Last note: $progress" } else { ' No note was written.' }
            Add-Entry 'STALLED' "No progress note since $(Format-Time $written).$last"
            return $false
        }
        $message = if ($progress) { "$progress (note written $(Format-Time $written))" } else { 'Helper started; waiting for the first progress note' }
        Add-Entry 'HEARTBEAT' $message
        $now = Get-Date
        $text = $text -replace '(?m)^- Last heartbeat:[^\r\n]*', "- Last heartbeat: $(Format-Time $now)"
        $text = $text -replace '(?m)^- Next heartbeat due:[^\r\n]*', "- Next heartbeat due: $(Format-Time $now.AddSeconds($IntervalSeconds))"
        $temp = "$record.$([guid]::NewGuid().ToString('N')).tmp"
        [IO.File]::WriteAllText($temp, $text, $utf8)
        [IO.File]::Replace($temp, $record, [NullString]::Value)
        return $false
    }
    if ($stop) { break }
    Start-Sleep -Seconds $IntervalSeconds
}
