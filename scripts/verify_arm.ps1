# Drives the real game and checks the Mechanical Arm: choosing its targets, moving items between machines,
# the blocks it treats specially, its settings, and a restart. The parts run side by side, each in its own game, world and folder.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_arm.ps1 -Build native-c666da0-...
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "craft", "burner", "blocks", "modes", "belt", "mills", "survival")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "arm-verify\$Tag"
$parts = "craft", "burner", "blocks", "modes", "belt", "mills", "survival"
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
$world = "ArmVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Mechanical Arm verification $(Get-Date -Format s), $Build" | Set-Content $log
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
        Do-Ctl quit; Start-Sleep -Seconds 3
        $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
        $reply = Ctl wait-ready
        if ($LASTEXITCODE -ne 0) { throw "The world did not load again, see $log" }
        Place-Window
        Do-Ctl wait 20
    }
    function Block($x, $y, $z) { (Ctl block $x $y $z).Trim() }
    function Click($x, $y, $z) { Do-Ctl look-at $x $y $z; Start-Sleep -Milliseconds 250; Do-Ctl mouse right click; Do-Ctl wait 3 }
    function Hold($item, $n) { Do-Ctl command "item replace entity @s hotbar.0 with $item $n"; Do-Ctl select 1; Do-Ctl wait 2 }
    function Crafter($x, $y, $to, $z = 0) { Do-Ctl setblock $x $y $z "create:mechanical_crafter[facing=south,pointing=$to]" }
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
    function Holds($what, $match, $x, $y, $z) {
        $found = (Ctl container $x $y $z).Trim() -replace ",null", ""
        Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, $found)
    }
    Do-Ctl command "gamerule minecraft:send_command_feedback true"

    if ($Part -eq "craft") {
        # Wheat from a Depot into three crafters, and the bread from there into a chest.
        Do-Ctl setblock 0 120 2 create:depot
        foreach ($x in 2..4) { Crafter $x 121 "right" }
        Do-Ctl setblock 5 121 0 minecraft:chest
        Do-Ctl setblock 1 121 0 "create:cogwheel[axis=z]"; Do-Ctl setblock 1 121 -1 "create:creative_motor[facing=south]"
        Hold "minecraft:wheat" 3; Stand 0.5 121 4.5; Click 0.5 120.8 2.5
        Stand 2.5 122 4.2
        Place-Arm @(2, 120, 2) @(@(0, 120, 2, 1), @(2, 121, 0, 2), @(3, 121, 0, 2), @(4, 121, 0, 2))
        Shot "01_placed"
        Stand 5.0 123 5.0; Do-Ctl look-at 2.0 120.8 1.5; Drive 2 120 2
        foreach ($n in 1..12) { Do-Ctl wait 4; Shot ("02_move_{0:d2}" -f $n) }
        foreach ($n in 1..20) { Do-Ctl wait 60; if ((Ctl container 5 121 0) -match "bread") { break } }; Holds "bread out of the crafters" "minecraft:bread" 5 121 0; Shot "03_done"
    }
    if ($Part -eq "burner") {
        # Coal into a Blaze Burner, and an arm under a ceiling between two Depots.
        Do-Ctl setblock 0 120 2 create:depot; Do-Ctl setblock 4 120 2 "create:blaze_burner[blaze=smouldering,facing=south]"
        Hold "minecraft:coal" 5; Stand 0.5 121 4.5; Click 0.5 120.8 2.5
        Stand 2.5 122 5.5
        Place-Arm @(2, 120, 2) @(@(0, 120, 2, 1), @(4, 120, 2, 1))
        Drive 2 120 2
        Do-Ctl wait 110; State "the burner burns" "blaze=(kindled|fading)" 4 120 2; Shot "01_fed"
        Stand 1.5 121 4.5
        Hold "create:goggles" 1; Click 2.2 120.5 3.0; Do-Ctl select 9; Do-Ctl wait 10; Shot "03_goggles"
        # Upside down.
        Do-Ctl setblock 10 123 2 minecraft:stone
        Do-Ctl setblock 8 121 2 create:depot; Do-Ctl setblock 12 121 2 create:depot
        Hold "create:brass_casing" 8; Stand 8.5 122 4.5; Click 8.5 121.8 2.5
        Stand 10.5 120 5.0
        Place-Arm @(10, 122, 2) @(@(8, 121, 2, 1), @(12, 121, 2, 2)) "down"
        State "hangs from the ceiling" "ceiling=true" 10 122 2
        Stand 8.0 121 5.5; Do-Ctl look-at 10.0 121.8 2.5; Drive 10 122 2 -1
        foreach ($n in 1..9) { Do-Ctl wait 7; Shot ("04_ceiling_{0:d2}" -f $n) }
        # What the claw holds comes back to an empty hand: stopped halfway, then going on with the rest.
        Do-Ctl setblock 11 121 1 minecraft:air; Do-Ctl wait 3; Click 10.4 122.3 3.0; Do-Ctl wait 3
        Has "the claw gave its casings back" "items entity @s container.* create:brass_casing[count=8]"; Shot "05_taken"
        Do-Ctl select 1; Stand 8.5 122 4.5; Click 8.5 121.8 2.5; Do-Ctl select 5
        Do-Ctl setblock 11 121 1 "create:creative_motor[facing=up]"; Do-Ctl wait 170; Stand 12.5 122 4.5; Do-Ctl look-at 12.5 121.8 2.5; Do-Ctl wait 3; Shot "06_delivered"
    }
    if ($Part -eq "blocks") {
        # The blocks with rules of their own, each fed from a Depot by its own arm.
        $x = 0
        $all = @(
            @{ block = "minecraft:composter"; item = "minecraft:pumpkin_pie"; n = 4; match = "level=[34]" },
            @{ block = "minecraft:jukebox"; item = "minecraft:music_disc_cat"; n = 1; match = "has_record=true" },
            @{ block = "minecraft:respawn_anchor[charges=0]"; item = "minecraft:glowstone"; n = 5; match = "charges=4" },
            @{ block = "minecraft:campfire[lit=true]"; item = "minecraft:beef"; n = 3; match = "campfire" }
        )
        foreach ($c in $all) {
            Do-Ctl setblock $x 120 0 create:depot; Do-Ctl setblock $x 120 4 $c.block
            Hold $c.item $c.n; Stand ($x + 0.5) 121 -2.0; Click ($x + 0.5) 120.8 0.5
            Stand ($x + 2.5) 122 2.5
            Place-Arm @($x, 120, 2) @(@($x, 120, 0, 1), @($x, 120, 4, $(if ($c.item -match "disc|pie") { 2 } else { 1 })))
            Drive $x 120 2
            $c.x = $x; $x += 4
        }
        Do-Ctl wait 380
        Stand 7.5 124 9.0; Do-Ctl look-at 7.5 120 2.5; Do-Ctl wait 5; Shot "01_all"
        foreach ($c in $all) { State $c.item $c.match $c.x 120 4 }
        Stand 4.5 122 6.5; Do-Ctl look-at 4.5 120.6 2.5
        foreach ($n in 1..4) { Do-Ctl wait 7; Shot "02_dance_$n" }
    }
    if ($Part -eq "mills") {
        # Logs into a running Mechanical Saw, and gravel between two Crushing Wheels.
        Do-Ctl setblock 0 120 0 create:depot; Hold "minecraft:oak_log" 2; Stand 0.5 121 3.5; Click 0.5 120.8 0.5
        Do-Ctl setblock -1 120 4 "create:creative_motor[facing=east]"; Do-Ctl setblock 0 120 4 "create:mechanical_saw[facing=up,axis_along_first=true]"; Do-Ctl wait 25
        Stand 2.5 122 2.5; Place-Arm @(0, 120, 2) @(@(0, 120, 0, 1), @(0, 120, 4, 2)); Drive 0 120 2 -1
        Do-Ctl setblock 6 120 0 create:depot; Hold "minecraft:gravel" 4; Stand 6.5 121 3.5; Click 6.5 120.8 0.5
        Do-Ctl fill 5 120 4 7 120 4 minecraft:air; Do-Ctl setblock 6 119 4 create:depot
        foreach ($x in 5, 7) { Do-Ctl setblock $x 121 4 "create:crushing_wheel[axis=z]" }
        Do-Ctl setblock 5 121 5 "create:creative_motor[facing=north]"; Do-Ctl setblock 7 121 3 "create:creative_motor[facing=south]"; Do-Ctl wait 25
        Note ("between the wheels: " + (Block 6 121 4))
        Stand 7.8 122 1.5; Place-Arm @(6, 120, 2) @(@(6, 120, 0, 1), @(6, 121, 4, 1)) "up" @(9.2, 121, 1.5); Drive 6 120 2 -1
        Stand 3.5 123 7.5; Do-Ctl look-at 3.5 120.5 3.0
        foreach ($n in 1..8) { Do-Ctl wait 25; Shot "01_run_$n" }
        Do-Ctl wait 100; Shot "02_done"
        Has "the saw cut the logs" "entity @e[type=item,distance=..12,nbt={Item:{id:'minecraft:stripped_oak_log'}}]"
        Stand 6.5 121 6.8; Do-Ctl look-at 6.5 119.9 4.5; Do-Ctl wait 5; Shot "03_crushed"
    }
    if ($Part -eq "survival") {
        # In survival: placing uses the item up, the claw shows an enchanted sword, a broken arm drops itself and what it holds.
        $sword = 'minecraft:diamond_sword[enchantments={sharpness:5}]' -replace '"', '\"'
        Do-Ctl setblock 0 120 2 create:depot; Do-Ctl setblock 4 120 2 create:depot; Do-Ctl setblock 2 120 -1 minecraft:chest; Do-Ctl setblock 2 121 -1 "create:andesite_funnel[facing=up,extracting=false,powered=false]"
        Hold $sword 1; Stand 0.5 121 4.5; Click 0.5 120.8 2.5
        Do-Ctl command "gamemode survival"; Do-Ctl command "effect give @s minecraft:resistance infinite 4 true"
        Hold "create:mechanical_arm" 2; Stand 2.5 121 4.8
        Click 0.5 120.7 2.5; foreach ($n in 1, 2) { Click 4.5 120.7 2.5 }
        Do-Ctl look-at block 2 119 2 up; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 4
        Has "one arm used up" "items entity @s container.* create:mechanical_arm[count=1]"; State "it stands" "mechanical_arm" 2 120 2
        Do-Ctl select 9; Do-Ctl look-at 2.3 121.3 2.5; Drive 2 120 2 -1
        foreach ($n in 1..10) { Do-Ctl wait 7; Shot ("01_claw_{0:d2}" -f $n) }
        # Forced Round Robin waits for its turn: the second place is taken, so the item stays in the claw.
        Do-Ctl wait 60; Do-Ctl command "clear @s"; Stand 4.5 121 4.8; Click 4.5 120.8 2.5
        Has "the sword arrived with its enchantment" "items entity @s container.* minecraft:diamond_sword[enchantments={sharpness:5}]"
        Do-Ctl command "clear @s"; Hold "minecraft:apple" 1; Stand 0.5 121 4.8; Click 0.5 120.8 2.5; Do-Ctl select 9
        Do-Ctl wait 45; Do-Ctl setblock 3 119 1 minecraft:air; Do-Ctl wait 5
        Do-Ctl command "setblock 2 120 2 air destroy"; Do-Ctl wait 10
        Has "it drops itself" "entity @e[type=item,distance=..12,nbt={Item:{id:'create:mechanical_arm'}}]"
        Has "and what it held" "entity @e[type=item,distance=..12,nbt={Item:{id:'minecraft:apple'}}]"
        # Two outputs, the second one full.
        Do-Ctl command "kill @e[type=item]"; Do-Ctl command "clear @s"; Do-Ctl command "gamemode creative"
        Do-Ctl setblock 4 120 2 minecraft:air; Do-Ctl setblock 4 120 2 create:depot; Hold "minecraft:dirt" 1; Stand 4.5 121 4.8; Click 4.5 120.8 2.5
        Stand 1.5 122 1.2; Place-Arm @(2, 120, 2) @(@(0, 120, 2, 1), @(2, 121, -1, 1), @(4, 120, 2, 2)) "up" @(2.5, 121, 5.2); Drive 2 120 2 -1
        Stand 2.2 120 5.5; Do-Ctl look-at 2.5 120.19 2.99; Start-Sleep -Milliseconds 700
        Do-Ctl mouse right down; Start-Sleep -Milliseconds 900; Do-Ctl drag-at right 170 110 209 119; Shot "02_forced"; Do-Ctl mouse right up; Do-Ctl wait 5
        foreach ($i in "iron_ingot", "gold_ingot") { Hold "minecraft:$i" 1; Stand 0.5 121 4.8; Click 0.5 120.8 2.5; Do-Ctl select 9; Do-Ctl wait 140 }
        Holds "the first goes to the chest" "iron_ingot" 2 120 -1; Holds "the second waits for the full Depot" '^(?!.*gold)' 2 120 -1
        Do-Ctl command "clear @s"; Stand 4.5 121 4.8; Click 4.5 120.8 2.5; Do-Ctl wait 90; Do-Ctl command "clear @s"; Click 4.5 120.8 2.5
        Has "and lands there once it is empty" "items entity @s container.* minecraft:gold_ingot"
    }
    if ($Part -eq "belt") {
        # Off a running belt into a Millstone, a Basin, a chute and a Deployer; a second arm empties the Millstone.
        Hold "create:belt_connector" 1
        Do-Ctl setblock 0 120 0 "create:shaft[axis=z]"; Do-Ctl setblock 4 120 0 "create:shaft[axis=z]"; Do-Ctl setblock 0 120 -1 "create:creative_motor[facing=south]"
        Stand 2.5 121 3.0; Click 0.5 120.5 0.6; Click 4.5 120.5 0.6; Do-Ctl wait 10
        Do-Ctl setblock 4 120 4 create:millstone; Do-Ctl setblock 0 120 3 create:basin
        Do-Ctl setblock 2 120 4 minecraft:chest; Do-Ctl setblock 2 121 4 create:chute
        Do-Ctl setblock 5 121 1 "create:deployer[facing=down]"; Do-Ctl setblock 7 120 4 create:depot
        Hold "create:mechanical_arm" 2
        Stand 1.5 121 1.5; Click 2.5 120.7 0.5
        foreach ($t in @(0.5, 120.6, 3.5), @(2.5, 121.6, 4.5)) { foreach ($n in 1, 2) { Click $t[0] $t[1] $t[2] } }
        Stand 3.5 121 2.5; foreach ($t in @(4.5, 120.6, 4.4), @(5.5, 121.7, 1.5)) { foreach ($n in 1, 2) { Click $t[0] $t[1] $t[2] } }
        # A left click forgets a target; a new one is an input again.
        Do-Ctl look-at 5.5 121.7 1.5; Start-Sleep -Milliseconds 250; Do-Ctl mouse left click; Do-Ctl wait 4; Shot "00_removed"
        foreach ($n in 1, 2) { Click 5.5 121.7 1.5 }
        Do-Ctl look-at block 2 119 2 up; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 4; Note ("summary: " + (Texts).Substring(0, 60))
        Stand 6.5 121 2.5; Click 4.5 120.6 4.4; foreach ($n in 1, 2) { Click 7.5 120.7 4.5 }
        Do-Ctl look-at block 5 119 4 up; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 4; Note ("summary: " + (Texts).Substring(0, 60))
        Do-Ctl command "clear @s"; Do-Ctl select 9; Do-Ctl command "gamerule minecraft:send_command_feedback false"
        Drive 2 120 2; Stand 2.5 124 7.5; Do-Ctl look-at 3.2 120.6 2.0
        foreach ($n in 1..8) { Do-Ctl command "summon minecraft:item 4.2 121.2 0.5 {Item:{id:wheat,count:1}}"; Do-Ctl wait 32; Shot "01_run_$n" }
        Do-Ctl wait 330; Shot "02_done"
        Holds "wheat through the chute" "minecraft:wheat" 2 120 4
        Stand 0.5 122 4.9; Do-Ctl look-at 0.5 120.4 3.5; Do-Ctl wait 8; Shot "03_basin"
        Stand 6.0 122 5.5; Do-Ctl look-at 6.5 121.0 3.0; Do-Ctl wait 8; Shot "04_depot"
    }
    if ($Part -eq "modes") {
        # From a belt to two chests through funnels, the board, redstone, and a restart.
        Do-Ctl setblock 0 120 2 create:depot
        foreach ($x in 1, 5) { Do-Ctl setblock $x 120 -1 minecraft:chest; Do-Ctl setblock $x 121 -1 "create:andesite_funnel[facing=up,extracting=false,powered=false]" }
        Hold "minecraft:iron_ingot" 64; Stand 0.5 121 4.5; Click 0.5 120.8 2.5
        Stand 3.5 122 3.4
        Do-Ctl setblock 4 120 2 minecraft:redstone_block
        Place-Arm @(3, 120, 2) @(@(0, 120, 2, 1), @(1, 121, -1, 1), @(5, 121, -1, 1))
        Drive 3 120 2; Stand 3.0 122 5.5; Do-Ctl look-at 3.0 120.8 1.0
        Do-Ctl wait 60; Shot "01_locked"
        Holds "redstone stops it" '^(?!.*iron)' 1 120 -1
        Stand 3.2 120 5.5
        Do-Ctl look-at 3.5 120.19 2.99; Start-Sleep -Milliseconds 700; Shot "02_slot"
        # Round Robin first: one load to each chest.
        Do-Ctl setblock 4 120 2 minecraft:air; Do-Ctl wait 120; Holds "iron in the first chest" "iron_ingot" 1 120 -1
        function Load($item) { Hold "minecraft:$item" 16; Stand 0.5 121 4.5; Click 0.5 120.8 2.5; Do-Ctl wait 130; Do-Ctl select 9 }
        Load "gold_ingot"; Holds "gold in the second chest" "gold_ingot" 5 120 -1
        # "Prefer First Target": `Layout::coordinate`, at a GUI scale of 3. It is still set after a restart.
        Do-Ctl command "clear @s"; Stand 3.2 120 5.5; Do-Ctl look-at 3.5 120.19 2.99; Start-Sleep -Milliseconds 700
        Do-Ctl mouse right down; Start-Sleep -Milliseconds 900; Shot "03_board"
        Do-Ctl drag-at right 170 110 219 119; Do-Ctl mouse right up; Start-Sleep -Milliseconds 700; Shot "04_set"
        Restart
        Load "copper_ingot"; Load "diamond"
        Holds "copper and diamonds in the first" "copper_ingot.*diamond" 1 120 -1
        Stand 3.5 122 6.0; Hold "create:wrench" 1; Do-Ctl look-at 3.5 120.6 2.5; Do-Ctl wait 5; Shot "05_after_restart"
        # An arm without targets explains itself.
        Do-Ctl setblock 9 120 2 create:mechanical_arm; Do-Ctl select 9; Stand 9.5 121 5.0; Do-Ctl look-at 9.5 120.6 2.5; Start-Sleep -Milliseconds 800; Shot "06_hint"
    }
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
