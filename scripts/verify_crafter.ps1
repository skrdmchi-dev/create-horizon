# Drives the real game and checks the Mechanical Crafter: a 5x5 Crushing Wheel, a row of three filled
# together, covers, clicks, placing, and a restart. The parts run side by side, each in its own game, world and folder.
#
#   powershell -ExecutionPolicy Bypass -File scripts\verify_crafter.ps1 -Build native-c666da0-...
param(
    [Parameter(Mandatory)][string]$Build,
    [string]$Tag = "after",
    [ValidateSet("", "wheel", "row", "extra", "restart", "depot", "recipes", "feed", "wall", "vault")][string]$Part = "",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path (Split-Path $repo -Parent) "crafter-verify\$Tag"
$parts = "wheel", "row", "extra", "restart", "depot", "recipes", "feed", "wall", "vault"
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
$world = "CrafterVerify$Part"
# The game keeps its options and saves in the folder it starts in.
$run = Join-Path $out "run"
New-Item -ItemType Directory -Force $run | Out-Null
Get-ChildItem $out -Filter *.png | Remove-Item
$log = Join-Path $out "log.txt"
"Mechanical Crafter verification $(Get-Date -Format s), $Build" | Set-Content $log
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

    function Restart {
        Do-Ctl quit; Start-Sleep -Seconds 3
        $reply = Ctl launch --game $game --world $world --seed 42 --wait --resources "$versions\$Version\.local\horizon-client\26.3"
        $reply = Ctl wait-ready
        if ($LASTEXITCODE -ne 0) { throw "The world did not load again, see $log" }
        Place-Window
        Do-Ctl wait 20
    }
    function Block($x, $y, $z) { (Ctl block $x $y $z).Trim() }
    function Click($x, $y, $z) { Do-Ctl look-at $x $y $z; Start-Sleep -Milliseconds 250; Do-Ctl mouse right click; Do-Ctl wait 3 }
    function Hold($item, $n) { Do-Ctl command "item replace entity @s hotbar.0 with $item $n"; Do-Ctl select 1; Do-Ctl wait 2 }
    function Crafter($x, $y, $to, $z = 0) { Do-Ctl setblock $x $y $z "create:mechanical_crafter[facing=south,pointing=$to]" }
    # A cog beside the crafters, with its motor behind it.
    function Drive($x, $y) {
        Do-Ctl setblock $x $y 0 "create:cogwheel[axis=z]"
        Do-Ctl setblock $x $y -1 "create:creative_motor[facing=south]"
        Do-Ctl wait 10
    }
    function Has($what, $test) {
        $reply = Ctl command "execute if $test"
        Note ("{0} {1}: {2}" -f $(if ($reply -match "passed") { "PASS" } else { "FAIL" }), $what, $reply.Trim())
    }
    function Holds($what, $match, $x, $y, $z) {
        $found = (Ctl container $x $y $z).Trim() -replace ",null", ""
        Note ("{0} {1}: {2}" -f $(if ($found -match $match) { "PASS" } else { "FAIL" }), $what, $found)
    }
    Do-Ctl command "gamerule minecraft:send_command_feedback true"

    if ($Part -eq "wheel") {
        $rows = " AAA ", "AAPAA", "APSPA", "AAPAA", " AAA "
        $items = @{ A = "create:andesite_alloy"; P = "minecraft:oak_planks"; S = "minecraft:stone" }
        foreach ($r in 0..4) { foreach ($x in 0..4) { if ($rows[$r][$x] -ne ' ') {
            Crafter $x (125 - $r) $(if ($x -lt 2) { "right" } elseif ($x -gt 2) { "left" } else { "down" })
        } } }
        Do-Ctl setblock 2 120 0 create:depot
        Drive -1 123
        Do-Ctl command "item replace entity @s armor.head with air"; Do-Ctl command "gamerule minecraft:send_command_feedback false"
        Stand 2.5 122 4.6; Do-Ctl look-at 2.5 123.5 0.5; Start-Sleep -Milliseconds 300; Shot "01_empty"
        foreach ($kind in "A", "P", "S") {
            Hold $items[$kind] 64
            foreach ($r in 0..4) { foreach ($x in 0..4) { if ("$($rows[$r][$x])" -ceq $kind) {
                if ($kind -eq "S") { Do-Ctl look-at 2.5 123.5 0.5; Start-Sleep -Milliseconds 250; Shot "02_almost" }
                Click ($x + 0.5) (125.5 - $r) 1.0
            } } }
        }
        Do-Ctl select 9; Do-Ctl look-at 2.5 123.5 0.5
        Do-Ctl look-at 2.5 122.6 0.5
        foreach ($n in 1..4) { Shot "03_run_$n"; Do-Ctl wait 85 }
        foreach ($n in 1..12) { Shot "04_end_$n"; Do-Ctl wait 15 }
        Stand 4.5 121 3.0; Do-Ctl look-at 2.5 120.9 0.5; Start-Sleep -Milliseconds 300; Shot "05_done"
        Do-Ctl setblock 2 120 0 minecraft:air; Do-Ctl wait 5
        Do-Ctl command "gamerule minecraft:send_command_feedback true"
        Has "two Crushing Wheels" "entity @e[type=item,nbt={Item:{id:'create:crushing_wheel',count:2}}]"
    }
    if ($Part -eq "row") {
        foreach ($x in 0..2) { Crafter $x 122 "right" }
        Do-Ctl setblock 3 122 0 minecraft:chest; Drive -1 122
        Stand 1.5 122 4.0
        Do-Ctl command "item replace entity @s armor.head with air"
        # Merging happens on the top, back or bottom, near the edge between two crafters.
        Hold "create:wrench" 1; Stand 1.5 124 2.0
        Do-Ctl look-at 0.95 123 0.5; Start-Sleep -Milliseconds 400; Shot "01_edge"
        Click 0.95 123 0.5; Click 1.95 123 0.5; Shot "02_merged"
        Do-Ctl select 9; Do-Ctl look-at 1.5 122.5 0.5; Start-Sleep -Milliseconds 300; Shot "02_merged_top"
        Stand 1.5 122 4.0; Do-Ctl look-at 1.5 122.5 0.5; Start-Sleep -Milliseconds 300; Shot "02_merged_front"
        Hold "minecraft:wheat" 5; Click 0.5 122.5 1.0; Shot "03_filled"
        Has "one click filled all three" "items entity @s hotbar.0 minecraft:wheat[count=2]"
        Do-Ctl select 9; Do-Ctl look-at 1.5 122.5 0.5
        foreach ($n in 1..10) { Do-Ctl wait 22; Shot "04_run_$n" }
        Do-Ctl wait 120; Holds "bread in the chest" "minecraft:bread" 3 122 0
        # A recipe that does not exist is thrown out again.
        Hold "minecraft:dirt" 3; Click 0.5 122.5 1.0; Do-Ctl wait 260; Shot "05_refused"
        Has "three dirt thrown out" "entity @e[type=item,nbt={Item:{id:'minecraft:dirt'}}]"
        Do-Ctl command "kill @e[type=item]"
        # Paper needs three; two and a cover in the middle make a different shape, and it starts.
        Hold "create:crafter_slot_cover" 1; Do-Ctl command "gamemode survival"; Click 1.5 122.5 1.0; Shot "06_cover"
        Has "the cover left the hand" "entity @s[nbt=!{Inventory:[{id:'create:crafter_slot_cover'}]}]"
        Do-Ctl select 5; Click 1.5 122.5 1.0; Has "and came back" "items entity @s container.* create:crafter_slot_cover"
        Do-Ctl command "gamemode creative"; Do-Ctl command "clear @s"
    }
    if ($Part -eq "depot") {
        # Create's own item displays, on open Depots.
        $x = 0
        foreach ($i in "crushing_wheel", "mechanical_press", "millstone", "deployer", "cogwheel", "water_wheel") {
            Do-Ctl setblock $x 120 0 create:depot; Hold "create:$i" 1
            Stand ($x + 0.5) 121 2.5; Click ($x + 0.5) 120.8 0.5; $x += 1
        }
        Do-Ctl command "clear @s"; Do-Ctl select 9
        Stand 1.5 121 2.4; Do-Ctl look-at 1.5 120.9 0.5; Start-Sleep -Milliseconds 300; Shot "01_left"
        Stand 4.5 121 2.4; Do-Ctl look-at 4.5 120.9 0.5; Start-Sleep -Milliseconds 300; Shot "02_right"
    }
    if ($Part -eq "extra") {
        # What a recipe leaves over comes out beside the result.
        Do-Ctl setblock 8 122 0 "create:cogwheel[axis=z]"; Do-Ctl setblock 8 122 -1 "create:creative_motor[facing=south]"
        Crafter 9 122 "right"; Do-Ctl setblock 10 122 0 minecraft:chest; Do-Ctl wait 10
        Stand 9.5 122 3.5; Hold "minecraft:honey_bottle" 1; Click 9.5 122.5 1.0; Do-Ctl wait 170
        Holds "sugar and the empty bottle" "sugar.*glass_bottle" 10 122 0
        # From a chest above, through a chute; and placed by hand.
        Do-Ctl setblock 9 123 0 create:chute; Do-Ctl setblock 9 124 0 minecraft:chest
        Do-Ctl command "item replace block 9 124 0 container.0 with minecraft:oak_log 2"; Do-Ctl wait 380
        Holds "planks from a chute" "oak_planks" 10 122 0
        Stand 14.5 120 5.0; Hold "create:mechanical_crafter" 8
        Do-Ctl look-at block 14 119 0 up; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 4
        Do-Ctl look-at block 14 120 0 up; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 4
        Stand 18.5 120 2.5; Do-Ctl look-at block 14 120 0 east; Start-Sleep -Milliseconds 300; Do-Ctl mouse right click; Do-Ctl wait 4
        Note ("placed: " + (Block 14 120 0) + (Block 14 121 0) + (Block 15 120 0))
        Hold "create:wrench" 1; Click 14.5 121.5 1.0; Note ("wrenched: " + (Block 14 121 0)); Shot "07_placed"
    }
    # The other three recipes. Blank cells have no crafter; `$ways` is where each one points.
    if ($Part -eq "recipes") {
        $x0 = 0
        $all = @(
            @{ name = "extendo_grip"; rows = " L ", " R ", "SSS", "SSS", " H "; ways = " D ", " D ", "RDL", "RDL", " D "
               key = @{ L = "create:brass_ingot"; R = "create:precision_mechanism"; S = "minecraft:stick"; H = "create:brass_hand" } },
            @{ name = "wand_of_symmetry"; rows = " G ", "GEG", " P ", " B ", " O "; ways = " D ", "RDL", " D ", " D ", " D "
               key = @{ G = "minecraft:glass"; E = "minecraft:ender_pearl"; P = "create:precision_mechanism"; B = "create:brass_ingot"; O = "minecraft:obsidian" } },
            # Drawn the other way round, which Create accepts for this one.
            @{ name = "potato_cannon"; rows = "SSSRL", "   CC"; ways = "RRRRD", "   RD"
               key = @{ L = "create:andesite_alloy"; R = "create:precision_mechanism"; S = "create:fluid_pipe"; C = "minecraft:copper_ingot" } }
        )
        $long = @{ D = "down"; R = "right"; L = "left" }
        foreach ($r in $all) {
            $h = $r.rows.Count
            for ($y = 0; $y -lt $h; $y++) { for ($x = 0; $x -lt $r.rows[$y].Length; $x++) {
                if ($r.rows[$y][$x] -ne ' ') { Crafter ($x0 + $x) (120 + $h - $y) $long["$($r.ways[$y][$x])"] }
            } }
            $end = $x0 + $r.ways[$h - 1].LastIndexOf("D")
            Do-Ctl setblock $end 120 0 minecraft:chest
            # A motor behind the last crafter's cog line: a cog under or beside a bottom crafter.
            Drive ($end + 1) 121
            foreach ($kind in $r.key.Keys) {
                Hold $r.key[$kind] 16
                for ($y = 0; $y -lt $h; $y++) { for ($x = 0; $x -lt $r.rows[$y].Length; $x++) {
                    if ("$($r.rows[$y][$x])" -ceq $kind) {
                        Stand ($x0 + $x + 0.5) (120 + $h - $y) 3.5; Click ($x0 + $x + 0.5) (120.5 + $h - $y) 1.0
                    }
                } }
            }
            Do-Ctl select 9
            Stand ($x0 + 2) 122 6.5; Do-Ctl look-at ($x0 + 2) 123 0.5; Start-Sleep -Milliseconds 300; Shot "01_$($r.name)"
            $r.end = $end; $x0 += 7
        }
        # Until the last chest has something, at most forty seconds.
        foreach ($n in 1..10) { Do-Ctl wait 80; if ((Ctl container $all[2].end 120 0) -match "item") { break } }
        foreach ($r in $all) { Holds $r.name "create:$($r.name)" $r.end 120 0 }
    }
    if ($Part -eq "vault") {
        # Through an Item Vault, hopper to hopper, and a hopper too full to take anything.
        foreach ($x in 0, 4) { Do-Ctl setblock $x 122 0 "create:item_vault[axis=z]"; Do-Ctl setblock $x 123 0 "minecraft:hopper[facing=down]" }
        Do-Ctl setblock 0 120 0 minecraft:chest; Do-Ctl setblock 0 121 0 "minecraft:hopper[facing=down]"
        Do-Ctl setblock 4 120 0 minecraft:stone; Do-Ctl setblock 4 121 0 "minecraft:hopper[facing=down]"
        foreach ($n in 0..4) { Do-Ctl command "item replace block 4 121 0 container.$n with minecraft:dirt 64" }
        Do-Ctl command "item replace block 0 123 0 container.0 with minecraft:cobblestone 7"
        Do-Ctl command "item replace block 4 123 0 container.0 with minecraft:diamond 3"
        Do-Ctl wait 200
        Holds "all seven through the vault" 'count":7,"item":"minecraft:cobblestone' 0 120 0
        Holds "and none left behind" '^(?!.*cobble)' 0 123 0
        Holds "the full hopper takes nothing" '^(?!.*diamond)' 4 121 0
        Holds "the vault took all three" '^(?!.*diamond)' 4 123 0
        Do-Ctl command "item replace block 4 121 0 container.2 with minecraft:air"; Do-Ctl wait 100
        Holds "exactly three come out again" 'count":3,"item":"minecraft:diamond' 4 121 0
        # In at one end of a joined vault, out at the other.
        Do-Ctl fill 8 122 0 9 123 5 "create:item_vault[axis=z]"; Do-Ctl wait 10
        Do-Ctl setblock 8 124 0 "minecraft:hopper[facing=down]"; Do-Ctl setblock 9 121 5 "minecraft:hopper[facing=down]"; Do-Ctl setblock 9 120 5 minecraft:chest
        Do-Ctl command "item replace block 8 124 0 container.0 with minecraft:emerald 7"; Do-Ctl wait 200
        Holds "all seven through a 2x2x6 vault" 'count":7,"item":"minecraft:emerald' 9 120 5
    }
    if ($Part -eq "feed") {
        # A funnel lying on top, a vanilla hopper, and a pulse that starts a row with a gap.
        Drive -1 122; Crafter 0 122 "right"; Do-Ctl setblock 1 122 0 minecraft:chest
        Do-Ctl setblock 0 123 0 "create:andesite_funnel[facing=up,extracting=false]"
        Do-Ctl command "summon minecraft:item 0.5 124 0.5 {Item:{id:'minecraft:oak_log',count:1}}"
        Drive 4 122; Crafter 5 122 "right"; Do-Ctl setblock 6 122 0 minecraft:chest
        Do-Ctl setblock 5 123 0 "minecraft:hopper[facing=down]"
        Do-Ctl command "item replace block 5 123 0 container.0 with minecraft:birch_log 1"
        Drive 9 122; foreach ($x in 10..12) { Crafter $x 122 "right" }; Do-Ctl setblock 13 122 0 minecraft:chest
        Stand 10.5 122 3.5; Hold "minecraft:spruce_log" 1; Click 10.5 122.5 1.0; Do-Ctl select 9
        Do-Ctl wait 200
        Holds "planks through a funnel" "oak_planks" 1 122 0
        Holds "planks through a hopper" "birch_planks" 6 122 0
        $early = (Ctl container 13 122 0)
        Note ("{0} the row with a gap waits" -f $(if ($early -notmatch "planks") { "PASS" } else { "FAIL" }))
        # Hoppers on other machines: out of a Depot above, and sideways into a Depot.
        Do-Ctl setblock 16 121 0 minecraft:chest; Do-Ctl setblock 16 122 0 "minecraft:hopper[facing=down]"; Do-Ctl setblock 16 123 0 create:depot
        Stand 16.5 124 2.5; Hold "minecraft:apple" 3; Click 16.5 123.8 0.5; Do-Ctl select 9
        Do-Ctl setblock 19 121 0 create:depot; Do-Ctl setblock 18 121 0 "minecraft:hopper[facing=east]"
        Do-Ctl command "item replace block 18 121 0 container.0 with minecraft:carrot 2"
        Do-Ctl setblock 10 121 0 minecraft:redstone_block; Do-Ctl wait 260
        Holds "three apples off a Depot" 'count":3,"item":"minecraft:apple' 16 121 0
        Holds "one carrot stays while the Depot is full" 'count":1,"item":"minecraft:carrot' 18 121 0
        Stand 11.5 122 4.5; Do-Ctl look-at 11.5 122 0.5; Start-Sleep -Milliseconds 300; Shot "01_redstone"
        Holds "planks after a redstone pulse" "spruce_planks" 13 122 0
    }
    if ($Part -eq "wall") {
        # Three by three, joined from behind: across the middle row, then up and down.
        foreach ($y in 120..122) { foreach ($x in 0..2) { Crafter $x $y "right" } }
        Drive -1 120
        Hold "create:wrench" 1
        foreach ($y in 120..122) { foreach ($x in 0, 1) { Stand ($x + 1.0) $y -3.0; Click ($x + 0.95) ($y + 0.5) 0.0 } }
        foreach ($y in 120, 121) { Stand 1.5 $y -3.0; Click 1.5 ($y + 0.95) 0.0 }
        Do-Ctl select 9
        Stand 3.5 122 4.0; Do-Ctl look-at 1.5 121.5 0.5; Start-Sleep -Milliseconds 300; Shot "01_front"
        Stand 4.0 123 -3.0; Do-Ctl look-at 1.5 121.5 0.5; Start-Sleep -Milliseconds 300; Shot "02_back"
        Stand 1.5 121 4.0; Hold "minecraft:dirt" 9; Do-Ctl command "gamemode survival"; Click 0.5 122.5 1.0
        Has "one click filled all nine" "entity @s[nbt=!{Inventory:[{id:'minecraft:dirt'}]}]"; Shot "03_filled"
    }
    if ($Part -eq "restart") {
        foreach ($x in 0..2) { Crafter $x 122 "right" }
        Do-Ctl setblock 3 122 0 minecraft:chest; Drive -1 122
        Hold "create:wrench" 1; Stand 1.5 124 2.0; Click 0.95 123 0.5
        Stand 1.5 122 4.0; Hold "minecraft:wheat" 2; Click 0.5 122.5 1.0; Do-Ctl select 9
        Shot "01_before"; Do-Ctl wait 10
        Restart
        Stand 1.5 122 4.0; Do-Ctl look-at 1.5 122.5 1.0; Start-Sleep -Milliseconds 400; Shot "02_after"
        Hold "minecraft:wheat" 1; Click 2.5 122.5 1.0; Do-Ctl wait 100; Do-Ctl select 9
        Restart
        Stand 1.5 122 4.0; Do-Ctl look-at 1.5 122.5 1.0; Start-Sleep -Milliseconds 400; Shot "03_running"
        Do-Ctl wait 300; Holds "bread after two restarts" "minecraft:bread" 3 122 0
        Hold "minecraft:wheat" 2; Click 0.5 122.5 1.0
        Has "the first two are still merged" "entity @s[nbt=!{Inventory:[{id:'minecraft:wheat'}]}]"
        Do-Ctl setblock 1 122 0 minecraft:air; Do-Ctl wait 5; Shot "04_broken"
        Has "a broken crafter throws out the wheat" "entity @e[type=item,nbt={Item:{id:'minecraft:wheat'}}]"
    }
}
catch { Note "FAILED: $_" }
finally {
    Do-Ctl quit
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force "$run\saves\$world", "$env:HORIZON_HOME\saves\$world" -ErrorAction SilentlyContinue
}
