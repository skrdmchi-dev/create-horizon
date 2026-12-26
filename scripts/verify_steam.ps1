# Drives the real game and checks Steam Engines: placing one and its shaft, the boiler, its gauges, goggles and a restart.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_steam.ps1 -Build native-c666da0-...
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "engine", "whistle", "sound")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "steam-verify\$Tag"
$parts = @("engine", "whistle", "sound")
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
$world = "SteamVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Steam verification $(Get-Date -Format s), $Build" | Set-Content $log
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
    # A covered window draws nothing: lift it over the others, without taking the focus.
    foreach ($try in 1..6) {
        if ($reply -notmatch "suspended") { break }
        Set-Window -1; $reply = Ctl screenshot (Join-Path $out "$name.png"); Set-Window -2
    }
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

Add-Type -Namespace Win32 -Name Window -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint flags);'
# Games open on top of each other, and a fully covered one draws nothing: each part gets its own place.
function Game-Window {
    Get-CimInstance Win32_Process -Filter "Name='horizon-client.exe'" | Where-Object { $_.CommandLine -like "*$run*" } |
        ForEach-Object { (Get-Process -Id $_.ProcessId).MainWindowHandle } | Where-Object { $_ -ne 0 }
}
function Place-Window {
    $n = [math]::Max(0, [array]::IndexOf($parts, $Part)) + 0
    Game-Window | ForEach-Object { [Win32.Window]::SetWindowPos($_, 0, 90 * $n, 45 * $n, 0, 0, 0x15) | Out-Null }
}
# -1 puts it above all other windows, -2 lets them cover it again.
function Set-Window([int]$place) {
    $done = Game-Window | ForEach-Object { [Win32.Window]::SetWindowPos($_, $place, 0, 0, 0, 0, 0x13) }
    Add-Content $log "window ${place}: $done"
    Start-Sleep -Milliseconds 300
}

try {
    $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
    if ($LASTEXITCODE -ne 0) { throw "The game did not launch, see $log" }
    $reply = Ctl wait-ready
    if ($LASTEXITCODE -ne 0) { throw "The world did not load, see $log" }
    Place-Window
    Do-Ctl time 6000
    Do-Ctl fill -8 119 -8 24 119 14 minecraft:stone
    Do-Ctl fill -8 120 -8 24 132 14 minecraft:air
    Do-Ctl tp 5.5 120 5.5
    Do-Ctl command "gamemode creative"
    Do-Ctl command "gamerule send_command_feedback false"
    Do-Ctl command "item replace entity @s armor.head with create:goggles"
    Do-Ctl select 9

    function Restart {
        Do-Ctl quit; foreach ($n in 1..60) { Start-Sleep -Milliseconds 500; if (-not (Get-CimInstance Win32_Process -Filter "Name='horizon-client.exe'" | Where-Object { $_.CommandLine -like "*$run*" })) { break } }
        $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
        $reply = Ctl wait-ready
        if ($LASTEXITCODE -ne 0) { throw "The world did not load again, see $log" }
        Place-Window
        Do-Ctl wait 20
    }
    function Block($x, $y, $z) { (Ctl block $x $y $z).Trim() }
    function Click($x, $y, $z) { Do-Ctl look-at $x $y $z; Start-Sleep -Milliseconds 250; Do-Ctl mouse right click; Do-Ctl wait 3 }
    function Hold($item, $n) { Do-Ctl command "item replace entity @s hotbar.0 with $item $n"; Do-Ctl select 1; Do-Ctl wait 2 }
    # A large cog on a motor, diagonally beside the arm at (x, y, z), turns it at 32 RPM: 32 ticks per movement.
    function Drive($x, $y, $z, $side = 1) {
        Do-Ctl setblock ($x + 1) ($y - 1) ($z + $side) "create:creative_motor[facing=up]"
        Do-Ctl setblock ($x + 1) $y ($z + $side) "create:large_cogwheel[axis=y]"
        Do-Ctl wait 10
    }
    function Texts { (Ctl messages).Trim() }
    # Points at each block with the arm in hand, twice for a target to deposit to, and puts the arm down.
    function Place-Arm($at, $targets, $face = "up", $from = $null) {
        Hold "create:mechanical_arm" 1
        foreach ($t in $targets) { foreach ($n in 1..$t[3]) { Click ($t[0] + 0.5) ($t[1] + 0.6) ($t[2] + 0.5) } }
        Note ("chosen: " + (Texts).Substring(0, 60)); Shot "00_chosen"
        if ($from) { Stand $from[0] $from[1] $from[2] }
        $on = if ($face -eq "up") { $at[1] - 1 } else { $at[1] + 1 }
        Do-Ctl look-at block $at[0] $on $at[2] $face; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 4
        Note ("placed: " + (Block $at[0] $at[1] $at[2])); Note ("summary: " + (Texts).Substring(0, 90))
        Do-Ctl command "clear @s"; Do-Ctl select 9
        Do-Ctl command "item replace entity @s armor.head with create:goggles"
    }
    function State($what, $match, $x, $y, $z) {
        $found = Block $x $y $z
        Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, $found)
    }
    function Has($what, $test) {
        $reply = Ctl command "execute if $test"
        Note ("{0} {1}: {2}" -f $(if ($reply -match "passed") { "PASS" } else { "FAIL" }), $what, $reply.Trim())
    }
    # The chat hides what is on the ground.
    function Quiet { Do-Ctl wait 230 }
    function Hasnt($what, $test) {
        $reply = Ctl command "execute if $test"
        Note ("{0} {1}: {2}" -f $(if ($reply -match "failed") { "PASS" } else { "FAIL" }), $what, $reply.Trim())
    }
    function Holds($what, $match, $x, $y, $z) {
        $found = (Ctl container $x $y $z).Trim() -replace ",null", ""
        Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, $found)
    }
    Do-Ctl command "gamerule minecraft:send_command_feedback true"

    if ($Part -eq "engine") {
        # A 2x2x2 boiler over four blaze burners, with an engine on top and one on the side.
        Do-Ctl fill 2 121 2 3 122 3 create:fluid_tank
        Do-Ctl fill 2 120 2 3 120 3 "create:blaze_burner[blaze=kindled]"
        Do-Ctl wait 20; Stand 3.5 121 7.5
        # By hand: the engine on the front, then a shaft on the engine.
        Hold "create:steam_engine" 2; Click 2.5 121.5 3.99; State "it is on the tank" "create:steam_engine\[face=wall,facing=south" 2 121 4
        Stand 0.5 123 5.5; Do-Ctl look-at 3.5 123.0 2.5; Start-Sleep -Milliseconds 250; Do-Ctl mouse right click; Do-Ctl wait 3
        State "and one on top" "create:steam_engine\[face=floor" 3 123 2
        Stand 5.5 121 7.5; Hold "create:shaft" 4; Do-Ctl look-at 2.7 121.5 4.6; Do-Ctl wait 5; Shot "01_ghost"
        Do-Ctl mouse right click; Do-Ctl wait 4; State "the shaft it was given" "create:powered_shaft" 2 121 6
        Do-Ctl setblock 3 125 2 "create:shaft[axis=x]"; Do-Ctl wait 5; State "a plain shaft becomes one" "create:powered_shaft\[axis=x" 3 125 2
        Do-Ctl select 9; Do-Ctl command "clear @s"; Do-Ctl command "item replace entity @s armor.head with create:goggles"
        Stand 6.5 121 7.5; Do-Ctl look-at 3.98 121.7 3.6; Do-Ctl wait 15; Quiet; Shot "02_no_water"
        # Coal for the two burners in front: one level of heat each.
        Stand 4.5 120 5.5; Hold "minecraft:coal" 8; foreach ($x in 2.5, 3.5) { Click $x 120.4 3.95 }
        State "one burns" "blaze=kindled" 2 120 3; State "the other too" "blaze=kindled" 3 120 3; Stand 6.5 121 7.5
        # A bucket now and then instead of a pump.
        Hold "minecraft:water_bucket" 1
        foreach ($n in 1..14) { Do-Ctl look-at 3.98 121.5 3.5; Do-Ctl mouse right click; Do-Ctl wait 6 }
        Shot "03_goggles"
        Do-Ctl select 9
        foreach ($n in 1..6) { Do-Ctl wait 3; Shot "04_turns_$n" }
        Do-Ctl look-at 2.7 121.5 4.6; Do-Ctl wait 6; Shot "05_engine_goggles"
        Stand 8.5 124 8.5; Do-Ctl look-at 3 123 3; Do-Ctl wait 3; Shot "06_above"
        # Without its engine it is a plain shaft again.
        Do-Ctl setblock 3 123 2 minecraft:air; Do-Ctl wait 8; State "a plain shaft again" "create:shaft\[axis=x" 3 125 2
        Restart; State "the engine is still there" "create:steam_engine\[face=wall" 2 121 4; State "and its shaft" "create:powered_shaft" 2 121 6
        Stand 6.5 121 7.5; Do-Ctl look-at 3.98 121.7 3.6; Do-Ctl wait 20; Shot "07_after_restart"; Do-Ctl wait 60; Shot "08_later"
        # Fed as players do: a pump draws from a water source.
        Do-Ctl fill -2 120 1 0 121 3 minecraft:stone; Do-Ctl setblock -1 121 2 minecraft:water; Do-Ctl setblock 1 121 2 "create:mechanical_pump[facing=east]"
        Do-Ctl setblock 0 121 2 "create:fluid_pipe[east=true,west=true,north=false,south=false,up=false,down=false]"
        Do-Ctl setblock 1 122 2 "create:cogwheel[axis=x]"; Do-Ctl setblock 0 122 2 "create:creative_motor[facing=east]"
        Do-Ctl wait 160; Shot "09_pump"; Do-Ctl wait 7; Shot "10_pump"; State "the pump" "facing=east" 1 121 2
    }

    if ($Part -eq "whistle") {
        # Whistles need heat, no water. One by hand on the side, one on top, and one of each size on a second tank.
        Do-Ctl fill 2 121 2 3 122 3 create:fluid_tank; Do-Ctl fill 2 120 2 3 120 3 minecraft:magma_block
        Do-Ctl fill 8 120 3 12 120 3 minecraft:magma_block; Do-Ctl fill 8 121 3 12 121 3 create:fluid_tank
        Do-Ctl wait 20; Stand 3.5 121 6.5
        Hold "create:steam_whistle" 3; Click 2.5 121.5 3.99; State "it is on the side" "steam_whistle\[facing=north,powered=false,size=medium,wall=true" 2 121 4
        Stand 0.5 123 5.5; Do-Ctl look-at 3.5 123.0 2.5; Start-Sleep -Milliseconds 250; Do-Ctl mouse right click; Do-Ctl wait 3
        State "one on top" "steam_whistle\[.*size=medium,wall=false" 3 123 2
        foreach ($n in 1..3) { Click 3.5 123.5 2.5 }
        State "three more make it longer" "shape=double_connected,size=medium" 3 124 2; State "by one and a half" "shape=single,size=medium" 3 125 2
        Hold "create:wrench" 1; Click 3.5 123.5 2.5; State "the wrench makes it large" "size=large" 3 123 2; State "all of it" "size=large" 3 125 2
        Do-Ctl select 9; Do-Ctl command "clear @s"; Do-Ctl command "item replace entity @s armor.head with create:goggles"
        $n = 8; foreach ($size in "small", "medium", "large") { Do-Ctl setblock $n 122 3 "create:steam_whistle[facing=north,powered=false,size=$size,wall=false]"; $n += 2 }
        Stand 6.5 121 7.5; Do-Ctl look-at 3.5 123.5 2.5; Do-Ctl wait 15; Quiet; Shot "01_quiet"
        Do-Ctl setblock 3 123 1 minecraft:redstone_block; Do-Ctl setblock 1 121 4 minecraft:redstone_block
        foreach ($x in 9, 11) { Do-Ctl setblock $x 122 3 minecraft:redstone_block }
        Do-Ctl wait 3; State "redstone reaches it" "powered=true" 3 123 2
        foreach ($n in 1..5) { Do-Ctl wait 3; Shot "02_blows_$n" }
        Stand 10.5 121 7.5; Do-Ctl look-at 10.5 122.3 3.5; foreach ($n in 1..3) { Do-Ctl wait 3; Shot "03_sizes_$n" }
        Stand 5.5 122 5.0; Do-Ctl look-at 3.5 123.5 2.5; Do-Ctl wait 10; Shot "04_goggles"; Stand 6.5 121 7.5
        Do-Ctl look-at 3.98 121.7 3.6; Do-Ctl wait 10; Shot "05_boiler"
        Do-Ctl setblock 3 123 1 minecraft:air; Do-Ctl wait 10; State "and off again" "powered=false" 3 123 2; Shot "06_off"
        Restart; State "it is still there" "size=large" 3 123 2; Stand 6.5 121 7.5; Do-Ctl look-at 3.5 123.5 2.5; Do-Ctl wait 40; Shot "07_after_restart"
        # What it sits on goes, and so does it, with its extensions.
        Do-Ctl setblock 3 125 2 minecraft:air; Do-Ctl wait 3; State "shorter" "shape=double,size=large" 3 124 2
        Do-Ctl setblock 3 122 2 minecraft:air; Do-Ctl wait 5; State "gone with its tank" "minecraft:air" 3 123 2; State "and the extension" "minecraft:air" 3 124 2
        Do-Ctl setblock 3 121 4 "create:steam_engine[face=wall,facing=south]"; Do-Ctl wait 3; State "an engine" "steam_engine" 3 121 4
        Do-Ctl setblock 3 121 3 minecraft:air; Do-Ctl wait 5; State "goes with its tank too" "minecraft:air" 3 121 4; Shot "08_gone"
    }

    if ($Part -eq "sound") {
        # Muted in the Windows mixer, which the game's own recording does not notice. Only then is it turned up.
        function Mixer { $id = (Get-CimInstance Win32_Process -Filter "Name='horizon-client.exe'" | Where-Object { $_.CommandLine -like "*$run*" }).ProcessId
            powershell -ExecutionPolicy Bypass -File "$PSScriptRoot\mute_game.ps1" -Id $id @args }
        $muted = Mixer; Note "mixer: $muted"
        if ($muted -notmatch "^muted [1-9]") { throw "The game could not be muted, so its sound stays off" }
        foreach ($group in "music", "ambient", "weather") { Do-Ctl options-set "soundCategory_$group" 0 }
        Do-Ctl options-set soundCategory_master 1
        Get-ChildItem $out -Filter *.wav | Remove-Item
        function Record($name, [scriptblock]$what) { Do-Ctl audio record start (Join-Path $out "$name.wav"); & $what; Note ("recorded ${name}: " + (Ctl audio record stop).Trim()) }
        Do-Ctl fill 2 121 2 3 122 3 create:fluid_tank; Do-Ctl fill 2 120 2 3 120 3 minecraft:magma_block
        Do-Ctl wait 20; Stand 5.5 121 5.5
        $x = "create:steam_whistle_extension"
        # Size, extensions, and by how many semitones they lower it.
        foreach ($t in @("small", @(), 0), @("medium", @(), 0), @("large", @(), 0), @("medium", @("single"), 1), @("medium", @("double_connected", "single"), 3)) {
            Do-Ctl setblock 3 123 2 "create:steam_whistle[facing=north,powered=false,size=$($t[0]),wall=false]"
            $y = 124; foreach ($shape in $t[1]) { Do-Ctl setblock 3 $y 2 "$x[shape=$shape,size=$($t[0])]"; $y++ }
            Do-Ctl wait 10
            # Longer than the 3 seconds after which it starts over.
            Record "whistle_$($t[0])_$($t[2])" { Do-Ctl wait 10; Do-Ctl setblock 4 123 2 minecraft:redstone_block; Do-Ctl wait 80; Do-Ctl setblock 4 123 2 minecraft:air; Do-Ctl wait 25 }
            Do-Ctl setblock 3 123 2 minecraft:air; Do-Ctl wait 10
        }
        Do-Ctl setblock 2 121 4 "create:steam_engine[face=wall,facing=south]"; Do-Ctl setblock 2 121 6 "create:shaft[axis=x]"; Do-Ctl wait 10
        Hold "minecraft:water_bucket" 1; Stand 6.5 121 5.5
        foreach ($n in 1..12) { Do-Ctl look-at 3.98 121.5 3.5; Do-Ctl mouse right click; Do-Ctl wait 6 }
        Record "engine" { Do-Ctl wait 200 }; Shot "01_engine"
        Do-Ctl options-set soundCategory_master 0; Do-Ctl wait 5; Note "mixer: $(Mixer -Undo)"
    }
}
catch { Note "FAILED: $_" }
finally {
    if ($Part -eq "sound") { Do-Ctl options-set soundCategory_master 0; if ($muted) { Note "mixer: $(Mixer -Undo)" } }
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
