# Builds the mod, then drives the real game through every Mechanical Belt behaviour and saves
# screenshots plus a log. Nothing outside a disposable world is touched.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_belts.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\verify_belts.ps1 -Package   # after checking the shots
param(
    [switch]$Package,
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "belt-verify"
$instance = "$env:APPDATA\horizon\instances\create"
# The launcher finds instances through HORIZON_HOME, the game finds its saves through it: it must
# be unset while building and only point at the instance once the game runs.
Remove-Item Env:HORIZON_HOME -ErrorAction SilentlyContinue
$versions = "$env:APPDATA\horizon-launcher\versions"
$ctl = "$versions\$Version\horizon-ctl.exe"
$world = "BeltVerifyTemp"

if ($Package) {
    $env:HMOD_SRC = $repo
    $env:HMOD_DST = "$instance\horizon-native-mods\create.hmod"
    @'
import os, zipfile
src, dst = os.environ["HMOD_SRC"], os.environ["HMOD_DST"]
with zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as zf:
    for f in ["horizon-mod.toml", "Cargo.toml"]:
        zf.write(os.path.join(src, f), f)
    for folder in ["src", "assets", "data"]:
        for root, dirs, files in os.walk(os.path.join(src, folder)):
            dirs[:] = [d for d in dirs if d != "__pycache__"]
            for fn in files:
                full = os.path.join(root, fn)
                zf.write(full, os.path.relpath(full, src).replace(os.sep, "/"))
print("Packaged", dst)
'@ | python -
    if ($LASTEXITCODE -ne 0) { throw "Packaging failed" }
    & $Launcher native-build --instance create --version $Version --trust-native-code
    exit $LASTEXITCODE
}

New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Belt verification $(Get-Date -Format s)" | Set-Content $log
function Note($text) { Write-Host $text; Add-Content $log $text }

python "$repo\scripts\import_create_assets.py" --belt-frames
if ($LASTEXITCODE -ne 0) { throw "Belt frame generation failed" }

# The launcher reports on stderr too, which Windows PowerShell would treat as an error.
$ErrorActionPreference = "Continue"
$build = & $Launcher native-build $repo --instance create --version $Version --trust-native-code 2>&1 | Out-String
$ErrorActionPreference = "Stop"
Add-Content $log $build
if ($build -notmatch "(native-c666da0-[0-9a-f]+) built") { Write-Host $build; throw "Build failed, see $log" }
$game = "$versions\$($Matches[1])\horizon-client.exe"
Note "Built $($Matches[1])"
$env:HORIZON_HOME = $instance

function Ctl {
    $ErrorActionPreference = "Continue"
    $reply = & $ctl @args 2>&1 | Out-String
    Add-Content $log "> $args`r`n$($reply.Trim())"
    $reply
}
function Shot($name) { Ctl screenshot (Join-Path $out "$name.png") | Out-Null; Note "shot $name" }
function Item($x, $y, $z, $id, $n) {
    Ctl command "summon minecraft:item $x $y $z {Item:{id:'$id',count:$n}}" | Out-Null
}
# Two shafts joined with real Belt Connector clicks from a standing position within reach.
# (Belts can't be placed block by block: as in Create, a lone segment destroys itself.)
function Belt($from, $to, $axis, $stand) {
    Ctl setblock $from[0] $from[1] $from[2] "create:shaft[axis=$axis]" | Out-Null
    Ctl setblock $to[0] $to[1] $to[2] "create:shaft[axis=$axis]" | Out-Null
    Ctl tp $stand[0] $stand[1] $stand[2] | Out-Null
    Ctl select create:belt_connector | Out-Null
    foreach ($p in @($from, $to)) {
        Ctl look-at block $p[0] $p[1] $p[2] | Out-Null
        Start-Sleep -Milliseconds 300
        Ctl mouse right click | Out-Null
        Start-Sleep -Milliseconds 400
    }
    Ctl select 9 | Out-Null
    Note ("belt $from -> ${to}: " + (Ctl block $from[0] $from[1] $from[2]).Trim())
}
function Clear-Deck {
    Ctl fill -4 120 -8 24 132 14 minecraft:air | Out-Null
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
    Start-Sleep -Milliseconds 600
    Ctl command "kill @e[type=minecraft:item]" | Out-Null
}

Remove-Item -Recurse -Force "$instance\saves\$world" -ErrorAction SilentlyContinue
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

    # 1. Placement with the Belt Connector: dust line, two clicks, five belt blocks.
    Ctl setblock 3 121 2 "create:shaft[axis=z]" | Out-Null
    Ctl setblock 7 121 2 "create:shaft[axis=z]" | Out-Null
    Ctl setblock 3 121 1 "create:creative_motor[facing=south]" | Out-Null
    Ctl give create:belt_connector 16 | Out-Null
    Ctl select create:belt_connector | Out-Null
    Ctl look-at block 3 121 2 south | Out-Null
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 400
    Ctl look-at block 7 121 2 south | Out-Null
    Start-Sleep -Milliseconds 1200
    Shot "01_connector_line"
    Ctl mouse right click | Out-Null
    Start-Sleep -Milliseconds 700
    Note ("placed middle: " + (Ctl block 5 121 2).Trim())
    Ctl select 9 | Out-Null
    Ctl look-at 5.5 121.6 2.5 | Out-Null
    Shot "02_horizontal_a"
    Start-Sleep -Milliseconds 350
    Shot "03_horizontal_b_scrolled"

    # 2. Items ride, queue one block apart and leave the end (16 RPM moves towards -X).
    Item 6.5 122.4 2.5 "minecraft:cobblestone" 16
    Item 5.2 122.4 2.5 "minecraft:iron_ingot" 5
    Start-Sleep -Milliseconds 1500
    Shot "04_items_a"
    Start-Sleep -Milliseconds 1500
    Shot "05_items_b"
    Start-Sleep -Seconds 7
    Shot "06_items_ejected"
    Note ("items on the ground: " + (Ctl entities 16 item).Trim())

    # 3. The belt carries the player.
    Ctl tp 7.0 122 2.5 | Out-Null
    Start-Sleep -Milliseconds 500
    Note ("ride start: " + (Ctl state).Trim())
    Start-Sleep -Seconds 3
    Note ("ride end: " + (Ctl state).Trim())
    Ctl tp 5.5 120 5.5 | Out-Null

    # 4. Breaking one segment leaves shafts at the pulleys and air between them.
    Ctl setblock 5 121 2 minecraft:air | Out-Null
    Start-Sleep -Milliseconds 500
    foreach ($x in 3..7) { Note ("after break x=$x " + (Ctl block $x 121 2).Trim()) }
    Shot "07_broken"

    # 5. Slopes both ways, vertical and sideways.
    Clear-Deck
    Belt @(1, 121, 0) @(4, 124, 0) "z" @(3.0, 120, 3.0)
    Ctl setblock 1 121 -1 "create:creative_motor[facing=south]" | Out-Null
    Belt @(6, 124, 0) @(9, 121, 0) "z" @(8.0, 120, 3.0)
    Ctl setblock 6 124 -1 "create:creative_motor[facing=south]" | Out-Null
    Belt @(11, 121, 0) @(11, 124, 0) "z" @(11.5, 120, 3.0)
    Ctl setblock 11 121 -1 "create:creative_motor[facing=south]" | Out-Null
    Belt @(13, 121, 0) @(16, 121, 0) "y" @(15.0, 120, 3.0)
    Ctl setblock 13 120 0 "create:creative_motor[facing=up]" | Out-Null
    Ctl tp 8.5 120 9.5 | Out-Null
    Ctl look-at 8.5 122.3 0.5 | Out-Null
    Start-Sleep -Milliseconds 800
    Item 3.5 125.4 0.5 "minecraft:iron_ingot" 1
    Item 8.0 124.0 0.5 "minecraft:cobblestone" 1
    Start-Sleep -Milliseconds 1200
    Shot "08_slopes_a"
    Start-Sleep -Milliseconds 350
    Shot "09_slopes_b_scrolled"

    # 6. A press over a belt: 4 ingots become 4 sheets, one at a time.
    Clear-Deck
    Belt @(3, 121, 2) @(8, 121, 2) "z" @(5.9, 120, 5.0)
    Ctl setblock 3 121 1 "create:creative_motor[facing=south]" | Out-Null
    Ctl setblock 5 123 2 "create:mechanical_press[facing=south]" | Out-Null
    Ctl setblock 5 123 1 "create:creative_motor[facing=south]" | Out-Null
    Ctl tp 5.5 120 6.5 | Out-Null
    Ctl look-at 5.5 121.9 2.5 | Out-Null
    Item 7.0 122.4 2.5 "minecraft:iron_ingot" 4
    Start-Sleep -Milliseconds 3500
    foreach ($n in 1..4) { Shot "10_press_$n"; Start-Sleep -Milliseconds 900 }
    Start-Sleep -Seconds 18
    Shot "11_press_done"
    Note ("pressed output: " + (Ctl entities 16 item).Trim())
}
finally {
    Ctl quit | Out-Null
    Start-Sleep -Seconds 3
    Remove-Item -Recurse -Force "$instance\saves\$world" -ErrorAction SilentlyContinue
}
Write-Host "`nDone. Screenshots and log.txt are in $out"
