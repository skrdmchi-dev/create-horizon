# Drives the real game and checks the Chain Conveyor: joining and parting two of them, packages
# on their chains, riding along, Package Frogports, and a restart. The parts run side by side, each in its own game, world and folder.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_chains.ps1 -Build native-c666da0-...
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "join", "carry", "ride", "frog")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "chains-verify\$Tag"
$parts = "join", "carry", "ride", "frog"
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
$world = "ChainsVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Chain Conveyor verification $(Get-Date -Format s), $Build" | Set-Content $log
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
    $n = [math]::Max(0, [array]::IndexOf($parts, $Part)) + 0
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
    Do-Ctl options-set guiScale 2

    function Restart {
        Do-Ctl quit; foreach ($n in 1..60) { Start-Sleep -Milliseconds 500; if (-not (Get-CimInstance Win32_Process -Filter "Name='horizon-client.exe'" | Where-Object { $_.CommandLine -like "*$run*" })) { break } }
        $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
        $reply = Ctl wait-ready
        if ($LASTEXITCODE -ne 0) { throw "The world did not load again, see $log" }
        Place-Window
        Do-Ctl wait 20
    }
    function Block($x, $y, $z) { (Ctl block $x $y $z).Trim() }
    function Click($x, $y, $z) { Do-Ctl look-at $x $y $z; Start-Sleep -Milliseconds 250; Do-Ctl mouse right click; Do-Ctl wait 3 }
    function Hold($item, $n) { Do-Ctl command "item replace entity @s hotbar.0 with $item $n"; Do-Ctl select 1; Do-Ctl wait 2 }
    function Texts { (Ctl messages).Trim() }
    function State($what, $match, $x, $y, $z) {
        $found = Block $x $y $z
        Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, $found)
    }
    function Has($what, $test) {
        $reply = Ctl command "execute if $test"
        Note ("{0} {1}: {2}" -f $(if ($reply -match "passed") { "PASS" } else { "FAIL" }), $what, $reply.Trim())
    }
    # The chat hides what is on the ground.
    function Quiet { Do-Ctl wait 230 }
    function Hasnt($what, $test) {
        $reply = Ctl command "execute if $test"
        Note ("{0} {1}: {2}" -f $(if ($reply -match "failed") { "PASS" } else { "FAIL" }), $what, $reply.Trim())
    }
    function Holds($what, $match, $x, $y, $z) {
        $found = (Ctl container $x $y $z).Trim() -replace ",null", ""
        Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, $found)
    }
    Do-Ctl command "gamerule minecraft:send_command_feedback true"

    function Aim($x, $y, $z, $face) { Do-Ctl look-at block $x $y $z $face; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 4 }
    function Says($what, $match) { $found = Texts; Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, $found.Substring(0, [math]::Min(160, $found.Length))) }
    function Sneak($on) { Do-Ctl key shift $(if ($on) { "down" } else { "up" }); Do-Ctl wait 3 }
    function Entity-Near($what, $match) { $found = (Ctl entities).Trim(); Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, $found.Substring(0, [math]::Min(300, $found.Length))) }
    # Two conveyors ten blocks apart, the left one driven from below, and a saw's worth of shaft on the right one.
    Do-Ctl setblock 2 121 3 "create:creative_motor[facing=up]"
    Do-Ctl setblock 2 122 3 create:chain_conveyor
    # The front chain runs from (3.5, 122.4, 4.2) to (11.5, 122.4, 4.2), the back one at z 2.8 the other way.
    function Join {
        Do-Ctl setblock 12 122 3 create:chain_conveyor
        Hold "minecraft:iron_chain" 64
        Stand 4.5 120 7.0; Click 2.5 122.5 3.5; Stand 10.5 120 7.0; Do-Ctl look-at 12.5 122.5 3.5; Do-Ctl wait 5
    }

    if ($Part -eq "join") {
        Hold "create:chain_conveyor" 5; Do-Ctl setblock 12 121 3 minecraft:stone; Stand 11.0 121 6.5; Aim 12 121 3 up; State "it is placed" "chain_conveyor" 12 122 3
        Do-Ctl setblock 13 121 4 minecraft:stone; Stand 15.5 121 6.5; Aim 13 121 4 up; State "none beside another" "air" 13 122 4
        foreach ($p in @(@(13, 121, 4), @(12, 121, 3))) { Do-Ctl setblock $p[0] $p[1] $p[2] minecraft:air }
        Do-Ctl command "gamemode survival"; Join; Shot "01_can_connect"; Says "it says so" "Can Connect"
        Do-Ctl mouse right click; Do-Ctl wait 5; Has "four chains were paid" "items entity @s container.* minecraft:iron_chain[count=60]"
        Do-Ctl select 9; Stand 7.0 120 9.5; Do-Ctl look-at 7.0 122 3.5; Do-Ctl wait 3; Shot "02_connected_1"; Do-Ctl wait 7; Shot "02_connected_2"
        Stand 4.5 121 6.0; Do-Ctl look-at 3.0 122.5 3.5; Do-Ctl wait 3; Shot "03_close"
        # From here the back chain cannot be hit by mistake.
        Hold "create:wrench" 1; Do-Ctl command "item replace entity @s hotbar.1 with minecraft:iron_chain 60"; Stand 7.5 120 6.8; Do-Ctl look-at 7.5 122.375 4.22; Do-Ctl wait 4; Shot "04_wrench"
        Sneak $true; Do-Ctl wait 3; Do-Ctl mouse right click; Do-Ctl wait 2; Shot "05_parted"; Do-Ctl wait 3; Sneak $false
        Has "the chains are back" "items entity @s container.* minecraft:iron_chain[count=64]"
        # Again, and then broken.
        Do-Ctl command "clear @s"; Join; Do-Ctl mouse right click; Do-Ctl wait 5
        Do-Ctl setblock 12 122 3 minecraft:air; Do-Ctl wait 8; Entity-Near "its chains fall" "iron_chain"; Shot "06_fallen"
    }

    if ($Part -eq "carry") {
        Join; Do-Ctl mouse right click; Do-Ctl wait 5
        $box = 'create:cardboard_package_12x12[create:package_address="Farm"]'
        Hold $box 1; Stand 5.5 120 7.0; Do-Ctl look-at 5.5 122.375 4.22; Do-Ctl wait 4; Shot "01_aim"
        Do-Ctl command "gamemode survival"; Do-Ctl mouse right click; Do-Ctl wait 4; Shot "02_hung"
        Hasnt "it left the hand" "items entity @s container.* #create:packages"
        Stand 7.0 120 8.5; Do-Ctl look-at 7.0 122 3.5; foreach ($n in 1..3) { Do-Ctl wait 30; Shot "03_travels_$n" }
        # No port takes it: it circles on the second wheel.
        Do-Ctl wait 60; Stand 10.0 120 7.5; Do-Ctl look-at 12.0 122 3.5; foreach ($n in 1..3) { Do-Ctl wait 25; Shot "04_circles_$n" }
        Restart; Do-Ctl select 1; Stand 10.0 120 7.5; Do-Ctl look-at 12.0 122 3.5; Do-Ctl wait 10; Shot "05_after_restart"
        # Hung up again, and taken off with an empty hand.
        Hold $box 1; Stand 5.5 120 7.0; Do-Ctl look-at 5.5 122.375 4.22; Do-Ctl wait 4; Do-Ctl mouse right click; Do-Ctl wait 4
        Hasnt "it hangs again" "items entity @s container.* #create:packages"
        Do-Ctl look-at 5.6 121.9 4.22; Do-Ctl wait 2; Do-Ctl mouse right click; Do-Ctl wait 4; Has "an empty hand takes it" "items entity @s container.* #create:packages"
        Do-Ctl command "clear @s"; Do-Ctl setblock 12 122 3 minecraft:air; Do-Ctl wait 10; Stand 8.0 120 8.0; Do-Ctl look-at 12.0 120.3 3.5; Do-Ctl wait 3; Shot "06_broken"
    }

    if ($Part -eq "frog") {
        Join; Do-Ctl mouse right click; Do-Ctl wait 5
        foreach ($x in 5, 9) { Do-Ctl setblock $x 120 4 "minecraft:barrel[facing=up]" }
        Do-Ctl command 'item replace block 5 120 4 container.0 with create:cardboard_package_12x12[create:package_address="Farm"]'
        Hold "create:package_frogport" 5
        # The one that catches, sneaking so that the barrel stays shut.
        Stand 9.5 120 7.0; Do-Ctl look-at 9.5 122.375 4.22; Do-Ctl wait 4; Shot "01_aim"; Do-Ctl mouse right click; Do-Ctl wait 3
        Do-Ctl look-at 9.5 121.0 4.7; Do-Ctl wait 4; Shot "02_can_connect"; Says "it says so" "Can Connect"
        Sneak $true; Do-Ctl look-at 9.5 121.0 4.5; Do-Ctl wait 3; Do-Ctl mouse right click; Do-Ctl wait 4; Sneak $false; State "it is placed" "package_frogport" 9 121 4
        Do-Ctl select 9; Click 9.5 121.4 4.5; Do-Ctl wait 6; Shot "03_window"; Do-Ctl click-at 320 78; Do-Ctl type "Farm"; Do-Ctl wait 3; Shot "04_named"; Do-Ctl click-at 406 152; Do-Ctl wait 6
        # The one that sends.
        Do-Ctl select 1; Stand 5.5 120 7.0; Do-Ctl look-at 5.5 122.375 4.22; Do-Ctl wait 4; Do-Ctl mouse right click; Do-Ctl wait 3
        Sneak $true; Do-Ctl look-at 5.5 121.0 4.5; Do-Ctl wait 3; Do-Ctl mouse right click; Do-Ctl wait 2; Shot "05_sends_1"; Do-Ctl wait 2; Shot "05_sends_2"; Do-Ctl wait 2; Shot "05_sends_3"; Do-Ctl wait 3; Sneak $false; Shot "05_sends_4"
        Do-Ctl select 9; Stand 9.0 120 7.5; Do-Ctl look-at 8.8 121.8 4.2
        Do-Ctl wait 35; foreach ($n in 1..15) { Do-Ctl wait 1; Shot ("06_catches_{0:d2}" -f $n) }
        Do-Ctl wait 60; Holds "it lies in the barrel below" "cardboard_package_12x12" 9 120 4; Has "the advancement" "entity @s[advancements={create:frogport=true}]"
        # One on stone opens by itself; without a chain it says so.
        Do-Ctl setblock 7 120 4 minecraft:stone; Do-Ctl select 1; Stand 7.5 120 7.0; Do-Ctl look-at 7.5 122.375 4.22; Do-Ctl wait 4; Do-Ctl mouse right click; Do-Ctl wait 3; Do-Ctl look-at 7.5 121.0 4.5; Do-Ctl wait 3; Do-Ctl mouse right click; Do-Ctl wait 8; Shot "07_opens"; Do-Ctl click-at 406 152; Do-Ctl wait 5
        Do-Ctl setblock 3 120 7 minecraft:stone; Stand 5.5 120 8.5; Aim 3 120 7 up; Says "without a chain" "No target"; Shot "08_no_target"
        Hold "create:goggles" 1; Stand 9.5 120 7.0; Click 9.5 121.4 4.5; Do-Ctl wait 4; Shot "09_goggles"
        Restart; Do-Ctl select 9; Stand 9.5 120 7.0; Do-Ctl look-at 9.5 121.4 4.5; Do-Ctl wait 10; Shot "10_after_restart"
        # After the restart it still catches: the next package comes from the first barrel.
        Do-Ctl command "item replace block 9 120 4 container.0 with minecraft:air"
        Do-Ctl command 'item replace block 5 120 4 container.0 with create:cardboard_package_10x8[create:package_address="Farm"]'
        Do-Ctl wait 240; Holds "it works after a restart" "cardboard_package_10x8" 9 120 4
    }

    if ($Part -eq "ride") {
        Join; Do-Ctl mouse right click; Do-Ctl wait 5; Do-Ctl command "gamemode survival"
        Hold "create:wrench" 1; Stand 5.5 120 6.6; Do-Ctl look-at 5.5 122.375 4.22; Do-Ctl wait 4; Do-Ctl mouse right click; Do-Ctl wait 3; Shot "01_on"; Says "how to let go" "Press"
        Do-Ctl look -90 0; Do-Ctl wait 40; Shot "02_rides"
        $at = @(); foreach ($n in 1..4) { $s = Ctl state; if ($s -match '"pos(?:ition)?":\[(-?[\d.]+),(-?[\d.]+),(-?[\d.]+)') { $at += "$($Matches[1]) $($Matches[2]) $($Matches[3])" }; Do-Ctl wait 25 }
        Note "at $($at -join ' | ')"
        Do-Ctl look 90 0; Do-Ctl wait 90; Shot "03_back"; $s = Ctl state; if ($s -match '"pos(?:ition)?":\[(-?[\d.]+),(-?[\d.]+),(-?[\d.]+)') { Note "then at $($Matches[1]) $($Matches[2]) $($Matches[3])" }
        Sneak $true; Do-Ctl wait 10; Sneak $false; Do-Ctl wait 10; Shot "04_off"; $s = Ctl state; if ($s -match '"pos(?:ition)?":\[(-?[\d.]+),(-?[\d.]+),(-?[\d.]+)') { Note "off at $($Matches[1]) $($Matches[2]) $($Matches[3])" }
    }
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
