# Drives the real game through the Crushing Wheels: items from the ground, belts and chests, mobs
# and the player. Saves screenshots plus a log. Nothing outside a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_crusher.ps1 -Build native-c666da0-...
# The parts run side by side, each in its own game, world and folder.
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "items", "feed", "mobs", "mill")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "crusher-verify\$Tag"
$parts = "items", "feed", "mobs", "mill"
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
$world = "CrushVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Crushing Wheel verification $(Get-Date -Format s), $Build" | Set-Content $log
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
    # Two wheels at height $y with shafts along Z, turned against each other by hand-set motors: the
    # left one from the south side, the right one from the north side, so that they pull down.
    function Wheels($x, $y, $z, $left = "north", $right = "south") {
        Do-Ctl setblock $x $y $z "create:crushing_wheel[axis=z]"
        Do-Ctl setblock ($x + 2) $y $z "create:crushing_wheel[axis=z]"
        $side = @{ south = -1; north = 1 }
        Do-Ctl setblock $x $y ($z + $side[$left]) "create:creative_motor[facing=$left]"
        Do-Ctl setblock ($x + 2) $y ($z + $side[$right]) "create:creative_motor[facing=$right]"
        Do-Ctl wait 25
    }
    # A belt along X at z 0, between two x, y places.
    function Belt($from, $to) {
        foreach ($p in $from, $to) { Do-Ctl setblock $p[0] $p[1] 0 "create:shaft[axis=z]" }
        Stand (($from[0] + $to[0]) / 2 + 0.5) 122 3.5
        Do-Ctl select create:belt_connector
        foreach ($p in $from, $to) {
            Do-Ctl look-at block $p[0] $p[1] 0; Start-Sleep -Milliseconds 300
            Do-Ctl mouse right click; Start-Sleep -Milliseconds 400
        }
        Do-Ctl select 9
    }
    function Block($x, $y, $z) { (Ctl block $x $y $z).Trim() }

    if ($Part -eq "items") {
        Wheels 0 122 0
        Note ("controller: " + (Block 1 122 0))
        Wheels 8 122 0 "south" "north"
        Note ("reversed: " + (Block 9 122 0))
        Do-Ctl setblock 4 122 6 "create:crushing_wheel[axis=z]"; Do-Ctl setblock 6 122 6 "create:crushing_wheel[axis=z]"
        Do-Ctl wait 25; Note ("standing still: " + (Block 5 122 6))
        Stand 1.5 124 5.5; Do-Ctl look-at 1.5 122.3 0.5; Start-Sleep -Milliseconds 300
        Do-Ctl command ($drop -f 1.5, 123.4, 0.5, "minecraft:copper_ore", 4)
        Do-Ctl command ($drop -f 1.5, 125.4, 0.5, "minecraft:gravel", 1)
        foreach ($n in 1..4) { Shot "01_items_$n"; Do-Ctl wait 8 }
        Do-Ctl wait 200; Shot "02_mid"
        Do-Ctl wait 200; Shot "03_done"
        Note ("made: " + (Ctl entities).Trim())
        # Straight into the reversed wheels from below: thrown up and out.
        Do-Ctl command ($drop -f 9.5, 121.9, 0.5, "minecraft:wheat", 1)
        Stand 9.5 124 5.5; Do-Ctl look-at 9.5 122.5 0.5; Shot "04_up_a"; Do-Ctl wait 90; Shot "04_up_b"
        Note ("upwards: " + (Ctl entities).Trim())
        # Placing a wheel right beside another one is refused, and breaking one removes the controller.
        Do-Ctl give create:crushing_wheel 1; Do-Ctl select create:crushing_wheel
        Stand 4.5 125 6.5; Do-Ctl look-at block 4 122 6 up; Start-Sleep -Milliseconds 300
        Do-Ctl mouse right click; Do-Ctl wait 4; Note ("wheel on a wheel's rim: " + (Block 4 123 6))
        Do-Ctl setblock 1 122 0 minecraft:air; Do-Ctl wait 3; Note ("controller comes back: " + (Block 1 122 0))
        Do-Ctl setblock 0 122 0 minecraft:air; Do-Ctl wait 3; Note ("wheel gone: " + (Block 1 122 0))
    }

    if ($Part -eq "feed") {
        # Belt -> wheels -> belt below, as in most factories; and a chest, a chute and a depot.
        Do-Ctl give create:belt_connector 16
        Belt @(0, 122) @(3, 122)
        Belt @(4, 121) @(9, 121)
        # Wheels with shafts along X, so that the belt runs in between them from the side.
        foreach ($z in -1, 1) { Do-Ctl setblock 4 122 $z "create:crushing_wheel[axis=x]" }
        Do-Ctl setblock 3 122 -1 "create:creative_motor[facing=east]"
        Do-Ctl setblock 5 122 1 "create:creative_motor[facing=west]"
        Do-Ctl setblock 0 122 1 "create:creative_motor[facing=north]"
        Do-Ctl setblock 9 121 1 "create:creative_motor[facing=north]"
        Do-Ctl wait 25; Note ("controller: " + (Block 4 122 0) + " belts " + (Block 1 122 0) + (Block 6 121 0))
        Do-Ctl command ($drop -f 1.5, 123.2, 0.5, "minecraft:iron_ore", 3)
        # Chest -> chute -> wheels -> depot.
        Wheels 0 122 10
        Do-Ctl setblock 1 121 10 create:depot
        Do-Ctl setblock 1 123 10 "create:chute"
        Do-Ctl setblock 1 124 10 "minecraft:chest"
        Do-Ctl command 'item replace block 1 124 10 container.0 with minecraft:gold_ore 2'
        Stand 6.5 124 5.0; Do-Ctl look-at 4.0 121.5 0.5; Start-Sleep -Milliseconds 300
        foreach ($n in 1..6) { Shot "01_belt_$n"; Do-Ctl wait 80 }
        Stand 1.5 122 14.5; Do-Ctl look-at 1.5 121.6 10.5; Start-Sleep -Milliseconds 300; Shot "02_depot"
        Note ("lying about: " + (Ctl entities).Trim())
        Do-Ctl look-at 1.5 121.8 10.5; Stand 1.5 121 13.0; Do-Ctl look-at 1.5 121.82 10.5; Start-Sleep -Milliseconds 300
        Do-Ctl mouse right click; Do-Ctl wait 5
        Note ("taken from the depot: " + (Ctl inventory).Trim())
    }

    if ($Part -eq "mobs") {
        Wheels 0 122 0
        Do-Ctl fill 1 121 1 1 123 1 minecraft:glass; Do-Ctl fill 1 121 -1 1 123 -1 minecraft:glass
        Do-Ctl fill 0 123 0 0 123 0 minecraft:glass; Do-Ctl fill 2 123 0 2 123 0 minecraft:glass
        Stand 4.5 124 4.5; Do-Ctl look-at 1.5 122.8 0.5; Start-Sleep -Milliseconds 300
        Do-Ctl command "summon minecraft:pig 1.5 123.0 0.5"
        foreach ($n in 1..5) { Shot "01_pig_$n"; Do-Ctl wait 9 }
        Do-Ctl wait 25; Note ("after the pig: " + (Ctl entities).Trim()); Shot "02_after"
        Do-Ctl command "kill @e[type=item]"
        Do-Ctl command "gamemode survival"; Do-Ctl tp 1.5 123.0 0.5
        foreach ($n in 1..4) { Shot "03_player_$n"; Note ("player: " + ((Ctl state) -replace '^.*"health":([0-9.]+).*"position":(\[[^\]]*\]).*$', '$1 $2')); Do-Ctl wait 8 }
        Do-Ctl wait 60; Shot "04_dead"
        Note ("said: " + (Ctl messages).Trim())
    }

    if ($Part -eq "mill") {
        Do-Ctl setblock 0 121 6 "create:millstone"; Do-Ctl setblock 0 120 6 "create:creative_motor[facing=up]"
        Do-Ctl wait 10
        Do-Ctl command ($drop -f 0.5, 122.6, 6.5, "minecraft:wheat", 2)
        Do-Ctl command ($drop -f 0.3, 123.4, 6.5, "minecraft:dirt", 1)
        Stand 0.5 122 9.5; Do-Ctl look-at 0.5 121.6 6.5
        foreach ($n in 1..3) { Shot "01_mill_$n"; Do-Ctl wait 15 }
        Note ("on the millstone: " + (Ctl entities).Trim())
        Do-Ctl wait 330
        Do-Ctl mouse right click; Do-Ctl wait 5; Shot "02_taken"
        Note ("milled: " + ((Ctl inventory) -replace '^.*"counts":(\{[^}]*\}).*$', '$1'))
        Do-Ctl command ($drop -f 0.5, 122.6, 6.5, "minecraft:bone", 5); Do-Ctl wait 30
        Do-Ctl setblock 0 121 6 minecraft:air; Do-Ctl wait 5
        Note ("millstone broken: " + (Ctl entities).Trim())
        # By hand: a wheel goes on the ground and on another one's shaft, not on its rim.
        Do-Ctl give create:crushing_wheel 8; Do-Ctl select create:crushing_wheel
        Stand 12.5 121 9.5
        foreach ($c in @(12, 119, "up", 120), @(12, 120, "south", 120), @(12, 120, "up", 121)) {
            Do-Ctl look-at block 12 $c[1] 6 $c[2]; Start-Sleep -Milliseconds 300
            Do-Ctl mouse right click; Do-Ctl wait 5
            $z = if ($c[2] -eq "south") { 7 } else { 6 }
            Note ("wheel on $($c[2]) of 12 $($c[1]) 6: " + (Block 12 $c[3] $z))
        }
        Shot "02b_placed"; Do-Ctl select 9
        # Upright wheels above a belt take from it if they push the way it moves.
        Do-Ctl give create:belt_connector 16
        Belt @(0, 122) @(8, 122)
        foreach ($z in -1, 1) { Do-Ctl setblock 4 123 $z "create:crushing_wheel[axis=y]" }
        Do-Ctl setblock 4 124 -1 "create:creative_motor[facing=down]"
        Do-Ctl setblock 4 122 1 "create:creative_motor[facing=up]"
        Do-Ctl setblock 0 122 1 "create:creative_motor[facing=north]"
        Do-Ctl wait 25; Note ("upright controller: " + (Block 4 123 0))
        if ((Block 4 123 0) -match "facing=west") {
            Do-Ctl setblock 4 124 -1 minecraft:air; Do-Ctl setblock 4 122 1 minecraft:air
            Do-Ctl setblock 4 124 1 "create:creative_motor[facing=down]"
            Do-Ctl setblock 4 122 -1 "create:creative_motor[facing=up]"
            Do-Ctl wait 25; Note ("upright controller turned: " + (Block 4 123 0))
        }
        Do-Ctl command ($drop -f 1.5, 123.2, 0.5, "minecraft:iron_ore", 3)
        Stand 6.5 125 4.5; Do-Ctl look-at 4.5 122.9 0.5; Start-Sleep -Milliseconds 300
        foreach ($n in 1..6) { Shot "03_upright_$n"; Do-Ctl wait 80 }
        Note ("upright made: " + (Ctl entities).Trim())
    }
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
