# Drives the real game and checks that an enchanted, named and worn sword comes out of the machines
# as it went in (BUG-22). The parts run side by side, each in its own game, world and folder.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_held.ps1 -Build native-c666da0-...
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "hands", "moving", "restart", "machines", "looks", "more", "old")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "held-verify\$Tag"
$parts = "hands", "moving", "restart", "machines", "looks", "more", "old"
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
if ($Part -eq "old") { $game = "$versions\native-c666da0-5d040f3b1051\horizon-client.exe" }
$world = "HeldVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Special item verification $(Get-Date -Format s), $Build" | Set-Content $log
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
    $n = [math]::Max(0, [array]::IndexOf($parts, $Part)) + 5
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

    $data = '[minecraft:damage=700,minecraft:custom_name="Bob",minecraft:enchantments={"minecraft:sharpness":3}]'
    $data = $data -replace '"', '\"'
    $sword = "minecraft:diamond_sword$data"
    $nbt = '{id:"minecraft:diamond_sword",count:1,components:{"minecraft:damage":700,"minecraft:custom_name":"Bob","minecraft:enchantments":{"minecraft:sharpness":3}}}'
    $nbt = $nbt -replace '"', '\"'
    Do-Ctl command "gamerule minecraft:send_command_feedback true"
    function Restart {
        Do-Ctl quit; Start-Sleep -Seconds 3
        $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
        $reply = Ctl wait-ready
        if ($LASTEXITCODE -ne 0) { throw "The world did not load again, see $log" }
        Place-Window
        Do-Ctl wait 20
    }
    function Block($x, $y, $z) { (Ctl block $x $y $z).Trim() }
    function Give { Do-Ctl command "clear @s"; Do-Ctl command "item replace entity @s hotbar.0 with $sword"; Do-Ctl select 1; Do-Ctl wait 3 }
    # Whether the player, a container or an item on the ground has exactly that sword.
    function Check($what, $test) {
        $reply = Ctl command "execute if $test"
        Note ("{0} {1}: {2}" -f $(if ($reply -match "passed") { "PASS" } else { "FAIL" }), $what, $reply.Trim())
    }
    function Mine($what) { Check $what "items entity @s container.* $sword" }
    function Lying($what) { Check $what "entity @e[type=minecraft:item,nbt={Item:$nbt}]" }
    function Click($x, $y, $z) { Do-Ctl look-at $x $y $z; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 5 }

    # Items are thrown into a Basin, not clicked in.
    function TossIn { Do-Ctl command "clear @s"; Do-Ctl select 5; Do-Ctl command "summon minecraft:item 3.5 121.3 0.5 {Item:$nbt}"; Do-Ctl wait 25 }

    if ($Part -eq "hands") {
        Give; Mine "the test itself finds the sword"
        Do-Ctl setblock 0 120 0 create:depot; Do-Ctl setblock 3 120 0 create:basin; Do-Ctl setblock 6 120 0 create:depot
        Stand 0.5 121 2.5; Click 0.5 120.8 0.5; Shot "01_on_depot"
        Check "the hand is empty" "entity @s[nbt=!{Inventory:[{id:'minecraft:diamond_sword'}]}]"
        Click 0.5 120.8 0.5; Mine "back from the Depot"
        TossIn; Stand 3.5 122 1.9; Do-Ctl look-at 3.5 120.4 0.5; Start-Sleep -Milliseconds 300; Shot "02_in_basin"; Stand 3.5 121 2.5
        Do-Ctl select 5; Click 3.5 120.9 0.9; Mine "back from the Basin"
        Give; Stand 6.5 121 2.5; Click 6.5 120.8 0.5
        Do-Ctl setblock 6 120 0 minecraft:air; Do-Ctl wait 5; Lying "dropped by a broken Depot"
        Do-Ctl command "kill @e[type=item]"
        TossIn; Stand 3.5 121 2.5
        Do-Ctl setblock 3 120 0 minecraft:air; Do-Ctl wait 5; Lying "dropped by a broken Basin"
    }
    if ($Part -eq "moving") {
        # Chest -> chute -> Depot, chest -> chute -> Basin, and through a turning saw.
        foreach ($x in 0, 3) {
            Do-Ctl setblock $x 122 0 create:chute; Do-Ctl setblock $x 123 0 minecraft:chest
            Do-Ctl setblock $x 121 0 $(if ($x) { "create:basin" } else { "create:depot" })
            Do-Ctl command "item replace block $x 123 0 container.0 with $sword"
        }
        Do-Ctl setblock 6 121 0 "create:mechanical_saw[facing=up]"; Do-Ctl setblock 6 120 0 "create:creative_motor[facing=up]"
        Do-Ctl wait 10; Do-Ctl command "summon minecraft:item 6.5 122.2 0.5 {Item:$nbt}"
        Do-Ctl wait 100
        Stand 1.5 122 3.5; Do-Ctl look-at 1.5 121.5 0.5; Start-Sleep -Milliseconds 300; Shot "01_filled"
        Do-Ctl command "clear @s"; Do-Ctl select 5
        Stand 0.5 122 2.5; Click 0.5 121.8 0.8; Mine "from the chest onto the Depot"
        Do-Ctl command "clear @s"; Stand 3.5 122 2.5; Click 3.5 121.9 0.9; Mine "from the chest into the Basin"
        Do-Ctl wait 60; Lying "past the saw"; Note (Ctl entities).Trim()
    }
    if ($Part -eq "machines") {
        # A belt into a funnel, a fan blowing over a Depot, and named wheat in a stopped Millstone.
        Do-Ctl command "item replace entity @s hotbar.0 with create:belt_connector 1"
        Do-Ctl setblock 0 120 0 "create:shaft[axis=z]"; Do-Ctl setblock 4 120 0 "create:shaft[axis=z]"
        Do-Ctl setblock 0 120 -1 "create:creative_motor[facing=south]"
        Do-Ctl select 1; Stand 2.5 121 3.0; Click 0.5 120.5 0.6; Click 4.5 120.5 0.6; Do-Ctl wait 10
        Note ("belt: " + (Block 2 120 0))
        Do-Ctl setblock 2 121 -1 minecraft:chest
        Do-Ctl setblock 2 121 0 "create:andesite_belt_funnel[facing=south,shape=retracted]"; Do-Ctl wait 5
        Do-Ctl command "summon minecraft:item 0.8 121.2 0.5 {Item:$nbt}"
        Do-Ctl command "summon minecraft:item 4.2 121.2 0.5 {Item:$nbt}"
        Do-Ctl setblock 8 120 0 create:depot; Give; Stand 8.5 121 2.5; Click 8.5 120.8 0.5; Do-Ctl select 5
        Do-Ctl setblock 6 120 0 "create:encased_fan[facing=east]"; Do-Ctl setblock 5 120 0 "create:creative_motor[facing=east]"
        # Water has nothing for a sword; lava would burn it, as in Create.
        Do-Ctl setblock 7 120 0 minecraft:water
        $wheat = '{id:"minecraft:wheat",count:1,components:{"minecraft:custom_name":"Bob"}}' -replace '"', '\"'
        Do-Ctl setblock 12 120 0 create:millstone; Do-Ctl command "summon minecraft:item 12.5 121.3 0.5 {Item:$wheat}"
        Do-Ctl wait 200
        Stand 2.5 122 3.5; Do-Ctl look-at 2.5 120.9 0.5; Start-Sleep -Milliseconds 300; Shot "01_belt"
        Check "from the belt through a funnel" "items block 2 121 -1 container.* $sword"
        Do-Ctl setblock 7 120 0 minecraft:air; Do-Ctl command "clear @s"
        Stand 8.5 121 2.5; Click 8.5 120.8 0.5; Mine "from the Depot in front of the fan"
        Note (Ctl command "execute if entity @e[type=item,distance=..30]").Trim()
        Do-Ctl command "kill @e[type=item]"
        Do-Ctl setblock 12 120 0 minecraft:air; Do-Ctl wait 5
        Check "named wheat out of a broken Millstone" "entity @e[type=minecraft:item,nbt={Item:$wheat}]"
    }
    if ($Part -eq "more") {
        # The other places that show items: a chute's window, a tunnel's and a Saw's filter, and the top of a Saw.
        $glint = 'minecraft:diamond_sword[enchantments={sharpness:5}]'; $boots = 'minecraft:leather_boots[dyed_color=255]'
        function Put($item, $x, $y, $z) { Do-Ctl command ("item replace entity @s hotbar.0 with $item" -replace '"', '\"'); Do-Ctl select 1; Do-Ctl wait 2; Click $x $y $z }
        Do-Ctl setblock 0 120 0 minecraft:stone
        foreach ($y in 121..124) { Do-Ctl setblock 0 $y 0 "create:chute[shape=window]" }
        Do-Ctl setblock 3 120 0 "create:shaft[axis=z]"; Do-Ctl setblock 7 120 0 "create:shaft[axis=z]"
        Do-Ctl command "item replace entity @s hotbar.0 with create:belt_connector 1"; Do-Ctl select 1; Stand 5.5 121 3.5; Click 3.5 120.5 0.6; Click 7.5 120.5 0.6; Do-Ctl wait 10
        Do-Ctl command "item replace entity @s hotbar.0 with create:brass_tunnel 1"; Do-Ctl wait 2; Do-Ctl look-at 5.5 120.8 0.6; Start-Sleep -Milliseconds 250; Do-Ctl mouse right click; Do-Ctl wait 5
        Stand 8.3 121 0.5; Put $glint 5.97 121.81 0.5; Put $boots 5.97 121.81 0.5
        Do-Ctl setblock 10 120 0 "create:mechanical_saw[facing=up,axis_along_first=true]"; Do-Ctl command "summon minecraft:item 10.5 121.2 0.5 {Item:$nbt}"
        Do-Ctl command "summon minecraft:item 0.5 125.4 0.5 {Item:$nbt}"
        Do-Ctl command "clear @s"; Do-Ctl select 5; Do-Ctl command "gamerule minecraft:send_command_feedback false"; Do-Ctl wait 160
        Stand 0.5 121 2.6; Do-Ctl look-at 0.5 121.6 0.5; Do-Ctl wait 10; Shot "01_chute"
        Stand 7.6 121 1.6; Do-Ctl look-at 5.9 121.7 0.5; Do-Ctl wait 10; Shot "02_tunnel"
        Stand 10.5 122 2.2; Do-Ctl look-at 10.5 120.9 0.5; Do-Ctl wait 10; Shot "03_saw"
    }
    if ($Part -eq "old") {
        # A world made with the build before items were drawn by the game, opened with this one.
        Do-Ctl setblock 0 120 0 create:depot; Do-Ctl setblock 2 120 0 create:basin; Do-Ctl setblock 4 121 0 "create:mechanical_crafter[facing=south,pointing=down]"
        Give; Stand 0.5 121 2.5; Click 0.5 120.8 0.5
        Do-Ctl command "summon minecraft:item 2.5 121.3 0.5 {Item:$nbt}"
        Give; Stand 4.5 121 3.5; Click 4.5 121.5 1.0; Do-Ctl command "clear @s"; Do-Ctl select 5; Do-Ctl wait 20
        Stand 2.5 122 3.4; Do-Ctl look-at 2.5 120.9 0.5; Do-Ctl wait 10; Shot "01_old_build"
        $script:game = "$versions\$Build\horizon-client.exe"
        Restart
        Do-Ctl select 5; Stand 2.5 122 3.4; Do-Ctl look-at 2.5 120.9 0.5; Do-Ctl wait 20; Shot "02_new_build"
        Do-Ctl setblock 1 120 0 create:depot; Give; Click 1.5 120.8 0.5; Do-Ctl command "clear @s"; Do-Ctl select 5; Do-Ctl look-at 2.5 120.9 0.5; Do-Ctl wait 20; Shot "03_old_and_new"
    }
    if ($Part -eq "looks") {
        # Glint, dye, potion colours and trims, in every machine that shows items.
        $glint = 'minecraft:diamond_sword[enchantments={sharpness:5}]'; $boots = 'minecraft:leather_boots[dyed_color=255]'
        $potion = 'minecraft:potion[potion_contents={potion:healing}]'; $trim = 'minecraft:iron_chestplate[trim={material:gold,pattern:coast}]'
        function Put($item, $x, $y, $z) { Do-Ctl command ("item replace entity @s hotbar.0 with $item" -replace '"', '\"'); Do-Ctl select 1; Do-Ctl wait 2; Click $x $y $z }
        $x = 0
        foreach ($i in $glint, $boots, $potion, $trim, "minecraft:nether_star", "minecraft:diamond_sword") {
            Do-Ctl setblock $x 120 0 create:depot; Stand ($x + 0.5) 121 2.5; Put $i ($x + 0.5) 120.8 0.5; $x += 1
        }
        Do-Ctl command "clear @s"; Stand 3.0 122 2.6; Do-Ctl look-at 3.0 120.9 0.5; Start-Sleep -Milliseconds 400; Shot "01_depots"
        # A Basin, a Deployer's hand, a crafter, a filter and a belt.
        Do-Ctl setblock 8 120 0 create:basin; Do-Ctl command "summon minecraft:item 8.5 121.3 0.5 {Item:$nbt}"
        Do-Ctl setblock 10 121 0 "create:deployer[facing=south]"; Stand 10.5 121 3.5; Put $glint 10.5 121.5 1.0
        Do-Ctl setblock 11 121 0 "create:mechanical_crafter[facing=south,pointing=down]"; Stand 11.5 121 3.5; Put $boots 11.5 121.5 1.0
        Do-Ctl setblock 12 121 0 "create:brass_funnel[facing=south,extracting=false,powered=false]"
        Stand 12.5 121 3.5; Put $boots 12.5 121.76 0.55
        Do-Ctl command "clear @s"; Do-Ctl select 5; Do-Ctl command "gamerule minecraft:send_command_feedback false"; Do-Ctl wait 200
        Stand 11.5 121 3.0; Do-Ctl look-at 11.4 121.4 0.5; Do-Ctl wait 10; Shot "02_machines"
        Stand 8.5 122 1.9; Do-Ctl look-at 8.5 120.4 0.5; Do-Ctl wait 10; Shot "02_basin"
        Do-Ctl command "item replace entity @s hotbar.0 with create:belt_connector 1"
        Do-Ctl setblock 14 120 0 "create:shaft[axis=z]"; Do-Ctl setblock 18 120 0 "create:shaft[axis=z]"; Do-Ctl setblock 14 120 -1 "create:creative_motor[facing=south]"
        Do-Ctl select 1; Stand 16.5 121 3.0; Click 14.5 120.5 0.6; Click 18.5 120.5 0.6; Do-Ctl wait 10; Do-Ctl select 5
        Do-Ctl look-at 16.5 120.9 0.5; Do-Ctl command "summon minecraft:item 18.2 121.2 0.5 {Item:$nbt}"
        foreach ($n in 1..3) { Do-Ctl wait 18; Shot "03_belt_$n" }
    }
    if ($Part -eq "restart") {
        Do-Ctl setblock 0 120 0 create:depot; Do-Ctl setblock 3 120 0 create:basin
        Give; Stand 0.5 121 2.5; Click 0.5 120.8 0.5
        TossIn; Stand 3.5 121 2.5
        Do-Ctl command "clear @s"; Do-Ctl wait 10
        Restart
        Do-Ctl select 5
        Stand 0.5 121 2.5; Click 0.5 120.8 0.5; Mine "on the Depot after a restart"
        Do-Ctl command "clear @s"; Stand 3.5 121 2.5; Click 3.5 120.9 0.9; Mine "in the Basin after a restart"
    }
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
