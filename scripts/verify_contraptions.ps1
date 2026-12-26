# Moves machines with their contents on a Mechanical Bearing, and rides one in the Nether.
#
#   ... -Build native-c666da0-0123456789ab -Part cargo   # or nether; both can run at the same time
param(
    [string]$Build = "",
    [ValidateSet("cargo", "nether", "gears", "wrench")][string]$Part = "cargo",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$Suite = "contraption"
$Left = if ($Part -in "cargo", "gears") { 20 } else { 980 }
. "$PSScriptRoot\verify_common.ps1"

function Motor($on) {
    Ctl setblock 6 120 2 $(if ($on) { "create:creative_motor[facing=up]" } else { "minecraft:air" }) | Out-Null
}
function Row($z) { (3..9 | ForEach-Object { (State $_ 123 $z) -replace "minecraft:|create:", "" }) -join " | " }
function Column { (-1..5 | ForEach-Object { (State 6 123 $_) -replace "minecraft:|create:", "" }) -join " | " }

function Test-Cargo {
    Ctl setblock 6 121 2 "create:mechanical_bearing[facing=up]" | Out-Null
    Ctl fill 3 122 2 9 122 2 minecraft:slime_block | Out-Null
    Ctl setblock 3 123 2 minecraft:chest | Out-Null
    Ctl setblock 4 123 2 create:depot | Out-Null
    Ctl setblock 5 123 2 create:basin | Out-Null
    Ctl setblock 6 123 2 "create:cogwheel[axis=y]" | Out-Null
    Ctl setblock 7 123 2 "create:item_vault[axis=x]" | Out-Null
    Ctl setblock 8 123 2 create:fluid_tank | Out-Null
    Ctl setblock 9 123 2 create:millstone | Out-Null
    # A belt with an item on it, taken along by the slime beside it.
    # A lone segment destroys itself, as in Create, so it takes a Belt Connector.
    Ctl setblock 4 122 3 "create:shaft[axis=z]" | Out-Null
    Ctl setblock 6 122 3 "create:shaft[axis=z]" | Out-Null
    Stand 5.5 122 6.0; Hold create:belt_connector 1
    Use 4.5 122.5 3.9; Use 6.5 122.5 3.9
    Note "belt: $(State 4 122 3) $(State 5 122 3) $(State 6 122 3)"
    Ctl fill 3 121 2 5 121 2 minecraft:glass | Out-Null
    Ctl fill 7 121 2 9 121 2 minecraft:light_blue_stained_glass | Out-Null
    Ctl setblock 7 122 3 "create:gearbox[axis=y]" | Out-Null
    # A bracket on a shaft goes along and turns with it.
    Ctl setblock 5 122 1 "create:shaft[axis=x]" | Out-Null
    Stand 5.5 122 -2.0; Hold create:wooden_bracket 1; Use 5.5 122.5 1.4
    Ctl setblock 8 122 3 "minecraft:oak_fence" | Out-Null
    Ctl setblock 9 122 3 "minecraft:oak_fence" | Out-Null
    Ctl setblock 7 124 2 "minecraft:hopper[facing=down]" | Out-Null
    Ctl command "item replace block 3 123 2 container.0 with minecraft:diamond 7" | Out-Null
    Ctl command "item replace block 7 124 2 container.0 with minecraft:emerald 9" | Out-Null
    Item 4.5 124.2 2.5 minecraft:gold_ingot 5
    Item 5.5 123.6 2.5 minecraft:redstone 6
    Item 9.5 124.2 2.5 minecraft:wheat 3
    Item 5.5 123.2 3.5 minecraft:iron_ingot 4
    Stand 8.5 122 0.2; Hold minecraft:water_bucket 1
    Use 8.5 123.5 2.0
    Hold minecraft:stick 0
    Start-Sleep -Milliseconds 4500
    Ctl setblock 7 124 2 minecraft:air | Out-Null
    Ctl command "kill @e[type=minecraft:item]" | Out-Null; Start-Sleep -Milliseconds 500
    Stand 6.5 127 -5.5; Aim 6.5 123 2.5; Start-Sleep -Milliseconds 400; Shot "01_before"
    Note "before: $(Row 2)"
    Ctl command "tick freeze" | Out-Null
    Motor $true; Step 3; Start-Sleep -Milliseconds 400; Shot "02_turning"
    Check "machines leave with the structure" ((Row 2) -notmatch "[a-z]{4}") (Row 2)
    Check "the belt too" ((State 5 122 3) -match "air") (State 5 122 3)
    Stand 6.5 125.5 7.5; Aim 6.5 122 2.5; Start-Sleep -Milliseconds 400; Shot "02_belt_side"; Stand 6.5 127 -5.5; Aim 6.5 123 2.5
    Check "nothing spills" ((Drops) -match "entities.:\[\]") (Drops)
    Step 8; Shot "03_further"
    Step 9
    Motor $false; Step 4; Shot "04_landed"
    Check "they land a quarter further" ((Column) -match "chest" -and (Column) -match "vault" -and (Column) -match "fluid_tank") (Column)
    Check "nothing spills on landing" ((Drops) -match "entities.:\[\]") (Drops)
    Ctl command "tick unfreeze" | Out-Null
    Start-Sleep -Milliseconds 800
    Stand 13.5 125 2.5; Aim 6.5 123 2.5; Start-Sleep -Milliseconds 400; Shot "05_landed_side"
    Note "belts: $(State 5 122 2) $(State 5 122 3) $(State 7 122 1) $(State 7 122 2) $(State 7 122 3) $(State 7 122 4)"
    # Everything is still in there.
    Ctl fill 5 123 -1 7 123 5 "minecraft:air" | Out-Null
    Ctl fill 5 122 -1 7 122 5 "minecraft:air" | Out-Null
    Start-Sleep -Milliseconds 1200
    $found = Drops
    Note "entities: $found"
    foreach ($i in "gold_ingot", "redstone", "emerald", "iron_ingot", "wooden_bracket") { Check "$i kept" ($found -match $i) "" }
    Shot "06_broken"
}

function Test-Nether {
    Ctl command "execute in minecraft:the_nether run tp @s 6.5 124 2.5" | Out-Null
    Start-Sleep -Seconds 4
    Ctl fill -4 119 -8 16 119 12 minecraft:stone | Out-Null
    Ctl fill -4 120 -8 16 132 12 minecraft:air | Out-Null
    # Machines of their own: a turning cogwheel, a depot with an item.
    Ctl setblock 12 120 2 "create:creative_motor[facing=up]" | Out-Null
    Ctl setblock 12 121 2 "create:cogwheel[axis=y]" | Out-Null
    Ctl setblock 12 120 4 create:depot | Out-Null
    Item 12.5 121.2 4.5 minecraft:gold_ingot 5
    Ctl setblock 6 121 2 "create:mechanical_bearing[facing=up]" | Out-Null
    Ctl fill 4 122 0 8 122 4 minecraft:honey_block | Out-Null
    Ctl fill 4 123 0 8 123 4 minecraft:oak_planks | Out-Null
    Ctl fill 4 124 0 4 124 4 minecraft:stone | Out-Null
    $script:floor = $null
    Stand 14.5 124 -3.5; Aim 8.5 122 2.5; Start-Sleep -Milliseconds 700; Shot "01_nether"
    Ctl setblock 14 123 -4 minecraft:air | Out-Null; $script:floor = $null
    Ctl command "tp @s 8.2 124 2.5" | Out-Null; Start-Sleep -Milliseconds 400
    Ctl command "summon minecraft:pig 6.5 124 0.9 {NoAI:0b}" | Out-Null
    Item 6.5 124.5 4.2 minecraft:diamond 2
    Ctl look 90 20 | Out-Null
    Motor $true
    $seen = @()
    foreach ($n in 1..8) { Start-Sleep -Milliseconds 450; $seen += "$(Where-Am)"; if ($n -in 2, 5) { Shot "02_riding_$n" } }
    Note "player: $($seen -join ' / ')"
    Note "entities: $((Ctl entities 20) -replace '\s+', ' ')"
    Ctl jump | Out-Null
    Note "after a jump: $(Where-Am)"
    # Walks into the stone wall that turns with it.
    Ctl move forward 1.5 | Out-Null; Start-Sleep -Milliseconds 300; Shot "03_wall"
    Note "at the wall: $(Where-Am)"
    Motor $false; Start-Sleep -Milliseconds 900
    $p = Where-Am
    Check "stands on it after it landed" ([math]::Abs($p[1] - 124) -lt 0.1) "$p"
    Shot "04_landed"
    Ctl save | Out-Null
    Stop-Game; Start-Game
    Start-Sleep -Seconds 2
    Stand 14.5 124 -3.5; Aim 10.5 121 3.5; Start-Sleep -Milliseconds 700; Shot "05_after_restart"
}

function Prop($state, $key) { if ($state -match "[\[,]$key=([^,\]]+)") { $Matches[1] } }
function Wheel($x, $y, $steps) { Ctl scroll-at ($script:left + $x) ($script:top + $y) $steps | Out-Null; Start-Sleep -Milliseconds 120 }
# What stands above and below the bearing's axis: which way a row to its east was turned.
function Turned { "up $(State 6 127 2), down $(State 6 123 2), east $(State 8 125 2), west $(State 4 125 2)" -replace "minecraft:", "" }
function Row-On-Bearing {
    Ctl fill 6 125 2 7 125 2 minecraft:slime_block | Out-Null
    Ctl setblock 8 125 2 minecraft:gold_block | Out-Null
}

function Test-Gears {
    # A Gearshift turns the other way round while it is powered.
    Stand 6.5 126 5.9; Hold create:mechanical_bearing 1
    Ctl setblock 6 125 4 "create:gearshift[axis=z]" | Out-Null
    Ctl look-at 6.5 125.5 4.0 | Out-Null
    Ctl setblock 6 125 3 "create:mechanical_bearing[facing=north]" | Out-Null
    $results = @()
    foreach ($powered in $false, $true) {
        Ctl fill 5 122 2 8 128 2 minecraft:air | Out-Null
        Row-On-Bearing
        Ctl setblock 7 125 4 $(if ($powered) { "minecraft:redstone_block" } else { "minecraft:air" }) | Out-Null
        Start-Sleep -Milliseconds 300
        Ctl command "tick freeze" | Out-Null
        Ctl setblock 6 125 5 "create:creative_motor[facing=north]" | Out-Null
        Step 13; Stand 8.5 126 -5.5; Aim 6.5 125.5 2.5; Shot "01_powered_$powered"
        Step 8
        Ctl setblock 6 125 5 minecraft:air | Out-Null; Step 4
        $results += Turned
        Ctl command "tick unfreeze" | Out-Null; Start-Sleep -Milliseconds 300
    }
    Check "a powered Gearshift turns it the other way" (($results[0] -match "down gold") -ne ($results[1] -match "down gold") -and ($results -join "") -match "up gold") ($results -join " / ")

    # Double speed, then wait for a pulse, then a quarter more.
    Ctl fill 5 122 2 8 128 2 minecraft:air | Out-Null
    Row-On-Bearing
    Ctl setblock 7 125 4 minecraft:air | Out-Null
    Ctl setblock 6 125 4 "create:sequenced_gearshift[axis=z,state=0,vertical=false]" | Out-Null
    Ctl setblock 6 125 5 "create:creative_motor[facing=north]" | Out-Null
    Stand 9.8 125 5.2; Hold minecraft:stick 0
    Use 7.0 125.5 4.5
    $script:left = [math]::Floor((427 - 173) / 2) - 20; $script:top = [math]::Floor((240 - 161) / 2)
    Wheel 125 28 1
    Wheel 40 50 1
    foreach ($n in 1..4) { Wheel 40 72 1 }
    Shot "02_program"
    Ctl click-at ($left + 149) ($top + 146) | Out-Null; Start-Sleep -Milliseconds 600
    $pulse = { Ctl setblock 7 125 4 minecraft:redstone_block | Out-Null; Step 3; Ctl setblock 7 125 4 minecraft:air | Out-Null }
    Ctl command "tick freeze" | Out-Null
    & $pulse; $first = Prop (State 6 125 4) state
    Step 13
    $gold = Turned
    Check "at double speed a quarter takes twelve ticks" ($first -eq "1" -and (Prop (State 6 125 4) state) -eq "2" -and $gold -match "(up|down) gold") "state $first, then $(Prop (State 6 125 4) state), $gold"
    Step 30
    Check "it waits for a pulse" ((Prop (State 6 125 4) state) -eq "2") (State 6 125 4)
    & $pulse; Step 2
    Check "and goes on with one" ((Prop (State 6 125 4) state) -eq "3") (State 6 125 4)
    Step 24
    Check "to its end" ((Prop (State 6 125 4) state) -eq "0" -and (Turned) -match "west gold") "$(State 6 125 4) $(Turned)"
    Ctl command "tick unfreeze" | Out-Null

    # Only placed near the angle it started at.
    Ctl fill 4 122 2 8 128 2 minecraft:air | Out-Null
    Ctl fill 6 125 3 6 125 5 minecraft:air | Out-Null; Start-Sleep -Milliseconds 300
    Ctl setblock 6 125 3 "create:mechanical_bearing[facing=north]" | Out-Null
    Stand 9.8 125 5.2; Aim 7.0 125.5 3.62; Start-Sleep -Milliseconds 400
    Ctl mouse right down | Out-Null; Start-Sleep -Milliseconds 900; Shot "03_board"
    # `Layout::coordinate` of the second of three
    Ctl drag-at right 201 119 210 119 | Out-Null; Start-Sleep -Milliseconds 700
    Aim 7.0 125.2 3.62; Start-Sleep -Milliseconds 300; Shot "03_middle_mode"
    Row-On-Bearing; Start-Sleep -Milliseconds 300
    Ctl command "tick freeze" | Out-Null
    Ctl setblock 6 125 4 "create:creative_motor[facing=north]" | Out-Null; Step 20
    Ctl setblock 6 125 4 minecraft:air | Out-Null; Step 5
    Check "a quarter round it isn't placed" ((Turned) -notmatch "gold") (Turned)
    Ctl setblock 6 125 4 "create:creative_motor[facing=north]" | Out-Null; Step 57
    Ctl setblock 6 125 4 minecraft:air | Out-Null; Step 5
    Check "back where it started it is" ((Turned) -match "east gold") (Turned)
    Ctl command "tick unfreeze" | Out-Null

    # An Adjustable Chain Gearshift at half its signal, and a chain that stands upright.
    Clear-Deck
    Ctl setblock 6 125 0 "create:creative_motor[facing=up]" | Out-Null
    Ctl setblock 6 126 0 "create:encased_chain_drive[axis=y,axis_along_first=true,part=start]" | Out-Null
    Ctl setblock 7 126 0 "create:adjustable_chain_gearshift[axis=y,axis_along_first=true,part=end]" | Out-Null
    Ctl setblock 7 127 0 "create:speedometer[facing=north,axis_along_first=false]" | Out-Null
    Ctl fill 7 124 -7 7 124 -1 minecraft:stone | Out-Null
    Ctl fill 7 125 -7 7 125 -1 minecraft:redstone_wire | Out-Null
    Ctl fill 7 125 0 7 125 0 minecraft:stone | Out-Null
    Ctl command "item replace entity @s armor.head with create:goggles" | Out-Null
    Ctl setblock 7 125 -8 minecraft:redstone_block | Out-Null; Start-Sleep -Milliseconds 1200
    Note "belts of signal: $(State 7 125 -1) $(State 7 126 0)"
    Stand 9.5 127 -3.5; Aim 7.5 127.5 0.0; Start-Sleep -Milliseconds 800; Shot "04_partial_signal"
    Ctl setblock 12 123 0 "create:creative_motor[facing=east]" | Out-Null
    Ctl setblock 13 123 0 "create:encased_chain_drive[axis=x,axis_along_first=false,part=none]" | Out-Null
    Stand 14.5 126 -2.5; Ctl command "clear @s" | Out-Null; Hold create:encased_chain_drive 8
    Aim 13.5 124.0 0.5; Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 400
    Ctl setblock 13 125 0 "create:adjustable_chain_gearshift[axis=x,axis_along_first=false,part=none]" | Out-Null
    Ctl setblock 14 124 0 "create:cogwheel[axis=x]" | Out-Null
    Note "upright chain: $(State 13 123 0) $(State 13 124 0) $(State 13 125 0)"
    Stand 15.5 125 -2.5; Aim 13.5 124.5 0.5; Start-Sleep -Milliseconds 800; Shot "05_upright"
    Ctl setblock 13 123 4 "create:encased_chain_drive[axis=z,axis_along_first=false,part=none]" | Out-Null
    Stand 13.5 126 6.5; Aim 13.5 124.0 4.5; Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 400
    Note "the other way: $(State 13 123 4) $(State 13 124 4)"
    Ctl setblock 13 123 3 "create:creative_motor[facing=south]" | Out-Null
    Stand 15.5 125 7.5; Aim 13.5 124 4.5; Start-Sleep -Milliseconds 600; Shot "06_other_axis"
}

function Test-Wrench {
    Stand 6.5 125 5.2; Hold create:wrench 1
    $at = { param($s) Ctl setblock 6 125 2 $s | Out-Null; Start-Sleep -Milliseconds 200 }
    & $at "create:shaft[axis=y]"; Use 6.5 125.5 2.65
    Check "a shaft turns about the face clicked" ((State 6 125 2) -match "axis=x") (State 6 125 2)
    & $at "create:andesite_encased_cogwheel[axis=z,top_shaft=false,bottom_shaft=false]"; Use 6.5 125.5 3.0
    Check "an encased cogwheel gets a shaft on its end" ((State 6 125 2) -match "top_shaft=true") (State 6 125 2)
    Shot "01_encased"
    Ctl key shift down | Out-Null; Start-Sleep -Milliseconds 200; Use 6.5 125.5 3.0; Ctl key shift up | Out-Null
    Check "sneaking takes the casing off" ((State 6 125 2) -match "create:cogwheel\[axis=z") (State 6 125 2)
    & $at "create:creative_motor[facing=up]"; Use 6.5 125.4 3.0
    Check "a motor turns" ((State 6 125 2) -match "facing=(east|west)") (State 6 125 2)
    & $at "minecraft:hopper[facing=down]"
    Ctl command "gamemode survival" | Out-Null
    Ctl key shift down | Out-Null; Start-Sleep -Milliseconds 200; Use 6.5 125.85 3.0; Ctl key shift up | Out-Null
    Check "a hopper comes off" ((State 6 125 2) -match "air") (State 6 125 2)
    Has "into the inventory" minecraft:hopper 1
    Ctl command "gamemode creative" | Out-Null

    # Outlines fade, and advancements are earned.
    Ctl fill 5 125 1 8 125 1 minecraft:oak_planks | Out-Null
    Hold "create:super_glue" 1
    Ctl command "gamemode survival" | Out-Null
    Use 5.5 125.5 2.0; Aim 8.5 125.5 2.0; Start-Sleep -Milliseconds 600; Shot "02_selection"
    Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 300; Shot "03_done"
    Start-Sleep -Milliseconds 1200
    Ctl command "gamemode creative" | Out-Null
    Ctl command "tick rate 4" | Out-Null; Start-Sleep -Milliseconds 300
    Hold create:mechanical_bearing 1; Start-Sleep -Milliseconds 400; Shot "04_fading"
    Ctl command "tick rate 20" | Out-Null; Start-Sleep -Milliseconds 900; Shot "05_faded"
    Ctl setblock 7 125 4 minecraft:stone | Out-Null
    Stand 5.5 125 6.5
    Use 7.0 125.5 4.5
    Note "placed: $(State 6 125 4)"
    $facing = Prop (State 6 125 4) facing
    $d = @{ north = 0, -1; south = 0, 1; east = 1, 0; west = -1, 0 }[$facing]
    Ctl setblock (6 + $d[0]) 125 (4 + $d[1]) "create:mechanical_drill[facing=$facing]" | Out-Null
    Ctl setblock (6 - $d[0]) 125 (4 - $d[1]) "create:creative_motor[facing=$facing]" | Out-Null
    Start-Sleep -Milliseconds 900; Shot "06_award"
    Ctl setblock (6 - $d[0]) 125 (4 - $d[1]) minecraft:air | Out-Null
    Ctl key l tap | Out-Null; Start-Sleep -Milliseconds 900; Shot "07_advancements"
    Note "screen: $((Ctl screen) -replace '\s+', ' ')".Substring(0, 300)
    Ctl key esc tap | Out-Null
    foreach ($a in "super_glue", "contraption_actors") { Note "$a : $((Ctl command "execute if entity @s[advancements={create:$a=true}] run say has_$a") -replace '\s+', ' ')" }
    Start-Sleep -Milliseconds 400; Note "note $((Ctl messages) -replace '\s+', ' ')"
}

Run-Tests { & "Test-$Part" }
