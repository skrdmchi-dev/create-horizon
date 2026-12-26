//! Steam Engines and boilers: `SteamEngineBlock`, `SteamEngineBlockEntity`, `PoweredShaftBlock`,
//! `PoweredShaftBlockEntity` and what `BoilerData` does in the world.
use std::collections::{BTreeMap, HashMap};

use mod_api::*;

use crate::belt_hooks::block_string;
use crate::engine::boiler::{self, Boiler};
use crate::engine::fluid_tank::Pos;
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::engine::source_trig::rotate;
use crate::engine::visual::{angle as create_angle, rotation_offset};
use crate::fan_hooks::unit;
use crate::funnels::horizontal_angle;
use crate::tunnels::add;
use crate::whistles::Whistle;
use crate::world_kinetics::{KineticWorld, axis_from_str, dir_from_str};
use crate::{CreateState, is_replaceable_state, state};

pub const ID: &str = "create:steam_engine";
pub const POWERED: &str = "create:powered_shaft";
pub const SHAFT: &str = "create:shaft";
/// `BlockStressValues` capacity of the engine.
const CAPACITY: f32 = 1024.0;
const SIDES: [Dir; 4] = [Dir::South, Dir::West, Dir::North, Dir::East];
pub const JET_FRAMES: usize = 23;
const JET_TICKS: i32 = 21;

pub struct Engine {
    /// From the tank to the shaft.
    pub out: Dir,
    pub facing: Dir,
    pub ccw: bool,
    prev_angle: f32,
}

/// `PoweredShaftBlockEntity`
pub struct Shaft {
    pub engine: Option<Pos>,
    warmup: u8,
    direction: i32,
    efficiency: f32,
}

/// A boiler's gauges.
pub struct Dial {
    was: f32,
    now: f32,
    /// In the order of `SIDES`: something is in front.
    pub hidden: [bool; 4],
}

impl Dial {
    pub fn at(&self, partial: f32) -> f32 {
        self.was + (self.now - self.was) * partial
    }
}

/// `SteamJetParticle`
pub struct Jet {
    pub at: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    age: i32,
}

impl Jet {
    pub fn new(at: [f64; 3], [x, y, z]: [f64; 3], roll: f32) -> Self {
        Jet {
            at,
            yaw: x.atan2(z).to_degrees() as f32 - 180.0,
            pitch: y.atan2(x.hypot(z)).to_degrees() as f32 - 90.0,
            roll,
            age: 0,
        }
    }

    /// `SpriteSet.get(age, lifetime)`
    pub fn frame(&self) -> usize {
        (self.age.clamp(0, JET_TICKS) as usize * (JET_FRAMES - 1)) / JET_TICKS as usize
    }
}

#[derive(Default)]
pub struct Steam {
    pub engines: BTreeMap<Pos, Engine>,
    shafts: BTreeMap<Pos, Shaft>,
    pub dials: HashMap<Pos, Dial>,
    pub jets: Vec<Jet>,
    pub whistles: BTreeMap<Pos, Whistle>,
    /// Sounds of whistles that are gone.
    pub ending: Vec<SoundRef>,
    /// `SoundPool`, one for each side of a boiler: ticks waited, and where from.
    pools: HashMap<(Pos, u8), (u8, Vec<Pos>)>,
    /// Puffs to hear: where, how loud and how high.
    sounds: Vec<(Pos, f32, f32)>,
}

#[derive(Default)]
pub struct Writes {
    /// Shafts to turn into powered ones, and back.
    shafts: Vec<(Pos, &'static str)>,
}

fn back(pos: Pos, out: Dir) -> Pos {
    add(pos, out.opposite().vector())
}

pub fn shaft_pos(pos: Pos, out: Dir) -> Pos {
    add(add(pos, out.vector()), out.vector())
}

/// `getConnectedDirection`, and the block's own facing.
pub fn layout(id: &str, face: Option<&str>, facing: Option<&str>) -> Option<(Dir, Dir)> {
    if id != ID {
        return None;
    }
    let facing = facing.map_or(Dir::North, dir_from_str);
    let out = match face {
        Some("ceiling") => Dir::Down,
        Some("wall") => facing,
        _ => Dir::Up,
    };
    Some((out, facing))
}

pub fn prop<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (_, list) = text.strip_suffix(']')?.split_once('[')?;
    list.split(',').find_map(|p| p.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
}

pub fn id_of(text: &str) -> &str {
    text.split('[').next().unwrap_or(text)
}

pub fn layout_of(text: &str) -> Option<(Dir, Dir)> {
    layout(id_of(text), prop(text, "face"), prop(text, "facing"))
}

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, id: &str, engine: Option<(Dir, Dir)>) {
    let steam = &mut st.storage.steam;
    match engine {
        Some((out, facing)) => {
            let e = steam.engines.entry(pos).or_insert(Engine { out, facing, ccw: false, prev_angle: 0.0 });
            (e.out, e.facing) = (out, facing);
        }
        None => {
            steam.engines.remove(&pos);
        }
    }
    if id != POWERED {
        steam.shafts.remove(&pos);
    } else {
        steam.shafts.entry(pos).or_insert(Shaft { engine: None, warmup: 3, direction: 1, efficiency: 0.0 });
    }
}

/// `BoilerHeater.findHeat`
fn heat_of(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<i32> {
    let block = level.block_state(host, pos)?;
    let text = host.block_state_string(block)?;
    if id_of(&text) == "create:blaze_burner" {
        return boiler::burner_heat(prop(&text, "blaze").unwrap_or("none"));
    }
    if host.block_in_tag(block.block(), "create:passive_boiler_heaters") != Some(true) {
        return None;
    }
    // `isNotUnheated`
    let out = id_of(&text).ends_with("campfire") && prop(&text, "lit") == Some("false");
    (!out).then_some(0)
}

/// `updateOcclusion`: whether anything is in front of the gauge on each side.
fn hidden(host: &dyn Host, level: LevelRef, root: Pos, width: i32) -> [bool; 4] {
    let half = f64::from(width) / 2.0;
    SIDES.map(|side| {
        let out = side.vector().map(f64::from);
        let mut area = [0.0; 6];
        for i in 0..3 {
            let (middle, reach) = match i {
                1 => (0.5, 0.375),
                _ => (half + out[i] * (half + 0.25), if out[i] == 0.0 { 0.625 } else { 0.125 }),
            };
            area[i] = f64::from(root[i]) + middle - reach;
            area[i + 3] = f64::from(root[i]) + middle + reach;
        }
        level.has_collisions(host, area) == Some(true)
    })
}

/// `getTargetAngle` in degrees: how far the crank of an engine that points `out` has turned.
pub fn crank_angle(time: f64, rpm: f32, shaft: Pos, axis: Axis, out: Dir) -> Option<f32> {
    if axis == out.axis() {
        return None;
    }
    let mut angle = shaft_angle(time, rpm, shaft, axis);
    let positive = matches!(out, Dir::Up | Dir::South | Dir::East);
    if axis != Axis::Y && ((out.axis() == Axis::X) ^ positive) {
        angle = -angle;
    }
    if axis == Axis::X && out == Dir::Down {
        angle = -angle;
    }
    Some(angle)
}

/// `PoweredShaftBlockEntity.getRotationAngleOffset` turns every other one half way round.
pub fn shaft_angle(time: f64, rpm: f32, pos: Pos, axis: Axis) -> f32 {
    let half = if pos[axis.index()] % 2 == 0 { 180.0 } else { 0.0 };
    create_angle(time, rpm, rotation_offset(pos, axis, false) + half)
}

/// `spawnParticles`: whether the crank just passed the point where steam goes out.
fn puffs(angle: f32, before: &mut f32) -> bool {
    let angle = (angle + if angle < 0.0 { -180.0 + 75.0 } else { 360.0 - 75.0 }) % 360.0;
    let passed = if angle >= 0.0 {
        *before > 180.0 && angle < 180.0
    } else {
        *before < -180.0 && angle > -180.0
    };
    *before = angle;
    passed
}

pub fn vertical_angle(out: Dir) -> f32 {
    match out {
        Dir::Up => -90.0,
        Dir::Down => 90.0,
        _ => 0.0,
    }
}

fn jet(pos: Pos, out: Dir, mut random: impl FnMut() -> f32) -> Jet {
    let mut side = [0, 1].map(|_| f64::from(random()) - 0.5);
    let far = side[0].hypot(side[1]);
    side = if far < 1e-4 { [0.0; 2] } else { side.map(|v| v / far * 0.5) };
    let offset = rotate([side[0], side[1], 1.0], vertical_angle(out), Axis::X);
    let offset = rotate(offset, horizontal_angle(out), Axis::Y);
    let ahead = out.vector().map(f64::from);
    Jet::new(
        std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + offset[i] * 0.5),
        std::array::from_fn(|i| offset[i] - ahead[i] * 0.75),
        random() * 180.0,
    )
}

/// `PoweredShaftBlock.stillValid`, asked of the world: our records may not be complete yet.
fn still_valid(host: &dyn Host, level: LevelRef, pos: Pos, axis: Axis) -> bool {
    Dir::ALL.into_iter().filter(|d| d.axis() != axis).any(|d| {
        let at = shaft_pos(pos, d);
        match block_string(host, level, at) {
            Some(text) => layout_of(&text).is_some_and(|(out, _)| out == d.opposite()),
            None => true,
        }
    })
}

pub fn tick(host: &dyn Host, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    let tick = st.tick_counter;
    let CreateState { storage, kinetics, belt_random, .. } = st;
    let (steam, tanks) = (&mut storage.steam, &mut storage.tanks);

    // `BoilerData.evaluate`
    let mut engines: BTreeMap<Pos, (u32, u32)> = BTreeMap::new();
    for (&pos, engine) in &steam.engines {
        if let Some(root) = tanks.controller(back(pos, engine.out)) {
            engines.entry(root).or_default().0 += 1;
        }
    }
    for (&pos, whistle) in &steam.whistles {
        if let Some(root) = tanks.controller(add(pos, whistle.layout.attached.vector())) {
            engines.entry(root).or_default().1 += 1;
        }
    }
    tanks.set_engines(&engines);
    steam.dials.retain(|pos, _| engines.contains_key(pos));
    for &root in engines.keys() {
        let Some((boiler, width, height, creative)) = tanks.boiler_mut(root) else { continue };
        let dial = steam.dials.entry(root).or_insert(Dial { was: 0.0, now: 0.0, hidden: [true; 4] });
        if tick % 5 == 0 {
            let below = (0..width * width).map(|i| [root[0] + i / width, root[1] - 1, root[2] + i % width]);
            boiler.warm(below.map(|p| heat_of(host, level, p)));
        }
        if tick % 10 == 0 {
            dial.hidden = hidden(host, level, root, width);
        }
        boiler.sample(creative);
        dial.was = dial.now;
        dial.now += (boiler.gauge(width * width * height) - dial.now) * 0.125;
    }

    let Steam { engines, shafts, jets, pools, sounds, .. } = steam;
    let time = level.game_time(host).unwrap_or(0) as f64;
    jets.retain_mut(|jet| {
        jet.age += 1;
        jet.age <= JET_TICKS
    });
    for (&pos, engine) in engines.iter_mut() {
        let at = shaft_pos(pos, engine.out);
        let Some(rec) = kinetics.nodes.get(&at) else { continue };
        let (axis, rpm, source) = (rec.axis, rec.rpm, rec.source_rpm);
        if axis == engine.out.axis() {
            continue;
        }
        if rec.block_id == SHAFT {
            writes.shafts.push((at, POWERED));
        }
        let Some(shaft) = shafts.get_mut(&at) else { continue };
        if shaft.warmup > 0 || shaft.engine.is_some_and(|p| p != pos) {
            continue;
        }
        // `getTank`, and `isValid`: a creative tank makes a boiler, but no engine runs on it.
        let tank = back(pos, engine.out);
        let whole = tanks.tank(tank).filter(|_| tanks.get(tank).is_some_and(|p| !p.creative));
        let Some((root, whole)) = whole else {
            if shaft.engine == Some(pos) {
                (shaft.direction, shaft.efficiency) = (0, 0.0);
            }
            continue;
        };
        let efficiency = whole.boiler.efficiency(whole.width * whole.width * whole.height);
        let facing = if engine.out.axis() == Axis::Y { engine.facing } else { engine.out };
        let name = axis.name().chars().next().unwrap_or('y');
        let way = |ccw| boiler::direction(facing.vector(), name, efficiency, ccw);
        // Another generator that already turns the shaft decides which way.
        if driven_by_others(rpm, source) && (rpm > 0.0) != (way(engine.ccw) > 0) {
            engine.ccw = !engine.ccw;
        }
        *shaft = Shaft { engine: Some(pos), warmup: 0, direction: way(engine.ccw), efficiency };

        if efficiency == 0.0 || rpm == 0.0 {
            continue;
        }
        let Some(angle) = crank_angle(time, rpm, at, axis, engine.out) else { continue };
        if puffs(angle, &mut engine.prev_angle) {
            pools.entry((root, engine.out as u8)).or_default().1.push(pos);
            jets.push(jet(pos, engine.out, || unit(belt_random)));
        }
    }

    for (&at, shaft) in shafts.iter_mut() {
        shaft.warmup = shaft.warmup.saturating_sub(1);
        let points = |p: &Pos| engines.get(p).is_some_and(|e| shaft_pos(*p, e.out) == at);
        if shaft.engine.is_some_and(|p| !points(&p)) {
            *shaft = Shaft { engine: None, warmup: 0, direction: 0, efficiency: 0.0 };
        }
        let (rpm, capacity) = boiler::output(shaft.direction, shaft.efficiency, CAPACITY);
        kinetics.set_engine_output(at, rpm, capacity);
        if shaft.engine.is_none()
            && let Some(axis) = kinetics.nodes.get(&at).map(|n| n.axis)
            && !still_valid(host, level, at, axis)
        {
            writes.shafts.push((at, SHAFT));
        }
    }

    // `SoundPool.play`
    pools.retain(|(root, _), (waited, queue)| {
        *waited += 1;
        if *waited < 2 {
            return true;
        }
        let engines = tanks.tank(*root).map_or(0, |(_, t)| t.boiler.engines);
        let volume = 3.0 / (engines / 6).max(2) as f32;
        for _ in 0..4 {
            if queue.is_empty() {
                break;
            }
            let pick = (unit(belt_random) * queue.len() as f32) as usize;
            let at = queue.swap_remove(pick.min(queue.len() - 1));
            sounds.push((at, volume, 1.18 - unit(belt_random) * 0.25));
        }
        false
    });
}

/// `KineticBlockEntity.hasSource` for a shaft that is a generator itself: a faster one drives it.
fn driven_by_others(rpm: f32, source: f32) -> bool {
    rpm != 0.0 && (source == 0.0 || rpm.abs() > source.abs())
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: Writes) {
    for (pos, to) in writes.shafts {
        let from = if to == POWERED { SHAFT } else { POWERED };
        let Some(text) = block_string(&*host, level, pos).filter(|s| id_of(s) == from) else { continue };
        crate::belt_hooks::set_state(host, level, pos, &text.replacen(from, to, 1));
    }
}

/// The puffs of steam, which every player hears for themself.
pub fn client_tick(host: &mut dyn ClientHost) {
    let sounds = {
        let Ok(mut st) = state().lock() else { return };
        std::mem::take(&mut st.storage.steam.sounds)
    };
    for (pos, volume, pitch) in sounds {
        let hiss = SoundPlay::at("minecraft:block.candle.extinguish", SoundSource::Blocks, pos.map(f64::from))
            .with_volume(volume)
            .with_pitch(pitch);
        let _ = host.play_local_sound(&hiss, 0);
        let middle = pos.map(|v| f64::from(v) + 0.5);
        let steam = SoundPlay::at("create:steam", SoundSource::Neutral, middle)
            .with_volume(volume / 16.0)
            .with_pitch(0.8);
        let _ = host.play_local_sound(&steam, 0);
    }
}

// ---------------------------------------------------------------------------------------------
// Placing and clicking
// ---------------------------------------------------------------------------------------------

/// `FaceAttachedHorizontalDirectionalBlock.getStateForPlacement`: `face` and `facing`.
/// `tank` tells whether there is one on that side.
pub fn placement(looks: [Dir; 6], horizontal: Dir, clicked: Dir, tank: impl Fn(Dir) -> bool) -> Option<(&'static str, Dir)> {
    let to = std::iter::once(clicked.opposite()).chain(looks).find(|&d| tank(d))?;
    Some(match to {
        Dir::Up => ("ceiling", horizontal),
        Dir::Down => ("floor", horizontal),
        side => ("wall", side.opposite()),
    })
}

/// `PlacementHelper.getOffset`: where the shaft in hand goes, and its axis.
pub fn next_shaft(
    host: &dyn Host,
    level: LevelRef,
    text: &str,
    pos: Pos,
    [yaw, pitch]: [f32; 2],
) -> Option<(Pos, Axis, bool)> {
    let (out, _) = layout_of(text)?;
    let at = shaft_pos(pos, out);
    let there = block_string(host, level, at).filter(|s| is_replaceable_state(s))?;
    let looks = crate::packager_hooks::ordered_by_nearest(yaw, pitch);
    let axis = looks.into_iter().map(Dir::axis).find(|a| *a != out.axis())?;
    Some((at, axis, there.starts_with("minecraft:water[level=0")))
}

/// True: it was placed.
pub fn place_shaft(host: &mut dyn ServerHost, level: LevelRef, text: &str, pos: Pos, player: u128) -> bool {
    let Some(turn) = host.player(player).and_then(|p| p.entity().rotation(&*host)) else { return false };
    let Some((at, axis, wet)) = next_shaft(&*host, level, text, pos, turn) else { return false };
    let shaft = format!("{POWERED}[axis={},waterlogged={wet}]", axis.name());
    if !crate::belt_hooks::set_state(host, level, at, &shaft) {
        return false;
    }
    crate::consume_held_in_survival(host, player, SHAFT);
    let middle = at.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, "minecraft:block.stone.place", middle, SoundSource::Blocks, 1.0, 0.8);
    true
}

/// `SteamEngineValueBox`: the middle of the box and its turns about Y, X and Y again.
pub fn slot(out: Dir, facing: Dir, side: Dir) -> Option<([f32; 3], [f32; 3])> {
    if out.axis() == side.axis() {
        return None;
    }
    // `recessed`: only the two sides beside the crank.
    let beside = match out.axis() {
        Axis::Y => facing.axis() != side.axis(),
        _ => side.axis() != Axis::Y,
    };
    if !beside {
        return None;
    }
    let (o, s) = (out.vector(), side.vector());
    let middle = std::array::from_fn(|i| 0.5 + (s[i] as f32 * 6.5 + o[i] as f32) / 16.0);
    let turns = if out.axis() == Axis::Y {
        [horizontal_angle(side) + 180.0, 0.0, 0.0]
    } else {
        // `Pointing.getXRotation` of the side: it faces away from the engine.
        let right = (horizontal_angle(side) - horizontal_angle(out)).rem_euclid(360.0) == 270.0;
        [horizontal_angle(out), 90.0, if right { 90.0 } else { 270.0 }]
    };
    Some((middle, turns))
}

fn on_slot(text: &str, pos: Pos, side: Dir, hit: [f64; 3]) -> Option<(Dir, Dir)> {
    let (out, facing) = layout_of(text)?;
    let (middle, _) = slot(out, facing, side)?;
    let far: f64 = (0..3).map(|i| (hit[i] - f64::from(pos[i]) - f64::from(middle[i])).powi(2)).sum();
    (far.sqrt() < 0.25).then_some((out, facing))
}

/// `onlyActiveWhen`: not while another generator turns the shaft.
pub fn slot_active(steam: &Steam, kinetics: &KineticWorld, pos: Pos) -> bool {
    let Some(engine) = steam.engines.get(&pos) else { return false };
    let shaft = kinetics.nodes.get(&shaft_pos(pos, engine.out)).filter(|r| r.block_id == POWERED);
    shaft.is_none_or(|r| !driven_by_others(r.rpm, r.source_rpm))
}

/// The engine whose value box is under the crosshair: where, `out`, `facing` and the side.
pub fn aimed_slot(host: &dyn ClientHost) -> Option<(Pos, Dir, Dir, Dir)> {
    let CrosshairTarget::Block { pos, hit, state, .. } = crate::contraptions::crosshair(host)? else {
        return None;
    };
    let text = host.block_state_string(state).filter(|s| id_of(s) == ID)?;
    let (pos, side) = ([pos.x, pos.y, pos.z], Dir::from_vector(hit.face)?);
    let (out, facing) = on_slot(&text, pos, side, hit.point)?;
    Some((pos, out, facing, side))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    /// The value box with the direction.
    Direction,
    Shaft,
}

pub fn classify(text: &str, pos: Pos, held: Option<&str>, sneaking: bool, side: Dir, hit: [f64; 3]) -> Option<Click> {
    if sneaking || id_of(text) != ID {
        return None;
    }
    let active = || state().lock().is_ok_and(|st| slot_active(&st.storage.steam, &st.kinetics, pos));
    if held != Some("create:wrench") && on_slot(text, pos, side, hit).is_some() && active() {
        return Some(Click::Direction);
    }
    (held == Some(SHAFT)).then_some(Click::Shaft)
}

/// `PoweredShaftBlock.getCloneItemStack`
struct PoweredShaftPart;

impl BlockPart for PoweredShaftPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::CloneItemStack)]
    }

    fn clone_item_stack(&self, host: &dyn Host, _: &mut CloneItemStackEvent<'_>) -> Option<ItemStack> {
        crate::make_stack(host, SHAFT, 1)
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    let key = registrar.block_key(POWERED);
    registrar.block_part(key, PoweredShaftPart);
}

// ---------------------------------------------------------------------------------------------
// Goggles
// ---------------------------------------------------------------------------------------------

/// `LangNumberFormat`: at most two decimals.
pub fn number(value: f32) -> String {
    let rounded = (f64::from(value) * 100.0).round() / 100.0;
    let mut text = format!("{rounded:.2}");
    text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    let whole = text.find('.').unwrap_or(text.len());
    for i in (1..whole).rev().filter(|i| (whole - i) % 3 == 0) {
        text.insert(i, ',');
    }
    text
}

/// `BoilerData.addToGoggleTooltip`
pub fn goggles(boiler: &Boiler, size: i32) -> Vec<Vec<(String, u32)>> {
    const WHITE: u32 = 0xFFFF_FFFF;
    const GRAY: u32 = 0xFFAA_AAAA;
    const DARK_GRAY: u32 = 0xFF55_5555;
    const GREEN: u32 = 0xFF55_FF55;
    const DARK_GREEN: u32 = 0xFF00_AA00;
    const DARK_RED: u32 = 0xFFAA_0000;
    let text = |s: &str, color| (s.to_owned(), color);
    let level = boiler.level(size);
    let status = match level {
        _ if boiler.is_passive(size) => "Passive".to_owned(),
        0 => "Idle".to_owned(),
        boiler::MAX_LEVEL => "Max".to_owned(),
        n => format!("Lvl {n}"),
    };
    let heat = if boiler.passive { 1 } else { boiler.heat };
    let (room, water) = (Boiler::for_size(size), boiler.for_water());
    let mut lines = vec![vec![text("Boiler Status:  ", WHITE), (status, GREEN)]];
    for (label, dots, value) in [("Size", "....... ", room), ("Water", "... ", water), ("Heat", "...... ", heat)] {
        let mut line = vec![(format!(" {label}"), GRAY), text(dots, DARK_GRAY)];
        let colors = [DARK_GREEN, GREEN, DARK_GREEN, DARK_RED, DARK_GRAY];
        let runs = boiler.bars(size, value).into_iter().zip(colors).filter(|(n, _)| *n > 0);
        line.extend(runs.map(|(n, color)| ("|".repeat(n as usize), color)));
        lines.push(line);
    }
    if boiler.engines == 0 {
        return lines;
    }
    lines.push(Vec::new());
    if room > 0 && water == 0 && heat > 0 {
        lines.push(vec![text("Water input rate", GRAY)]);
        lines.push(vec![
            (format!(" {}mB", number(boiler.supply)), 0xFF55_55FF),
            text(" / ", GRAY),
            text("10mB per Tick", DARK_GRAY),
        ]);
        return lines;
    }
    let total = boiler.efficiency(size) * 16.0 * level.max(boiler.engines as i32) as f32 * CAPACITY;
    let via = if boiler.engines == 1 { " via 1 engine".to_owned() } else { format!(" via {} engines", boiler.engines) };
    lines.push(vec![text("Kinetic Stress Capacity:", GRAY)]);
    lines.push(vec![(format!(" {}su", number(total)), 0xFF55_FFFF), (via, DARK_GRAY)]);
    lines
}

/// The axis of a shaft's state string.
pub fn axis_of(text: &str) -> Axis {
    prop(text, "axis").map_or(Axis::Y, axis_from_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_points_away_from_the_tank() {
        let at = |face, facing| layout_of(&format!("{ID}[face={face},facing={facing},waterlogged=false]"));
        assert_eq!(at("floor", "east"), Some((Dir::Up, Dir::East)));
        assert_eq!(at("ceiling", "east"), Some((Dir::Down, Dir::East)));
        assert_eq!(at("wall", "west"), Some((Dir::West, Dir::West)));
        assert_eq!(layout_of("create:shaft[axis=x]"), None);
        assert_eq!(shaft_pos([0, 5, 0], Dir::West), [-2, 5, 0]);
    }

    #[test]
    fn it_only_goes_on_a_tank() {
        let looks = [Dir::North, Dir::Down, Dir::West, Dir::East, Dir::Up, Dir::South];
        assert_eq!(placement(looks, Dir::North, Dir::Up, |d| d == Dir::Down), Some(("floor", Dir::North)));
        assert_eq!(placement(looks, Dir::North, Dir::South, |d| d == Dir::North), Some(("wall", Dir::South)));
        assert_eq!(placement(looks, Dir::North, Dir::Down, |d| d == Dir::Up), Some(("ceiling", Dir::North)));
        assert_eq!(placement(looks, Dir::North, Dir::Up, |_| false), None);
    }

    #[test]
    fn steam_goes_out_once_a_turn() {
        for step in [7.0f32, -7.0] {
            let mut before = 0.0;
            let mut count = 0;
            for i in 0..(360 * 5 / 7) {
                count += u32::from(puffs((i as f32 * step) % 360.0, &mut before));
            }
            assert!((4..=5).contains(&count), "{count} puffs going {step}");
        }
    }

    #[test]
    fn the_box_is_beside_the_crank() {
        assert!(slot(Dir::Up, Dir::North, Dir::North).is_none());
        assert!(slot(Dir::South, Dir::South, Dir::Up).is_none());
        let (middle, _) = slot(Dir::Up, Dir::North, Dir::East).unwrap();
        assert_eq!(middle, [0.5 + 6.5 / 16.0, 0.5 + 1.0 / 16.0, 0.5]);
        assert_eq!(slot(Dir::South, Dir::South, Dir::West).unwrap().1, [0.0, 90.0, 90.0]);
        assert_eq!(slot(Dir::South, Dir::South, Dir::East).unwrap().1, [0.0, 90.0, 270.0]);
    }

    #[test]
    fn the_jet_blows_away_from_the_tank() {
        for out in Dir::ALL {
            let j = jet([0; 3], out, || 0.3);
            let o = out.vector().map(f64::from);
            let ahead: f64 = (0..3).map(|i| (j.at[i] - 0.5) * o[i]).sum();
            assert!((ahead - 0.5).abs() < 1e-3, "{out:?} {ahead}");
        }
    }

    #[test]
    fn goggles_tell_what_is_missing() {
        let mut b = Boiler::restore(0.0, 1, false, 1);
        let all = |b: &Boiler| goggles(b, 4).iter().map(|l| l.iter().map(|t| t.0.as_str()).collect::<String>()).collect::<Vec<_>>();
        assert_eq!(all(&b)[0], "Boiler Status:  Idle");
        assert_eq!(all(&b)[6], " 0mB / 10mB per Tick");
        b.supply = 10.0;
        assert_eq!(all(&b)[0], "Boiler Status:  Lvl 1");
        assert_eq!(all(&b)[6], " 16,384su via 1 engine");
        (b.engines, b.whistles) = (0, 1);
        assert_eq!(all(&b).len(), 4, "a whistle alone gives no stress");
        assert_eq!(number(5.4), "5.4");
        assert_eq!(number(1234567.0), "1,234,567");
    }
}
