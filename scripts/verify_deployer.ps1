# Drives the real game through the Deployer (using, placing, punching, fist bumps, belts, Depots,
# funnels, filter, drawing, saving) and saves screenshots plus a log. Only a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_deployer.ps1 -Build native-c666da0-...
# The parts run side by side, each in its own game, world and folder.
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "use", "punch", "belt", "look", "assembly", "unfinished")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "deployer-verify\$Tag"
$parts = "use", "punch", "belt", "look", "assembly", "unfinished"
if (-not $Part) {
    $children = foreach ($p in $parts) {
        Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList "-ExecutionPolicy Bypass -File `"$PSCommandPath`" -Build $Build -Tag $Tag -Part $p"
    }
    $children | Wait-Process
    foreach ($p in $parts) {
        Write-Host "== $p"
        Get-Content "$out\$p\log.txt" | Where-Object { $_ -match "^(PASS|FAIL|note)" }
    }
    Write-Host "Screenshots and logs are in $out"
    exit
}
$out = Join-Path $out $Part
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$game = "$versions\$Build\horizon-client.exe"
$world = "DeployerVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Deployer verification $(Get-Date -Format s), $Build" | Set-Content $log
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
}
$script:floor = $null
function Stand($x, $y, $z) {
    if ($script:floor) { Do-Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:air }
    $script:floor = @([math]::Floor($x), ($y - 1), [math]::Floor($z))
    Do-Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:barrier
    Do-Ctl tp $x $y $z
    Start-Sleep -Milliseconds 300
}
function Is($what, $x, $y, $z, $pattern) {
    $state = (Ctl block $x $y $z).Trim()
    $verdict = if ($state -match $pattern) { "PASS" } else { "FAIL" }
    Note "$verdict ${what}: $state"
}
# A command that succeeds puts gold at a marker.
$script:marker = 0
function Test($what, $condition) {
    $script:marker++
    Do-Ctl setblock $marker 119 30 minecraft:stone
    Do-Ctl command "execute $condition run setblock $marker 119 30 minecraft:gold_block"
    Do-Ctl wait 3
    $ok = (Ctl block $marker 119 30) -match "gold_block"
    Note "$(if ($ok) { 'PASS' } else { 'FAIL' }) $what"
}
function Hold($item, $count = 1) {
    Do-Ctl command "item replace entity @s hotbar.0 with $item $count"
    Do-Ctl wait 2
    Do-Ctl select 1
}
# Right-clicks the hand of a Deployer that faces down, from the south.
function Fill-Down($x, $y, $z, $item, $count = 1) {
    Hold $item $count
    Stand ($x + 0.5) ($y - 1) ($z + 2.6)
    Do-Ctl look-at ($x + 0.5) ($y + 0.12) ($z + 0.6875)
    Start-Sleep -Milliseconds 250
    Do-Ctl mouse right click; Do-Ctl wait 3
}

try {
    $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
    if ($LASTEXITCODE -ne 0) { throw "The game did not launch, see $log" }
    $reply = Ctl wait-ready
    if ($LASTEXITCODE -ne 0) { throw "The world did not load, see $log" }
    Do-Ctl time 6000
    Do-Ctl fill -8 119 -8 24 119 30 minecraft:stone
    Do-Ctl fill -8 120 -8 24 134 14 minecraft:air
    Do-Ctl fill -8 120 15 24 134 30 minecraft:air
    Do-Ctl tp 5.5 120 5.5
    Do-Ctl command "gamemode creative"
    Do-Ctl command "gamerule minecraft:send_command_feedback false"
    Do-Ctl command "gamerule minecraft:spawn_mobs false"
    Do-Ctl command "item replace entity @s armor.head with create:goggles"

    if ($Part -eq "use") {
        # One motor turns the whole row through the Deployers' shafts. Targets are at y 120.
        foreach ($x in 1..17) {
            $what = if ($x % 2) { "create:deployer[facing=down,axis_along_first=true]" } else { "create:shaft[axis=x]" }
            Do-Ctl setblock $x 122 2 $what
        }
        # Glass keeps the fluids in.
        foreach ($g in 7, 15) { foreach ($c in @(-1, 0), @(1, 0), @(0, -1), @(0, 1)) { Do-Ctl setblock ($g + $c[0]) 120 (2 + $c[1]) minecraft:glass } }
        Do-Ctl setblock 3 120 2 minecraft:dirt; Do-Ctl setblock 3 119 2 minecraft:dirt
        Do-Ctl setblock 5 120 2 "minecraft:lever[face=floor,facing=north,powered=false]"
        Do-Ctl setblock 9 119 2 minecraft:netherrack
        Do-Ctl setblock 13 119 2 "minecraft:farmland[moisture=7]"; Do-Ctl setblock 13 120 2 "minecraft:wheat[age=0]"
        Do-Ctl setblock 15 119 2 minecraft:air
        Do-Ctl setblock 17 120 2 minecraft:copper_ore
        Fill-Down 1 122 2 minecraft:oak_planks 5
        Fill-Down 3 122 2 create:andesite_alloy 2
        Do-Ctl setblock 3 120 2 minecraft:stripped_oak_log
        Fill-Down 7 122 2 minecraft:water_bucket
        Fill-Down 9 122 2 minecraft:flint_and_steel
        Fill-Down 11 122 2 minecraft:shears
        Fill-Down 13 122 2 minecraft:bone_meal 64
        Fill-Down 15 122 2 minecraft:lava_bucket
        Fill-Down 17 122 2 minecraft:cobblestone 3
        Do-Ctl command 'summon minecraft:sheep 11.5 120 2.5 {NoAI:1b}'
        Do-Ctl select 9
        Stand 9.5 124 11.5; Do-Ctl look-at 9.0 120.8 2.5; Start-Sleep -Milliseconds 400; Shot "01_filled"
        Do-Ctl setblock 0 122 2 "create:creative_motor[facing=east]"
        foreach ($n in 1..6) { Do-Ctl wait 9; Shot "02_stroke_$n" }
        Do-Ctl wait 40; Shot "03_after"
        Is "planks placed" 1 120 2 "oak_planks"
        Is "stripped log + alloy = casing" 3 120 2 "andesite_casing"
        Is "fire lit" 9 120 2 "minecraft:fire"
        Is "wheat grown" 13 120 2 'age"?[=:] ?"?[2-7]'
        Is "lava poured with nothing below" 15 120 2 "lava"
        Is "copper ore kept" 17 120 2 "copper_ore"
        Test "sheep sheared" "if entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:sheep,nbt={Sheared:1b}]"
        Test "no wool on the ground" "unless entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:item]"
        $seen = foreach ($n in 1..12) { Do-Ctl wait 13; (Ctl block 5 120 2) -match "powered`"?[=:] ?`"?true" }
        Note "$(if ($seen -contains $true -and $seen -contains $false) { 'PASS' } else { 'FAIL' }) lever flips: $seen"
        $seen = foreach ($n in 1..12) { Do-Ctl wait 13; (Ctl block 7 120 2) -match "water" }
        Note "$(if ($seen -contains $true -and $seen -contains $false) { 'PASS' } else { 'FAIL' }) water is poured and scooped up: $seen"
        Shot "04_later"
        # Exactly one plank per placement.
        Do-Ctl setblock 1 120 2 minecraft:air; Do-Ctl wait 160
        Is "placed again" 1 120 2 "oak_planks"
        Do-Ctl setblock 0 122 2 minecraft:air; Do-Ctl wait 5
        Do-Ctl command "clear @s"
        Do-Ctl command "item replace entity @s armor.head with create:goggles"
        Do-Ctl select 1
        Stand 1.5 121 4.6; Do-Ctl look-at 1.5 122.12 2.6875; Start-Sleep -Milliseconds 400; Shot "05_goggles"
        Do-Ctl mouse right click; Do-Ctl wait 4
        Test "three of five planks left" "if items entity @s hotbar.* minecraft:oak_planks[minecraft:count=3]"
        # A redstone signal stops it.
        Do-Ctl setblock 1 123 2 minecraft:redstone_block; Do-Ctl setblock 1 120 2 minecraft:air
        Fill-Down 1 122 2 minecraft:oak_planks 5
        Do-Ctl setblock 0 122 2 "create:creative_motor[facing=east]"; Do-Ctl wait 160
        Is "locked by redstone" 1 120 2 "minecraft:air"
        Do-Ctl setblock 1 123 2 minecraft:air; Do-Ctl wait 120
        Is "released" 1 120 2 "oak_planks"
        Stand 9.5 124 11.5; Do-Ctl look-at 9.0 120.8 2.5; Start-Sleep -Milliseconds 400; Shot "06_end"
    }

    if ($Part -eq "punch") {
        # Mining, killing, and two facing each other four blocks apart.
        foreach ($x in 1, 3) { Do-Ctl setblock $x 122 2 "create:deployer[facing=down,axis_along_first=true]" }
        Do-Ctl setblock 2 122 2 "create:shaft[axis=x]"
        Do-Ctl setblock 1 120 2 minecraft:stone
        Do-Ctl setblock 8 121 2 "create:deployer[facing=east,axis_along_first=true]"
        Do-Ctl setblock 12 121 2 "create:deployer[facing=west,axis_along_first=true]"
        Do-Ctl setblock 8 120 2 "create:creative_motor[facing=up]"; Do-Ctl setblock 12 120 2 "create:creative_motor[facing=up]"
        # The wrench on the hand changes the mode, before power reaches them.
        Do-Ctl setblock 8 120 2 minecraft:air; Do-Ctl setblock 12 120 2 minecraft:air
        Fill-Down 1 122 2 minecraft:iron_pickaxe
        Fill-Down 3 122 2 minecraft:diamond_sword
        foreach ($x in 1, 3) { Fill-Down $x 122 2 create:wrench }
        Hold create:wrench
        Stand 8.9 121 4.6; Do-Ctl look-at 8.88 121.5 2.6875; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 3
        Stand 12.1 121 4.6; Do-Ctl look-at 12.12 121.5 2.6875; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 3
        Shot "00_wrenched"
        Is "mode change keeps the block" 1 122 2 "facing`"?[=:] ?`"?down"
        Do-Ctl command 'summon minecraft:chicken 3.5 120 2.5 {NoAI:1b,Health:40f}'
        Do-Ctl command 'summon minecraft:pig 3.5 120 2.5 {NoAI:1b}'
        Do-Ctl select 9
        Stand 2.5 121 6.5; Do-Ctl look-at 2.5 121.2 2.5; Start-Sleep -Milliseconds 300; Shot "01_ready"
        Do-Ctl setblock 0 122 2 "create:creative_motor[facing=east]"
        $broken = 0
        foreach ($n in 1..24) {
            Do-Ctl wait 14; if ($n -le 14) { Shot "02_mining_$n" }
            if ((Ctl block 1 120 2) -match "minecraft:air") { $broken = $n; break }
        }
        Note "note stone gone after $($broken * 14) ticks"
        Is "stone mined" 1 120 2 "minecraft:air"
        Do-Ctl wait 260; Shot "03_after"
        # The chicken's drops fill the Deployer, so it lets the pig live.
        Test "chicken dead, pig spared" "unless entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:chicken] if entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:pig]"
        Test "nothing dropped" "unless entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:item]"
        Test "no experience" "unless entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:experience_orb]"
        # The overflow blocks it until it is taken out.
        Do-Ctl setblock 1 120 2 minecraft:dirt; Do-Ctl wait 200
        Is "full Deployer rests" 1 120 2 "dirt"
        Stand 1.5 121 4.6; Do-Ctl look-at 1.5 122.12 2.6875; Start-Sleep -Milliseconds 400; Shot "04_full_goggles"
        Do-Ctl setblock 1 122 4 minecraft:chest
        Do-Ctl setblock 1 122 3 "create:andesite_funnel[facing=north,extracting=false]"
        Do-Ctl wait 5
        Do-Ctl setblock 1 122 3 minecraft:air; Do-Ctl setblock 1 122 4 minecraft:air
        Do-Ctl setblock 1 121 3 minecraft:chest
        Do-Ctl setblock 1 122 3 minecraft:air
        Do-Ctl setblock 1 122 1 "create:andesite_funnel[facing=north,extracting=true]"
        Do-Ctl wait 60
        Test "funnel drops the cobblestone" "if entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:item,nbt={Item:{id:\`"minecraft:cobblestone\`"}}]"
        Shot "05_funnel"
        # Fist bump.
        Do-Ctl setblock 8 120 2 "create:creative_motor[facing=up]"; Do-Ctl setblock 12 120 2 "create:creative_motor[facing=up]"
        Stand 10.5 121 7.5; Do-Ctl look-at 10.5 121.5 2.5
        foreach ($n in 1..12) { Do-Ctl wait 5; Shot "06_bump_$n" }
    }

    if ($Part -eq "belt") {
        # A belt along X, four Deployers over it on one shaft line.
        Do-Ctl setblock 1 120 2 "create:shaft[axis=z]"; Do-Ctl setblock 9 120 2 "create:shaft[axis=z]"
        Do-Ctl give create:belt_connector 16
        foreach ($x in 1, 9) {
            Stand ($x + 0.5) 121 5.0
            Do-Ctl select create:belt_connector
            Do-Ctl look-at block $x 120 2; Start-Sleep -Milliseconds 300
            Do-Ctl mouse right click; Start-Sleep -Milliseconds 400
        }
        Do-Ctl setblock 4 122 2 "create:deployer[facing=down,axis_along_first=true]"
        Do-Ctl setblock 7 122 2 "create:deployer[facing=down,axis_along_first=true]"
        foreach ($x in 5, 6) { Do-Ctl setblock $x 122 2 "create:shaft[axis=x]" }
        Fill-Down 4 122 2 minecraft:oak_planks 8
        Fill-Down 7 122 2 minecraft:oak_planks 8
        # A Depot with rose quartz under sandpaper, one with copper under a honeycomb block.
        Do-Ctl setblock 13 122 2 "create:deployer[facing=down,axis_along_first=true]"
        Do-Ctl setblock 15 122 2 "create:deployer[facing=down,axis_along_first=true]"
        Do-Ctl setblock 14 122 2 "create:shaft[axis=x]"; Do-Ctl setblock 12 122 2 "create:creative_motor[facing=east]"
        Fill-Down 13 122 2 create:sand_paper
        Fill-Down 15 122 2 minecraft:honeycomb_block
        foreach ($d in @(13, "create:rose_quartz"), @(15, "minecraft:copper_block")) {
            Do-Ctl setblock $d[0] 120 2 create:depot
            Hold $d[1] 3
            Stand ($d[0] + 0.5) 121 5.0; Do-Ctl look-at ($d[0] + 0.5) 120.875 2.9; Start-Sleep -Milliseconds 300
            Do-Ctl mouse right click; Do-Ctl wait 3
        }
        Do-Ctl select 9
        Stand 14.5 122 6.5; Do-Ctl look-at 14.5 121 2.5; Start-Sleep -Milliseconds 300
        foreach ($n in 1..6) { Shot "01_depot_$n"; Do-Ctl wait 18 }
        Do-Ctl wait 120; Shot "02_depot_done"
        # Shafts ride under both: cogwheel, then large cogwheel, one at a time.
        Do-Ctl setblock 3 122 2 "create:creative_motor[facing=east]"
        Do-Ctl setblock 1 120 3 "create:creative_motor[facing=north]"
        Do-Ctl wait 5
        $x0 = 2.5
        Do-Ctl command "summon minecraft:item $x0 121.2 2.5 {Item:{id:\`"create:shaft\`",count:3},Motion:[0.0,0.0,0.0]}"
        Stand 5.5 123 7.5; Do-Ctl look-at 5.5 121 2.5; Start-Sleep -Milliseconds 200
        foreach ($n in 1..16) { Shot "03_belt_$('{0:d2}' -f $n)"; Do-Ctl wait 15 }
        Do-Ctl wait 200; Shot "04_belt_end"
        Test "large cogwheels at the end" "if entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:item,nbt={Item:{id:\`"create:large_cogwheel\`"}}]"
        # Take the hands back: what is left of 8 planks after 3 shafts.
        Do-Ctl setblock 3 122 2 minecraft:air; Do-Ctl command "clear @s"; Do-Ctl select 1
        foreach ($x in 4, 7) {
            Stand ($x + 0.5) 121 4.6; Do-Ctl look-at ($x + 0.5) 122.12 2.6875; Start-Sleep -Milliseconds 300
            Do-Ctl mouse right click; Do-Ctl wait 4
            Test "five planks left at $x" "if items entity @s hotbar.* minecraft:oak_planks[minecraft:count=5]"
            Do-Ctl command "clear @s"
        }
        # A chest feeds one through a funnel; its filter only lets dirt in.
        Do-Ctl setblock 5 124 9 "create:deployer[facing=down,axis_along_first=true]"
        Do-Ctl setblock 5 125 9 "create:andesite_funnel[facing=up,extracting=false]"
        Hold minecraft:dirt 1
        Stand 5.5 123 11.6; Do-Ctl look-at 5.5 124.62 10.0; Start-Sleep -Milliseconds 400; Shot "05_filter_aimed"
        Do-Ctl mouse right click; Do-Ctl wait 6; Shot "06_filter_set"
        $drop = 'summon minecraft:item 5.5 125.6 9.5 {{Item:{{id:\"{0}\",count:{1}}},Motion:[0.0,0.0,0.0]}}'
        Do-Ctl command ($drop -f "minecraft:stone", 2); Do-Ctl wait 25
        Test "the filter keeps stone out" "if entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:item,nbt={Item:{id:\`"minecraft:stone\`"}}]"
        Do-Ctl command "kill @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:item]"
        Do-Ctl command ($drop -f "minecraft:dirt", 2); Do-Ctl wait 25
        Test "and lets dirt in" "unless entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:item]"
        Shot "07_fed"
    }

    if ($Part -eq "look") {
        # Every facing with both shaft axes, in the three hand poses.
        $x = 0
        foreach ($f in "north", "south", "east", "west", "up", "down") {
            foreach ($a in "true", "false") {
                $z = if ($a -eq "true") { 2 } else { 6 }
                Do-Ctl setblock $x 121 $z "create:deployer[facing=$f,axis_along_first=$a]"
            }
            $x += 3
        }
        Stand 7.5 125 12.5; Do-Ctl look-at 7.5 121 4.0; Start-Sleep -Milliseconds 400; Shot "01_facings"
        # Held items on display, from below and in the fist.
        foreach ($i in @(1, "minecraft:diamond_pickaxe", 0), @(3, "minecraft:diamond_pickaxe", 1), @(5, "minecraft:bricks", 0), @(7, "minecraft:bricks", 1), @(9, "minecraft:bucket", 0)) {
            Do-Ctl setblock $i[0] 122 10 "create:deployer[facing=down,axis_along_first=true]"
            Fill-Down $i[0] 122 10 $i[1]
            if ($i[2]) { Fill-Down $i[0] 122 10 create:wrench }
        }
        Do-Ctl select 9
        Stand 3.5 121 13.6; Do-Ctl look-at 3.5 121.8 10.5; Start-Sleep -Milliseconds 400; Shot "02_held"
        Stand 8.0 121 13.6; Do-Ctl look-at 7.5 121.8 10.5; Start-Sleep -Milliseconds 400; Shot "03_held"
        # An upward one at rest shows its item.
        Do-Ctl setblock 12 120 10 "create:deployer[facing=up,axis_along_first=true]"
        Hold minecraft:diamond_pickaxe
        Stand 12.5 121 13.0; Do-Ctl look-at 12.5 120.88 10.6875; Start-Sleep -Milliseconds 300
        Do-Ctl mouse right click; Do-Ctl wait 4; Do-Ctl select 9; Shot "04_display"
        # Placing by hand, the helper, the wrench on the body.
        Do-Ctl fill -8 120 -8 24 134 14 minecraft:air
        Hold create:deployer 4
        Stand 5.5 120 5.5; Do-Ctl look-at 5.5 120 2.9; Start-Sleep -Milliseconds 300
        Do-Ctl mouse right click; Do-Ctl wait 5
        Shot "05_placed"; Is "placed facing the player" 5 120 2 "facing=south"
        Do-Ctl look-at 5.95 120.3 3.0; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 5
        Shot "06_beside"; Note "note beside: $((Ctl blocks 3 120 0 8 121 4).Trim() -replace '\s+', ' ')"
        Hold create:wrench
        Do-Ctl look-at 5.2 120.3 3.0; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 5
        Shot "07_turned"; Note "note turned: $((Ctl block 5 120 2).Trim())"
        # Application by hand uses up the item.
        Do-Ctl setblock 9 120 2 minecraft:stripped_bamboo_block
        Do-Ctl command "gamemode survival"; Hold create:brass_ingot 3
        Stand 9.5 120 5.0; Do-Ctl look-at block 9 120 2; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 5
        Is "brass casing by hand" 9 120 2 "brass_casing"
        Test "one ingot used" "if items entity @s hotbar.0 create:brass_ingot[minecraft:count=2]"
        Do-Ctl command "gamemode creative"
        # What it holds survives a restart: a worn tool, the mode and the filter.
        Do-Ctl fill -8 120 -8 24 134 14 minecraft:air
        Do-Ctl setblock 5 122 2 "create:deployer[facing=down,axis_along_first=true]"
        Fill-Down 5 122 2 "minecraft:iron_pickaxe[minecraft:damage=100]"
        Fill-Down 5 122 2 create:wrench
        Hold minecraft:dirt
        Stand 5.5 121 4.6; Do-Ctl look-at 5.5 122.62 3.0; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 5
        Do-Ctl select 9; Shot "08_before_restart"
        Do-Ctl save; Do-Ctl quit; Start-Sleep -Seconds 4
        Ctl launch --game $game --world $world --wait --resources "$versions\$Version\.local\horizon-client\26.3" | Out-Null
        Do-Ctl wait-ready; Do-Ctl wait 40
        Do-Ctl look-at 5.5 122.2 3.0; Start-Sleep -Milliseconds 400; Shot "09_after_restart"
        Do-Ctl command "clear @s"; Do-Ctl select 1
        Do-Ctl look-at 5.5 122.12 2.6875; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 4
        Test "the worn pickaxe is back" "if items entity @s hotbar.* minecraft:iron_pickaxe[minecraft:damage=100]"
        # Broken, it drops what it holds.
        Do-Ctl mouse right click; Do-Ctl wait 4
        Do-Ctl setblock 5 122 2 minecraft:air; Do-Ctl wait 5
        Test "it drops the pickaxe" "if entity @e[x=-8,y=119,z=-8,dx=32,dy=12,dz=36,type=minecraft:item,nbt={Item:{id:\`"minecraft:iron_pickaxe\`"}}]"
    }

    if ($Part -eq "assembly") {
        # Tracks on a belt: two Deployers and a Press, all on one shaft line.
        Do-Ctl setblock 1 120 2 "create:shaft[axis=z]"; Do-Ctl setblock 10 120 2 "create:shaft[axis=z]"
        Do-Ctl give create:belt_connector 16
        foreach ($x in 1, 10) {
            Stand ($x + 0.5) 121 5.0; Do-Ctl select create:belt_connector
            Do-Ctl look-at block $x 120 2; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Start-Sleep -Milliseconds 400
        }
        foreach ($x in 3, 5) { Do-Ctl setblock $x 122 2 "create:deployer[facing=down,axis_along_first=true]" }
        foreach ($x in 4, 6) { Do-Ctl setblock $x 122 2 "create:shaft[axis=x]" }
        Do-Ctl setblock 7 122 2 "create:mechanical_press[facing=east]"
        Fill-Down 3 122 2 minecraft:iron_nugget 8; Fill-Down 5 122 2 create:zinc_nugget 8
        # The first and the last step of a Precision Mechanism, and one that another recipe began.
        $begun = { param($step, $id) "create:incomplete_precision_mechanism[create:sequenced_assembly={id:'create:sequenced_assembly/$id',step:$step,progress:0.9f}]" }
        foreach ($d in @(13, "create:cogwheel", "create:golden_sheet"), @(15, "minecraft:iron_nugget", (& $begun 14 precision_mechanism)), @(17, "minecraft:iron_nugget", (& $begun 14 track))) {
            Do-Ctl setblock $d[0] 122 2 "create:deployer[facing=down,axis_along_first=true]"; Do-Ctl setblock ($d[0] + 1) 122 2 "create:shaft[axis=x]"
            Do-Ctl setblock $d[0] 120 2 create:depot; Fill-Down $d[0] 122 2 $d[1] 4
            Hold $d[2] 1; Stand ($d[0] + 0.5) 121 5.0; Do-Ctl look-at ($d[0] + 0.5) 120.875 2.9; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 3
        }
        # A Sturdy Sheet: lava first, then two strokes of the Press that takes the Spout's place.
        Do-Ctl setblock 4 122 9 create:spout; Do-Ctl setblock 4 120 9 create:depot
        Do-Ctl setblock 2 122 9 create:creative_fluid_tank; Do-Ctl setblock 3 122 9 "create:mechanical_pump[facing=east]"; Do-Ctl setblock 3 123 9 "create:cogwheel[axis=x]"; Do-Ctl setblock 2 123 9 "create:creative_motor[facing=east]"
        Hold minecraft:lava_bucket 1; Stand 2.5 122 12.5; Do-Ctl look-at 2.5 122.5 10.0; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 60
        Hold create:powdered_obsidian 1; Stand 4.5 121 12.0; Do-Ctl look-at 4.5 120.875 9.9; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click
        Do-Ctl setblock 12 122 2 "create:creative_motor[facing=east]"; Do-Ctl setblock 2 122 2 "create:creative_motor[facing=east]"; Do-Ctl setblock 1 120 3 "create:creative_motor[facing=north]"
        Do-Ctl wait 25; Shot "01_filling"; Do-Ctl wait 20
        Do-Ctl setblock 4 122 9 "create:mechanical_press[facing=east]"; Do-Ctl setblock 3 122 9 "create:creative_motor[facing=east]"
        Do-Ctl command "summon minecraft:item 2.0 121.2 2.5 {Item:{id:\`"minecraft:stone_slab\`",count:3},Motion:[0.0,0.0,0.0]}"
        Do-Ctl select 9; Stand 5.5 122 6.5; Do-Ctl look-at 5.5 121 2.5; Start-Sleep -Milliseconds 200
        foreach ($n in 1..12) { Shot "02_belt_$('{0:d2}' -f $n)"; Do-Ctl wait 18 }
        Stand 15.5 122 6.5; Do-Ctl look-at 15.5 121 2.5; Start-Sleep -Milliseconds 300; Shot "03_depots"
        Do-Ctl wait 260
        Test "three tracks came out" "if entity @e[x=8,y=119,z=0,dx=8,dy=4,dz=5,type=minecraft:item,nbt={Item:{id:\`"create:track\`"}}]"
        # Take what lies on the Depots.
        $take = { param($x, $z) Do-Ctl command "clear @s"; Do-Ctl select 1; Stand ($x + 0.5) 121 ($z + 3.0); Do-Ctl look-at ($x + 0.5) 120.875 ($z + 0.9); Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 4 }
        & $take 4 9; Test "a Sturdy Sheet" "if items entity @s hotbar.* create:sturdy_sheet"
        & $take 15 2; Test "the last step rolls a result" "unless items entity @s hotbar.* create:incomplete_precision_mechanism"; Test "and gives it" "if items entity @s hotbar.* *"
        & $take 17 2; Test "another recipe's item is left alone" "if items entity @s hotbar.* create:incomplete_precision_mechanism"
        & $take 13 2; Note "$(if ((Ctl inventory) -match "precision_mechanism.{0,80}step:1\}") { "PASS" } else { "FAIL" }) one step of fifteen"
    }

    if ($Part -eq "unfinished") {
        # The bar and the tip of what is not finished yet.
        # The cursor rests in the middle of the window, over this slot.
        Do-Ctl command "gamemode survival"; $n = 0
        foreach ($i in @("incomplete_precision_mechanism", "precision_mechanism", 7), @("incomplete_precision_mechanism", "precision_mechanism", 14), @("incomplete_track", "track", 1), @("unprocessed_obsidian_sheet", "sturdy_sheet", 1)) {
            Do-Ctl command "item replace entity @s inventory.4 with create:$($i[0])[create:sequenced_assembly={id:'create:sequenced_assembly/$($i[1])',step:$($i[2]),progress:0.5f}]"
            Do-Ctl wait 4; Do-Ctl open-inventory; Do-Ctl wait 6; $n++; Shot "tip_$n"; Do-Ctl close; Do-Ctl wait 4
        }
    }
}
catch { Note "FAIL stopped: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
