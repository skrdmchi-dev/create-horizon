# Moves structures with a Mechanical Piston, a Rope Pulley and a Gantry Carriage, and lowers a Hose Pulley.
#
#   ... -Build native-c666da0-0123456789ab -Part piston   # any two parts can run at the same time
param(
    [string]$Build = "",
    [ValidateSet("piston", "pieces", "pulley", "gantry", "hose")][string]$Part = "piston",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$Suite = "actuators"
$Left = if ($Part -in "piston", "pulley") { 20 } else { 980 }
. "$PSScriptRoot\verify_common.ps1"

function Prop($state, $key) { if ($state -match "[\[,]$key=([^,\]]+)") { $Matches[1] } }
function Name($x, $y, $z) { (State $x $y $z) -replace "minecraft:|create:|\[.*", "" }
function Row($from, $to, $y, $z) { ($from..$to | ForEach-Object { Name $_ $y $z }) -join " " }
function Column($x, $from, $to, $z) { ($from..$to | ForEach-Object { Name $x $_ $z }) -join " " }
function Drive($on, $x, $y, $z, $facing) {
    Ctl setblock $x $y $z $(if ($on) { "create:creative_motor[facing=$facing]" } else { "minecraft:air" }) | Out-Null
}
function Freeze { Ctl command "tick freeze" | Out-Null }
function Thaw { Ctl command "tick unfreeze" | Out-Null; Start-Sleep -Milliseconds 300 }
function Piston($sticky, $poles) {
    $id = if ($sticky) { "sticky_mechanical_piston" } else { "mechanical_piston" }
    Ctl setblock 6 121 2 "create:$id[axis_along_first=false,facing=east,state=retracted]" | Out-Null
    if ($poles) { Ctl fill (6 - $poles) 121 2 5 121 2 "create:piston_extension_pole[facing=east]" | Out-Null }
}
# The motor on one side pushes it out, the one on the other side pulls it in.
function Out-Motor($on) { Drive $on 6 121 3 north }
function In-Motor($on) { Drive $on 6 121 1 south }

function Test-Piston {
    Piston $true 3
    Ctl setblock 7 121 2 minecraft:slime_block | Out-Null
    Ctl setblock 7 122 2 minecraft:chest | Out-Null
    Ctl command "item replace block 7 122 2 container.0 with minecraft:diamond 7" | Out-Null
    Ctl setblock 7 120 2 minecraft:oak_planks | Out-Null
    Ctl setblock 7 121 3 "minecraft:oak_stairs[facing=west]" | Out-Null
    Stand 8.5 124 7.5; Hold minecraft:stick 0; Aim 7.0 121.5 2.5; Start-Sleep -Milliseconds 400; Shot "01_ready"
    Freeze
    Out-Motor $true; Step 3
    if ((State 6 121 2) -notmatch "state=moving") { Note "FAIL it doesn't start: $(State 6 121 2)" }
    Step 24; Shot "02_moving"
    Step 24; Shot "03_further"
    Note "on the way: $(Row 3 11 121 2)"
    Step 52; Shot "04_out"
    Check "it is out" ((Row 3 11 121 2) -eq "air air air sticky_mechanical_piston piston_extension_pole piston_extension_pole mechanical_piston_head slime_block air") (Row 3 11 121 2)
    Check "the chest came along" ((Ctl container 10 122 2) -match "diamond") (Name 10 122 2)
    Check "its state" ((State 6 121 2) -match "state=extended") (State 6 121 2)
    Out-Motor $false; In-Motor $true; Step 50; Shot "05_back"
    # A saved world goes on in the middle of the move.
    Thaw; Ctl command "tick freeze" | Out-Null
    Ctl save | Out-Null; Stop-Game; Start-Game
    Start-Sleep -Milliseconds 3500
    $script:floor = $null; Stand 8.5 124 7.5; Aim 7.0 121.5 2.5; Start-Sleep -Milliseconds 400; Shot "06_after_restart"
    Check "it came back in" ((Row 3 9 121 2) -eq "piston_extension_pole piston_extension_pole piston_extension_pole sticky_mechanical_piston slime_block air air") (Row 3 9 121 2)
    Check "with the chest" ((Ctl container 7 122 2) -match "diamond") (Name 7 122 2)
    In-Motor $false

    # Runs into a wall, one block short of its length.
    Ctl setblock 10 121 2 minecraft:obsidian | Out-Null
    Freeze; Out-Motor $true; Step 90; Shot "07_wall"
    Check "a wall stops it" ((Row 6 10 121 2) -eq "sticky_mechanical_piston piston_extension_pole mechanical_piston_head slime_block obsidian") (Row 6 10 121 2)
    Thaw; Out-Motor $false

    # Carries whoever stands on it.
    Clear-Deck
    Ctl setblock 6 121 2 "create:mechanical_piston[axis_along_first=false,facing=up,state=retracted]" | Out-Null
    Ctl fill 6 119 2 6 120 2 "create:piston_extension_pole[facing=up]" | Out-Null
    Ctl setblock 6 122 2 minecraft:honey_block | Out-Null
    Ctl fill 5 123 1 7 123 3 minecraft:oak_planks | Out-Null
    Ctl command "tp @s 6.5 124 2.5" | Out-Null; Start-Sleep -Milliseconds 300
    Drive $true 6 121 3 north; $up = @(); foreach ($n in 1..6) { Start-Sleep -Milliseconds 700; $up += (Where-Am)[1] }
    Drive $false 6 121 3; Drive $true 6 121 1 south; foreach ($n in 1..6) { Start-Sleep -Milliseconds 700; $up += (Where-Am)[1] }
    Note "player: $($up -join ' / ')"
    Check "it lifts the player" (($up | Measure-Object -Maximum).Maximum -gt 125.8) (($up | Measure-Object -Maximum).Maximum)
    $script:floor = $null; Stand 10.5 125 6.5; Aim 6.5 122 2.5; Start-Sleep -Milliseconds 400; Shot "08_upwards"
}

function Test-Pieces {
    # Nothing happens without poles, and goggles say why.
    Ctl command "item replace entity @s armor.head with create:goggles" | Out-Null
    Piston $false 0; Out-Motor $true
    Stand 8.5 122 5.5; Aim 7.0 121.5 2.6; Start-Sleep -Milliseconds 900; Shot "01_no_poles"
    Out-Motor $false
    # Poles go on behind each other.
    Ctl setblock 5 121 2 "create:piston_extension_pole[facing=east]" | Out-Null
    Stand 5.5 121 5.2; Hold create:piston_extension_pole 5; Aim 5.2 121.5 2.65; Start-Sleep -Milliseconds 400; Shot "02_pole_ghost"
    Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 400; Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 400
    Check "poles are added at the end" ((Row 2 5 121 2) -eq "air piston_extension_pole piston_extension_pole piston_extension_pole") (Row 2 5 121 2)
    # The mode in the value box on its top: the shaft goes through the sides.
    Hold minecraft:stick 0; Stand 6.5 123 5.2
    $slot = 6.375, 121.97, 2.5
    Aim $slot[0] $slot[1] $slot[2]; Start-Sleep -Milliseconds 500; Shot "03_value_box"
    Ctl mouse right down | Out-Null; Start-Sleep -Milliseconds 900; Shot "04_board"
    Ctl drag-at right 201 119 210 119 | Out-Null; Start-Sleep -Milliseconds 700
    Aim 6.375 122.0 2.85; Start-Sleep -Milliseconds 300; Shot "05_middle_mode"
    # Set to be placed only where it started.
    Ctl setblock 7 121 2 minecraft:gold_block | Out-Null
    Freeze; Out-Motor $true; Step 45; Out-Motor $false; Step 5
    Check "the middle mode doesn't place it on the way" ((State 6 121 2) -match "state=moving") (State 6 121 2)
    Shot "06_waiting"
    In-Motor $true; Step 60; In-Motor $false; Step 3
    Check "but where it started" ((State 6 121 2) -match "state=retracted" -and (Name 7 121 2) -eq "gold_block") (Row 3 8 121 2)
    Thaw
    # A slime ball on the front.
    Ctl setblock 7 121 2 minecraft:air | Out-Null
    Ctl command "gamemode survival" | Out-Null
    Stand 8.8 121 2.5; Hold minecraft:slime_ball 2; Aim 7.0 121.5 2.5; Shot "07_plain_front"
    Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 100; Shot "08_sticky_front"
    Check "a slime ball makes it sticky" ((Name 6 121 2) -eq "sticky_mechanical_piston") (State 6 121 2)
    Has "one is used" minecraft:slime_ball 1
    Ctl command "gamemode creative" | Out-Null
    # Breaking the head takes the whole line, but not the casing.
    Freeze; Out-Motor $true; Step 110; Out-Motor $false; Step 3; Thaw
    Note "out: $(Row 3 10 121 2)"
    Ctl command "gamemode survival" | Out-Null
    Ctl command "give @s minecraft:netherite_axe" | Out-Null; Ctl select minecraft:netherite_axe | Out-Null
    Stand 9.5 121 4.8; Aim 9.5 121.5 2.8; Shot "09_extended"
    Ctl mouse left down | Out-Null; Start-Sleep -Milliseconds 1600; Ctl mouse left up | Out-Null; Start-Sleep -Milliseconds 500
    Check "breaking a part breaks the line" ((Row 3 10 121 2) -eq "air air air sticky_mechanical_piston air air air air") (Row 3 10 121 2)
    Check "and draws the casing in" ((State 6 121 2) -match "state=retracted") (State 6 121 2)
    Note "drops: $(Drops)"; Note "inventory: $((Ctl inventory) -replace '\s+', ' ')"
    Shot "10_broken"
    Ctl command "gamemode creative" | Out-Null
    # A wrench turns it, and one sequence of a gearshift moves it exactly two blocks.
    Ctl fill 3 121 2 9 121 2 minecraft:air | Out-Null
    Piston $true 4
    Ctl setblock 7 121 2 minecraft:gold_block | Out-Null
    Ctl setblock 6 121 3 "create:sequenced_gearshift[axis=z,state=0,vertical=false]" | Out-Null
    Ctl setblock 6 121 4 "create:creative_motor[facing=north]" | Out-Null
    Stand 9.2 122 5.2; Hold minecraft:stick 0; Use 7.0 121.5 3.5
    $script:left = [math]::Floor((427 - 173) / 2) - 20; $script:top = [math]::Floor((240 - 161) / 2)
    Ctl scroll-at ($left + 40) ($top + 28) -1 | Out-Null; Start-Sleep -Milliseconds 200
    foreach ($n in 1..3) { Ctl scroll-at ($left + 95) ($top + 28) -1 | Out-Null; Start-Sleep -Milliseconds 120 }
    Shot "11_program"
    Ctl click-at ($left + 149) ($top + 146) | Out-Null; Start-Sleep -Milliseconds 600
    Ctl setblock 6 122 3 minecraft:redstone_block | Out-Null; Start-Sleep -Seconds 6
    Check "a sequence moves it exactly two blocks" ((State 9 121 2) -match "gold_block") "$(Row 2 13 121 2) $(State 6 121 3)"
    Stand 9.5 123 6.5; Aim 8.5 121.5 2.5; Start-Sleep -Milliseconds 400; Shot "12_turn_distance"
}

function Test-Pulley {
    Ctl setblock 6 130 2 "create:rope_pulley[axis=x]" | Out-Null
    $down = { param($on) Drive $on 5 130 2 east }
    $up = { param($on) Drive $on 7 130 2 west }
    Stand 9.5 128 6.5; Hold minecraft:stick 0; Aim 6.5 129.5 2.5; Start-Sleep -Milliseconds 500; Shot "01_at_rest"
    # An empty rope comes down until it meets something.
    Ctl fill 5 123 1 7 123 3 minecraft:oak_planks | Out-Null
    Ctl setblock 6 124 2 minecraft:honey_block | Out-Null
    Ctl setblock 5 124 2 minecraft:chest | Out-Null
    Ctl command "item replace block 5 124 2 container.0 with minecraft:diamond 7" | Out-Null
    Freeze; & $down $true; Step 40; Shot "02_rope"
    Step 40; Aim 6.5 126.5 2.5; Shot "03_rope_further"
    Step 110; Note "met: $(Column 6 120 130 2)"
    Shot "04_catches"
    & $down $false; Step 3
    Check "a stopped pulley puts its rope back" ((Column 6 120 130 2) -match "honey_block pulley_magnet rope .*rope_pulley$") (Column 6 120 130 2)
    Shot "05_placed"
    & $up $true; Step 70; Shot "06_lifting"
    Note "lifting: $(Column 6 120 130 2)"
    Step 170; & $up $false; Step 3
    Aim 6.5 128.5 2.5; Shot "07_up"
    Check "all the way up" ((Column 6 127 130 2) -eq "air oak_planks honey_block rope_pulley") (Column 6 127 130 2)
    Check "with the chest" ((Ctl container 5 129 2) -match "diamond") (Name 5 129 2)
    # The value box on top, then the rope is cut.
    Stand 6.5 132 5.0; Aim 6.5 130.97 2.5; Start-Sleep -Milliseconds 500; Shot "08_value_box"
    & $down $true; Step 100; & $down $false; Step 3; Thaw
    Note "down again: $(Column 6 120 130 2)"
    Stand 9.5 127 5.5; Aim 6.5 128.5 2.5
    $before = Column 6 124 130 2
    Ctl command "setblock 6 128 2 minecraft:air destroy" | Out-Null; Start-Sleep -Milliseconds 700
    Check "a cut rope falls apart" ((Column 6 124 130 2) -notmatch "rope |pulley_magnet") "$before -> $(Column 6 124 130 2)"
    Shot "09_cut"
    # Two pulleys on one platform.
    Clear-Deck
    foreach ($x in 4, 8) { Ctl setblock $x 130 2 "create:rope_pulley[axis=x]" | Out-Null }
    Ctl fill 5 130 2 7 130 2 "create:shaft[axis=x]" | Out-Null
    Ctl fill 3 126 1 9 126 3 minecraft:honey_block | Out-Null
    Drive $true 3 130 2 east; Start-Sleep -Milliseconds 7000
    Stand 6.5 126 8.5; Aim 6.5 126 2.5; Start-Sleep -Milliseconds 500; Shot "10_two"
    Note "two: $(Column 4 120 130 2) / $(Column 8 120 130 2)"
    Drive $false 3 130 2; Start-Sleep -Milliseconds 700; Shot "11_two_placed"
    Note "placed: $(Column 4 120 130 2) / $(Column 8 120 130 2)"
    Ctl fill 4 121 2 4 121 2 "minecraft:water[level=0]" | Out-Null
}

function Gantry-Row { Row 2 14 122 2 }
function Test-Gantry {
    # A line of shafts, placed by hand from the first one, and a carriage on it.
    Ctl setblock 4 121 2 "create:gantry_shaft[facing=east,part=single,powered=false]" | Out-Null
    Stand 5.5 121 5.0; Hold create:gantry_shaft 6; Aim 4.8 121.5 2.75; Start-Sleep -Milliseconds 400; Shot "01_ghost"
    foreach ($n in 1..5) { Aim 4.8 121.5 2.75; Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 350 }
    Note "parts: $((4..9 | ForEach-Object { "$(Prop (State $_ 121 2) facing)/$(Prop (State $_ 121 2) part)" }) -join ' ')"
    Check "the line joins up" ((4..9 | ForEach-Object { Prop (State $_ 121 2) part }) -join " " -eq "start middle middle middle middle end") (State 9 121 2)
    Stand 5.0 122 4.6; Hold create:gantry_carriage 1; Aim 5.5 121.75 2.5; Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 500
    Check "a carriage goes on top" ((State 5 122 2) -match "gantry_carriage\[axis_along_first=false,facing=up") (State 5 122 2)
    Ctl setblock 5 123 2 minecraft:slime_block | Out-Null
    Ctl setblock 5 124 2 minecraft:chest | Out-Null
    Ctl command "item replace block 5 124 2 container.0 with minecraft:diamond 7" | Out-Null
    Ctl setblock 5 123 3 create:cogwheel | Out-Null
    Hold minecraft:stick 0; Stand 7.5 124 7.5; Aim 7.0 122.0 2.5; Start-Sleep -Milliseconds 400; Shot "02_ready"
    Freeze; Drive $true 10 121 2 west; Step 2; Step 20
    Note "20 ticks: $(Gantry-Row)"; Shot "03_moving"
    Step 40; Shot "04_further"
    Step 80; Shot "05_end"
    Check "it goes to the end" ((State 9 122 2) -match "gantry_carriage" -and (Ctl container 9 124 2) -match "diamond") (Gantry-Row)
    Drive $false 10 121 2; Drive $true 3 121 2 east; Step 30; Shot "06_back"
    Thaw; Freeze
    Ctl save | Out-Null; Stop-Game; Start-Game; Start-Sleep -Milliseconds 3500
    $script:floor = $null; Stand 7.5 124 7.5; Aim 7.0 122.0 2.5; Start-Sleep -Milliseconds 400; Shot "07_after_restart"
    Note "after a restart: $(Gantry-Row) $((Ctl container 4 124 2) -replace ',null', '')"
    Thaw; Start-Sleep -Milliseconds 2500
    Check "it goes on to the other end" ((State 4 122 2) -match "gantry_carriage" -and (Ctl container 4 124 2) -match "diamond") (Gantry-Row)

    # Powered, the line turns the carriage's own shaft.
    Ctl fill 4 123 2 4 124 3 minecraft:air | Out-Null
    Ctl setblock 4 122 3 "create:speedometer[facing=up,axis_along_first=false]" | Out-Null
    Ctl command "item replace entity @s armor.head with create:goggles" | Out-Null
    Ctl setblock 7 120 2 minecraft:redstone_block | Out-Null; Start-Sleep -Milliseconds 900
    Check "a signal goes along the line" ((4..9 | ForEach-Object { Prop (State $_ 121 2) powered }) -notcontains "false") (State 4 121 2)
    Stand 4.5 124 5.8; Aim 4.5 122.6 3.5; Start-Sleep -Milliseconds 600; Shot "08_powered"
    Ctl setblock 7 120 2 minecraft:air | Out-Null; Start-Sleep -Milliseconds 600
    Check "and is gone again" ((4..9 | ForEach-Object { Prop (State $_ 121 2) powered }) -notcontains "true") (State 4 121 2)

    # A wall, and what happens without the shaft.
    Drive $false 3 121 2; Ctl setblock 4 122 3 minecraft:air | Out-Null
    Ctl setblock 7 122 2 minecraft:obsidian | Out-Null
    Drive $true 10 121 2 west; Start-Sleep -Milliseconds 5000
    Check "a wall stops it" ((State 6 122 2) -match "gantry_carriage") (Gantry-Row)
    Ctl command "gamemode survival" | Out-Null
    Ctl setblock 6 121 2 minecraft:air | Out-Null; Start-Sleep -Milliseconds 600
    Check "without its shaft it falls off" ((Drops) -match "gantry_carriage") "$(Gantry-Row) $(Drops)"
    Ctl command "gamemode creative" | Out-Null
    # On a wall and hanging, up and down.
    Clear-Deck
    Ctl fill 6 121 2 6 127 2 "create:gantry_shaft[facing=up,part=middle,powered=false]" | Out-Null
    Ctl setblock 6 121 2 "create:gantry_shaft[facing=up,part=start,powered=false]" | Out-Null
    Ctl setblock 6 127 2 "create:gantry_shaft[facing=up,part=end,powered=false]" | Out-Null
    Ctl setblock 7 122 2 "create:gantry_carriage[facing=east,axis_along_first=false]" | Out-Null
    Ctl fill 8 122 1 9 122 3 minecraft:honey_block | Out-Null
    Ctl command "tp @s 9.0 123 2.5" | Out-Null; Start-Sleep -Milliseconds 300
    Drive $true 6 128 2 down; $up = @(); foreach ($n in 1..8) { Start-Sleep -Milliseconds 900; $up += (Where-Am)[1] }
    Note "player: $($up -join ' / ')"
    Check "it lifts the player" (($up | Measure-Object -Maximum).Maximum -gt 127) "$($up[-1])"
    $script:floor = $null; Stand 10.5 126 7.5; Aim 7.5 125 2.5; Start-Sleep -Milliseconds 400; Shot "09_lift"
    Ctl setblock 5 126 2 minecraft:redstone_block | Out-Null; Start-Sleep -Milliseconds 700; Shot "10_lift_powered"
}

function Test-Hose {
    # A pool of 3x3x2 below a hose, and a pump that empties it into a tank.
    Ctl fill 4 120 0 8 121 4 minecraft:glass | Out-Null
    Ctl fill 5 120 1 7 121 3 minecraft:water | Out-Null
    Ctl setblock 6 125 2 "create:hose_pulley[facing=south]" | Out-Null
    Ctl setblock 8 125 2 "create:fluid_tank" | Out-Null
    Ctl setblock 7 125 2 "create:mechanical_pump[facing=east]" | Out-Null
    Ctl setblock 5 125 2 "create:creative_motor[facing=east]" | Out-Null
    Start-Sleep -Seconds 1; Stand 9.5 124 8.5; Aim 6.5 123 2.5; Start-Sleep -Milliseconds 400; Shot "01_sinking"
    Start-Sleep -Seconds 8; Shot "02_down"
    Ctl setblock 7 125 3 "create:cogwheel[axis=x]" | Out-Null
    Ctl setblock 6 125 3 "create:shaft[axis=x]" | Out-Null
    Ctl setblock 5 125 3 "create:creative_motor[facing=east]" | Out-Null
    Start-Sleep -Seconds 15; Shot "03_pumping"
    $wet = @(foreach ($x in 5..7) { foreach ($y in 120, 121) { foreach ($z in 1..3) { Name $x $y $z } } }) | Where-Object { $_ -eq "water" }
    Check "the pool goes down" ($wet.Count -lt 18) "$($wet.Count) of 18 cells left"
    Ctl save | Out-Null; Stop-Game; Start-Game; Start-Sleep -Seconds 3
    $script:floor = $null; Stand 9.5 124 8.5; Aim 6.5 123 2.5; Start-Sleep -Milliseconds 400; Shot "04_after_restart"
    Check "the hose is still there" ((State 6 125 2) -match "hose_pulley") (State 6 125 2)
}

Run-Tests { & "Test-$Part" }
