# Drives the real game through the Encased Fan: washing, smelting, smoking and haunting on depots, a
# belt and the ground, and pushing and pulling. Saves screenshots plus a log. Nothing outside a
# disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_fan.ps1 -Build native-c666da0-...
# The parts run side by side, each in its own game, world and folder.
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "process", "push")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "fan-verify\$Tag"
$parts = "process", "push"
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
$world = "FanVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Fan verification $(Get-Date -Format s), $Build" | Set-Content $log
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

    $drop = 'summon minecraft:item {0} {1} {2} {{Item:{{id:\"{3}\",count:{4}}},Motion:[0.0,0.0,0.0]}}'

    if ($Part -eq "process") {
        # One lane per kind: motor, fan, catalyst, bars, a depot under the stream, items at the wall.
        Do-Ctl fill -2 120 0 18 120 6 minecraft:stone
        Do-Ctl fill -2 121 6 18 121 6 minecraft:glass
        $lanes = @(
            @(0, "minecraft:water", "create:crushed_raw_iron", "minecraft:red_wool"),
            @(4, "minecraft:lava", "minecraft:raw_iron", "minecraft:sand"),
            @(8, "minecraft:campfire[lit=true]", "minecraft:beef", "minecraft:potato"),
            @(12, "minecraft:soul_campfire[lit=true]", "minecraft:cobblestone", "minecraft:red_sand"))
        foreach ($lane in $lanes) {
            $x = $lane[0]
            Do-Ctl fill ($x - 1) 121 2 ($x - 1) 121 2 minecraft:glass
            Do-Ctl fill ($x + 1) 121 2 ($x + 1) 121 2 minecraft:glass
            Do-Ctl setblock $x 121 3 minecraft:iron_bars
            Do-Ctl setblock $x 120 4 create:depot
        }
        # A belt that carries wool under a second water stream and stops at a stone.
        Do-Ctl fill 15 121 2 17 121 2 minecraft:glass
        Do-Ctl setblock 16 121 3 minecraft:iron_bars
        Do-Ctl fill 13 120 4 16 120 4 minecraft:air
        Do-Ctl setblock 13 120 4 "create:shaft[axis=z]"; Do-Ctl setblock 16 120 4 "create:shaft[axis=z]"
        Do-Ctl setblock 13 120 5 "create:creative_motor[facing=north]"
        Do-Ctl give create:belt_connector 1
        foreach ($x in 13, 16) {
            Do-Ctl tp ($x + 0.5) 122 6.5; Do-Ctl select create:belt_connector
            Do-Ctl look-at block $x 120 4; Start-Sleep -Milliseconds 300
            Do-Ctl mouse right click; Start-Sleep -Milliseconds 400
        }
        # Depots are filled by hand before any fan turns.
        foreach ($lane in $lanes) {
            Do-Ctl give $lane[2] 1; Do-Ctl select $lane[2]
            Do-Ctl tp ($lane[0] + 0.5) 122 6.5
            Do-Ctl look-at ($lane[0] + 0.5) 120.8 4.5; Start-Sleep -Milliseconds 300
            Do-Ctl mouse right click; Do-Ctl wait 4
        }
        Do-Ctl command "clear @s"
        foreach ($lane in $lanes + , @(16, "minecraft:water")) {
            Do-Ctl setblock $lane[0] 121 2 $lane[1]
            Do-Ctl setblock $lane[0] 121 1 "create:encased_fan[facing=south]"
            Do-Ctl setblock $lane[0] 121 0 "create:creative_motor[facing=south]"
            if ($lane[3]) { Do-Ctl command ($drop -f ($lane[0] + 0.5), 121.1, 5.5, $lane[3], 1) }
        }
        Do-Ctl command ($drop -f 6.5, 121.1, 5.5, "minecraft:beef", 1)
        Do-Ctl command ($drop -f 4.5, 121.1, 5.2, "minecraft:beef", 1)
        Do-Ctl command ($drop -f 13.5, 121.0, 4.5, "minecraft:blue_wool", 1)
        Stand 8.5 124 12.5; Do-Ctl look-at 8.5 121 3.5; Start-Sleep -Milliseconds 300
        Shot "01_started"; Do-Ctl wait 60; Shot "02_working"
        foreach ($x in 0, 4, 8, 12) {
            Do-Ctl tp ($x + 0.5) 122 8.0; Do-Ctl look-at ($x + 0.5) 121 3; Start-Sleep -Milliseconds 300
            Shot "03_lane_$x"
        }
        Do-Ctl wait 60
        Note ("too early, should be the originals: " + (Ctl entities).Trim())
        Do-Ctl wait 160
        Note ("dropped items after: " + (Ctl entities).Trim())
        Stand 8.5 124 12.5; Do-Ctl look-at 8.5 121 3.5; Start-Sleep -Milliseconds 300; Shot "04_done"
        Do-Ctl tp 14.5 122 8.0; Do-Ctl look-at 15.5 120.8 4.5; Start-Sleep -Milliseconds 300; Shot "05_belt"
        foreach ($x in 0, 4, 8, 12) {
            Do-Ctl tp ($x + 0.5) 122 6.5; Do-Ctl look-at ($x + 0.5) 120.8 4.5; Start-Sleep -Milliseconds 300
            Shot "06_depot_$x"
            Do-Ctl mouse right click; Do-Ctl wait 4
        }
        Note ("taken from the depots: " + (Ctl inventory).Trim())
    }

    if ($Part -eq "push") {
        # A Speed Controller set to 255 by hand drives one fan.
        Do-Ctl setblock 0 121 0 "create:creative_motor[facing=east]"
        Do-Ctl setblock 1 121 0 "create:shaft[axis=x]"
        Do-Ctl setblock 2 121 0 "create:rotation_speed_controller[axis=x]"
        Do-Ctl setblock 2 122 0 "create:large_cogwheel[axis=z]"
        Stand 1.5 121 3.0
        Do-Ctl look-at block 2 121 0 south; Start-Sleep -Milliseconds 500
        Do-Ctl mouse right down; Start-Sleep -Milliseconds 700
        Do-Ctl drag-at right 280 185 330 185 363 185; Start-Sleep -Milliseconds 300
        Do-Ctl mouse right up; Start-Sleep -Milliseconds 800
        Do-Ctl fill 2 121 2 2 121 24 minecraft:stone
        Do-Ctl setblock 2 122 1 "create:encased_fan[facing=south]"
        Do-Ctl wait 20
        Stand 8.5 124 8.5; Do-Ctl look-at 2.5 122.3 6.5; Start-Sleep -Milliseconds 300
        Do-Ctl command ($drop -f 2.5, 122.1, 3.5, "minecraft:gold_ingot", 1)
        Do-Ctl command "summon minecraft:pig 2.5 122 6.5"
        foreach ($n in 1..4) { Shot "01_push_$n"; Do-Ctl wait 6 }
        Note ("particles: " + ((Ctl status) -replace '^.*"particles":(\{[^}]*\}).*$', '$1'))
        Note ("pushed: " + (Ctl entities).Trim())
        # The player, standing still in the stream.
        Do-Ctl tp 2.5 122 4.5; Do-Ctl look-at 2.5 122.5 0; Note ("player before: " + (Ctl state).Trim())
        Do-Ctl wait 10; Shot "02_player"; Do-Ctl wait 20; Shot "02_player_b"
        Note ("player after: " + (Ctl state).Trim())
        # Two cogwheels turn a fan the other way, so it pulls.
        Do-Ctl setblock 12 120 0 "create:creative_motor[facing=south]"
        Do-Ctl setblock 12 120 1 "create:cogwheel[axis=z]"
        Do-Ctl setblock 13 120 1 "create:cogwheel[axis=z]"
        Do-Ctl setblock 13 120 2 "create:encased_fan[facing=south]"
        Do-Ctl command ($drop -f 13.5, 120.1, 5.8, "minecraft:diamond", 1)
        # Haunting turns a horse into a skeleton horse, and a lava stream sets a pig alight.
        Do-Ctl setblock 20 121 0 "create:creative_motor[facing=south]"
        Do-Ctl setblock 20 121 1 "create:encased_fan[facing=south]"
        Do-Ctl fill 19 120 2 21 122 5 minecraft:glass
        Do-Ctl fill 20 121 2 20 122 4 minecraft:air
        Do-Ctl setblock 20 121 2 "minecraft:soul_campfire[lit=true]"
        Do-Ctl command "summon minecraft:horse 20.5 121 4.2 {NoAI:1b,Tame:1b}"
        Stand 17.5 122 5.5; Do-Ctl look-at 13.5 120.3 4.0; Start-Sleep -Milliseconds 300
        Note ("before pulling: " + (Ctl entities).Trim())
        Shot "03_pull_1"; Do-Ctl wait 60; Shot "03_pull_2"
        Note ("after pulling: " + (Ctl entities).Trim())
        Do-Ctl tp 24.5 121 7.5; Do-Ctl look-at 20.5 121.8 4.0; Start-Sleep -Milliseconds 300
        Shot "04_horse_1"; Do-Ctl wait 60; Shot "04_horse_2"
        Note ("skeleton_horse here: " + ((Ctl entities) -match "skeleton_horse"))
    }
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
