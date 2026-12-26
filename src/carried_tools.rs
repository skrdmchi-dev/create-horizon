//! Drills, Saws, Harvesters, Ploughs and Deployers that work while a structure carries them:
//! `AbstractContraptionEntity.tickActors`, `BlockBreakingMovementBehaviour` and what each tool
//! makes of it. Create keeps a `MovementContext` for every tool; here it is an [`Actor`].
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};

use mod_api::*;

use crate::contraptions::{Bodies, Body, Held, Owner, id_of, prop};
use crate::engine::contraption::actors::breaking::{BreakState, Breaker, ContraptionKind, Step, Target, contact_damage};
use crate::engine::contraption::actors::harvester::{self, Age, Blade, LootTool, Plant, Replacement, Rules};
use crate::engine::contraption::actors::{self, MotionState, MotionTracker, Sample, Spin, Tool, points_backwards};
use crate::engine::contraption::collider::Place;
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::persistence as nbt;
use crate::tunnels::add;
use crate::deployer_hooks::{self, DeployerState, Go, Striker};
use crate::engine::deployer::{self, Aim, Mode};
use crate::{CreateState, drill, make_stack, replace_prop_in_state_str as with, saw, state};

pub const HARVESTER: &str = "create:mechanical_harvester";
pub const PLOUGH: &str = "create:mechanical_plough";

/// `NEXT_BREAKER_ID`, clear of the numbers of the machines that stand still.
static NEXT_BREAKER: AtomicI32 = AtomicI32::new(-0x4000_0001);

/// Ticks a tool on the axis of a bearing waits between two visits.
const STATIONARY_TICKS: i32 = 20;
/// Ticks it waits for the next falling block.
const FALLING_TICKS: i32 = 10;

pub fn tool_of(state: &str) -> Option<(Tool, Dir)> {
    let tool = match id_of(state) {
        drill::ID => Tool::Drill,
        saw::ID => Tool::Saw,
        HARVESTER => Tool::Harvester,
        PLOUGH => Tool::Plough,
        deployer_hooks::ID => Tool::Deployer,
        _ => return None,
    };
    Some((tool, crate::contraptions::facing_of(state)?))
}

/// The way a Harvester that stands in the world looks.
pub fn harvester_facing(id: &str, facing: Option<&str>) -> Option<Dir> {
    (id == HARVESTER).then(|| crate::dir_from_str(facing.unwrap_or("north")))
}

/// A tool of a moving structure.
#[derive(Clone, Copy, Debug)]
pub struct Actor {
    at: Pos,
    tool: Tool,
    facing: Dir,
    breaker_id: i32,
    tracker: MotionTracker,
    breaker: Breaker,
    /// `WaitingTicks` and `LastPos`.
    waiting: Option<(i32, Pos)>,
    /// `StationaryTimer`
    timer: i32,
    /// Whether it ever had to wait there.
    stationary: bool,
    blade: Blade,
    spin: Spin,
    /// `blockBreakingProgress` of a Deployer, and the ticks until its next blow.
    punching: Option<(Pos, f32)>,
    retry: Option<i32>,
}

/// How the machine of a carried tool is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub angle: f32,
    /// Whether the blade of a saw runs.
    pub cutting: bool,
    /// Of a Deployer.
    pub arm: Option<Arm>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arm {
    position: Option<[f64; 3]>,
    motion: [f64; 3],
    idle: bool,
}

impl Arm {
    pub fn extension(self, time: f32, partial: f32) -> f32 {
        deployer::moving_extension(self.position, self.motion, self.idle, false, time, partial)
    }
}

/// All the tools of a structure.
#[derive(Clone, Debug, Default)]
pub struct Tools {
    actors: Vec<Actor>,
    /// `Contraption.stalled`: one busy tool holds up everything.
    pub stalled: bool,
    /// Cracks of blocks that nothing breaks any longer.
    loose: Vec<(i32, Pos)>,
}

/// What a tool drops goes into the structure's chests, or flies off.
#[derive(Clone, Copy, Debug)]
struct Source {
    owner: Owner,
    point: [f64; 3],
    motion: [f64; 3],
    relative: [f64; 3],
}

#[derive(Debug)]
enum Work {
    Crack(i32, Pos, i32),
    /// The hit sound of a block.
    Hit(String, Pos),
    /// `damageEntities`
    Contact(Tool, Pos, Source),
    Till(Pos),
    Harvest(Pos, Source),
    Break { tool: Tool, from: Pos, target: Pos, name: String, source: Source },
}

#[derive(Default)]
pub struct Writes(Vec<Work>);

impl Actor {
    fn new(at: Pos, tool: Tool, facing: Dir) -> Self {
        Self {
            at,
            tool,
            facing,
            breaker_id: NEXT_BREAKER.fetch_sub(1, Ordering::Relaxed),
            tracker: MotionTracker::default(),
            breaker: Breaker::default(),
            waiting: None,
            timer: 0,
            stationary: false,
            blade: Blade::default(),
            spin: Spin::default(),
            punching: None,
            retry: None,
        }
    }

    /// `MovementContext.stall`
    fn stalled(&self) -> bool {
        self.breaker.stalled() || self.waiting.is_some() || self.punching.is_some()
    }

    fn backwards(&self) -> bool {
        points_backwards(self.tracker.state().relative_motion, self.facing)
    }

    /// Where it works, and the new cell it reached. None while it goes backwards.
    /// `turning` is the way a bearing looks and how far it turned in the last tick.
    fn follow(&mut self, place: Place, turning: Option<(Dir, f32)>) -> Option<([f64; 3], Option<Pos>)> {
        let point = place.to_world(self.tool.active_point(self.at, self.facing));
        let stalled = self.stalled();
        let sample = Sample {
            position: point,
            facing: self.facing,
            stalled,
            disabled: false,
            allow_stationary_first_visit: false,
        };
        // Only a Deployer works backwards as well.
        let always = self.tool == Tool::Deployer;
        let moved = if always {
            deployer::track_actor(&mut self.tracker, sample, |m| m, |m| place.unrotate(m))
        } else {
            self.tracker.sample(sample, |m| m, |m| place.unrotate(m))
        };
        let axis = turning.filter(|(way, _)| {
            !stalled
                && moved.visit.is_none()
                && way.axis() == self.facing.axis()
                && (0..3).all(|i| i == way.axis().index() || self.at[i] == 0)
        });
        let Some((way, degrees)) = axis else {
            return moved.active.then_some((point, moved.visit));
        };
        // `ControlledContraptionEntity.shouldActorTrigger`: in the middle of a bearing's structure
        // it goes nowhere, and has another go now and then.
        let motion = way.vector().map(|v| f64::from(v) * f64::from(degrees) / 360.0);
        let mut now = self.tracker.state();
        (now.motion, now.relative_motion) = (motion, motion);
        self.stationary = true;
        let due = self.timer <= 0;
        self.timer = if due { STATIONARY_TICKS } else { self.timer - 1 };
        let active = always || !points_backwards(motion, self.facing);
        now.first_movement &= !(due && active);
        self.tracker = MotionTracker::restore(now).unwrap_or(self.tracker);
        active.then(|| (point, due.then(|| point.map(|v| v.floor() as i32))))
    }

    /// `visitNewPosition`
    fn visit(&mut self, host: &dyn Host, level: LevelRef, place: Place, cell: Pos, source: Source, writes: &mut Writes) {
        if self.tool == Tool::Harvester {
            writes.0.push(Work::Harvest(cell, source));
            return;
        }
        let Some(block) = level.block_state(host, cell) else { return };
        if host.block_states().is_redstone_conductor(block) != Some(true) {
            writes.0.push(Work::Contact(self.tool, cell, source));
        }
        self.breaker.visit(cell, target(host, level, self.tool, cell));
        match self.tool {
            Tool::Saw if actors::saw::vertical(place.rotate(self.facing.vector().map(f64::from))) => {
                self.breaker.forget_target();
            }
            Tool::Plough => writes.0.push(Work::Till(cell)),
            _ => {}
        }
    }

    /// `BlockBreakingMovementBehaviour.tick`
    fn work(&mut self, host: &dyn Host, level: LevelRef, place: Place, source: Source, writes: &mut Writes) {
        let step = self.breaker.tick(source.relative, source.motion, ContraptionKind::Other, |p| {
            target(host, level, self.tool, p)
        });
        let text = |p: Pos| level.block_state(host, p).and_then(|b| host.block_state_string(b)).unwrap_or_default();
        let hit = |p: Pos| {
            let sound = level.block_state(host, p).and_then(|b| host.block_states().sound(b));
            sound.map(|s| Work::Hit(s.hit.to_string(), p))
        };
        match step {
            Step::Idle => {}
            Step::Clear { position } => writes.0.push(Work::Crack(self.breaker_id, position, -1)),
            Step::Hit { position, progress } => {
                writes.0.extend(hit(position));
                writes.0.push(Work::Crack(self.breaker_id, position, i32::from(progress)));
            }
            Step::Finish { position } => {
                writes.0.extend(hit(position));
                writes.0.push(Work::Crack(self.breaker_id, position, -1));
                // Falling blocks break from top to bottom.
                let mut top = position;
                while is_falling(id_of(&text(add(top, Dir::Up.vector())))) {
                    top = add(top, Dir::Up.vector());
                }
                let name = text(top);
                if self.tool != Tool::Saw && is_falling(id_of(&name)) {
                    self.waiting = Some((FALLING_TICKS, position));
                }
                writes.0.push(Work::Break { tool: self.tool, from: position, target: top, name, source });
            }
        }
        match self.waiting {
            Some((left, last)) if left > 0 => self.waiting = Some((left - 1, last)),
            Some((_, last)) => {
                self.waiting = None;
                self.visit(host, level, place, last, source, writes);
            }
            None => {}
        }
    }

    /// `HarvesterActorVisual.tick` and `DrillActorVisual.tick`
    fn animate(&mut self, stalled: bool) {
        let motion = self.tracker.state().motion;
        let speed = motion.iter().map(|v| v * v).sum::<f64>().sqrt();
        let backwards = self.backwards();
        self.blade.tick(speed, !stalled && !backwards);
        self.spin.advance(if backwards { 0.0 } else { actors::animation_speed(speed, stalled) / 20.0 });
    }

    fn look(&self, place: Place, stalled: bool, partial: f32) -> Look {
        let motion = self.tracker.state().motion;
        let speed = motion.iter().map(|v| v * v).sum::<f64>().sqrt();
        let level = !actors::saw::vertical(place.rotate(self.facing.vector().map(f64::from)));
        Look {
            angle: if self.tool == Tool::Harvester { self.blade.angle(partial) } else { self.spin.angle(partial) },
            // `SawRenderer.renderInContraption`
            cutting: if stalled { level } else { !self.backwards() && actors::animation_speed(speed, false) != 0.0 },
            arm: (self.tool == Tool::Deployer).then(|| Arm {
                position: self.tracker.state().position,
                motion,
                idle: stalled || self.stationary,
            }),
        }
    }

    fn write(&self) -> Compound {
        let mut c = Compound::new();
        nbt::put(&mut c, "Pos", Tag::IntArray(self.at.to_vec()));
        let moving = self.tracker.state();
        let vector = |v: [f64; 3]| Tag::List(v.map(|v| Tag::Double(v.to_bits())).to_vec());
        if let Some(position) = moving.position {
            nbt::put(&mut c, "Position", vector(position));
        }
        nbt::put(&mut c, "Motion", vector(moving.motion));
        nbt::put(&mut c, "RelativeMotion", vector(moving.relative_motion));
        nbt::put_bool(&mut c, "FirstMovement", moving.first_movement);
        if self.stationary {
            nbt::put_int(&mut c, "StationaryTimer", self.timer);
        }
        if let Some(retry) = self.retry {
            nbt::put_int(&mut c, "Timer", retry);
        }
        let breaking = self.breaker.state();
        if let Some(target) = breaking.target {
            nbt::put(&mut c, "BreakingPos", Tag::IntArray(target.to_vec()));
            nbt::put_int(&mut c, "Progress", i32::from(breaking.progress));
            nbt::put_int(&mut c, "TicksUntilNextProgress", breaking.ticks_until_progress);
            nbt::put_bool(&mut c, "Stall", breaking.stalled);
        }
        if let Some((left, last)) = self.waiting {
            nbt::put_int(&mut c, "WaitingTicks", left);
            nbt::put(&mut c, "LastPos", Tag::IntArray(last.to_vec()));
        }
        c
    }

    fn restore(&mut self, c: &Compound) {
        let vector = |key| match nbt::get(c, key) {
            Some(Tag::List(list)) => {
                let numbers = list.iter().filter_map(|t| match t {
                    Tag::Double(bits) => Some(f64::from_bits(*bits)),
                    _ => None,
                });
                <[f64; 3]>::try_from(numbers.collect::<Vec<_>>()).ok()
            }
            _ => None,
        };
        let cell = |key| match nbt::get(c, key) {
            Some(Tag::IntArray(at)) => Pos::try_from(at.as_slice()).ok(),
            _ => None,
        };
        let int = |key| nbt::int(c, key).unwrap_or(0).max(0);
        let moving = MotionState {
            position: vector("Position"),
            motion: vector("Motion").unwrap_or_default(),
            relative_motion: vector("RelativeMotion").unwrap_or_default(),
            first_movement: nbt::flag(c, "FirstMovement"),
        };
        self.tracker = MotionTracker::restore(moving).unwrap_or_default();
        self.timer = int("StationaryTimer");
        self.stationary = nbt::get(c, "StationaryTimer").is_some();
        self.retry = nbt::int(c, "Timer");
        let breaking = BreakState {
            target: cell("BreakingPos"),
            progress: u8::try_from(int("Progress")).unwrap_or(0),
            ticks_until_progress: int("TicksUntilNextProgress"),
            stalled: nbt::flag(c, "Stall"),
        };
        self.breaker = Breaker::restore(breaking).unwrap_or_default();
        self.waiting = cell("LastPos").map(|last| (int("WaitingTicks"), last));
    }
}

impl Tools {
    pub fn of(blocks: &[Held]) -> Self {
        let actors = blocks.iter().filter_map(|b| tool_of(&b.state).map(|(tool, facing)| Actor::new(b.at, tool, facing)));
        Self { actors: actors.collect(), ..Self::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.actors.is_empty()
    }

    /// `Contraption.stop`: whatever they were breaking stays whole.
    pub fn stop(&mut self) {
        for actor in &mut self.actors {
            if let Step::Clear { position } = actor.breaker.cancel() {
                self.loose.push((actor.breaker_id, position));
            }
            if let Some((position, _)) = actor.punching.take() {
                self.loose.push((actor.breaker_id, position));
            }
        }
        self.stalled = false;
    }

    pub fn looks(&self, place: Place, partial: f32) -> HashMap<Pos, Look> {
        self.actors.iter().map(|a| (a.at, a.look(place, self.stalled, partial))).collect()
    }

    pub fn write(&self) -> Option<Tag> {
        (!self.is_empty()).then(|| nbt::list(self.actors.iter().map(Actor::write)))
    }

    pub fn restore<'a>(&mut self, saved: impl Iterator<Item = &'a Compound>) {
        for c in saved {
            let Some(Tag::IntArray(at)) = nbt::get(c, "Pos") else { continue };
            if let Some(actor) = self.actors.iter_mut().find(|a| a.at == at[..]) {
                actor.restore(c);
            }
        }
        self.stalled = self.actors.iter().any(Actor::stalled);
    }
}

/// The way a bearing looks, and how far it turned in the last tick.
fn turning(bearings: &crate::windmills::Windmills, owner: Owner, body: &Body) -> Option<(Dir, f32)> {
    let (Owner::Bearing(pos) | Owner::MinuteHand(pos)) = owner else { return None };
    let turned = (body.now.angle - body.before.angle + 540.0).rem_euclid(360.0) - 180.0;
    bearings.get(&pos).map(|b| (b.facing, turned))
}

/// `tickActors` of every structure, before anything moves them on.
pub fn tick(host: &dyn Host, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    let mut bodies: Bodies = std::mem::take(&mut st.storage.bodies);
    for (&owner, body) in &mut bodies {
        writes.0.extend(body.tools.loose.drain(..).map(|(id, pos)| Work::Crack(id, pos, -1)));
        if body.tools.is_empty() || !body.is_out() {
            continue;
        }
        let turning = turning(&st.storage.windmills, owner, body);
        let place = body.now;
        let mut stalled = false;
        for actor in &mut body.tools.actors {
            if actor.tool == Tool::Deployer {
                stalled |= actor.stalled();
                continue;
            }
            let Some((point, visit)) = actor.follow(place, turning) else { continue };
            let moving = actor.tracker.state();
            let source = Source { owner, point, motion: moving.motion, relative: moving.relative_motion };
            if let Some(cell) = visit {
                actor.visit(host, level, place, cell, source, writes);
            }
            if actor.tool != Tool::Harvester {
                actor.work(host, level, place, source, writes);
            }
            stalled |= actor.stalled();
        }
        body.tools.stalled = stalled;
        for actor in &mut body.tools.actors {
            actor.animate(stalled);
        }
    }
    st.storage.bodies = bodies;
}

// ---------------------------------------------------------------------------------------------
// What each tool can do with a block
// ---------------------------------------------------------------------------------------------

/// `FallingBlock`
fn is_falling(id: &str) -> bool {
    id.ends_with("_concrete_powder")
        || matches!(
            id,
            "minecraft:sand" | "minecraft:red_sand" | "minecraft:gravel" | "minecraft:anvil"
                | "minecraft:chipped_anvil" | "minecraft:damaged_anvil" | "minecraft:dragon_egg"
        )
}

fn no_collision(host: &dyn Host, level: LevelRef, pos: Pos, block: BlockState) -> bool {
    level.block_shape(host, block, pos, BlockShapeKind::Collision).is_some_and(|s| s.is_empty())
}

/// `canBreak`, and how hard the block is.
fn target(host: &dyn Host, level: LevelRef, tool: Tool, pos: Pos) -> Target {
    let Some(block) = level.block_state(host, pos) else { return Target { hardness: 0.0, breakable: false } };
    let text = host.block_state_string(block).unwrap_or_default();
    let tagged = |tag| host.block_in_tag(block.block(), tag) == Some(true);
    let breakable = match tool {
        Tool::Harvester | Tool::Deployer => false,
        Tool::Drill => {
            drill::hardness(host, block, &text).is_some()
                && !no_collision(host, level, pos, block)
                && !tagged("create:tracks")
        }
        Tool::Saw => drill::hardness(host, block, &text).is_some() && saw::is_sawable(&text),
        Tool::Plough => {
            let below = level.block_state(host, add(pos, Dir::Down.vector())).and_then(|b| host.block_state_string(b));
            let liquid = matches!(id_of(&text), "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column");
            !liquid
                && host.block_states().is_air(block) == Some(false)
                && below.is_none_or(|t| id_of(&t) != "minecraft:farmland")
                && !tagged("create:plough_blacklist")
                && (tagged("create:plough_whitelist") || no_collision(host, level, pos, block))
        }
    };
    Target { hardness: host.block_states().destroy_speed(block).unwrap_or(0.0), breakable }
}

/// Whether the tool gets through the block at `pos`, when its structure would run into it.
pub fn clears(host: &dyn Host, level: LevelRef, tool: Tool, pos: Pos) -> bool {
    if tool != Tool::Harvester {
        return target(host, level, tool, pos).breakable;
    }
    let Some(block) = level.block_state(host, pos) else { return false };
    let text = host.block_state_string(block).unwrap_or_default();
    harvester::plan(plant(host, level, pos, block, &text), Rules::default()).is_some()
}

/// `CropBlock` and the age it is ripe at.
fn crop(id: &str) -> Option<u32> {
    Some(match id {
        "minecraft:wheat" | "minecraft:carrots" | "minecraft:potatoes" => 7,
        "minecraft:beetroots" => 3,
        "minecraft:torchflower_crop" => 2,
        _ => return None,
    })
}

/// `GrowingPlantBlock`
fn is_growing_plant(id: &str) -> bool {
    let name = id.strip_prefix("minecraft:").unwrap_or("");
    matches!(name.strip_suffix("_plant").unwrap_or(name), "cave_vines" | "weeping_vines" | "twisting_vines" | "kelp")
}

/// `BushBlock`, `VegetationBlock` in newer versions of the game.
fn is_bush(id: &str) -> bool {
    let Some(name) = id.strip_prefix("minecraft:") else { return false };
    name.ends_with("_sapling")
        || name.ends_with("_tulip")
        || name.ends_with("_eyeblossom")
        || name.ends_with("_stem") && (name.contains("melon") || name.contains("pumpkin"))
        || matches!(
            name,
            "allium" | "azalea" | "azure_bluet" | "blue_orchid" | "brown_mushroom" | "bush" | "cactus_flower"
                | "cornflower" | "crimson_fungus" | "crimson_roots" | "dandelion" | "dead_bush" | "fern"
                | "firefly_bush" | "flowering_azalea" | "golden_dandelion" | "large_fern" | "leaf_litter" | "lilac"
                | "lily_of_the_valley" | "lily_pad" | "mangrove_propagule" | "nether_sprouts" | "nether_wart"
                | "oxeye_daisy" | "peony" | "pink_petals" | "pitcher_crop" | "pitcher_plant" | "poppy"
                | "red_mushroom" | "rose_bush" | "sea_pickle" | "seagrass" | "short_dry_grass" | "short_grass"
                | "small_dripleaf" | "sunflower" | "tall_dry_grass" | "tall_grass" | "tall_seagrass"
                | "torchflower" | "warped_fungus" | "warped_roots" | "wildflowers" | "wither_rose"
        )
}

/// What a Harvester sees in a block.
fn plant(host: &dyn Host, level: LevelRef, pos: Pos, block: BlockState, text: &str) -> harvester::Block {
    let id = id_of(text);
    let tagged = |tag| host.block_in_tag(block.block(), tag) == Some(true);
    let age = prop(text, "age").and_then(|v| v.parse::<u32>().ok());
    let plant = match (crop(id), id) {
        (Some(ripe), _) => {
            let value = age.unwrap_or(0);
            Plant::Crop { age: Age { value, mature_value: ripe }, matches_default_zero_state: value == 0 }
        }
        (_, "minecraft:cocoa") => Plant::Cocoa,
        (_, "minecraft:sweet_berry_bush") => Plant::SweetBerryBush,
        (_, "minecraft:sugar_cane") => Plant::SugarCane,
        _ if is_growing_plant(id) => Plant::GrowingPlant,
        _ if is_bush(id) => Plant::BushOrSpecialPlantable,
        _ => Plant::Other,
    };
    let oldest = |from: u32| (from..64).take_while(|n| host.block_state_id(&with(text, "age", &n.to_string())).is_some()).last();
    harvester::Block {
        plant,
        generic_age: age.map(|value| Age { value, mature_value: oldest(value).unwrap_or(value) }),
        collision_empty: no_collision(host, level, pos, block),
        leaves: tagged("minecraft:leaves"),
        excluded: host.block_states().is_air(block) != Some(false) || tagged("create:non_harvestable"),
        sugar_cane_variant: tagged("create:sugar_cane_variants"),
    }
}

// ---------------------------------------------------------------------------------------------
// The world
// ---------------------------------------------------------------------------------------------

/// `PloughFakePlayer`
const PLOUGH_PLAYER: u128 = 0x9e2f_aded_eeee_4ec2_c314_dad1_29ae_971d;

/// `setBlockAndUpdate`
fn set(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, block: BlockState) {
    let _ = level.set_block(host, pos, block, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: Writes) {
    for work in writes.0 {
        match work {
            Work::Crack(id, pos, stage) => drop(level.set_break_progress(host, id, pos, stage)),
            Work::Hit(sound, pos) => {
                let at = pos.map(|v| f64::from(v) + 0.5);
                let _ = level.play_sound(host, &sound, at, SoundSource::Neutral, 0.25, 1.0);
            }
            Work::Contact(tool, pos, source) => touch(host, level, tool, pos, source),
            Work::Till(pos) => till(host, level, pos),
            Work::Harvest(pos, source) => harvest(host, level, pos, source),
            Work::Break { tool, from, target, name, source } => {
                // Bare hands get nothing from snow, a Plough has a shovel for it.
                let snow = tool == Tool::Plough && id_of(&name) == "minecraft:snow";
                let shovel = make_stack(&*host, "minecraft:iron_shovel", 1).filter(|_| snow);
                let extra = shovel.and_then(|s| {
                    let player = host.fake_player(level, PLOUGH_PLAYER, "Plough")?.entity();
                    level.block_drops(host, target, Some(&s), Some(player)).ok().flatten()
                });
                let Some(drops) = drill::destroy(host, level, target, &name) else { continue };
                for stack in drops.into_iter().chain(extra.unwrap_or_default()) {
                    collect_or_drop(host, level, source, stack);
                }
                if tool == Tool::Saw && !id_of(&name).ends_with("_leaves") {
                    saw::fell(host, level, from, &name, &mut |host, pos, stack| {
                        // `dropItemFromCutTree`
                        let Some(left) = collect(host, source.owner, stack) else { return };
                        let motion = actors::saw::tree_drop_velocity(source.relative, pos, Some(source.point));
                        let [x, y, z] = pos.map(|v| f64::from(v) + 0.5);
                        let _ = level.spawn_item_with_motion(host, x, y, z, left, motion, 0);
                    });
                }
            }
        }
    }
}

/// `damageEntities`
fn touch(host: &mut dyn ServerHost, level: LevelRef, tool: Tool, pos: Pos, source: Source) {
    let low = pos.map(f64::from);
    for entity in level.entities_in(host, low, low.map(|v| v + 1.0)).unwrap_or_default() {
        if host.item_entity(entity).is_some() {
            continue;
        }
        let kind = match tool {
            Tool::Drill => Some("create:mechanical_drill"),
            Tool::Saw => Some("create:mechanical_saw"),
            Tool::Harvester | Tool::Plough | Tool::Deployer => None,
        };
        if let Some(kind) = kind {
            let _ = entity.hurt(host, kind, contact_damage(source.relative), None, None);
        }
        let _ = entity.push(host, actors::throw_boost(source.motion));
        if tool == Tool::Plough {
            anvil_artillery(host, level, entity);
        }
    }
}

/// `PloughMovementBehaviour.throwEntity`: an advancement for whoever watches an anvil fly.
fn anvil_artillery(host: &mut dyn ServerHost, level: LevelRef, entity: EntityRef) {
    if entity.kind(host).is_none_or(|k| k.id(host) != "minecraft:falling_block") {
        return;
    }
    let fast = entity.velocity(host).is_some_and(|v| v.iter().map(|v| v * v).sum::<f64>().sqrt() >= 0.25);
    let block = entity.nbt(host).and_then(|c| nbt::child(&c, "BlockState").and_then(|b| nbt::text(b, "Name")));
    let (true, Some(at)) = (fast && block.is_some_and(|b| b.ends_with("anvil")), entity.position(host)) else { return };
    let cell = at.map(f64::floor);
    let near = level.entities_in(host, cell.map(|v| v - 32.0), cell.map(|v| v + 33.0)).unwrap_or_default();
    let players = host.players().server_players();
    let watching = players.into_iter().filter(|p| near.contains(&p.entity()));
    let awards = watching.map(|p| (p.uuid(), "anvil_plough")).collect();
    crate::advancements::give(host, awards);
}

/// A Plough tills the ground under it, unless something stands in between.
fn till(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) {
    let below = add(pos, Dir::Down.vector());
    let hit = [(pos, 0.5), (below, 1.0)].into_iter().find_map(|(at, from)| {
        let block = level.block_state(host, at)?;
        let outline = level.block_shape(host, block, at, BlockShapeKind::Outline)?;
        let middle = |b: &[f64; 6]| b[0] < 0.5 && 0.5 < b[3] && b[2] < 0.5 && 0.5 < b[5] && b[1] < from;
        outline.iter().any(middle).then(|| (at, host.block_state_string(block).unwrap_or_default()))
    });
    let Some((at, text)) = hit else { return };
    // `HoeItem.TILLABLES`: nothing else notices a hoe.
    let tillable = matches!(
        id_of(&text),
        "minecraft:grass_block" | "minecraft:dirt" | "minecraft:dirt_path" | "minecraft:coarse_dirt" | "minecraft:rooted_dirt"
    );
    if let Some(hoe) = make_stack(&*host, "minecraft:diamond_hoe", 1).filter(|_| tillable) {
        let _ = level.use_item_on_block(host, at, hoe, Direction::Up);
    }
}

/// `HarvesterMovementBehaviour.visitNewPosition`
fn harvest(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, source: Source) {
    let Some(block) = level.block_state(host, pos) else { return };
    let text = host.block_state_string(block).unwrap_or_default();
    let Some(mut plan) = harvester::plan(plant(&*host, level, pos, block, &text), Rules::default()) else { return };
    let shears = make_stack(&*host, "minecraft:shears", 1).filter(|_| plan.loot_tool == LootTool::Shears);
    let roll = state().lock().map_or(0, |mut st| st.belt_random.next(1024));
    if (roll as f32) < plan.particles_chance * 1024.0 {
        let _ = level.block_break_effect(host, pos, block);
    }
    let drops = level.block_drops(host, pos, shears.as_ref(), None).ok().flatten().unwrap_or_default();
    // `new ItemStack(block)`, which is the seed or the crop itself.
    let own = match id_of(&text) {
        "minecraft:wheat" => "minecraft:wheat_seeds",
        "minecraft:carrots" => "minecraft:carrot",
        "minecraft:potatoes" => "minecraft:potato",
        "minecraft:beetroots" => "minecraft:beetroot_seeds",
        "minecraft:cocoa" => "minecraft:cocoa_beans",
        "minecraft:sweet_berry_bush" => "minecraft:sweet_berries",
        "minecraft:melon_stem" => "minecraft:melon_seeds",
        "minecraft:pumpkin_stem" => "minecraft:pumpkin_seeds",
        "minecraft:pitcher_crop" => "minecraft:pitcher_pod",
        "minecraft:torchflower_crop" => "minecraft:torchflower_seeds",
        "minecraft:cave_vines" => "minecraft:glow_berries",
        id => id,
    };
    for mut stack in drops {
        let left = plan.accept_drop(stack.item().id(host) == own, stack.count());
        if left > 0 && stack.set_count(left).is_ok() {
            collect_or_drop(host, level, source, stack);
        }
    }
    let wet = prop(&text, "waterlogged") == Some("true")
        || matches!(id_of(&text), "minecraft:kelp" | "minecraft:kelp_plant" | "minecraft:seagrass" | "minecraft:tall_seagrass");
    if let Some(left) = host.block_state_id(if wet { "minecraft:water" } else { "minecraft:air" }) {
        set(host, level, pos, left);
    }
    let young = match plan.replacement {
        Replacement::FluidOrAir => return,
        Replacement::ResetCropAge => 0,
        Replacement::SetGenericAge(age) => age,
    };
    if let Some(cut) = host.block_state_id(&with(&text, "age", &young.to_string()))
        && level.can_survive(host, pos, cut) == Ok(true)
    {
        set(host, level, pos, cut);
    }
}

/// `MovementBehaviour.collectOrDropItem`
fn collect_or_drop(host: &mut dyn ServerHost, level: LevelRef, source: Source, stack: ItemStack) {
    let Some(left) = collect(host, source.owner, stack) else { return };
    let roll = state().lock().map_or(0, |mut st| st.belt_random.next(1024)) as f32 / 1024.0;
    let [x, y, z] = source.point;
    let _ = level.spawn_item_with_motion(host, x, y, z, left, actors::drop_velocity(source.motion, roll), 0);
}

// ---------------------------------------------------------------------------------------------
// Deployers
// ---------------------------------------------------------------------------------------------

/// A Deployer's go at the cell it reached, or another blow at the block it is breaking.
struct Deploy {
    at: Pos,
    arrived: bool,
    aim: Aim,
    source: Source,
    breaker: i32,
    punching: Option<(Pos, f32)>,
}

/// Works on a Deployer that travels along.
pub fn with_deployer<R>(
    host: &dyn Host,
    st: &mut CreateState,
    owner: Owner,
    at: Pos,
    f: impl FnOnce(&mut DeployerState) -> R,
) -> Option<R> {
    let body = st.storage.bodies.get_mut(&owner).filter(|b| b.is_out())?;
    let held = body.blocks.iter_mut().find(|b| b.at == at && id_of(&b.state) == deployer_hooks::ID)?;
    Some(nbt::edit_deployer(host, held.machine.get_or_insert_with(Compound::new), f))
}

/// `DeployerMovementBehaviour`. They act at once and with the state lock free, so that the
/// structure knows whether to wait before it is moved on.
pub fn tick_deployers(host: &mut dyn ServerHost, level: LevelRef) {
    let mut due = Vec::new();
    if let Ok(mut st) = state().lock() {
        let storage = &mut st.storage;
        for (&owner, body) in &mut storage.bodies {
            if !body.is_out() {
                continue;
            }
            let (place, turning) = (body.now, turning(&storage.windmills, owner, body));
            for actor in body.tools.actors.iter_mut().filter(|a| a.tool == Tool::Deployer) {
                let Some((point, visit)) = actor.follow(place, turning) else { continue };
                let again = deployer::stalled_retry(&mut actor.retry, actor.punching.map(|p| p.0));
                let Some(cell) = visit.or(again) else { continue };
                let moving = actor.tracker.state();
                let unit = |v: [f64; 3]| place.rotate(v).map(|v| v.clamp(-1.0, 1.0));
                let forward = unit(actor.facing.vector().map(f64::from));
                due.push(Deploy {
                    at: actor.at,
                    arrived: visit.is_some(),
                    aim: deployer::moving_aim(cell, point, forward, unit([0.0, 0.0, 1.0])),
                    source: Source { owner, point, motion: moving.motion, relative: moving.relative_motion },
                    breaker: actor.breaker_id,
                    punching: actor.punching,
                });
            }
        }
    }
    for go in due {
        deploy(host, level, go);
    }
}

fn deploy(host: &mut dyn ServerHost, level: LevelRef, d: Deploy) {
    let (owner, cell) = (d.source.owner, d.aim.clicked);
    let read = |host: &dyn Host, st: &mut CreateState| with_deployer(host, st, owner, d.at, |dep| dep.clone());
    let dep = state().lock().ok().and_then(|mut st| {
        let dep = read(host, &mut st)?;
        if !d.arrived || dep.hand().is_some() {
            return Some(dep);
        }
        // `tryGrabbingItem`
        let Some(taken) = take_one(host, &mut st, owner, |s| dep.passes(&*host, s)) else { return Some(dep) };
        with_deployer(host, &mut st, owner, d.at, |dep| dep.set_hand(Some(taken)))?;
        read(host, &mut st)
    });
    let Some(dep) = dep else { return };
    let (mode, hand) = (dep.machine.mode, dep.hand().cloned());
    let id = hand.as_ref().map(|h| h.item().id(host).to_string()).unwrap_or_default();
    if d.arrived && mode == Mode::Use && !deployer_hooks::should_use(host, level, &dep, None, cell, Some(id.as_str())) {
        return;
    }
    let plan = Go {
        aim: d.aim,
        mode,
        hand: hand.clone(),
        id,
        breaker: d.breaker,
        breaking: d.punching,
        striker: Striker::Carried(owner, d.at),
    };
    let Some(done) = deployer_hooks::go(host, level, plan) else { return };
    let limits: Vec<u32> = done.others.iter().map(|s| host.max_stack_size(s.item()).unwrap_or(64)).collect();
    let excess = state().lock().ok().and_then(|mut st| {
        let actor = st.storage.bodies.get_mut(&owner).and_then(|b| b.tools.actors.iter_mut().find(|a| a.at == d.at));
        if let Some(actor) = actor {
            actor.punching = done.breaking;
            // The tick it starts in counts.
            if d.arrived {
                deployer::stalled_retry(&mut actor.retry, done.breaking.map(|b| b.0));
            }
        }
        with_deployer(host, &mut st, owner, d.at, |dep| {
            if dep.hand() == hand.as_ref() {
                dep.set_hand(done.hand);
            }
            for (stack, limit) in done.others.iter().zip(limits) {
                dep.give(stack.clone(), limit);
            }
            dep.take_excess(&*host)
        })
    });
    // Put down in the meantime, it has nowhere to keep them.
    for stack in excess.unwrap_or(done.others) {
        collect_or_drop(host, level, d.source, stack);
    }
}

// ---------------------------------------------------------------------------------------------
// What the structure holds
// ---------------------------------------------------------------------------------------------

/// `ItemHelper.extract` of one item from everything that travels along.
fn take_one(host: &dyn Host, st: &mut CreateState, owner: Owner, wanted: impl Fn(&ItemStack) -> bool) -> Option<ItemStack> {
    let body = st.storage.bodies.get_mut(&owner)?;
    for held in &mut body.blocks {
        let id = id_of(&held.state);
        let found = if vanilla_slots(id).is_some() {
            let data = held.data.as_mut().filter(|d| nbt::get(d, "LootTable").is_none());
            data.and_then(|d| take_slot(d, "Items", "count", |c| ItemStack::from_nbt(host, c).filter(|s| wanted(s))))
        } else if id == crate::vaults::ID {
            match held.machine.as_mut().and_then(|m| nbt::get_mut(m, "Vault")) {
                Some(Tag::Compound(vault)) => take_slot(vault, "Inventory", "Count", |c| {
                    ItemStack::from_saved_nbt(host, nbt::child(c, "Item")?).filter(|s| wanted(s))
                }),
                _ => None,
            }
        } else if id == "create:depot" {
            let one = held.machine.as_mut().and_then(|m| nbt::take_from_depot(host, m, &wanted));
            if one.is_some() {
                st.ghosts.remove(&owner);
            }
            one
        } else {
            None
        };
        if let Some(mut one) = found
            && one.set_count(1).is_ok()
        {
            return Some(one);
        }
    }
    None
}

/// Takes one item from the first slot `read` accepts.
fn take_slot<T>(c: &mut Compound, key: &str, count: &str, read: impl Fn(&Compound) -> Option<T>) -> Option<T> {
    let Some(Tag::List(list)) = nbt::get_mut(c, key) else { return None };
    let mut slots: Vec<usize> = (0..list.len()).collect();
    slots.sort_by_key(|&i| match &list[i] {
        Tag::Compound(c) => number(c, "Slot").unwrap_or(0),
        _ => i32::MAX,
    });
    for i in slots {
        let Tag::Compound(slot) = &mut list[i] else { continue };
        let Some(item) = read(slot) else { continue };
        match number(slot, count).unwrap_or(1) {
            ..=1 => drop(list.remove(i)),
            n => nbt::put_int(slot, count, n - 1),
        }
        return Some(item);
    }
    None
}

/// Puts items into the chests that travel along. What doesn't fit comes back.
fn collect(host: &dyn Host, owner: Owner, mut stack: ItemStack) -> Option<ItemStack> {
    let limit = host.max_stack_size(stack.item()).unwrap_or(64);
    let mut one = stack.clone();
    let _ = one.set_count(1);
    let (plain, saved) = (one.to_nbt(host), one.to_saved_nbt(host));
    let Ok(mut st) = state().lock() else { return Some(stack) };
    let st = &mut *st;
    // It may have been put down since.
    let Some(body) = st.storage.bodies.get_mut(&owner).filter(|b| b.is_out()) else { return Some(stack) };
    let mut left = stack.count();
    for held in &mut body.blocks {
        if left == 0 {
            break;
        }
        if let Some(slots) = vanilla_slots(id_of(&held.state)) {
            if let (Some(data), Some(plain)) = (&mut held.data, &plain) {
                left = fill(data, "Items", slots, plain, left, limit);
            }
        } else if id_of(&held.state) == crate::vaults::ID {
            if let (Some(Tag::Compound(vault)), Some(saved)) =
                (held.machine.as_mut().and_then(|m| nbt::get_mut(m, "Vault")), &saved)
            {
                left = fill_vault(vault, saved, left, limit);
            }
        } else if id_of(&held.state) == "create:depot" {
            let before = left;
            left = nbt::fill_depot(host, held.machine.get_or_insert_with(Compound::new), &one, left, limit);
            if left != before {
                // What lies on it is drawn.
                st.ghosts.remove(&owner);
            }
        }
    }
    (left > 0 && stack.set_count(left).is_ok()).then_some(stack)
}

/// Blocks of `#create:chest_mounted_storage` and `#create:simple_mounted_storage`, Dispensers and
/// Droppers, and how much they hold.
fn vanilla_slots(id: &str) -> Option<i32> {
    match id {
        "minecraft:chest" | "minecraft:trapped_chest" | "minecraft:barrel" => Some(27),
        "minecraft:dispenser" | "minecraft:dropper" => Some(9),
        _ if id.ends_with("shulker_box") => Some(27),
        _ => None,
    }
}

fn number(c: &Compound, key: &str) -> Option<i32> {
    match nbt::get(c, key)? {
        Tag::Byte(v) => Some(i32::from(*v)),
        Tag::Int(v) => Some(*v),
        _ => None,
    }
}

fn same(stored: &Compound, item: &Compound) -> bool {
    let bare = |c: &Compound| {
        let mut c = c.clone();
        nbt::take(&mut c, "Slot");
        nbt::take(&mut c, "count");
        c
    };
    bare(stored) == bare(item)
}

/// `ItemHandlerHelper.insertItem` into the game's own list of slots.
fn fill(data: &mut Compound, key: &str, slots: i32, item: &Compound, mut left: u32, limit: u32) -> u32 {
    if nbt::get(data, "LootTable").is_some() {
        return left;
    }
    if !matches!(nbt::get(data, key), Some(Tag::List(_))) {
        nbt::put(data, key, nbt::list(std::iter::empty()));
    }
    let Some(Tag::List(list)) = nbt::get_mut(data, key) else { return left };
    for slot in 0..slots {
        if left == 0 {
            break;
        }
        let there = list.iter_mut().find_map(|t| match t {
            Tag::Compound(c) if number(c, "Slot") == Some(slot) => Some(c),
            _ => None,
        });
        if let Some(there) = there {
            let has = number(there, "count").unwrap_or(1).max(0) as u32;
            let more = left.min(limit.saturating_sub(has));
            if more > 0 && same(there, item) {
                nbt::put_int(there, "count", (has + more) as i32);
                left -= more;
            }
            continue;
        }
        let more = left.min(limit);
        let mut new = item.clone();
        nbt::put(&mut new, "Slot", Tag::Byte(slot as i8));
        nbt::put_int(&mut new, "count", more as i32);
        list.push(Tag::Compound(new));
        left -= more;
    }
    left
}

/// The same for an Item Vault, as this mod saves it.
fn fill_vault(vault: &mut Compound, item: &Compound, mut left: u32, limit: u32) -> u32 {
    if !matches!(nbt::get(vault, "Inventory"), Some(Tag::List(_))) {
        nbt::put(vault, "Inventory", nbt::list(std::iter::empty()));
    }
    let Some(Tag::List(list)) = nbt::get_mut(vault, "Inventory") else { return left };
    for slot in 0..crate::engine::item_vault::SLOTS_PER_BLOCK as i32 {
        if left == 0 {
            break;
        }
        let there = list.iter_mut().find_map(|t| match t {
            Tag::Compound(c) if number(c, "Slot") == Some(slot) => Some(c),
            _ => None,
        });
        if let Some(there) = there {
            let has = number(there, "Count").unwrap_or(0).max(0) as u32;
            let more = left.min(limit.saturating_sub(has));
            if more > 0 && nbt::child(there, "Item").is_some_and(|i| same(i, item)) {
                nbt::put_int(there, "Count", (has + more) as i32);
                left -= more;
            }
            continue;
        }
        let more = left.min(limit);
        let mut new = Compound::new();
        nbt::put(&mut new, "Item", Tag::Compound(item.clone()));
        nbt::put_int(&mut new, "Count", more as i32);
        nbt::put_int(&mut new, "Max", limit as i32);
        nbt::put_int(&mut new, "Slot", slot);
        list.push(Tag::Compound(new));
        left -= more;
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: Place = Place { at: [0.0; 3], axis: crate::engine::kinetics::Axis::Y, angle: 0.0 };

    fn at(x: f64) -> Place {
        Place { at: [x, 0.0, 0.0], ..STILL }
    }

    #[test]
    fn a_tool_visits_every_cell_once_and_nothing_on_the_way_back() {
        let mut drill = Actor::new([0; 3], Tool::Drill, Dir::East);
        // Its tip is 0.65 in front of the middle.
        assert_eq!(drill.follow(at(0.0), None).unwrap().1, None);
        assert_eq!(drill.follow(at(0.25), None).unwrap().1, Some([1, 0, 0]));
        assert_eq!(drill.follow(at(0.5), None).unwrap().1, None);
        assert_eq!(drill.follow(at(1.0), None).unwrap().1, Some([2, 0, 0]));
        assert!(drill.follow(at(0.5), None).is_none());
    }

    #[test]
    fn on_the_axis_of_a_bearing_it_tries_again_every_second() {
        let mut drill = Actor::new([0, 1, 0], Tool::Drill, Dir::Up);
        let visits = |drill: &mut Actor, degrees: f32| {
            (0..42).filter(|_| drill.follow(STILL, Some((Dir::Up, degrees))).is_some_and(|f| f.1.is_some())).count()
        };
        assert_eq!(visits(&mut drill, 9.6), 2);
        // Turning the other way it would go backwards.
        assert_eq!(visits(&mut drill, -9.6), 0);
        let mut beside = Actor::new([1, 1, 0], Tool::Drill, Dir::Up);
        assert_eq!(visits(&mut beside, 9.6), 0);
    }

    #[test]
    fn a_deployer_works_both_ways_and_waits_while_it_punches() {
        let mut deployer = Actor::new([0; 3], Tool::Deployer, Dir::East);
        assert_eq!(deployer.follow(at(0.0), None).unwrap().1, None);
        // Two ahead, and the first step counts.
        assert_eq!(deployer.follow(at(0.1), None).unwrap().1, Some([2, 0, 0]));
        assert_eq!(deployer.follow(at(-0.6), None).unwrap().1, Some([1, 0, 0]));
        deployer.punching = Some(([1, 0, 0], 0.5));
        assert!(deployer.stalled());
        assert_eq!(deployer.follow(at(0.6), None).unwrap().1, None);
        let mut tools = Tools { actors: vec![deployer], ..Tools::default() };
        tools.stop();
        assert_eq!(tools.loose.len(), 1);
        assert!(!tools.actors[0].stalled());
    }

    #[test]
    fn one_item_comes_from_the_first_slot_that_fits() {
        let mut chest = Compound::new();
        let slot = |slot: i8, id: &str, count: i32| {
            let mut c = Compound::new();
            nbt::put(&mut c, "Slot", Tag::Byte(slot));
            nbt::put_text(&mut c, "id", id);
            nbt::put_int(&mut c, "count", count);
            c
        };
        nbt::put(&mut chest, "Items", nbt::list([slot(5, "a", 1), slot(2, "b", 2), slot(0, "c", 9)].into_iter()));
        let mut take = |id: &str| take_slot(&mut chest, "Items", "count", |c| nbt::text(c, "id").filter(|t| id.is_empty() || t == id));
        assert_eq!(take("b").as_deref(), Some("b"));
        assert_eq!(take("b").as_deref(), Some("b"));
        assert_eq!(take("b"), None);
        assert_eq!(take("").as_deref(), Some("c"));
        assert_eq!(take("a").as_deref(), Some("a"));
        assert_eq!(nbt::children(&chest, "Items").count(), 1);
    }

    #[test]
    fn what_a_tool_does_is_saved() {
        let mut drill = Actor::new([1, 2, 3], Tool::Drill, Dir::East);
        drill.follow(at(0.0), None);
        drill.follow(at(0.25), None);
        drill.breaker.visit([9, 8, 7], Target { hardness: 1.5, breakable: true });
        drill.waiting = Some((4, [9, 8, 7]));
        let mut read = Actor::new([1, 2, 3], Tool::Drill, Dir::East);
        read.restore(&drill.write());
        assert_eq!(read.tracker.state(), drill.tracker.state());
        assert_eq!(read.breaker.state(), drill.breaker.state());
        assert_eq!(read.waiting, drill.waiting);
        assert!(read.stalled());
    }

    #[test]
    fn stopping_leaves_the_block_whole() {
        let mut tools = Tools::of(&[Held { state: "create:mechanical_drill[facing=east]".into(), ..Held::default() }]);
        tools.actors[0].breaker.visit([5; 3], Target { hardness: 1.5, breakable: true });
        tools.stalled = true;
        tools.stop();
        assert_eq!(tools.loose, [(tools.actors[0].breaker_id, [5; 3])]);
        assert!(!tools.stalled && !tools.actors[0].stalled());
    }

    #[test]
    fn items_fill_the_slots_in_order() {
        let mut item = Compound::new();
        nbt::put_text(&mut item, "id", "minecraft:cobblestone");
        nbt::put_int(&mut item, "count", 1);
        let mut other = item.clone();
        nbt::put_text(&mut other, "id", "minecraft:dirt");
        let mut chest = Compound::new();
        assert_eq!(fill(&mut chest, "Items", 3, &item, 60, 64), 0);
        assert_eq!(fill(&mut chest, "Items", 3, &other, 5, 64), 0);
        assert_eq!(fill(&mut chest, "Items", 3, &item, 70, 64), 2);
        let counts: Vec<_> = nbt::children(&chest, "Items").map(|c| number(c, "count")).collect();
        assert_eq!(counts, [Some(64), Some(5), Some(64)]);
        let mut vault = Compound::new();
        assert_eq!(fill_vault(&mut vault, &item, 130, 64), 0);
        assert_eq!(nbt::children(&vault, "Inventory").count(), 3);
    }
}
