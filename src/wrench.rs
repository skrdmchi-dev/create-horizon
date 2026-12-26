//! The Wrench on every block without rules of its own: `WrenchItem.useOn` and `IWrenchable`.
use mod_api::{BlockShapeKind, BlockUpdateFlags, Host, LevelRef, ServerHost, SoundSource};

use crate::belt_hooks::block_string;
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::gearshifts::prop;
use crate::tunnels::add;
use crate::world_kinetics::axis_from_str;
use crate::{replace_prop_in_state_str as with, state};

type Pos = [i32; 3];

pub const WRENCH: &str = "create:wrench";

/// Blocks with `IWrenchable` that turn as it says, or as noted in `turned`.
const TURNING: &[&str] = &[
    "shaft", "cogwheel", "large_cogwheel", "gearbox", "clutch", "gearshift", "creative_motor", "water_wheel", "turntable",
    "hand_crank", "cuckoo_clock", "mysterious_cuckoo_clock", "millstone", "crushing_wheel", "mechanical_press",
    "mechanical_mixer", "blaze_burner", "lit_blaze_burner", "depot", "weighted_ejector", "smart_chute", "speedometer",
    "stressometer", "smart_fluid_pipe", "fluid_valve", "copper_valve_handle", "hose_pulley", "item_drain", "spout",
    "steam_engine", "powered_shaft", "gantry_carriage", "gantry_shaft", "rope_pulley", "elevator_pulley", "linear_chassis",
    "secondary_linear_chassis", "radial_chassis", "contraption_controls", "mechanical_drill", "flywheel",
    "rotation_speed_controller", "mechanical_arm", "track_station", "track_observer", "controls", "item_hatch",
    "package_frogport", "stock_link", "stock_ticker", "redstone_requester", "andesite_table_cloth", "brass_table_cloth",
    "copper_table_cloth", "display_board", "nixie_tube", "placard", "pulse_repeater", "pulse_extender", "pulse_timer",
    "powered_latch", "powered_toggle_latch", "copper_backtank", "netherite_backtank", "clipboard", "andesite_ladder",
    "brass_ladder", "copper_ladder", "andesite_scaffolding", "brass_scaffolding", "copper_scaffolding", "train_trapdoor",
    "framed_glass_trapdoor", "andesite_encased_shaft", "brass_encased_shaft", "andesite_encased_cogwheel",
    "brass_encased_cogwheel", "andesite_encased_large_cogwheel", "brass_encased_large_cogwheel", "encased_chain_drive",
    "adjustable_chain_gearshift", "encased_fan", "basin", "chute", "portable_fluid_interface", "piston_extension_pole",
    "sticker", "portable_storage_interface", "creative_crate", "packager", "repackager", "display_link", "desk_bell",
    "copycat_bars", "mechanical_pump", "steam_whistle", "mechanical_piston", "sticky_mechanical_piston",
    "windmill_bearing", "mechanical_bearing", "clockwork_bearing", "mechanical_saw", "deployer", "redstone_contact",
    "elevator_contact", "mechanical_crafter", "sequenced_gearshift", "content_observer", "stockpile_switch", "item_vault",
    "rose_quartz_lamp", "redstone_link", "sail_frame", "andesite_door", "brass_door", "copper_door", "train_door",
    "framed_glass_door",
];

/// Blocks with `IWrenchable` that only Shift does something to.
const STILL: &[&str] = &[
    "large_water_wheel", "chain_conveyor", "nozzle", "mechanical_harvester", "mechanical_plough", "mechanical_roller", "andesite_casing",
    "brass_casing", "copper_casing", "shadow_steel_casing", "refined_radiance_casing", "railway_casing", "metal_girder",
    "track",
];

/// `WrenchableDirectionalBlock`: one step, and never past an axis.
const ONE_STEP: &[&str] = &[
    "portable_fluid_interface", "piston_extension_pole", "sticker", "portable_storage_interface", "creative_crate",
    "packager", "repackager", "display_link", "desk_bell", "copycat_bars", "redstone_contact", "elevator_contact",
    "sail_frame",
];

const DYES: [&str; 16] = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue",
    "brown", "green", "red", "black",
];

/// What was dyed, and whether it was.
fn undyed(name: &str) -> Option<&str> {
    DYES.iter().find_map(|d| name.strip_prefix(d)?.strip_prefix('_'))
}

fn name_of(state: &str) -> Option<&str> {
    state.split('[').next()?.strip_prefix("create:")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// Into the player's hands.
    PickUp,
    /// The casing comes off a shaft or cogwheel.
    Uncase,
    Turn,
    Nothing,
}

/// `pickup`: whether the block is in `create:wrench_pickup`.
pub fn classify(state: &str, held: Option<&str>, sneaking: bool, pickup: impl FnOnce() -> bool) -> Option<Click> {
    if held != Some(WRENCH) {
        return None;
    }
    let name = name_of(state).unwrap_or_default();
    let dyed = undyed(name).is_some_and(|n| matches!(n, "valve_handle" | "sail" | "postbox" | "table_cloth" | "nixie_tube"));
    let turning = dyed || TURNING.contains(&name);
    if !turning && !STILL.contains(&name) {
        return (sneaking && (crate::sliding_doors::is(crate::observers::id_of(state)) || pickup())).then_some(Click::PickUp);
    }
    Some(match (sneaking, turning) {
        (true, _) if name.contains("_encased_") => Click::Uncase,
        (true, _) => Click::PickUp,
        // `MechanicalPistonBlock.onWrenched`
        _ if name.ends_with("mechanical_piston") && prop(state, "state") != Some("retracted") => Click::Nothing,
        (_, true) => Click::Turn,
        _ => Click::Nothing,
    })
}

pub fn in_pickup_tag(host: &dyn Host, state: &str) -> bool {
    let key = state.split('[').next().and_then(|id| host.block_key(id));
    key.and_then(|k| host.block_in_tag(k, "create:wrench_pickup")).unwrap_or(false)
}

fn dir(name: &str) -> Option<Dir> {
    Dir::ALL.into_iter().find(|d| d.name() == name)
}

/// `VoxelShaper.axisAsFace(axis).getClockWise(about).getAxis()`
fn axis_after(axis: Axis, about: Axis) -> Axis {
    let end = match axis {
        Axis::X => Dir::East,
        Axis::Y => Dir::Up,
        Axis::Z => Dir::South,
    };
    end.clockwise(about).axis()
}

fn cycled(state: &str, key: &str) -> String {
    match prop(state, key) {
        Some("true") => with(state, key, "false"),
        Some(_) => with(state, key, "true"),
        None => state.to_owned(),
    }
}

/// `getRotatedBlockState`. `exists` tells whether there is such a block state, which is how a
/// horizontal `facing` or `axis` is told from a full one.
pub fn turned(state: &str, face: Dir, exists: &dyn Fn(&str) -> bool) -> String {
    let name = name_of(state).unwrap_or_default();
    let about = face.axis();
    let (axis, facing) = (prop(state, "axis"), prop(state, "facing").and_then(dir));
    if name.contains("_encased_") && name.ends_with("cogwheel") {
        return turned_cogwheel(state, about);
    }
    if name == "rose_quartz_lamp" {
        return cycled(state, "powering");
    }
    if matches!(name, "content_observer" | "stockpile_switch") && about != Axis::Y {
        return turned_target(state, face).unwrap_or_else(|| state.to_owned());
    }
    if let Some(axis) = axis.map(axis_from_str) {
        // `HORIZONTAL_AXIS` has no Y, and only the top and bottom turn it.
        if about != Axis::Y && !exists(&with(state, "axis", "y")) {
            return state.to_owned();
        }
        return with(state, "axis", axis_after(axis, about).name());
    }
    let Some(facing) = facing else { return state.to_owned() };
    if !exists(&with(state, "facing", "up")) {
        // `HORIZONTAL_FACING`
        let new = if about == Axis::Y { facing.clockwise(Axis::Y) } else { facing };
        return with(state, "facing", new.name());
    }
    if facing.axis() == about {
        let new = cycled(state, "axis_along_first");
        // `SawBlock.getRotatedBlockState`
        let flips = name == "mechanical_saw" && about == Axis::Y && prop(state, "axis_along_first") == Some("false");
        return if flips { cycled(&new, "flipped") } else { new };
    }
    // A quarter turn about another axis never ends on it.
    let new = with(state, "facing", facing.clockwise(about).name());
    if ONE_STEP.contains(&name) || about != Axis::Y {
        return new;
    }
    cycled(&new, "axis_along_first")
}

/// `EncasedCogwheelBlock.swapShaftsForRotation`: its open ends turn along.
fn turned_cogwheel(state: &str, about: Axis) -> String {
    let axis = prop(state, "axis").map_or(Axis::Y, axis_from_str);
    if axis == about {
        return state.to_owned();
    }
    let new = axis_after(axis, about);
    let state_after = with(state, "axis", new.name());
    // Clockwise, these go from the positive end to the negative one.
    let swap = matches!((about, axis), (Axis::X, Axis::Y) | (Axis::Y, Axis::Z) | (Axis::Z, Axis::X));
    let (top, bottom) = (prop(state, "top_shaft").unwrap_or("false"), prop(state, "bottom_shaft").unwrap_or("false"));
    if swap { with(&with(&state_after, "top_shaft", bottom), "bottom_shaft", top) } else { state_after }
}

/// `DirectedDirectionalBlock.getRotatedBlockState` for a click on a side.
fn turned_target(state: &str, face: Dir) -> Option<String> {
    let looks = match prop(state, "target")? {
        "ceiling" => Dir::Up,
        "floor" => Dir::Down,
        _ => dir(prop(state, "facing")?)?,
    };
    let mut new = looks.clockwise(face.axis());
    if face.vector().iter().sum::<i32>() < 0 {
        new = new.opposite();
    }
    Some(match new {
        Dir::Up => with(state, "target", "ceiling"),
        Dir::Down => with(state, "target", "floor"),
        side => with(&with(state, "target", "wall"), "facing", side.name()),
    })
}

/// Whether the turned block may stay: `canSurvive`.
fn survives(host: &dyn Host, level: LevelRef, pos: Pos, new: &str) -> bool {
    let name = name_of(new).unwrap_or_default();
    let facing = prop(new, "facing").and_then(dir);
    match name {
        "cogwheel" | "large_cogwheel" => {
            let axis = prop(new, "axis").map_or(Axis::Y, axis_from_str);
            state().lock().is_ok_and(|st| crate::cog_survives(pos, axis, name == "large_cogwheel", &st.kinetics))
        }
        _ if name == "hand_crank" || name.ends_with("valve_handle") => facing.is_none_or(|f| {
            let at = add(pos, f.opposite().vector());
            level
                .block_state(host, at)
                .and_then(|b| level.block_shape(host, b, at, BlockShapeKind::Collision))
                .is_some_and(|boxes| !boxes.is_empty())
        }),
        "steam_engine" if prop(new, "face") == Some("wall") => facing.is_none_or(|f| {
            block_string(host, level, add(pos, f.opposite().vector())).is_some_and(|s| crate::tanks::kind(&s).is_some())
        }),
        _ => host.block_state_id(new).is_some_and(|s| level.can_survive(host, pos, s) != Ok(false)),
    }
}

/// Whether the click did something.
pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, old: &str, player: u128, face: Dir, click: Click) -> bool {
    let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
    if host.player(player).and_then(|p| p.may_build(host)) == Some(false) {
        return false;
    }
    if let Ok(mut st) = state().lock() {
        crate::adopt_block(&*host, level, &mut st, pos);
    }
    match click {
        Click::Nothing => false,
        Click::PickUp => {
            crate::tracks::wrenched(host, level, pos, player);
            crate::funnel_hooks::dismantle(host, level, pos, player);
            true
        }
        Click::Uncase => {
            let name = name_of(old).unwrap_or_default();
            let inside = match name {
                n if n.ends_with("large_cogwheel") => "large_cogwheel",
                n if n.ends_with("cogwheel") => "cogwheel",
                _ => "shaft",
            };
            let new = format!("create:{inside}[axis={},waterlogged=false]", prop(old, "axis").unwrap_or("y"));
            let (Some(was), Some(new)) = (host.block_state_id(old), host.block_state_id(&new)) else { return false };
            let _ = level.block_break_effect(host, pos, was);
            level.set_block(host, pos, new, flags).unwrap_or(false)
        }
        Click::Turn => {
            let name = name_of(old).unwrap_or_default();
            let axis = prop(old, "axis").map(axis_from_str);
            let opens = name.contains("_encased_") && name.ends_with("cogwheel") && axis == Some(face.axis());
            let new = if opens {
                let positive = face.vector().iter().sum::<i32>() > 0;
                cycled(old, if positive { "top_shaft" } else { "bottom_shaft" })
            } else {
                turned(old, face, &|s| host.block_state_id(s).is_some())
            };
            if !opens && !survives(&*host, level, pos, &new) {
                return false;
            }
            let Some(mut state) = host.block_state_id(&new) else { return false };
            if !opens && name != "encased_fan" {
                state = level.update_from_neighbour_shapes_typed(host, pos, state).unwrap_or(state);
            }
            if level.block_state(host, pos) != Some(state) {
                let _ = level.set_block(host, pos, state, flags);
                sound(host, level, pos);
            }
            true
        }
    }
}

/// `WrenchItem.wrenchInstaKillsMinecarts`
pub fn hit(host: &mut dyn ServerHost, id: i32, kind: &str, at: [f64; 3]) {
    if !kind.ends_with("minecart") {
        return;
    }
    let Some(player) = host.players().acting_player() else { return };
    if player.is_creative(host) == Some(true) {
        return;
    }
    let (Some(level), Some(slot)) = (player.level(host), player.selected_slot(host)) else { return };
    let held = player.inventory_slots(host).unwrap_or_default().into_iter().find(|(s, _)| *s as usize == slot);
    if held.and_then(|(_, stack)| crate::resolve_item_id(host, stack.item())).as_deref() != Some(WRENCH) {
        return;
    }
    let near = level.entities_in(host, at.map(|v| v - 1.0), at.map(|v| v + 1.0)).unwrap_or_default();
    if let Some(cart) = near.into_iter().find(|e| i64::from(e.id()) == i64::from(id)) {
        let by = Some(player.entity());
        let _ = cart.hurt(host, "minecraft:player_attack", 100.0, by, by);
    }
}

/// `WRENCH_ROTATE`
fn sound(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) {
    let pitch = crate::state().lock().map_or(1.0, |mut st| crate::fan_hooks::unit(&mut st.belt_random)) + 0.5;
    let at = pos.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, "minecraft:block.wooden_trapdoor.close", at, SoundSource::Blocks, 0.25, 1.25 * pitch);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(_: &str) -> bool {
        true
    }
    fn flat(s: &str) -> bool {
        !s.contains("facing=up") && !s.contains("axis=y")
    }

    #[test]
    fn shafts_turn_about_the_clicked_side() {
        assert_eq!(turned("create:shaft[axis=x]", Dir::Up, &full), "create:shaft[axis=z]");
        assert_eq!(turned("create:shaft[axis=x]", Dir::North, &full), "create:shaft[axis=y]");
        assert_eq!(turned("create:shaft[axis=x]", Dir::East, &full), "create:shaft[axis=x]");
    }

    #[test]
    fn level_machines_only_turn_from_above_and_below() {
        let press = "create:mechanical_press[facing=north]";
        assert_eq!(turned(press, Dir::Up, &flat), "create:mechanical_press[facing=east]");
        assert_eq!(turned(press, Dir::East, &flat), press);
        let controller = "create:rotation_speed_controller[axis=x]";
        assert_eq!(turned(controller, Dir::Down, &flat), "create:rotation_speed_controller[axis=z]");
        assert_eq!(turned(controller, Dir::North, &flat), controller);
    }

    #[test]
    fn a_gauge_or_drill_goes_round_and_turns_its_shaft() {
        assert_eq!(turned("create:mechanical_drill[facing=up]", Dir::North, &full), "create:mechanical_drill[facing=east]");
        let gauge = "create:speedometer[axis_along_first=true,facing=up]";
        assert_eq!(turned(gauge, Dir::Up, &full), "create:speedometer[axis_along_first=false,facing=up]");
        let gauge = "create:speedometer[axis_along_first=true,facing=north]";
        assert_eq!(turned(gauge, Dir::Up, &full), "create:speedometer[axis_along_first=false,facing=east]");
    }

    #[test]
    fn an_open_end_of_an_encased_cogwheel_goes_with_it() {
        // Its end towards the way of a vector goes where a quarter turn takes that vector.
        for about in [Axis::X, Axis::Y, Axis::Z] {
            for axis in [Axis::X, Axis::Y, Axis::Z].into_iter().filter(|&a| a != about) {
                let old = format!("create:brass_encased_cogwheel[axis={},bottom_shaft=false,top_shaft=true]", axis.name());
                let new = turned_cogwheel(&old, about);
                let end = Dir::ALL.into_iter().find(|d| d.axis() == axis && d.vector().iter().sum::<i32>() > 0).unwrap();
                let to = end.clockwise(about);
                assert_eq!(prop(&new, "axis"), Some(to.axis().name()));
                let positive = to.vector().iter().sum::<i32>() > 0;
                assert_eq!(prop(&new, "top_shaft") == Some("true"), positive, "{axis:?} about {about:?}");
            }
        }
    }

    #[test]
    fn a_saw_facing_up_flips_and_a_piston_that_is_out_stays() {
        let saw = "create:mechanical_saw[axis_along_first=false,facing=up,flipped=false]";
        assert_eq!(turned(saw, Dir::Up, &full), "create:mechanical_saw[axis_along_first=true,facing=up,flipped=true]");
        let piston = |s: &str| classify(&format!("create:mechanical_piston[state={s}]"), Some(WRENCH), false, || false);
        assert_eq!(piston("extended"), Some(Click::Nothing));
        assert_eq!(piston("retracted"), Some(Click::Turn));
    }

    #[test]
    fn shift_picks_up_and_only_its_blocks() {
        let click = |s, sneaking| classify(s, Some(WRENCH), sneaking, || s == "minecraft:hopper");
        assert_eq!(click("create:gearbox[axis=y]", true), Some(Click::PickUp));
        assert_eq!(click("create:gearbox[axis=y]", false), Some(Click::Turn));
        assert_eq!(click("create:andesite_encased_shaft[axis=y]", true), Some(Click::Uncase));
        assert_eq!(click("create:andesite_casing", false), Some(Click::Nothing));
        assert_eq!(click("create:andesite_casing", true), Some(Click::PickUp));
        assert_eq!(click("create:light_blue_nixie_tube[facing=north]", false), Some(Click::Turn));
        assert_eq!(click("create:red_toolbox[facing=north]", true), None);
        assert_eq!(click("minecraft:hopper", true), Some(Click::PickUp));
        assert_eq!(click("minecraft:hopper", false), None);
        assert_eq!(click("minecraft:stone", true), None);
        assert_eq!(classify("create:gearbox", None, true, || true), None);
    }
}
