# Players and mobs on the seats of a structure that a Mechanical Piston or a bearing moves.
#
#   ... -Build native-c666da0-0123456789ab -Part piston   # the parts can run at the same time
param(
    [string]$Build = "",
    [ValidateSet("piston", "bearing")][string]$Part = "piston",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$Suite = "riders"
$Left = @{ piston = 100; bearing = 900 }[$Part]
. "$PSScriptRoot\verify_common.ps1"

function Freeze { Ctl command "tick freeze" | Out-Null }
function Thaw { Ctl command "tick unfreeze" | Out-Null; Start-Sleep -Milliseconds 300 }
function Motor($on, $x, $y, $z, $facing) {
    Ctl setblock $x $y $z $(if ($on) { "create:creative_motor[facing=$facing]" } else { "minecraft:air" }) | Out-Null
}
function Pig { for ($i = 0; $i -lt 10; $i++) { $e = @((Ctl entities 40 pig | ConvertFrom-Json).entities)[0]; if ($e) { break }; Start-Sleep -Milliseconds 400 }; if ($e) { $p = if ($e.position) { $e.position } else { $e.pos }; @($p | ForEach-Object { [math]::Round([double]$_, 2) }) } }
function Near($a, $b, $far) { $a -and $b -and [math]::Abs($a[0] - $b[0]) -lt $far -and [math]::Abs($a[1] - $b[1]) -lt $far -and [math]::Abs($a[2] - $b[2]) -lt $far }
function At($what, $who, $want, $far = 0.35) { Check $what (Near $who $want $far) "$who, wanted $want" }
function Displays {
    Ctl command "gamerule minecraft:send_command_feedback true" | Out-Null
    $reply = Ctl command "execute if entity @e[type=minecraft:item_display]"
    Ctl command "gamerule minecraft:send_command_feedback false" | Out-Null
    if ($reply -match "count: (\d+)") { [int]$Matches[1] } elseif ($reply -match "failed") { 0 } else { "? $reply" }
}

function Test-Piston {
    Ctl setblock 6 121 2 "create:sticky_mechanical_piston[axis_along_first=false,facing=east,state=retracted]" | Out-Null
    Ctl fill 1 121 2 5 121 2 "create:piston_extension_pole[facing=east]" | Out-Null
    Stand 9.5 121 6.5; Ctl fill 7 121 2 9 121 2 minecraft:slime_block | Out-Null
    Ctl setblock 7 122 2 create:red_seat | Out-Null; Ctl setblock 9 122 2 create:blue_seat | Out-Null
    Ctl command "summon minecraft:pig 7.5 123.4 2.5 {Rotation:[0f,0f]}" | Out-Null; Start-Sleep -Milliseconds 1200
    $pig = Pig; Note "the pig sits at $pig"
    Hold minecraft:stick 0; Use 9.5 122.3 2.6; Start-Sleep -Milliseconds 500
    $me = Where-Am; At "the player sits" $me @(9.5, $me[1], 2.5); Ctl look 90 20 | Out-Null; Shot "01_seated"
    Freeze; Motor $true 6 121 3 north; Step 40; Start-Sleep -Milliseconds 500; Shot "02_moving"; Note "piston: $(State 6 121 2)"
    $far = (Pig)[0] - $pig[0]; Check "the pig is carried" ($far -gt 0.5) "by $far"
    At "the player as far" (Where-Am) @(($me[0] + $far), $me[1], $me[2]); At "the pig keeps its height" (Pig) @(($pig[0] + $far), $pig[1], $pig[2]) 0.05
    Ctl key f5 tap | Out-Null; Step 4; Shot "03_from_behind"; Ctl key f5 tap | Out-Null; Ctl key f5 tap | Out-Null
    # A saved world goes on in the middle of the move.
    Ctl save | Out-Null; Stop-Game; Start-Game; Start-Sleep -Milliseconds 2500; Freeze
    $script:floor = $null; $p = Pig; $w = Where-Am; Note "after a restart: pig $p, player $w, seats $(Displays)"
    Shot "04_after_restart"; Thaw; Start-Sleep -Milliseconds 5000; Shot "05_out"
    Check "the piston gets there" ((State 6 121 2) -match "extended") (State 6 121 2)
    At "the pig sits where its seat landed" (Pig) @(($pig[0] + 5), $pig[1], $pig[2]) 0.1
    At "the player too" (Where-Am) @(($me[0] + 5), $me[1], $me[2])
    Check "two seats" ((Displays) -eq 2) (Displays)
    Ctl hold shift 0.4 | Out-Null; Start-Sleep -Milliseconds 800
    Check "the player gets up" ((Displays) -eq 1) "$(Displays) seats, player $(Where-Am)"
    Ctl setblock 12 122 2 minecraft:air | Out-Null; Start-Sleep -Milliseconds 500
    Check "no seat without its block" ((Displays) -eq 0) (Displays)
}

function Test-Bearing {
    Stand 6.5 123 7.5; Ctl setblock 6 121 2 "create:mechanical_bearing[facing=up]" | Out-Null
    Ctl fill 3 122 2 9 122 2 minecraft:slime_block | Out-Null
    Ctl setblock 9 123 2 create:red_seat | Out-Null; Ctl setblock 3 123 2 create:blue_seat | Out-Null
    Ctl command "summon minecraft:pig 9.5 124.4 2.5 {Rotation:[0f,0f]}" | Out-Null; Start-Sleep -Milliseconds 1200
    $pig = Pig; Note "the pig sits at $pig"
    Stand 6.5 123 7.5; Hold minecraft:stick 0; Aim 6.5 123 2.5; Shot "01_ready"
    Freeze; Motor $true 6 120 2 up; Step 3
    # On until the empty seat comes by, then a click on it.
    for ($i = 0; $i -lt 40; $i++) {
        $p = Pig; if (($p[2] - 2.5) -lt -2.6) { break }; Step 4
    }
    $p = Pig; Note "the pig turned to $p after $i"
    Check "it stays on its circle" ([math]::Abs([math]::Sqrt([math]::Pow($p[0] - 6.5, 2) + [math]::Pow($p[2] - 2.5, 2)) - 3) -lt 0.1) "$p"
    Shot "02_turned"; $seat = @((13 - $p[0]), 123.3, (5 - $p[2]))
    Aim $seat[0] $seat[1] $seat[2]; Ctl mouse right click | Out-Null; Start-Sleep -Milliseconds 300; Step 2
    $w = Where-Am; Check "a click sits down on the moving seat" ([math]::Abs([math]::Sqrt([math]::Pow($w[0] - 6.5, 2) + [math]::Pow($w[2] - 2.5, 2)) - 3) -lt 0.2) "$w for a seat at $seat"
    Ctl look 180 15 | Out-Null; Shot "03_sitting"; Step 20; Shot "04_carried"
    Note "player $(Where-Am), looks $((Player | ConvertTo-Json -Compress -Depth 3) -replace '^.*?(yaw[^,]*),.*$', '$1')"
    # A block in the pig's way takes it off, the structure goes on.
    $p = Pig; $a = [math]::Atan2($p[2] - 2.5, $p[0] - 6.5); $before = $p
    Step 1; $q = Pig; $b = [math]::Atan2($q[2] - 2.5, $q[0] - 6.5); $sign = [math]::Sign([math]::Sin($b - $a))
    $c = $b + $sign * 0.7; $x = [math]::Floor(6.5 + 3 * [math]::Cos($c)); $z = [math]::Floor(2.5 + 3 * [math]::Sin($c))
    Ctl setblock $x 123 $z minecraft:stone | Out-Null; Step 30; Shot "05_block_in_the_way"
    At "the pig stands on the block that was in its way" (Pig) @(($x + 0.5), 124, ($z + 0.5)) 0.9
    $w = Where-Am; Check "the player still rides" ([math]::Abs([math]::Sqrt([math]::Pow($w[0] - 6.5, 2) + [math]::Pow($w[2] - 2.5, 2)) - 3) -lt 0.2) "$w"
    Ctl setblock $x 123 $z minecraft:air | Out-Null
    Motor $false 6 120 2; Thaw; Start-Sleep -Milliseconds 1500; Shot "06_landed"
    $w = Where-Am; $s = State ([math]::Floor($w[0])) 123 ([math]::Floor($w[2]))
    Check "the player sits on the landed seat" ($s -match "blue_seat" -and (Displays) -eq 1) "$s, $(Displays) seats, player $w"
}

Run-Tests { if ($Part -eq "bearing") { Test-Bearing } else { Test-Piston } }
