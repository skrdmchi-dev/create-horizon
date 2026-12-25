# Builds the mod, then breaks every block in the real game, mines some in survival with the right and the wrong
# tool, and looks at the shapes. Saves screenshots plus a log. Nothing outside a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_mining.ps1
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
$out = Join-Path (Split-Path $repo -Parent) "mining-verify"
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "MiningVerifyTemp"
if ($Build) { $out = Join-Path $out $Build }

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Mining verification $(Get-Date -Format s)" | Set-Content $log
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

    # Part 1: what the game's own drop tables give for every block, mined with a pickaxe.
    Ctl command "gamerule minecraft:send_command_feedback true" | Out-Null
    $tables = "$repo\data\create\loot_table\blocks"
    $names = Get-ChildItem $tables -Filter *.json | ForEach-Object BaseName | Sort-Object
    $counts = @{ PASS = 0; FAIL = 0 }
    foreach ($name in $names) {
        Ctl setblock 5 120 2 "create:$name" | Out-Null
        $reply = Ctl command "loot spawn 5 121 2 mine 5 120 2 minecraft:netherite_pickaxe"
        $got = if ($reply -match '"chat":\["Dropped (\d+) \[?(.*?)\]? from') { "$($Matches[1]) $($Matches[2])" } elseif ($reply -match "Dropped (\d+) items") { "$($Matches[1]) items" } else { "nothing" }
        $table = Get-Content -Raw "$tables\$name.json" | ConvertFrom-Json
        # Glass only drops with silk touch, and the clipboard's drop is code in Create.
        $want = [bool]($table.pools | Where-Object { $_.condition -ne "minecraft:tool/can_silk_touch" })
        # The rope and its magnet drop nothing in Create; belts and cranks can't stand alone here.
        if ($name -in "rope", "pulley_magnet", "belt", "hand_crank") { $want = $false }
        $ok = ($got -notmatch "^(nothing|0)") -eq $want
        $counts[$(if ($ok) { "PASS" } else { "FAIL" })]++
        Note ("{0} drop of {1}: {2}" -f $(if ($ok) { "ok" } else { "FAIL" }), $name, $got)
        if (-not $ok) { Add-Content $log $reply }
    }
    # Fortune III gives more than one raw zinc an ore on average.
    Ctl setblock 5 120 2 create:zinc_ore | Out-Null
    $zinc = 0
    foreach ($i in 1..20) {
        $reply = Ctl command "loot spawn 5 121 2 mine 5 120 2 minecraft:netherite_pickaxe[minecraft:enchantments={'minecraft:fortune':3}]"
        if ($reply -match "Dropped (\d+)") { $zinc += [int]$Matches[1] }
    }
    Note "$(if ($zinc -gt 24) { 'PASS' } else { 'FAIL' }) fortune: $zinc raw zinc from 20 ores"
    Note "$(if ($counts.FAIL) { 'FAIL' } else { 'PASS' }) drops: $($counts.PASS) of $($names.Count) blocks right"

    Ctl command "gamerule minecraft:send_command_feedback false" | Out-Null

    # Part 2: real mining in survival.
    Clear-Deck
    Ctl command "gamemode survival" | Out-Null
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
    function Mine($tool, $block, $want) {
        Ctl command "clear @s" | Out-Null
        if ($tool) { Ctl command "give @s $tool" | Out-Null; Ctl select 1 | Out-Null }
        Ctl setblock 5 120 2 "create:$block" | Out-Null
        Ctl tp 5.5 120 4.5 | Out-Null
        Start-Sleep -Milliseconds 200
        $reply = Ctl break 5 120 2 --timeout 20
        $ticks = if ($reply -match '"ticks":\s*(\d+)') { $Matches[1] } else { "?" }
        $got = if ($reply -match '"drops":\s*(\{.*?\})') { $Matches[1] } else { "" }
        $names = @([regex]::Matches($got, '"((?:create|minecraft):[a-z_]+)"') | ForEach-Object { $_.Groups[1].Value } | Sort-Object -Unique)
        $ok = if ($want) { $names -contains $want } else { $names.Count -eq 0 }
        Note ("{0} {1} with {2}: {3} in {4} ticks" -f $(if ($ok) { "PASS" } else { "FAIL" }), $block, $(if ($tool) { $tool -replace "minecraft:", "" } else { "bare hand" }), $(if ($names) { $names -join ", " } else { "nothing" }), $ticks)
        Ctl command "kill @e[type=minecraft:item]" | Out-Null
        Ctl setblock 5 120 2 minecraft:air | Out-Null
    }
    Mine "minecraft:iron_pickaxe" "cut_limestone_bricks" "create:cut_limestone_bricks"
    Mine "" "cut_limestone_bricks" ""
    Mine "minecraft:iron_pickaxe" "copper_shingles" "create:copper_shingles"
    Mine "minecraft:wooden_pickaxe" "copper_shingles" ""
    Mine "minecraft:iron_pickaxe" "zinc_ore" "create:raw_zinc"
    Mine "minecraft:stone_pickaxe" "zinc_ore" ""
    Mine "minecraft:iron_pickaxe[minecraft:enchantments={'minecraft:silk_touch':1}]" "zinc_ore" "create:zinc_ore"
    Mine "minecraft:iron_axe" "stockpile_switch" "create:stockpile_switch"
    Mine "minecraft:iron_pickaxe" "white_toolbox" "create:white_toolbox"
    Mine "minecraft:iron_pickaxe" "framed_glass" ""

    # Part 3: the outline of the new shapes, one shot each.
    Ctl command "clear @s" | Out-Null
    Ctl command "gamemode creative" | Out-Null
    Clear-Deck
    $looks = @(
        @("cuckoo_clock[facing=south]", 0), @("peculiar_bell[facing=south,attachment=floor]", 0), @("smart_fluid_pipe[facing=east,face=floor]", 0),
        @("stock_link[face=wall,facing=south]", 0), @("track_station", 0), @("rotation_speed_controller[axis=x]", 0),
        @("andesite_table_cloth", 0), @("nixie_tube[facing=south,double_face=floor]", 0), @("copper_valve_handle[facing=up]", 0),
        @("item_hatch[facing=south]", 0), @("steam_whistle[facing=south,wall=true,size=medium]", 0), @("white_postbox[facing=east]", 0),
        @("clipboard[face=wall,facing=south]", 0), @("steam_engine[face=wall,facing=south]", 0), @("track[shape=xo]", 0), @("track[shape=pd]", 0))
    foreach ($look in $looks) {
        Ctl setblock 5 121 1 minecraft:stone | Out-Null
        Ctl setblock 5 120 2 minecraft:stone | Out-Null
        Ctl setblock 5 121 2 "create:$($look[0])" | Out-Null
        Stand 6.9 121 4.3
        Ctl look-at block 5 121 2 | Out-Null
        Start-Sleep -Milliseconds 400
        Shot ("shape_" + ($look[0] -replace "[^a-z_]+", "_"))
        Note ("aim at $($look[0]): " + (Ctl looking-at).Trim())
        Ctl setblock 5 121 2 minecraft:air | Out-Null
    }
}
finally {
    Ctl quit | Out-Null
    Start-Sleep -Seconds 3
    Remove-Item -Recurse -Force "$run\saves\$world" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
