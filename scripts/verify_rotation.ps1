# Drives the real game through the Rotational Speed Controller, the Hand Crank and riding a belt, and
# saves screenshots plus a log. Nothing outside a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_rotation.ps1 -Build native-c666da0-...
#   ... -Tag before   # keep the shots of another build in a folder of their own
# The three parts run side by side, each in its own game, world and folder.
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "controller", "crank", "ride")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "rotation-verify\$Tag"
$parts = "controller", "crank", "ride"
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
$world = "RotationVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Rotation verification $(Get-Date -Format s), $Build" | Set-Content $log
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
function Shot($name) { Do-Ctl screenshot (Join-Path $out "$name.png"); Note "shot $name" }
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

    if ($Part -eq "controller") {
        # Motor (16 RPM), speedometer on the input, controller, large cog above it, speedometer on the output.
        Do-Ctl setblock 0 121 0 "create:creative_motor[facing=east]"
        Do-Ctl setblock 1 121 0 "create:speedometer[facing=up,axis_along_first=true]"
        Do-Ctl setblock 2 121 0 "create:rotation_speed_controller[axis=x]"
        Do-Ctl setblock 2 122 0 "create:large_cogwheel[axis=z]"
        Do-Ctl setblock 2 122 1 "create:speedometer[facing=up,axis_along_first=false]"
        Start-Sleep -Milliseconds 1500
        Stand 1.5 121 3.0
        Do-Ctl look-at block 1 121 0; Start-Sleep -Milliseconds 700; Shot "01_input_at_16"
        Do-Ctl look-at block 2 122 1; Start-Sleep -Milliseconds 700; Shot "02_output_at_16"
        # The Value Box is on the sides along Z: hold, drag to 64, release.
        Do-Ctl look-at block 2 121 0 south; Start-Sleep -Milliseconds 500; Shot "03_value_box"
        Do-Ctl mouse right down; Start-Sleep -Milliseconds 700; Shot "04_board"
        Note ("board: " + (Ctl screen).Trim())
        Do-Ctl drag-at right 280 185 330 185 363 185; Start-Sleep -Milliseconds 300
        Do-Ctl mouse right up; Start-Sleep -Milliseconds 2500
        Shot "05_controller_set"
        Do-Ctl look-at block 1 121 0; Start-Sleep -Milliseconds 700; Shot "06_input_after"
        Do-Ctl look-at block 2 122 1; Start-Sleep -Milliseconds 700; Shot "07_output_after"
        Do-Ctl look-at block 0 121 0; Start-Sleep -Milliseconds 700; Shot "08_motor_after"
    }

    if ($Part -eq "crank") {
        # One crank on every face of a block, seen from two sides.
        Do-Ctl setblock 3 123 2 minecraft:stone
        foreach ($c in @(4, 123, 2, "east"), @(2, 123, 2, "west"), @(3, 124, 2, "up"), @(3, 122, 2, "down"), @(3, 123, 3, "south"), @(3, 123, 1, "north")) {
            Do-Ctl setblock $c[0] $c[1] $c[2] "create:hand_crank[facing=$($c[3])]"
        }
        Start-Sleep -Milliseconds 700
        Stand 5.6 123 5.2; Do-Ctl look-at 3.5 123.5 2.5; Start-Sleep -Milliseconds 400; Shot "01_south_east_up"
        Stand 0.8 121 -0.6; Do-Ctl look-at 3.5 123.4 2.5; Start-Sleep -Milliseconds 400; Shot "02_north_west_down"

        # A crank on top of a shaft: one click, then a held button. The speedometer shows the sign and the stop.
        Do-Ctl setblock 9 121 2 "create:shaft[axis=y]"
        Do-Ctl setblock 9 122 2 "create:hand_crank[facing=up]"
        Stand 10.6 121 4.2
        Do-Ctl look-at block 9 122 2; Start-Sleep -Milliseconds 400; Shot "03_on_shaft_rest"
        Do-Ctl mouse right click; Do-Ctl wait 5; Shot "04_on_shaft_5_ticks"
        Do-Ctl wait 7; Shot "05_on_shaft_12_ticks"
        Do-Ctl wait 25; Shot "06_on_shaft_stopped"
        # Goggles show 256su while the crank turns and 0su when it stands still.
        foreach ($f in "west", "east") {
            Do-Ctl fill 7 120 0 13 126 4 minecraft:air
            $x = if ($f -eq "west") { 8, 9 } else { 10, 9 }
            Do-Ctl setblock 9 121 2 "create:shaft[axis=x]"
            Do-Ctl setblock $x[0] 121 2 "create:hand_crank[facing=$f]"
            Stand 9.5 121 4.6
            Do-Ctl look-at block $x[0] 121 2; Start-Sleep -Milliseconds 400
            Do-Ctl mouse right down; Do-Ctl wait 14
            foreach ($n in 1..4) { Shot "07_${f}_held_$n" }
            Do-Ctl mouse right up; Do-Ctl wait 30; Shot "08_${f}_released"
        }
        # Taking the support away drops the crank.
        Do-Ctl setblock 9 121 2 minecraft:air; Do-Ctl wait 5
        Note ("crank without support: " + (Ctl block 10 121 2).Trim())
    }

    if ($Part -eq "ride") {
        Do-Ctl setblock 0 121 2 "create:shaft[axis=z]"
        Do-Ctl setblock 14 121 2 "create:shaft[axis=z]"
        Do-Ctl give create:belt_connector 16
        foreach ($x in 0, 14) {
            Stand ($x + 0.5) 121 5.0
            Do-Ctl select create:belt_connector
            Do-Ctl look-at block $x 121 2; Start-Sleep -Milliseconds 300
            Do-Ctl mouse right click; Start-Sleep -Milliseconds 400
        }
        Do-Ctl select 9
        Do-Ctl setblock 14 121 1 "create:creative_motor[facing=south]"
        Note ("belt: " + (Ctl block 7 121 2).Trim())
        # Position against game ticks, so slow frames don't count. RPM / 480 = 0.0333 blocks a tick at 16 RPM.
        foreach ($try in 1..2) {
            Do-Ctl tp 12.5 122 2.5; Do-Ctl wait 10
            $first = $null
            foreach ($n in 0..10) {
                $s = Ctl state | ConvertFrom-Json
                if (-not $first) { $first = $s }
                $ticks = $s.ticks - $first.ticks
                $moved = $s.player.position[0] - $first.player.position[0]
                $rate = if ($ticks) { "{0:n4}" -f ($moved / $ticks) } else { "-" }
                Note ("ride $try tick {0,3} moved {1:n3} per tick {2} y {3:n3} ground {4} user input {5}" -f $ticks, $moved, $rate, $s.player.position[1], $s.player.on_ground, $s.input.counts.user)
                Do-Ctl wait 10
            }
        }
        Shot "01_ride"
    }
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
