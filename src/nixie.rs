//! Nixie Tubes: `NixieTubeBlock`, `NixieTubeBlockEntity` and `NixieTubeRenderer`. Their text lives
//! in a block entity of the game's own, which is what may draw with the game's font.
//!
//! Left out: showing a train signal's state, computers and clipboards, which aren't there yet.
use mod_api::text::Text;
use mod_api::*;

use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::funnels::horizontal_angle;
use crate::gearshifts::prop;
use crate::observers::{dir, id_of, looks_from};
use crate::tunnels::add;
use crate::replace_prop_in_state_str as with;

pub const ORANGE: &str = "create:nixie_tube";

/// `DyeHelper`'s colours, bright and dark.
pub const COLORS: [(&str, u32, u32); 16] = [
    ("white", 0xEDEAE5, 0xBBB6B0),
    ("orange", 0xEE9246, 0xD94927),
    ("magenta", 0xF062B0, 0xC04488),
    ("light_blue", 0x69CED2, 0x508AA5),
    ("yellow", 0xE6D756, 0xE9AC29),
    ("lime", 0xA3DF55, 0x4FB16F),
    ("pink", 0xD5A8CB, 0xB86B95),
    ("gray", 0x5D666F, 0x313538),
    ("light_gray", 0x95969B, 0x707070),
    ("cyan", 0x3EABB4, 0x3C7872),
    ("purple", 0x9F54AE, 0x63366C),
    ("blue", 0x5391E1, 0x504B90),
    ("brown", 0xAC855C, 0x68533E),
    ("green", 0x208A46, 0x1D6045),
    ("red", 0xB13937, 0x632737),
    ("black", 0x45403B, 0x21201F),
];

fn id_in(color: &str) -> String {
    if color == "orange" { ORANGE.to_owned() } else { format!("create:{color}_nixie_tube") }
}

/// `colorOf`
fn color_of(id: &str) -> Option<&'static (&'static str, u32, u32)> {
    let name = id.strip_prefix("create:")?.strip_suffix("nixie_tube")?;
    let name = if name.is_empty() { "orange" } else { name.strip_suffix('_')? };
    COLORS.iter().find(|c| c.0 == name)
}

pub fn is(state: &str) -> bool {
    color_of(id_of(state)).is_some()
}

/// `Color.mixColors`
fn mix(a: u32, b: u32, weight: f32) -> u32 {
    let part = |shift: u32| {
        let (a, b) = ((a >> shift & 0xFF) as f32, (b >> shift & 0xFF) as f32);
        ((a + (b - a) * weight) as u32) << shift
    };
    part(16) | part(8) | part(0)
}

/// `getLeftNixieDirection`
fn left_of(state: &str) -> Dir {
    match prop(state, "double_face") {
        Some("wall") => Dir::Up,
        Some("wall_reversed") => Dir::Down,
        _ => prop(state, "facing").and_then(dir).unwrap_or(Dir::North).opposite(),
    }
}

/// `areNixieBlocksEqual`: the same but for their colour.
fn same(a: &str, b: &str) -> bool {
    is(a) && is(b) && ["double_face", "facing", "waterlogged"].iter().all(|key| prop(a, key) == prop(b, key))
}

/// `walkNixies`: the row's tubes from the left.
pub fn row(start: Pos, state: &str, at: impl Fn(Pos) -> Option<String>) -> Vec<Pos> {
    let left = left_of(state);
    let joins = |pos| at(pos).is_some_and(|there| same(&there, state));
    let mut first = start;
    while joins(add(first, left.vector())) {
        first = add(first, left.vector());
    }
    let mut row = vec![first];
    let mut next = add(first, left.opposite().vector());
    while joins(next) {
        row.push(next);
        next = add(next, left.opposite().vector());
    }
    row
}

fn int(data: &Compound, key: &str) -> i32 {
    crate::persistence::int(data, key).unwrap_or(0)
}

/// `getFullText`
pub fn full_text(data: &Compound) -> String {
    text(data).unwrap_or_else(|| int(data, "RedstoneStrength").to_string())
}

fn text(data: &Compound) -> Option<String> {
    crate::persistence::text(data, "CustomText")
}

/// `updateDisplayedStrings`
fn shown(data: &Compound) -> [String; 2] {
    if let Some(text) = text(data) {
        let index = int(data, "CustomTextIndex") as usize * 2;
        let char = |i| text.chars().nth(i).unwrap_or(' ').to_string();
        return [char(index), char(index + 1)];
    }
    let power = int(data, "RedstoneStrength");
    [if power < 10 { "0" } else { "1" }.to_owned(), (power % 10).to_string()]
}

fn data_for(custom: Option<(&str, i32)>, power: i32) -> Compound {
    let mut data = Compound::new();
    match custom {
        Some((text, index)) => {
            data.insert("CustomText".into(), Tag::String(text.into()));
            data.insert("CustomTextIndex".into(), Tag::Int(index));
        }
        None => {
            data.insert("RedstoneStrength".into(), Tag::Int(power));
        }
    }
    data
}

/// What using an item on a tube does.
#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    /// An empty hand takes the text away.
    Clear,
    Show(String),
    Dye(&'static str),
}

/// `NixieTubeBlock.useItemOn`
pub fn classify(
    host: &dyn Host,
    state: &str,
    held: Option<(&str, &ItemStack)>,
    sneaking: bool,
    custom: impl FnOnce() -> bool,
) -> Option<Click> {
    if sneaking || !is(state) {
        return None;
    }
    let Some((id, stack)) = held.filter(|(id, _)| *id != "minecraft:air") else {
        return custom().then_some(Click::Clear);
    };
    if id == "minecraft:name_tag" {
        return stack.display_name_plain(host).map(Click::Show);
    }
    if id == crate::clipboard::ID {
        // The first line of the page it was closed on.
        let first = crate::clipboard::Content::of(host, stack).and_then(|c| Some(c.last_viewed().first()?.text.clone()));
        return Some(Click::Show(first.unwrap_or_default()));
    }
    let dye = id.strip_prefix("minecraft:")?.strip_suffix("_dye")?;
    COLORS.iter().find(|c| c.0 == dye).map(|c| Click::Dye(c.0))
}

pub fn has_text(host: &dyn Host, level: LevelRef, pos: Pos) -> bool {
    host.block_entity(level, pos).and_then(|e| e.data(host)).is_some_and(|data| text(&data).is_some())
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, state: &str, click: Click) {
    let at = |host: &dyn ServerHost, pos| level.block_state(host, pos).and_then(|s| host.block_state_string(s));
    if click == Click::Clear {
        let power = level.best_neighbor_signal(&*host, pos).unwrap_or(0);
        if let Some(tube) = host.block_entity(level, pos) {
            let _ = tube.replace_data(host, data_for(None, power));
        }
        return;
    }
    let tubes = row(pos, state, |pos| at(&*host, pos));
    for (index, tube) in tubes.into_iter().enumerate() {
        match &click {
            Click::Show(text) => {
                if let Some(entity) = host.block_entity(level, tube) {
                    let _ = entity.replace_data(host, data_for(Some((text, index as i32)), 0));
                }
            }
            Click::Dye(color) => {
                let Some(old) = at(&*host, tube) else { continue };
                let new = old.replacen(id_of(&old), &id_in(color), 1);
                let Some(new) = host.block_state_id(&new).filter(|_| new != old) else { continue };
                let kept = host.block_entity(level, tube).and_then(|e| e.data(&*host));
                let _ = level.set_block(host, tube, new, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS);
                if let (Some(kept), Some(entity)) = (kept, host.block_entity(level, tube)) {
                    let _ = entity.replace_data(host, kept);
                }
            }
            Click::Clear => {}
        }
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    let ids = COLORS.map(|c| id_in(c.0));
    let names: Vec<&str> = ids.iter().map(String::as_str).collect();
    let kind = registrar.block_entity_type("create:nixie_tube").blocks(&names).build();
    // The blocks of the type get the part as well.
    let _ = registrar.block_entity_part(&kind, TubePart);
}

struct TubePart;

impl BlockPart for TubePart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::StateForPlacement),
            Some(HookId::ShouldRedstoneWireConnectTo),
            Some(HookId::CloneItemStack),
        ]
    }

    /// `DoubleFaceAttachedBlock.getStateForPlacement` and `NixieTubeBlock`'s own.
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let PlacementSource::Player { yaw, pitch, .. } = event.context.source else { return None };
        let clicked = (!event.context.replace_clicked).then(|| crate::dir_from_api(event.context.face));
        let (face, facing) = placed(looks_from(yaw, pitch, clicked)[0], yaw, pitch);
        let at = event.context.pos;
        let there = level.block_state([at.x, at.y, at.z]).and_then(|s| level.state_string(s));
        let wet = there.is_some_and(|s| s.starts_with("minecraft:water[level=0"));
        let states = level.block_states();
        let state = event.state.with(&states, "double_face", face).ok()?;
        let state = state.with(&states, "facing", facing.name()).ok()?;
        Some(state.with(&states, "waterlogged", if wet { "true" } else { "false" }).ok())
    }

    /// `canConnectRedstone`
    fn should_redstone_wire_connect_to(&self, _: &dyn LevelHost, event: &mut ShouldRedstoneWireConnectToEvent) {
        event.connected = event.direction.is_some();
    }

    fn clone_item_stack(&self, host: &dyn Host, _: &mut CloneItemStackEvent<'_>) -> Option<ItemStack> {
        crate::make_stack(host, ORANGE, 1)
    }
}

/// The `double_face` and `facing` of a tube put against what lies `towards`.
fn placed(towards: Dir, yaw: f32, pitch: f32) -> (&'static str, Dir) {
    let horizontal = crate::horizontal_from_yaw(yaw);
    match towards {
        Dir::Up => ("ceiling", horizontal.clockwise(Axis::Y)),
        Dir::Down => ("floor", horizontal.clockwise(Axis::Y)),
        side => {
            let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
            let look = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
            let beside = side.clockwise(Axis::Y).vector();
            let along: f32 = beside.iter().zip(look).map(|(&n, l)| n as f32 * l).sum();
            (if along < 0.0 { "wall_reversed" } else { "wall" }, side.opposite())
        }
    }
}

impl BlockEntityPart for TubePart {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityTicks),
            Some(HookId::BlockEntityTickPost),
            Some(HookId::BlockEntityUpdateTag),
            Some(HookId::BlockEntityViewDistance),
            Some(HookId::BlockEntitySubmit),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(data_for(None, 0))
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks |= is(event.block);
    }

    /// `neighborChanged` a tick later: what the tube reads.
    fn block_entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickPostEvent<'_>) {
        let entity = event.entity;
        let Some(data) = entity.data(&*host).filter(|data| text(data).is_none()) else { return };
        let (Some(level), Some(pos)) = (entity.level(&*host), entity.position(&*host)) else { return };
        let Some(power) = level.best_neighbor_signal(&*host, pos) else { return };
        if power != int(&data, "RedstoneStrength") {
            let _ = entity.replace_data(host, data_for(None, power));
        }
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.data_view().nbt().clone())
    }

    fn block_entity_view_distance(&self, _: &dyn ClientHost, event: &mut BlockEntityViewDistanceEvent<'_>) {
        event.distance = 128.0;
    }

    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let Some(state) = host.block_state_string(event.state) else { return };
        let Some(&(_, bright, dark)) = color_of(id_of(&state)) else { return };
        let face = prop(&state, "double_face").unwrap_or("floor");
        let facing = prop(&state, "facing").and_then(dir).unwrap_or(Dir::North);
        let y_rot = horizontal_angle(facing) - 90.0 + if face == "wall_reversed" { 180.0 } else { 0.0 };
        let z_rot = match face {
            "wall" => -90.0,
            "wall_reversed" => 90.0,
            _ => 0.0,
        };
        let height = if face == "ceiling" { 5.0 } else { 3.0 };
        let draw = &mut *event.draw;
        draw.rotate_about([0.0, 1.0, 0.0], y_rot, [0.5; 3]);
        draw.rotate_about([0.0, 0.0, 1.0], z_rot, [0.5; 3]);
        draw.translate([0.5; 3]);
        let frame = (draw.animation_time() * 64.0) as i64;
        for (tube, (text, x)) in shown(event.entity.data_view().nbt()).into_iter().zip([-0.25, 0.25]).enumerate() {
            let flicker = random(event.pos, frame, tube);
            draw.push();
            draw.translate([x, 0.0, 0.0]);
            tube_text(draw, &text, height, bright, dark, flicker);
            draw.pop();
        }
    }
}

/// `drawTube`: the letter from the front, and the darker one of its back.
fn tube_text(draw: &mut dyn BlockEntityDrawContext, text: &str, height: f32, bright: u32, dark: u32, flicker: f32) {
    let text = Text::literal(text);
    let left = (draw.text_width(&text).unwrap_or(0.0) - 0.5) / -2.0;
    draw.scale([0.05, -0.05, 0.05]);
    let front = mix(bright, dark, flicker / 4.0);
    // Create mirrors the back's letters and moves both shadows north; turned round instead, the
    // back's shadow lies the other way.
    for (turned, color, shadow) in [(false, front, dark), (true, dark, mix(dark, 0, 0.35))] {
        draw.push();
        if turned {
            draw.rotate_about([0.0, 1.0, 0.0], 180.0, [0.0; 3]);
        }
        let _ = draw.text(&text, [left, -height], color, true, None);
        draw.translate([0.0, 0.0, if turned { 1.0 / 16.0 } else { -1.0 / 16.0 }]);
        let _ = draw.text(&text, [left + if turned { -0.5 } else { 0.5 }, -height + 0.5], shadow, true, None);
        draw.pop();
    }
}

/// `random.nextFloat()`, another one every frame.
fn random(pos: Pos, frame: i64, tube: usize) -> f32 {
    let mut seed = frame as u64 ^ (tube as u64) << 60;
    for part in pos {
        seed = (seed ^ part as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        seed ^= seed >> 29;
    }
    (seed >> 40) as f32 / (1u64 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOOR: &str = "create:nixie_tube[double_face=floor,facing=north,waterlogged=false]";

    #[test]
    fn a_tube_shows_its_signal_or_its_two_letters() {
        assert_eq!(shown(&data_for(None, 7)), ["0", "7"]);
        assert_eq!(shown(&data_for(None, 15)), ["1", "5"]);
        assert_eq!(shown(&data_for(Some(("Hello", 1)), 0)), ["l", "l"]);
        assert_eq!(shown(&data_for(Some(("Hello", 2)), 0)), ["o", " "]);
    }

    #[test]
    fn a_row_is_read_from_the_left_whatever_its_colours() {
        let red = with(FLOOR, "waterlogged", "false").replace("create:", "create:red_");
        let at = |pos: Pos| match pos {
            [0, 0, z] if (0..3).contains(&z) => Some(if z == 1 { red.clone() } else { FLOOR.to_owned() }),
            [0, 0, 3] => Some(with(FLOOR, "facing", "east")),
            _ => None,
        };
        // Facing north, the left is south.
        assert_eq!(row([0, 0, 1], FLOOR, at), [[0, 0, 2], [0, 0, 1], [0, 0, 0]]);
        assert_eq!(color_of("create:red_nixie_tube").map(|c| c.0), Some("red"));
        assert_eq!(color_of("create:pixie_tube"), None);
    }

    #[test]
    fn colours_are_mixed_by_weight() {
        assert_eq!(mix(0x102030, 0x304050, 0.0), 0x102030);
        assert_eq!(mix(0x102030, 0x304050, 0.5), 0x203040);
    }

    #[test]
    fn tubes_stand_across_the_look() {
        assert_eq!(placed(Dir::Down, 0.0, 40.0), ("floor", Dir::West));
        assert_eq!(placed(Dir::North, 170.0, 0.0), ("wall_reversed", Dir::South));
        assert_eq!(placed(Dir::North, 190.0, 0.0), ("wall", Dir::South));
    }
}
