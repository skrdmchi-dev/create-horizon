# Builds the mod, then checks Depots in the real game: whole stacks by hand, the Press and Spout
# working through a stack, funnels, and a restart halfway. Only a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_depot.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "depot-verify"
if ($Build) { $out = Join-Path $out $Build }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "DepotVerifyTemp"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Depot verification $(Get-Date -Format s)" | Set-Content $log
function Note($text) { Write-Host $text; Add-Content $log $text }
function Check($what, $ok, $found) { Note ("{0} {1}: {2}" -f $(if ($ok) { "PASS" } else { "FAIL" }), $what, $found) }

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

function Ctl {
    $ErrorActionPreference = "Continue"
    $reply = & $ctl --socket $socket @args 2>&1 | Out-String
    Add-Content $log "> $args`r`n$($reply.Trim())"
    $reply
}
# A window Windows has suspended draws nothing and takes no clicks: nothing seen after that counts.
function Shot($name) {
    $reply = Ctl screenshot (Join-Path $out "$name.png")
    # The game draws nothing while other windows cover it.
    for ($i = 0; $i -lt 20 -and $reply -match "no frame was drawn"; $i++) { Start-Sleep -Seconds 3; $reply = Ctl screenshot (Join-Path $out "$name.png") }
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

function Click($x, $y, $z, $face) {
    Ctl look-at block $x $y $z $face | Out-Null
    Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 500
}
function Wait-Chest($what, $x, $y, $z, $match, $seconds) {
    $end = (Get-Date).AddSeconds($seconds)
    do { $found = (Ctl container $x $y $z).Trim(); if ($found -match $match) { break }; Start-Sleep -Milliseconds 300 } while ((Get-Date) -lt $end)
    Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, ($found -replace ",null", ""))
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

function Count($item) {
    $n = 0
    $reply = (Ctl inventory | ConvertFrom-Json)
    foreach ($list in $reply.PSObject.Properties) {
        if ($list.Name -in "hotbar", "main") {
            foreach ($s in $list.Value) { if ($s -and $s.item -eq $item) { $n += $s.count } }
        }
    }
    $n
}
function Has($what, $item, [int]$n) { $found = Count $item; Check $what ($found -eq $n) "$found $item in the inventory, $n expected" }
function Hold($item, $n) {
    Ctl command "clear @s" | Out-Null
    if ($n) {
        Ctl give $item $n | Out-Null
        for ($i = 0; $i -lt 10 -and (Ctl select $item) -match '"error"'; $i++) { Start-Sleep -Milliseconds 200 }
    }
    Start-Sleep -Milliseconds 200
}
function Look($x, $z) { Stand ($x + 0.5) 121 ($z + 2.2); Ctl look-at ($x + 0.5) 120.9 ($z + 0.5) | Out-Null; Start-Sleep -Milliseconds 500 }
function Empty($x, $z) { Hold "" 0; Ctl select 9 | Out-Null; Stand ($x + 0.5) 121 ($z + 3); Click $x 120 $z up }

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    Start-Game
    Ctl time 6000 | Out-Null
    Ctl fill -10 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl command "gamerule minecraft:send_command_feedback false" | Out-Null
    Ctl command "gamerule minecraft:advance_time false" | Out-Null
    Ctl command "gamemode survival" | Out-Null

    # By hand, in survival.
    Ctl setblock 0 120 2 create:depot | Out-Null
    Hold minecraft:iron_ingot 64
    Stand 0.5 121 5
    Click 0 120 2 up
    Has "the whole stack leaves the hand" minecraft:iron_ingot 0
    Look 0 2
    Shot "01_stack_of_64"
    Hold minecraft:cobblestone 20
    Stand 0.5 121 5
    Click 0 120 2 up
    Has "swapping hands back the old stack" minecraft:iron_ingot 64
    Has "and puts the new one down" minecraft:cobblestone 0
    Look 0 2
    Shot "02_cobblestone"
    # The same item: what comes back joins the hand and goes down with it.
    Hold minecraft:cobblestone 10
    Stand 0.5 121 5
    Click 0 120 2 up
    Has "the same item goes back down as one stack" minecraft:cobblestone 0
    Empty 0 2
    Has "an empty hand takes all of it" minecraft:cobblestone 30
    # Also when what it takes lands in the selected slot.
    Hold minecraft:cobblestone 8
    Stand 0.5 121 5
    Click 0 120 2 up
    Click 0 120 2 up
    Has "taken into the selected slot and kept" minecraft:cobblestone 8
    # A click on the side is an ordinary click: it places the block.
    Hold minecraft:cobblestone 5
    Stand 0.5 121 5
    Click 0 120 2 south
    Has "a click on the side places a block" minecraft:cobblestone 4
    Check "beside the depot" ((Ctl block 0 120 3) -match "cobblestone") "looked at the block"
    Ctl setblock 0 120 3 minecraft:air | Out-Null
    # Sneaking with a block builds on top.
    Stand 0.5 121 5
    Ctl key shift down | Out-Null
    Click 0 120 2 up
    Ctl key shift up | Out-Null
    Check "sneaking with a block builds on top" ((Ctl block 0 121 2) -match "cobblestone") "looked at the block"
    Ctl setblock 0 121 2 minecraft:air | Out-Null
    # A full inventory: the rest drops beside the depot instead of vanishing.
    Hold minecraft:iron_ingot 64
    Stand 0.5 121 5
    Click 0 120 2 up
    Ctl command "clear @s" | Out-Null
    Ctl give minecraft:dirt 2304 | Out-Null
    Ctl select 9 | Out-Null
    Stand 0.5 121 6
    $dirt = Count minecraft:dirt
    Click 0 120 2 up
    Start-Sleep -Milliseconds 300
    $lying = Ctl entities
    Check "a full inventory loses nothing" ($lying -match "iron_ingot") "$dirt dirt carried, iron lying around: $($lying -match 'iron_ingot')"
    Clear-Deck

    # Press: one at a time, sheets around the ingots.
    Ctl setblock 4 120 2 create:depot | Out-Null
    Ctl setblock 4 122 2 "create:mechanical_press[facing=south]" | Out-Null
    Ctl setblock 4 122 1 "create:creative_motor[facing=south]" | Out-Null
    # Spout: buckets filled one by one, some six seconds each with a pump at 16 RPM.
    Ctl setblock 8 120 2 create:depot | Out-Null
    Ctl setblock 8 122 2 create:spout | Out-Null
    Ctl setblock 6 122 2 "create:creative_fluid_tank" | Out-Null
    Ctl setblock 7 122 2 "create:mechanical_pump[facing=east]" | Out-Null
    Ctl setblock 7 123 2 "create:cogwheel[axis=x]" | Out-Null
    Ctl setblock 6 123 2 "create:creative_motor[facing=east]" | Out-Null
    # Funnel on the depot, into a chest.
    Ctl setblock 12 120 2 create:depot | Out-Null
    Ctl setblock 12 121 1 minecraft:chest | Out-Null
    # Fan with lava blowing over a depot.
    Ctl setblock 14 120 8 "create:creative_motor[facing=east]" | Out-Null
    Ctl fill 16 120 7 16 120 9 minecraft:stone | Out-Null
    Ctl setblock 17 120 8 create:depot | Out-Null
    Ctl setblock 16 120 8 minecraft:lava | Out-Null
    Ctl setblock 15 120 8 "create:encased_fan[facing=east]" | Out-Null

    Hold minecraft:iron_ingot 12
    Stand 4.5 121 5
    Click 4 120 2 up
    Has "a stack under the press" minecraft:iron_ingot 0
    Start-Sleep -Seconds 40
    Look 4 2
    Shot "03_press_some_done"
    Empty 4 2
    $iron = Count minecraft:iron_ingot; $sheets = Count create:iron_sheet
    Check "pressed one by one, none lost" ($iron + $sheets -eq 12 -and $sheets -gt 1 -and $iron -gt 0) "$iron ingots, $sheets sheets of 12"
    # Left alone until nothing is left to press; then halfway saved.
    Hold minecraft:iron_ingot 3
    Stand 4.5 121 5
    Click 4 120 2 up
    Start-Sleep -Seconds 40
    Empty 4 2
    Has "all three pressed" create:iron_sheet 3
    Hold minecraft:iron_ingot 40
    Stand 4.5 121 5
    Click 4 120 2 up

    Hold minecraft:raw_iron 64
    Stand 17.5 121 11
    Click 17 120 8 up
    $fan = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds 18
    Ctl setblock 4 122 1 minecraft:air | Out-Null
    Look 4 2
    Shot "04_press_before_restart"
    $ran = $fan.Elapsed.TotalSeconds
    Stop-Game

    Start-Game
    $script:floor = $null
    $fan.Restart()
    Ctl command "gamemode survival" | Out-Null
    Look 4 2
    Shot "05_press_after_restart"
    Empty 4 2
    $iron = Count minecraft:iron_ingot; $sheets = Count create:iron_sheet
    Check "ingots and sheets survive a restart" ($iron + $sheets -eq 40 -and $sheets -gt 0 -and $iron -gt 0) "$iron ingots, $sheets sheets of 40"
    # Blasting 64 takes 600 ticks and a little; without saving it would start over.
    while ($fan.Elapsed.TotalSeconds -lt (36 - $ran)) { Start-Sleep -Milliseconds 200 }
    Empty 17 8
    $made = Count minecraft:iron_ingot
    Check "the fan went on where it was" ($made -eq 64) ("$made iron after {0:n0} s before and {1:n0} s after, 30 needed" -f $ran, $fan.Elapsed.TotalSeconds)

    # Funnel into the chest behind it.
    Hold minecraft:gold_ingot 50
    Stand 12.5 121 5
    Click 12 120 2 up
    Has "a stack for the funnel" minecraft:gold_ingot 0
    Ctl setblock 12 121 2 "create:brass_belt_funnel[facing=south,shape=pulling]" | Out-Null
    Wait-Chest "the funnel empties the depot" 12 121 1 '"count":50,"item":"minecraft:gold_ingot"' 10
    # A pushing funnel slides a stack in from its side.
    Ctl setblock 12 121 2 "create:brass_belt_funnel[facing=south,shape=pushing]" | Out-Null
    Start-Sleep -Seconds 2
    Ctl setblock 12 121 2 minecraft:air | Out-Null
    Empty 12 2
    $gold = Count minecraft:gold_ingot
    Check "a pushing funnel loads the depot" ($gold -gt 0) "$gold gold"

    # Spout: buckets filled one by one, some six seconds each with a pump at 16 RPM.
    Ctl command "gamemode creative" | Out-Null
    Hold minecraft:water_bucket 1
    Stand 6.5 122 5
    Click 6 122 2 south
    Ctl command "gamemode survival" | Out-Null
    Hold minecraft:bucket 5
    Stand 8.5 121 5
    Click 8 120 2 up
    Start-Sleep -Milliseconds 2600
    Look 8 2
    Shot "06_spout"
    Start-Sleep -Seconds 12
    Empty 8 2
    $full = Count minecraft:water_bucket; $left = Count minecraft:bucket
    Check "buckets filled one by one, none lost" ($full -ge 2 -and $full + $left -eq 5) "$full filled, $left empty of 5"
}
finally {
    Stop-Game
    Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
