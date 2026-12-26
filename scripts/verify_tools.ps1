# Mechanical Drills, Saws, Harvesters, Ploughs and Deployers that work while a Mechanical Piston or a bearing carries them.
#
#   ... -Build native-c666da0-0123456789ab -Part drill   # the parts can run at the same time
param(
    [string]$Build = "",
    [ValidateSet("drill", "field", "saw", "place", "punch")][string]$Part = "drill",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$Suite = "tools"
$Left = @{ drill = 20; field = 500; saw = 980; place = 20; punch = 500 }[$Part]
. "$PSScriptRoot\verify_common.ps1"

function Name($x, $y, $z) { (State $x $y $z) -replace "minecraft:|create:|\[.*", "" }
function Row($from, $to, $y, $z) { ($from..$to | ForEach-Object { Name $_ $y $z }) -join " " }
function Freeze { Ctl command "tick freeze" | Out-Null }
function Thaw { Ctl command "tick unfreeze" | Out-Null; Start-Sleep -Milliseconds 300 }
function Motor($on, $x, $y, $z, $facing) {
    Ctl setblock $x $y $z $(if ($on) { "create:creative_motor[facing=$facing]" } else { "minecraft:air" }) | Out-Null
}
# A sticky piston at 6, y, 2 that pushes east, with its motors north (in) and south (out) of it.
function Piston($y, $poles) {
    Ctl setblock 6 $y 2 "create:sticky_mechanical_piston[axis_along_first=false,facing=east,state=retracted]" | Out-Null
    Ctl fill (6 - $poles) $y 2 5 $y 2 "create:piston_extension_pole[facing=east]" | Out-Null
}
function Chest($x, $y, $z) { (Ctl container $x $y $z) -replace ",null", "" -replace "\s+", " " }
# The structure moves and comes to rest: a piston that is out.
function Wait-Out($y, $seconds) {
    $end = (Get-Date).AddSeconds($seconds)
    while ((State 6 $y 2) -notmatch "state=extended" -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 300 }
    Check "the piston gets there" ((State 6 $y 2) -match "state=extended") (State 6 $y 2)
}

function Test-Drill {
    Piston 121 4
    Ctl setblock 7 121 2 minecraft:slime_block | Out-Null
    Ctl setblock 7 122 2 minecraft:chest | Out-Null
    Ctl setblock 8 121 2 "create:mechanical_drill[facing=east]" | Out-Null
    Ctl setblock 9 121 2 minecraft:cobblestone | Out-Null
    Ctl setblock 10 120 2 minecraft:stone | Out-Null
    foreach ($y in 121..123) { Ctl setblock 10 $y 2 minecraft:sand | Out-Null }
    Ctl setblock 11 121 2 minecraft:oak_planks | Out-Null
    Stand 9.0 124 7.5; Hold minecraft:stick 0; Aim 9.5 121.5 2.5; Start-Sleep -Milliseconds 400; Shot "01_ready"
    Freeze; Motor $true 6 121 3 north; Step 40; Shot "02_cobblestone"
    Check "it is held up by the first block" ((Name 9 121 2) -eq "cobblestone") (Row 6 12 121 2)
    # A saved world goes on in the middle of a block.
    Ctl save | Out-Null; Stop-Game; Start-Game; Start-Sleep -Milliseconds 2500
    $script:floor = $null; Stand 9.0 124 7.5; Aim 9.5 121.5 2.5; Start-Sleep -Milliseconds 400; Shot "03_after_restart"
    Freeze; Note "after a restart: $(Row 6 12 121 2)"; Step 40; Shot "04_further"; Thaw
    Wait-Out 121 40; Shot "05_out"
    Check "it went through everything" ((Row 11 12 121 2) -eq "slime_block mechanical_drill") (Row 6 13 121 2)
    Check "the sand is gone too" ((Name 10 122 2) -ne "sand" -and (Name 10 123 2) -ne "sand") "$(Name 10 122 2) $(Name 10 123 2)"
    $held = Chest 11 122 2
    Check "all three blocks of sand" ($held -match '"count":3,"item":"minecraft:sand"') $held
    foreach ($i in "cobblestone", "sand", "oak_planks") { Check "the chest has $i" ($held -match $i) $held }
    Check "nothing lies around" ((Drops) -notmatch "cobblestone|sand|planks") (Drops)
    Motor $false 6 121 3

    # Obsidian takes long, bedrock stops it; what stands in front is hurt.
    Clear-Deck; Piston 121 3
    Ctl setblock 7 121 2 "create:mechanical_drill[facing=east]" | Out-Null
    Ctl command "summon minecraft:pig 9.5 121 2.5 {NoAI:1b,PersistenceRequired:1b,Health:2.0f}" | Out-Null
    Ctl setblock 10 121 2 minecraft:bedrock | Out-Null; Stand 9.0 124 7.5; Aim 9.5 121.5 2.5
    Motor $true 6 121 3 north; Start-Sleep -Milliseconds 6000; Shot "06_bedrock"
    $pigs = (Ctl entities 40 pig) -replace "\s+", " "
    Check "the drill kills a weak pig" ($pigs -match '"entities":\[\]') $pigs.Substring(0, [Math]::Min(200, $pigs.Length))
    Check "bedrock stops it" ((Name 9 121 2) -eq "mechanical_drill" -and (Name 10 121 2) -eq "bedrock") (Row 6 11 121 2)
}

function Test-Field {
    # Three lanes below a beam of slime: leaves and plants, wheat, and a field to plough.
    Ctl fill 8 120 0 15 120 4 minecraft:stone | Out-Null
    Ctl fill 9 121 1 14 121 3 minecraft:dirt | Out-Null
    Ctl fill 9 121 2 14 121 2 "minecraft:farmland[moisture=7]" | Out-Null
    foreach ($x in 10, 13) { Ctl setblock $x 122 2 "minecraft:wheat[age=7]" | Out-Null }
    Ctl setblock 11 122 2 "minecraft:wheat[age=3]" | Out-Null
    Ctl setblock 10 122 1 "minecraft:oak_leaves[persistent=true]" | Out-Null
    Ctl setblock 11 122 1 "minecraft:sweet_berry_bush[age=3]" | Out-Null
    Ctl setblock 12 122 1 minecraft:poppy | Out-Null
    Ctl setblock 11 122 3 minecraft:short_grass | Out-Null
    Ctl setblock 12 122 3 "minecraft:snow[layers=2]" | Out-Null
    Piston 123 4
    Ctl fill 8 123 1 8 123 3 minecraft:slime_block | Out-Null; Ctl setblock 7 123 2 minecraft:slime_block | Out-Null
    Ctl fill 8 122 1 8 122 3 minecraft:oak_planks | Out-Null
    Ctl setblock 7 124 2 minecraft:chest | Out-Null
    # By hand: on the side of a block, and beside another one.
    Stand 10.5 124 5.8; Hold create:mechanical_plough 1; Aim 9.0 122.5 3.5; Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 400
    Check "a plough goes on the side" ((State 9 122 3) -match "mechanical_plough\[facing=east") (State 9 122 3)
    foreach ($z in 1, 2) { Ctl setblock 9 122 $z "create:mechanical_harvester[facing=east,waterlogged=false]" | Out-Null }
    Ctl setblock 9 122 3 "create:mechanical_plough[facing=east,waterlogged=false]" | Out-Null
    Hold create:mechanical_harvester 1; Stand 14.5 122 5.5; Aim 14.5 121 6.6; Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 300
    Note "on the open ground, where nothing holds it: $(Name 14 120 6) $(Name 14 121 6)"
    Hold minecraft:stick 0; Stand 10.5 125 7.5; Aim 10.0 122 2.5; Start-Sleep -Milliseconds 400; Shot "01_ready"
    Freeze; Motor $true 6 123 3 north; Step 45; Shot "02_moving"; Step 20; Shot "03_further"; Step 30; Shot "04_further"
    Thaw; Wait-Out 123 30; Shot "05_out"
    Note "wheat: $((10..13 | ForEach-Object { State $_ 122 2 }) -join ' ')"
    Check "ripe wheat is planted again" ((State 10 122 2) -match "wheat\[age=0") (State 10 122 2)
    Check "young wheat stays" ((State 11 122 2) -match "wheat\[age=[3-5]") (State 11 122 2)
    Check "leaves are cut" ((Name 10 122 1) -eq "air") (State 10 122 1)
    Check "a bush keeps its stem" ((State 11 122 1) -match "sweet_berry_bush\[age=1") (State 11 122 1)
    Check "the ground is tilled" ((Name 10 121 3) -eq "farmland") (Row 9 14 121 3)
    Check "grass and snow are gone" ((Name 11 122 3) -eq "air" -and (Name 12 122 3) -ne "snow") (Row 9 14 122 3)
    $held = Chest 11 124 2
    foreach ($i in '"minecraft:wheat"|minecraft:wheat[^_]', "wheat_seeds", "oak_leaves", "sweet_berries", "poppy", "snowball") { Check "the chest has $i" ($held -match $i) $held }
    Motor $false 6 123 3; Motor $true 6 123 1 south; Start-Sleep -Milliseconds 7500; Shot "06_back"
    Check "nothing happens on the way back" ((State 11 122 2) -match "wheat\[age=[3-5]") (Row 9 14 122 2)
}

function Test-Saw {
    Piston 121 3
    Ctl setblock 7 121 2 minecraft:slime_block | Out-Null
    Ctl setblock 7 122 2 minecraft:barrel | Out-Null
    Ctl setblock 8 121 2 "create:mechanical_saw[axis_along_first=false,facing=east,flipped=false]" | Out-Null
    Ctl fill 9 124 1 11 125 3 "minecraft:oak_leaves[distance=1]" | Out-Null
    Ctl fill 10 121 2 10 125 2 minecraft:oak_log | Out-Null
    Stand 10.0 124 9.5; Hold minecraft:stick 0; Aim 9.5 122.5 2.5; Start-Sleep -Milliseconds 400; Shot "01_ready"
    Freeze; Motor $true 6 121 3 north; Step 40; Shot "02_cutting"; Thaw
    Wait-Out 121 40; Shot "03_felled"
    Check "the tree is down" ((Name 10 123 2) -eq "air" -and (Name 10 125 2) -eq "air") "$(Name 10 123 2) $(Name 10 125 2)"
    $held = Chest 10 122 2
    Check "the barrel has the logs" ($held -match "oak_log") $held

    # In the middle of a bearing it works on what is in front, over and over.
    Clear-Deck
    Ctl setblock 6 121 2 "create:mechanical_bearing[facing=up]" | Out-Null
    Ctl setblock 6 122 2 "create:mechanical_drill[facing=up]" | Out-Null
    Ctl setblock 6 123 2 minecraft:cobblestone | Out-Null
    Ctl setblock 6 120 2 "create:creative_motor[facing=up]" | Out-Null
    Stand 8.5 123 6.5; Aim 6.5 122.5 2.5; Start-Sleep -Milliseconds 300; Ctl setblock 6 119 2 minecraft:stone | Out-Null
    Hold minecraft:stick 0; Use 6.5 121.3 3.0; Start-Sleep -Milliseconds 1500; Shot "04_bearing"
    Start-Sleep -Milliseconds 6000
    Note "above the drill: $(Name 6 123 2), bearing: $(State 6 121 2), drill: $(Name 6 122 2)"
    if ((Name 6 123 2) -eq "cobblestone") {
        Ctl setblock 6 120 2 "create:creative_motor[facing=down]" | Out-Null; Start-Sleep -Milliseconds 6000
        Note "turning the other way: $(Name 6 123 2)"
    }
    Check "it breaks what is above" ((Name 6 123 2) -eq "air") (Name 6 123 2)
    Ctl setblock 6 123 2 minecraft:cobblestone | Out-Null; Start-Sleep -Milliseconds 6000
    Check "and the next block" ((Name 6 123 2) -eq "air") (Name 6 123 2); Shot "05_again"
}

function Put($x, $y, $z, $slot, $item, $count = 1) { Ctl command "item replace block $x $y $z container.$slot with $item $count" | Out-Null }

function Test-Place {
    # Looks down, two above the floor it lays.
    Piston 123 4
    Ctl setblock 7 123 2 minecraft:slime_block | Out-Null
    Ctl setblock 7 124 2 minecraft:chest | Out-Null
    Put 7 124 2 3 minecraft:oak_planks 20
    Ctl setblock 7 122 2 "create:deployer[facing=down,axis_along_first=true]" | Out-Null
    Ctl setblock 9 120 2 minecraft:stone | Out-Null
    Stand 9.0 123 8.5; Hold minecraft:stick 0; Aim 9.5 121.5 2.5; Start-Sleep -Milliseconds 400; Shot "01_ready"
    Freeze; Motor $true 6 123 3 north
    foreach ($n in 1..4) { Step 9; Shot "02_moving_$n" }
    Note "so far: $(Row 7 12 120 2)"
    Ctl save | Out-Null; Stop-Game; Start-Game; Start-Sleep -Milliseconds 2500
    $script:floor = $null; Stand 9.0 123 8.5; Aim 9.5 121.5 2.5; Start-Sleep -Milliseconds 400; Shot "03_after_restart"
    Thaw; Wait-Out 123 30; Shot "04_out"
    Check "it lays a row of planks around the stone" ((Row 7 12 120 2) -eq "oak_planks oak_planks stone oak_planks oak_planks air") (Row 7 12 120 2)
    Check "from the chest" ((Chest 11 124 2) -match '"count":1[56],"item":"minecraft:oak_planks"') (Chest 11 124 2)
    Check "it is a Deployer again" ((Name 11 122 2) -eq "deployer") (State 11 122 2)
    Motor $false 6 123 3; Motor $true 6 123 1 south; Start-Sleep -Milliseconds 7500; Shot "05_back"
    Note "back: $(Name 7 122 2), chest $(Chest 7 124 2), row $(Row 7 12 120 2)"
}

function Test-Punch {
    Piston 121 4
    Ctl setblock 7 121 2 minecraft:slime_block | Out-Null
    Ctl setblock 7 122 2 minecraft:chest | Out-Null
    Put 7 122 2 0 minecraft:iron_pickaxe
    Ctl setblock 8 121 2 "create:deployer[facing=east,axis_along_first=true]" | Out-Null
    Hold create:wrench 1; Stand 8.9 121 4.6; Aim 8.88 121.5 2.6875; Start-Sleep -Milliseconds 300; Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 300
    foreach ($x in 11, 12) { Ctl setblock $x 121 2 minecraft:stone | Out-Null }
    Ctl command "summon minecraft:pig 13.5 121 2.5 {NoAI:1b,PersistenceRequired:1b,Health:1.0f}" | Out-Null
    Stand 10.0 123 7.5; Hold minecraft:stick 0; Aim 10.5 121.5 2.5; Start-Sleep -Milliseconds 400; Shot "01_ready"
    Freeze; Motor $true 6 121 3 north; Step 30; Shot "02_mining_1"; Step 12; Shot "02_mining_2"
    Note "held up: $(Row 6 14 121 2)"; Step 30; Shot "02_mining_3"; Thaw
    Wait-Out 121 60; Shot "03_out"
    Check "the way is clear" ((Row 11 13 121 2) -eq "slime_block deployer air") (Row 6 14 121 2)
    $held = Chest 11 122 2
    Check "the chest has the cobblestone" ($held -match '"count":2,"item":"minecraft:cobblestone"') $held
    Check "and what the pig dropped" ($held -match "porkchop") $held
    Check "the pickaxe stays in its hand" ($held -notmatch "pickaxe") $held
    Check "nothing lies around" ((Drops) -notmatch "cobblestone|porkchop|pickaxe") (Drops)
    Hold minecraft:stick 0; Stand 12.6 121 4.6; Aim 12.88 121.5 2.6875; Start-Sleep -Milliseconds 400; Shot "04_holds_it"
}

Run-Tests { & "Test-$Part" }
