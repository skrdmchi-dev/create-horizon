//! `StructureTransform.apply` for block states: how a block looks after the structure it belongs
//! to was turned. Create's own blocks have their `TransformableBlock.transform` here.
use mod_api::{BlockStates, Host, StructureRotation};

use crate::contraptions::{facing_of, id_of, is_face_attached, prop};
use crate::engine::contraption::{QuarterTurn, Rotation};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::replace_prop_in_state_str as with;
use crate::world_kinetics::{axis_from_str, directional_axis};

fn end_of(axis: Axis) -> Dir {
    match axis {
        Axis::X => Dir::East,
        Axis::Y => Dir::Up,
        Axis::Z => Dir::South,
    }
}

fn positive(dir: Dir) -> bool {
    dir.vector().iter().sum::<i32>() > 0
}

fn axis_of(text: &str) -> Option<Axis> {
    prop(text, "axis").map(axis_from_str)
}

fn quarter(axis: Axis, steps: u8) -> QuarterTurn {
    Rotation::new([0; 3], axis, f32::from(steps) * 90.0).map_or(QuarterTurn::IDENTITY, Rotation::snapped)
}

pub fn turned(blocks: &BlockStates<'_>, host: &dyn Host, pos: Pos, text: &str, turn: QuarterTurn) -> String {
    let (axis, steps) = turn.parts();
    if steps == 0 {
        return text.to_owned();
    }
    if id_of(text).starts_with("create:") {
        return turned_create(text, turn);
    }
    let name = id_of(text).rsplit(':').next().unwrap_or("");
    let level = |rotation| {
        let state = blocks.rotated(host.block_state_id(text)?, pos, rotation)?;
        host.block_state_string(state)
    };
    if axis == Axis::Y {
        // `Rotation.COUNTERCLOCKWISE_90` is a quarter in the direction the angle grows.
        let rotation = match steps {
            1 => StructureRotation::Counterclockwise90,
            2 => StructureRotation::Clockwise180,
            _ => StructureRotation::Clockwise90,
        };
        let text = level(rotation).unwrap_or_else(|| text.to_owned());
        return if name == "bell" { text.replace("double_wall", "single_wall") } else { text };
    }
    if let Some(text) = turned_upright(text, turn) {
        return text;
    }
    if steps != 2 || facing_of(text).is_some_and(|f| f.axis() == axis) {
        return text.to_owned();
    }
    let text = level(StructureRotation::Clockwise180).unwrap_or_else(|| text.to_owned());
    if name.ends_with("_slab") { flip(&text, "type", "bottom", "top") } else { text }
}

fn flip(text: &str, key: &str, a: &str, b: &str) -> String {
    match prop(text, key) {
        Some(v) if v == a => with(text, key, b),
        Some(v) if v == b => with(text, key, a),
        _ => text.to_owned(),
    }
}

/// `BlockState.cycle` of a property that is true or false.
fn cycle(text: &str, key: &str) -> String {
    flip(text, key, "false", "true")
}

pub fn turned_create(text: &str, turn: QuarterTurn) -> String {
    let (axis, steps) = turn.parts();
    let name = id_of(text).trim_start_matches("create:");
    let level = axis == Axis::Y;
    let odd = steps % 2 == 1;
    if name.contains("_encased_") && name.ends_with("cogwheel") {
        return turned_cogwheel(text, turn);
    }
    if matches!(name, "encased_chain_drive" | "adjustable_chain_gearshift") {
        return turned_chain(text, turn).unwrap_or_else(|| text.to_owned());
    }
    if name == "belt" && !level {
        return turned_belt(text, turn).unwrap_or_else(|| text.to_owned());
    }
    if name.ends_with("_chassis") {
        return turned_chassis(text, turn).unwrap_or_else(|| text.to_owned());
    }
    if level {
        return turned_level(name, text, turn);
    }
    if prop(text, "axis_along_first").is_some()
        && let Some(facing) = facing_of(text)
    {
        // `DirectionalAxisKineticBlock`
        let facing = turn.facing(facing);
        let text = if odd && axis == facing.axis() { cycle(text, "axis_along_first") } else { text.to_owned() };
        return with(&text, "facing", facing.name());
    }
    if name == "sequenced_gearshift" {
        if odd {
            if axis_of(text) != Some(axis) {
                return cycle(text, "vertical");
            }
            if prop(text, "vertical") == Some("true") {
                return flip(&cycle(text, "vertical"), "axis", "x", "z");
            }
        }
        return text.to_owned();
    }
    if prop(text, "target").is_some() && prop(text, "facing").is_some() {
        return turned_directed(text, turn).unwrap_or_else(|| text.to_owned());
    }
    if prop(text, "up").is_some() && prop(text, "north").is_some() {
        return turned_sides(text, turn);
    }
    if is_face_attached(name) || name.ends_with("_stairs") {
        return turned_upright(text, turn).unwrap_or_else(|| text.to_owned());
    }
    let level_axis = matches!(name, "item_vault" | "rotation_speed_controller") || name.ends_with("_tunnel");
    if prop(text, "facing").is_some() && six_ways(name) {
        return with(text, "facing", turn.facing(facing_of(text).unwrap_or(Dir::Up)).name());
    }
    if !level_axis && let Some(along) = axis_of(text) {
        return with(text, "axis", turn.axis(along).name());
    }
    if steps != 2 || facing_of(text).is_some_and(|f| f.axis() == axis) {
        return text.to_owned();
    }
    let half = turned_level(name, text, quarter(Axis::Y, 2));
    if name.ends_with("_slab") { flip(&half, "type", "bottom", "top") } else { half }
}

/// `BlockState.rotate` of Create's blocks.
fn turned_level(name: &str, text: &str, turn: QuarterTurn) -> String {
    let steps = turn.parts().1;
    let odd = steps % 2 == 1;
    let mut out = text.to_owned();
    if let Some(facing) = facing_of(text) {
        out = with(&out, "facing", turn.facing(facing).name());
        if name == "belt"
            && prop(text, "slope") == Some("vertical")
            && positive(facing) != positive(turn.facing(facing))
        {
            out = flip(&out, "part", "start", "end");
        }
    }
    if let Some(axis) = axis_of(text) {
        out = with(&out, "axis", turn.axis(axis).name());
    }
    if odd && prop(text, "axis_along_first").is_some() {
        out = cycle(&out, "axis_along_first");
    }
    if name == "mechanical_saw" && facing_of(text).is_some_and(|f| f.axis() == Axis::Y) {
        let along = prop(text, "axis_along_first") == Some("true");
        // `steps` 3 is `CLOCKWISE_90`.
        if steps == 2 || odd && (steps == 3) != along {
            out = cycle(&out, "flipped");
        }
    }
    if name.ends_with("fluid_tank") {
        const WINDOWS: [&str; 4] = ["window_ne", "window_se", "window_sw", "window_nw"];
        if let Some(i) = prop(text, "shape").and_then(|s| WINDOWS.iter().position(|w| *w == s)) {
            out = with(&out, "shape", WINDOWS[(i + 4 - usize::from(steps)) % 4]);
        }
    }
    if name.starts_with("metal_girder") && odd {
        // As written in `GirderBlock.rotate`.
        if let Some(z) = prop(text, "z") {
            out = with(&out, "x", z);
        }
    } else if prop(text, "north").is_some() {
        out = turned_sides(&out, turn);
    }
    out
}

/// A property for every side: pipes, panes, fences.
fn turned_sides(text: &str, turn: QuarterTurn) -> String {
    let sides = Dir::ALL.into_iter().filter_map(|side| Some((turn.facing(side).name(), prop(text, side.name())?)));
    sides.fold(text.to_owned(), |out, (side, value)| with(&out, side, value))
}

/// `AbstractChassisBlock.transform`
fn turned_chassis(text: &str, turn: QuarterTurn) -> Option<String> {
    let radial = id_of(text).ends_with("radial_chassis");
    let sticky = |axis: Axis, face: Dir| -> Option<&'static str> {
        if !radial {
            return (face.axis() == axis).then_some(if positive(face) { "sticky_top" } else { "sticky_bottom" });
        }
        const NAMES: [&str; 4] = ["sticky_north", "sticky_south", "sticky_east", "sticky_west"];
        let order = match axis {
            Axis::X => [Dir::Up, Dir::Down, Dir::South, Dir::North],
            Axis::Y => [Dir::North, Dir::South, Dir::East, Dir::West],
            Axis::Z => [Dir::Up, Dir::Down, Dir::East, Dir::West],
        };
        order.iter().position(|d| *d == face).map(|i| NAMES[i])
    };
    let axis = axis_of(text)?;
    let to = turn.axis(axis);
    let mut out = with(text, "axis", to.name());
    for face in Dir::ALL {
        if let (Some(from), Some(key)) = (sticky(axis, face), sticky(to, turn.facing(face))) {
            out = with(&out, key, prop(text, from).unwrap_or("false"));
        }
    }
    Some(out)
}

/// `DirectedDirectionalBlock.transform`
fn turned_directed(text: &str, turn: QuarterTurn) -> Option<String> {
    let target = match prop(text, "target")? {
        "ceiling" => Dir::Up,
        "floor" => Dir::Down,
        _ => facing_of(text)?,
    };
    Some(match turn.facing(target) {
        Dir::Up => with(text, "target", "ceiling"),
        Dir::Down => with(text, "target", "floor"),
        side => with(&with(text, "target", "wall"), "facing", side.name()),
    })
}

/// `ChainDriveBlock.rotate`
fn turned_chain(text: &str, turn: QuarterTurn) -> Option<String> {
    let axis = axis_of(text)?;
    let first = prop(text, "axis_along_first").or_else(|| prop(text, "connected_along_first"))? == "true";
    let key = if prop(text, "axis_along_first").is_some() { "axis_along_first" } else { "connected_along_first" };
    // `getConnectionAxis`
    let along = match (first, axis) {
        (true, Axis::X) => Axis::Y,
        (true, _) => Axis::X,
        (false, Axis::Z) => Axis::Y,
        (false, _) => Axis::Z,
    };
    let to = turn.facing(end_of(along));
    let axis = turn.axis(axis);
    let first = axis == Axis::X && to.axis() == Axis::Y || axis != Axis::X && to.axis() == Axis::X;
    let out = with(&with(text, "axis", axis.name()), key, if first { "true" } else { "false" });
    Some(if positive(to) { out } else { flip(&out, "part", "start", "end") })
}

/// `BeltBlock.transformInner`
fn turned_belt(text: &str, turn: QuarterTurn) -> Option<String> {
    let (axis, steps) = turn.parts();
    let mut facing = facing_of(text)?;
    let mut slope = prop(text, "slope")?.to_owned();
    let diagonal = matches!(slope.as_str(), "upward" | "downward");
    let other = |slope: &str| if slope == "upward" { "downward" } else { "upward" }.to_owned();
    let left = |d: Dir| d.clockwise(Axis::Y).opposite();
    if diagonal && facing.axis() == axis {
        if steps == 2 {
            slope = other(&slope);
        }
    } else {
        for _ in 0..(4 - steps) % 4 {
            if diagonal {
                if positive(facing) ^ (slope == "downward") ^ (facing.axis() == Axis::Z) {
                    slope = other(&slope);
                } else {
                    facing = facing.opposite();
                }
                continue;
            }
            let about = facing.axis() == axis;
            let z = facing.axis() == Axis::Z;
            (facing, slope) = match (slope.as_str(), about) {
                ("vertical", true) => (left(facing), "sideways".into()),
                ("vertical", false) => (if z { facing.opposite() } else { facing }, "horizontal".into()),
                ("sideways", true) => (facing, "horizontal".into()),
                ("sideways", false) => (left(facing), "vertical".into()),
                (_, true) => (facing, "sideways".into()),
                (_, false) => (if z { facing } else { facing.opposite() }, "vertical".into()),
            };
        }
    }
    Some(with(&with(text, "facing", facing.name()), "slope", &slope))
}

/// `EncasedCogwheelBlock.transform`
fn turned_cogwheel(text: &str, turn: QuarterTurn) -> String {
    let to = turn.facing(end_of(axis_of(text).unwrap_or(Axis::Y)));
    let mut out = with(text, "axis", to.axis().name());
    if !positive(to) {
        let (top, bottom) = (prop(text, "top_shaft").unwrap_or("false"), prop(text, "bottom_shaft").unwrap_or("false"));
        out = with(&with(&out, "top_shaft", bottom), "bottom_shaft", top);
    }
    out
}

/// The part of `StructureTransform.apply` for a turn about a level axis that needs no more than
/// the state. `None` for blocks that only half a turn changes.
fn turned_upright(text: &str, turn: QuarterTurn) -> Option<String> {
    let (axis, steps) = turn.parts();
    let clockwise = (4 - steps) % 4;
    let name = id_of(text).rsplit(':').next().unwrap_or("");
    let mut out = text.to_owned();
    if is_face_attached(name) || name == "grindstone" {
        let z = axis == Axis::Z;
        let forced = if z { Dir::West } else { Dir::South };
        if prop(text, "face") == Some("wall") && facing_of(text)?.axis() == axis {
            return Some(out);
        }
        for _ in 0..clockwise {
            let (face, facing) = (prop(&out, "face")?.to_owned(), facing_of(&out)?);
            let next = if face == "ceiling" { forced } else { forced.opposite() };
            out = with(&out, "facing", next.name());
            let face = match face.as_str() {
                "wall" if positive(facing) != z => "floor",
                "wall" => "ceiling",
                _ => "wall",
            };
            out = with(&out, "face", face);
        }
        return Some(out);
    }
    if name.ends_with("_stairs") {
        if facing_of(text)?.axis() == axis {
            return Some(if steps == 2 { flip(text, "half", "bottom", "top") } else { out });
        }
        for _ in 0..clockwise {
            let facing = facing_of(&out)?;
            let bottom = prop(&out, "half") == Some("bottom");
            out = if positive(facing) ^ bottom ^ (facing.axis() == Axis::Z) {
                flip(&out, "half", "bottom", "top")
            } else {
                with(&out, "facing", facing.opposite().name())
            };
        }
        return Some(out);
    }
    // `BlockStateProperties.FACING` has all six directions, unlike `HORIZONTAL_FACING`.
    if six_ways(name) {
        return Some(with(text, "facing", turn.facing(facing_of(text)?).name()));
    }
    Some(with(text, "axis", turn.axis(axis_of(text)?).name()))
}

/// Blocks that can also face up and down.
fn six_ways(name: &str) -> bool {
    name == "sail_frame"
        || name.ends_with("_sail")
        || name.ends_with("shulker_box")
        || name.ends_with("amethyst_bud")
        || name.ends_with("lightning_rod")
        || name.ends_with("_bearing")
        || name.ends_with("mechanical_piston")
        || name.ends_with("valve_handle")
        || name.ends_with("packager")
        || matches!(
            name,
            "amethyst_cluster" | "barrel" | "dispenser" | "dropper" | "observer" | "end_rod" | "piston"
                | "sticky_piston" | "command_block" | "chain_command_block" | "repeating_command_block"
                | "mechanical_piston_head" | "piston_extension_pole" | "mechanical_drill"
                | "creative_motor" | "encased_fan" | "water_wheel" | "hand_crank" | "nozzle"
                | "gantry_shaft" | "sticker" | "redstone_contact" | "redstone_link" | "andesite_funnel"
                | "brass_funnel" | "portable_storage_interface" | "portable_fluid_interface"
                | "mechanical_pump" | "desk_bell" | "weathered_iron_door"
        )
}

/// A rotation axis that turned with its block, for tests and gantries.
pub fn directional(text: &str) -> Option<Axis> {
    Some(directional_axis(facing_of(text)?, prop(text, "axis_along_first")? == "true"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_turn_as_in_create() {
        let quarter = |axis, degrees: f32| quarter(axis, (degrees / 90.0) as u8);
        let up = |text: &str, turn| turned_upright(text, turn);
        let sail = "create:white_sail[facing=up]";
        assert_eq!(up(sail, quarter(Axis::X, 90.0)).unwrap(), "create:white_sail[facing=south]");
        assert_eq!(up("minecraft:oak_log[axis=x]", quarter(Axis::Z, 90.0)).unwrap(), "minecraft:oak_log[axis=y]");
        assert_eq!(up("minecraft:furnace[facing=north,lit=false]", quarter(Axis::X, 90.0)), None);
        // A quarter four times over changes nothing.
        for text in [
            "minecraft:oak_stairs[facing=east,half=bottom,shape=straight,waterlogged=false]",
            "minecraft:lever[face=floor,facing=east,powered=false]",
        ] {
            let mut turned = text.to_owned();
            for _ in 0..4 {
                turned = up(&turned, quarter(Axis::Z, 90.0)).unwrap();
            }
            assert_eq!(turned, text);
        }
        let cog = "create:andesite_encased_cogwheel[axis=y,bottom_shaft=false,top_shaft=true]";
        assert_eq!(
            turned_cogwheel(cog, quarter(Axis::X, 180.0)),
            "create:andesite_encased_cogwheel[axis=y,bottom_shaft=true,top_shaft=false]"
        );
    }

    /// What a block turns about, and where it points, turn with the structure.
    #[test]
    fn machines_turn_as_in_create() {
        for axis in [Axis::X, Axis::Y, Axis::Z] {
            for steps in 1..4 {
                let turn = quarter(axis, steps);
                for facing in Dir::ALL {
                    for first in [false, true] {
                        let text = format!("create:deployer[axis_along_first={first},facing={}]", facing.name());
                        let to = turned_create(&text, turn);
                        assert_eq!(facing_of(&to), Some(turn.facing(facing)), "{text} {axis:?} {steps}");
                        let about = turn.axis(directional(&text).unwrap());
                        assert_eq!(directional(&to), Some(about), "{text} {axis:?} {steps}");
                    }
                }
            }
        }
    }

    #[test]
    fn belts_come_back_after_four_quarters() {
        for axis in [Axis::X, Axis::Z] {
            for facing in ["north", "east", "south", "west"] {
                for slope in ["horizontal", "vertical", "sideways", "upward", "downward"] {
                    let text = format!("create:belt[casing=false,facing={facing},part=start,slope={slope}]");
                    let once = |t: &str| turned_create(t, quarter(axis, 1));
                    let twice = once(&once(&text));
                    assert_eq!(once(&once(&twice)), text);
                    // Create leaves a slope alone when it is turned a quarter about its own direction.
                    let ignored = slope.ends_with("ward") && facing_of(&text).unwrap().axis() == axis;
                    assert!(ignored || turned_create(&text, quarter(axis, 2)) == twice, "{text} {axis:?}");
                }
            }
        }
        let vertical = "create:belt[casing=false,facing=north,part=start,slope=vertical]";
        let half = turned_create(vertical, quarter(Axis::Y, 2));
        assert_eq!(half, "create:belt[casing=false,facing=south,part=end,slope=vertical]");
    }

    #[test]
    fn sides_and_windows_turn() {
        let pipe = "create:fluid_pipe[down=false,east=true,north=false,south=false,up=true,west=false]";
        let to = turned_create(pipe, quarter(Axis::Z, 1));
        assert_eq!((prop(&to, "up"), prop(&to, "west"), prop(&to, "east")), (Some("true"), Some("true"), Some("false")));
        // `Rotation.CLOCKWISE_90` is three quarters of the angle.
        let tank = "create:fluid_tank[bottom=true,shape=window_ne,top=true]";
        assert_eq!(prop(&turned_create(tank, quarter(Axis::Y, 3)), "shape"), Some("window_se"));
        let vault = "create:item_vault[axis=x,large=true]";
        assert_eq!(turned_create(vault, quarter(Axis::Y, 1)), "create:item_vault[axis=z,large=true]");
        assert_eq!(turned_create(vault, quarter(Axis::X, 1)), vault);
        let link = "create:redstone_link[facing=up,powered=false,receiver=true]";
        assert_eq!(facing_of(&turned_create(link, quarter(Axis::X, 1))), Some(quarter(Axis::X, 1).facing(Dir::Up)));
    }
}
