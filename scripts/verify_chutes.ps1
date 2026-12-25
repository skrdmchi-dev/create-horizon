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
    # Without a part, both run side by side, each in its own game, world and folder.
    [ValidateSet("", "basic", "fans", "smart")][string]$Part = "",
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
    $children = foreach ($p in "basic", "fans", "smart") {
        Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList "-ExecutionPolicy Bypass -File `"$PSCommandPath`" -Build $name -Part $p"
    }
    $children | Wait-Process
    foreach ($p in "basic", "fans", "smart") {
        Get-Content "$out\$p\log.txt" | Where-Object { $_ -and $_ -notmatch "^[>{]" -and $_ -notmatch "^shot" }
    }
    Write-Host "Screenshots and logs are in $out"
    exit
}
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Set-Location $run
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

    if ($Part -eq "basic") {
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
