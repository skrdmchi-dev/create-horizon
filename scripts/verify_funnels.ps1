# Builds the mod, then drives the real game through Andesite and Brass Funnels and saves
# screenshots plus a log. Nothing outside a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_funnels.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\verify_belts.ps1 -Package   # after checking the shots
#   ... -Build native-c666da0-...   # test that build instead of making one
param(
    [string]$Build,
    # Without a part, both run side by side, each in its own game, world and folder.
    [ValidateSet("", "chests", "belts", "comparators")][string]$Part = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "funnel-verify"
if ($Build) { $out = Join-Path $out $Build }
if ($Part) { $out = Join-Path $out $Part }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "FunnelVerify$Part"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Funnel verification $(Get-Date -Format s)" | Set-Content $log
function Note($text) { Write-Host $text; Add-Content $log $text }

if (-not (Test-Path "$repo\assets\create\models\block\belt_scroll")) {
    python "$repo\scripts\import_create_assets.py" --belt-frames
    if ($LASTEXITCODE -ne 0) { throw "Belt frame generation failed" }
}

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
if (-not $Part) {
    $children = foreach ($p in "chests", "belts", "comparators") {
        Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList "-ExecutionPolicy Bypass -File `"$PSCommandPath`" -Build $name -Part $p"
    }
    $children | Wait-Process
    if (-not $Build) { $out = Join-Path $out $name }
    foreach ($p in "chests", "belts", "comparators") {
        Get-Content "$out\$p\log.txt" | Where-Object { $_ -and $_ -notmatch "^[>{]" -and $_ -notmatch "^shot" }
    }
    Write-Host "Screenshots and logs are in $out"
    exit
}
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

function Ctl {
    $ErrorActionPreference = "Continue"
    $reply = & $ctl --socket $socket @args 2>&1 | Out-String
    Add-Content $log "> $args`r`n$($reply.Trim())"
    $reply
}
function Shot($name) { Ctl screenshot (Join-Path $out "$name.png") | Out-Null; Note "shot $name" }
function Item($x, $y, $z, $id, $n) {
    Ctl command "summon minecraft:item $x $y $z {Item:{id:'$id',count:$n}}" | Out-Null
}
# Two shafts joined with real Belt Connector clicks from a standing position within reach.
# (Belts can't be placed block by block: as in Create, a lone segment destroys itself.)
function Belt($from, $to, $axis, $stand) {
    Ctl setblock $from[0] $from[1] $from[2] "create:shaft[axis=$axis]" | Out-Null
    Ctl setblock $to[0] $to[1] $to[2] "create:shaft[axis=$axis]" | Out-Null
    Ctl tp $stand[0] $stand[1] $stand[2] | Out-Null
    Ctl select create:belt_connector | Out-Null
    foreach ($p in @($from, $to)) {
        Ctl look-at block $p[0] $p[1] $p[2] | Out-Null
        Start-Sleep -Milliseconds 300
        Ctl mouse right click | Out-Null
        Start-Sleep -Milliseconds 400
    }
    Ctl select 9 | Out-Null
    Note ("belt $from -> ${to}: " + (Ctl block $from[0] $from[1] $from[2]).Trim())
}
function Clear-Deck {
    Ctl fill -4 120 -8 24 132 14 minecraft:air | Out-Null
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
    Start-Sleep -Milliseconds 600
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
}

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The game did not launch, see $log" }
    $reply = Ctl wait-ready
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The world did not load, see $log" }
    Ctl time 6000 | Out-Null
    Ctl fill -8 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl tp 5.5 120 5.5 | Out-Null
    Ctl command "gamemode creative" | Out-Null
    Ctl command "gamerule minecraft:send_command_feedback false" | Out-Null
    Note ("world ready after {0:n0} s" -f ((Get-Date) - $started).TotalSeconds)

    function Block($what, $x, $y, $z) { Note ("${what}: " + (Ctl block $x $y $z).Trim()) }
    function Chest($what, $x, $y, $z) { Note ("${what}: " + (Ctl container $x $y $z).Trim()) }
    function Click($x, $y, $z, $face) {
        Ctl look-at block $x $y $z $face | Out-Null
        Start-Sleep -Milliseconds 300
        Ctl mouse right click | Out-Null
        Start-Sleep -Milliseconds 500
    }
    # Polls a container instead of sleeping for the worst case.
    function Wait-Chest($what, $x, $y, $z, $match, $seconds) {
        $end = (Get-Date).AddSeconds($seconds)
        do { $found = (Ctl container $x $y $z).Trim(); if ($found -match $match) { break }; Start-Sleep -Milliseconds 300 } while ((Get-Date) -lt $end)
        Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, ($found -replace ",null", ""))
    }
    foreach ($id in "andesite_funnel", "brass_funnel", "belt_connector") {
        Ctl give "create:$id" 16 | Out-Null
    }
    Ctl give create:wrench 1 | Out-Null
    Ctl give minecraft:iron_ingot 16 | Out-Null

    if ($Part -eq "comparators") {
    # Chests with a funnel on top, one on the side and a hopper on top, each beside a comparator.
    Ctl setblock 7 121 2 "create:andesite_funnel[facing=up,extracting=false]" | Out-Null
    Ctl setblock 4 120 3 "create:brass_funnel[facing=south,extracting=false]" | Out-Null
    Ctl setblock 1 121 2 "create:brass_funnel[facing=up,extracting=false]" | Out-Null
    foreach ($x in 1, 4, 7, 10) {
        Ctl setblock $x 120 2 "minecraft:chest[facing=south]" | Out-Null
        Ctl setblock $x 120 1 "minecraft:comparator[facing=south]" | Out-Null
        Ctl setblock $x 120 0 minecraft:redstone_lamp | Out-Null
    }
    Ctl setblock 10 121 2 "minecraft:hopper[facing=down]" | Out-Null
    Ctl container 10 121 2 minecraft:cobblestone 20 | Out-Null
    Item 7.5 122.2 2.5 "minecraft:cobblestone" 20
    Item 1.5 122.2 2.5 "minecraft:cobblestone" 20
    Item 4.5 120.3 3.4 "minecraft:cobblestone" 20
    Start-Sleep -Seconds 3
    foreach ($c in @(7, "andesite funnel on top"), @(1, "brass funnel on top"), @(4, "funnel on the side"), @(10, "hopper")) {
        $now = (Ctl block $c[0] 120 1).Trim()
        Note ("{0} comparator, {1}: {2}" -f $(if ($now -match "powered=true") { "PASS" } else { "FAIL" }), $c[1], $now)
        Chest "  its chest" $c[0] 120 2
    }
    Ctl look-at 5.5 120.5 1 | Out-Null
    Ctl tp 5.5 123 6.5 | Out-Null
    Ctl look-at 5.5 120.5 1 | Out-Null
    Shot "20_comparators"
    # A chest opens only when nothing solid is on top of it.
    Ctl select 9 | Out-Null
    Ctl tp 7.5 120 5 | Out-Null
    Click 7 120 2 south
    $open = (Ctl screen).Trim()
    Note ("{0} chest under a funnel opens: {1}" -f $(if ($open -match "cobblestone") { "PASS" } else { "FAIL" }), $open.Substring(0, [Math]::Min(120, $open.Length)))
    Shot "21_chest_open"
    Ctl close | Out-Null
    }
    elseif ($Part -eq "chests") {
    # 1. Clicked onto a chest: extracting, or accepting while sneaking; and one on top.
    foreach ($x in 3, 5, 7) { Ctl setblock $x 120 2 "minecraft:chest[facing=north]" | Out-Null }
    Ctl container 3 120 2 minecraft:cobblestone 3 | Out-Null
    Ctl select create:andesite_funnel | Out-Null
    Click 3 120 2 south
    Ctl key shift down | Out-Null
    Click 5 120 2 south
    Click 7 120 2 up
    Ctl key shift up | Out-Null
    Block "extracting" 3 120 3
    Block "accepting" 5 120 3
    Block "on top" 7 121 2
    Ctl select 9 | Out-Null
    # A comparator changes blocks in the middle of a transfer.
    Ctl setblock 7 120 1 "minecraft:comparator[facing=south]" | Out-Null
    Ctl setblock 7 120 0 minecraft:redstone_wire | Out-Null
    Item 7.5 122.2 2.5 "minecraft:cobblestone" 20
    Item 5.5 120.3 3.4 "minecraft:iron_ingot" 5
    Ctl look-at 5.5 120.8 3 | Out-Null
    Start-Sleep -Milliseconds 200
    Shot "01_chests_a"
    Start-Sleep -Milliseconds 1500
    Shot "02_chests_b"
    Chest "source after one drop (expect 2 left)" 3 120 2
    Chest "horizontal accepted 5 iron" 5 120 2
    Chest "top accepted 20 cobblestone" 7 120 2
    Ctl select minecraft:iron_ingot | Out-Null
    Click 5 120 3 south
    Chest "clicked in by hand (expect 21 iron)" 5 120 2
    Ctl select 9 | Out-Null
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
    Start-Sleep -Milliseconds 1500
    Chest "source after clearing (expect 1 left)" 3 120 2
    Ctl setblock 4 120 3 minecraft:redstone_block | Out-Null
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
    Start-Sleep -Milliseconds 1500
    Block "powered" 3 120 3
    Chest "source while powered (expect 1 left)" 3 120 2
    Shot "03_powered"

    # 5. Brass funnel pointing down drops a stack; every flap shape close up.
    Clear-Deck
    Ctl tp 5.5 120 5.5 | Out-Null
    Ctl setblock 4 123 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 4 122 2 "create:brass_funnel[facing=down,extracting=true]" | Out-Null
    Ctl container 4 123 2 minecraft:cobblestone 40 | Out-Null
    Ctl setblock 7 121 2 "create:depot" | Out-Null
    Ctl setblock 7 122 1 "minecraft:chest[facing=north]" | Out-Null
    Ctl select create:brass_funnel | Out-Null
    Click 7 122 1 south
    Ctl select 9 | Out-Null
    Ctl container 7 122 1 minecraft:iron_ingot 9 | Out-Null
    Ctl look-at 6 121.8 2.5 | Out-Null
    Start-Sleep -Seconds 2
    Shot "13_down_and_depot"
    Block "depot funnel" 7 122 2
    Chest "stack dropped (expect empty)" 4 123 2
    Chest "moved to the depot (expect empty)" 7 122 1
    Ctl setblock 7 122 2 "create:brass_belt_funnel[facing=south,shape=pulling]" | Out-Null
    Wait-Chest "pulling funnel empties the depot" 7 122 1 '"count":9' 4
    Shot "14_depot_pulled"
    Note ("dropped: " + (Ctl entities 16 item).Trim())

    # 6. In through the top of a basin, out through the bottom.
    Clear-Deck
    Ctl setblock 5 122 2 "create:basin" | Out-Null
    Ctl setblock 5 123 2 "create:andesite_funnel[facing=up,extracting=false]" | Out-Null
    Ctl setblock 5 121 2 "create:andesite_funnel[facing=down,extracting=true]" | Out-Null
    Ctl look-at 5.5 122.4 2.5 | Out-Null
    Item 5.5 124.2 2.5 "minecraft:iron_ingot" 3
    Start-Sleep -Milliseconds 1500
    Shot "15_basin"
    Note ("through the basin (expect 1 iron below): " + (Ctl entities 16 item).Trim())

    # In through the top of a running millstone, out through a side.
    Clear-Deck
    Ctl setblock 5 121 2 "create:creative_motor[facing=up]" | Out-Null
    Ctl setblock 5 122 2 "create:millstone" | Out-Null
    Ctl setblock 5 123 2 "create:andesite_funnel[facing=up,extracting=false]" | Out-Null
    Ctl setblock 5 122 3 "create:andesite_funnel[facing=south,extracting=true]" | Out-Null
    Item 5.5 124.2 2.5 "minecraft:wheat" 2
    $end = (Get-Date).AddSeconds(25)
    do { Start-Sleep -Milliseconds 500; $found = (Ctl entities 16 item).Trim() } while ($found -notmatch "flour" -and (Get-Date) -lt $end)
    Shot "15b_millstone"
    Note ("through the millstone (expect flour): " + $found)

    # Sneaking with the wrench takes a funnel away.
    Ctl select create:wrench | Out-Null
    Ctl key shift down | Out-Null
    Click 5 122 3 south
    Ctl key shift up | Out-Null
    Ctl select 9 | Out-Null
    Block "dismantled (expect air)" 5 122 3

    # 7. The remaining shapes, still and close up.
    Clear-Deck
    Ctl setblock 4 121 2 "create:depot" | Out-Null
    Ctl setblock 4 122 2 "create:brass_belt_funnel[facing=south,shape=pushing]" | Out-Null
    Ctl setblock 6 121 2 "create:depot" | Out-Null
    Ctl setblock 6 122 2 "create:andesite_belt_funnel[facing=south,shape=extended]" | Out-Null
    Ctl setblock 8 121 2 "create:depot" | Out-Null
    Ctl setblock 8 122 2 "create:brass_belt_funnel[facing=south,shape=retracted]" | Out-Null
    Ctl tp 6.5 121 5.2 | Out-Null
    Ctl look-at 6.5 122.4 2.5 | Out-Null
    Start-Sleep -Milliseconds 500
    Shot "16_shapes"
    } else {
    # 2. Belt funnels: a chest feeds the belt, a side funnel takes, the end funnel blocks.
    Clear-Deck
    Belt @(3, 121, 2) @(9, 121, 2) "z" @(6.0, 120, 5.0)
    Ctl setblock 3 121 1 "create:creative_motor[facing=south]" | Out-Null
    Ctl setblock 8 122 1 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 5 122 1 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 2 122 2 "minecraft:chest[facing=north]" | Out-Null
    Ctl setblock 6 121 5 minecraft:stone | Out-Null
    Ctl tp 6.5 122 5.5 | Out-Null
    Ctl select create:andesite_funnel | Out-Null
    Click 8 122 1 south
    Block "belt funnel" 8 122 2
    Start-Sleep -Milliseconds 300
    Ctl setblock 3 122 2 "create:andesite_belt_funnel[facing=east,shape=retracted]" | Out-Null
    Block "end funnel" 3 122 2
    Ctl select 9 | Out-Null
    Ctl look-at 6 122 2.5 | Out-Null
    Ctl container 8 122 1 minecraft:cobblestone 12 | Out-Null
    foreach ($n in 1..4) { Start-Sleep -Milliseconds 450; Shot "04_belt_$n" }
    # Create keeps items a funnel puts on from the side one block apart: 27 s at 16 RPM.
    Wait-Chest "end chest gets all 12" 2 122 2 '"count":12' 35
    Shot "05_belt_done"
    Chest "source (expect empty)" 8 122 1
    Ctl select create:brass_funnel | Out-Null
    Ctl key shift down | Out-Null
    Click 5 122 1 south
    Ctl key shift up | Out-Null
    Block "side funnel" 5 122 2
    Ctl select minecraft:iron_ingot | Out-Null
    Ctl look-at 5.5 122.75 2.55 | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "06_filter_empty"
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "07_filter_iron"
    Item 8.5 122.4 2.5 "minecraft:cobblestone" 6
    Start-Sleep -Milliseconds 600
    Item 7.2 122.2 2.5 "minecraft:iron_ingot" 7
    foreach ($n in 1..3) { Start-Sleep -Milliseconds 900; Shot "08_sorting_$n" }
    Wait-Chest "side chest gets 7 iron" 5 122 1 '"count":7,"item":"minecraft:iron_ingot"' 15
    Wait-Chest "end chest has 18 cobblestone" 2 122 2 '"count":18' 10

    # 3. The amount board, opened by holding.
    Ctl look-at 5.5 122.75 2.55 | Out-Null
    Start-Sleep -Milliseconds 400
    Ctl mouse right down | Out-Null
    Start-Sleep -Milliseconds 900
    Shot "09_amount_board"
    Note ("screen: " + (Ctl screen).Trim())
    Ctl scroll-at 200 120 -1 | Out-Null
    Start-Sleep -Milliseconds 300
    Shot "10_amount_scrolled"
    # Eight on the row "Exactly": `Layout::coordinate`, at a GUI scale of 3.
    Ctl drag-at right 170 110 184 125 | Out-Null
    Ctl mouse right up | Out-Null
    Start-Sleep -Milliseconds 600
    Shot "11_amount_set"
    Item 7.2 122.2 2.5 "minecraft:iron_ingot" 4
    Start-Sleep -Milliseconds 1500
    Item 7.2 122.2 2.5 "minecraft:iron_ingot" 20
    Wait-Chest "end chest gets what an exact amount left over" 2 122 2 "iron_ingot" 12
    Start-Sleep -Seconds 3
    Chest "side chest after 4 and 20 with an exact amount" 5 122 1
    Chest "end chest after 4 and 20" 2 122 2

    # 4. The wrench, then the belt goes away and the funnels turn back.
    Ctl select create:wrench | Out-Null
    Ctl look-at block 8 122 2 south | Out-Null
    Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 400
    Block "wrenched (expect pulling)" 8 122 2
    Ctl look-at block 3 122 2 | Out-Null
    Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 400
    Block "wrenched (expect extended)" 3 122 2
    Shot "12_extended"
    Ctl setblock 8 121 2 minecraft:air | Out-Null
    Start-Sleep -Milliseconds 700
    Block "belt gone" 8 122 2
    Shot "13_belt_gone"
    }
}
finally {
    Ctl quit | Out-Null
    Start-Sleep -Seconds 3
    Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
