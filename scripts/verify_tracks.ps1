# Drives the real game and checks train tracks: placing, joining with curves, paving, breaking, and a restart.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_tracks.ps1 -Build native-c666da0-...
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "curves", "laying", "hands")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "tracks-verify\$Tag"
$parts = "curves", "laying", "hands"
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
$world = "TracksVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Track verification $(Get-Date -Format s), $Build" | Set-Content $log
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
    # The checks after it still count.
    if ($reply -match "error") { Note "FAIL no picture of ${name}: $($reply.Trim())"; return }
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
    Do-Ctl fill -8 119 -8 44 119 44 minecraft:stone
    Do-Ctl fill -8 120 -8 44 130 44 minecraft:air
    Do-Ctl tp 5.5 120 5.5
    Do-Ctl command "gamemode creative"
    Do-Ctl command "gamerule minecraft:send_command_feedback false"
    Do-Ctl command "item replace entity @s armor.head with create:goggles"
    Do-Ctl select 9
    Do-Ctl options-set guiScale 2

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
    function Texts { (Ctl messages).Trim() }
    function State($what, $match, $x, $y, $z) {
        $found = Block $x $y $z
        Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, $found)
    }
    function Has($what, $test) {
        $reply = Ctl command "execute if $test"
        Note ("{0} {1}: {2}" -f $(if ($reply -match '"chat":\[\],"ok":true') { "PASS" } else { "FAIL" }), $what, $reply.Trim())
    }
    # The chat hides what is on the ground.
    function Quiet { Do-Ctl wait 230 }
    function Hasnt($what, $test) {
        $reply = Ctl command "execute if $test"
        Note ("{0} {1}: {2}" -f $(if ($reply -match "failed") { "PASS" } else { "FAIL" }), $what, $reply.Trim())
    }
    # Stands at the first place, turned to the second.
    function At($x, $y, $z, $tx, $ty, $tz) { Do-Ctl tp $x $y $z; Start-Sleep -Milliseconds 400; Do-Ctl look-at $tx $ty $tz; Do-Ctl wait 12 }
    function Use { Do-Ctl mouse right click; Do-Ctl wait 6 }
    function Track($shape, $x, $y, $z) { Do-Ctl setblock $x $y $z "create:track[shape=$shape]" }
    # The curve is as tight as it can be: finds where it starts, going on from a track.
    function Joined($what, $x, $y, $z, $dx, $dz) {
        foreach ($n in 0..14) { if ((Block $x $y $z) -match "turn=true") { break }; $x += $dx; $z += $dz }
        $script:end = @($x, $y, $z)
        State "$what turns" "turn=true" $x $y $z
        Has "$what is saved" "data block $x $y $z Connections[0].Positions[1]"
    }
    Hold "create:track" 64
    if ($Part -eq "curves") {
        Track xo 0 120 0; Track zo 12 120 12
        At -2.5 120 0.5 0.5 120.1 0.5; Use
        At 12.5 120 9.5 12.5 120.1 12.5; Shot "1-quarter-preview"
        Use; Joined "quarter from" 0 120 0 1 0; $a = $end; Joined "quarter to" 12 120 12 0 -1; $b = $end
        At 3 126 12 7 120 4; Shot "2-quarter"
        # Some of the places around can be reached and some not.
        Track xo 0 120 42
        At -2.5 120 42.5 0.5 120.1 42.5; Use
        At 7.5 120 32.5 7.5 119.9 35.5; Shot "2b-hints"
        Do-Ctl command "item replace entity @s hotbar.0 with create:track 64"
        # Too near to turn.
        Track zo 3 120 9; Track xo 0 120 7
        At -2.5 120 7.5 0.5 120.1 7.5; Use
        At 3.5 120 6.5 3.5 120.1 9.5; Shot "3-refused"; Use
        State "refused stays" "turn=false" 0 120 7
        Do-Ctl command "item replace entity @s hotbar.0 with create:track 64"
        # Survival pays for it.
        Do-Ctl command "gamemode survival"
        Track xo 0 120 20; Track xo 16 120 25
        At -2.5 120 20.5 0.5 120.1 20.5; Use
        At 13.5 120 25.5 16.5 120.1 25.5; Use; Joined "bend" 0 120 20 1 0
        Do-Ctl command "gamemode creative"
        At 6 127 30 8 120 22; Shot "4-bend"
        Do-Ctl fill 16 120 34 20 123 34 minecraft:stone; Track xo 0 120 34; Track xo 16 124 34
        At -2.5 120 34.5 0.5 120.1 34.5; Use
        Stand 13.5 124 34.5; Do-Ctl look-at 16.5 124.1 34.5; Do-Ctl wait 12; Use; Joined "rise" 0 120 34 1 0
        At 8 124 42 8 121 34; Shot "5-rise"
        Do-Ctl command "item replace entity @s weapon.offhand with create:metal_girder 64"
        Do-Ctl setblock 24 123 0 minecraft:stone; Do-Ctl setblock 38 123 14 minecraft:stone; Track xo 24 124 0; Track zo 38 124 14
        Stand 21.5 124 0.5; Do-Ctl look-at 24.5 124.1 0.5; Do-Ctl wait 12; Use
        Stand 38.5 124 11.5; Do-Ctl look-at 38.5 124.1 14.5; Do-Ctl wait 12; Use; Joined "girders" 24 124 0 1 0
        Has "girders are saved" "data block $($end[0]) 124 0 Connections[{Girder:1b}]"
        At 28 120 12 34 124 4; Shot "6-girders"; At 20 120 5 25 124 0; Shot "6b-straight-girders"
        Restart
        Joined "quarter again" 0 120 0 1 0
        At 3 126 12 7 120 4; Shot "7-again"
        Do-Ctl setblock $a[0] $a[1] $a[2] minecraft:air destroy; Do-Ctl wait 10
        State "other end is plain" "turn=false" $b[0] $b[1] $b[2]
        Has "tracks fell" "entity @e[type=item,x=2,y=119,z=-2,dx=12,dy=4,dz=14]"
        Shot "8-broken"
    }
    if ($Part -eq "laying") {
        At -2.5 120 0.5 0.5 119.9 0.5; Use; State "along x" "shape=xo" 0 120 0
        At 4.5 120 -2.5 4.5 119.9 0.5; Use; State "along z" "shape=zo" 4 120 0
        At 6.5 120 -1.5 8.5 119.9 0.5; Use; State "slanted" "shape=[pn]d" 8 120 0
        Do-Ctl setblock 13 120 0 minecraft:stone
        At 9.5 120 0.5 12.5 119.9 0.5; Use; State "climbs" "shape=a[a-z]" 12 120 0
        At 6 125 8 6 120 0; Shot "1-shapes"
        Do-Ctl command "item replace entity @s weapon.offhand with minecraft:stone_bricks 64"
        Do-Ctl fill 0 119 20 16 119 24 minecraft:air
        Do-Ctl fill 0 119 22 0 119 22 minecraft:stone; Do-Ctl setblock 14 119 22 minecraft:stone
        Track xo 0 120 22; Do-Ctl setblock 7 119 22 minecraft:stone; Track zo 7 120 22
        At -2.5 120 22.5 0.5 120.1 22.5; Use
        Stand 11.5 120 22.5; Do-Ctl look-at 14.5 119.9 22.5; Do-Ctl wait 12; Shot "2-straight-preview"; Use
        State "laid" "shape=xo" 4 120 22; State "crossing" "shape=cr_o" 7 120 22; State "last" "shape=xo" 14 120 22
        State "paved" "stone_bricks" 4 119 22; State "paved beside" "stone_bricks" 4 119 21
        At 7 126 29 7 120 22; Shot "3-paved"
        # A selection is dropped by sneaking.
        At -2.5 120 22.5 0.5 120.1 22.5; Use; Do-Ctl wait 10
        Has "selected" "items entity @s hotbar.0 create:track[minecraft:enchantment_glint_override=true]"
        Do-Ctl key shift down; Do-Ctl wait 4; Use; Do-Ctl key shift up
        Hasnt "dropped" "items entity @s hotbar.0 create:track[minecraft:enchantment_glint_override=true]"
        Shot "4-dropped"
    }
    if ($Part -eq "hands") {
        # In creative, where tracks underfoot are no matter.
        function Turn($z) {
            Do-Ctl command "gamemode creative"; Hold "create:track" 64
            Do-Ctl fill -2 120 $z 15 120 ($z + 14) minecraft:air; Do-Ctl wait 4; Do-Ctl command "kill @e[type=item]"
            Track xo 0 120 $z; Track zo 12 120 ($z + 12)
            At -2.5 120 ($z + 0.5) 0.5 120.1 ($z + 0.5); Use
            At 12.5 120 ($z + 9.5) 12.5 120.1 ($z + 12.5); Use
            State "a turn at $z" "turn=true" 4 120 $z; State "its end" "turn=true" 12 120 ($z + 8)
        }
        # In creative nothing falls.
        Turn 0
        At 4.5 120 -2 4.5 120.1 0.5; Do-Ctl mouse left click; Do-Ctl wait 10
        State "broken" "minecraft:air" 4 120 0; State "other end" "turn=false" 12 120 8
        Hasnt "nothing falls" "entity @e[type=item,nbt={Item:{id:'create:track'}},x=-2,y=118,z=-2,dx=18,dy=6,dz=18]"
        # In survival its tracks do.
        Turn 20
        Do-Ctl command "gamemode survival"
        At 4.5 120 18 4.5 120.1 20.5; Do-Ctl mouse left down; Do-Ctl wait 110; Shot "1-dug"; Do-Ctl mouse left up
        State "dug" "minecraft:air" 4 120 20; State "its other end" "turn=false" 12 120 28
        Has "tracks fall" "entity @e[type=item,nbt={Item:{id:'create:track'}},x=-2,y=118,z=18,dx=18,dy=6,dz=18]"
        # Where a track stays a track, nothing falls either.
        Do-Ctl command "kill @e[type=item]"
        Turn 20; Do-Ctl wait 6; Do-Ctl command "setblock 4 120 20 create:track[shape=xo,turn=false]"; Do-Ctl wait 6
        State "let go" "turn=false" 12 120 28
        Hasnt "nothing falls there" "entity @e[type=item,nbt={Item:{id:'create:track'}},x=-2,y=118,z=18,dx=18,dy=6,dz=18]"
        Do-Ctl command "kill @e[type=item]"
        # A wrench gives them to the player.
        Turn 20; Do-Ctl command "gamemode survival"; Hold "create:wrench" 1; Do-Ctl command "clear @s create:track"
        At 4.5 120 18 4.5 120.1 20.5; Do-Ctl key shift down; Do-Ctl wait 4; Use; Do-Ctl key shift up
        Do-Ctl wait 10; State "wrenched" "minecraft:air" 4 120 20; State "wrenched, other end" "turn=false" 12 120 28
        Has "given" "items entity @s container.* create:track"; Hasnt "none on the ground" "entity @e[type=item,nbt={Item:{id:'create:track'}},x=-2,y=118,z=18,dx=18,dy=6,dz=18]"
        Shot "1b-wrenched"
        # Too few of them.
        Do-Ctl command "clear @s"; Hold "create:track" 5
        Track xo 20 120 0; Track xo 34 120 0
        At 17.5 120 0.5 20.5 120.1 0.5; Use
        At 31.5 120 0.5 34.5 120.1 0.5; Shot "2-too-few"; Use
        State "not laid" "minecraft:air" 26 120 0
        # And of what it is paved with.
        Hold "create:track" 64; Do-Ctl command "item replace entity @s weapon.offhand with minecraft:stone_slab 5"
        Do-Ctl fill 19 119 18 36 119 24 minecraft:air; Do-Ctl setblock 20 119 21 minecraft:stone; Do-Ctl setblock 34 119 21 minecraft:stone
        Do-Ctl fill 16 119 18 18 119 24 minecraft:stone
        Track xo 20 120 21; Track xo 34 120 21
        At 17.5 120 21.5 20.5 120.1 21.5; Use
        Stand 31.5 120 21.5; Do-Ctl look-at 34.5 120.1 21.5; Do-Ctl wait 12; Shot "3-too-few-slabs"; Use
        State "not paved" "minecraft:air" 26 120 21
        Do-Ctl command "item replace entity @s weapon.offhand with minecraft:stone_slab 64"; Do-Ctl command "item replace entity @s hotbar.1 with minecraft:stone_slab 64"; Do-Ctl wait 12; Use
        State "slabs" "stone_slab" 26 119 21; State "on slabs" "create:track" 26 120 21
        Do-Ctl command "gamemode creative"
        At 27 125 29 27 120 21; Shot "4-slabs"
        # Sprinting makes the turn as wide as it goes.
        Do-Ctl command "item replace entity @s weapon.offhand with minecraft:air"; Hold "create:track" 64
        Track xo 20 120 30; Track zo 32 120 42
        At 17.5 120 30.5 20.5 120.1 30.5; Use
        At 32.5 120 39.5 32.5 120.1 42.5
        Do-Ctl key ctrl down; Do-Ctl wait 12; Shot "5-wide-preview"; Use; Do-Ctl key ctrl up
        State "wide from" "turn=true" 20 120 30; State "wide to" "turn=true" 32 120 42
        At 22 126 40 26 120 34; Shot "6-wide"
    }
    Note "done"
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
