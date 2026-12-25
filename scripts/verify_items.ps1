# Shows 150 kinds of items on Depots, a belt and in filter slots of the real game, to look at.
# Only a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_items.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "items-verify"
if ($Build) { $out = Join-Path $out $Build }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "ItemsVerifyTemp"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Item drawing $(Get-Date -Format s)" | Set-Content $log
function Note($text) { Write-Host $text; Add-Content $log $text }
if ($Build) {
    $name = $Build
} else {
    # The launcher reports on stderr too, which Windows PowerShell would treat as an error.
    $ErrorActionPreference = "Continue"
    $result = & $Launcher native-build $repo --instance create --version $Version --trust-native-code 2>&1 | Out-String
    $ErrorActionPreference = "Stop"
    Add-Content $log $result
    if ($result -notmatch "(native-c666da0-[0-9a-f]+) built") { Write-Host $result; throw "Build failed, see $log" }
    $name = $Matches[1]
}
$game = "$versions\$name\horizon-client.exe"
Note "Using $name"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Set-Location $run
# Silent: the player may be watching or listening to something else.
$options = if (Test-Path "$run\options.txt") { @(Get-Content "$run\options.txt" | Where-Object { $_ -notmatch "^soundCategory_master:" }) } else { @() }
Set-Content "$run\options.txt" ($options + "soundCategory_master:0.0") -Encoding ascii
$socket = Join-Path $run "ctl.sock"
$started = Get-Date
$env:HORIZON_HOME = $instance

function Check($what, $ok, $found) { Note ("{0} {1}: {2}" -f $(if ($ok) { "PASS" } else { "FAIL" }), $what, $found) }

function Ctl {
    $ErrorActionPreference = "Continue"
    $reply = & $ctl --socket $socket @args 2>&1 | Out-String
    Add-Content $log "> $args`r`n$($reply.Trim())"
    $reply
}
# A window Windows has suspended draws nothing and takes no clicks: nothing seen after that counts.
function Shot($name) {
    $reply = Ctl screenshot (Join-Path $out "$name.png")
    if ($reply -match "no frame was drawn") { Note "FAIL window suspended at $name, run again"; throw "The game window was suspended" }
    Note "shot $name"
}
function Item($x, $y, $z, $id, $n) {
    Ctl command "summon minecraft:item $x $y $z {Item:{id:'$id',count:$n}}" | Out-Null
}
# Teleports onto an invisible block, so the player doesn't fall while it clicks.
$script:floor = $null
function Stand($x, $y, $z) {
    if ($script:floor) { Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:air | Out-Null }
    $script:floor = @([math]::Floor($x), [math]::Floor($y - 1), [math]::Floor($z))
    Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:barrier | Out-Null
    Ctl tp $x $y $z | Out-Null
    Start-Sleep -Milliseconds 300
}
function Click($x, $y, $z, $face) {
    Ctl look-at block $x $y $z $face | Out-Null
    Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 500
}
function Start-Game {
    $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The game did not launch, see $log" }
    $reply = Ctl wait-ready
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The world did not load, see $log" }
    Note ("in the world after {0:n0} s" -f ((Get-Date) - $started).TotalSeconds)
}
function Stop-Game { Ctl quit | Out-Null
    $end = (Get-Date).AddSeconds(30)
    do { Start-Sleep -Milliseconds 500 } while ((Ctl status) -notmatch '"error"' -and (Get-Date) -lt $end)
    Start-Sleep -Seconds 2
 }

function Hold($item, $n) {
    Ctl command "clear @s" | Out-Null
    if ($n) {
        Ctl give $item $n | Out-Null
        for ($i = 0; $i -lt 10 -and (Ctl select $item) -match '"error"'; $i++) { Start-Sleep -Milliseconds 200 }
    }
    Start-Sleep -Milliseconds 200
}

$sets = [ordered]@{
    "blocks" = "waxed_copper_block honeycomb_block copper_block oak_stairs oak_slab cobblestone_wall oak_fence oak_fence_gate stone_button lever " +
        "glass white_stained_glass red_stained_glass tinted_glass ice slime_block honey_block glass_pane iron_bars ladder " +
        "grass_block oak_leaves vine lily_pad cactus tnt furnace chest ender_chest trapped_chest " +
        "red_shulker_box shulker_box red_banner white_banner red_bed conduit decorated_pot skeleton_skull creeper_head dragon_head " +
        "player_head piglin_head copper_chest copper_golem_statue scaffolding anvil hopper cauldron lantern torch"
    "items" = "redstone redstone_torch repeater comparator apple bread wheat egg feather leather " +
        "bucket water_bucket lava_bucket milk_bucket glass_bottle potion splash_potion honey_bottle mushroom_stew cake " +
        "iron_sword iron_pickaxe bow crossbow trident shield spyglass compass clock fishing_rod " +
        "leather_boots leather_chestplate iron_helmet elytra saddle name_tag book enchanted_book map filled_map " +
        "diamond emerald ender_pearl blaze_rod bone string stick coal pig_spawn_egg firework_rocket"
    "create" = "create:wrench create:goggles create:shaft create:cogwheel create:large_cogwheel create:water_wheel create:large_water_wheel create:flywheel create:crushing_wheel create:mechanical_roller " +
        "create:blaze_burner create:empty_blaze_burner create:chain_conveyor create:copper_valve_handle create:belt_connector create:andesite_alloy create:brass_ingot create:brass_casing create:andesite_casing create:railway_casing " +
        "create:brass_funnel create:andesite_funnel create:brass_tunnel create:chute create:depot create:basin create:mechanical_press create:mechanical_mixer create:deployer create:mechanical_saw " +
        "create:blaze_cake create:builders_tea create:honey_bucket create:chocolate_bucket create:sand_paper create:precision_mechanism create:electron_tube create:potato_cannon create:extendo_grip create:linked_controller " +
        "create:fluid_tank create:fluid_pipe create:spout create:nixie_tube create:speedometer create:stock_link create:display_link create:filter minecraft:straw_bed create:minecart_coupling"
}

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    Start-Game
    Ctl time 6000 | Out-Null
    Ctl command "gamerule minecraft:send_command_feedback false" | Out-Null
    Ctl command "gamerule minecraft:advance_time false" | Out-Null
    Ctl command "gamerule minecraft:spawn_mobs false" | Out-Null
    Ctl fill -10 120 -12 34 132 14 minecraft:air | Out-Null
    Ctl fill -10 119 -12 34 119 14 minecraft:stone | Out-Null

    # Watching as a spectator: a player would pick things up and stand in the way.
    Ctl command "gamemode spectator" | Out-Null
    Ctl tp 4 128 10 | Out-Null
    Start-Sleep -Seconds 2

    # Ten in a row, five rows, the far row first.
    foreach ($set in $sets.Keys) {
        Ctl fill 0 120 -8 9 120 0 minecraft:air | Out-Null
        Ctl command "kill @e[type=minecraft:item]" | Out-Null
        $i = 0
        foreach ($id in ($sets[$set] -split " ")) {
            if ($id -notmatch ":") { $id = "minecraft:$id" }
            $x = $i % 10; $z = -8 + 2 * [math]::Floor($i / 10); $i++
            Ctl setblock $x 120 $z create:depot | Out-Null
            Item ($x + 0.5) 121.1 ($z + 0.5) $id 1
        }
        Start-Sleep -Milliseconds 1500
        $loose = Ctl command "execute if entity @e[type=minecraft:item,x=-1,y=119,z=-9,dx=12,dy=5,dz=12]"
        Check "every Depot of $set caught its item" ($loose -match "Test failed") $loose.Trim()
        # Close, two and a half columns of each half at a time, then all of it.
        foreach ($half in 0, 1) {
            foreach ($row in 0..4) {
                $z = -8 + 2 * $row
                Ctl tp (2.5 + 5 * $half) 120.6 ($z + 2.0) | Out-Null
                Ctl look-at (2.5 + 5 * $half) 121.0 ($z + 0.5) | Out-Null
                Start-Sleep -Milliseconds 250
                Shot "$($set)_row$($row)_$half"
            }
        }
    }

    Ctl command "gamemode survival" | Out-Null
    # A belt with a bit of everything, still first and then running.
    Ctl fill 0 120 -8 9 120 0 minecraft:air | Out-Null
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
    Stand 4 128 10
    foreach ($x in 0, 9) { Ctl setblock $x 120 2 "create:shaft[axis=z]" | Out-Null }
    Hold create:belt_connector 4
    foreach ($x in 0, 9) { Stand ($x + 0.5) 121 5; Ctl look-at block $x 120 2 | Out-Null; Start-Sleep -Milliseconds 300; Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 400 }
    Stand 4 128 10
    $x = 0
    foreach ($id in "chest", "water_bucket", "waxed_copper_block", "apple", "white_stained_glass", "potion", "red_bed", "iron_sword", "red_banner") { Item ($x + 0.5) 121.2 2.5 "minecraft:$id" 16; $x++ }
    Start-Sleep -Milliseconds 800
    Stand 3 122 5; Ctl look-at 3 121 2.5 | Out-Null; Start-Sleep -Milliseconds 300; Shot "belt_left"
    Stand 7 122 5; Ctl look-at 7 121 2.5 | Out-Null; Start-Sleep -Milliseconds 300; Shot "belt_right"

    # Basins, three items each.
    Stand 4 128 10
    $x = 0
    foreach ($ids in "chest,apple,water_bucket", "iron_sword,waxed_copper_block,redstone", "glass,stick,red_bed") {
        Ctl setblock $x 120 6 create:basin | Out-Null
        foreach ($id in $ids -split ",") { Item ($x + 0.5) 121.3 6.5 "minecraft:$id" 1; Start-Sleep -Milliseconds 300 }
        $x += 2
    }
    Start-Sleep -Milliseconds 700
    Stand 2.5 122 8.3; Ctl look-at 2.5 120.6 6.5 | Out-Null; Start-Sleep -Milliseconds 300; Shot "basins"

    # Filter slots of brass funnels.
    $x = 12
    foreach ($id in "minecraft:chest", "minecraft:water_bucket", "minecraft:oak_fence", "minecraft:white_stained_glass", "create:shaft", "minecraft:waxed_copper_block") {
        Ctl setblock $x 120 2 minecraft:stone | Out-Null
        Ctl setblock $x 120 3 "create:brass_funnel[facing=south]" | Out-Null
        Hold $id 1
        Stand ($x + 0.5) 120 6
        Ctl look-at ($x + 0.5) 120.8 3.4 | Out-Null; Start-Sleep -Milliseconds 300
        Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 300
        $x++
    }
    Ctl command "clear @s" | Out-Null
    Stand 13.5 121 5.5; Ctl look-at 13.5 120.7 3.5 | Out-Null; Start-Sleep -Milliseconds 300; Shot "filters_left"
    Stand 16.5 121 5.5; Ctl look-at 16.5 120.7 3.5 | Out-Null; Start-Sleep -Milliseconds 300; Shot "filters_right"
}
finally {
    Stop-Game
    Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
