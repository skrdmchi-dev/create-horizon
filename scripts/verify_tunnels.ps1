# Builds the mod, then drives the real game through belt casings and Andesite and Brass Tunnels and saves
# screenshots plus a log. Nothing outside a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_tunnels.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\verify_belts.ps1 -Package   # after checking the shots
#   ... -NoBuild   # reuse the newest build
param(
    [switch]$NoBuild,
    # Tests this build instead of the newest one.
    [string]$Build = "",
    # Without a part, both run side by side, each in its own game, world and folder.
    [ValidateSet("", "andesite", "brass")][string]$Part = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "tunnel-verify"
if ($Part) { $out = Join-Path $out $Part }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "TunnelVerify$Part"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Tunnel verification $(Get-Date -Format s)" | Set-Content $log
function Note($text) { Write-Host $text; Add-Content $log $text }

foreach ($made in "belt_scroll", "tunnel_mode") {
    if (Test-Path "$repo\assets\create\models\block\$made") { continue }
    throw "assets/create/models/block/$made is missing: run scripts/import_create_assets.py"
}

if ($Build) {
    $name = $Build
} elseif ($NoBuild) {
    $name = (Get-ChildItem $versions -Directory -Filter "native-c666da0-*" | Sort-Object LastWriteTime | Select-Object -Last 1).Name
} else {
    # The launcher reports on stderr too, which Windows PowerShell would treat as an error.
    $ErrorActionPreference = "Continue"
    $build = & $Launcher native-build $repo --instance create --version $Version --trust-native-code 2>&1 | Out-String
    $ErrorActionPreference = "Stop"
    Add-Content $log $build
    if ($build -notmatch "(native-c666da0-[0-9a-f]+) built") { Write-Host $build; throw "Build failed, see $log" }
    $name = $Matches[1]
}
$game = "$versions\$name\horizon-client.exe"
Note "Using $name"
if (-not $Part) {
    $children = foreach ($p in "andesite", "brass") {
        Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList "-ExecutionPolicy Bypass -File `"$PSCommandPath`" -Build $name -Part $p"
    }
    $children | Wait-Process
    foreach ($p in "andesite", "brass") {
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
function Belt($from, $to, $axis, $stand, [switch]$OnFloor) {
    Ctl setblock $from[0] $from[1] $from[2] "create:shaft[axis=$axis]" | Out-Null
    Ctl setblock $to[0] $to[1] $to[2] "create:shaft[axis=$axis]" | Out-Null
    if ($OnFloor) { Stand $stand[0] $stand[1] $stand[2] } else { Ctl tp $stand[0] $stand[1] $stand[2] | Out-Null }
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
# Teleports onto an invisible block, so the player doesn't fall while it clicks.
$script:floor = $null
function Stand($x, $y, $z) {
    if ($script:floor) { Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:air | Out-Null }
    $script:floor = @([math]::Floor($x), ($y - 1), [math]::Floor($z))
    Ctl setblock $floor[0] $floor[1] $floor[2] minecraft:barrier | Out-Null
    Ctl tp $x $y $z | Out-Null
    Start-Sleep -Milliseconds 300
}
function Clear-Deck {
    $script:floor = $null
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
    foreach ($id in "andesite_tunnel", "brass_tunnel", "belt_connector", "andesite_casing", "brass_casing") {
        Ctl give "create:$id" 16 | Out-Null
    }
    Ctl give create:wrench 1 | Out-Null
    Ctl give minecraft:iron_ingot 16 | Out-Null
    # An end funnel into a chest, for counting what a belt delivers.
    function End-Chest($z) {
        Ctl setblock 2 122 $z "minecraft:chest[facing=north]" | Out-Null
        Ctl setblock 3 122 $z "create:andesite_belt_funnel[facing=east,shape=retracted]" | Out-Null
    }

    # A belt running west from x = 9 to x = 3.
    Belt @(3, 121, 2) @(9, 121, 2) "z" @(6.0, 120, 5.0)
    if ($Part -eq "andesite") {
    # 1. Placed on a bare belt between two depots: a junction, and the belt gets its casing.
    Ctl setblock 6 121 1 "create:depot" | Out-Null
    Ctl setblock 6 121 3 "create:depot" | Out-Null
    End-Chest 2
    Stand 6.5 122 5.5
    Ctl select create:andesite_tunnel | Out-Null
    Click 6 121 2 up
    Ctl select 9 | Out-Null
    Block "tunnel (expect cross)" 6 122 2
    Block "belt below (expect andesite casing)" 6 121 2
    Ctl look-at 6.2 122 2.5 | Out-Null
    Start-Sleep -Milliseconds 400
    Shot "01_placed"
    Ctl setblock 3 121 1 "create:creative_motor[facing=south]" | Out-Null
    Item 8.5 122.2 2.5 "minecraft:iron_ingot" 10
    foreach ($n in 1..5) { Start-Sleep -Milliseconds 400; Shot "02_junction_$n" }
    Wait-Chest "end chest gets 8 of 10" 2 122 2 '"count":8,' 12
    Shot "03_junction_done"

    # 2. Casings by hand, and a cover under a block.
    Ctl setblock 6 122 2 minecraft:air | Out-Null
    Ctl setblock 6 121 1 minecraft:air | Out-Null
    Ctl setblock 6 121 3 minecraft:air | Out-Null
    Ctl select create:andesite_casing | Out-Null
    Click 8 121 2 up
    Click 7 121 2 up
    Ctl select create:brass_casing | Out-Null
    Click 5 121 2 up
    Click 4 121 2 up
    Ctl select 9 | Out-Null
    Ctl setblock 7 122 2 minecraft:glass | Out-Null
    Ctl setblock 4 122 2 minecraft:glass | Out-Null
    Ctl look-at 6.2 121.6 2.5 | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "04_casings"
    Block "covered andesite" 7 121 2
    Block "covered brass" 4 121 2
    Ctl select create:wrench | Out-Null
    Click 5 121 2 up
    Block "wrenched (expect no casing)" 5 121 2
    Ctl setblock 7 122 2 minecraft:air | Out-Null
    Ctl setblock 4 122 2 minecraft:air | Out-Null

    # 3. A row of tunnels: the middle one has a window, the wrench closes it.
    Ctl select create:andesite_tunnel | Out-Null
    foreach ($x in 5, 6, 7) { Click $x 121 2 up }
    Ctl select 9 | Out-Null
    Ctl look-at 6.2 122 2.5 | Out-Null
    Start-Sleep -Milliseconds 700
    Block "end (expect straight)" 5 122 2
    Block "middle (expect window)" 6 122 2
    Item 8.5 122.2 2.5 "minecraft:iron_ingot" 5
    Start-Sleep -Milliseconds 700
    Shot "05_window"
    Ctl select create:wrench | Out-Null
    Click 6 122 2 up
    Block "wrenched (expect closed)" 6 122 2
    Shot "06_closed"
    Wait-Chest "through three tunnels" 2 122 2 '"count":13' 10

    # 4. Without its casing a belt can't hold a tunnel.
    Ctl select create:wrench | Out-Null
    Stand 7.5 121 5.5
    Ctl look-at 7.5 121.5 3 | Out-Null
    Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 700
    Block "belt (expect no casing)" 7 121 2
    Block "tunnel (expect air)" 7 122 2
    Shot "07_popped"

    # 5. Sloped, vertical and end pieces of a cased belt.
    Clear-Deck
    Belt @(4, 121, 2) @(8, 125, 2) "z" @(6.0, 122, 5.0) -OnFloor
    Stand 6.5 122 6.5
    Ctl look-at 6.5 123 2.5 | Out-Null
    foreach ($x in 4..8) {
        $now = (Ctl block $x ($x + 117) 2)
        if ($now -match '"state":"(create:belt[^"]+)"') {
            $type = if ($x -gt 6) { "brass" } else { "andesite" }
            $new = $Matches[1] -replace "casing=false", "casing=true" -replace "casing_type=\w+", "casing_type=$type"
            Ctl setblock $x ($x + 117) 2 $new | Out-Null
        }
    }
    Start-Sleep -Milliseconds 700
    Shot "08_slope"
    } else {
    # 1. A brass junction between two depots: filters first, then an even split.
    Ctl setblock 6 121 1 "create:depot" | Out-Null
    Ctl setblock 6 121 3 "create:depot" | Out-Null
    End-Chest 2
    Stand 6.5 122 5.5
    Ctl select create:brass_tunnel | Out-Null
    Click 6 121 2 up
    Block "tunnel (expect cross)" 6 122 2
    Block "belt below (expect brass casing)" 6 121 2
    Ctl setblock 3 121 1 "create:creative_motor[facing=south]" | Out-Null
    Ctl select 9 | Out-Null
    Ctl look-at 6.5 122.5 2.5 | Out-Null
    Item 8.5 122.2 2.5 "minecraft:iron_ingot" 30
    foreach ($n in 1..5) { Start-Sleep -Milliseconds 400; Shot "11_split_$n" }
    Wait-Chest "end chest gets 10 of 30" 2 122 2 '"count":10,"item":"minecraft:iron_ingot"' 12
    Shot "12_split_done"

    # 2. The filter slot on the front, and the mode slot on top.
    Ctl select minecraft:iron_ingot | Out-Null
    Stand 6.5 121 5.5
    Ctl look-at 6.5 122.81 2.97 | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "13_filter_empty"
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "14_filter_iron"
    Ctl select 9 | Out-Null
    Stand 6.5 122 4.6
    Ctl look-at 6.5 123 2.5 | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "15_mode_slot"
    Ctl mouse right down | Out-Null
    Start-Sleep -Milliseconds 900
    Shot "16_mode_board"
    # "Round Robin": `Layout::coordinate`, at a GUI scale of 3.
    Ctl drag-at right 170 110 203 119 | Out-Null
    Ctl mouse right up | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "17_mode_set"
    # The depots are full: iron waits for the front one, cobblestone may only go on.
    Item 8.5 122.2 2.5 "minecraft:cobblestone" 7
    Wait-Chest "cobblestone avoids the filter" 2 122 2 '"count":7,"item":"minecraft:cobblestone"' 12

    # 3. Three belts side by side: connected tunnels share one input.
    Clear-Deck
    foreach ($z in 2, 3, 4) { Belt @(3, 121, $z) @(9, 121, $z) "z" @(6.0, 120, ($z + 3)) }
    foreach ($z in 2, 3, 4) { End-Chest $z }
    Stand 6.5 123 5.5
    Ctl select create:brass_tunnel | Out-Null
    foreach ($z in 2, 3, 4) { Click 6 121 $z up }
    Ctl select 9 | Out-Null
    Ctl look-at 6.3 122.5 3.5 | Out-Null
    Start-Sleep -Milliseconds 700
    foreach ($z in 2, 3, 4) { Block "row $z" 6 122 $z }
    Shot "18_row"
    Ctl setblock 3 121 1 "create:creative_motor[facing=south]" | Out-Null
    Item 8.5 122.2 3.5 "minecraft:cobblestone" 48
    foreach ($n in 1..4) { Start-Sleep -Milliseconds 500; Shot "19_row_$n" }
    foreach ($z in 2, 3, 4) { Wait-Chest "belt $z gets 16 of 48" 2 122 $z '"count":16' 12 }

    # 4. Held items: nothing can leave, a click takes them back.
    foreach ($z in 2, 3, 4) {
        Ctl setblock 5 122 $z "create:brass_belt_funnel[facing=east,shape=extended]" | Out-Null
    }
    Start-Sleep -Milliseconds 500
    Item 8.5 122.2 3.5 "minecraft:iron_ingot" 20
    Start-Sleep -Milliseconds 2500
    Shot "20_funnels_behind"
    Ctl setblock 3 121 1 minecraft:air | Out-Null
    Clear-Deck
    Belt @(3, 121, 2) @(6, 121, 2) "z" @(5.0, 120, 5.0)
    Ctl setblock 2 121 2 minecraft:stone | Out-Null
    Ctl setblock 3 121 3 "create:depot" | Out-Null
    Stand 4.5 122 5.5
    Ctl select create:brass_tunnel | Out-Null
    Click 3 121 2 up
    Ctl setblock 3 121 1 "create:creative_motor[facing=south]" | Out-Null
    Ctl command "clear @a minecraft:iron_ingot" | Out-Null
    Ctl select 9 | Out-Null
    Item 5.5 122.2 2.5 "minecraft:iron_ingot" 9
    Start-Sleep -Seconds 3
    Item 5.5 122.2 2.5 "minecraft:iron_ingot" 11
    Start-Sleep -Seconds 3
    Block "end tunnel" 3 122 2
    Ctl look-at 3.5 122.3 3 | Out-Null
    Ctl give create:goggles 1 | Out-Null
    Ctl command "item replace entity @s armor.head with create:goggles" | Out-Null
    Start-Sleep -Milliseconds 600
    Shot "21_held"
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 600
    Shot "22_taken"
    Note ("inventory (expect 11 iron): " + (Ctl inventory).Trim())
    }
}
finally {
    Ctl quit | Out-Null
    Start-Sleep -Seconds 3
    Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
