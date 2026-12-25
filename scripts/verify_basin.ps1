# Builds the mod, then checks Basins in the real game: clicks, the Mixer and Press working on them,
# heat, the recipe filter, the spout, and a restart halfway. Only a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_basin.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "basin-verify"
if ($Build) { $out = Join-Path $out $Build }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "BasinVerifyTemp"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Basin verification $(Get-Date -Format s)" | Set-Content $log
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
    # `Ctl tp` counts as walking there, and stops at the blocks in between.
    Ctl command "tp @s $x $y $z" | Out-Null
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

Add-Type -Namespace Win32 -Name Window -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint flags);'
function Start-Game {
    $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The game did not launch, see $log" }
    $reply = Ctl wait-ready
    if ($LASTEXITCODE -ne 0) { Write-Host $reply; throw "The world did not load, see $log" }
    # Games open on top of each other, and a covered one draws nothing and takes no clicks.
    Get-CimInstance Win32_Process -Filter "Name='horizon-client.exe'" | Where-Object { $_.CommandLine -like "*$run*" } | ForEach-Object {
        $window = (Get-Process -Id $_.ProcessId).MainWindowHandle
        if ($window -ne 0) { [Win32.Window]::SetWindowPos($window, 0, 0, 0, 0, 0, 0x15) | Out-Null }
    }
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

    Ctl command "item replace entity @s armor.head with create:goggles" | Out-Null
    # A Mixer at (x, y, z) at 32 RPM: a large cogwheel on a motor of 16 beside its small one.
    function Mixer($x, $y) {
        Ctl setblock $x $y 2 create:mechanical_mixer | Out-Null
        Ctl setblock ($x + 1) $y 1 "create:large_cogwheel[axis=y]" | Out-Null
        Ctl setblock ($x + 1) ($y + 1) 1 "create:creative_motor[facing=down]" | Out-Null
    }
    function Goggles { Ctl command "item replace entity @s armor.head with create:goggles" | Out-Null; Start-Sleep -Milliseconds 300 }

    # By hand, in survival.
    Ctl setblock 0 120 2 create:basin | Out-Null
    Hold minecraft:water_bucket 1
    Stand 0.5 121 5
    Click 0 120 2 up
    Has "water poured in" minecraft:bucket 1
    Hold minecraft:water_bucket 1
    Click 0 120 2 up
    Has "a full tank refuses more" minecraft:water_bucket 1
    Check "and the water is not placed" (-not ((Ctl blocks -2 120 0 2 122 5) -match "minecraft:water")) "looked for water blocks"
    Hold minecraft:milk_bucket 1
    Click 0 120 2 up
    Has "a second fluid fits" minecraft:bucket 1
    Hold minecraft:iron_ingot 5
    Click 0 120 2 up
    Has "ordinary items are not clicked in" minecraft:iron_ingot 5
    Item 0.5 121.4 2.5 minecraft:sand 20
    Item 0.5 121.6 2.5 minecraft:iron_ingot 3
    Start-Sleep -Milliseconds 1500
    Goggles
    Look 0 2
    Shot "01_two_fluids_two_items"
    Hold "" 0
    Ctl select 9 | Out-Null
    Stand 0.5 121 5
    Click 0 120 2 up
    Has "an empty hand takes the sand" minecraft:sand 20
    Has "and the iron" minecraft:iron_ingot 3
    Hold minecraft:bucket 1
    Click 0 120 2 up
    Has "a bucket takes the water back" minecraft:water_bucket 1
    # The filter slot.
    Hold minecraft:gold_ingot 1
    Stand 0.5 121 5
    Ctl look-at 0.5 120.75 3 | Out-Null
    Start-Sleep -Milliseconds 400
    Shot "02_filter_aimed"
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 500
    Shot "03_filter_set"

    # The Mixer: eight alloys in one go, kept inside.
    Ctl setblock 4 120 2 create:basin | Out-Null
    Mixer 4 122
    Item 4.5 121.2 2.5 minecraft:andesite 8
    Item 4.5 121.3 2.5 minecraft:iron_nugget 8
    Goggles
    Stand 4.5 121 5.5
    Ctl look-at 4.5 121.2 2.5 | Out-Null
    Start-Sleep -Milliseconds 700
    Shot "04_mixer_lowering"
    Start-Sleep -Milliseconds 1200
    Shot "05_mixing"
    Start-Sleep -Milliseconds 1000
    Shot "06_mixing_later"
    Start-Sleep -Seconds 27
    Shot "07_mixed"
    Stand 4.5 121 3.7
    Ctl look-at 4.5 120.2 2.5 | Out-Null
    Start-Sleep -Milliseconds 400
    Shot "07_mixed_from_above"
    Empty 4 2
    Has "eight andesite alloys" create:andesite_alloy 8
    Has "all andesite used" minecraft:andesite 0

    # Heat: nothing without, brass with.
    Ctl setblock 8 120 2 create:basin | Out-Null
    Mixer 8 122
    Item 8.5 121.2 2.5 minecraft:copper_ingot 2
    Item 8.5 121.3 2.5 create:zinc_ingot 2
    Start-Sleep -Seconds 7
    Empty 8 2
    Has "no brass without heat" create:brass_ingot 0
    Ctl setblock 8 119 2 "create:blaze_burner[blaze=smouldering]" | Out-Null
    Ctl setblock 8 119 3 minecraft:air | Out-Null
    Hold minecraft:coal 4
    Stand 8.5 120 5.5
    Click 8 119 2 south
    Start-Sleep -Milliseconds 500
    Note ("burner: " + (Ctl block 8 119 2).Trim())
    Item 8.5 121.2 2.5 minecraft:copper_ingot 2
    Item 8.5 121.3 2.5 create:zinc_ingot 2
    Start-Sleep -Seconds 12
    Empty 8 2
    Has "four brass with heat" create:brass_ingot 4
    # Chocolate: a fluid from two items and a fluid.
    Hold minecraft:milk_bucket 1
    Stand 8.5 121 5
    Click 8 120 2 up
    Item 8.5 121.2 2.5 minecraft:sugar 2
    Item 8.5 121.3 2.5 minecraft:cocoa_beans 2
    Start-Sleep -Seconds 12
    Goggles
    Look 8 2
    Shot "08_chocolate_and_milk"

    # The Press: whole blocks, and what a filter does.
    Ctl setblock 12 120 2 create:basin | Out-Null
    Ctl setblock 12 122 2 "create:mechanical_press[facing=south]" | Out-Null
    Ctl setblock 12 122 1 "create:creative_motor[facing=south]" | Out-Null
    Hold minecraft:gold_block 1
    Stand 12.5 121 5
    Ctl look-at 12.5 120.75 3 | Out-Null
    Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null
    Item 12.5 121.2 2.5 minecraft:iron_ingot 18
    Start-Sleep -Seconds 16
    Empty 12 2
    Has "the filter keeps other blocks from being made" minecraft:iron_ingot 18
    Hold minecraft:iron_block 1
    Stand 12.5 121 5
    Ctl look-at 12.5 120.75 3 | Out-Null
    Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null
    Item 12.5 121.2 2.5 minecraft:iron_ingot 18
    Stand 12.5 121 5.5
    Ctl look-at 12.5 121.2 2.5 | Out-Null
    # Down after about two seconds at 16 RPM.
    Start-Sleep -Milliseconds 1200
    foreach ($n in 10..23) { Shot "09_press_$n" }
    Start-Sleep -Seconds 24
    Empty 12 2
    Has "two iron blocks" minecraft:iron_block 2
    Has "of all 18 ingots" minecraft:iron_ingot 0

    # The spout: into a Depot, and a fluid into another Basin.
    Ctl setblock 16 121 2 create:basin | Out-Null
    Ctl setblock 17 120 2 create:depot | Out-Null
    Mixer 16 123
    Ctl setblock 20 121 2 create:basin | Out-Null
    Ctl setblock 21 120 2 create:basin | Out-Null
    Ctl setblock 20 120 2 "create:blaze_burner[blaze=smouldering]" | Out-Null
    Mixer 20 123
    Hold minecraft:coal 4
    Stand 20.5 120 5.5
    Click 20 120 2 south
    Item 16.5 122.2 2.5 minecraft:andesite 3
    Item 16.5 122.3 2.5 minecraft:iron_nugget 3
    Item 20.5 122.2 2.5 minecraft:honey_block 1
    Start-Sleep -Seconds 1
    Check "the spout turns to the Depot" ((Ctl block 16 121 2) -match "facing=east|east") (Ctl block 16 121 2).Trim()
    Goggles
    Stand 18 122 6
    Ctl look-at 18 120.8 2.5 | Out-Null
    foreach ($n in 10..29) { Shot "10_spout_$n" }
    Start-Sleep -Seconds 12
    Stand 19.5 122 6
    Ctl look-at 19.5 120.8 2.5 | Out-Null
    Start-Sleep -Milliseconds 400
    Shot "11_spouts_done"
    Empty 17 2
    # A Depot takes a stack only while it is empty: the others wait in the Basin.
    Has "one alloy on the Depot" create:andesite_alloy 1
    Start-Sleep -Seconds 2
    Empty 17 2
    Has "then the next" create:andesite_alloy 1
    Hold minecraft:bucket 1
    Stand 21.5 121 5
    Click 21 120 2 up
    Has "honey in the lower Basin" create:honey_bucket 1
    # A Wrench on the spout turns it off.
    Hold create:wrench 1
    Stand 19 121 2.5
    Ctl look-at 17 121.6 2.5 | Out-Null
    Start-Sleep -Milliseconds 400
    Ctl mouse right click | Out-Null
    Start-Sleep -Seconds 1
    Check "the Wrench closes the spout" ((Ctl block 16 121 2) -match "down") (Ctl block 16 121 2).Trim()

    # A restart in the middle of mixing.
    Item 4.5 121.2 2.5 minecraft:andesite 6
    Item 4.5 121.3 2.5 minecraft:iron_nugget 6
    Start-Sleep -Seconds 7
    Stop-Game
    Start-Game
    $script:floor = $null
    Ctl command "gamemode survival" | Out-Null
    Look 0 2
    Shot "12_filter_after_restart"
    Check "the closed spout stays closed" ((Ctl block 16 121 2) -match "down") (Ctl block 16 121 2).Trim()
    Start-Sleep -Seconds 25
    Empty 4 2
    Has "mixing went on after the restart" create:andesite_alloy 6
    # Breaking a Basin drops what it held.
    Item 0.5 121.4 2.5 minecraft:sand 7
    Start-Sleep -Milliseconds 1200
    Ctl setblock 0 120 2 minecraft:air | Out-Null
    Start-Sleep -Milliseconds 500
    Check "a broken Basin drops its items" ((Ctl entities 40 item) -match "sand") "looked for sand"
}
finally {
    Stop-Game
    Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
