# Sliding doors placed beside a signal (signal), and hit by wind charges (wind).
#
#   ... -Build native-c666da0-0123456789ab -Part signal   # the parts can run at the same time
param(
    [string]$Build = "",
    [ValidateSet("signal", "wind")][string]$Part = "signal",
    [string]$Launcher = "$env:USERPROFILE\Downloads\horizon-launcher.exe",
    [string]$Version = "nightly-2026-12-20-c666da0"
)
$Suite = "doors"
$Left = @{ signal = 100; wind = 900 }[$Part]
. "$PSScriptRoot\verify_common.ps1"

function Is($what, $x, $z, $match) { $s = State $x 120 $z; Check $what ($s -match $match) $s }
function Burst($kind, $x) {
    Ctl command "summon minecraft:$kind $($x + 0.5) 121.5 3.2 {Motion:[0.0d,-1.0d,0.0d]}" | Out-Null
    Start-Sleep -Milliseconds 1200
}

function Test-Signal {
    # Looking north at the ground in front of a redstone block: the door is put against its signal.
    Ctl setblock 4 120 1 minecraft:redstone_block | Out-Null
    Stand 4.5 121 6.5; Hold create:brass_door 8; Ctl command "tick freeze" | Out-Null
    Click 4 119 2 up; Shot "01_placed"
    Is "it is put there shut" 4 2 "open=false"
    foreach ($i in 1..3) { Step 2; Shot "02_slides_$i" }
    Is "it opens by itself" 4 2 "open=true.*powered=true"
    Ctl command "tick unfreeze" | Out-Null; Start-Sleep -Milliseconds 900; Shot "03_open"
    Ctl setblock 4 120 1 minecraft:air | Out-Null; Start-Sleep -Milliseconds 900
    Is "it shuts without the signal" 4 2 "open=false.*powered=false.*visible=true"
    # A pair of which only the second has a signal.
    Ctl setblock 5 120 1 minecraft:redstone_block | Out-Null
    Click 5 119 2 up; Start-Sleep -Milliseconds 900; Shot "04_pair"
    Is "the second door has its hinge on the other side" 5 2 "hinge=right.*open=true.*powered=true"
    Is "the first opens with it" 4 2 "hinge=left.*open=true"
    # Without a signal the game places it as ever.
    Stand 10.5 121 6.5; Click 10 119 2 up; Start-Sleep -Milliseconds 600
    Is "no signal: it stays shut" 10 2 "open=false.*powered=false.*visible=true"
}

function Test-Wind {
    Stand 10.5 121 6.5; Hold create:brass_door 8
    Click 10 119 2 up; Start-Sleep -Milliseconds 500
    foreach ($h in "lower", "upper") { Ctl setblock 14 $(if ($h -eq "lower") { 120 } else { 121 }) 2 "minecraft:oak_door[facing=north,half=$h]" | Out-Null }
    Hold minecraft:stick 0; Burst wind_charge 14
    Is "the game's own door opens" 14 2 "open=true"
    Burst wind_charge 10; Shot "01_wind"
    Is "a wind charge opens it" 10 2 "open=true"
    Burst wind_charge 10
    Is "another shuts it" 10 2 "open=false"
    Ctl command "gamerule minecraft:mob_griefing false" | Out-Null; Burst breeze_wind_charge 10
    Is "a Breeze's without mob griefing leaves it" 10 2 "open=false"
    Ctl command "gamerule minecraft:mob_griefing true" | Out-Null; Burst breeze_wind_charge 10
    Is "a Breeze's opens it" 10 2 "open=true"
    Burst wind_charge 10
    Ctl setblock 10 119 2 minecraft:redstone_block | Out-Null; Start-Sleep -Milliseconds 900
    Burst wind_charge 10; Shot "02_powered"
    Is "none shuts it while it has a signal" 10 2 "open=true.*powered=true"
}

Run-Tests { if ($Part -eq "wind") { Test-Wind } else { Test-Signal } }
