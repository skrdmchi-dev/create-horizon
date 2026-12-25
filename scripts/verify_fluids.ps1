# Builds the mod, then checks fluids in the real game: tanks, pipes, pumps, valves, filter pipes, open
# pipe ends, Spouts on Depots, belts and blocks, Item Drains, and a restart. Disposable world only.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_fluids.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "fluid-verify"
if ($Build) { $out = Join-Path $out $Build }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "FluidVerifyTemp"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Fluid verification $(Get-Date -Format s)" | Set-Content $log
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
    Ctl fill -8 120 -8 24 132 14 minecraft:air | Out-Null
    # Standing somewhere leaves a hole in the floor.
    Ctl fill -8 119 -8 24 119 14 minecraft:stone | Out-Null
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
        if ($window -ne 0) { [Win32.Window]::SetWindowPos($window, 0, 500, 250, 0, 0, 0x11) | Out-Null }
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
function State($x, $y, $z) { (Ctl block $x $y $z | ConvertFrom-Json).state }
function Is($what, $x, $y, $z, $match) { $s = State $x $y $z; Check $what ($s -match $match) $s }

# A creative tank and a running pump at x, pushing east.
function Source($x, $y, $z) {
    Ctl setblock $x $y $z create:creative_fluid_tank | Out-Null
    Ctl setblock ($x + 1) $y $z "create:mechanical_pump[facing=east]" | Out-Null
    Ctl setblock ($x + 1) ($y + 1) $z "create:cogwheel[axis=x]" | Out-Null
    Ctl setblock ($x + 2) ($y + 1) $z "create:creative_motor[facing=west]" | Out-Null
}
function Pour($bucket, $x, $y, $z) {
    Stand ($x + 0.5) $y ($z + 3.5)
    Hold $bucket 1
    Click $x $y $z south
}
function Signal($x, $y, $z) {
    if ((Ctl command "data get block $x $y $z OutputSignal") -match 'data: (\d+)') { [int]$Matches[1] } else { -1 }
}
function Within($what, $seconds, [scriptblock]$test) {
    $end = (Get-Date).AddSeconds($seconds)
    do { $ok = & $test; if ($ok) { break }; Start-Sleep -Milliseconds 400 } while ((Get-Date) -lt $end)
    Check $what ([bool]$ok) "within $seconds s"
}
$pipe = "create:fluid_pipe[down=false,east=true,north=false,south=false,up=false,waterlogged=false,west=true]"

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    Start-Game
    Ctl time 6000 | Out-Null
    Ctl fill -10 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl command "gamerule minecraft:advance_time false" | Out-Null
    Ctl command "gamemode creative" | Out-Null

    # Tank to tank through a window pipe and a valve; an open end; a filter pipe.
    Source 0 120 0
    Ctl setblock 2 120 0 "create:glass_fluid_pipe[axis=x]" | Out-Null
    Ctl setblock 3 120 0 "create:fluid_valve[facing=up,axis_along_first=false]" | Out-Null
    Ctl setblock 4 120 0 create:fluid_tank | Out-Null
    Ctl setblock 4 120 1 "minecraft:comparator[facing=north]" | Out-Null
    Source 0 120 5
    Ctl setblock 2 120 5 $pipe | Out-Null
    # Out of reach of the water the open end pours out.
    Source 13 120 5
    Ctl setblock 15 120 5 "create:smart_fluid_pipe[face=floor,facing=east]" | Out-Null
    Ctl setblock 16 120 5 create:fluid_tank | Out-Null
    Ctl setblock 16 120 6 "minecraft:comparator[facing=north]" | Out-Null
    Stand 15.4 121 7.5
    Hold minecraft:lava_bucket 1
    Click 15 120 5 up
    Pour minecraft:water_bucket 0 120 5
    Pour minecraft:water_bucket 0 120 0
    Pour minecraft:water_bucket 13 120 5
    Within "an open pipe end pours out a source block" 15 { (State 3 120 5) -match "water\[level=0" }
    Check "a closed valve lets nothing through" ((Signal 4 120 1) -eq 0) "signal $(Signal 4 120 1)"
    Check "a filter for lava stops water" ((Signal 16 120 6) -eq 0) "signal $(Signal 16 120 6)"
    Ctl setblock 3 120 -1 "create:creative_motor[facing=south]" | Out-Null
    Within "a turned valve opens and the tank fills" 12 { (Signal 4 120 1) -gt 0 }
    Stand 2.5 121 3.5
    Ctl look-at 2.5 120.3 0.5 | Out-Null
    Start-Sleep -Milliseconds 500
    Shot "01_pipe_line"

    # Joining by hand, casing, window and wrench.
    Ctl setblock 14 120 0 minecraft:stone | Out-Null
    Stand 14.5 121 4.5
    Hold create:fluid_pipe 8
    Click 14 119 1 up; Click 14 120 1 up; Click 14 119 2 up
    Is "a pipe turns towards its neighbours" 14 120 1 "south=true,up=true"
    Hold create:copper_casing 1
    Click 14 120 2 up
    Is "copper casing encases a pipe" 14 120 2 "encased_fluid_pipe.*north=true"
    Hold create:wrench 1
    Click 14 120 2 up
    Is "the wrench takes the casing off" 14 120 2 "create:fluid_pipe"
    Click 14 121 1 south
    Is "the wrench opens a window" 14 121 1 "glass_fluid_pipe.*axis=y"
    Clear-Deck

    # Spouts: a Depot, a block, and a belt.
    Source 0 122 0; Ctl setblock 2 122 0 create:spout | Out-Null
    Ctl setblock 2 120 0 create:depot | Out-Null
    Source 5 122 0; Ctl setblock 7 122 0 create:spout | Out-Null; Ctl setblock 7 120 0 minecraft:dirt | Out-Null
    Source 10 122 0; Ctl setblock 12 122 0 create:spout | Out-Null
    Ctl setblock 11 120 0 "create:shaft[axis=z]" | Out-Null; Ctl setblock 14 120 0 "create:shaft[axis=z]" | Out-Null
    Ctl setblock 11 120 -1 "create:creative_motor[facing=south]" | Out-Null
    Ctl setblock 10 120 0 minecraft:hopper | Out-Null; Ctl setblock 10 119 0 minecraft:chest | Out-Null
    Stand 12.5 120 4.5
    Hold create:belt_connector 1
    Click 11 120 0 south; Click 14 120 0 south
    Item 14.5 121.3 0.5 minecraft:glass_bottle 2
    foreach ($x in 0, 5, 10) { Pour minecraft:water_bucket $x 122 0 }
    Within "a Spout turns dirt into mud" 12 { (State 7 120 0) -match "minecraft:mud" }
    Stand 2.5 120 3.5
    Hold minecraft:bucket 1
    Click 2 120 0 up
    Start-Sleep -Milliseconds 300
    Ctl command "clear @s" | Out-Null
    Start-Sleep -Milliseconds 900
    Shot "02_spout_on_depot"
    Wait-Chest "bottles on a belt become water bottles" 10 119 0 "potion" 15
    Click 2 120 0 up
    Has "a Spout fills a bucket on a Depot" minecraft:water_bucket 1

    # Item Drains, one after the other.
    Ctl setblock 0 120 7 create:item_drain | Out-Null; Ctl setblock 1 120 7 create:item_drain | Out-Null
    Ctl setblock 0 120 8 "minecraft:comparator[facing=north]" | Out-Null
    Ctl command "summon item 0.5 120.9 7.5 {Motion:[0.05d,0.0d,0.0d],Item:{id:'minecraft:water_bucket',count:1}}" | Out-Null
    Within "a drain empties a bucket" 5 { (Signal 0 120 8) -eq 10 }
    Within "the bucket rolls over the next drain" 5 { (Ctl command "execute positioned 2.5 120 7.5 run data get entity @e[type=item,distance=..3,limit=1] Item") -match "minecraft:bucket" }

    Stop-Game
    Start-Game
    $script:floor = $null
    Start-Sleep -Milliseconds 800
    Stand 0.5 120 10.5
    # Creative players keep what they pour out, which would prove nothing.
    Ctl command "gamemode survival" | Out-Null
    Hold minecraft:honey_bottle 1
    Click 0 120 7 up
    Has "after a restart the drain still holds water and refuses honey" minecraft:honey_bottle 1
    Hold minecraft:bucket 1
    Click 0 120 7 up
    Has "as in Create, an empty bucket takes nothing out" minecraft:bucket 1
    Check "the comparator still reads it" ((Signal 0 120 8) -eq 10) "signal $(Signal 0 120 8)"
} finally {
    Stop-Game
    Start-Sleep -Seconds 1
    Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
    # Holds junctions to the shared game files, which must not be followed.
    cmd /c rd /s /q "$run\.horizon-cache" 2>$null
    Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
    Set-Location $repo
}
$failed = @(Get-Content $log | Where-Object { $_ -match "^FAIL" }).Count
Note "$failed failed. Look at the pictures in $out"
