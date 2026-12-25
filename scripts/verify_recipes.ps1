# Builds the mod, then checks in the real game that every Create recipe loads, and crafts a selection
# at a crafting and a smithing table. Only a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_recipes.ps1
#   ... -Build native-c666da0-0123456789ab   # a build made earlier, with a results folder of its own
param(
    [string]$Build = "",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "recipe-verify"
if ($Build) { $out = Join-Path $out $Build }
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "RecipeVerifyTemp"

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Recipe verification $(Get-Date -Format s)" | Set-Content $log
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

# Crafts from "x item" entries in a crafting table, one per grid cell; "" leaves a cell empty.
function Craft($what, $cells, $result, $count) {
    Ctl command "clear @s" | Out-Null
    $kinds = @($cells | Where-Object { $_ } | Select-Object -Unique)
    foreach ($k in $kinds) { Ctl command "give @s $k $(@($cells -eq $k).Count)" | Out-Null }
    Ctl interact 0 120 2 | Out-Null
    Start-Sleep -Milliseconds 150
    $slots = (Ctl menu | ConvertFrom-Json).slots
    foreach ($k in $kinds) {
        $from = @($slots | Where-Object { $_.stack.item -eq $k } | ForEach-Object { $_.slot })
        foreach ($slot in $from) {
            Ctl click-slot $slot | Out-Null
            for ($c = 0; $c -lt $cells.Count; $c++) {
                if ($cells[$c] -ne $k -or $script:filled -contains "$what $c") { continue }
                Ctl click-slot (100 + $c) right | Out-Null
                $script:filled += "$what $c"
                if ($from.Count -gt 1) { break }
            }
        }
    }
    Start-Sleep -Milliseconds 150
    if ($what -in $pictures) { Shot ($what -replace " ", "_") }
    Ctl click-slot 200 shift | Out-Null
    Start-Sleep -Milliseconds 150
    Ctl close | Out-Null
    $left = @($kinds | Where-Object { $_ -ne $result -and (Count $_) -gt 0 })
    $got = Count $result
    Check $what ($got -eq $count -and -not $left) "$got $result of $count, left over: $left"
}
$script:filled = @()
$pictures = "seat dyed black", "window from Create's glass"

Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
try {
    Start-Game
    Ctl fill -4 119 -4 6 119 6 minecraft:stone | Out-Null
    Ctl command "gamemode survival" | Out-Null
    Ctl setblock 0 120 2 minecraft:crafting_table | Out-Null
    Ctl setblock 2 120 2 minecraft:smithing_table | Out-Null
    Stand 1.5 121 4.5

    # The game answers "Unknown recipe" for one it dropped while loading. Conditions name other mods.
    $folder = Join-Path $repo "data\create\recipe"
    $names = Get-ChildItem $folder -Recurse -Filter *.json | Where-Object { -not (Select-String -Path $_.FullName -Pattern "neoforge:conditions" -Quiet) } | ForEach-Object { $_.FullName.Substring($folder.Length + 1).Replace("\", "/") -replace "\.json$" }
    $parts = 6
    $jobs = foreach ($part in 0..($parts - 1)) {
        $mine = @(for ($i = $part; $i -lt $names.Count; $i += $parts) { $names[$i] })
        Start-Job -ArgumentList $ctl, $socket, $mine {
            param($ctl, $socket, $mine)
            foreach ($n in $mine) {
                $reply = & $ctl --socket $socket command "recipe give @s create:$n" 2>&1 | Out-String
                if ($reply -notmatch "Unlocked \d+ recipe|No new recipes") { "$n ($($reply.Trim()))" }
            }
        }
    }
    $missing = @($jobs | Wait-Job | Receive-Job)
    $jobs | Remove-Job
    Check "every recipe is loaded" (-not $missing) "$($names.Count) asked for, dropped: $missing"
    $bad = Select-String -Path "$run\ctl*.log" -Pattern "invalid ingredient"
    Check "no invalid ingredients in the log" (-not $bad) "$(@($bad).Count) found"

    $s = "create:cut_granite_slab"; $n = "create:copper_nugget"; $z = "create:zinc_nugget"; $g = "create:framed_glass"
    Craft "seat dyed black" @("create:white_seat", "minecraft:black_dye") create:black_seat 1
    Craft "valve handle dyed red" @("create:copper_valve_handle", "minecraft:red_dye") create:red_valve_handle 1
    Craft "valve handle back to copper" @("create:red_valve_handle") create:copper_valve_handle 1
    Craft "postbox dyed blue" @("create:white_postbox", "minecraft:blue_dye") create:blue_postbox 1
    Craft "table cloth dyed lime" @("create:white_table_cloth", "minecraft:lime_dye") create:lime_table_cloth 1
    Craft "slime ball" @("create:dough", "minecraft:lime_dye") minecraft:slime_ball 1
    Craft "name tag" @("minecraft:black_dye", "minecraft:string", "create:cardboard") minecraft:name_tag 1
    Craft "book" @("create:cardboard", "minecraft:paper", "minecraft:paper", "minecraft:paper") minecraft:book 1
    Craft "slabs back to a block" @($s, $s) create:cut_granite 1
    Craft "chain from zinc" @($z, "", "", "create:zinc_ingot", "", "", $z) minecraft:iron_chain 1
    Craft "copper from Create's nuggets" @($n, $n, $n, $n, $n, $n, $n, $n, $n) minecraft:copper_ingot 1
    Craft "experience nuggets" @("create:experience_block") create:experience_nugget 9
    Craft "window from Create's glass" @("", "minecraft:oak_planks", "", "minecraft:oak_planks", $g, "minecraft:oak_planks") create:oak_window 2

    # Smithing: template, base, addition.
    Ctl command "clear @s" | Out-Null
    foreach ($k in "minecraft:netherite_upgrade_smithing_template", "create:copper_diving_boots", "minecraft:netherite_ingot") { Ctl give $k 1 | Out-Null }
    Ctl interact 2 120 2 | Out-Null
    Start-Sleep -Milliseconds 200
    foreach ($i in 0..2) { Ctl click-slot $i | Out-Null; Ctl click-slot (600 + $i) | Out-Null }
    Start-Sleep -Milliseconds 200
    Shot "smithing"
    Ctl click-slot 650 shift | Out-Null
    Start-Sleep -Milliseconds 200
    Ctl close | Out-Null
    Has "netherite diving boots" create:netherite_diving_boots 1
}
finally {
    Stop-Game
    Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
