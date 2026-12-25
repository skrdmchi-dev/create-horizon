# Builds the mod, then glues blocks, turns them on a Mechanical Bearing, lands and reloads them in
# the real game. Only disposable worlds are touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_glue.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    # "bearing" and "glue" can run at the same time.
    [ValidateSet("", "bearing", "glue")][string]$Part = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "glue-verify"
if ($Build) { $out = Join-Path $out $Build }
if ($Part) { $out = Join-Path $out $Part }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "GlueVerify$Part"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Glue verification $(Get-Date -Format s)" | Set-Content $log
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
        if ($window -ne 0) { [Win32.Window]::SetWindowPos($window, 0, $(if ($Part -eq "glue") { 980 } else { 20 }), 120, 0, 0, 0x11) | Out-Null }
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
function Row { "$(State 6 125 2) | $(State 7 125 2) | $(State 8 125 2)" }
function Motor($on) {
    Ctl setblock 6 125 4 $(if ($on) { "create:creative_motor[facing=north]" } else { "minecraft:air" }) | Out-Null
}
function Step([int]$n) { Ctl command "tick step $n" | Out-Null; Start-Sleep -Milliseconds (300 + 50 * $n) }

# From the north, where the turning structure is.
function Glue-Row {
    Stand 7.5 125 -1.7
    Hold "create:super_glue" 1
    Use 6.5 125.5 2.0
    Aim 8.5 125.5 2.0; Start-Sleep -Milliseconds 500
}

function Test-Bearing {
    Ctl setblock 6 125 3 "create:mechanical_bearing[facing=north]" | Out-Null
    Ctl setblock 6 125 2 minecraft:oak_planks | Out-Null
    Ctl setblock 7 125 2 "minecraft:oak_log[axis=x]" | Out-Null
    Ctl setblock 8 125 2 "minecraft:oak_stairs[facing=east]" | Out-Null
    Ctl setblock 6 125 1 "minecraft:lever[face=wall,facing=north]" | Out-Null
    Stand 9.8 125 5.2; Hold "minecraft:stick" 0
    Ctl command "item replace entity @s armor.head with create:goggles" | Out-Null
    Toggle
    Check "a still bearing doesn't assemble" ((State 6 125 2) -match "planks") (Row)
    Motor $true; Start-Sleep -Milliseconds 700
    Check "without glue only the front block and its lever turn" ((State 6 125 2) -match "air" -and (State 6 125 1) -match "air" -and (State 7 125 2) -match "log") (Row)
    Aim 7.0 125.15 3.85; Start-Sleep -Milliseconds 400; Shot "01_running"
    Motor $false; Start-Sleep -Milliseconds 700
    Check "it lands when the shaft stops" ((State 6 125 2) -match "planks") (Row)
    Ctl setblock 6 125 1 "minecraft:lever[face=wall,facing=north]" | Out-Null

    Glue-Row; Shot "02_gluing"
    Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 400; Shot "03_glued"
    Hold "minecraft:stick" 0
    Stand 9.5 126 -5.5
    Ctl command "tick freeze" | Out-Null
    Motor $true; Step 3; Aim 6.5 125.5 2.5; Shot "04_turned_a_little"
    Check "with glue all three turn" ((State 6 125 2) -match "air" -and (State 7 125 2) -match "air" -and (State 8 125 2) -match "air") (Row)
    Step 17; Shot "05_a_quarter"
    Motor $false; Step 4
    $up = "$(State 6 126 2) | $(State 6 127 2)"; $down = "$(State 6 124 2) | $(State 6 123 2)"
    Check "they land a quarter further, turned" ("$up $down" -match "oak_log\[axis=y\] \| minecraft:oak_stairs") "up $up, down $down"
    Note "stairs and lever: $(State 6 127 2)$(State 6 123 2), $(State 6 125 1)"
    Shot "06_landed"
    Ctl command "tick unfreeze" | Out-Null

    # The glue turned along with them.
    Motor $true; Start-Sleep -Milliseconds 600
    Check "the glue came along" ("$(State 6 126 2)$(State 6 127 2)$(State 6 124 2)$(State 6 123 2)" -notmatch "oak") "$(State 6 126 2), $(State 6 124 2)"
    foreach ($n in 1..2) { Shot "07_turning_$n"; Start-Sleep -Milliseconds 700 }
    Stand 9.8 125 5.2
    Toggle
    Check "an empty hand puts it back at once" ((State 6 125 2) -match "planks") (Row)
    Toggle
    Check "and starts it again" ((State 6 125 2) -match "air") (Row)

    Aim 7.0 125.5 3.62; Start-Sleep -Milliseconds 400; Shot "08_value_box"
    Ctl mouse right down | Out-Null; Start-Sleep -Milliseconds 900; Shot "09_board"
    Ctl drag-at right 201 119 229 119 | Out-Null; Start-Sleep -Milliseconds 700
    Shot "10_never_place"
    Motor $false; Start-Sleep -Milliseconds 700
    Check "never placing keeps it out" ((State 6 125 2) -match "air") (Row)
    Ctl save | Out-Null
    Stop-Game; Start-Game
    $script:floor = $null
    Stand 9.5 126 -5.5; Hold "minecraft:stick" 0; Aim 6.5 125.5 2.5; Start-Sleep -Milliseconds 800; Shot "11_reloaded"
    Check "still out after a restart" ((State 6 125 2) -match "air") (Row)
    Ctl setblock 6 125 3 minecraft:air | Out-Null; Start-Sleep -Milliseconds 700
    Check "losing the bearing puts it back" ((State 6 125 2) -match "planks") (Row)
    Hold "create:super_glue" 1; Start-Sleep -Milliseconds 400; Shot "12_glue_after_restart"
}

function Test-Glue {
    Ctl fill 5 125 1 8 125 1 minecraft:oak_planks | Out-Null
    Ctl setblock 8 126 1 minecraft:oak_planks | Out-Null
    Ctl setblock 5 127 1 minecraft:oak_planks | Out-Null
    Stand 6.9 124 4.7
    Ctl command "gamemode survival" | Out-Null
    Hold "create:super_glue" 1
    Use 5.5 125.5 2.0; Shot "01_first"
    Aim 5.5 127.5 2.0; Start-Sleep -Milliseconds 500; Shot "02_not_connected"
    Aim 8.5 126.5 2.0; Start-Sleep -Milliseconds 500; Shot "03_box"
    Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 350; Shot "04_applied"
    Note "glue in hand: $((Ctl inventory) -replace '\s+', ' ' -replace 'null,? ?', '')"
    Start-Sleep -Milliseconds 2300
    Aim 7.5 125.5 2.0; Start-Sleep -Milliseconds 400; Shot "05_selected"
    Aim 6.0 128.2 2.0; Start-Sleep -Milliseconds 400; Shot "06_passive"
    Aim 7.5 125.5 2.0
    Ctl mouse left click | Out-Null; Start-Sleep -Milliseconds 500; Shot "07_removed"
    Check "the block under the glue stays" ((State 7 125 1) -match "planks") (State 7 125 1)
    Ctl mouse left down | Out-Null; Start-Sleep -Milliseconds 3500; Ctl mouse left up | Out-Null
    Check "glue breaks no blocks" ((State 7 125 1) -match "planks") (State 7 125 1)
    Use 5.5 125.5 2.0
    Ctl key shift down | Out-Null; Start-Sleep -Milliseconds 300
    Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 300; Shot "08_discarded"
    Ctl key shift up | Out-Null

    # In the off hand it glues what is placed.
    Hold "minecraft:stone" 8
    Ctl command "item replace entity @s weapon.offhand with create:super_glue" | Out-Null
    Start-Sleep -Milliseconds 300
    Use 6.5 125.95 1.9
    Use 6.5 125.5 2.0
    Check "stone placed" ((State 6 125 2) -match "stone") (State 6 125 2)
    Shot "09_offhand"
    Note "off hand: $((Ctl inventory) -replace '\s+', ' ' -replace 'null,? ?', '')"
    Hold "create:super_glue" 1
    Stand 9.5 126 5.5; Aim 6.5 125.5 2.0; Start-Sleep -Milliseconds 500; Shot "10_offhand_box"
}

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    Start-Game
    Ctl time 6000 | Out-Null
    Ctl fill -10 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl command "gamerule minecraft:advance_time false" | Out-Null
    Ctl command "gamerule minecraft:send_command_feedback false" | Out-Null
    Ctl command "gamemode creative" | Out-Null
    if ($Part -ne "glue") { Test-Bearing }
    if ($Part -ne "bearing") { Clear-Deck; Test-Glue }
} finally {
    Stop-Game
    Set-Location $repo
    Remove-Item -Recurse -Force "$run\saves\$world", "$run\.horizon-cache" -ErrorAction SilentlyContinue
}
Note ("done in {0:n0} s" -f ((Get-Date) - $started).TotalSeconds)
