# Builds the mod, then drives the real game through Chutes and Smart Chutes and saves
# screenshots plus a log. Nothing outside a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_chutes.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\verify_chutes.ps1
#   ... -NoBuild   # reuse the newest build
param(
    [switch]$NoBuild,
    # Tests this build instead of the newest one.
    [string]$Build = "",
    # Without a part, all run, each in its own game, world and folder.
    [ValidateSet("", "basic", "fans", "smart", "speed", "air", "hands")][string]$Part = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "chute-verify"
if ($Part) { $out = Join-Path $out $Part }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "ChuteVerify$Part"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Chute verification $(Get-Date -Format s)" | Set-Content $log
function Note($text) { Write-Host $text; Add-Content $log $text }

if (-not (Test-Path "$repo\assets\create\models\block\belt_scroll")) {
    python "$repo\scripts\import_create_assets.py" --belt-frames
    if ($LASTEXITCODE -ne 0) { throw "Belt frame generation failed" }
}

if ($Build) {
    $name = $Build
} elseif ($NoBuild) {
    $name = (Get-ChildItem $versions -Directory -Filter "native-c666da0-*" | Sort-Object LastWriteTime | Select-Object -Last 1).Name
} else {
    # The launcher reports on stderr too, which Windows PowerShell would treat as an error.
    $ErrorActionPreference = "Continue"
    $build = & $Launcher native-build $repo --instance create --version $Version --trust-native-code 2>&1 | Out-String
    $ErrorActionPreference = "Stop"
    Add-Content $log $build
    if ($build -notmatch "(native-c666da0-[0-9a-f]+) built") { Write-Host $build; throw "Build failed, see $log" }
    $name = $Matches[1]
}
$game = "$versions\$name\horizon-client.exe"
Note "Using $name"
if (-not $Part) {
    $parts = "basic", "fans", "smart", "speed", "air", "hands"
    # Three games at a time.
    foreach ($first in 0, 3) {
        $children = foreach ($p in $parts[$first..($first + 2)]) {
            Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList "-ExecutionPolicy Bypass -File `"$PSCommandPath`" -Build $name -Part $p"
        }
        $children | Wait-Process
    }
    foreach ($p in $parts) {
        Get-Content "$out\$p\log.txt" | Where-Object { $_ -and $_ -notmatch "^[>{]" -and $_ -notmatch "^shot" }
    }
    Write-Host "Screenshots and logs are in $out"
    exit
}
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
function Shot($name) { Ctl screenshot (Join-Path $out "$name.png") | Out-Null; Note "shot $name" }
function Item($x, $y, $z, $id, $n) {
    Ctl command "summon minecraft:item $x $y $z {Item:{id:'$id',count:$n}}" | Out-Null
}
# Two shafts joined with real Belt Connector clicks from a standing position within reach.
# (Belts can't be placed block by block: as in Create, a lone segment destroys itself.)
function Belt($from, $to, $axis, $stand) {
    Ctl setblock $from[0] $from[1] $from[2] "create:shaft[axis=$axis]" | Out-Null
    Ctl setblock $to[0] $to[1] $to[2] "create:shaft[axis=$axis]" | Out-Null
    Ctl tp $stand[0] $stand[1] $stand[2] | Out-Null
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
function Clear-Deck {
    Ctl fill -4 120 -8 24 132 14 minecraft:air | Out-Null
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
    Start-Sleep -Milliseconds 600
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
}

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The game did not launch, see $log" }
    $reply = Ctl wait-ready
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The world did not load, see $log" }
    Ctl time 6000 | Out-Null
    Ctl fill -8 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl tp 5.5 120 5.5 | Out-Null
    Ctl command "gamemode creative" | Out-Null
    Ctl command "gamerule minecraft:send_command_feedback false" | Out-Null
    Note ("world ready after {0:n0} s" -f ((Get-Date) - $started).TotalSeconds)

    function Block($what, $x, $y, $z) { Note ("${what}: " + (Ctl block $x $y $z).Trim()) }
    function Chest($what, $x, $y, $z) { Note ("${what}: " + (Ctl container $x $y $z).Trim()) }
    function Click($x, $y, $z, $face) {
        Ctl look-at block $x $y $z $face | Out-Null
        Start-Sleep -Milliseconds 300
        Ctl mouse right click | Out-Null
        Start-Sleep -Milliseconds 500
    }
    # Polls a container instead of sleeping for the worst case.
    function Wait-Chest($what, $x, $y, $z, $match, $seconds) {
        $end = (Get-Date).AddSeconds($seconds)
        do { $found = (Ctl container $x $y $z).Trim(); if ($found -match $match) { break }; Start-Sleep -Milliseconds 300 } while ((Get-Date) -lt $end)
        Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, ($found -replace ",null", ""))
    }
    foreach ($id in "chute", "smart_chute", "encased_fan", "industrial_iron_block", "belt_connector") {
        Ctl give "create:$id" 16 | Out-Null
    }
    Ctl give create:wrench 1 | Out-Null
    Ctl command "item replace entity @s armor.head with create:goggles" | Out-Null
    function State($what, $x, $y, $z, $match) {
        $now = (Ctl block $x $y $z).Trim()
        Note ("{0} {1}: {2}" -f $(if ($now -match $match) { "PASS" } else { "FAIL" }), $what, $now)
    }
    # On an invisible platform, so that nothing moves while aiming.
    function Stand($x, $y, $z) {
        Ctl setblock ([int][Math]::Floor($x)) ([int]$y - 1) ([int][Math]::Floor($z)) minecraft:barrier | Out-Null
        Ctl tp $x $y $z | Out-Null
        Start-Sleep -Milliseconds 300
    }
    function View($x, $y, $z, $tx, $ty, $tz) {
        Stand $x $y $z
        Ctl look-at $tx $ty $tz | Out-Null
        Start-Sleep -Milliseconds 400
    }
    # A motor geared up to 64 RPM, turning the shaft of a fan above (`$dy` = 1) or below it (-1).
    function Gear([int]$x, [int]$y, [int]$z, [int]$dy) {
        $m = if ($dy -gt 0) { $y + 1 } else { $y - 3 }
        $far = if ($dy -gt 0) { $y + 2 } else { $y - 2 }
        Ctl setblock $x ($y + $dy) $z "create:cogwheel[axis=y]" | Out-Null
        Ctl setblock ($x + 1) ($y + $dy) ($z - 1) "create:large_cogwheel[axis=y]" | Out-Null
        Ctl setblock ($x + 1) $far ($z - 1) "create:cogwheel[axis=y]" | Out-Null
        Ctl setblock ($x + 2) $far ($z - 2) "create:large_cogwheel[axis=y]" | Out-Null
        Ctl setblock ($x + 2) $m ($z - 2) "create:creative_motor[facing=up]" | Out-Null
    }
    Ctl give minecraft:iron_ingot 16 | Out-Null

    if ($Part -eq "speed") {
    # A fan at 16 RPM moves items 16 / 64 / 20 of a block a tick (`ChuteBlockEntity.getItemMotion`):
    # 80 ticks for each of three chutes, 12 seconds in all.
    Ctl setblock 5 120 2 "create:creative_motor[facing=up]" | Out-Null
    Ctl setblock 5 121 2 "create:encased_fan[facing=up]" | Out-Null
    foreach ($y in 122..124) { Ctl setblock 5 $y 2 "create:chute[shape=window]" | Out-Null }
    Ctl setblock 5 125 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 6 122 2 "create:andesite_funnel[facing=east,extracting=false]" | Out-Null
    View 5.5 122 6.5 5.5 123.5 2.5
    Start-Sleep -Seconds 1
    Ctl command "gamerule minecraft:send_command_feedback true" | Out-Null
    # Counted in game ticks: seconds drift when the computer is busy.
    function Ticks { if ((Ctl command "time query gametime") -match '(\d+)\D*"\]') { [int]$Matches[1] } else { throw "No game time" } }
    foreach ($run in 1..3) {
        $from = Ticks
        Item 6.7 122.4 2.5 "minecraft:iron_ingot" 1
        $end = (Get-Date).AddSeconds(30)
        do { Start-Sleep -Milliseconds 50; $found = Ctl container 5 125 2 } while ($found -notmatch "`"count`":$run," -and (Get-Date) -lt $end)
        $took = (Ticks) - $from
        Note ("{0} three chutes at 16 RPM took {1} ticks (Create: 240 and a few to hand over)" -f $(if ($took -ge 238 -and $took -le 255) { "PASS" } else { "FAIL" }), $took)
    }
    Shot "30_speed"
    }
    elseif ($Part -eq "basic") {
    # 1. Chest to chest through a window, seen from the side.
    Ctl setblock 5 120 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 5 121 2 "create:chute" | Out-Null
    Ctl setblock 5 122 2 "create:chute[shape=window]" | Out-Null
    Ctl setblock 5 123 2 "create:chute[shape=window]" | Out-Null
    Ctl setblock 5 124 2 "minecraft:chest[facing=north]" | Out-Null
    View 5.5 121 5.6 5.5 122.4 2.5
    Ctl container 5 124 2 minecraft:cobblestone 40 | Out-Null
    foreach ($n in 1..3) { Shot "01_falling_$n" }
    Wait-Chest "chest gets 40 in stacks of 16, 16 and 8" 5 120 2 '"count":40' 10
    Ctl container 5 124 2 minecraft:iron_ingot 64 | Out-Null
    Ctl container 5 124 2 minecraft:iron_ingot 64 1 | Out-Null
    foreach ($n in 1..3) { Shot "02_ingots_$n" }

    # 2. Built by clicking: a slide of bent chutes, then an item down it.
    Clear-Deck
    Ctl setblock 2 120 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 2 121 2 "create:chute" | Out-Null
    Stand 5.5 122 4.5
    Ctl select create:chute | Out-Null
    Click 2 121 2 east
    Click 3 122 2 east
    Stand 7.5 124 4.5
    Click 4 123 2 east
    State "first bent chute (in line)" 3 122 2 "facing=east.*shape=normal"
    State "middle bent chute (in line)" 4 123 2 "facing=east.*shape=normal"
    State "last bent chute (open end)" 5 124 2 "facing=east.*shape=intersection"
    State "lowest chute" 2 121 2 "facing=down.*shape=intersection"
    Item 5.5 126 2.5 "minecraft:iron_ingot" 5
    View 5 121 7 3.8 122.6 2.5
    Shot "03_slide"
    Wait-Chest "slid into the chest" 2 120 2 '"count":5' 10
    # An existing chute bends when its neighbour's side is clicked.
    Ctl setblock 3 122 2 minecraft:air | Out-Null
    Start-Sleep -Milliseconds 400
    State "lowest chute straightens" 2 121 2 "facing=down.*shape=normal"
    State "chute without a target straightens" 4 123 2 "facing=down.*shape=(normal|intersection)"
    Ctl setblock 3 122 2 "create:chute" | Out-Null
    Stand 5.5 121 4.5
    Click 2 121 2 east
    State "existing chute bends" 3 122 2 "facing=east"

    # 3. Wrench, casing, empty hand, dismantling.
    Clear-Deck
    Ctl setblock 5 121 2 "create:chute" | Out-Null
    Ctl setblock 5 120 2 minecraft:stone | Out-Null
    Stand 5.5 120 5
    Ctl select create:wrench | Out-Null
    Click 5 121 2 south
    State "wrenched to a window" 5 121 2 "shape=window"
    Shot "04_window"
    Click 5 121 2 south
    State "wrenched back" 5 121 2 "shape=normal"
    Ctl select create:industrial_iron_block | Out-Null
    Click 5 121 2 south
    State "encased" 5 121 2 "shape=encased"
    Shot "05_encased"
    Ctl select create:wrench | Out-Null
    Click 5 121 2 south
    State "casing removed" 5 121 2 "shape=normal"
    # Stone below holds the item in the middle.
    Item 5.5 122.3 2.5 "minecraft:iron_ingot" 7
    Start-Sleep -Milliseconds 1200
    Ctl select 9 | Out-Null
    Ctl look-at block 5 121 2 south | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "06_goggles_contains"
    Click 5 121 2 south
    Shot "07_taken_by_hand"
    Ctl setblock 5 120 2 minecraft:air | Out-Null
    Item 5.5 122.3 2.5 "minecraft:cobblestone" 9
    Start-Sleep -Milliseconds 1500
    Note ("dropped out of the bottom (expect 9): " + (Ctl entities 16 item).Trim())
    Ctl select create:wrench | Out-Null
    Ctl key shift down | Out-Null
    Click 5 121 2 south
    Ctl key shift up | Out-Null
    State "dismantled" 5 121 2 "air"
    }
    elseif ($Part -eq "fans") {
    # 4. A fan on top lifts items off a belt and the ground into a chest.
    Belt @(3, 120, 2) @(8, 120, 2) "z" @(6.0, 120, 5.0)
    Ctl setblock 3 120 1 "create:creative_motor[facing=south]" | Out-Null
    Ctl setblock 5 122 2 "create:chute[shape=window]" | Out-Null
    Ctl setblock 5 123 2 "create:chute[shape=window]" | Out-Null
    Ctl setblock 5 124 2 "create:encased_fan[facing=down]" | Out-Null
    Gear 5 124 2 1
    Ctl setblock 6 124 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 6 125 2 minecraft:stone | Out-Null
    View 5.5 121 6.5 5.5 122.4 2.5
    Ctl select 9 | Out-Null
    Ctl look-at block 5 122 2 south | Out-Null
    Start-Sleep -Milliseconds 1200
    Shot "10_goggles_pull"
    Item 7.5 121.3 2.5 "minecraft:iron_ingot" 5
    Item 3.6 121.3 2.5 "minecraft:iron_ingot" 5
    foreach ($n in 1..5) { Start-Sleep -Milliseconds 300; Shot "11_lifted_$n" }
    Note ("belt: " + (Ctl entities 16 item).Trim())

    # 5. A fan below pushes from one chest into another, through a side branch as well.
    Clear-Deck
    Ctl setblock 5 124 2 "create:encased_fan[facing=up]" | Out-Null
    Gear 5 124 2 -1
    Ctl setblock 5 125 2 "create:chute[shape=window]" | Out-Null
    Ctl setblock 5 126 2 "create:chute" | Out-Null
    Ctl setblock 5 127 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 4 125 2 "minecraft:hopper[facing=east]" | Out-Null
    Ctl setblock 6 125 2 "create:andesite_funnel[facing=east,extracting=false]" | Out-Null
    Item 6.7 125.4 2.5 "minecraft:iron_ingot" 6
    View 5.5 124 6.5 5.5 126 2.5
    Shot "12_pushed_up"
    Wait-Chest "pushed up into the chest" 5 127 2 '"count":6' 12
    Ctl look-at block 5 125 2 south | Out-Null
    Start-Sleep -Milliseconds 900
    Shot "13_goggles_push"
    # Air coming out of the top, against the sky.
    Ctl setblock 5 127 2 minecraft:air | Out-Null
    View 5.5 126 5.5 5.5 127.6 2.5
    Start-Sleep -Milliseconds 1200
    foreach ($n in 1..10) { Shot "13_air_$n" }
    View 5.5 124 6.5 5.5 126 2.5
    Ctl setblock 5 127 2 minecraft:air | Out-Null
    Item 6.7 125.4 2.5 "minecraft:cobblestone" 3
    foreach ($n in 1..4) { Start-Sleep -Milliseconds 500; Shot "14_blown_out_$n" }

    # 6. A belt's end and a tunnelless side feed a chute; items on the ground above fall in.
    Clear-Deck
    Stand 5.0 121 5.0
    Belt @(3, 122, 2) @(7, 122, 2) "z" @(5.0, 121, 5.0)
    Ctl setblock 3 122 1 "create:creative_motor[facing=south]" | Out-Null
    foreach ($x in 2, 8) {
        Ctl setblock $x 122 2 "create:chute" | Out-Null
        Ctl setblock $x 121 2 "minecraft:chest[facing=north]" | Out-Null
    }
    Item 5.5 123.3 2.5 "minecraft:iron_ingot" 12
    View 5 122 7 5 122.4 2.5
    Shot "15_belt_end"
    $end = (Get-Date).AddSeconds(12)
    do { $both = (Ctl container 2 121 2) + (Ctl container 8 121 2); Start-Sleep -Milliseconds 300 } while ($both -notmatch '"count":12' -and (Get-Date) -lt $end)
    Note ("{0} belt end fed a chute: {1}" -f $(if ($both -match '"count":12') { "PASS" } else { "FAIL" }), ($both -replace ",null", ""))

    # 7. Fans placed on chutes face them.
    Clear-Deck
    Ctl setblock 5 121 2 "create:chute" | Out-Null
    Ctl select create:encased_fan | Out-Null
    Stand 5.5 123 4.2
    Click 5 121 2 up
    State "fan on top faces the chute" 5 122 2 "facing=down"
    }
    elseif ($Part -eq "air") {
    # 10. A fork: half the push goes up each branch, and items take the free one.
    Ctl setblock 2 123 2 "create:encased_fan[facing=up]" | Out-Null
    Ctl setblock 2 124 2 "create:chute[shape=window]" | Out-Null
    Ctl setblock 3 125 2 "create:chute[facing=east,shape=intersection]" | Out-Null
    Ctl setblock 1 125 2 "create:chute[facing=west,shape=intersection]" | Out-Null
    foreach ($x in 1, 3) { Ctl setblock $x 126 2 "minecraft:chest[facing=north]" | Out-Null }
    Ctl setblock 2 124 3 "create:andesite_funnel[facing=south,extracting=false]" | Out-Null
    # Keeps waiting items in front of the funnel.
    Ctl setblock 2 123 3 minecraft:barrier | Out-Null
    Gear 2 123 2 -1
    # 11. A fan above turning the wrong way pushes down.
    Ctl setblock 8 121 2 "minecraft:chest[facing=north]" | Out-Null
    foreach ($y in 122, 123) { Ctl setblock 8 $y 2 "create:chute[shape=window]" | Out-Null }
    Ctl setblock 8 124 2 "create:encased_fan[facing=down]" | Out-Null
    Ctl setblock 8 125 2 "create:creative_motor[facing=down]" | Out-Null
    Ctl setblock 8 123 3 "create:andesite_funnel[facing=south,extracting=false]" | Out-Null
    # 12. A fan below turning the wrong way pulls down; the item waits on it.
    Ctl setblock 13 121 2 "create:creative_motor[facing=up]" | Out-Null
    foreach ($x in 13, 12) { Ctl setblock $x 122 2 "create:cogwheel[axis=y]" | Out-Null }
    Ctl setblock 12 123 2 "create:encased_fan[facing=up]" | Out-Null
    foreach ($y in 124, 125) { Ctl setblock 12 $y 2 "create:chute[shape=window]" | Out-Null }
    Ctl setblock 12 126 2 "minecraft:chest[facing=north]" | Out-Null
    # 13. Lifting an item off the ground, and off a Depot.
    foreach ($y in 122, 123) { Ctl setblock 16 $y 2 "create:chute[shape=window]" | Out-Null }
    Ctl setblock 20 121 2 "create:depot" | Out-Null
    Item 20.5 122.2 2.5 "minecraft:iron_ingot" 9
    Item 16.5 120.2 2.5 "minecraft:iron_ingot" 3
    # 14. A Smart Chute above a fan only lets its filter through.
    Ctl setblock -3 123 2 "create:encased_fan[facing=up]" | Out-Null
    Ctl setblock -3 124 2 "create:chute[shape=window]" | Out-Null
    Ctl setblock -3 125 2 "create:smart_chute[powered=false]" | Out-Null
    Ctl setblock -3 126 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock -3 124 3 "create:andesite_funnel[facing=south,extracting=false]" | Out-Null
    Stand -2.5 125 5.2
    Ctl select minecraft:iron_ingot | Out-Null
    Ctl look-at -2.5 125.69 2.97 | Out-Null
    Start-Sleep -Milliseconds 700
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 500
    Ctl select 9 | Out-Null
    Gear -3 123 2 -1

    Item -2.5 124.4 3.7 "minecraft:iron_ingot" 4
    Wait-Chest "smart chute lets iron up" -3 126 2 '"count":4,"item":"minecraft:iron_ingot"' 12
    Item -2.5 124.4 3.7 "minecraft:cobblestone" 4
    View -2.5 124 6.5 -2.5 124.5 3
    Start-Sleep -Milliseconds 2500
    Shot "40_smart_with_fan"
    Chest "above the smart chute (expect no cobblestone)" -3 126 2

    foreach ($id in "iron_ingot", "gold_ingot", "copper_ingot", "diamond") { Item 2.5 124.4 3.7 "minecraft:$id" 1 }
    View 2.5 124 7.5 2.5 125.5 2.5
    foreach ($n in 1..4) { Start-Sleep -Milliseconds 500; Shot "41_fork_$n" }
    Wait-Chest "fork: east chest got something" 3 126 2 '"count":1' 8
    Wait-Chest "fork: west chest got something" 1 126 2 '"count":1' 8
    Start-Sleep -Seconds 2
    Chest "fork: east at the end" 3 126 2
    Chest "fork: west at the end" 1 126 2

    Ctl look-at block 8 122 2 south | Out-Null
    View 8.5 122 6.5 8.5 122.6 3
    Start-Sleep -Milliseconds 600
    Item 8.5 123.4 3.7 "minecraft:iron_ingot" 6
    Shot "42_pushed_down"
    Wait-Chest "pushed down into the chest" 8 121 2 '"count":6' 12

    Ctl container 12 126 2 minecraft:iron_ingot 5 | Out-Null
    View 12.5 124 6.5 12.5 124.6 3
    Start-Sleep -Milliseconds 2500
    Shot "43_pulled_down"
    Chest "chest over the pulling fan (expect empty)" 12 126 2

    View 16.5 121 6.5 16.5 123.4 3
    Note ("on the ground before (expect 3 iron): " + (Ctl entities 5 item).Trim())
    Ctl setblock 16 124 2 "create:encased_fan[facing=down]" | Out-Null
    Gear 16 124 2 1
    foreach ($n in 1..3) { Start-Sleep -Milliseconds 500; Shot "44_ground_$n" }
    Start-Sleep -Milliseconds 1500
    Shot "44_ground_4"
    Note ("on the ground after (expect none): " + (Ctl entities 5 item).Trim())

    Ctl setblock 20 122 2 "create:chute[shape=window]" | Out-Null
    View 20.5 121 6.5 20.5 122.5 3
    $loose = (Ctl entities 7 item).Trim()
    Note ("{0} the dropped ingots went onto the Depot: {1}" -f $(if ($loose -match '"entities":\[\]') { "PASS" } else { "FAIL" }), $loose)
    Shot "45_depot_before"
    Ctl setblock 20 123 2 "create:encased_fan[facing=down]" | Out-Null
    Gear 20 123 2 1
    Start-Sleep -Milliseconds 2500
    Shot "46_depot_after"
    }
    elseif ($Part -eq "hands") {
    # 15. A Brass Tunnel shares items between two chutes beside it and one at the belt's end.
    foreach ($at in @(6, 1), @(6, 3), @(2, 2)) {
        Ctl setblock $at[0] 120 $at[1] "minecraft:chest[facing=north]" | Out-Null
    }
    Belt @(3, 121, 2) @(9, 121, 2) "z" @(6.0, 120, 5.0)
    foreach ($at in @(6, 1), @(6, 3), @(2, 2)) { Ctl setblock $at[0] 121 $at[1] "create:chute" | Out-Null }
    Ctl give create:brass_tunnel 1 | Out-Null
    Stand 7.5 122 5.5
    Ctl select create:brass_tunnel | Out-Null
    Click 6 121 2 up
    State "tunnel opens to both chutes" 6 122 2 "brass_tunnel.*shape=cross"
    Ctl setblock 3 121 1 "create:creative_motor[facing=south]" | Out-Null
    # 16. A chute drops onto a belt.
    Belt @(13, 121, 2) @(18, 121, 2) "z" @(15.0, 120, 5.0)
    Ctl setblock 13 121 1 "create:creative_motor[facing=south]" | Out-Null
    Ctl setblock 12 120 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 12 121 2 "create:chute" | Out-Null
    Ctl setblock 16 122 2 "create:chute[shape=window]" | Out-Null
    Item 8.5 122.2 2.5 "minecraft:iron_ingot" 30
    Item 16.5 123.3 2.5 "minecraft:iron_ingot" 11
    View 15.5 122 6.5 15.5 121.8 2.5
    foreach ($n in 1..3) { Shot "50_onto_belt_$n"; Start-Sleep -Milliseconds 300 }
    Wait-Chest "off the belt again" 12 120 2 '"count":11' 12
    View 7.5 123 6.5 6.3 121.5 2.5
    Shot "51_tunnel"
    foreach ($at in @(6, 1), @(6, 3), @(2, 2)) { Wait-Chest "tunnel's chute at $at" $at[0] 120 $at[1] '"count":10' 12 }

    # 17. Survival: placing uses the item up, mining drops the chute and what it holds.
    Clear-Deck
    Ctl command "clear @s" | Out-Null
    Ctl give create:chute 5 | Out-Null
    Ctl give minecraft:diamond_pickaxe 1 | Out-Null
    Ctl setblock 5 120 2 minecraft:stone | Out-Null
    Stand 6.5 120 5
    Ctl command "gamemode survival" | Out-Null
    Ctl select create:chute | Out-Null
    function Have($what, $match) {
        $now = (Ctl inventory).Trim()
        Note ("{0} {1}: {2}" -f $(if ($now -match $match) { "PASS" } else { "FAIL" }), $what, $now)
    }
    Click 5 120 2 up
    State "placed in survival" 5 121 2 "facing=down"
    Have "4 chutes left" '"count":4,"item":"create:chute"'
    Click 5 121 2 east
    State "second one bends" 6 122 2 "facing=east"
    Have "3 chutes left" '"count":3,"item":"create:chute"'
    Item 5.5 122.3 2.5 "minecraft:iron_ingot" 7
    Start-Sleep -Milliseconds 1200
    Ctl select minecraft:diamond_pickaxe | Out-Null
    Note ("mined: " + (Ctl break 5 121 2).Trim())
    Shot "52_mined"
    Note ("lying there (expect a chute and 7 iron, unless picked up): " + (Ctl entities 8 item).Trim())
    Have "inventory after mining" '"item":"create:chute"'

    # A click on a Depot takes the whole stack from the hand.
    Ctl setblock 7 120 2 "create:depot" | Out-Null
    Ctl command "clear @s" | Out-Null
    Ctl give minecraft:gold_ingot 5 | Out-Null
    Stand 7.5 120 4.5
    Ctl select minecraft:gold_ingot | Out-Null
    Click 7 120 2 up
    Have "the whole stack is down" '"counts":\{\}'
    Ctl give minecraft:diamond_pickaxe 1 | Out-Null
    Ctl give create:chute 4 | Out-Null

    # 18. Under water.
    Ctl command "gamemode creative" | Out-Null
    Clear-Deck
    Ctl setblock 5 118 2 minecraft:stone | Out-Null
    foreach ($at in @(4, 2), @(6, 2), @(5, 1), @(5, 3)) { Ctl setblock $at[0] 118 $at[1] minecraft:stone | Out-Null }
    Ctl setblock 5 119 2 minecraft:water | Out-Null
    Ctl tp 5.5 120 3.35 | Out-Null
    Start-Sleep -Milliseconds 300
    Ctl select create:chute | Out-Null
    Click 5 118 2 up
    State "placed in water" 5 119 2 "chute.*waterlogged=true"
    Ctl look-at 5.5 119.5 2.5 | Out-Null
    Start-Sleep -Milliseconds 400
    Shot "53_waterlogged"
    Ctl command "gamemode survival" | Out-Null
    Ctl select minecraft:diamond_pickaxe | Out-Null
    Note ("mined under water: " + (Ctl break 5 119 2).Trim())
    State "water stays" 5 119 2 "minecraft:water"
    }
    else {
    # 8. A smart chute sorts, counts and obeys redstone.
    Ctl setblock 5 121 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 5 123 2 "minecraft:chest[facing=north]" | Out-Null
    Stand 5.5 122 5.2
    Ctl setblock 5 122 2 "create:smart_chute[powered=false]" | Out-Null
    Ctl select minecraft:iron_ingot | Out-Null
    Ctl look-at 5.5 122.69 2.97 | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "20_filter_empty"
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "21_filter_iron"
    Ctl container 5 123 2 minecraft:cobblestone 30 0 | Out-Null
    Ctl container 5 123 2 minecraft:iron_ingot 20 1 | Out-Null
    Wait-Chest "only iron passes" 5 121 2 '"count":20,"item":"minecraft:iron_ingot"' 8
    Chest "left above (expect 30 cobblestone)" 5 123 2
    Ctl look-at 5.5 122.69 2.97 | Out-Null
    Start-Sleep -Milliseconds 300
    Ctl mouse right down | Out-Null
    Start-Sleep -Milliseconds 900
    Shot "22_amount_board"
    Ctl drag-at right 170 110 184 125 | Out-Null
    Ctl mouse right up | Out-Null
    Start-Sleep -Milliseconds 600
    Shot "23_amount_set"
    Ctl setblock 4 122 2 minecraft:redstone_block | Out-Null
    Start-Sleep -Milliseconds 300
    State "powered" 5 122 2 "powered=true"
    Ctl container 5 123 2 minecraft:iron_ingot 20 1 | Out-Null
    Start-Sleep -Milliseconds 1500
    Chest "while powered (expect still 20 below)" 5 121 2
    Shot "24_powered"
    Ctl setblock 4 122 2 minecraft:air | Out-Null
    Start-Sleep -Milliseconds 2500
    State "unpowered" 5 122 2 "powered=false"
    Chest "after exact amounts" 5 121 2
    Chest "above after exact amounts" 5 123 2
    # 9. Every shape close up, then a smart chute placed by hand.
    Clear-Deck
    Ctl setblock 3 121 2 "create:chute" | Out-Null
    Ctl setblock 5 121 2 "create:chute[shape=window]" | Out-Null
    Ctl setblock 7 121 2 "create:chute[shape=encased]" | Out-Null
    Ctl select create:smart_chute | Out-Null
    Ctl setblock 9 120 2 minecraft:stone | Out-Null
    Stand 9.5 121 4.8
    Click 9 120 2 up
    State "smart chute placed" 9 121 2 "smart_chute.powered=false"
    View 6.5 121 6.5 6.5 121.6 2.5
    Shot "25_shapes"
    }
}
finally {
    Ctl quit | Out-Null
    Start-Sleep -Seconds 3
    Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
