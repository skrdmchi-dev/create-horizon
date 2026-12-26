//! `LinearChassisBlock`, `RadialChassisBlock`, `ChassisBlockEntity` and `ChassisRangeDisplay`:
//! blocks that take a line, or a disc, of others along when a structure starts to move.
//!
//! Left out: their connected textures.
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::contraptions::View;
use crate::dims::{self, PerLevel};
use crate::engine::contraption::CaptureView;
use crate::engine::contraption::chassis::{Chassis, DEFAULT_RANGE, Kind, MAX_RANGE};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::funnels::{Slot, horizontal_angle};
use crate::gearshifts::prop;
use crate::observers::{id_of, looks_from};
use crate::outliner::{Outline, Shape, Slot as Key};
use crate::persistence::{int, put_int};
use crate::replace_prop_in_state_str as with;
use crate::tunnels::add;
use crate::{dir_from_api, state};

const LINEAR: &str = "create:linear_chassis";
const SECONDARY: &str = "create:secondary_linear_chassis";
const RADIAL: &str = "create:radial_chassis";
const ALL: [&str; 3] = [LINEAR, SECONDARY, RADIAL];
const WRENCH: &str = "create:wrench";
/// `ChassisRangeDisplay.DISPLAY_TIME`
const DISPLAY_TIME: u32 = 200;

pub fn is(id: &str) -> bool {
    ALL.contains(&id)
}

fn at_of(pos: BlockPos) -> Pos {
    [pos.x, pos.y, pos.z]
}

/// The chassis a state is, without its range.
pub fn of_state(text: &str) -> Option<Chassis> {
    ranged(text, DEFAULT_RANGE)
}

fn ranged(text: &str, range: u8) -> Option<Chassis> {
    let kind = match id_of(text) {
        LINEAR => Kind::Linear,
        SECONDARY => Kind::Secondary,
        RADIAL => Kind::Radial,
        _ => return None,
    };
    let axis = match prop(text, "axis")? {
        "x" => Axis::X,
        "z" => Axis::Z,
        _ => Axis::Y,
    };
    let bare = Chassis::new(kind, axis, range)?;
    Some(Dir::ALL.into_iter().fold(bare, |chassis, side| {
        let sticky = chassis.sticky_property(side).and_then(|key| prop(text, key)) == Some("true");
        chassis.with_sticky(side, sticky).unwrap_or(chassis)
    }))
}

fn range_in(data: &Compound) -> u8 {
    int(data, "ScrollValue").map_or(DEFAULT_RANGE, |v| v.clamp(1, i32::from(MAX_RANGE)) as u8)
}

fn text_at(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<String> {
    host.block_state_string(level.block_state(host, pos)?)
}

fn chassis_at(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<Chassis> {
    of_state(&text_at(host, level, pos)?)
}

/// `addAttachedChasses`
fn joined(chassis: Chassis, pos: Pos, at: impl Fn(Pos) -> Option<Chassis>) -> Vec<Pos> {
    let beside = Dir::ALL.into_iter().map(|side| (side, add(pos, side.vector())));
    beside.filter(|(side, next)| at(*next).is_some_and(|o| chassis.joins(o, *side))).map(|(_, next)| next).collect()
}

/// `collectChassisGroup`
fn group(pos: Pos, at: impl Fn(Pos) -> Option<Chassis>) -> Vec<Pos> {
    let mut frontier = VecDeque::from([pos]);
    let mut found = Vec::new();
    while let Some(next) = frontier.pop_front() {
        if found.contains(&next) {
            continue;
        }
        let Some(chassis) = at(next) else { continue };
        found.push(next);
        frontier.extend(joined(chassis, next, &at));
    }
    found
}

/// `Contraption.moveChassis`: what one takes along.
pub fn taken_along(
    view: &View<'_>,
    pos: Pos,
    text: &str,
    forced: Option<Dir>,
) -> Result<Vec<Pos>, crate::engine::contraption::CaptureError> {
    let (host, level) = view.world();
    let range = host.block_entity(level, pos).and_then(|e| e.data(host)).map_or(DEFAULT_RANGE, |d| range_in(&d));
    let Some(chassis) = ranged(text, range) else { return Ok(Vec::new()) };
    let mut all = chassis.included(pos, forced, |p| view.inspect(p))?;
    all.extend(joined(chassis, pos, |p| chassis_at(host, level, p)));
    Ok(all)
}

// ---------------------------------------------------------------------------------------------
// Slime
// ---------------------------------------------------------------------------------------------

/// `glueAllowedOnSide`
fn may_stick(chassis: Chassis, next: Option<Chassis>, side: Dir) -> bool {
    chassis.kind == Kind::Radial || !next.is_some_and(|o| chassis.joins(o, side))
}

/// `useItemOn`: what the state becomes.
fn slimed(text: &str, side: Dir, slime: bool, bare: bool, near: impl Fn(Dir) -> Option<Chassis>) -> Option<String> {
    let chassis = of_state(text)?;
    let key = chassis.sticky_property(side)?;
    if slime && chassis.sticky(side) {
        // The others of its sides.
        let open = Dir::ALL.into_iter().filter(|d| !chassis.sticky(*d) && may_stick(chassis, near(*d), *d));
        return Some(open.filter_map(|d| chassis.sticky_property(d)).fold(text.to_owned(), |t, k| with(&t, k, "true")));
    }
    if !slime && !bare || chassis.sticky(side) == slime || !may_stick(chassis, near(side), side) {
        return None;
    }
    Some(with(text, key, if slime { "true" } else { "false" }))
}

/// What a click does.
#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    /// The board opens if the button is held.
    Slot,
    Become(String),
}

/// What a click is made with.
#[derive(Clone, Copy)]
pub struct Aim<'a> {
    pub held: Option<&'a str>,
    pub sneaking: bool,
    pub side: Dir,
    pub hit: [f64; 3],
}

pub fn classify(host: &dyn Host, level: LevelRef, pos: Pos, text: &str, aim: Aim<'_>) -> Option<Click> {
    of_state(text)?;
    let held = aim.held;
    if held == Some(WRENCH) {
        let local = std::array::from_fn(|i| aim.hit[i] - f64::from(pos[i]));
        return (!aim.sneaking && crate::tunnels::hits(slot(aim.side), local)).then_some(Click::Slot);
    }
    // `Tags.Items.SLIME_BALLS`, which holds nothing else here.
    let slime = matches!(held, Some("create:super_glue" | "minecraft:slime_ball"));
    let near = |side: Dir| chassis_at(host, level, add(pos, side.vector()));
    slimed(text, aim.side, slime, held.is_none() && aim.sneaking, near).map(Click::Become)
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, player: u128, click: Click) {
    let Click::Become(new) = click else { return };
    if host.player(player).and_then(|p| p.may_build(&*host)) == Some(false) || new == text {
        return;
    }
    let at = pos.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, "minecraft:block.slime_block.place", at, SoundSource::Blocks, 0.5, 1.0);
    crate::belt_hooks::set_state(host, level, pos, &new);
}

// ---------------------------------------------------------------------------------------------
// The range
// ---------------------------------------------------------------------------------------------

/// `CenteredSideValueBoxTransform`
pub fn slot(side: Dir) -> Slot {
    let out = side.vector();
    Slot {
        centre: std::array::from_fn(|i| 0.5 + out[i] as f32 * 7.5 / 16.0),
        y_rot: horizontal_angle(side) + 180.0,
        x_rot: match side {
            Dir::Up => 90.0,
            Dir::Down => 270.0,
            _ => 0.0,
        },
    }
}

/// The client's ranges: what the server says, and `currentlySelectedRange`.
static RANGES: PerLevel<BTreeMap<Pos, [u8; 2]>> = PerLevel::new([const { Mutex::new(BTreeMap::new()) }; dims::SLOTS]);
/// Boards that were left: where, on what, and whether the whole group follows.
static SET: PerLevel<Vec<(Pos, u8, bool)>> = PerLevel::new([const { Mutex::new(Vec::new()) }; dims::SLOTS]);

/// `ChassisRangeDisplay`: what is outlined, and for how long.
#[derive(Default)]
struct Display {
    /// The chassis it is of; more than one is a group.
    of: Vec<Pos>,
    group: bool,
    left: u32,
    /// Whether the key for the whole group is down.
    ctrl: bool,
}

static DISPLAY: Mutex<Display> = Mutex::new(Display { of: Vec::new(), group: false, left: 0, ctrl: false });

pub fn forget_world() {
    RANGES.lock().clear();
    SET.lock().clear();
    if let Ok(mut display) = DISPLAY.lock() {
        *display = Display::default();
    }
}

/// `getValueSettings` of the one there, and whether it is a radial one.
pub fn setting(host: &dyn ClientHost, pos: Pos) -> Option<(bool, i32)> {
    let level = host.client_session().client_level()?;
    let chassis = chassis_at(host, level, pos)?;
    let range = RANGES.lock().get(&pos).map_or(DEFAULT_RANGE, |r| r[0]);
    Some((chassis.kind == Kind::Radial, i32::from(range) - 1))
}

/// `setValueSettings`
pub fn set(pos: Pos, value: i32) {
    let all = DISPLAY.lock().is_ok_and(|d| d.ctrl);
    SET.lock().push((pos, (value + 1).clamp(1, i32::from(MAX_RANGE)) as u8, all));
}

/// What a Clipboard copies from the one there, as `getValueSettings`.
pub fn copied(pos: Pos) -> i32 {
    i32::from(RANGES.lock().get(&pos).map_or(DEFAULT_RANGE, |r| r[0])) - 1
}

/// `setValueSettings` from a Clipboard, which never changes the whole group.
pub fn paste(pos: Pos, value: i32) {
    SET.lock().push((pos, (value + 1).clamp(1, i32::from(MAX_RANGE)) as u8, false));
}

pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    let set = std::mem::take(&mut *SET.lock());
    for (pos, range, all) in set {
        let group = if all { group(pos, |p| chassis_at(&*host, level, p)) } else { vec![pos] };
        let mut changed = false;
        for pos in group {
            let Some(entity) = host.block_entity(level, pos) else { continue };
            let mut data = entity.data(&*host).unwrap_or_default();
            if range_in(&data) == range {
                continue;
            }
            put_int(&mut data, "ScrollValue", i32::from(range));
            let _ = entity.replace_data(host, data);
            changed = true;
        }
        if changed {
            let at = pos.map(|v| f64::from(v) + 0.5);
            for (sound, volume, pitch) in
                [("minecraft:entity.item_frame.add_item", 0.25, 2.0), ("minecraft:block.note_block.iron_xylophone", 0.03, 1.125)]
            {
                let _ = level.play_sound(host, sound, at, SoundSource::Blocks, volume, pitch);
            }
        }
    }
}

/// As of this tick, for the drawing, which has the state locked.
static WRENCH_HELD: AtomicBool = AtomicBool::new(false);

fn wrench_held(host: &dyn ClientHost) -> bool {
    let key = host.local_held_stack(Hand::Main).map(|s| s.item());
    key.is_some_and(|k| state().lock().is_ok_and(|st| st.item_names.get(&k).is_some_and(|n| n == WRENCH)))
}

fn looked_at(host: &dyn ClientHost) -> Option<(Pos, Dir, [f64; 3])> {
    let CrosshairTarget::Block { pos, hit, state, .. } = crate::contraptions::crosshair(host)? else { return None };
    host.block_state_string(state).filter(|t| is(id_of(t)))?;
    Some((at_of(pos), Dir::from_vector(hit.face)?, hit.point))
}

/// The numbers to show, with the side they are on, and whether the first is pointed at.
pub fn shown(host: &dyn ClientHost) -> Vec<(Pos, Dir, String, bool)> {
    let Some((pos, side, hit)) = looked_at(host).filter(|_| WRENCH_HELD.load(Relaxed)) else { return Vec::new() };
    let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    let highlit = crate::tunnels::hits(slot(side), local);
    let ctrl = host.is_key_down("key.keyboard.left.control");
    let level = host.client_session().client_level();
    let all = match level.filter(|_| ctrl) {
        Some(level) => group(pos, |p| chassis_at(host, level, p)),
        None => vec![pos],
    };
    let ranges = RANGES.lock();
    let label = |p: &Pos| ranges.get(p).map_or(DEFAULT_RANGE, |r| r[1]).to_string();
    all.iter().map(|p| (*p, side, label(p), highlit)).collect()
}

/// The one whose number is pointed at.
pub fn aimed(host: &dyn ClientHost) -> Option<Pos> {
    shown(host).into_iter().next().filter(|s| s.3).map(|s| s.0)
}

/// Whether Super Glue in hand is for the side of a chassis that is looked at.
pub fn takes_glue(host: &dyn ClientHost) -> bool {
    let Some((pos, side, _)) = looked_at(host) else { return false };
    let level = host.client_session().client_level();
    level.and_then(|l| chassis_at(host, l, pos)).is_some_and(|c| c.sticky_property(side).is_some())
}

/// What the tip over the number says.
pub fn label(radial: bool) -> &'static str {
    if radial { "Radius when Sticky" } else { "Range of Sticky Sides" }
}

/// The blocks that are outlined for these.
fn included(host: &dyn ClientHost, level: LevelRef, of: &[Pos]) -> HashSet<Pos> {
    let Ok(st) = state().lock() else { return HashSet::new() };
    let view = View::of(host, level, &st);
    let ranges = RANGES.lock();
    let blocks = of.iter().filter_map(|&pos| {
        let range = ranges.get(&pos).map_or(DEFAULT_RANGE, |r| r[1]);
        ranged(&text_at(host, level, pos)?, range)?.included(pos, None, |p| view.inspect(p)).ok()
    });
    blocks.flatten().collect()
}

/// The numbers of a board that was left without changing anything go back.
fn settle(ranges: &mut BTreeMap<Pos, [u8; 2]>) {
    for known in ranges.values_mut() {
        known[1] = known[0];
    }
}

/// `ChassisRangeDisplay.tick`, and `newSettingHovered` for the board that is open.
pub fn client_tick(host: &dyn ClientHost, board: Option<(Pos, i32)>) {
    let Some(level) = host.client_session().client_level() else { return };
    let ctrl = host.is_key_down("key.keyboard.left.control");
    let wrench = wrench_held(host);
    WRENCH_HELD.store(wrench, Relaxed);
    let group_of = |pos: Pos| if ctrl { group(pos, |p| chassis_at(host, level, p)) } else { vec![pos] };
    let mut renew = None;
    if let Some((pos, value)) = board {
        let of = group_of(pos);
        let range = (value + 1).clamp(1, i32::from(MAX_RANGE)) as u8;
        let mut ranges = RANGES.lock();
        for pos in &of {
            let entry = ranges.entry(*pos).or_insert([DEFAULT_RANGE; 2]);
            if entry[1] != range {
                entry[1] = range;
                renew = Some(of.clone());
            }
        }
    }
    if board.is_none() && SET.lock().is_empty() {
        settle(&mut RANGES.lock());
    }
    let target = looked_at(host).filter(|_| wrench && board.is_none()).map(|t| t.0);
    let of = {
        let Ok(mut display) = DISPLAY.lock() else { return };
        display.ctrl = ctrl;
        display.of.retain(|p| chassis_at(host, level, *p).is_some());
        if let Some(pos) = target {
            let same = display.of.contains(&pos) && display.group == ctrl;
            if !same {
                renew = Some(group_of(pos));
            }
            display.left = DISPLAY_TIME;
        } else if board.is_some() {
            display.left = DISPLAY_TIME;
        } else if !wrench && display.left > 20 {
            display.left = 20;
        }
        display.left = display.left.saturating_sub(1);
        if let Some(of) = renew {
            (display.of, display.group) = (of, ctrl);
        }
        if display.left == 0 || display.of.is_empty() {
            return;
        }
        display.of.clone()
    };
    let shape = Shape::Cluster(included(host, level, &of));
    if let Ok(mut st) = state().lock() {
        st.glue.outlines.show(Key::Chassis, Outline { shape, color: 0xFFFFFF, width: 1.0 / 16.0, faces: true });
    }
}

// ---------------------------------------------------------------------------------------------
// The blocks
// ---------------------------------------------------------------------------------------------

pub fn register(registrar: &mut dyn Registrar) {
    let kind = registrar.block_entity_type("create:chassis").blocks(&ALL).build();
    let _ = registrar.block_entity_part(&kind, ChassisPart);
    let part: Arc<dyn BlockPart> = Arc::new(ChassisPart);
    for id in ALL {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_chassis", Arc::clone(&part));
    }
}

struct ChassisPart;

impl BlockPart for ChassisPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::StateForPlacement), Some(HookId::UpdateShape)]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let text = level.state_string(event.state)?;
        let face = dir_from_api(event.context.face);
        let mut axis = face.axis();
        if let PlacementSource::Player { yaw, pitch, sneaking: false, .. } = event.context.source
            && id_of(&text) != RADIAL
        {
            let on = add(at_of(event.context.pos), face.opposite().vector());
            let on = level.block_state(on).and_then(|s| level.state_string(s)).and_then(|t| of_state(&t));
            axis = match on.filter(|c| c.kind != Kind::Radial) {
                Some(chassis) => chassis.axis,
                None => looks_from(yaw, pitch, None)[0].axis(),
            };
        }
        Some(event.state.with(&level.block_states(), "axis", axis.name()).ok())
    }

    /// Between two of a kind there is nothing to stick to.
    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let text = level.state_string(event.state)?;
        let chassis = of_state(&text)?;
        let side = dir_from_api(event.direction);
        if chassis.kind == Kind::Radial || !chassis.sticky(side) {
            return None;
        }
        let next = level.state_string(event.neighbour).and_then(|t| of_state(&t))?;
        if !chassis.joins(next, side) {
            return None;
        }
        level.block_state_id(&with(&text, chassis.sticky_property(side)?, "false"))
    }
}

impl BlockEntityPart for ChassisPart {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityClientTicks),
            Some(HookId::BlockEntityClientTick),
            Some(HookId::BlockEntityUpdateTag),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        let mut data = Compound::new();
        put_int(&mut data, "ScrollValue", i32::from(DEFAULT_RANGE));
        Some(data)
    }

    fn block_entity_client_ticks(&self, _: &dyn ClientHost, event: &mut BlockEntityClientTicksEvent<'_>) {
        event.ticks |= is(event.block);
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.data_view().nbt().clone())
    }

    fn block_entity_client_tick(&self, host: &mut dyn ClientHost, event: &mut BlockEntityClientTickEvent<'_>) {
        let _in = dims::at(&*host);
        let range = range_in(event.entity.data_view().nbt());
        let mut ranges = RANGES.lock();
        let known = ranges.entry(event.pos).or_insert([range; 2]);
        if known[0] != range {
            *known = [range; 2];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BARE: &str = "create:linear_chassis[axis=z,sticky_bottom=false,sticky_top=false]";

    #[test]
    fn slime_goes_on_the_ends_and_then_on_both() {
        let none = |_: Dir| None;
        let one = slimed(BARE, Dir::South, true, false, none).unwrap();
        assert_eq!(prop(&one, "sticky_top"), Some("true"));
        assert_eq!(prop(&one, "sticky_bottom"), Some("false"));
        let both = slimed(&one, Dir::South, true, false, none).unwrap();
        assert_eq!(prop(&both, "sticky_bottom"), Some("true"));
        assert_eq!(slimed(BARE, Dir::East, true, false, none), None);
        // An empty hand takes it off while sneaking.
        assert_eq!(prop(&slimed(&both, Dir::South, false, true, none).unwrap(), "sticky_top"), Some("false"));
        assert_eq!(slimed(&both, Dir::South, false, false, none), None);
        // Not between two of a kind.
        assert_eq!(slimed(BARE, Dir::South, true, false, |_| of_state(BARE)), None);
    }

    #[test]
    fn like_ones_make_a_group() {
        let at = |p: Pos| (p[1] == 0 && p[2] == 0 && (0..4).contains(&p[0])).then(|| of_state(BARE)).flatten();
        assert_eq!(group([1, 0, 0], at).len(), 4);
        let radial = "create:radial_chassis[axis=y,sticky_east=true,sticky_north=false,sticky_south=false,sticky_west=false]";
        assert!(of_state(radial).unwrap().sticky(Dir::East));
        assert_eq!(group([1, 0, 0], |p| at(p).and_then(|_| of_state(radial))).len(), 1);
    }
}
