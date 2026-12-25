# Builds the mod, then times Mechanical Drills at 16 RPM in the real game against Create's formula,
# and checks unbreakable blocks, pausing, ice and damage. Only a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_drill.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    # "time" needs no visible window, "look" does.
    [ValidateSet("", "time", "look")][string]$Part = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "drill-verify"
if ($Build) { $out = Join-Path $out $Build }
if ($Part) { $out = Join-Path $out $Part }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "DrillVerify$Part"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Drill verification $(Get-Date -Format s)" | Set-Content $log
function Note($text) { Write-Host $text; Add-Content $log $text }
function Check($what, $ok, $found) { Note ("{0} {1}: {2}" -f $(if ($ok) { "PASS" } else { "FAIL" }), $what, $found) }

if ($Build) {
    $name = $Build
} else {
    # The launcher reports on stderr too, which Windows PowerShell would treat as an error.
    $ErrorActionPreference = "Continue"
    $result = & $Launcher native-build $repo --instance create --version $Version --trust-native-code 2>&1 | Out-String
    $ErrorActionPreference = "Stop"
    Add-Content $log $result
    if ($result -notmatch "(native-c666da0-[0-9a-f]+) built") { Write-Host $result; throw "Build failed, see $log" }
    $name = $Matches[1]
}
$game = "$versions\$name\horizon-client.exe"
Note "Using $name"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Set-Location $run
# Silent: the player may be watching or listening to something else.
$options = if (Test-Path "$run\options.txt") { @(Get-Content "$run\options.txt" | Where-Object { $_ -notmatch "^soundCategory_master:" }) } else { @() }
Set-Content "$run\options.txt" ($options + "soundCategory_master:0.0") -Encoding ascii
$socket = Join-Path $run "ctl.sock"
$started = Get-Date
$env:HORIZON_HOME = $instance

function Ctl {
    $ErrorActionPreference = "Continue"
    $reply = & $ctl --socket $socket @args 2>&1 | Out-String
    Add-Content $log "> $args`r`n$($reply.Trim())"
    $reply
}
# A window Windows has suspended draws nothing and takes no clicks: nothing seen after that counts.
function Shot($name) {
    $reply = Ctl screenshot (Join-Path $out "$name.png")
    # The game draws nothing while other windows cover it.
    for ($i = 0; $i -lt 20 -and $reply -match "no frame was drawn"; $i++) { Start-Sleep -Seconds 3; $reply = Ctl screenshot (Join-Path $out "$name.png") }
    if ($reply -match "no frame was drawn") { Note "FAIL window suspended at $name, run again"; throw "The game window was suspended" }
    Note "shot $name"
}
function Item($x, $y, $z, $id, $n) {
    Ctl command "summon minecraft:item $x $y $z {Item:{id:'$id',count:$n}}" | Out-Null
}
# Teleports onto an invisible block, so the player doesn't fall while it clicks.
$script:floor = $null
function Stand($x, $y, $z) {
    if ($script:floor) { Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:air | Out-Null }
    $script:floor = @([math]::Floor($x), ($y - 1), [math]::Floor($z))
    Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:barrier | Out-Null
    # `Ctl tp` counts as walking there, and stops at the blocks in between.
    Ctl command "tp @s $x $y $z" | Out-Null
    Start-Sleep -Milliseconds 300
}
function Clear-Deck {
    $script:floor = $null
    Ctl fill -4 120 -8 24 132 14 minecraft:air | Out-Null
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
    Start-Sleep -Milliseconds 600
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
}

function Click($x, $y, $z, $face) {
    Ctl look-at block $x $y $z $face | Out-Null
    Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 500
}
function Wait-Chest($what, $x, $y, $z, $match, $seconds) {
    $end = (Get-Date).AddSeconds($seconds)
    do { $found = (Ctl container $x $y $z).Trim(); if ($found -match $match) { break }; Start-Sleep -Milliseconds 300 } while ((Get-Date) -lt $end)
    Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, ($found -replace ",null", ""))
}

Add-Type -Namespace Win32 -Name Window -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint flags);'
function Start-Game {
    $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The game did not launch, see $log" }
    $reply = Ctl wait-ready
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The world did not load, see $log" }
    # Games open on top of each other, and a covered one draws nothing and takes no clicks.
    Get-CimInstance Win32_Process -Filter "Name='horizon-client.exe'" | Where-Object { $_.CommandLine -like "*$run*" } | ForEach-Object {
        $window = (Get-Process -Id $_.ProcessId).MainWindowHandle
        if ($window -ne 0) { [Win32.Window]::SetWindowPos($window, 0, 250, 120, 0, 0, 0x11) | Out-Null }
    }
    Note ("in the world after {0:n0} s" -f ((Get-Date) - $started).TotalSeconds)
}
function Stop-Game { Ctl quit | Out-Null
    $end = (Get-Date).AddSeconds(30)
    do { Start-Sleep -Milliseconds 500 } while ((Ctl status) -notmatch '"error"' -and (Get-Date) -lt $end)
    Start-Sleep -Seconds 2
 }

function Count($item) {
    $n = 0
    $reply = (Ctl inventory | ConvertFrom-Json)
    foreach ($list in $reply.PSObject.Properties) {
        if ($list.Name -in "hotbar", "main") {
            foreach ($s in $list.Value) { if ($s -and $s.item -eq $item) { $n += $s.count } }
        }
    }
    $n
}
function Has($what, $item, [int]$n) { $found = Count $item; Check $what ($found -eq $n) "$found $item in the inventory, $n expected" }
function Hold($item, $n) {
    Ctl command "clear @s" | Out-Null
    if ($n) {
        Ctl give $item $n | Out-Null
        for ($i = 0; $i -lt 10 -and (Ctl select $item) -match '"error"'; $i++) { Start-Sleep -Milliseconds 200 }
    }
    Start-Sleep -Milliseconds 200
}
function State($x, $y, $z) { (Ctl block $x $y $z | ConvertFrom-Json).state }

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    Start-Game
    Ctl time 6000 | Out-Null
    Ctl fill -10 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl command "gamerule minecraft:advance_time false" | Out-Null
    Ctl command "gamemode creative" | Out-Null
    Stand 6.5 125 8.5
    Ctl look-at 6 120 1 | Out-Null

    # Ten steps with int(hardness / 0.16) + 1 ticks between them; 0 never breaks.
    $tests = @(
        @("minecraft:dirt", 37), @("minecraft:stone", 91), @("minecraft:crafting_table", 145),
        @("minecraft:deepslate", 172), @("minecraft:iron_block", 289), @("minecraft:obsidian", 0),
        @("minecraft:bedrock", 0), @("minecraft:ice", 37))
    for ($i = 0; $i -lt $tests.Count; $i++) {
        $x = 2 * $i - 2
        Ctl setblock $x 120 3 "create:creative_motor[facing=north]" | Out-Null
        Ctl setblock $x 120 2 "create:mechanical_drill[facing=north]" | Out-Null
    }
    Start-Sleep -Milliseconds 1000
    if ($Part -ne "look") {
    $placed = @{}; $done = @{}
    $clock = [Diagnostics.Stopwatch]::StartNew()
    for ($i = 0; $i -lt $tests.Count; $i++) {
        Ctl setblock (2 * $i - 2) 120 1 $tests[$i][0] | Out-Null
        $placed[$i] = $clock.ElapsedMilliseconds
    }
    $paused = 0
    while ($done.Count -lt 6 -and $clock.Elapsed.TotalSeconds -lt 40) {
        for ($i = 0; $i -lt $tests.Count; $i++) {
            if (-not $done.ContainsKey($i) -and (State (2 * $i - 2) 120 1) -match "minecraft:(air|water)") { $done[$i] = $clock.ElapsedMilliseconds }
        }
        # The iron block's drill stands still for a while, and goes on where it was.
        if (-not $paused -and $clock.ElapsedMilliseconds -gt 6000) {
            Ctl setblock 6 120 3 minecraft:air | Out-Null
            $paused = $clock.ElapsedMilliseconds
            Start-Sleep -Milliseconds 1500
            Ctl setblock 6 120 3 "create:creative_motor[facing=north]" | Out-Null
            $paused = $clock.ElapsedMilliseconds - $paused
        }
    }
    for ($i = 0; $i -lt $tests.Count; $i++) {
        $name, $want = $tests[$i]
        if (-not $want) { Check "$name still stands" (-not $done.ContainsKey($i)) (State (2 * $i - 2) 120 1); continue }
        if (-not $done.ContainsKey($i)) { Check $name $false "not broken"; continue }
        $ticks = ($done[$i] - $placed[$i]) / 50
        if ($i -eq 4) { $ticks -= $paused / 50 }
        # Polling, and the wait of up to 11 ticks before a sleeping drill looks again.
        # Taking its motor away and putting it back each wake the iron block's drill early, as in Create.
        $early = if ($i -eq 4) { 66 } else { 6 }
        Check $name ($ticks -gt $want - $early -and $ticks -lt $want + 30) ("{0:n0} ticks, {1} by Create's formula" -f $ticks, $want)
    }
    Check "ice leaves water" ((State 12 120 1) -match "water") (State 12 120 1)
    $items = Ctl entities 24 item
    Check "drops" ($items -match "cobblestone" -and $items -match "cobbled_deepslate" -and $items -match "crafting_table") ($items -replace "\s+", " ")
    }
    if ($Part -ne "time") {
    Ctl setblock 8 120 1 minecraft:obsidian | Out-Null
    # Cracks: deepslate is about half through, obsidian has only just begun.
    Ctl setblock 0 120 1 minecraft:deepslate | Out-Null
    Start-Sleep -Milliseconds 4500
    Shot "01_cracks"
    }
    Clear-Deck

    # Standing on a drill hurts, beside it doesn't.
    Ctl setblock 4 119 6 "create:creative_motor[facing=up]" | Out-Null
    Ctl setblock 4 120 6 "create:mechanical_drill[facing=up]" | Out-Null
    Ctl command "gamemode survival" | Out-Null
    Ctl command "tp @s 5.5 120 6.5" | Out-Null
    Start-Sleep -Milliseconds 1200
    $health = (Ctl state | Select-String '"health":\s*([\d.]+)').Matches[0].Groups[1].Value
    Check "standing beside it is safe" ([double]$health -eq 20) "health $health"
    Ctl command "tp @s 4.5 121 6.5" | Out-Null
    Start-Sleep -Milliseconds 1500
    $events = Ctl events --since 0
    Check "standing on it hurts by Create's 1.75" ($events -match '"amount":1.75,("cause":"create:mechanical_drill",)?"event":"hurt"') "looked at the damage"
    if ($Part -ne "time") { Shot "02_hurt" }
    Ctl command "attribute @s minecraft:max_health base set 1" | Out-Null
    Ctl command "tp @s 4.5 121 6.5" | Out-Null
    Start-Sleep -Milliseconds 1500
    $events = Ctl events --since 0
    Check "the death message is the drill's" ($events -match "impaled by a Mechanical Drill") "looked at the chat"
}
finally {
    Stop-Game
    Remove-Item -Recurse -Force "$run\saves\$world", "$run\.horizon-cache" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
