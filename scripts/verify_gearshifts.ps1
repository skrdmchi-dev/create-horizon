# Builds the mod, then runs Sequenced Gearshifts, clutches and chain drives by redstone in the real
# game. Only disposable worlds are touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_gearshifts.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    # "sequencer" and "chain" can run at the same time.
    [ValidateSet("", "sequencer", "chain")][string]$Part = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "gearshift-verify"
if ($Build) { $out = Join-Path $out $Build }
if ($Part) { $out = Join-Path $out $Part }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "ShiftVerify$Part"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Gearshift verification $(Get-Date -Format s)" | Set-Content $log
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
        if ($window -ne 0) { [Win32.Window]::SetWindowPos($window, 0, $(if ($Part -eq "chain") { 980 } else { 20 }), 120, 0, 0, 0x11) | Out-Null }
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

function Aim($x, $y, $z) {
    Ctl look-at $x $y $z | Out-Null
    Start-Sleep -Milliseconds 250
}
function Use($x, $y, $z) {
    Aim $x $y $z
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 500
}

function Prop($state, $key) { if ($state -match "[\[,]$key=([^,\]]+)") { $Matches[1] } }
function Pulse { Ctl setblock 7 125 4 minecraft:redstone_block | Out-Null; Start-Sleep -Milliseconds 200; Ctl setblock 7 125 4 minecraft:air | Out-Null }
# What the gearshift shows, the comparator's power and the log on the bearing.
function Seen { "$(Prop (State 6 125 4) state)/$(Prop (State 4 125 4) power)/$(Prop (State 6 125 2) axis)" }
function Watch([double]$seconds, $until) {
    $seen = @(); $end = (Get-Date).AddSeconds($seconds)
    do { $now = Seen; if ($seen.Count -eq 0 -or $seen[-1] -ne $now) { $seen += $now } } while ((Get-Date) -lt $end -and $now -ne $until)
    $seen -join " "
}
# The window's corner, from the size of the screen in GUI pixels.
function Wheel($x, $y, $steps) { Ctl scroll-at ($script:left + $x) ($script:top + $y) $steps | Out-Null; Start-Sleep -Milliseconds 120 }

function Test-Sequencer {
    Ctl setblock 6 125 3 "create:mechanical_bearing[facing=north]" | Out-Null
    Ctl setblock 6 125 2 "minecraft:oak_log[axis=x]" | Out-Null
    Stand 6.5 124 7.5
    Hold "create:sequenced_gearshift" 1
    Use 6.5 125.5 4.0
    Check "it is placed along the bearing's shaft" ((State 6 125 4) -match "axis=z,state=0,vertical=false") (State 6 125 4)
    Hold "minecraft:stick" 0
    Ctl setblock 5 124 4 minecraft:stone | Out-Null; Ctl setblock 4 124 4 minecraft:stone | Out-Null
    Ctl setblock 5 125 4 "minecraft:comparator[facing=east]" | Out-Null
    Ctl setblock 4 125 4 "minecraft:redstone_wire" | Out-Null
    Ctl setblock 6 125 5 "create:creative_motor[facing=north]" | Out-Null
    Start-Sleep -Milliseconds 500
    Check "at rest it drives nothing" ((Seen) -eq "0/0/x") (Seen)
    Stand 9.8 125 5.2
    Pulse; $seen = Watch 4 "0/0/y"
    Check "a pulse turns the log a quarter" ($seen -match "1/1/" -and $seen -match "0/0/y$") $seen

    Use 7.0 125.5 4.5; Shot "01_screen"
    $screen = (Ctl screen) -replace "\s+", " "; Note "screen $($screen.Substring(0, [math]::Min(300, $screen.Length)))"
    $script:left = [math]::Floor((427 - 173) / 2) - 20; $script:top = [math]::Floor((240 - 161) / 2)
    # A delay of two seconds, then a quarter back.
    Wheel 40 50 1; Wheel 40 50 1
    Shot "02_delay_chosen"
    foreach ($n in 1..11) { Wheel 95 50 1 }
    foreach ($n in 1..4) { Wheel 40 72 1 }
    foreach ($n in 1..1) { Wheel 125 72 -1 }
    Shot "03_program"
    Ctl click-at ($left + 149) ($top + 146) | Out-Null; Start-Sleep -Milliseconds 600; Shot "04_closed"
    Pulse; $seen = Watch 8 "0/0/y"
    Check "turn, wait, and turn back" ($seen -match "1/1/.* 2/2/x .*3/3/.* 0/0/y$") $seen

    Use 7.0 125.5 4.5; Start-Sleep -Milliseconds 300
    Ctl key shift down | Out-Null; Wheel 95 50 1; Ctl key shift up | Out-Null
    Shot "05_kept_and_longer"
    Ctl key esc tap | Out-Null; Start-Sleep -Milliseconds 500
    Pulse; $seen = Watch 4 "2/2/x"
    Ctl save | Out-Null; Stop-Game; Start-Game
    Check "still waiting after a restart" ((Seen) -eq "2/2/x") (Seen)
    $seen = Watch 14 "0/0/y"
    Check "and it goes on" ($seen -match "3/3/.* 0/0/y$") $seen
    $script:floor = $null; Stand 9.5 126 6.5; Aim 6.5 125.5 4.5; Start-Sleep -Milliseconds 500; Shot "06_block"
}

function Test-Chain {
    # A powered clutch lets go of the bearing.
    Ctl setblock 6 125 3 "create:mechanical_bearing[facing=north]" | Out-Null
    Ctl setblock 6 125 2 "minecraft:oak_log[axis=x]" | Out-Null
    Ctl setblock 6 125 4 "create:clutch[axis=z]" | Out-Null
    Ctl setblock 6 125 5 "create:creative_motor[facing=north]" | Out-Null
    Start-Sleep -Milliseconds 700
    Check "a clutch drives the bearing" ((State 6 125 2) -match "air") (State 6 125 2)
    Ctl setblock 7 125 4 minecraft:redstone_block | Out-Null; Start-Sleep -Milliseconds 700
    Check "a powered one doesn't" ((State 6 125 2) -match "log" -and (State 6 125 4) -match "powered=true") "$(State 6 125 2) $(State 6 125 4)"
    Ctl setblock 7 125 4 minecraft:air | Out-Null; Start-Sleep -Milliseconds 700
    Check "and it takes hold again" ((State 6 125 2) -match "air" -and (State 6 125 4) -match "powered=false") "$(State 6 125 2) $(State 6 125 4)"
    Ctl setblock 6 125 4 "create:gearshift[axis=z]" | Out-Null
    Ctl setblock 7 125 4 minecraft:redstone_block | Out-Null; Start-Sleep -Milliseconds 500
    Check "a gearshift is powered too" ((State 6 125 4) -match "powered=true") (State 6 125 4)
    Clear-Deck

    # Three chain drives placed by hand, side by side.
    Ctl setblock 6 125 0 "create:creative_motor[facing=up]" | Out-Null
    Ctl setblock 6 126 0 "create:shaft[axis=y]" | Out-Null
    Ctl setblock 7 125 0 minecraft:stone | Out-Null; Ctl setblock 8 125 0 minecraft:stone | Out-Null
    Ctl setblock 6 126 0 "create:encased_chain_drive[axis=y,axis_along_first=true,part=none]" | Out-Null
    Stand 9.5 128 -1.5
    Hold "create:adjustable_chain_gearshift" 1; Use 7.5 126.0 0.5
    Hold "create:encased_chain_drive" 1; Use 8.5 126.0 0.5
    $row = "$(State 6 126 0) $(State 7 126 0) $(State 8 126 0)"
    Check "they join into one chain" ($row -match "drive\[axis=y,axis_along_first=true,part=start.*gearshift\[axis=y,axis_along_first=true,part=middle.*drive\[axis=y,axis_along_first=true,part=end") $row
    Shot "01_chain"
    foreach ($x in 7, 8) { Ctl setblock $x 127 0 "create:speedometer[facing=north,axis_along_first=false]" | Out-Null }
    Ctl command "item replace entity @s armor.head with create:goggles" | Out-Null
    Hold "minecraft:stick" 0
    Stand 7.5 126 -3.5
    Aim 7.5 127.5 0.0; Start-Sleep -Milliseconds 1500; Shot "02_unpowered"
    Ctl setblock 7 125 0 minecraft:redstone_block | Out-Null; Start-Sleep -Milliseconds 1500
    Check "the gearshift is powered" ((State 7 126 0) -match "powered=true") (State 7 126 0)
    Shot "03_powered"
    Aim 8.5 127.5 0.0; Start-Sleep -Milliseconds 500; Shot "04_the_chain_after_it"
    Ctl setblock 8 126 0 minecraft:air | Out-Null; Start-Sleep -Milliseconds 300
    Check "the chain ends where a drive is missing" ((State 7 126 0) -match "part=end") (State 7 126 0)

    # The wrench.
    Ctl setblock 12 125 0 "create:sequenced_gearshift[axis=x,state=0,vertical=false]" | Out-Null
    Stand 12.5 126 -2.5; Hold "create:wrench" 1
    Use 12.5 126.0 0.5
    $around = State 12 125 0
    Use 12.5 125.5 0.0
    Use 12.5 126.0 0.5
    $up = State 12 125 0
    Check "a wrench turns it around" ($around -match "axis=z.*vertical=false") $around
    Note "after a click on its front and its top: $up"
    Shot "05_wrenched"
}

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    Start-Game
    Ctl time 6000 | Out-Null
    Ctl fill -10 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl command "gamerule minecraft:advance_time false" | Out-Null
    Ctl command "gamerule minecraft:send_command_feedback false" | Out-Null
    Ctl command "gamemode creative" | Out-Null
    if ($Part -ne "chain") { Test-Sequencer }
    if ($Part -ne "sequencer") { Clear-Deck; Test-Chain }
} finally {
    Stop-Game
    Set-Location $repo
    Remove-Item -Recurse -Force "$run\saves\$world", "$run\.horizon-cache" -ErrorAction SilentlyContinue
}
Note ("done in {0:n0} s" -f ((Get-Date) - $started).TotalSeconds)
