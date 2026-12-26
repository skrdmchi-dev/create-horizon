//! Steam Whistles: `WhistleBlock`, `WhistleExtenderBlock`, `WhistleBlockEntity` and
//! `WhistleSoundInstance`.
use std::f32::consts::PI;
use std::sync::Arc;

use mod_api::*;

use crate::belt_hooks::{block_string, set_state as write_state};
use crate::engine::fluid_tank::Pos;
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::engine::source_trig::rotate;
use crate::fan_hooks::unit;
use crate::funnels::horizontal_angle;
use crate::steam_hooks::{self, Jet, id_of, prop};
use crate::tunnels::{above, add, below};
use crate::world_kinetics::dir_from_str;
use crate::{CreateState, is_replaceable_state, state};

pub const ID: &str = "create:steam_whistle";
pub const EXTENSION: &str = "create:steam_whistle_extension";
/// `WhistleSize`, in its order.
const SIZES: [&str; 3] = ["small", "medium", "large"];

/// What the block's state tells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub facing: Dir,
    /// Towards the tank.
    pub attached: Dir,
    /// `WhistleSize.ordinal`
    pub size: usize,
    pub powered: bool,
}

pub struct Whistle {
    pub layout: Layout,
    pub pitch: usize,
    was: f32,
    now: f32,
    blowing: bool,
    /// The sound, and the size it is for.
    sound: Option<(SoundRef, usize)>,
}

impl Whistle {
    fn new(layout: Layout) -> Self {
        Self { layout, pitch: 0, was: 0.0, now: 0.0, blowing: false, sound: None }
    }

    /// `LerpedFloat.tickChaser`: up it goes ever slower, down evenly.
    fn animate(&mut self, blowing: bool) {
        self.blowing = blowing;
        self.was = self.now;
        self.now = if blowing { self.now + (1.0 - self.now) * 0.5 } else { (self.now - 0.4).max(0.0) };
    }

    /// `WhistleRenderer`: how far up the mouth is, in blocks.
    pub fn lift(&self, time: f64, partial: f32) -> f32 {
        let mut offset = self.was + (self.now - self.was) * partial;
        if self.blowing && self.now > 0.5 {
            // Whole turns drop out before the numbers grow large.
            let turns = (time / 8.0 * (4 - self.layout.size) as f64).fract() as f32;
            offset -= (turns * 2.0 * PI).sin() / 16.0;
        }
        offset * 4.0 / 16.0
    }
}

pub fn layout(id: &str, get: impl Fn(&str) -> Option<String>) -> Option<Layout> {
    if id != ID {
        return None;
    }
    let facing = get("facing").map_or(Dir::North, |f| dir_from_str(&f));
    let on = |key| get(key).as_deref() == Some("true");
    let size = get("size").and_then(|s| SIZES.iter().position(|n| *n == s)).unwrap_or(1);
    Some(Layout { facing, attached: if on("wall") { facing } else { Dir::Down }, size, powered: on("powered") })
}

pub fn layout_of(text: &str) -> Option<Layout> {
    layout(id_of(text), |key| prop(text, key).map(str::to_owned))
}

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, layout: Option<Layout>) {
    let steam = &mut st.storage.steam;
    match layout {
        Some(layout) => steam.whistles.entry(pos).or_insert_with(|| Whistle::new(layout)).layout = layout,
        None => {
            if let Some((sound, _)) = steam.whistles.remove(&pos).and_then(|w| w.sound) {
                steam.ending.push(sound);
            }
        }
    }
}

fn with(text: &str, key: &str, value: &str) -> String {
    crate::replace_prop_in_state_str(text, key, value)
}

/// `updatePitch`; `at` reads a block's state.
fn pitch(pos: Pos, at: impl Fn(Pos) -> Option<String>) -> usize {
    let mut on = above(pos);
    let mut pitch = 0;
    while pitch <= 24 {
        let Some(text) = at(on).filter(|t| id_of(t) == EXTENSION) else { break };
        if prop(&text, "shape") == Some("single") {
            return pitch + 1;
        }
        on = above(on);
        pitch += 2;
    }
    pitch
}

fn jet(pos: Pos, layout: Layout, roll: f32) -> Jet {
    let angle = 180.0 + horizontal_angle(layout.facing);
    let shift = rotate([0.0, f64::from(-0.4_f32), layout.size as f64 / 16.0], angle, Axis::Y);
    let offset = rotate([0.0, 1.0, 0.75], angle, Axis::Y);
    let ahead = layout.facing.vector().map(f64::from);
    Jet::new(
        std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + offset[i] * f64::from(0.45_f32) + shift[i]),
        std::array::from_fn(|i| offset[i] - ahead[i] * 0.75),
        roll,
    )
}

pub fn tick(host: &dyn Host, level: LevelRef, st: &mut CreateState) {
    let CreateState { storage, belt_random, .. } = st;
    let (steam, tanks) = (&mut storage.steam, &storage.tanks);
    let puff = level.game_time(host).unwrap_or(0) % 8 == 0;
    for (&pos, whistle) in steam.whistles.iter_mut() {
        whistle.pitch = pitch(pos, |at| block_string(host, level, at));
        let boiler = tanks.tank(add(pos, whistle.layout.attached.vector())).map(|(_, tank)| &tank.boiler);
        let hot = boiler.is_some_and(|b| b.active() && (b.passive || b.heat > 0));
        let starts = !whistle.blowing;
        whistle.animate(whistle.layout.powered && hot);
        if whistle.blowing && (puff || starts) {
            steam.jets.push(jet(pos, whistle.layout, unit(belt_random) * 180.0));
        }
    }
}

/// `tickAudio`, for this player.
pub fn client_tick(host: &dyn ClientHost) {
    let Ok(mut st) = state().lock() else { return };
    let camera = st.camera_pos;
    let steam = &mut st.storage.steam;
    for sound in std::mem::take(&mut steam.ending) {
        sound.fade(host, 0.0, 4);
    }
    for (&pos, whistle) in steam.whistles.iter_mut() {
        let size = whistle.layout.size;
        let playing = whistle.sound.filter(|(s, _)| !matches!(s.state(host), None | Some(SoundState::Stopped)));
        if !whistle.blowing {
            if let Some((sound, _)) = whistle.sound.take() {
                sound.fade(host, 0.0, 4);
            }
            continue;
        }
        let f = 2.0_f32.powf(-(whistle.pitch as f32) / 12.0);
        if let Some((sound, _)) = playing.filter(|(_, of)| *of == size) {
            sound.set_pitch(host, f);
            continue;
        }
        if let Some((old, _)) = playing {
            old.fade(host, 0.0, 4);
        }
        let middle = pos.map(|v| f64::from(v) + 0.5);
        let event = ["create:whistle_high", "create:whistle", "create:whistle_low"][size];
        let play = SoundPlay::at(event, SoundSource::Records, middle).with_volume(0.05).with_pitch(f).looping(0);
        whistle.sound = host.play_local_sound(&play, 0).map(|sound| {
            sound.fade(host, 1.0, 4);
            (sound, size)
        });
        let far = camera.map_or(64.0, |c| {
            (0..3).map(|i| (f64::from(c[i]) + 0.5 - middle[i]).powi(2)).sum::<f64>().sqrt()
        });
        let loudest = ((64.0 - far) / 64.0).clamp(0.0, 1.0) as f32;
        let chiff = SoundPlay::at("create:chiff", SoundSource::Records, middle)
            .with_volume(loudest * 0.175)
            .with_pitch(if size == 0 { f + 0.75 } else { f });
        let _ = host.play_local_sound(&chiff, 0);
    }
}

// ---------------------------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------------------------

/// `getStateForPlacement`: `facing` and `wall`.
pub fn placement(clicked: Dir, horizontal: Dir) -> (Dir, bool) {
    if clicked.axis() == Axis::Y { (horizontal, false) } else { (clicked.opposite(), true) }
}

fn at(pos: BlockPos) -> Pos {
    [pos.x, pos.y, pos.z]
}

fn is_tank(text: Option<String>) -> bool {
    text.is_some_and(|t| crate::tanks::kind(&t).is_some())
}

/// Towards the tank that an engine or whistle sits on.
fn attached(text: &str) -> Option<Dir> {
    let engine = || steam_hooks::layout_of(text).map(|(out, _)| out.opposite());
    layout_of(text).map(|l| l.attached).or_else(engine)
}

/// `canSurvive` and `updateShape` of a Steam Engine and a Steam Whistle, and what redstone does to it.
struct OnTankPart;

impl BlockPart for OnTankPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::CanSurvive), Some(HookId::UpdateShape), Some(HookId::NeighborChanged)]
    }

    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let side = attached(&level.state_string(event.state)?)?;
        let there = level.block_state(add(at(event.pos), side.vector()))?;
        Some(is_tank(level.state_string(there)))
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let side = attached(&level.state_string(event.state)?)?;
        let lost = side == crate::dir_from_api(event.direction) && !is_tank(level.state_string(event.neighbour));
        lost.then(|| level.block_state_id("minecraft:air"))?
    }

    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let Some(text) = level.state_string(event.state) else { return };
        let Some(layout) = layout_of(&text) else { return };
        let powered = level.has_neighbor_signal(at(event.pos));
        if layout.powered != powered
            && let Some(new) = level.block_state_id(&with(&text, "powered", if powered { "true" } else { "false" }))
        {
            level.set_block(at(event.pos), new, BlockUpdateFlags::CLIENTS);
        }
    }
}

/// `WhistleExtenderBlock.canSurvive`
fn holds(under: &str) -> bool {
    id_of(under) == ID || id_of(under) == EXTENSION && prop(under, "shape") != Some("single")
}

/// `WhistleExtenderBlock.updateShape`; None: it breaks.
fn updated(text: &str, up: bool, neighbour: &str) -> Option<String> {
    if !up {
        return holds(neighbour).then(|| with(text, "size", prop(neighbour, "size").unwrap_or("medium")));
    }
    Some(match (prop(text, "shape") == Some("double_connected"), id_of(neighbour) == EXTENSION) {
        (false, true) => with(text, "shape", "double_connected"),
        (true, false) => with(text, "shape", "double"),
        _ => text.to_owned(),
    })
}

struct ExtensionPart;

impl BlockPart for ExtensionPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::CanSurvive), Some(HookId::UpdateShape), Some(HookId::CloneItemStack)]
    }

    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let under = level.block_state(below(at(event.pos))).and_then(|s| level.state_string(s))?;
        Some(holds(&under))
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let up = match event.direction {
            Direction::Up => true,
            Direction::Down => false,
            _ => return None,
        };
        let (text, neighbour) = (level.state_string(event.state)?, level.state_string(event.neighbour)?);
        let new = updated(&text, up, &neighbour).unwrap_or_else(|| "minecraft:air".to_owned());
        (new != text).then(|| level.block_state_id(&new))?
    }

    fn clone_item_stack(&self, host: &dyn Host, _: &mut CloneItemStackEvent<'_>) -> Option<ItemStack> {
        crate::make_stack(host, ID, 1)
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    let on_tank: Arc<dyn BlockPart> = Arc::new(OnTankPart);
    for id in [ID, steam_hooks::ID] {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_on_tank", Arc::clone(&on_tank));
    }
    let key = registrar.block_key(EXTENSION);
    registrar.block_part(key, ExtensionPart);
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    /// Another whistle makes it longer.
    Grow,
    /// The wrench changes its size.
    Resize,
    /// The wrench, sneaking, on the upper half of an extension.
    Shorten,
    Dismantle,
}

pub fn classify(text: &str, pos: Pos, held: Option<&str>, sneaking: bool, hit: [f64; 3]) -> Option<Click> {
    let extension = id_of(text) == EXTENSION;
    if !extension && id_of(text) != ID {
        return None;
    }
    match held {
        Some(ID) if !sneaking => Some(Click::Grow),
        Some("create:wrench") if !sneaking => Some(Click::Resize),
        Some("create:wrench") => {
            let low = hit[1] < f64::from(pos[1]) + 0.5;
            Some(if !extension || low || prop(text, "shape") == Some("single") { Click::Dismantle } else { Click::Shorten })
        }
        _ => None,
    }
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, player: u128, click: Click) {
    // `findRoot`
    let mut root = pos;
    while block_string(&*host, level, root).is_some_and(|t| id_of(&t) == EXTENSION) {
        root = below(root);
    }
    match click {
        Click::Dismantle => crate::funnel_hooks::dismantle(host, level, pos, player),
        Click::Shorten => {
            write_state(host, level, pos, &with(text, "shape", "single"));
            // `WRENCH_REMOVE`
            for sound in ["minecraft:entity.item.pickup", "minecraft:block.netherite_block.hit"] {
                let middle = pos.map(|v| f64::from(v) + 0.5);
                let _ = level.play_sound(host, sound, middle, SoundSource::Blocks, 0.25, 0.75);
            }
        }
        Click::Resize => {
            let Some(text) = block_string(&*host, level, root) else { return };
            let Some(layout) = layout_of(&text) else { return };
            if write_state(host, level, root, &with(&text, "size", SIZES[(layout.size + 1) % 3])) {
                // `WRENCH_ROTATE`
                let pitch = state().lock().map_or(1.0, |mut st| unit(&mut st.belt_random)) + 0.5;
                let (sound, middle) = ("minecraft:block.wooden_trapdoor.close", root.map(|v| f64::from(v) + 0.5));
                let _ = level.play_sound(host, sound, middle, SoundSource::Blocks, 0.25, 1.25 * pitch);
            }
        }
        Click::Grow => grow(host, level, root),
    }
}

/// `incrementSize`
fn grow(host: &mut dyn ServerHost, level: LevelRef, root: Pos) {
    let Some(size) = block_string(&*host, level, root).and_then(|t| layout_of(&t)).map(|l| SIZES[l.size]) else {
        return;
    };
    let mut on = above(root);
    for i in 1..=6 {
        let Some(text) = block_string(&*host, level, on) else { return };
        let (new, step) = if id_of(&text) != EXTENSION {
            if !is_replaceable_state(&text) {
                return;
            }
            (format!("{EXTENSION}[shape=single,size={size}]"), i * 2 - 1)
        } else if prop(&text, "shape") == Some("single") {
            (with(&text, "shape", "double"), i * 2)
        } else {
            on = above(on);
            continue;
        };
        write_state(host, level, on, &new);
        let (pitch, middle) = (2.0_f32.powf(-(step as f32) / 12.0), on.map(|v| f64::from(v) + 0.5));
        for (sound, volume) in [("minecraft:block.note_block.xylophone", 0.25), ("minecraft:block.copper.hit", 1.0)] {
            let _ = level.play_sound(host, sound, middle, SoundSource::Blocks, volume, pitch);
        }
        return;
    }
}

/// `addToGoggleTooltip`
pub fn goggles(pitch: usize, translate: impl Fn(&str) -> Option<String>) -> Vec<Vec<(String, u32)>> {
    let notes = translate("create.generic.notes").unwrap_or_else(|| "F#;F;E;D#;D;C#;C;B;A#;A;G#;G".to_owned());
    let line = translate("create.generic.pitch").unwrap_or_else(|| "Pitch: %1$s".to_owned());
    let notes: Vec<_> = notes.split(';').collect();
    vec![vec![(line.replace("%1$s", notes[pitch % notes.len()]), 0xFFFF_FFFF)]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_tells_where_it_sits() {
        let wall = layout_of("create:steam_whistle[facing=west,powered=true,size=large,wall=true]").unwrap();
        assert_eq!(wall, Layout { facing: Dir::West, attached: Dir::West, size: 2, powered: true });
        let floor = layout_of("create:steam_whistle[facing=west,powered=false,size=small,wall=false]").unwrap();
        assert_eq!((floor.attached, floor.size), (Dir::Down, 0));
        assert_eq!(placement(Dir::East, Dir::North), (Dir::West, true));
        assert_eq!(placement(Dir::Up, Dir::North), (Dir::North, false));
        assert_eq!(attached("create:steam_engine[face=ceiling,facing=west]"), Some(Dir::Up));
    }

    #[test]
    fn each_half_extension_lowers_the_pitch() {
        let stack = |shapes: &'static [&str]| {
            pitch([0, 0, 0], |p| shapes.get(p[1] as usize - 1).map(|s| format!("{EXTENSION}[shape={s},size=small]")))
        };
        assert_eq!(stack(&[]), 0);
        assert_eq!(stack(&["single"]), 1);
        assert_eq!(stack(&["double"]), 2);
        assert_eq!(stack(&["double_connected", "double_connected", "single"]), 5);
        let line = goggles(5, |_| None);
        assert_eq!(line[0][0].0, "Pitch: C#");
        assert_eq!(goggles(12, |_| None)[0][0].0, "Pitch: F#");
    }

    #[test]
    fn extensions_follow_their_neighbours() {
        let single = "create:steam_whistle_extension[shape=single,size=small]";
        let double = "create:steam_whistle_extension[shape=double,size=small]";
        let joined = "create:steam_whistle_extension[shape=double_connected,size=small]";
        assert_eq!(updated(double, true, single).as_deref(), Some(joined));
        assert_eq!(updated(joined, true, "minecraft:air").as_deref(), Some(double));
        assert_eq!(updated(single, false, single), None);
        let root = "create:steam_whistle[facing=west,powered=false,size=large,wall=false]";
        let large = "create:steam_whistle_extension[shape=single,size=large]";
        assert_eq!(updated(single, false, root).as_deref(), Some(large));
    }

    #[test]
    fn the_mouth_opens_and_shuts() {
        let layout = Layout { facing: Dir::North, attached: Dir::Down, size: 1, powered: true };
        let mut w = Whistle::new(layout);
        w.animate(true);
        assert_eq!(w.lift(0.0, 1.0), 0.125);
        w.animate(true);
        assert_eq!(w.now, 0.75);
        w.animate(false);
        assert!((w.now - 0.35).abs() < 1e-6);
        w.animate(false);
        assert_eq!(w.lift(3.0, 1.0), 0.0);
    }

    #[test]
    fn clicks() {
        let text = "create:steam_whistle_extension[shape=double,size=small]";
        let on = |held, sneaking, y| classify(text, [0, 0, 0], held, sneaking, [0.5, y, 0.5]);
        assert_eq!(on(Some(ID), false, 0.2), Some(Click::Grow));
        assert_eq!(on(Some(ID), true, 0.2), None);
        assert_eq!(on(Some("create:wrench"), false, 0.2), Some(Click::Resize));
        assert_eq!(on(Some("create:wrench"), true, 0.2), Some(Click::Dismantle));
        assert_eq!(on(Some("create:wrench"), true, 0.8), Some(Click::Shorten));
        assert_eq!(on(None, false, 0.2), None);
    }
}
