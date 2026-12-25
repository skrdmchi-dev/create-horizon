# Builds the mod, then checks Item Vaults in the real game: joining, looks, a funnel filling one, a
# chute emptying it, comparators, a restart, placing by hand and the wrench. Disposable world only.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_vault.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "vault-verify"
if ($Build) { $out = Join-Path $out $Build }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "VaultVerifyTemp"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Vault verification $(Get-Date -Format s)" | Set-Content $log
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

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    Start-Game
    Ctl time 6000 | Out-Null
    Ctl fill -10 119 -8 24 119 14 minecraft:stone | Out-Null
    Clear-Deck
    Ctl command "gamerule minecraft:advance_time false" | Out-Null
    Ctl command "gamemode survival" | Out-Null

    # Joining, and the look of every size along both directions.
    Ctl fill 0 120 -6 2 122 2 "create:item_vault[axis=z]" | Out-Null
    Ctl fill 5 120 0 10 121 1 "create:item_vault[axis=x]" | Out-Null
    Ctl setblock 5 120 5 create:item_vault | Out-Null
    Ctl fill 7 120 5 9 120 5 "create:item_vault[axis=x]" | Out-Null
    Start-Sleep -Milliseconds 700
    Is "3x3x9 starts" 0 120 -6 "across=start.*height=start.*large=true.*length=start"
    Is "3x3x9 ends" 2 122 2 "across=end.*height=end.*large=true.*length=end"
    Is "2x2x6 ends" 10 121 1 "across=end.*height=end.*large=false.*length=end"
    Is "one block stays alone" 5 120 5 "across=single.*height=single.*length=single"
    Is "three in a row" 8 120 5 "across=single.*length=middle"
    Stand 6.5 126 11.5
    Ctl look-at 5 120 0 | Out-Null
    Start-Sleep -Milliseconds 800
    Shot "01_sizes"
    Stand 12.5 125 -5.5
    Ctl look-at 5 120 0 | Out-Null
    Start-Sleep -Milliseconds 800
    Shot "02_sizes_from_behind"
    Ctl setblock 1 121 -2 minecraft:air | Out-Null
    Start-Sleep -Milliseconds 500
    Is "a hole in the middle leaves two shorter vaults" 0 120 -3 "large=true.*length=end"
    Clear-Deck

    # A funnel fills a 2x2x2 vault, a comparator reads it, and it is there after a restart.
    Ctl fill 0 122 0 1 123 1 "create:item_vault[axis=z]" | Out-Null
    Ctl setblock 1 124 1 "create:andesite_funnel[facing=up]" | Out-Null
    Ctl setblock 2 121 0 minecraft:stone | Out-Null
    Ctl setblock 3 121 0 minecraft:stone | Out-Null
    Ctl setblock 2 122 0 "minecraft:comparator[facing=west]" | Out-Null
    Ctl setblock 3 122 0 minecraft:redstone_wire | Out-Null
    Start-Sleep -Milliseconds 500
    Is "an empty vault gives no signal" 3 122 0 "power=0"
    Item 1.5 124.8 1.5 minecraft:cobblestone 64
    Start-Sleep -Milliseconds 700
    Item 1.5 124.8 1.5 minecraft:diamond 10
    Start-Sleep -Milliseconds 1500
    Is "a comparator reads it" 3 122 0 "power=1\b"
    Stand 5.5 123 4.5
    Ctl look-at 1 122.5 1 | Out-Null
    Start-Sleep -Milliseconds 500
    Shot "03_funnel_and_comparator"
    Stop-Game
    Start-Game
    $script:floor = $null
    Is "still joined after a restart" 1 123 1 "across=end.*height=end.*length=end"
    Ctl setblock 1 123 1 minecraft:air | Out-Null
    Start-Sleep -Milliseconds 500
    Ctl setblock 0 120 0 minecraft:chest | Out-Null
    Ctl setblock 0 121 0 create:chute | Out-Null
    Wait-Chest "a chute empties it after a restart and a broken block" 0 120 0 "(?s)(cobblestone.*64|64.*cobblestone).*(diamond.*10|10.*diamond)" 15
    Start-Sleep -Milliseconds 500
    Is "and the signal goes out" 3 122 0 "power=0"
    Clear-Deck

    # Breaking one drops what it held.
    Ctl setblock 12 120 2 create:item_vault | Out-Null
    Ctl setblock 12 121 2 "create:andesite_funnel[facing=up]" | Out-Null
    Start-Sleep -Milliseconds 300
    Item 12.5 121.8 2.5 minecraft:emerald 5
    Start-Sleep -Milliseconds 1200
    Hold "" 0
    Ctl setblock 12 120 2 minecraft:air | Out-Null
    Start-Sleep -Milliseconds 700
    Ctl command "tp @s 12.5 120 2.5" | Out-Null
    Start-Sleep -Milliseconds 1500
    Has "a broken vault drops its items" minecraft:emerald 5

    # By hand: a vault on the end of a 2x2 one brings its whole layer.
    Clear-Deck
    Ctl fill 16 120 2 17 121 2 "create:item_vault[axis=z]" | Out-Null
    Hold create:item_vault 8
    Stand 16.5 121 6.5
    Click 16 120 2 south
    Has "one click places the whole layer" create:item_vault 4
    Is "which joins the vault" 17 121 3 "across=end.*height=end.*length=end"
    Shot "04_layer_by_hand"
    Hold create:wrench 1
    Stand 17.5 123 5.5
    Click 17 121 3 up
    Is "a wrench on top turns one block" 17 121 3 "axis=x"
    Is "and the rest is still a vault" 16 120 3 "axis=z"
    Shot "05_turned"
}
finally {
    Stop-Game
    Remove-Item -Recurse -Force "$run\saves\$world", "$run\.horizon-cache" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
