# Builds the mod, then assembles, turns, reloads and stops a windmill in the real game, and places,
# dyes and shears sails. Only disposable worlds are touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_windmill.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    # "mill" and "sails" can run at the same time.
    [ValidateSet("", "mill", "sails")][string]$Part = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "windmill-verify"
if ($Build) { $out = Join-Path $out $Build }
if ($Part) { $out = Join-Path $out $Part }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "WindmillVerify$Part"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Windmill verification $(Get-Date -Format s)" | Set-Content $log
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
        if ($window -ne 0) { [Win32.Window]::SetWindowPos($window, 0, $(if ($Part -eq "sails") { 980 } else { 20 }), 120, 0, 0, 0x11) | Out-Null }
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

function Aim($x, $y, $z) {
    Ctl look-at $x $y $z | Out-Null
    Start-Sleep -Milliseconds 250
}
function Use($x, $y, $z) {
    Aim $x $y $z
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 500
}
# A corner of the bearing's side, away from the value box.
function Toggle { Use 7.0 125.15 3.85 }
function Health { [double](Ctl state | Select-String '"health":\s*([\d.]+)').Matches[0].Groups[1].Value }

function Test-Mill {
    Stand 9.8 125 5.2
    Hold "minecraft:stick" 0
    Ctl command "item replace entity @s armor.head with create:goggles" | Out-Null
    Ctl setblock 6 125 3 "create:windmill_bearing[facing=north]" | Out-Null
    Ctl setblock 6 125 4 "create:shaft[axis=z]" | Out-Null
    Ctl setblock 6 125 5 "create:speedometer[facing=up,axis_along_first=false]" | Out-Null
    Ctl setblock 6 125 2 minecraft:slime_block | Out-Null
    Ctl setblock 6 125 1 "minecraft:chest[facing=north]" | Out-Null
    Ctl container 6 125 1 minecraft:diamond 7 | Out-Null
    foreach ($i in 1..1) { foreach ($p in @(@($i, 0), @(-$i, 0), @(0, $i), @(0, -$i))) { Ctl setblock (6 + $p[0]) (125 + $p[1]) 2 "create:white_sail[facing=north]" | Out-Null } }
    $chest = (Ctl container 6 125 1).Trim()
    Note "chest: $chest"

    Toggle
    Check "4 sails are not enough" ((State 6 126 2) -match "white_sail") (State 6 126 2)
    Aim 7.0 125.15 3.85; Start-Sleep -Milliseconds 500; Shot "01_too_few"

    foreach ($i in 2..4) { foreach ($p in @(@($i, 0), @(-$i, 0), @(0, $i), @(0, -$i))) { Ctl setblock (6 + $p[0]) (125 + $p[1]) 2 "create:red_sail[facing=north]" | Out-Null } }
    Toggle
    Check "16 sails leave the world" ((State 6 129 2) -match "air" -and (State 6 125 1) -match "air") "$(State 6 129 2), $(State 6 125 1)"
    Aim 7.0 125.15 3.85; Start-Sleep -Milliseconds 500; Shot "02_turning"
    Stand 9.5 126 -6.5; Aim 6.5 125.5 2.5
    foreach ($n in 1..3) { Shot "03_front_$n"; Start-Sleep -Milliseconds 1500 }
    Check "nothing dropped" ((Ctl entities 24 item) -match '"entities":\[\]') ((Ctl entities 24 item) -replace "\s+", " ")
    Stand 9.5 126 8.5; Aim 6.5 125.5 5.5; Start-Sleep -Milliseconds 500; Shot "04_speed"

    # The other way round, on the value box.
    Stand 9.8 125 5.2
    Aim 7.0 125.5 3.62; Start-Sleep -Milliseconds 400; Shot "05_value_box"
    Ctl mouse right down | Out-Null; Start-Sleep -Milliseconds 900; Shot "06_board"
    Ctl drag-at right 208 119 222 119 | Out-Null; Start-Sleep -Milliseconds 800
    # The board opens on what is set.
    Ctl mouse right down | Out-Null; Start-Sleep -Milliseconds 900; Shot "07_board_again"
    Ctl drag-at right 222 119 222 119 | Out-Null; Start-Sleep -Milliseconds 600
    Aim 7.0 125.5 3.62; Start-Sleep -Milliseconds 400; Shot "08_reversed"
    Stand 8.6 125 4.6; Aim 7.0 125.2 3.62; Start-Sleep -Milliseconds 400; Shot "08_icon"
    Stand 9.8 125 5.2
    Aim 6.5 125.5 5.5; Start-Sleep -Milliseconds 400; Shot "08_speed"

    Ctl save | Out-Null
    Stop-Game; Start-Game
    $script:floor = $null
    Stand 9.5 126 -6.5; Aim 6.5 125.5 2.5; Start-Sleep -Milliseconds 1000
    foreach ($n in 1..2) { Shot "09_reloaded_$n"; Start-Sleep -Milliseconds 1500 }
    Check "still out of the world after a restart" ((State 6 129 2) -match "air") (State 6 129 2)
    Stand 9.8 125 5.2
    Toggle
    Check "the sails are back" ((State 6 129 2) -match "red_sail.*north" -and (State 10 125 2) -match "red_sail" -and (State 6 125 2) -match "slime") "$(State 6 129 2), $(State 10 125 2)"
    $after = (Ctl container 6 125 1).Trim()
    Check "the chest kept its items" ($after -match "diamond" -and $after -eq $chest) $after

    Toggle
    Check "it starts again" ((State 6 129 2) -match "air") (State 6 129 2)
    Ctl setblock 6 125 3 minecraft:air | Out-Null; Start-Sleep -Milliseconds 700
    Check "losing the bearing puts it back" ((State 6 129 2) -match "red_sail") (State 6 129 2)
    Shot "10_stopped"
    Ctl setblock 6 125 3 "create:windmill_bearing[facing=north]" | Out-Null
    Ctl setblock 6 125 1 "create:depot" | Out-Null; Start-Sleep -Milliseconds 300
    Toggle
    Check "a machine with contents is taken along" ((State 6 129 2) -notmatch "red_sail" -and (State 6 125 1) -match "depot|air") (State 6 125 1)
    Aim 7.0 125.15 3.85; Start-Sleep -Milliseconds 500; Shot "11_refused"
}

function Test-Sails {
    Stand 6.5 124 4.7
    Ctl setblock 6 125 1 "create:white_sail[facing=south]" | Out-Null
    Ctl command "gamemode survival" | Out-Null
    Hold "create:white_sail" 5
    Aim 6.9 125.5 1.6; Start-Sleep -Milliseconds 400; Shot "01_ghost"
    Use 6.9 125.5 1.6
    Check "the next sail goes to the right" ((State 7 125 1) -match "white_sail.*south") (State 7 125 1)
    Has "one used" "create:white_sail" 4
    Use 6.5 125.9 1.6
    Check "and above" ((State 6 126 1) -match "white_sail.*south") (State 6 126 1)
    Hold "minecraft:red_dye" 3
    Use 6.5 125.5 1.6
    Check "dye colours the sail" ((State 6 125 1) -match "red_sail" -and (State 7 125 1) -match "white_sail") "$(State 6 125 1), $(State 7 125 1)"
    Use 6.9 125.5 1.6
    Check "then its neighbour" ((State 7 125 1) -match "red_sail" -and (State 6 126 1) -match "white_sail") "$(State 7 125 1), $(State 6 126 1)"
    Hold "minecraft:shears" 1
    Use 6.5 126.5 1.6
    Check "shears leave the frame" ((State 6 126 1) -match "sail_frame") (State 6 126 1)
    Shot "02_painted"
    Hold "create:windmill_bearing" 1
    Ctl setblock 6 124 1 minecraft:stone | Out-Null
    Use 6.5 124.5 2.0
    Check "a bearing placed by hand faces the player" ((State 6 124 2) -match "windmill_bearing.*south") (State 6 124 2)
    Ctl fill 5 120 7 9 120 11 "create:white_sail[facing=up]" | Out-Null
    Ctl command "tp @s 7.5 132 9.5" | Out-Null
    $top = 0; $low = $false
    $end = (Get-Date).AddSeconds(4)
    while ((Get-Date) -lt $end) {
        $y = [double]((Ctl state | Select-String '"position":\s*\[\s*[-\d.]+,\s*([-\d.]+)').Matches[0].Groups[1].Value)
        if ($y -lt 121) { $low = $true }
        if ($low -and $y -gt $top) { $top = $y }
    }
    Check "a canvas sail is soft to fall on" ((Health) -eq 20) "health $(Health), bounced to $top"
}

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    Start-Game
    Ctl time 6000 | Out-Null
    Ctl fill -10 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl command "gamerule minecraft:advance_time false" | Out-Null
    Ctl command "gamemode creative" | Out-Null
    if ($Part -ne "sails") { Test-Mill }
    if ($Part -ne "mill") { Clear-Deck; Test-Sails }
} finally {
    Stop-Game
    Set-Location $repo
    Remove-Item -Recurse -Force "$run\saves\$world", "$run\.horizon-cache" -ErrorAction SilentlyContinue
}
Note ("done in {0:n0} s" -f ((Get-Date) - $started).TotalSeconds)
