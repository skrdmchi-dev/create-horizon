# Drives the real game and checks Stock Links and the Stock Ticker: placing and tuning them, ordering on the
# Stock Keeper's screen, and a restart. The parts run side by side, each in its own game, world and folder.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_stock.ps1 -Build native-c666da0-...
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "order", "links", "request", "restock", "recipe", "merge", "shop", "keeper", "list", "attributes", "categories", "crafting", "clipboard", "copying")][string]$Part = "",
    # Where the "+" of the recipe is, for the part "crafting".
    [int[]]$Plus = @(390, 136),
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "stock-verify\$Tag"
$parts = "order", "links", "request", "restock", "recipe", "merge", "shop", "keeper", "list", "attributes", "categories", "crafting", "clipboard", "copying"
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
$world = "StockVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Stock network verification $(Get-Date -Format s), $Build" | Set-Content $log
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
    # A barrel with a Packager on top, and room for a link on that.
    function Store($x, $z, $items) {
        Do-Ctl setblock $x 120 $z "minecraft:barrel[facing=up]"
        Do-Ctl setblock $x 121 $z "create:packager[facing=up,linked=false,powered=false]"
        $n = 0; foreach ($i in $items) { Do-Ctl command "item replace block $x 120 $z container.$n with $i"; $n++ }
    }
    function Says($what, $match) { $found = Texts; Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, $found.Substring(0, [math]::Min(160, $found.Length))) }

    if ($Part -eq "order") {
        Store 2 2 @("minecraft:wheat 64", "minecraft:wheat 64", "minecraft:diamond 5", "minecraft:oak_log 30")
        Store 5 2 @("minecraft:wheat 20", "minecraft:iron_ingot 64")
        Hold "create:stock_link" 1; Stand 4.0 121 5.0; Aim 2 121 2 south; State "the link is on the side of the Packager" "stock_link\[face=wall,facing=south" 2 121 3
        State "the Packager knows it" "linked=true" 2 121 2
        # Tuned to the first link, the second one and the ticker join its network.
        Aim 2 121 3 south; Says "the item is tuned" "[Tt]uned to this network"
        Aim 5 121 2 south; Says "it joined" "[Cc]onnected to existing"
        Hold "create:stock_ticker" 1; Aim 2 121 3 south; Stand 7.0 120 5.5; Aim 8 119 3 up; State "the ticker stands" "stock_ticker" 8 120 3
        Do-Ctl select 9; Quiet; Do-Ctl look-at 3.5 121.3 3.0; Do-Ctl wait 3; Shot "01_links"
        Stand 8.5 120 6.5; Click 8.5 120.5 3.6; Says "it wants a keeper" "[Ss]eat a mob"
        Do-Ctl setblock 9 120 3 "create:blaze_burner[blaze=smouldering,facing=south]"; Do-Ctl wait 10; Do-Ctl look-at 9.0 120.6 3.5; Do-Ctl wait 5; Shot "02_keeper"
        Click 9.5 120.5 3.9; Do-Ctl wait 45; $s = Ctl screen; Note ("screen: " + $s.Trim()); Shot "03_screen"
        Add-Type -AssemblyName System.Drawing; $p = [System.Drawing.Image]::FromFile("$out\03_screen.png"); $w = [int][math]::Ceiling($p.Width / 2); $h = [int][math]::Ceiling($p.Height / 2); $p.Dispose()
        $rest = ($h - 10 - 116) % 20; $tall = [math]::Min($h - 10 - $rest, 456)
        $x = [math]::Floor(($w - 226) / 2); $y = [math]::Floor(($h - $tall) / 2)
        function Item($n) { Do-Ctl click-at ($x + 24 + 20 * $n + 9) ($y + 37 + 9) }
        # Most first: wheat, iron, logs, diamonds.
        foreach ($n in 1..3) { Item 0 }; Item 3; Do-Ctl scroll-at ($x + 33) ($y + $tall - 63) 1; Do-Ctl wait 3; Shot "04_ordered"
        Do-Ctl click-at ($x + 40) ($y + $tall - 31); Do-Ctl type "Main Base"; Do-Ctl wait 3
        Do-Ctl click-at ($x + 90) ($y + 26); Do-Ctl type "dia"; Do-Ctl wait 4; Shot "05_search"
        Do-Ctl click-at ($x + 180) ($y + $tall - 30); foreach ($n in 1..3) { Do-Ctl wait 4; Shot "06_sent_$n" }
        Do-Ctl wait 25; Shot "07_after"; Has "the advancement" "entity @s[advancements={create:stock_ticker=true}]"; Do-Ctl key esc tap; Do-Ctl wait 5; Stand 3.6 122 0.0; Do-Ctl look-at 2.5 121.5 2.5; Do-Ctl wait 5; Shot "08_packed"
        Holds "four wheat and a diamond left the barrel" '"count":60,"item":"minecraft:wheat".*"count":4,"item":"minecraft:diamond"' 2 120 2
        Do-Ctl command "clear @s"; Do-Ctl select 1; Click 2.5 121.5 2.05; Do-Ctl wait 4; $held = (Ctl inventory).Trim()
        Note ("{0} the package has the address and the items: {1}" -f $(if ($held -match 'package_address[^,}]*Main Base' -and $held -match 'count:4,id:\\"minecraft:wheat' -and $held -match 'count:1,id:\\"minecraft:diamond') { "PASS" } else { "FAIL" }), $held.Substring(0, [math]::Min(1400, $held.Length)))
        Restart; Do-Ctl select 9; Stand 8.5 120 6.5; Click 9.5 120.5 3.9; Do-Ctl wait 45; Shot "09_after_restart"
    }
    if ($Part -eq "links") {
        Store 2 2 @("minecraft:wheat 40"); Store 5 2 @("minecraft:apple 9")
        # On top, underneath, and with a signal.
        Hold "create:stock_link" 1; Stand 4.0 122 5.0; Aim 2 121 2 up; State "it lies on top" "face=floor" 2 122 2; Says "a new network" "[Nn]ew link network"
        Do-Ctl setblock 8 123 2 "create:packager[facing=up,linked=false,powered=false]"; Stand 8.5 120 4.6; Aim 8 123 2 down; State "it hangs below" "face=ceiling" 8 122 2
        Stand 4.0 122 5.0; Do-Ctl setblock 1 122 2 minecraft:redstone_block; Do-Ctl wait 4; State "a signal powers it" "powered=true" 2 122 2
        Do-Ctl select 9; Quiet; Do-Ctl look-at 5.0 122.2 2.5; Do-Ctl wait 3; Shot "01_links"
        # A linked Packager no longer packs on a signal.
        Do-Ctl setblock 1 121 2 minecraft:redstone_block; Do-Ctl wait 30; Holds "a linked Packager waits for orders" "wheat" 2 120 2
        Do-Ctl setblock 4 121 2 minecraft:redstone_block; Do-Ctl wait 30; Holds "a free one packs" '^(?!.*apple)' 5 120 2
        Do-Ctl command "setblock 2 122 2 air destroy"; Do-Ctl wait 30; State "without its link it is free" "linked=false" 2 121 2
        # Tuned in the hand, and cleared in the air.
        Do-Ctl setblock 5 122 2 "create:stock_link[face=floor,facing=north,powered=false,waterlogged=false]"; Do-Ctl wait 3
        Hold "create:stock_link" 1; Aim 5 122 2 up; Has "the item knows the network" "items entity @s hotbar.0 *[minecraft:custom_data]"; Shot "02_tuned"
        Do-Ctl look-at 4.0 140 -20; Do-Ctl wait 3; Do-Ctl mouse right click; Do-Ctl wait 4; Says "cleared" "[Cc]leared connection"; Hasnt "the item forgot it" "items entity @s hotbar.0 *[minecraft:custom_data]"
        Restart; State "the link below stays" "face=ceiling" 8 122 2; Stand 8.5 120 4.6; Do-Ctl look-at 8.5 122.6 2.5; Do-Ctl wait 5; Shot "03_after_restart"
    }
    if ($Part -eq "request") {
        Store 2 2 @("minecraft:wheat 64", "minecraft:diamond 5")
        Hold "create:stock_link" 1; Stand 4.0 121 5.0; Aim 2 121 2 south
        Hold "create:stock_ticker" 1; Aim 2 121 3 south; Stand 7.0 120 5.5; Aim 8 119 3 up
        Do-Ctl setblock 9 120 3 "create:blaze_burner[blaze=smouldering,facing=south]"; Do-Ctl wait 5
        # Programmed at the Stock Keeper: 10 wheat and a diamond.
        Hold "create:redstone_requester" 1; Stand 8.5 120 6.5; Click 9.5 120.5 3.9; Do-Ctl wait 45; Shot "01_screen"
        Add-Type -AssemblyName System.Drawing; $p = [System.Drawing.Image]::FromFile("$out\01_screen.png"); $w = [int][math]::Ceiling($p.Width / 2); $h = [int][math]::Ceiling($p.Height / 2); $p.Dispose()
        $rest = ($h - 10 - 116) % 20; $tall = [math]::Min($h - 10 - $rest, 456); $x = [math]::Floor(($w - 226) / 2); $y = [math]::Floor(($h - $tall) / 2)
        foreach ($n in 1..10) { Do-Ctl click-at ($x + 33) ($y + 46) }; Do-Ctl click-at ($x + 53) ($y + 46)
        Do-Ctl click-at ($x + 40) ($y + $tall - 31); Do-Ctl type "Farm"; Do-Ctl wait 3; Shot "02_ordered"; Do-Ctl click-at ($x + 180) ($y + $tall - 30); Do-Ctl wait 10
        Has "the item knows its order" "items entity @s hotbar.0 *[minecraft:custom_data]"
        Do-Ctl open-inventory; Do-Ctl wait 10; Do-Ctl mouse-move 0 0; Shot "03_item"; Do-Ctl key esc tap; Do-Ctl wait 5
        Stand 6.0 120 9.5; Aim 6 119 7 up; State "it stands" "redstone_requester" 6 120 7; Says "it knows its keeper" "[Cc]onnected to Stock"
        Do-Ctl select 9; Do-Ctl setblock 7 120 7 "minecraft:comparator[facing=west]"; Do-Ctl setblock 8 120 7 "minecraft:redstone_wire"
        # Its own screen: the order, an amount changed, partial orders.
        Click 6.5 120.6 7.9; Do-Ctl wait 10; Shot "04_screen"
        $x = [math]::Floor(($w - 232) / 2); $y = [math]::Floor(($h - 228) / 2)
        Do-Ctl scroll-at ($x + 35) ($y + 36) -1; Do-Ctl wait 2; Do-Ctl click-at ($x + 10) ($y + 208); Do-Ctl wait 3; Shot "05_changed"
        Do-Ctl click-at ($x + 210) ($y + 104); Do-Ctl wait 10; Note ("screen: " + (Ctl screen).Trim())
        Quiet; Do-Ctl setblock 5 120 7 minecraft:redstone_block; foreach ($n in 1..3) { Do-Ctl wait 3; Shot "06_signal_$n" }
        State "it is powered" "powered=true" 6 120 7; Do-Ctl wait 20; State "its comparator is on" "powered=true" 7 120 7
        Holds "nine wheat were taken" '"count":55' 2 120 2; Holds "and a diamond" '"count":4' 2 120 2
        Do-Ctl setblock 5 120 7 minecraft:air; Do-Ctl wait 10; State "the comparator is off again" "powered=false" 7 120 7
        # Too little: it sends nothing.
        Do-Ctl command "item replace block 2 120 2 container.1 with minecraft:air"; Do-Ctl wait 5; Do-Ctl setblock 5 120 7 minecraft:redstone_block; Do-Ctl wait 3; Shot "07_denied"; Do-Ctl wait 25
        State "no comparator without success" "powered=false" 7 120 7; Holds "nothing was taken" '"count":55' 2 120 2
        Do-Ctl setblock 5 120 7 minecraft:air; Restart; Do-Ctl select 9; Stand 6.0 120 9.5; Click 6.5 120.6 7.9; Do-Ctl wait 10; Shot "08_after_restart"
    }
    function Sneak($on) { Do-Ctl key shift $(if ($on) { "down" } else { "up" }); Do-Ctl wait 3 }
    # Factory Gauges. Their windows are centred; a part of one is at $x, $y from its corner.
    function Screen-Size { Add-Type -AssemblyName System.Drawing; $p = [System.Drawing.Image]::FromFile("$out\00_size.png"); $script:w = [int][math]::Ceiling($p.Width / 2); $script:h = [int][math]::Ceiling($p.Height / 2); $p.Dispose() }
    function Part-At($tall, $x, $y) { @(([math]::Floor(($w - 200) / 2) + $x), ([math]::Floor(($h - $tall) / 2) + $y)) }
    function Press($tall, $x, $y) { $at = Part-At $tall $x $y; Do-Ctl click-at $at[0] $at[1]; Do-Ctl wait 3 }
    # Holds the value box and leaves the board on an amount, moved there by the wheel.
    function Amount($x, $y, $z, $notches, $shot) {
        Do-Ctl look-at $x $y $z; Start-Sleep -Milliseconds 300; Do-Ctl mouse right down; Do-Ctl wait 12
        # `ValueSettingsScreen`: the label is 33 wide, the bar 247.
        $at = [math]::Floor(($w - 304) / 2) + 33 + 18 + [math]::Floor(($notches - 1) / 10) * 4 + $notches * 2 + 6; $row = [math]::Floor(($h - 22) / 2) + 5
        Shot $shot; Do-Ctl drag-at right ($w / 2) ($h / 2) $at $row; Do-Ctl mouse right up; Do-Ctl wait 8
    }
    if ($Part -eq "restock") {
        Store 2 2 @("minecraft:wheat 64"); Store 5 2 @("minecraft:apple 3")
        Hold "create:factory_gauge" 3; Stand 4.0 121 5.0; Shot "00_size"; Screen-Size
        Aim 5 121 2 south; Says "it wants to be tuned" "[Tt]une to a stock link"; State "it does not stand" "air" 5 121 3
        Hold "create:stock_link" 1; Aim 2 121 2 south; Hold "create:factory_gauge" 3; Aim 2 121 3 south; Says "the gauge is tuned" "[Tt]uned to this network"
        # At the lower left of the Packager, then a second one beside it, taken off again.
        Click 5.25 121.25 3.0; State "it hangs on the Packager" "factory_gauge\[face=wall,facing=south" 5 121 3
        Do-Ctl look-at 5.25 121.25 3.0; Do-Ctl wait 4; Shot "01_first"
        Click 5.75 121.75 3.0; Do-Ctl wait 4; Shot "02_second"; Do-Ctl mouse left click; Do-Ctl wait 6; State "one is still there" "factory_gauge" 5 121 3; Shot "03_one_left"
        Hold "minecraft:wheat" 1; Click 5.25 121.25 3.1; Do-Ctl wait 4; Shot "04_item"
        Do-Ctl command "clear @s"; Amount 5.25 121.25 3.1 20 "05_amount"; Shot "06_no_address"
        Click 5.25 121.25 3.1; Do-Ctl wait 6; Shot "07_window"; Press 104 60 57; Do-Ctl type "Shop"; Do-Ctl wait 3; Shot "08_named"; Press 104 175 88; Do-Ctl wait 4
        Do-Ctl look-at 5.25 121.25 3.1; foreach ($n in 1..4) { Do-Ctl wait 25; Shot "09_asks_$n" }
        Holds "twenty wheat left the first barrel" '"count":44' 2 120 2
        # Carried over by hand: the promise is kept and the gauge has enough.
        Click 2.5 122.0 2.5; Do-Ctl wait 4; $held = (Ctl inventory).Trim(); Note ("{0} the package is for Shop" -f $(if ($held -match 'package_address[^,}]*Shop' -and $held -match 'count:20,id:\\"minecraft:wheat') { "PASS" } else { "FAIL" })); Add-Content $log $held
        Click 5.5 122.0 2.5; Do-Ctl wait 40; Holds "the wheat arrived" '"count":20,"item":"minecraft:wheat"' 5 120 2
        Do-Ctl look-at 5.25 121.25 3.1; Do-Ctl wait 30; Shot "10_enough"; Holds "it asks no more" '"count":44' 2 120 2
        Restart; Stand 4.0 121 5.0; Do-Ctl look-at 5.25 121.25 3.1; Do-Ctl wait 45; Shot "11_after_restart"; Holds "still nothing more" '"count":44' 2 120 2
        # Some is taken out: it asks again.
        Do-Ctl command "item replace block 5 120 2 container.1 with minecraft:air"; Do-Ctl command "item replace block 5 120 2 container.0 with minecraft:air"; Do-Ctl wait 130; Holds "it asks again" '"count":24' 2 120 2
        Hold "create:wrench" 1; Sneak $true; Do-Ctl wait 3; Click 5.25 121.25 3.1; Sneak $false; Do-Ctl wait 6; State "the wrench takes the last one" "air" 5 121 3
    }
    if ($Part -eq "recipe") {
        Store 2 2 @("minecraft:wheat 64")
        Do-Ctl fill 8 120 2 14 124 2 minecraft:smooth_stone
        Hold "create:stock_link" 1; Stand 4.0 121 5.0; Shot "00_size"; Screen-Size; Aim 2 121 2 south
        Hold "create:factory_gauge" 8; Aim 2 121 3 south; Stand 11.5 121 6.5
        Click 9.25 121.25 3.0; Click 12.25 122.75 3.0; Click 12.25 121.25 3.0; State "they stand" "factory_gauge" 9 121 3
        Do-Ctl setblock 14 123 3 "create:redstone_link[facing=south,powered=false,receiver=false]"; Do-Ctl wait 3
        Hold "minecraft:wheat" 1; Click 9.25 121.25 3.1; Hold "minecraft:bread" 1; Click 12.25 122.75 3.1; Do-Ctl wait 3
        Do-Ctl command "clear @s"; Amount 12.25 122.75 3.1 5 "01_amount"
        # The first gauge makes bread out of the wheat of the second.
        Click 12.25 122.75 3.1; Do-Ctl wait 6; Shot "02_window"; Press 160 40 56; Do-Ctl wait 6; Shot "03_connecting"; Click 9.25 121.25 3.1; Says "connected" "Now using"; Do-Ctl wait 4; Shot "04_connected"
        Click 12.25 122.75 3.1; Do-Ctl wait 6; Press 160 40 56; Do-Ctl wait 4; Click 14.5 123.5 3.2; Says "the link too" "Gauge connected to"; Do-Ctl wait 6; Shot "05_link"
        Hold "create:wrench" 1; Click 9.25 121.25 3.1; Says "the arrows bend" "Cycled arrow"; Do-Ctl wait 4; Shot "06_bent"; Do-Ctl command "clear @s"
        Click 12.25 122.75 3.1; Do-Ctl wait 6; Press 160 40 36; Shot "07_crafting"; $at = Part-At 160 76 56; Do-Ctl mouse-move $at[0] $at[1]; Do-Ctl wait 3; Shot "08_tip"
        Press 160 60 113; Do-Ctl type "Crafters"; Do-Ctl wait 3; Shot "09_named"; Press 160 175 144; Do-Ctl look-at 11.5 122.2 3.0; foreach ($n in 1..4) { Do-Ctl wait 6; Shot "10_asks_$n" }
        Do-Ctl wait 100; Holds "three wheat were sent, a loaf at a time" '"count":(6[01]|5[0-9]|4[0-9])' 2 120 2
        Stand 4.0 121 5.0; Click 2.5 122.0 2.5; Do-Ctl wait 4; $held = (Ctl inventory).Trim(); Note ("{0} the package knows the recipe" -f $(if ($held -match 'Crafters' -and $held -match 'ordered_crafts:\[\{') { "PASS" } else { "FAIL" })); Add-Content $log $held
        State "the link is off" "powered=false" 14 123 3
        Do-Ctl command "item replace block 2 120 2 container.5 with minecraft:bread 9"; Do-Ctl wait 40; State "enough bread powers the link" "powered=true" 14 123 3
        Do-Ctl select 9; Stand 11.5 121 6.5; Do-Ctl look-at 11.5 122.2 3.0; Do-Ctl wait 4; Shot "11_enough"
        # A Display Link beside them tells a sign how the bread is doing.
        Do-Ctl setblock 11 120 4 "minecraft:oak_sign[rotation=0]"
        Do-Ctl command "setblock 11 121 3 create:display_link[facing=south,powered=false]{TargetOffset:[I;0,-1,1],TargetLine:0,Source:{Id:'create:gauge_status'}}"; State "a Display Link beside the gauges" "display_link" 11 121 3; Do-Ctl wait 3
        Click 12.25 122.75 3.1; Do-Ctl wait 6; Press 160 40 56; Do-Ctl wait 4; Click 11.5 121.5 3.3; Says "the Display Link too" "Gauge connected to"; Do-Ctl wait 10; Do-Ctl look-at 11.4 121.4 3.0; Do-Ctl wait 4; Shot "11_shown"; Do-Ctl command "item replace block 2 120 2 container.5 with minecraft:bread 1"; Do-Ctl wait 45; Shot "11_too_few"; Do-Ctl command "item replace block 2 120 2 container.5 with minecraft:bread 9"; Do-Ctl wait 40
        Restart; Do-Ctl select 9; Stand 11.5 121 6.5; Do-Ctl look-at 12.25 122.75 3.1; Do-Ctl wait 40; Shot "12_after_restart"; State "the link stays on" "powered=true" 14 123 3
        # Moved to another place on the wall.
        Click 12.25 122.75 3.1; Do-Ctl wait 6; Press 160 40 76; Do-Ctl wait 3; Do-Ctl look-at 11.25 123.75 3.0; Do-Ctl wait 4; Shot "13_moving"; Do-Ctl mouse right click; Do-Ctl wait 6; State "it moved" "factory_gauge" 11 123 3; Shot "14_moved"
        Has "the advancement" "entity @s[advancements={create:factory_gauge=true}]"
    }
    if ($Part -eq "merge") {
        # An order from two barrels comes in two packages: a Re-Packager makes one of them.
        Store 2 2 @("minecraft:wheat 64"); Store 5 2 @("minecraft:iron_ingot 40")
        Do-Ctl setblock 11 120 2 "minecraft:barrel[facing=up]"
        Hold "create:repackager" 1; Stand 11.5 121 5.0; Sneak $true; Aim 11 120 2 up; Sneak $false; State "it turns its back to the barrel" "repackager\[facing=up" 11 121 2
        Hold "create:stock_link" 1; Aim 11 121 2 south; State "it takes no Stock Link" "air" 11 121 3
        Stand 4.0 121 5.0; Aim 2 121 2 south; Aim 2 121 3 south; Aim 5 121 2 south
        Hold "create:stock_ticker" 1; Aim 2 121 3 south; Stand 7.0 120 5.5; Aim 8 119 3 up; Do-Ctl setblock 9 120 3 "create:blaze_burner[blaze=smouldering,facing=south]"; Do-Ctl wait 10
        Do-Ctl command "clear @s"; Do-Ctl select 1; Stand 8.5 120 6.5; Click 9.5 120.5 3.9; Do-Ctl wait 45; Shot "00_size"; Screen-Size
        $rest = ($h - 10 - 116) % 20; $tall = [math]::Min($h - 10 - $rest, 456); $x = [math]::Floor(($w - 226) / 2); $y = [math]::Floor(($h - $tall) / 2)
        foreach ($n in 0, 1, 1) { Do-Ctl click-at ($x + 24 + 20 * $n + 9) ($y + 46) }
        Do-Ctl click-at ($x + 40) ($y + $tall - 31); Do-Ctl type "Main Base"; Do-Ctl wait 3; Shot "01_order"; Do-Ctl click-at ($x + 180) ($y + $tall - 30); Do-Ctl wait 40; Do-Ctl key esc tap; Do-Ctl wait 5
        Stand 4.0 122 4.5; Click 2.5 122.0 2.5; Do-Ctl wait 4; Stand 11.5 121 5.0; Click 11.5 122.0 2.5; Do-Ctl wait 8; Shot "02_taken_in"; Do-Ctl wait 25; Holds "the first package went in whole" "_package" 11 120 2
        Do-Ctl setblock 12 121 2 minecraft:redstone_block; Do-Ctl wait 40; Holds "it waits for the other" "_package" 11 120 2; Do-Ctl setblock 12 121 2 minecraft:air
        Stand 4.0 122 4.5; Click 5.5 122.0 2.5; Do-Ctl wait 4; Stand 11.5 121 5.0; Click 11.5 122.0 2.5; Do-Ctl wait 60; Shot "03_both"
        Do-Ctl setblock 12 121 2 minecraft:redstone_block; Do-Ctl wait 14; Shot "04_merging"; Do-Ctl wait 40; Holds "both were taken out" "^(?!.*_package)" 11 120 2; Shot "05_merged"
        Click 11.5 122.0 2.5; Do-Ctl wait 4; $held = (Ctl inventory).Trim(); Add-Content $log $held
        Note ("{0} one package has everything" -f $(if ($held -match 'package_address[^,}]*Main Base' -and $held -match 'count:1,id:\\"minecraft:wheat' -and $held -match 'count:2,id:\\"minecraft:iron_ingot') { "PASS" } else { "FAIL" }))
        # One without an order goes on, with the address of the sign.
        Do-Ctl command "clear @s"; Do-Ctl setblock 12 121 2 minecraft:air; Do-Ctl command "setblock 11 121 3 minecraft:oak_wall_sign[facing=south]{front_text:{messages:['Depot','','','']}}"
        Do-Ctl command "item replace block 11 120 2 container.0 with create:cardboard_package_12x12[create:package_contents=[{slot:0,item:{id:'minecraft:apple',count:3}}]]"; Do-Ctl wait 45
        Do-Ctl setblock 12 121 2 minecraft:redstone_block; Do-Ctl wait 40; Restart; Do-Ctl select 1; Stand 11.5 121 5.0; Do-Ctl wait 40; Shot "06_after_restart"; Click 11.5 122.0 2.5; Do-Ctl wait 4; $held = (Ctl inventory).Trim(); Add-Content $log $held
        Note ("{0} a package without an order gets the address of the sign, and stays over a restart" -f $(if ($held -match 'package_address[^,}]*Depot' -and $held -match 'minecraft:apple') { "PASS" } else { "FAIL" }))
    }
    if ($Part -eq "shop") {
        Store 2 2 @("minecraft:wheat 64", "minecraft:diamond 3")
        Hold "create:stock_link" 1; Stand 4.0 121 5.0; Shot "00_size"; Screen-Size; Aim 2 121 2 south
        Hold "create:stock_ticker" 1; Aim 2 121 3 south; Stand 7.0 120 5.5; Aim 8 119 3 up; Do-Ctl setblock 9 120 3 "create:blaze_burner[blaze=smouldering,facing=south]"; Do-Ctl wait 10
        # Plain cloths first: a row of three over tables, and things laid on one of them.
        foreach ($i in 14..16) { Do-Ctl setblock $i 120 2 minecraft:spruce_planks }
        Hold "create:red_table_cloth" 3; Stand 15.0 120 6.0; Aim 14 120 2 up; State "a cloth lies on the table" "red_table_cloth" 14 121 2
        Click 14.95 121.0625 2.5; State "the next goes beside it" "red_table_cloth" 15 121 2; Do-Ctl setblock 16 121 2 create:copper_table_cloth
        foreach ($i in "minecraft:apple", "minecraft:diamond_block", "minecraft:iron_sword") { Hold $i 1; Click 14.4 121.0625 2.6; Do-Ctl wait 4 }
        Do-Ctl select 9; Quiet; Do-Ctl look-at 15.2 121.0 2.5; Do-Ctl wait 4; Shot "01_cloths"
        Do-Ctl command "clear @s"; Do-Ctl select 1; Click 14.4 121.0625 2.6; Has "an empty hand takes the last one back" "items entity @s hotbar.0 minecraft:iron_sword"
        # Programmed at the keeper: four wheat and a diamond.
        Hold "create:white_table_cloth" 1; Stand 8.5 120 6.5; Click 9.5 120.5 3.9; Do-Ctl wait 45
        $rest = ($h - 10 - 116) % 20; $tall = [math]::Min($h - 10 - $rest, 456); $x = [math]::Floor(($w - 226) / 2); $y = [math]::Floor(($h - $tall) / 2)
        foreach ($n in 1..4) { Do-Ctl click-at ($x + 33) ($y + 46) }; Do-Ctl click-at ($x + 53) ($y + 46)
        Do-Ctl click-at ($x + 40) ($y + $tall - 31); Do-Ctl type "Counter"; Do-Ctl wait 3; Shot "02_ordered"; Do-Ctl click-at ($x + 180) ($y + $tall - 30); Do-Ctl wait 10
        Has "the cloth knows what it sells" "items entity @s hotbar.0 *[minecraft:custom_data]"
        Do-Ctl open-inventory; Do-Ctl wait 10; Do-Ctl scroll-at ([int]($w * 0.373)) ([int]($h * 0.644)) 1; Do-Ctl wait 4; Shot "03_item"; Do-Ctl key esc tap; Do-Ctl wait 5
        Do-Ctl setblock 5 120 8 minecraft:spruce_planks; Stand 5.5 120 11.5; Aim 5 120 8 up; State "the shop stands" "white_table_cloth" 5 121 8; Says "it knows its keeper" "[Cc]onnected to Stock"
        Do-Ctl wait 15; Quiet; Do-Ctl look-at 5.5 121.0 8.5; Do-Ctl wait 20; Shot "04_shop"
        # Nothing is sold without a price. The tag hangs on the skirt, before the table.
        Do-Ctl command "clear @s"; Do-Ctl select 1; Click 5.5 121.06 8.5; Says "no price yet" "price first"
        Hold "minecraft:iron_ingot" 1; Do-Ctl look-at 5.75 120.83 9.06; Do-Ctl wait 4; Shot "05_tag"; Click 5.75 120.83 9.06; Do-Ctl wait 4; Shot "06_priced"
        Do-Ctl command "clear @s"; Amount 5.75 120.83 9.06 5 "07_amount"; Do-Ctl look-at 5.5 121.06 8.5; Do-Ctl wait 20; Shot "08_overlay"
        Hold "minecraft:stick" 1; Click 5.5 121.06 8.5; Says "a full hand buys nothing" "[Ee]mpty hand"
        # Two purchases on a list, a third one is more than there are diamonds.
        Do-Ctl command "clear @s"; Do-Ctl select 1; Click 5.5 121.06 8.5; Do-Ctl wait 4; Has "a list is in the hand" "items entity @s hotbar.0 create:shopping_list"; Click 5.5 121.06 8.5; Do-Ctl wait 20; Shot "09_two"
        Do-Ctl open-inventory; Do-Ctl wait 10; Do-Ctl scroll-at ([int]($w * 0.373)) ([int]($h * 0.644)) 1; Do-Ctl wait 4; Shot "10_list"; Do-Ctl key esc tap; Do-Ctl wait 5
        Click 5.5 121.06 8.5; Click 5.5 121.06 8.5; Says "no more than there are" "[Ss]tock limit"
        # Handed to the keeper, first without the money.
        Stand 8.5 120 6.5; Click 9.5 120.5 3.9; Says "too poor" "cannot afford"
        Do-Ctl command "item replace entity @s hotbar.3 with minecraft:iron_ingot 20"; Click 9.5 120.5 3.9; Do-Ctl wait 10; Shot "11_paid"; Do-Ctl wait 40
        Has "fifteen ingots were paid" "items entity @s hotbar.3 minecraft:iron_ingot[count=5]"; Hasnt "the list is gone" "items entity @s hotbar.0 create:shopping_list"
        Holds "twelve wheat were sent" '"count":52,"item":"minecraft:wheat"' 2 120 2; Holds "and the three diamonds" "^(?!.*diamond)" 2 120 2
        Do-Ctl select 1; Stand 4.0 121 5.0; Click 2.5 122.0 2.5; Do-Ctl wait 4; $held = (Ctl inventory).Trim(); Add-Content $log $held; Note ("{0} the package goes to the shop's address" -f $(if ($held -match 'package_address[^,}]*Counter' -and $held -match 'count:12,id:\\"minecraft:wheat') { "PASS" } else { "FAIL" }))
        Do-Ctl command "clear @s"; Restart; Do-Ctl select 1; Stand 5.5 120 11.5; Do-Ctl look-at 5.5 121.06 8.5; Do-Ctl wait 40; Shot "12_after_restart"; Click 5.5 121.06 8.5; Says "sold out" "[Oo]ut of [Ss]tock"
        Stand 8.5 120 6.5; Do-Ctl look-at 8.5 120.5 3.6; Do-Ctl wait 10; Shot "13_register"; Click 8.5 120.5 3.6; Do-Ctl wait 4; Has "the ticker hands out the payment" "items entity @s hotbar.* minecraft:iron_ingot[count=15]"
        # A broken shop is the item it was, a list is thrown away by a sneaking click.
        Do-Ctl command "clear @s"; Stand 5.5 120 11.5; Do-Ctl command "setblock 5 121 8 air destroy"; Do-Ctl wait 4; Has "it drops as a shop" "items entity @e[type=item] contents *[minecraft:custom_data]"
        Stand 15.0 120 6.0; Hold "create:shopping_list" 1; Sneak $true; Click 14.4 121.0625 2.6; Sneak $false; Says "the list is thrown away" "discarded"; Hasnt "and is gone" "items entity @s hotbar.0 *"
        Has "the advancement" "entity @s[advancements={create:table_cloth_shop=true}]"
    }
    if ($Part -eq "keeper") {
        # A mob on a seat keeps the shop, with a hat on.
        Store 2 2 @("minecraft:wheat 64", "minecraft:diamond 3")
        Hold "create:stock_link" 1; Stand 4.0 121 5.0; Shot "00_size"; Screen-Size; Aim 2 121 2 south
        Hold "create:stock_ticker" 1; Aim 2 121 3 south; Stand 7.0 120 5.5; Aim 8 119 3 up
        Do-Ctl setblock 9 120 3 create:red_seat; Do-Ctl command "summon minecraft:villager 9.5 121 3.5 {Rotation:[0f,0f]}"
        $n = 12; foreach ($mob in "cow", "wolf", "skeleton", "iron_golem", "chicken") { Do-Ctl setblock $n 120 0 create:stock_ticker; Do-Ctl setblock $n 120 1 create:blue_seat; Do-Ctl command "summon minecraft:$mob $n.5 121 1.5 {Rotation:[0f,0f],PersistenceRequired:1b}"; $n += 3 }
        Do-Ctl time 18000; Do-Ctl command "effect give @s minecraft:night_vision infinite 0 true"; Do-Ctl wait 40
        Do-Ctl select 9; Quiet; Stand 8.5 120 6.5; Do-Ctl look-at 9.0 121.0 3.5; Do-Ctl wait 5; Shot "01_villager"; Stand 18.5 121 7.5; Do-Ctl look-at 18.5 121.0 1.5; Do-Ctl wait 8; Shot "02_hats"
        Hold "create:white_table_cloth" 1; Stand 8.5 120 6.5; Click 9.5 121.4 3.5; Do-Ctl wait 45; Shot "03_screen"
        $rest = ($h - 10 - 116) % 20; $tall = [math]::Min($h - 10 - $rest, 456); $x = [math]::Floor(($w - 226) / 2); $y = [math]::Floor(($h - $tall) / 2)
        Do-Ctl click-at ($x + 33) ($y + 46); Do-Ctl click-at ($x + 40) ($y + $tall - 31); Do-Ctl type "Counter"; Do-Ctl wait 3; Do-Ctl click-at ($x + 180) ($y + $tall - 30); Do-Ctl wait 10
        Has "the villager programs a cloth" "items entity @s hotbar.0 *[minecraft:custom_data]"
        Do-Ctl setblock 5 120 8 minecraft:spruce_planks; Stand 5.5 120 11.5; Aim 5 120 8 up; Do-Ctl wait 15; Hold "minecraft:iron_ingot" 1; Click 5.75 120.83 9.06; Do-Ctl wait 4
        Do-Ctl command "clear @s"; Do-Ctl select 1; Click 5.5 121.06 8.5; Do-Ctl wait 4; Has "the shop has a keeper" "items entity @s hotbar.0 create:shopping_list"
        Stand 8.5 120 6.5; Quiet; Do-Ctl look-at 9.5 121.4 3.5; Do-Ctl wait 5; Shot "04_too_poor"; Click 9.5 121.4 3.5; Says "too poor" "cannot afford"
        Do-Ctl command "item replace entity @s hotbar.3 with minecraft:iron_ingot 20"; Do-Ctl look-at 9.5 121.4 3.5; Do-Ctl wait 5; Shot "05_check_out"; Click 9.5 121.4 3.5; Do-Ctl wait 40
        Has "the villager was paid" "items entity @s hotbar.3 minecraft:iron_ingot[count=19]"; Holds "and the wheat was sent" '"count":63,"item":"minecraft:wheat"' 2 120 2
        Restart; Do-Ctl select 1; Stand 8.5 120 6.5; Do-Ctl wait 30; Do-Ctl look-at 9.0 121.0 3.5; Do-Ctl wait 5; Shot "06_after_restart"
        Do-Ctl command "kill @e[type=villager]"; Do-Ctl wait 40; Click 8.5 120.5 3.6; Do-Ctl wait 4; Click 8.5 120.5 3.6; Says "nobody keeps it" "[Ss]eat a mob"
    }
    # The window of a filter: its corner, from its size and how far down it sits.
    function Corner($wide, $tall, $down) { $script:x = [math]::Truncate(($w - $wide) / 2) - 11; $script:y = [math]::Truncate(($h - $tall - 112) / 2) + $down; $script:ix = $x + 11 + [math]::Truncate(($wide - 176) / 2); $script:iy = $y + $tall + 4 }
    function At($dx, $dy) { Do-Ctl click-at ($x + $dx + 8) ($y + $dy + 8); Do-Ctl wait 3 }
    function Carries($what, $match) { $held = (Ctl inventory).Trim(); Note ("{0} {1}: {2}" -f $(if ($held -match $match) { "PASS" } else { "FAIL" }), $what, $held.Substring(0, [math]::Min(300, $held.Length))) }
    function Bar($n) { Do-Ctl click-at ($ix + 16 + 18 * $n) ($iy + 84); Do-Ctl wait 3 }
    function Use-Item { Do-Ctl look-at 5.5 140 -20; Do-Ctl wait 3; Do-Ctl mouse right click; Do-Ctl wait 8 }
    function Over-Item { Do-Ctl open-inventory; Do-Ctl wait 10; Do-Ctl scroll-at ([int]($w * 0.373)) ([int]($h * 0.644)) 1; Do-Ctl wait 4 }
    # A chest over a Smart Chute over a chest, and a click on the chute's slot.
    function Column($at) { Do-Ctl setblock $at 121 2 "minecraft:chest[facing=north]"; Do-Ctl setblock $at 122 2 "create:smart_chute[powered=false]"; Do-Ctl setblock $at 123 2 "minecraft:chest[facing=north]"; Stand ($at + 0.5) 122 5.2; Click ($at + 0.5) 122.69 2.97; Do-Ctl wait 4 }
    function Drops($what, $at, $item) { Do-Ctl command "setblock $at 122 2 air destroy"; Do-Ctl wait 4; Has $what "entity @e[type=item,x=$at.5,y=122,z=2.5,distance=..3,nbt={Item:{id:'$item'}}]" }

    if ($Part -eq "list") {
        Shot "00_size"; Screen-Size; Corner 214 99 5
        Do-Ctl command "item replace entity @s hotbar.0 with create:filter 2"; Do-Ctl command "item replace entity @s hotbar.1 with minecraft:iron_ingot 5"; Do-Ctl command "item replace entity @s hotbar.2 with minecraft:oak_slab 3"
        Do-Ctl select 1; Use-Item; Shot "01_empty"; Bar 1; At 23 25; Bar 1; Bar 2; At 41 25; Bar 2; Shot "02_two"; At 181 75; Do-Ctl wait 10
        Carries "the item keeps the list" "filter_items.*iron_ingot.*oak_slab"; Over-Item; Shot "03_tooltip"; Do-Ctl key esc tap; Do-Ctl wait 5
        Use-Item; Shot "04_again"; At 18 75; At 60 75; Shot "05_deny"; At 36 75; At 181 75; Do-Ctl wait 10
        # On a Smart Chute, in survival: one is used up, and comes back when another takes its place.
        Do-Ctl command "gamemode survival"; Column 3; Has "one filter was used" "items entity @s hotbar.0 create:filter[count=1]"
        Do-Ctl container 3 123 2 minecraft:cobblestone 30 0; Do-Ctl container 3 123 2 minecraft:iron_ingot 20 1; Do-Ctl container 3 123 2 minecraft:oak_slab 7 2; Do-Ctl wait 60; Shot "06_chute"
        Holds "iron and slabs pass" '"count":20,"item":"minecraft:iron_ingot".*"count":7,"item":"minecraft:oak_slab"' 3 121 2; Holds "stone stays" '"count":30,"item":"minecraft:cobblestone"' 3 123 2
        # On a saw it picks the recipe.
        Do-Ctl setblock 8 121 2 "create:mechanical_saw[facing=up,axis_along_first=false]"; Do-Ctl setblock 8 120 2 create:creative_motor; Stand 8.5 122 5.0; Do-Ctl look-at 8.5 121.9 2.5; Do-Ctl wait 4; Shot "07_saw"
        Do-Ctl select 2; Stand 3.5 122 5.2; Click 3.5 122.69 2.97; Do-Ctl wait 5; Has "it comes back for a plain item" "items entity @s hotbar.0 create:filter[count=2]"; Has "which is not used" "items entity @s hotbar.1 minecraft:iron_ingot[count=5]"
        Do-Ctl select 1; Click 3.5 122.69 2.97; Do-Ctl command "gamemode creative"; Restart; Stand 3.5 122 5.2; Do-Ctl look-at 3.5 122.69 2.97; Do-Ctl wait 8; Shot "08_after_restart"
        Do-Ctl container 3 123 2 minecraft:oak_slab 9 3; Do-Ctl wait 40; Holds "it still sorts after a restart" '"count":16,"item":"minecraft:oak_slab"' 3 121 2; Holds "and stone still stays" '"count":30,"item":"minecraft:cobblestone"' 3 123 2
        Drops "it drops with the chute" 3 "create:filter"
        Hold "minecraft:dirt" 1; Column 11; Drops "the chute itself drops" 11 "create:smart_chute"; Hasnt "a plain filter does not" "entity @e[type=item,nbt={Item:{id:'minecraft:dirt'}}]"
    }
    if ($Part -eq "attributes") {
        Shot "00_size"; Screen-Size; Corner 241 85 7
        Do-Ctl command "item replace entity @s hotbar.0 with create:attribute_filter 1"; Do-Ctl command "item replace entity @s hotbar.1 with minecraft:iron_ore 5"
        Do-Ctl select 1; Use-Item; Shot "01_empty"; Bar 1; At 16 27; Bar 1; Do-Ctl scroll-at ($x + 60) ($y + 35) 1; Do-Ctl wait 3; Shot "02_choices"
        At 182 26; Shot "03_added"; Do-Ctl scroll-at ($x + 24) ($y + 70) 1; Do-Ctl wait 3; Shot "04_chosen"; At 208 61; Do-Ctl wait 10
        Carries "the item keeps the attribute" "matched_attributes.*placeable"; Over-Item; Shot "05_tooltip"; Do-Ctl key esc tap; Do-Ctl wait 5
        # The first attribute of ore is that it can be placed.
        Column 3; Do-Ctl container 3 123 2 minecraft:stick 30 0; Do-Ctl container 3 123 2 minecraft:cobblestone 20 1; Do-Ctl wait 50; Shot "06_chute"
        Holds "blocks pass" '"count":20,"item":"minecraft:cobblestone"' 3 121 2; Holds "sticks stay" '"count":30,"item":"minecraft:stick"' 3 123 2; Drops "it drops with the chute" 3 "create:attribute_filter"
        Corner 218 79 7; Hold "create:package_filter" 1; Use-Item; Shot "07_package"; Do-Ctl type "Main*"; Do-Ctl wait 3; Shot "08_address"; At 185 55; Do-Ctl wait 10; Over-Item; Shot "09_tooltip"; Do-Ctl key esc tap; Do-Ctl wait 5
        Column 8; $n = 0; foreach ($to in "Main Base", "Depot") { Do-Ctl command "item replace block 8 123 2 container.$n with create:cardboard_package_12x12[create:package_address='$to']"; $n++ }; Do-Ctl wait 50
        Do-Ctl command "clear @s"; Do-Ctl command "item replace entity @s hotbar.5 from block 8 121 2 container.0"; Carries "the package for Main passes" "Main Base"; Do-Ctl command "clear @s"; Do-Ctl command "item replace entity @s hotbar.5 from block 8 123 2 container.1"; Carries "the other stays" "Depot"; Holds "only one went" '^(?!.*_package.*_package).*_package' 8 123 2
    }
    if ($Part -eq "categories") {
        Store 2 2 @("minecraft:wheat 64", "minecraft:diamond 3", "minecraft:iron_ingot 40", "minecraft:oak_log 9", "minecraft:apple 5")
        Hold "create:stock_link" 1; Stand 4.0 121 5.0; Shot "00_size"; Screen-Size; Aim 2 121 2 south
        Hold "create:stock_ticker" 1; Aim 2 121 3 south; Stand 7.0 120 5.5; Aim 8 119 3 up; Do-Ctl setblock 9 120 3 "create:blaze_burner[blaze=smouldering,facing=south]"; Do-Ctl wait 10
        # Two List Filters: iron and diamonds, and wheat.
        Do-Ctl command "clear @s"; $n = 0; foreach ($i in "create:filter", "create:filter", "minecraft:iron_ingot 5", "minecraft:diamond 5", "minecraft:wheat 5") { Do-Ctl command "item replace entity @s hotbar.$n with $i"; $n++ }
        Corner 214 99 5; Do-Ctl select 1; Use-Item; Bar 2; At 23 25; Bar 2; Bar 3; At 41 25; Bar 3; At 181 75; Do-Ctl wait 8
        Do-Ctl select 2; Use-Item; Bar 4; At 23 25; Bar 4; At 181 75; Do-Ctl wait 8
        $script:x = [math]::Truncate(($w - 192) / 2); $script:y = [math]::Truncate(($h - 131) / 2)
        function Tap($dx, $dy) { Do-Ctl click-at ($x + $dx) ($y + $dy); Do-Ctl wait 3 }
        Do-Ctl select 9; Stand 8.5 120 6.5; Click 8.5 120.5 3.6; Do-Ctl wait 10; Shot "01_empty"
        Tap 28 33; Shot "02_editor"; Tap 26 172; Tap 24 32; Tap 80 33; Do-Ctl type "Metals"; Do-Ctl wait 3; Shot "03_named"; Tap 176 68; Shot "04_one"
        Tap 28 53; Tap 44 172; Tap 24 32; Tap 80 33; Do-Ctl type "Food"; Do-Ctl wait 3; Tap 176 68; Tap 183 52; Do-Ctl scroll-at ($x + 60) ($y + 32) 1; Do-Ctl wait 3; Shot "05_food_first"; Tap 176 115; Do-Ctl wait 10
        Hasnt "the filters are in the ticker" "items entity @s hotbar.* create:filter"
        Click 9.5 120.5 3.9; Do-Ctl wait 45; Shot "06_sorted"
        $rest = ($h - 10 - 116) % 20; $tall = [math]::Min($h - 10 - $rest, 456); $script:x = [math]::Floor(($w - 226) / 2); $script:y = [math]::Floor(($h - $tall) / 2)
        Tap 60 43; Do-Ctl wait 5; Shot "07_food_hidden"; Tap 33 83; Do-Ctl wait 3; Shot "08_iron_ordered"
        Do-Ctl click-at ($x + 90) ($y + 26); Do-Ctl type "a"; Do-Ctl wait 5; Shot "09_search"; Do-Ctl key esc tap; Do-Ctl wait 10
        Restart; Do-Ctl select 9; Stand 8.5 120 6.5; Click 9.5 120.5 3.9; Do-Ctl wait 45; Shot "10_after_restart"; Do-Ctl key esc tap; Do-Ctl wait 8
        # Taken out again: the filter returns to the player, with its name.
        $script:x = [math]::Truncate(($w - 192) / 2); $script:y = [math]::Truncate(($h - 131) / 2)
        Do-Ctl command "clear @s"; Click 8.5 120.5 3.6; Do-Ctl wait 10; Tap 170 33; Shot "11_deleted"; Tap 176 115; Do-Ctl wait 10; Carries "a deleted category gives its filter back" "Food"
        Do-Ctl command "clear @s"; Do-Ctl command "setblock 8 120 3 air destroy"; Do-Ctl wait 4; Has "the other drops with the ticker" "entity @e[type=item,nbt={Item:{id:'create:filter'}}]"
    }
    if ($Part -eq "crafting") {
        # Iron swords, asked for with the "+" of the recipe viewer.
        Store 2 2 @("minecraft:iron_ingot 40", "minecraft:stick 10", "minecraft:iron_sword", "minecraft:wheat 20")
        Hold "create:stock_link" 1; Stand 4.0 121 5.0; Shot "00_size"; Screen-Size; Aim 2 121 2 south
        Hold "create:stock_ticker" 1; Aim 2 121 3 south; Stand 7.0 120 5.5; Aim 8 119 3 up; Do-Ctl setblock 9 120 3 "create:blaze_burner[blaze=smouldering,facing=south]"; Do-Ctl wait 10
        Do-Ctl command "clear @s"; Do-Ctl select 1; Stand 8.5 120 6.5; Click 9.5 120.5 3.9; Do-Ctl wait 45; Shot "01_beside"
        $rest = ($h - 10 - 116) % 20; $tall = [math]::Min($h - 10 - $rest, 456); $x = [math]::Floor(($w - 226) / 2); $y = [math]::Floor(($h - $tall) / 2)
        # Most first: iron, wheat, sticks, the sword.
        Do-Ctl scroll-at ($x + 24 + 60 + 9) ($y + 46) 1; Do-Ctl wait 3; Do-Ctl key r tap; Do-Ctl wait 15; Shot "02_recipe"
        if ($plus) { Do-Ctl scroll-at $plus[0] $plus[1] 0.01; Do-Ctl wait 3; Shot "03_plus"; Do-Ctl click-at $plus[0] $plus[1]; Do-Ctl wait 10; Shot "04_ordered" }
        # The wheel that pointed at the sword also ordered it. Anything beside the ingredients drops the recipe.
        Do-Ctl click-at ($x + 33) ($y + $tall - 63) right; Do-Ctl wait 3; Shot "04_sword_out"
        $rx = $x + 113 - 10 + 10; $ry = $y + $tall - 72 - 31 + 9
        Do-Ctl click-at $rx $ry; Do-Ctl click-at $rx $ry; Do-Ctl wait 3; Shot "05_three"
        Do-Ctl click-at ($x + 40) ($y + $tall - 31); Do-Ctl type "Main Base"; Do-Ctl wait 3; Do-Ctl click-at ($x + 180) ($y + $tall - 30); Do-Ctl wait 40; Shot "06_sent"; Do-Ctl key esc tap; Do-Ctl wait 5
        Holds "six iron and three sticks left" '"count":34,"item":"minecraft:iron_ingot".*"count":7,"item":"minecraft:stick"' 2 120 2
        Stand 4.0 121 5.0; Click 2.5 122.0 2.5; Do-Ctl wait 4; Carries "the package knows the recipe" 'ordered_crafts:\[\{count:3,(?:(?!ordered_stacks).)*iron_ingot'; Add-Content $log ((Ctl inventory).Trim())
    }
    if ($Part -eq "clipboard") {
        Shot "00_size"; Screen-Size; $x = [math]::Truncate(($w - 256) / 2); $y = [math]::Truncate(($h - 256) / 2)
        function Tap($dx, $dy) { Do-Ctl click-at ($x + $dx) ($y + $dy); Do-Ctl wait 3 }
        function Hit($px, $py, $pz) { Do-Ctl look-at $px $py $pz; Start-Sleep -Milliseconds 250; Do-Ctl mouse left click; Do-Ctl wait 4 }
        Do-Ctl command "clear @s"; Hold "create:clipboard" 1; Use-Item; Shot "01_empty"
        Do-Ctl type "Iron ingots"; Do-Ctl key enter tap; Do-Ctl type "A long line that has to go on in the next row"; Do-Ctl key enter tap; Do-Ctl type "#Main Base"; Do-Ctl key enter tap; Do-Ctl type "#Mine"; Do-Ctl wait 3; Shot "02_written"
        Tap 48 47; Tap 188 228; Do-Ctl type "Page two"; Do-Ctl wait 3; Shot "03_page_two"; Tap 60 228; Shot "04_checked"; Tap 243 176; Do-Ctl wait 10
        Carries "the item keeps the text" 'checked:1b.*Iron ingots.*#Main Base.*Page two.*type:.{0,2}written'; Shot "05_in_hand"
        # On a wall, on the floor, read there, and back into the hand.
        Do-Ctl fill 2 120 1 12 123 1 minecraft:stone; Stand 4.5 120 5.0; Sneak $true; Aim 4 121 1 south; Sneak $false; Do-Ctl wait 5
        Note ("block " + (Block 4 121 2)); Do-Ctl command "clear @s"; Do-Ctl look-at 4.5 121.5 2.0; Do-Ctl wait 4; Shot "06_on_wall"
        Do-Ctl mouse right click; Do-Ctl wait 8; Shot "07_read"; Do-Ctl key esc tap; Do-Ctl wait 5
        Restart; Do-Ctl select 1; Stand 4.5 120 5.0; Do-Ctl command "gamemode survival"; Hit 4.5 121.5 2.0; Do-Ctl wait 5; Carries "it comes back into the hand" 'checked:1b.*#Main Base.*Page two'; Do-Ctl command "gamemode creative"
        # From one Smart Chute to another, and from one Pulse Repeater to another.
        Do-Ctl command "item replace entity @s hotbar.1 with minecraft:iron_ingot"; Do-Ctl select 2; foreach ($at in 8, 10) { Do-Ctl setblock $at 121 2 "minecraft:chest[facing=north]"; Do-Ctl setblock $at 122 2 "create:smart_chute[powered=false]"; Do-Ctl setblock $at 123 2 "minecraft:chest[facing=north]" }
        Stand 8.5 122 5.2; Click 8.5 122.69 2.97; Do-Ctl wait 4; Do-Ctl select 1; Do-Ctl look-at 8.5 122.3 2.9; Do-Ctl wait 5; Shot "08_tip"; Click 8.5 122.3 2.9; Do-Ctl wait 3; Shot "09_copied"; Carries "the settings are on the clipboard" 'copied_values:.*Filtering.*iron_ingot'
        Stand 10.5 122 5.2; Do-Ctl look-at 10.5 122.3 2.9; Do-Ctl wait 5; Shot "10_paste_tip"; Hit 10.5 122.3 2.9; Shot "11_pasted"
        Do-Ctl container 10 123 2 minecraft:cobblestone 30 0; Do-Ctl container 10 123 2 minecraft:iron_ingot 20 1; Do-Ctl wait 50; Holds "iron passes the other chute" '"count":20,"item":"minecraft:iron_ingot"' 10 121 2; Holds "stone stays" '"count":30,"item":"minecraft:cobblestone"' 10 123 2
        Do-Ctl setblock 14 120 3 "create:pulse_repeater[inverted=true]"; Do-Ctl setblock 16 120 3 "create:pulse_repeater[inverted=false]"; Do-Ctl wait 5; Stand 15.0 120 6.0; Click 14.5 120.12 3.5; Hit 16.5 120.12 3.5; Do-Ctl wait 4
        $made = Block 16 120 3; Note ("{0} the repeater is turned over: {1}" -f $(if ($made -match "inverted.{0,3}true") { "PASS" } else { "FAIL" }), $made)
        # Its addresses are offered in a Package Filter; without a clipboard a tip says how.
        Do-Ctl command "item replace entity @s hotbar.1 with create:package_filter"; Do-Ctl select 2; Use-Item; Do-Ctl type "M"; Do-Ctl wait 3; Shot "12_offers"; Do-Ctl key down tap; Do-Ctl key tab tap; Do-Ctl wait 3; Shot "13_taken"; Do-Ctl key esc tap; Do-Ctl wait 8; Do-Ctl command "clear @s create:clipboard"; Carries "the address was taken" 'Mine'
        # A second clipboard takes the lines of the first off the wall, on either click.
        Do-Ctl command "clear @s"; Do-Ctl setblock 5 121 2 "create:clipboard[face=wall,facing=south]"; Do-Ctl select 1; Stand 4.5 120 5.0; Do-Ctl look-at 5.5 121.5 2.0; Do-Ctl wait 3; Do-Ctl mouse right click; Do-Ctl wait 8; Do-Ctl type "#Depot"; Do-Ctl wait 3; Do-Ctl key esc tap; Do-Ctl wait 8
        Hold "create:clipboard" 1; Do-Ctl look-at 5.5 121.5 2.0; Do-Ctl wait 5; Shot "15_copy_tip"; Hit 5.5 121.5 2.0; Do-Ctl wait 3; Shot "16_entries"; Carries "it has the other's lines" '#Depot'
        Do-Ctl setblock 5 121 1 minecraft:air; Do-Ctl wait 5; Has "without its wall it drops" "entity @e[type=item,nbt={Item:{id:'create:clipboard'}}]"
        Do-Ctl command "clear @s"; Hold "create:package_filter" 1; Use-Item; $fx = [math]::Truncate(($w - 218) / 2) - 11; Do-Ctl scroll-at ($fx + 44 + 129 + 10) ([math]::Truncate(($h - 79 - 112) / 2) + 7 + 30) 1; Do-Ctl wait 3; Shot "14_tip"; Do-Ctl key esc tap
    }
    if ($Part -eq "copying") {
        # Settings given to a clipboard, pasted into each machine, and copied out of it again.
        function Board($values) { Do-Ctl command "item replace entity @s hotbar.0 with create:clipboard[create:clipboard_content={type:'written',pages:[],read_only:0b,previously_opened_page:0,copied_values:{$values}}]"; Do-Ctl select 1; Do-Ctl wait 2 }
        $dirt = "Filter:{id:'minecraft:dirt',count:1}"; $x = -6
        $all = @(
            @("create:creative_motor[facing=up]", "Speed:{Value:100,Row:0}", "Speed:\{Row:0,Value:100"),
            @("create:rotation_speed_controller[axis=x]", "Speed:{Value:64,Row:1}", "Speed:\{Row:1,Value:64"),
            @("create:mechanical_arm[ceiling=false]", "SelectionMode:{Value:2,Row:0}", "SelectionMode:\{Row:0,Value:2"),
            @("create:windmill_bearing[facing=up]", "RotationDirection:{Value:1,Row:0}", "RotationDirection:\{Row:0,Value:1"),
            @("create:mechanical_bearing[facing=up]", "MovementMode:{Value:2,Row:0}", "MovementMode:\{Row:0,Value:2"),
            @("create:mechanical_piston[facing=up,state=retracted]", "MovementMode:{Value:1,Row:0}", "MovementMode:\{Row:0,Value:1"),
            @("create:pulse_extender[facing=south]", "Timings:{Value:30,Row:1}", "Timings:\{Row:1,Value:30"),
            @("create:copper_valve_handle[facing=up]", "Settings:{Value:90,Row:0}", "Settings:\{Row:0,Value:90"),
            @("create:redstone_link[facing=up]", "Frequencies:{First:{id:'minecraft:dirt',count:1},Last:{id:'minecraft:stick',count:1}}", "First:\{[^}]*dirt.*Last:\{[^}]*stick"),
            @("create:brass_funnel[facing=south,extracting=true]", "Filtering:{Value:5,Row:1,$dirt}", "Filtering:\{Filter:\{[^}]*dirt.*Row:1,Value:5", 0.5),
            @("create:deployer[facing=south]", "Filtering:{$dirt}", "Filter:\{[^}]*dirt"),
            @("create:basin", "Filtering:{$dirt}", "Filter:\{[^}]*dirt"),
            @("create:mechanical_saw[facing=up]", "Filtering:{$dirt}", "Filter:\{[^}]*dirt"),
            @("create:linear_chassis[axis=x]", "Chassis:{Value:11,Row:0}", "Chassis:\{Row:0,Value:11"),
            @("create:content_observer[facing=south]", "Filtering:{$dirt}", "Filter:\{[^}]*dirt"),
            @("create:smart_fluid_pipe[face=floor,facing=south]", "Filtering:{$dirt}", "Filter:\{[^}]*dirt"))
        foreach ($m in $all) {
            $name = $m[0] -replace "create:|\[.*"; Do-Ctl setblock $x 120 1 minecraft:stone; Do-Ctl setblock $x 120 2 $m[0]; Board $m[1]; $up = if ($m[3]) { $m[3] } else { 0.15 }; Stand ($x + 0.5) 121 4.6; Do-Ctl look-at ($x + 0.5) (120 + $up) 2.5; Do-Ctl wait 4
            if ($name -match "motor|basin|link|arm") { Shot $name }
            Do-Ctl mouse left click; Do-Ctl wait 5; Hold "create:clipboard" 1; Do-Ctl mouse right click; Do-Ctl wait 5; Carries $name $m[2]; if ((Ctl screen) -match '"mod"') { Note "off: missed $name"; Do-Ctl key esc tap; Do-Ctl wait 4 }; $x += 2
        }
        Shot "z_all"
        # In survival a filter is used up, and one that is missing is asked for.
        Do-Ctl command "gamemode survival"; Do-Ctl command "clear @s"; Do-Ctl setblock 2 120 8 create:basin; Do-Ctl setblock 4 120 8 create:basin; Board "Filtering:{Filter:{id:'create:filter',count:1}}"; Do-Ctl command "item replace entity @s hotbar.4 with create:filter 1"
        Stand 2.5 121 10.6; Do-Ctl look-at 2.5 120.15 8.5; Do-Ctl wait 3; Do-Ctl mouse left click; Do-Ctl wait 5; Hasnt "the filter was used" "items entity @s hotbar.* create:filter"
        Stand 4.5 121 10.6; Do-Ctl look-at 4.5 120.15 8.5; Do-Ctl wait 3; Do-Ctl mouse left click; Do-Ctl wait 5; Says "a missing one is asked for" "Requires List Filter item"; Shot "z_missing"
        Board "Filtering:{$dirt}"; Stand 2.5 121 10.6; Do-Ctl look-at 2.5 120.15 8.5; Do-Ctl wait 3; Do-Ctl mouse left click; Do-Ctl wait 5; Has "the filter comes back" "items entity @s hotbar.* create:filter[count=1]"; Do-Ctl command "gamemode creative"
        # Offers in the Stock Keeper, over the box, and a click takes one.
        Store 14 8 @("minecraft:wheat 64"); Hold "create:stock_link" 1; Stand 16.0 121 11.0; Shot "00_size"; Screen-Size; Aim 14 121 8 south
        Hold "create:stock_ticker" 1; Aim 14 121 9 south; Stand 19.0 120 11.5; Aim 20 119 9 up; Do-Ctl setblock 21 120 9 "create:blaze_burner[blaze=smouldering,facing=south]"; Do-Ctl wait 10
        Do-Ctl command "clear @s"; $lines = (1..9 | ForEach-Object { "{checked:0b,text:'#Base $_',icon:{},item_amount:0}" }) -join ","
        Do-Ctl command "item replace entity @s hotbar.5 with create:clipboard[create:clipboard_content={type:'written',pages:[[$lines]],read_only:0b,previously_opened_page:0}]"
        Do-Ctl select 1; Stand 20.5 120 12.5; Click 21.5 120.5 9.9; Do-Ctl wait 45
        $rest = ($h - 10 - 116) % 20; $tall = [math]::Min($h - 10 - $rest, 456); $sx = [math]::Floor(($w - 226) / 2); $sy = [math]::Floor(($h - $tall) / 2)
        Do-Ctl click-at ($sx + 40) ($sy + $tall - 31); Do-Ctl wait 4; Shot "zz_offers"; Do-Ctl scroll-at ($sx + 40) ($sy + $tall - 60) -1; Do-Ctl wait 3; Shot "zz_scrolled"
        Do-Ctl click-at ($sx + 40) ($sy + $tall - 45); Do-Ctl wait 4; Shot "zz_taken"
    }
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
