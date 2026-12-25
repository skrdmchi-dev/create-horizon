# Drives the real game and checks the Packager and packages: packing with an address, unpacking, belts, funnels,
# the arm, throwing, placing, opening and breaking packages, and a restart. The parts run side by side, each in its own game, world and folder.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_packager.ps1 -Build native-c666da0-...
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "pack", "line", "loose")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "packager-verify\$Tag"
$parts = "pack", "line", "loose"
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
$world = "PackagerVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Packager verification $(Get-Date -Format s), $Build" | Set-Content $log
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
    Do-Ctl command "gamerule minecraft:send_command_feedback false"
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

    if ($Part -eq "pack") {
        # A chest, a sign with an address and a button: one package out, into the hand, and into another Packager.
        Do-Ctl setblock 2 120 2 "minecraft:barrel[facing=up]"
        foreach ($n in 0..3) { Do-Ctl command "item replace block 2 120 2 container.$n with $(("minecraft:wheat 40", "minecraft:wheat 40", "minecraft:diamond_sword[damage=5] 1", "minecraft:oak_log 7")[$n])" }
        Do-Ctl command 'setblock 2 122 2 minecraft:oak_sign{front_text:{messages:[{text:Main},{text:Base},{text:_},{text:_}]}}'
        Hold "create:packager" 2; Stand 5.5 121 2.5; Do-Ctl look-at block 2 120 2 up; Start-Sleep -Milliseconds 300
        # Clicked from above it points up, away from the barrel. Sneaking keeps the barrel shut.
        Do-Ctl key shift down; Do-Ctl wait 6; Do-Ctl look-at block 2 120 2 up; Do-Ctl wait 4; Do-Ctl mouse right click; Do-Ctl wait 4; Do-Ctl key shift up; Do-Ctl wait 2; State "it faces away from the barrel" "packager\[facing=up" 2 121 2
        Do-Ctl select 9; Stand 3.2 121 5.4; Do-Ctl look-at 2.5 121.6 2.5; Do-Ctl wait 5; Shot "01_placed"
        Quiet; Do-Ctl setblock 1 121 2 "minecraft:redstone_block"
        foreach ($n in 1..7) { Do-Ctl wait 2; Shot ("02_pack_{0:d2}" -f $n) }
        Do-Ctl wait 30; State "it is powered" "powered=true" 2 121 2; Holds "the barrel is empty" '^(?!.*(wheat|sword|log))' 2 120 2
        Do-Ctl setblock 1 121 2 "minecraft:air"; Do-Ctl wait 25
        Do-Ctl command "clear @s"; Do-Ctl select 1; Click 2.5 121.5 2.95; Do-Ctl wait 5
        Has "the package is in the hand" "items entity @s container.* #create:packages"; Note (Ctl command "data get entity @s Inventory")
        Note ("inventory: " + (Ctl command "data get entity @s Inventory")); Shot "03_in_hand"
        Do-Ctl open-inventory; Do-Ctl wait 10; Note ("screen: " + (Ctl screen)); Do-Ctl scroll-at 133 174 -1; Do-Ctl wait 5; Shot "04_tooltip"; Do-Ctl key esc tap; Do-Ctl wait 5
        # Back in: the barrel gets the same items.
        Quiet; Do-Ctl select 1; Do-Ctl look-at 2.5 121.5 2.95; Start-Sleep -Milliseconds 250; Do-Ctl mouse right click
        foreach ($n in 1..6) { Do-Ctl wait 2; Shot ("05_unpack_{0:d2}" -f $n) }
        Do-Ctl wait 25; Holds "everything is back" "wheat.*(diamond_sword|oak_log)" 2 120 2
        Has "the sword kept its damage" 'items block 2 120 2 container.* minecraft:diamond_sword[damage=5]'
        Hasnt "the package is used up" "items entity @s container.* #create:packages"
        Restart
        Do-Ctl setblock 1 121 2 "minecraft:redstone_block"; Do-Ctl wait 30; Restart
        Stand 3.2 121 5.4; Do-Ctl look-at 2.5 121.6 2.5; Do-Ctl wait 10; Shot "06_after_restart"
        Do-Ctl command "setblock 2 121 2 air destroy"; Do-Ctl wait 10; Shot "07_broken"
        Has "breaking it leaves the package" "entity @e[type=create:package]"
    }
    if ($Part -eq "line") {
        # Chest to chest: packed, over a belt, through a funnel, and unpacked, with an arm and a chute on the way.
        Hold "create:belt_connector" 1
        Do-Ctl setblock 1 120 2 "create:shaft[axis=z]"; Do-Ctl setblock 6 120 2 "create:shaft[axis=z]"; Do-Ctl setblock 1 120 3 "create:creative_motor[facing=north]"
        Stand 3.5 121 4.5; Click 1.5 120.5 2.6; Click 6.5 120.5 2.6; Do-Ctl wait 10
        Do-Ctl setblock -1 121 2 "minecraft:barrel[facing=up]"; Do-Ctl setblock 0 121 2 "create:packager[facing=east,linked=false,powered=false]"
        Do-Ctl setblock 1 121 2 "create:andesite_belt_funnel[facing=east,shape=retracted,powered=false]"
        Do-Ctl setblock 6 121 2 "create:andesite_belt_funnel[facing=west,shape=retracted,powered=false]"
        Do-Ctl setblock 7 121 2 "create:packager[facing=west,linked=false,powered=false]"; Do-Ctl setblock 8 121 2 "minecraft:barrel[facing=up]"
        foreach ($n in 0..9) { Do-Ctl command "item replace block -1 121 2 container.$n with minecraft:cobblestone 64" }
        Do-Ctl select 9; Stand 3.5 123 7.0; Do-Ctl look-at 3.5 120.8 2.5
        Quiet; Do-Ctl setblock -1 122 2 minecraft:redstone_block; Do-Ctl setblock 0 122 2 minecraft:redstone_block
        foreach ($n in 1..14) { Do-Ctl wait 8; Shot ("01_run_{0:d2}" -f $n) }
        Do-Ctl wait 160; Holds "the cobblestone arrived" "cobblestone" 8 121 2; Holds "nothing is left" '^(?!.*cobble)' -1 121 2
        # An arm takes a package from one Packager and gives it to the other; a chute carries one down.
        Do-Ctl setblock 0 120 7 "minecraft:barrel[facing=up]"; Do-Ctl setblock 0 121 7 "create:packager[facing=up,linked=false,powered=false]"
        Do-Ctl setblock 4 120 7 "minecraft:barrel[facing=up]"; Do-Ctl setblock 4 121 7 "create:packager[facing=up,linked=false,powered=false]"
        Do-Ctl command "item replace block 0 120 7 container.0 with minecraft:apple 9"
        Stand 2.5 122 9.8; Place-Arm @(2, 120, 7) @(@(0, 121, 7, 1), @(4, 121, 7, 2)); Drive 2 120 7 -1
        Do-Ctl setblock 0 121 6 minecraft:redstone_block; Stand 2.5 123 11.5; Do-Ctl look-at 2.5 121.0 7.0
        foreach ($n in 1..12) { Do-Ctl wait 8; Shot ("02_arm_{0:d2}" -f $n) }
        Do-Ctl wait 60; Holds "the arm delivered the apples" "apple" 4 120 7
    }
    if ($Part -eq "loose") {
        # Packages as things: placed, thrown, picked up, broken, opened, and onto a Depot, a chute and a belt.
        $box = 'create:cardboard_package_12x12[create:package_contents=[{slot:0,item:{id:apple,count:3}},{slot:1,item:{id:diamond,count:2}}]]'
        Hold $box 1; Stand 2.5 120 5.5; Do-Ctl look-at block 2 119 2 up; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 5
        Has "it stands on the ground" "entity @e[type=create:package]"; Hasnt "and left the hand" "items entity @s hotbar.0 *"
        foreach ($i in "cardboard_package_10x12", "cardboard_package_10x8", "cardboard_package_12x10", "rare_creeper_package") {
            $n = [array]::IndexOf(@("cardboard_package_10x12", "cardboard_package_10x8", "cardboard_package_12x10", "rare_creeper_package"), $i)
            Hold "create:$i" 1; Do-Ctl look-at block (0 + $n * 1 + [int]($n -gt 1)) 119 3 up; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 3
        }
        Do-Ctl select 9; Do-Ctl look-at 2.5 120.3 2.8; Do-Ctl wait 5; Quiet; Shot "01_placed"
        Do-Ctl select 1; Do-Ctl command "clear @s"; Click 2.5 120.4 2.5; Do-Ctl wait 5; Has "an empty hand picks it up" "items entity @s container.* create:cardboard_package_12x12"
        # Thrown like a drawn bow.
        Stand 12.5 120 10.5; Do-Ctl look-at 12.5 122.5 -6; Start-Sleep -Milliseconds 300
        Do-Ctl mouse right down; Do-Ctl wait 14; Shot "02_drawn"; Do-Ctl mouse right up
        foreach ($n in 1..6) { Do-Ctl wait 3; Shot "03_flight_$n" }
        Do-Ctl wait 30; Note ("packages: " + (Ctl command "execute as @e[type=create:package] run data get entity @s Pos"))
        Has "it flew" "entity @e[type=create:package,distance=7..,x=12,y=120,z=10,dz=-30]"
        # A hit pops it.
        Do-Ctl command "kill @e[type=item]"; Hold $box 1; Stand 18.5 120 5.5; Do-Ctl look-at block 18 119 2 up; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 5; Quiet; Shot "04_whole"
        Do-Ctl look-at 18.5 120.4 2.5; Start-Sleep -Milliseconds 250; Do-Ctl mouse left click; Do-Ctl wait 3; Shot "04_popped"
        Has "the apples fell out" "entity @e[type=item,nbt={Item:{id:'minecraft:apple'}}]"; Hasnt "it is gone" "entity @e[type=create:package,x=18,y=119,z=2,dx=1,dy=2,dz=1]"
        # Sneaking opens it.
        Do-Ctl command "kill @e[type=item]"; Do-Ctl command "clear @s"; Hold $box 1; Do-Ctl look-at 2.5 121 -9; Do-Ctl key shift down; Do-Ctl wait 5; Do-Ctl mouse right click; Do-Ctl wait 2; Shot "05_opened"; Do-Ctl key shift up; Do-Ctl wait 3
        Has "the diamonds are in the inventory" "items entity @s container.* minecraft:diamond[count=2]"
        # From above onto a Depot, into a chute and onto a belt; a Saw cuts one open.
        Do-Ctl command "clear @s"; Do-Ctl setblock 6 120 2 create:depot; Do-Ctl setblock 8 120 2 minecraft:chest; Do-Ctl setblock 8 121 2 create:chute
        Do-Ctl setblock 10 120 1 "create:creative_motor[facing=south]"; Do-Ctl setblock 10 120 2 "create:mechanical_saw[facing=up,axis_along_first=false]"
        Stand 8.5 122 5.2; foreach ($t in @(6, 120, 2), @(8, 121, 2), @(10, 120, 2)) { Hold $box 1; Do-Ctl command "summon minecraft:item $($t[0]).5 $($t[1] + 1).4 $($t[2]).5 {Item:{id:'create:cardboard_package_10x8',count:1,components:{'create:package_contents':[{slot:0,item:{id:apple,count:3}}]}}}" }
        Do-Ctl command "gamerule send_command_feedback false"; Do-Ctl select 9; Do-Ctl look-at 8.5 120.8 2.0
        foreach ($n in 1..8) { Do-Ctl wait 5; Shot "06_machines_$n" }
        Quiet; Shot "07_done"; Do-Ctl command "gamerule send_command_feedback true"; Holds "one went down the chute" "cardboard_package_10x8" 8 120 2
        Has "the saw cut one open" "entity @e[type=item,nbt={Item:{id:'minecraft:apple'}}]"
        Restart; Do-Ctl command "gamerule send_command_feedback true"; Stand 2.5 120 7.5; Do-Ctl look-at 2.5 120.3 2.8; Quiet; Shot "08_after_restart"; Has "they are still there" "entity @e[type=create:package,x=0,y=119,z=2,dx=5,dy=3,dz=3]"
    }
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
