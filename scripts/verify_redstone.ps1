# Builds the mod, then sends a signal through Redstone Links and runs the pulse blocks and latches
# in the real game, tick by tick. Only disposable worlds are touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_redstone.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    # "links" and "pulses" can run at the same time.
    [ValidateSet("", "links", "pulses")][string]$Part = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "redstone-verify"
if ($Build) { $out = Join-Path $out $Build }
if ($Part) { $out = Join-Path $out $Part }
$instance = $(if ($env:CREATE_TEST_HOME) { $env:CREATE_TEST_HOME } else { "$env:APPDATA\horizon\instances\create" })
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "RedstoneVerify$Part"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Redstone verification $(Get-Date -Format s)" | Set-Content $log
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
        if ($window -ne 0) { [Win32.Window]::SetWindowPos($window, 0, $(if ($Part -eq "pulses") { 980 } else { 20 }), 120, 0, 0, 0x11) | Out-Null }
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

function Sneak-Use($x, $y, $z) {
    Aim $x $y $z
    Ctl key shift down | Out-Null; Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 300
    Ctl key shift up | Out-Null; Start-Sleep -Milliseconds 400
}
function Power($what, $x, $n) {
    Start-Sleep -Milliseconds 300
    $wire = State $x 120 3
    Check $what ($wire -match "power=$n\b") $wire
}

function Test-Links {
    # A signal of 14 into the transmitter at x=4, and a wire out of the receiver at x=8.
    Ctl fill 2 120 3 3 120 3 minecraft:redstone_wire | Out-Null
    Ctl setblock 4 120 3 "create:redstone_link[facing=up]" | Out-Null
    Ctl setblock 8 120 3 "create:redstone_link[facing=up,receiver=true]" | Out-Null
    Ctl setblock 9 120 3 minecraft:redstone_wire | Out-Null
    Ctl setblock 8 118 3 minecraft:redstone_lamp | Out-Null
    Ctl setblock 1 120 3 minecraft:redstone_block | Out-Null
    Power "the signal arrives at its strength" 9 14
    Check "the block under a receiver is powered" ((State 8 118 3) -match "lit=true") (State 8 118 3)

    Stand 6.5 121 5.5
    Hold "minecraft:diamond" 3
    Aim 4.5 120.19 3.656; Start-Sleep -Milliseconds 400; Shot "01_slot"
    Use 4.5 120.19 3.656
    Has "the item is kept" "minecraft:diamond" 3
    Power "another frequency is not heard" 9 0
    Use 8.5 120.19 3.656
    Power "the same frequency is" 9 14
    Hold "minecraft:oak_planks" 1
    Use 8.5 120.19 3.34
    Power "the second item counts too" 9 0
    Use 4.5 120.19 3.34
    Power "both items match" 9 14
    Shot "02_items"

    Hold "create:wrench" 1
    Use 4.2 120.25 3.2
    Check "a wrench makes it a receiver" ((State 4 120 3) -match "receiver=true") (State 4 120 3)
    Power "two receivers are silent" 9 0
    Hold "minecraft:stick" 0
    Sneak-Use 4.2 120.25 3.2
    Check "sneaking makes it a transmitter" ((State 4 120 3) -match "receiver=false") (State 4 120 3)
    Power "and it sends again" 9 14

    # By hand onto the side of a block, which then goes.
    Ctl setblock 6 121 2 minecraft:stone | Out-Null
    Hold "create:redstone_link" 1
    Use 6.5 121.5 3.0
    Check "a link hangs on a wall" ((State 6 121 3) -match "redstone_link\[facing=south") (State 6 121 3)
    Hold "minecraft:diamond" 1
    Use 6.5 121.66 3.19; Aim 6.5 121.66 3.19; Shot "03_wall"
    Ctl setblock 6 121 2 minecraft:air | Out-Null; Start-Sleep -Milliseconds 400
    Check "and falls off without it" ((State 6 121 3) -match "air") (State 6 121 3)

    Ctl save | Out-Null
    Stop-Game; Start-Game
    $script:floor = $null
    Stand 6.5 121 5.5; Aim 6.5 120.2 3.5; Start-Sleep -Milliseconds 800
    Power "still on after a restart" 9 14
    Shot "04_after_restart"
    Ctl setblock 1 120 3 minecraft:air | Out-Null
    Power "off at the source" 9 0
    Check "the block under it is off" ((State 8 118 3) -match "lit=false") (State 8 118 3)
    Ctl setblock 1 120 3 minecraft:redstone_block | Out-Null
    Power "on again" 9 14
    Ctl setblock 4 120 3 minecraft:air | Out-Null
    Power "off once the transmitter is gone" 9 0
}

$blocks = "pulse_repeater", "pulse_extender", "pulse_timer", "powered_latch", "powered_toggle_latch"
function Row($key) { -join (0..4 | ForEach-Object { if ((State (1 + 2 * $_) 120 3) -match "\b$key=true") { "1" } else { "0" } }) }
function Steps([int]$n) {
    -join (1..$n | ForEach-Object { Ctl command "tick step 1" | Out-Null; Start-Sleep -Milliseconds 90; (Row "powering") + " " })
}
function Input-All($block) { foreach ($i in 0..4) { Ctl setblock (1 + 2 * $i) 120 2 $block | Out-Null } }

function Test-Pulses {
    Stand 5.5 121 6.5
    foreach ($i in 0..4) {
        Ctl setblock (1 + 2 * $i) 120 3 "create:$($blocks[$i])[facing=north]" | Out-Null
        Ctl setblock (1 + 2 * $i) 120 4 minecraft:redstone_wire | Out-Null
    }
    Aim 5.5 120 3.5; Start-Sleep -Milliseconds 500; Shot "01_all"
    # One column each for the repeater, extender, timer, latch and toggle latch.
    Ctl command "tick freeze" | Out-Null; Start-Sleep -Milliseconds 300
    Input-All minecraft:redstone_block
    $on = Steps 7
    Note "ticks with the input on:  $on"
    $list = $on.Trim() -split " "
    Check "the pulse repeater gives two ticks" (-join ($list | ForEach-Object { $_[0] }) -match "^0*110+$") $on
    Check "the extender, latch and toggle latch turn on, the timer stops" ($list[-1] -eq "01011") $list[-1]
    Input-All minecraft:air
    $off = Steps 7
    Note "ticks with the input off: $off"
    $last = ($off.Trim() -split " ")[-1]
    Check "the latches stay on, the extender goes off" ($last -match "^00.11$") $last
    Input-All minecraft:redstone_block; $second = (Steps 4).Trim() -split " "
    Check "a second pulse turns the toggle latch off" ($second[-1] -match "10$") $second[-1]
    Input-All minecraft:air; $null = Steps 4
    Ctl setblock 6 120 3 minecraft:redstone_block | Out-Null; $side = (Steps 3).Trim() -split " "
    Check "the side input resets the latch" ($side[-1] -match "00$") $side[-1]
    Ctl setblock 6 120 3 minecraft:air | Out-Null
    Ctl command "tick unfreeze" | Out-Null; Start-Sleep -Milliseconds 400

    # Clicks: invert, and the board.
    Hold "minecraft:stick" 0
    Stand 7.5 121 5.7
    Use 9.15 120.125 3.2
    Check "a click turns the toggle latch on" ((State 9 120 3) -match "powering=true" -and (State 9 120 4) -match "power=15") "$(State 9 120 3), $(State 9 120 4)"
    Stand 2.5 121 5.0
    Use 1.15 120.125 3.2
    Check "a click inverts the repeater" ((State 1 120 3) -match "inverted=true" -and (State 1 120 4) -match "power=15") "$(State 1 120 3), $(State 1 120 4)"
    Use 1.5 120.14 3.5
    Check "and so does a short click on its value" ((State 1 120 3) -match "inverted=false") (State 1 120 3)
    Aim 3.5 120.14 3.5; Start-Sleep -Milliseconds 400; Shot "02_value"
    Ctl mouse right down | Out-Null; Start-Sleep -Milliseconds 900; Shot "03_board"
    # Three seconds, on the second row.
    Ctl drag-at right 170 100 157 119 | Out-Null; Start-Sleep -Milliseconds 700
    Shot "04_value_set"
    Ctl setblock 3 120 2 minecraft:redstone_block | Out-Null; Start-Sleep -Milliseconds 400
    Ctl setblock 3 120 2 minecraft:air | Out-Null; Start-Sleep -Milliseconds 700
    Check "the extender holds on for its interval" ((State 3 120 3) -match "powered=false,powering=true") (State 3 120 3)
    Shot "05_glowing"
    Ctl save | Out-Null
    Stop-Game; Start-Game
    $script:floor = $null
    Stand 2.5 121 5.0; Aim 3.5 120.14 3.5; Start-Sleep -Milliseconds 1500; Shot "06_after_restart"
    Check "it has run out after the restart" ((State 3 120 3) -match "powered=false,powering=false") (State 3 120 3)
    Ctl setblock 3 120 2 minecraft:redstone_block | Out-Null; Start-Sleep -Milliseconds 400
    Ctl setblock 3 120 2 minecraft:air | Out-Null; Start-Sleep -Milliseconds 700
    Check "and kept its interval" ((State 3 120 3) -match "powered=false,powering=true") (State 3 120 3)
    Check "the toggle latch is still on" ((State 9 120 3) -match "powering=true") (State 9 120 3)
    Hold "create:wrench" 1
    Use 1.15 120.125 3.2
    Check "a wrench turns it" ((State 1 120 3) -match "facing=east") (State 1 120 3)
    Ctl setblock 9 119 3 minecraft:air | Out-Null; Start-Sleep -Milliseconds 400
    Check "without ground it drops" ((State 9 120 3) -match "air") (State 9 120 3)
}

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    Start-Game
    Ctl time 6000 | Out-Null
    Ctl fill -10 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl command "gamerule minecraft:advance_time false" | Out-Null
    Ctl command "gamemode creative" | Out-Null
    if ($Part -ne "pulses") { Test-Links }
    if ($Part -ne "links") { Clear-Deck; Test-Pulses }
} finally {
    Stop-Game
    Set-Location $repo
    Remove-Item -Recurse -Force "$run\saves\$world", "$run\.horizon-cache" -ErrorAction SilentlyContinue
}
Note ("done in {0:n0} s" -f ((Get-Date) - $started).TotalSeconds)
