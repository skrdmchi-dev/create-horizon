# Drives the real game through the Mechanical Saw (cutting, felling, placing), a Hand Crank losing its
# support and the Rotational Speed Controller at 64 RPM, and saves screenshots plus a log. Nothing outside a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_saw.ps1 -Build native-c666da0-...
#   ... -Tag before   # keep the shots of another build in a folder of their own
# The parts run side by side, each in its own game, world and folder.
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "cut", "tree")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "saw-verify\$Tag"
$parts = "cut", "tree"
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
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
