# Builds the mod, then fills machines in the real game, restarts it and checks that they still hold
# everything. Nothing outside two disposable worlds is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_saving.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
#   ... -Part restart                        # or worlds: half of it, to run both at the same time
param(
    [string]$Build = "",
    [ValidateSet("all", "restart", "worlds")][string]$Part = "all",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "saving-verify"
if ($Build) { $out = Join-Path $out $Build }
if ($Part -ne "all") { $out = Join-Path $out $Part }
$instance = $(if ($env:CREATE_TEST_HOME) { $env:CREATE_TEST_HOME } else { "$env:APPDATA\horizon\instances\create" })
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "SavingVerifyTemp"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Saving verification $(Get-Date -Format s)" | Set-Content $log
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
    if ($reply -match "no frame was drawn") { Note "FAIL window suspended at $name, run again"; throw "The game window was suspended" }
    Note "shot $name"
}
function Item($x, $y, $z, $id, $n) {
    Ctl command "summon minecraft:item $x $y $z {Item:{id:'$id',count:$n}}" | Out-Null
}
# Two shafts joined with real Belt Connector clicks from a standing position within reach.
# (Belts can't be placed block by block: as in Create, a lone segment destroys itself.)
function Belt($from, $to, $axis, $stand, [switch]$OnFloor) {
    Ctl setblock $from[0] $from[1] $from[2] "create:shaft[axis=$axis]" | Out-Null
    Ctl setblock $to[0] $to[1] $to[2] "create:shaft[axis=$axis]" | Out-Null
    if ($OnFloor) { Stand $stand[0] $stand[1] $stand[2] } else { Ctl tp $stand[0] $stand[1] $stand[2] | Out-Null }
    Ctl select create:belt_connector | Out-Null
    foreach ($p in @($from, $to)) {
        Ctl look-at block $p[0] $p[1] $p[2] | Out-Null
        Start-Sleep -Milliseconds 300
        Ctl mouse right click | Out-Null
        Start-Sleep -Milliseconds 400
    }
    Ctl select 9 | Out-Null
    Note ("belt $from -> ${to}: " + (Ctl block $from[0] $from[1] $from[2]).Trim())
}
# Teleports onto an invisible block, so the player doesn't fall while it clicks.
$script:floor = $null
function Stand($x, $y, $z) {
    if ($script:floor) { Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:air | Out-Null }
    $script:floor = @([math]::Floor($x), ($y - 1), [math]::Floor($z))
    Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:barrier | Out-Null
    Ctl tp $x $y $z | Out-Null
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

function Start-Game {
    $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The game did not launch, see $log" }
    $reply = Ctl wait-ready
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The world did not load, see $log" }
    Note ("in the world after {0:n0} s" -f ((Get-Date) - $started).TotalSeconds)
}
function Stop-Game { Ctl quit | Out-Null; Start-Sleep -Seconds 3 }
function Views($prefix) {
    Ctl select 9 | Out-Null
    Stand 6.5 122 6.5
    Ctl look-at 6.2 122 2.5 | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "${prefix}_belt"
    Stand 6.8 122 -0.5
    Ctl look-at 6.8 122.3 -4 | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "${prefix}_filters"
    Stand 16 122 5.5
    Ctl look-at 16 120.4 2.5 | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "${prefix}_machines"
    Stand 21.5 121 5
    Ctl look-at block 20 120 2 up | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "${prefix}_motor"
}
# Takes what a machine holds with an empty hand.
function Take($what, $x, $z, $match, $face = "up") {
    Ctl command "clear @s" | Out-Null
    Ctl select 9 | Out-Null
    Stand ($x + 0.5) 121 ($z + 3)
    Click $x 120 $z $face
    $inventory = (Ctl inventory).Trim()
    $found = if ($inventory -match $match) { "found $match" } else { "not in the inventory" }
    Check $what ($inventory -match $match) $found
}

foreach ($w in $world, "SavingVerifyOther") { Remove-Item -Recurse -Force "$run\saves\$w" -ErrorAction SilentlyContinue }
try {
    Start-Game
    Ctl time 6000 | Out-Null
    Ctl fill -10 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl tp 5.5 120 5.5 | Out-Null
    Ctl command "gamemode creative" | Out-Null
    Ctl command "gamerule minecraft:send_command_feedback false" | Out-Null
    Ctl command "gamerule minecraft:advance_time false" | Out-Null
    foreach ($id in "create:brass_tunnel", "create:brass_funnel", "create:belt_connector", "minecraft:iron_ingot", "minecraft:wheat", "minecraft:coal") {
        Ctl give $id 16 | Out-Null
    }
    Ctl give minecraft:water_bucket 1 | Out-Null

    if ($Part -ne "worlds") {
    # A belt without power, holding two stacks in front of a funnel and a chest.
    Belt @(3, 121, 2) @(9, 121, 2) "z" @(6.0, 120, 5.0)
    Ctl setblock 2 122 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 3 122 2 "create:andesite_belt_funnel[facing=east,shape=retracted]" | Out-Null
    # Only a turning belt picks items up.
    Ctl setblock 3 121 1 "create:creative_motor[facing=south]" | Out-Null
    Item 7.5 122.2 2.5 "minecraft:iron_ingot" 12
    Item 9.2 122.2 2.5 "minecraft:cobblestone" 5
    Start-Sleep -Milliseconds 900
    Ctl setblock 3 121 1 minecraft:air | Out-Null

    # A brass tunnel with a filter and a mode, a brass funnel with a filter.
    Belt @(3, 121, -4) @(9, 121, -4) "z" @(6.0, 120, -1.0)
    Ctl setblock 8 122 -5 "minecraft:chest[facing=north]" | Out-Null
    Stand 5.5 122 -0.5
    Ctl select create:brass_tunnel | Out-Null
    Click 5 121 -4 up
    Ctl select create:brass_funnel | Out-Null
    Stand 8.5 122 -0.5
    Ctl key shift down | Out-Null
    Click 8 122 -5 south
    Ctl key shift up | Out-Null
    Ctl select minecraft:iron_ingot | Out-Null
    Ctl look-at 8.5 122.75 -3.45 | Out-Null
    Start-Sleep -Milliseconds 500
    Ctl mouse right click | Out-Null
    Stand 5.5 121 -0.5
    Ctl look-at 5.5 122.81 -3.03 | Out-Null
    Start-Sleep -Milliseconds 500
    Ctl mouse right click | Out-Null
    Ctl select 9 | Out-Null
    Stand 5.5 122 -1.4
    Ctl look-at 5.5 123 -3.5 | Out-Null
    Start-Sleep -Milliseconds 500
    Ctl mouse right down | Out-Null
    Start-Sleep -Milliseconds 900
    Ctl drag-at right 170 110 203 119 | Out-Null
    Ctl mouse right up | Out-Null

    # A depot, a basin, a millstone and a burner, filled by hand.
    Ctl setblock 12 120 2 "create:depot" | Out-Null
    Ctl setblock 14 120 2 "create:basin" | Out-Null
    Ctl setblock 16 120 2 "create:millstone" | Out-Null
    Ctl setblock 18 120 2 "create:blaze_burner[blaze=smouldering]" | Out-Null
    Stand 13.5 121 5
    Ctl select minecraft:iron_ingot | Out-Null
    Click 12 120 2 up
    Ctl select minecraft:water_bucket | Out-Null
    Click 14 120 2 up
    Item 14.5 121.2 2.5 "minecraft:sand" 3
    Stand 17.5 121 5
    # Create's Millstone takes nothing by hand.
    Item 16.5 121.2 2.5 "minecraft:wheat" 3
    Ctl select minecraft:coal | Out-Null
    Click 18 120 2 up
    Ctl select 9 | Out-Null

    # A chute standing on the floor keeps what falls into it.
    Ctl setblock 10 120 2 "create:chute" | Out-Null
    Item 10.5 121.2 2.5 "minecraft:emerald" 7

    # A saw takes a log while it turns, and keeps it when the power goes.
    Ctl setblock 14 120 7 "create:mechanical_saw[facing=up]" | Out-Null
    Ctl setblock 13 120 7 "create:creative_motor[facing=east]" | Out-Null
    Item 14.5 121.2 7.5 "minecraft:oak_log" 1
    Start-Sleep -Milliseconds 900
    Ctl setblock 13 120 7 minecraft:air | Out-Null

    # A motor set by hand, with a speedometer.
    Ctl setblock 20 120 2 "create:creative_motor[facing=east]" | Out-Null
    Ctl setblock 21 120 2 "create:speedometer[facing=up,axis_along_first=true]" | Out-Null
    Stand 21.5 121 5
    Ctl look-at block 20 120 2 up | Out-Null
    Start-Sleep -Milliseconds 500
    Ctl mouse right down | Out-Null
    Start-Sleep -Milliseconds 900
    Shot "01_motor_board"
    # Far along the lower row; letting go confirms.
    Ctl drag-at right 170 110 230 125 | Out-Null
    Start-Sleep -Milliseconds 500
    Views "02_before"

    # A piston eight blocks from its end, stopped by the restart halfway. Facing east it pushes
    # when it turns backwards (`MechanicalPistonBlockEntity.getMovementSpeed`), so with a motor facing down.
    foreach ($x in -8..-1) { Ctl setblock $x 121 8 "create:piston_extension_pole[facing=east]" | Out-Null }
    Ctl setblock 0 121 8 "create:mechanical_piston[facing=east,axis_along_first=true]" | Out-Null
    Ctl setblock 1 121 8 minecraft:gold_block | Out-Null
    Stand 4.5 122 13
    Ctl look-at 4.5 121 8 | Out-Null
    Ctl setblock 0 122 8 "create:creative_motor[facing=down]" | Out-Null
    Start-Sleep -Seconds 4
    $gold = 1..12 | Where-Object { (Ctl block $_ 121 8) -match "gold_block" }
    Check "the piston is on its way" (-not $gold) "gold blocks standing in the world: '$gold'"
    Shot "03_piston_before"
    Stop-Game

    Start-Game
    Stand 4.5 122 13
    Ctl look-at 4.5 121 8 | Out-Null
    Start-Sleep -Milliseconds 300
    Shot "04_piston_after"
    Views "05_after"
    $end = (Get-Date).AddSeconds(15)
    do { $there = (Ctl block 9 121 8) -match "gold_block"; Start-Sleep -Milliseconds 400 } while (-not $there -and (Get-Date) -lt $end)
    Check "the piston finished its move" $there "gold block at its end: $there"
    # Power for the belt: what it held arrives, and nothing else.
    Ctl setblock 3 121 1 "create:creative_motor[facing=south]" | Out-Null
    Wait-Chest "12 iron from the belt" 2 122 2 '"count":12,"item":"minecraft:iron_ingot"' 15
    Wait-Chest "5 cobblestone from the belt" 2 122 2 '"count":5,"item":"minecraft:cobblestone"' 10
    Take "depot" 12 2 'iron_ingot'
    Take "basin" 14 2 'sand'
    Take "millstone" 16 2 'wheat'
    Take "saw" 14 7 '"minecraft:oak_log":1' south
    Take "chute" 10 2 '"minecraft:emerald":7' south

    # Create moves a piston RPM / 512 blocks a tick: 256 ticks for 8 blocks at 16 RPM.
    Ctl fill -10 120 8 12 122 8 minecraft:air | Out-Null
    foreach ($x in -8..-1) { Ctl setblock $x 121 8 "create:piston_extension_pole[facing=east]" | Out-Null }
    Ctl setblock 0 121 8 "create:mechanical_piston[facing=east,axis_along_first=true]" | Out-Null
    Ctl setblock 1 121 8 minecraft:gold_block | Out-Null
    Ctl setblock 0 122 8 "create:creative_motor[facing=down]" | Out-Null
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ((Ctl block 9 121 8) -notmatch "gold_block" -and $clock.Elapsed.TotalSeconds -lt 20) { Start-Sleep -Milliseconds 50 }
    $took = $clock.Elapsed.TotalSeconds
    Check "a piston moves at Create's speed" ([math]::Abs($took - 12.8) -lt 1) ("{0:n1} s for 8 blocks, 12.8 expected" -f $took)
    }
    if ($Part -eq "restart") { return }

    # Another world in the same game must not see any of it.
    Ctl setblock 12 120 2 "create:depot" | Out-Null
    Ctl give minecraft:gold_ingot 1 | Out-Null
    Ctl select minecraft:gold_ingot | Out-Null
    Stand 13.5 121 5
    Click 12 120 2 up
    Shot "06_depot_gold"
    Ctl pause | Out-Null
    Start-Sleep -Milliseconds 500
    Note ("leaving: " + (Ctl click-button "Save and Quit to Title").Trim())
    Start-Sleep -Seconds 2
    Ctl open SavingVerifyOther 42 creative | Out-Null
    Ctl wait-ready | Out-Null
    Ctl fill -10 119 -8 24 119 14 minecraft:stone | Out-Null
    Ctl fill -4 120 -8 24 132 14 minecraft:air | Out-Null
    Ctl command "gamemode creative" | Out-Null
    Ctl setblock 12 120 2 "create:depot" | Out-Null
    $script:floor = $null
    Stand 13.5 121 5
    Ctl look-at block 12 120 2 up | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "07_other_world"
    Ctl command "clear @s" | Out-Null
    Ctl select 9 | Out-Null
    Click 12 120 2 up
    Check "another world's depot is empty" ((Ctl inventory) -notmatch "gold_ingot") "looked in the inventory"
    Ctl pause | Out-Null
    Start-Sleep -Milliseconds 500
    Ctl click-button "Save and Quit to Title" | Out-Null
    Start-Sleep -Seconds 2
    Ctl open $world | Out-Null
    Ctl wait-ready | Out-Null
    $script:floor = $null
    Take "the first world's depot after switching back" 12 2 'gold_ingot'

    # Saved from another dimension.
    Ctl give minecraft:diamond 1 | Out-Null
    Ctl select minecraft:diamond | Out-Null
    Click 12 120 2 up
    Shot "08_depot_diamond"
    Note ("nether: " + (Ctl command "execute in minecraft:the_nether run tp @s 12 120 2").Trim())
    Start-Sleep -Seconds 3
    Note ("dimension: " + [regex]::Match((Ctl status), '"dimension":"[^"]+"').Value)
    Stop-Game
    Start-Game
    Ctl command "execute in minecraft:overworld run tp @s 13.5 125 5" | Out-Null
    Start-Sleep -Seconds 4
    $script:floor = $null
    Stand 12.5 121 5
    Ctl look-at block 12 120 2 up | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "09_back_from_nether"
    Take "depot saved from the Nether" 12 2 'diamond'
}
finally {
    Stop-Game
    foreach ($w in $world, "SavingVerifyOther") { Remove-Item -Recurse -Force "$run\saves\$w" -ErrorAction SilentlyContinue }
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
