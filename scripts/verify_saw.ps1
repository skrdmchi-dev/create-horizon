# Drives the real game through the Mechanical Saw (cutting, felling, placing), a Hand Crank losing its
# support and the Rotational Speed Controller at 64 RPM, and saves screenshots plus a log. Nothing outside a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_saw.ps1 -Build native-c666da0-...
#   ... -Tag before   # keep the shots of another build in a folder of their own
# The parts run side by side, each in its own game, world and folder.
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "cut", "tree", "feed", "crank")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "saw-verify\$Tag"
$parts = "cut", "tree", "feed", "crank"
if (-not $Part) {
    $children = foreach ($p in $parts) {
        Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList "-ExecutionPolicy Bypass -File `"$PSCommandPath`" -Build $Build -Tag $Tag -Part $p"
    }
    $children | Wait-Process
    foreach ($p in $parts) {
        Write-Host "== $p"
        Get-Content "$out\$p\log.txt" | Where-Object { $_ -and $_ -notmatch "^[>{]" -and $_ -notmatch "^shot" }
    }
    Write-Host "Screenshots and logs are in $out"
    exit
}
$out = Join-Path $out $Part
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$game = "$versions\$Build\horizon-client.exe"
$world = "SawVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Saw verification $(Get-Date -Format s), $Build" | Set-Content $log
function Note($text) { Write-Host $text; Add-Content $log $text }
Set-Location $run
# Silent: the player may be watching or listening to something else.
$options = if (Test-Path "$run\options.txt") { @(Get-Content "$run\options.txt" | Where-Object { $_ -notmatch "^soundCategory_master:" }) } else { @() }
Set-Content "$run\options.txt" ($options + "soundCategory_master:0.0") -Encoding ascii
$socket = Join-Path $run "ctl.sock"
$env:HORIZON_HOME = "$env:APPDATA\horizon\instances\create"

function Ctl {
    $ErrorActionPreference = "Continue"
    $reply = & $ctl --socket $socket @args 2>&1 | Out-String
    Add-Content $log "> $args`r`n$($reply.Trim())"
    $reply
}
function Do-Ctl { Ctl @args | Out-Null }
function Shot($name) {
    $reply = Ctl screenshot (Join-Path $out "$name.png")
    if ($reply -match "error") { throw "no picture of ${name}: $($reply.Trim())" }
    Note "shot $name"
}
$script:floor = $null
function Stand($x, $y, $z) {
    if ($script:floor) { Do-Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:air }
    $script:floor = @([math]::Floor($x), ($y - 1), [math]::Floor($z))
    Do-Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:barrier
    Do-Ctl tp $x $y $z
    Start-Sleep -Milliseconds 300
}

try {
    $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
    if ($LASTEXITCODE -ne 0) { throw "The game did not launch, see $log" }
    $reply = Ctl wait-ready
    if ($LASTEXITCODE -ne 0) { throw "The world did not load, see $log" }
    Do-Ctl time 6000
    Do-Ctl fill -8 119 -8 24 119 14 minecraft:stone
    Do-Ctl fill -8 120 -8 24 132 14 minecraft:air
    Do-Ctl tp 5.5 120 5.5
    Do-Ctl command "gamemode creative"
    Do-Ctl command "gamerule minecraft:send_command_feedback false"
    Do-Ctl command "item replace entity @s armor.head with create:goggles"
    Do-Ctl select 9

    if ($Part -eq "cut") {
        # Three upward saws: X axis throwing on the floor, Z axis into a depot, X axis for an unknown item.
        Do-Ctl setblock 0 120 2 "create:creative_motor[facing=east]"
        Do-Ctl setblock 1 120 2 "create:mechanical_saw[facing=up,axis_along_first=true]"
        Do-Ctl setblock 5 120 1 "create:creative_motor[facing=south]"
        Do-Ctl setblock 5 120 2 "create:mechanical_saw[facing=up,axis_along_first=false]"
        Do-Ctl setblock 4 120 2 "create:depot"
        Do-Ctl setblock 6 120 2 "create:depot"
        Do-Ctl setblock 8 120 2 "create:creative_motor[facing=east]"
        Do-Ctl setblock 9 120 2 "create:mechanical_saw[facing=up,axis_along_first=true]"
        Do-Ctl wait 30
        Stand 3.5 122 5.5; Do-Ctl look-at 3.5 120.6 2.5; Start-Sleep -Milliseconds 400; Shot "01_idle"
        $drop = 'summon minecraft:item {0} 121.2 2.5 {{Item:{{id:\"{1}\",count:{2}}},Motion:[0.0,0.0,0.0]}}'
        Do-Ctl command ($drop -f 1.5, "minecraft:oak_log", 1)
        Do-Ctl command ($drop -f 5.5, "minecraft:stripped_oak_log", 3)
        Do-Ctl command ($drop -f 9.5, "minecraft:diamond", 1)
        foreach ($n in 1..7) { Do-Ctl wait 12; Shot "02_cut_$n" }
        Do-Ctl wait 180; Shot "03_after"
        # Empty hand on a saw at work.
        Do-Ctl command ($drop -f 1.5, "minecraft:birch_log", 1)
        Do-Ctl wait 25
        Stand 1.5 121 4.6; Do-Ctl look-at block 1 120 2; Start-Sleep -Milliseconds 300; Shot "04_before_taking"
        Do-Ctl mouse right click; Do-Ctl wait 8; Shot "05_taken"
    }

    if ($Part -eq "tree") {
        Do-Ctl setblock 10 120 2 "create:creative_motor[facing=east]"
        Do-Ctl setblock 12 119 2 minecraft:dirt
        foreach ($y in 120..124) { Do-Ctl setblock 12 $y 2 minecraft:oak_log }
        Do-Ctl fill 10 123 0 14 124 4 "minecraft:oak_leaves[distance=2]" replace minecraft:air
        Do-Ctl fill 11 125 1 13 126 3 "minecraft:oak_leaves[distance=2]" replace minecraft:air
        # Stone in front of a second saw must stay.
        Do-Ctl setblock 10 120 8 "create:creative_motor[facing=east]"
        Do-Ctl setblock 11 120 8 "create:mechanical_saw[facing=east]"
        Do-Ctl setblock 12 120 8 minecraft:stone
        Stand 6.5 122 6.5; Do-Ctl look-at 12.5 122 2.5; Start-Sleep -Milliseconds 400; Shot "01_tree"
        Do-Ctl setblock 11 120 2 "create:mechanical_saw[facing=east]"
        Do-Ctl wait 12; Shot "02_sawing"
        Do-Ctl wait 140; Shot "03_felled"
        foreach ($y in 120, 122, 124) { Note ("log at ${y}: " + (Ctl block 12 $y 2).Trim()) }
        Note ("leaves: " + (Ctl block 13 126 3).Trim())
        Note ("stone: " + (Ctl block 12 120 8).Trim())
        Stand 13.4 121 10.4; Do-Ctl look-at 11.5 120.5 8.5; Start-Sleep -Milliseconds 400; Shot "04_blade_front"

        # Placing by hand: on the floor it faces up, against a wall it faces the player.
        Do-Ctl give create:mechanical_saw 4
        Do-Ctl select create:mechanical_saw
        Do-Ctl setblock 1 120 10 minecraft:stone; Do-Ctl setblock 1 121 10 minecraft:stone
        Stand 1.5 121 12.9; Do-Ctl look-at 1.5 120 11.3; Start-Sleep -Milliseconds 300
        Do-Ctl mouse right click; Do-Ctl wait 6; Shot "05_placed"
        Note ("placed: " + (Ctl block 1 120 11).Trim())

        # A crank whose block goes away.
        Do-Ctl setblock 5 120 11 minecraft:stone
        Do-Ctl setblock 5 121 11 "create:hand_crank[facing=up]"; Do-Ctl wait 10
        Note ("crank: " + (Ctl block 5 121 11).Trim())
        Do-Ctl setblock 5 120 11 minecraft:air; Do-Ctl wait 10
        Note ("crank without support: " + (Ctl block 5 121 11).Trim())

        # Speed Controller: 16 RPM in, 64 set by hand. The output speedometer stands clear of the Value Box.
        Do-Ctl select 9
        Do-Ctl setblock 0 121 0 "create:creative_motor[facing=east]"
        Do-Ctl setblock 1 121 0 "create:speedometer[facing=up,axis_along_first=true]"
        Do-Ctl setblock 2 121 0 "create:rotation_speed_controller[axis=x]"
        Do-Ctl setblock 2 122 0 "create:large_cogwheel[axis=z]"
        Do-Ctl setblock 2 122 -1 "create:speedometer[facing=up,axis_along_first=false]"
        Stand 1.5 121 3.0
        Do-Ctl look-at block 2 121 0 south; Start-Sleep -Milliseconds 500
        Do-Ctl mouse right down; Start-Sleep -Milliseconds 700; Shot "06_board"
        Do-Ctl drag-at right 280 185 330 185 363 185; Start-Sleep -Milliseconds 300
        Do-Ctl mouse right up; Start-Sleep -Milliseconds 1500; Shot "07_set"
        Stand 0.5 123 -2.5
        Do-Ctl look-at block 2 122 -1; Start-Sleep -Milliseconds 700; Shot "08_output"
        Do-Ctl look-at block 1 121 0; Start-Sleep -Milliseconds 700; Shot "09_input"
    }

    if ($Part -eq "feed") {
        # The filter: slabs only, set by hand on the slot, from planks dropped on the saw.
        Do-Ctl setblock 0 120 2 "create:creative_motor[facing=east]"
        Do-Ctl setblock 1 120 2 "create:mechanical_saw[facing=up,axis_along_first=true,flipped=false]"
        Do-Ctl give minecraft:oak_slab 1
        Do-Ctl select minecraft:oak_slab
        Stand 1.5 121 4.4; Do-Ctl look-at 1.6875 120.75 2.5; Start-Sleep -Milliseconds 500; Shot "01_slot"
        Do-Ctl mouse right click; Do-Ctl wait 6; Shot "02_filter_set"
        $drop = 'summon minecraft:item {0} 121.2 2.5 {{Item:{{id:\"{1}\",count:{2}}},Motion:[0.0,0.0,0.0]}}'
        Do-Ctl command ($drop -f 1.5, "minecraft:oak_planks", 2)

        # Belt -> saw -> belt, along X. The motors turn both belts the way the saw moves items.
        Do-Ctl setblock 6 120 6 "create:shaft[axis=z]"; Do-Ctl setblock 9 120 6 "create:shaft[axis=z]"
        Do-Ctl setblock 11 120 6 "create:shaft[axis=z]"; Do-Ctl setblock 14 120 6 "create:shaft[axis=z]"
        Do-Ctl give create:belt_connector 16
        foreach ($x in 6, 9, 11, 14) {
            Stand ($x + 0.5) 121 9.0
            Do-Ctl select create:belt_connector
            Do-Ctl look-at block $x 120 6; Start-Sleep -Milliseconds 300
            Do-Ctl mouse right click; Start-Sleep -Milliseconds 400
        }
        Do-Ctl select 9
        Do-Ctl setblock 10 120 6 "create:mechanical_saw[facing=up,axis_along_first=false]"
        Do-Ctl setblock 10 120 5 "create:creative_motor[facing=south]"
        foreach ($x in 6, 14) { Do-Ctl setblock $x 120 7 "create:creative_motor[facing=north]" }
        # Chest, funnel, saw, funnel, chest: andesite funnels stand on the saw.
        Do-Ctl setblock 4 120 10 "create:creative_motor[facing=south]"
        Do-Ctl setblock 4 120 11 "create:mechanical_saw[facing=up,axis_along_first=false]"
        Do-Ctl setblock 3 121 11 "minecraft:chest"
        Do-Ctl setblock 5 121 11 "minecraft:chest"
        Do-Ctl command 'item replace block 3 121 11 container.0 with minecraft:oak_log 3'
        Do-Ctl setblock 4 121 11 "create:andesite_belt_funnel[facing=east,shape=pushing]"
        # A chute above a saw.
        Do-Ctl setblock 9 120 10 "create:creative_motor[facing=south]"
        Do-Ctl setblock 9 120 11 "create:mechanical_saw[facing=up,axis_along_first=false]"
        Do-Ctl setblock 9 121 11 "create:chute"
        Do-Ctl setblock 9 122 11 "minecraft:chest"
        Do-Ctl command 'item replace block 9 122 11 container.0 with minecraft:oak_log 2'
        # A pulling funnel on a saw puts the result in the chest behind it.
        Do-Ctl setblock 14 120 10 "create:creative_motor[facing=south]"
        Do-Ctl setblock 14 120 11 "create:mechanical_saw[facing=up,axis_along_first=false]"
        Do-Ctl setblock 15 121 11 "minecraft:chest"
        Do-Ctl setblock 14 121 11 "create:andesite_belt_funnel[facing=west,shape=pulling]"
        Do-Ctl command 'summon minecraft:item 14.5 120.8 11.5 {Item:{id:\"minecraft:oak_log\",count:1},Motion:[0.0,0.0,0.0]}'
        Do-Ctl command 'summon minecraft:item 7.5 121.3 6.5 {Item:{id:\"minecraft:oak_log\",count:1},Motion:[0.0,0.0,0.0]}'
        Stand 7.5 124 14.5; Do-Ctl look-at 8.0 120.5 8.5; Start-Sleep -Milliseconds 300
        foreach ($n in 1..9) { Shot "03_lines_$n"; Do-Ctl wait 20 }
        Note ("belts: " + (Ctl block 8 120 6).Trim() + (Ctl block 12 120 6).Trim())
        Note ("funnel: " + (Ctl block 4 121 11).Trim())
        Do-Ctl command "execute if items block 15 121 11 container.* minecraft:stripped_oak_log run setblock 15 123 11 minecraft:gold_block"
        Do-Ctl wait 3; Note ("gold if the pulling funnel filled its chest: " + (Ctl block 15 123 11).Trim())
        Stand 10.5 122 9.0; Do-Ctl look-at 12.5 120.5 6.5; Start-Sleep -Milliseconds 300; Shot "03_z_belts"
        Stand 1.5 121 4.4; Do-Ctl look-at 1.5 120.6 2.0; Start-Sleep -Milliseconds 400; Shot "04_slabs"
    }

    if ($Part -eq "crank") {
        # One click on an upright crank, then on one lying on its side.
        Do-Ctl setblock 1 120 2 "create:shaft[axis=y]"
        Do-Ctl setblock 1 121 2 "create:hand_crank[facing=up]"
        Do-Ctl setblock 5 120 2 "create:shaft[axis=x]"
        Do-Ctl setblock 6 120 2 "create:hand_crank[facing=east]"
        Do-Ctl wait 10
        foreach ($c in @("up", 1, 121), @("side", 6, 120)) {
            Stand ($c[1] + 0.5) 121 4.4
            Do-Ctl look-at block $c[1] $c[2] 2; Start-Sleep -Milliseconds 500; Shot "01_$($c[0])_rest"
            Do-Ctl mouse right click; Shot "02_$($c[0])_a"; Shot "02_$($c[0])_b"; Shot "02_$($c[0])_c"
            Do-Ctl wait 25; Shot "03_$($c[0])_stopped"
        }
        # Turning costs food, and a spinning blade costs health: both need survival.
        Do-Ctl command "gamemode survival"
        Do-Ctl wait 5; Shot "04_survival_before"
        Do-Ctl mouse right down; Do-Ctl wait 420; Shot "05_cranked"; Do-Ctl mouse right up
        Do-Ctl setblock 9 120 2 "create:creative_motor[facing=east]"
        Do-Ctl setblock 10 120 2 "create:mechanical_saw[facing=up,axis_along_first=true]"
        Do-Ctl wait 5; Do-Ctl tp 10.5 120.8 2.5; Do-Ctl wait 25; Shot "06_on_the_blade"
    }
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
