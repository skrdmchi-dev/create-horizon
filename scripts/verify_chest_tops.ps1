# Builds the mod, then drives the real game through blocks that must not block the chest below them and saves
# screenshots plus a log. Nothing outside a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_chest_tops.ps1
#   ... -NoBuild   # reuse the newest build
param(
    [switch]$NoBuild,
    # A build to use instead of the newest one, and a folder of its own for the results.
    [string]$Build = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "chest-verify"
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "ChestVerifyTemp"
if ($Build) { $out = Join-Path $out $Build }

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Chest verification $(Get-Date -Format s)" | Set-Content $log
function Note($text) { Write-Host $text; Add-Content $log $text }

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
function Shot($name) {
    $reply = Ctl screenshot (Join-Path $out "$name.png")
    if ($reply -match "no frame was drawn") { Note "FAIL window suspended at $name, run again"; throw "The game window was suspended" }
    Note "shot $name"
}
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
    # Each block on top of a filled chest beside a comparator. A block that counts as solid blocks
    # the chest: the comparator stays off. Stone, at the end, is there to prove it.
    $blocks = "chute", "desk_bell", "display_link", "factory_gauge", "flywheel", "mechanical_arm", "nixie_tube",
        "track", "portable_storage_interface", "portable_fluid_interface", "copper_valve_handle", "item_drain",
        "spout", "steam_engine", "steam_whistle", "wooden_bracket", "content_observer", "stockpile_switch",
        "andesite_table_cloth", "brass_table_cloth", "copper_table_cloth", "copper_backtank", "cuckoo_clock",
        "mysterious_cuckoo_clock", "display_board", "haunted_bell", "peculiar_bell", "smart_fluid_pipe",
        "stock_link", "stock_ticker", "track_station", "rotation_speed_controller", "hand_crank",
        "andesite_funnel", "brass_funnel", "smart_chute", "minecraft:stone"
    $spots = for ($i = 0; $i -lt $blocks.Count; $i++) {
        $id = if ($blocks[$i] -match ":") { $blocks[$i] } else { "create:" + $blocks[$i] }
        @{ Id = $id; X = 2 * ($i % 10); Z = -5 + 5 * [math]::Floor($i / 10) }
    }
    foreach ($s in $spots) {
        Ctl setblock $s.X 120 $s.Z "minecraft:chest[facing=south]" | Out-Null
        # A crank only holds on to what it faces away from.
        Ctl setblock $s.X 121 $s.Z ($s.Id -replace "hand_crank$", "hand_crank[facing=up]") | Out-Null
        Ctl container $s.X 120 $s.Z minecraft:cobblestone 40 | Out-Null
        # Filling a chest this way doesn't wake a comparator; a block changing beside it does.
        Ctl setblock $s.X 120 ($s.Z - 1) "minecraft:comparator[facing=south]" | Out-Null
        Ctl setblock $s.X 120 ($s.Z - 2) minecraft:glass | Out-Null
    }
    Start-Sleep -Seconds 1
    foreach ($s in $spots) {
        $there = (Ctl block $s.X 121 $s.Z) -match ('"block":"' + $s.Id + '"')
        $lit = (Ctl block $s.X 120 ($s.Z - 1)) -match "powered=true"
        $want = $s.Id -ne "minecraft:stone"
        $result = if (-not $there) { "GONE" } elseif ($lit -eq $want) { "PASS" } else { "FAIL" }
        Note ("{0} {1}: comparator {2}" -f $result, $s.Id, $(if ($lit) { "on" } else { "off" }))
    }
    foreach ($row in 0..3) {
        $z = -5 + 5 * $row
        foreach ($x in 4.5, 14.5) {
            Stand $x 123 ($z + 4.5)
            Ctl look-at $x 120.8 $z | Out-Null
            Start-Sleep -Milliseconds 600
            Shot "row${row}_$x"
        }
    }
    # Open the chest under the chute.
    Ctl select 9 | Out-Null
    Stand 0.5 120 -2.5
    Click 0 120 -5 south
    $open = (Ctl screen).Trim()
    Note ("{0} chest under a chute opens" -f $(if ($open -match "container") { "PASS" } else { "FAIL" }))
    Shot "chute_chest_open"
    Ctl close | Out-Null
}
finally {
    Ctl quit | Out-Null
    Start-Sleep -Seconds 3
    Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
