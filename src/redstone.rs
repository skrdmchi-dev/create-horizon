//! Redstone Links, pulse blocks and latches: `RedstoneLinkBlockEntity`, `LinkBehaviour`,
//! `RedstoneLinkNetworkHandler`, `BrassDiodeBlock` and its block entities, `PoweredLatchBlock`
//! and `ToggleLatchBlock`. The latches' repeater template already is a `DiodeBlock`, so support,
//! facing and telling the block in front are the game's own.
//!
//! The game asks for signals in the middle of any block write, also while the mod's state is
//! locked, so this has a lock of its own that is never held while calling the game.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use mod_api::*;

use crate::dims::{self, PerLevel};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::funnels::{Slot, horizontal_angle};
use crate::observers::{SMART, THRESHOLD, Watcher};
use crate::tunnels::add;
use crate::{dir_from_api, dir_from_str, replace_prop_in_state_str as with};

pub const LINK: &str = "create:redstone_link";
const LATCH: &str = "create:powered_latch";
const TOGGLE_LATCH: &str = "create:powered_toggle_latch";
const DIODES: [&str; 5] =
    ["create:pulse_repeater", "create:pulse_extender", "create:pulse_timer", LATCH, TOGGLE_LATCH];
const WRENCH: &str = "create:wrench";
/// `CLogistics.linkRange`
const RANGE: i64 = 256;
/// The longest interval, an hour.
const LONGEST: i32 = 60 * 20 * 60;

fn id_of(text: &str) -> &str {
    text.split('[').next().unwrap_or(text)
}

fn prop<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let list = text.split_once('[')?.1.trim_end_matches(']');
    list.split(',').find_map(|p| p.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
}

fn flag(text: &str, key: &str) -> bool {
    prop(text, key) == Some("true")
}

fn set(text: &str, key: &str, value: bool) -> String {
    with(text, key, if value { "true" } else { "false" })
}

fn facing_of(text: &str) -> Dir {
    dir_from_str(prop(text, "facing").unwrap_or("north"))
}

fn at(pos: BlockPos) -> Pos {
    [pos.x, pos.y, pos.z]
}

// ---------------------------------------------------------------------------------------------
// Pulse blocks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Repeater,
    Extender,
    Timer,
}

impl Kind {
    fn of(id: &str) -> Option<Self> {
        match id {
            "create:pulse_repeater" => Some(Self::Repeater),
            "create:pulse_extender" => Some(Self::Extender),
            "create:pulse_timer" => Some(Self::Timer),
            _ => None,
        }
    }
}

/// `BrassDiodeBlockEntity`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Diode {
    pub kind: Kind,
    pub facing: Dir,
    pub state: i32,
    pub interval: i32,
}

impl Diode {
    fn new(kind: Kind, facing: Dir) -> Self {
        let interval = if kind == Kind::Timer { 20 } else { 2 };
        Self { kind, facing, state: 0, interval }
    }

    pub fn progress(&self) -> f32 {
        let max = self.interval.max(2);
        self.state.clamp(0, max) as f32 / max as f32
    }

    /// `onMaxDelayChanged`
    pub fn set_interval(&mut self, interval: i32) -> bool {
        let interval = interval.clamp(2, LONGEST);
        let changed = interval != self.interval;
        self.interval = interval;
        self.state = self.state.clamp(0, interval);
        changed
    }

    /// `updateState`: what `powering` becomes.
    fn step(&mut self, powered: bool, powering: bool) -> bool {
        let at_min = self.state <= 0;
        match self.kind {
            Kind::Repeater => {
                if at_min && !powered {
                    return powering;
                }
                if self.state > self.interval + 1 {
                    if !powered && !powering {
                        self.state = 0;
                    }
                    return powering;
                }
                self.state += 1;
                let starts = self.state == self.interval - 1 && !powering;
                let ends = self.state == self.interval + 1 && powering;
                powering ^ (starts || ends)
            }
            Kind::Extender => {
                if powered {
                    self.state = self.interval;
                    return true;
                }
                if at_min {
                    return powering;
                }
                self.state -= 1;
                powering && self.state > 0
            }
            Kind::Timer => {
                if powered || self.state >= self.interval - 1 {
                    self.state = 0;
                } else {
                    self.state += 1;
                }
                !powered && if self.interval == 2 { self.state == 0 } else { self.state <= 1 }
            }
        }
    }

    /// `BrassDiodeBlockEntity.format`
    pub fn label(&self) -> String {
        match self.interval {
            v if v < 60 => format!("{v}t"),
            v if v < 20 * 60 => format!("{}s", v / 20),
            v => format!("{}m", v / 20 / 60),
        }
    }

    /// `BrassDiodeScrollValueBehaviour.getValueSettings`: row and value.
    pub fn setting(&self) -> (i32, i32) {
        match self.interval {
            v if v > 60 * 20 => (2, v / (60 * 20)),
            v if v > 60 => (1, v / 20),
            v => (0, v),
        }
    }

    /// `BrassDiodeScrollSlot`
    pub fn slot(&self) -> Slot {
        diode_slot(self.facing)
    }
}

/// `BrassDiodeScrollValueBehaviour.setValueSettings`
pub fn interval_of(row: i32, value: i32) -> i32 {
    let unit = [1, 20, 60 * 20][row.clamp(0, 2) as usize];
    (value.max(1) * unit).max(2)
}

fn diode_slot(facing: Dir) -> Slot {
    Slot { centre: [0.5, 2.6 / 16.0, 0.5], y_rot: horizontal_angle(facing) + 180.0, x_rot: 90.0 }
}

// ---------------------------------------------------------------------------------------------
// Redstone Links
// ---------------------------------------------------------------------------------------------

/// `Frequency`: the item and its dye decide which links hear each other.
type Tone = Option<(ItemKey, i32)>;

#[derive(Clone, Debug)]
pub struct Link {
    pub facing: Dir,
    pub receiver: bool,
    pub items: [Option<ItemStack>; 2],
    tones: [Tone; 2],
    pub transmitted: i32,
    pub received: i32,
    pub changed: bool,
    /// In its network, which it leaves with its chunk.
    online: bool,
    /// Powered by a Factory Gauge that has enough.
    gauge: bool,
}

impl Link {
    fn new(facing: Dir, receiver: bool) -> Self {
        Self {
            facing,
            receiver,
            items: [None, None],
            tones: [None, None],
            transmitted: 0,
            received: 0,
            changed: false,
            online: false,
            gauge: false,
        }
    }

    pub fn restore(&mut self, host: &dyn Host, items: [Option<ItemStack>; 2]) {
        self.tones = [tone(host, items[0].as_ref()), tone(host, items[1].as_ref())];
        self.items = items;
    }
}

fn tone(host: &dyn Host, item: Option<&ItemStack>) -> Tone {
    let item = item?;
    let saved = item.to_saved_nbt(host);
    let color = saved.as_ref().and_then(crate::persistence::dyed_color);
    Some((item.item(), color.unwrap_or(-1)))
}

/// `LinkBehaviour.setFrequency`
pub fn set_frequency(host: &dyn Host, pos: Pos, which: usize, item: Option<ItemStack>) {
    let tone = tone(host, item.as_ref());
    redstone().set_tone(pos, which, item, tone);
}

/// `RedstoneLinkFrequencySlot`
pub fn link_slot(facing: Dir, first: bool) -> Slot {
    let up = if first { 5.0 } else { 0.0 };
    match facing {
        Dir::Up => Slot { centre: [0.5, 3.01 / 16.0, (5.5 + up) / 16.0], y_rot: 0.0, x_rot: 90.0 },
        Dir::Down => {
            Slot { centre: [0.5, 1.0 - 3.01 / 16.0, 1.0 - (5.5 + up) / 16.0], y_rot: 0.0, x_rot: 270.0 }
        }
        _ => {
            let out = facing.vector().map(|v| v as f32 * (3.01 / 16.0 - 0.5));
            Slot {
                centre: [0.5 + out[0], (5.5 + up) / 16.0, 0.5 + out[2]],
                y_rot: horizontal_angle(facing) + 180.0,
                x_rot: 0.0,
            }
        }
    }
}

/// `RedstoneLinkFrequencySlot.getScale`
pub const LINK_SCALE: f32 = 0.4975;

fn hits(slot: Slot, pos: Pos, hit: [f64; 3], reach: f64) -> bool {
    let away: f64 =
        (0..3).map(|i| (hit[i] - f64::from(pos[i]) - f64::from(slot.centre[i])).powi(2)).sum();
    away.sqrt() < reach
}

/// The frequency slot at `hit`: `ValueBoxTransform.Dual.testHit`.
fn aimed_tone(facing: Dir, pos: Pos, hit: [f64; 3]) -> Option<usize> {
    [1, 0].into_iter().find(|i| hits(link_slot(facing, *i == 0), pos, hit, f64::from(LINK_SCALE) / 3.5))
}

#[derive(Default)]
pub struct Redstone {
    pub links: BTreeMap<Pos, Link>,
    pub diodes: BTreeMap<Pos, Diode>,
    /// Links that are gone, and what they were attached to.
    gone: Vec<[Pos; 2]>,
    /// Pulse blocks clicked on their value box, and by whom.
    pub clicked: Vec<(Pos, u128)>,
    /// Threshold Switches and Smart Observers.
    pub watchers: BTreeMap<Pos, Watcher>,
    /// What went through a funnel this tick.
    pub passed: Vec<(Pos, ItemStack)>,
    /// Levers, bells and placards.
    pub fixtures: crate::fixtures::Fixtures,
    /// What the Threshold Switch's window sent.
    pub edits: Vec<crate::observers::Edit>,
}

static REDSTONE: PerLevel<Redstone> = PerLevel::new(
    [const {
        Mutex::new(Redstone {
            links: BTreeMap::new(),
            diodes: BTreeMap::new(),
            gone: Vec::new(),
            clicked: Vec::new(),
            watchers: BTreeMap::new(),
            passed: Vec::new(),
            fixtures: crate::fixtures::Fixtures::new(),
            edits: Vec::new(),
        })
    }; crate::dims::SLOTS],
);

/// This level's.
pub fn here() -> &'static Mutex<Redstone> {
    REDSTONE.here()
}

/// Don't call the game with the result in hand.
pub fn redstone() -> MutexGuard<'static, Redstone> {
    REDSTONE.lock()
}

pub fn forget_world() {
    *redstone() = Redstone::default();
}

fn in_range(a: Pos, b: Pos) -> bool {
    (0..3).map(|i| i64::from(a[i] - b[i]).pow(2)).sum::<i64>() < RANGE * RANGE
}

impl Redstone {
    /// `RedstoneLinkNetworkHandler.updateNetworkOf`, seen from `actor`.
    fn update_network(&mut self, actor: Pos, tones: &[Tone; 2]) {
        let heard = |pos: &Pos, link: &Link| link.online && link.tones == *tones && in_range(actor, *pos);
        let power = self
            .links
            .iter()
            .filter(|(pos, link)| !link.receiver && heard(pos, link))
            .map(|(_, link)| link.transmitted)
            .max()
            .unwrap_or(0)
            .min(15);
        for (pos, link) in &mut self.links {
            if link.receiver && heard(pos, link) && link.received != power {
                link.received = power;
                link.changed = true;
            }
        }
    }

    fn refresh(&mut self, pos: Pos) {
        if let Some(tones) = self.links.get(&pos).map(|l| l.tones.clone()) {
            self.update_network(pos, &tones);
        }
    }

    fn set_online(&mut self, pos: Pos, online: bool) {
        if let Some(link) = self.links.get_mut(&pos).filter(|l| l.online != online) {
            link.online = online;
            self.refresh(pos);
        }
    }

    /// The caller lets the link tick after it.
    pub fn set_gauge(&mut self, pos: Pos, powers: bool) {
        if let Some(link) = self.links.get_mut(&pos) {
            link.gauge = powers;
        }
    }

    fn transmit(&mut self, pos: Pos, power: i32) {
        if let Some(link) = self.links.get_mut(&pos) {
            link.transmitted = power;
            self.refresh(pos);
        }
    }

    fn set_tone(&mut self, pos: Pos, which: usize, item: Option<ItemStack>, tone: Tone) {
        let Some(link) = self.links.get_mut(&pos) else { return };
        let old = link.tones.clone();
        link.items[which] = item;
        link.tones[which] = tone;
        if link.tones != old {
            self.update_network(pos, &old);
            self.refresh(pos);
        }
    }

    /// Follows the block at `pos`.
    pub fn set_state(&mut self, pos: Pos, text: Option<&str>) {
        let id = text.map(id_of);
        match text.filter(|_| id == Some(LINK)) {
            Some(text) => {
                let (facing, receiver) = (facing_of(text), flag(text, "receiver"));
                let link = self.links.entry(pos).or_insert_with(|| Link::new(facing, receiver));
                link.facing = facing;
                if link.receiver != receiver {
                    link.receiver = receiver;
                    self.refresh(pos);
                }
            }
            None => {
                if let Some(old) = self.links.remove(&pos) {
                    self.update_network(pos, &old.tones);
                    self.gone.push([pos, add(pos, old.facing.opposite().vector())]);
                }
            }
        }
        match id.filter(|i| matches!(*i, SMART | THRESHOLD | crate::fixtures::HATCH)) {
            // Another one of the same kind is only turned, or shows another level.
            Some(id) => {
                if let Some(new) = Watcher::of(id) {
                    let kind = |w: &Watcher| std::mem::discriminant(&w.kind);
                    if self.watchers.get(&pos).is_none_or(|w| kind(w) != kind(&new)) {
                        self.watchers.insert(pos, new);
                    }
                }
            }
            None => {
                self.watchers.remove(&pos);
            }
        }
        match text.and_then(|t| Some((Kind::of(id_of(t))?, facing_of(t)))) {
            Some((kind, facing)) => {
                let diode = self.diodes.entry(pos).or_insert_with(|| Diode::new(kind, facing));
                if diode.kind != kind {
                    *diode = Diode::new(kind, facing);
                }
                diode.facing = facing;
            }
            None => {
                self.diodes.remove(&pos);
            }
        }
    }
}

pub fn set_state(pos: Pos, text: Option<&str>) {
    redstone().set_state(pos, text);
}

/// Whether a change to or from this block is one to follow.
pub fn follows(id: &str) -> bool {
    matches!(id, LINK | THRESHOLD | SMART | crate::fixtures::HATCH) || DIODES.contains(&id)
}

// ---------------------------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------------------------

fn write(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, flags: BlockUpdateFlags) -> bool {
    host.block_state_id(text).is_some_and(|s| level.set_block(host, pos, s, flags).is_ok())
}

/// `Block.UPDATE_ALL`
fn all() -> BlockUpdateFlags {
    BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS
}

fn text_at(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<String> {
    level.block_state(host, pos).and_then(|s| host.block_state_string(s))
}

/// The block entities' ticks, after the level's own, as in Create.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    let clicked = std::mem::take(&mut redstone().clicked);
    for (pos, player) in clicked {
        if host.player(player).and_then(|p| p.may_build(&*host)).unwrap_or(false) {
            toggle(host, level, pos);
        }
    }
    let (diodes, links, gone) = {
        let mut r = redstone();
        let diodes: Vec<Pos> = r.diodes.keys().copied().collect();
        let links: Vec<Pos> = r.links.keys().copied().collect();
        (diodes, links, std::mem::take(&mut r.gone))
    };
    for pos in diodes {
        let Some(text) = text_at(&*host, level, pos) else { continue };
        let powering = flag(&text, "powering");
        let next = match redstone().diodes.get_mut(&pos) {
            Some(diode) if Kind::of(id_of(&text)) == Some(diode.kind) => {
                diode.step(flag(&text, "powered"), powering)
            }
            _ => continue,
        };
        if next != powering {
            write(host, level, pos, &set(&text, "powering", next), all());
        }
    }
    for cells in gone {
        notify(host, level, cells);
    }
    // Every link joins or leaves its network before the receivers answer.
    let states: Vec<(Pos, Option<String>)> =
        links.into_iter().map(|pos| (pos, text_at(&*host, level, pos))).collect();
    for (pos, text) in &states {
        redstone().set_online(*pos, text.as_deref().is_some_and(|t| id_of(t) == LINK));
    }
    for (pos, text) in states {
        let Some(text) = text.filter(|t| id_of(t) == LINK) else { continue };
        let (powered, mut changed) = {
            let mut r = redstone();
            let Some(link) = r.links.get_mut(&pos).filter(|l| l.receiver) else { continue };
            (link.received > 0, std::mem::take(&mut link.changed))
        };
        if powered != flag(&text, "powered") {
            changed = true;
            write(host, level, pos, &set(&text, "powered", powered), all());
        }
        if changed {
            notify(host, level, [pos, add(pos, facing_of(&text).opposite().vector())]);
        }
    }
}

/// `updateSelfAndAttached`
fn notify(host: &mut dyn ServerHost, level: LevelRef, cells: [Pos; 2]) {
    for cell in cells {
        if let Some(state) = level.block_state(&*host, cell) {
            let _ = level.update_neighbors(host, cell, state, NeighbourUpdate::Neighbours);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    /// One of a link's two slots.
    Tone(usize),
    /// Transmitter or receiver.
    Mode,
    /// The value box of a pulse block. The client opens its board.
    Interval,
    Toggle,
    Rotate,
    Dismantle,
    /// Nothing happens.
    Refuse,
}

pub fn classify(
    text: &str,
    pos: Pos,
    held: Option<&str>,
    sneaking: bool,
    face: Dir,
    hit: [f64; 3],
) -> Option<Click> {
    let id = id_of(text);
    if !follows(id) || crate::observers::is(text) || id == crate::fixtures::HATCH {
        return None;
    }
    if held == Some(WRENCH) {
        return Some(match id {
            _ if sneaking => Click::Dismantle,
            LINK => Click::Mode,
            // `getRotatedBlockState` leaves the block as it is from the side.
            _ if face.axis() == Axis::Y => Click::Rotate,
            _ => return None,
        });
    }
    if id == LINK {
        if sneaking {
            return held.is_none().then_some(Click::Mode);
        }
        if held == Some("create:linked_controller") {
            return None;
        }
        return aimed_tone(facing_of(text), pos, hit).map(Click::Tone);
    }
    if sneaking && held.is_none() {
        // The template would change a repeater's delay.
        return Some(Click::Refuse);
    }
    if sneaking || id == LATCH && flag(text, "powered") != flag(text, "powered_side") {
        return None;
    }
    let on_slot = Kind::of(id).is_some() && hits(diode_slot(facing_of(text)), pos, hit, 0.25);
    Some(if on_slot { Click::Interval } else { Click::Toggle })
}

pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    text: &str,
    player: u128,
    click: Click,
) {
    let centre = pos.map(|v| f64::from(v) + 0.5);
    let may_build = host.player(player).and_then(|p| p.may_build(&*host)).unwrap_or(true);
    match click {
        // The client opens the board and sends what was chosen.
        Click::Interval | Click::Refuse => {}
        Click::Tone(which) => {
            let held = host.player(player).and_then(|p| {
                let slot = p.selected_slot(&*host)? as u32;
                p.inventory_slots(&*host)?.into_iter().find(|(i, _)| *i == slot).map(|(_, s)| s)
            });
            let item = held.map(|mut stack| {
                let _ = stack.set_count(1);
                stack
            });
            let tone = tone(&*host, item.as_ref());
            redstone().set_tone(pos, which, item, tone);
            let sound = "minecraft:entity.item_frame.add_item";
            let _ = level.play_sound(host, sound, centre, SoundSource::Blocks, 0.25, 0.1);
        }
        Click::Mode => {
            let was_receiver = flag(text, "receiver");
            let power = level.best_neighbor_signal(&*host, pos).unwrap_or(0);
            let new = set(&set(text, "receiver", !was_receiver), "powered", power > 0);
            if write(host, level, pos, &new, all()) {
                redstone().transmit(pos, if was_receiver { 0 } else { power });
                level.block_tick(host, pos);
            }
        }
        Click::Toggle if may_build => toggle(host, level, pos),
        Click::Toggle => {}
        Click::Rotate => {
            let turned = facing_of(text).clockwise(Axis::Y);
            if write(host, level, pos, &with(text, "facing", turned.name()), all()) {
                let _ = level.play_sound(host, "create:wrench_rotate", centre, SoundSource::Blocks, 1.0, 1.0);
            }
        }
        Click::Dismantle => crate::funnel_hooks::dismantle(host, level, pos, player),
    }
}

/// `BrassDiodeBlock.toggle` and the latches' `activated`.
pub fn toggle(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) {
    let Some(text) = text_at(&*host, level, pos) else { return };
    let (key, flags) = match id_of(&text) {
        LATCH | TOGGLE_LATCH => ("powering", BlockUpdateFlags::CLIENTS),
        id if Kind::of(id).is_some() => ("inverted", all()),
        _ => return,
    };
    let was = flag(&text, key);
    if write(host, level, pos, &set(&text, key, !was), flags) {
        let centre = pos.map(|v| f64::from(v) + 0.5);
        let pitch = if was { 0.5 } else { 0.6 };
        let _ = level.play_sound(host, "minecraft:block.lever.click", centre, SoundSource::Blocks, 0.3, pitch);
    }
}

// ---------------------------------------------------------------------------------------------
// The client
// ---------------------------------------------------------------------------------------------

/// What a player looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aimed {
    Tone(Pos, Dir, usize),
    Interval(Pos),
}

pub fn aimed(host: &dyn ClientHost) -> Option<Aimed> {
    let CrosshairTarget::Block { pos, hit, state, .. } = crate::contraptions::crosshair(host)? else {
        return None;
    };
    let text = host.block_state_string(state)?;
    let (pos, id, facing) = (at(pos), id_of(&text), facing_of(&text));
    if id == LINK {
        return aimed_tone(facing, pos, hit.point).map(|i| Aimed::Tone(pos, facing, i));
    }
    (Kind::of(id).is_some() && hits(diode_slot(facing), pos, hit.point, 0.25)).then_some(Aimed::Interval(pos))
}

// ---------------------------------------------------------------------------------------------
// Parts
// ---------------------------------------------------------------------------------------------

pub fn register(registrar: &mut dyn Registrar) {
    let link = registrar.block_key(LINK);
    registrar.block_part(link, LinkPart);
    let part: Arc<dyn BlockPart> = Arc::new(DiodePart);
    for id in DIODES {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_diode", Arc::clone(&part));
    }
}

struct LinkPart;

impl LinkPart {
    /// `RedstoneLinkBlock.updateTransmittedSignal`
    fn transmit(level: &mut dyn LevelWriteHost, pos: Pos, text: &str) {
        let mut power = level.best_neighbor_signal(pos);
        if redstone().links.get(&pos).is_some_and(|l| l.gauge) {
            power = 15;
        }
        if flag(text, "powered") != (power > 0)
            && let Some(new) = level.block_state_id(&set(text, "powered", power > 0))
        {
            level.set_block(pos, new, BlockUpdateFlags::CLIENTS);
        }
        redstone().transmit(pos, power);
    }
}

fn free(level: &dyn LevelHost, pos: Pos) -> bool {
    level.block_state(pos).is_some_and(|s| level.block_states().replaceable(s).unwrap_or(false))
}

impl BlockPart for LinkPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::StateForPlacement),
            Some(HookId::CanSurvive),
            Some(HookId::UpdateShape),
            Some(HookId::OnPlace),
            Some(HookId::NeighborChanged),
            Some(HookId::TickBlock),
            Some(HookId::BlockSignal),
            Some(HookId::IsSignalSource),
            Some(HookId::ShouldRedstoneWireConnectTo),
        ]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let face = dir_from_api(event.context.face);
        let pos = at(event.context.pos);
        if free(level, add(pos, face.opposite().vector())) {
            return Some(None);
        }
        Some(event.state.with(&level.block_states(), "facing", face.name()).ok())
    }

    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let facing = facing_of(&level.state_string(event.state)?);
        Some(!free(level, add(at(event.pos), facing.opposite().vector())))
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let facing = facing_of(&level.state_string(event.state)?);
        let loose = dir_from_api(event.direction) == facing.opposite()
            && level.block_states().replaceable(event.neighbour).unwrap_or(false);
        loose.then(|| level.block_state_id("minecraft:air"))?
    }

    fn on_place(&self, level: &mut dyn LevelWriteHost, event: &mut OnPlaceEvent) -> Flow {
        let _in = dims::enter(event.dimension);
        if event.state.block() != event.old.block()
            && !event.moved
            && dims::runs()
            && let Some(text) = level.state_string(event.state)
        {
            let pos = at(event.pos);
            set_state(pos, Some(&text));
            if !flag(&text, "receiver") {
                Self::transmit(level, pos, &text);
            }
        }
        Flow::Continue
    }

    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let _in = dims::enter(event.dimension);
        level.schedule_block_tick(at(event.pos), event.state.block(), 1);
    }

    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        let _in = dims::enter(event.dimension);
        let pos = at(event.pos);
        let text = level.state_string(event.state).filter(|t| !flag(t, "receiver"));
        if let Some(text) = text.filter(|_| dims::runs()) {
            Self::transmit(level, pos, &text);
            for cell in [pos, add(pos, facing_of(&text).opposite().vector())] {
                if let Some(state) = level.block_state(cell) {
                    level.update_neighbors(cell, state, NeighbourUpdate::Neighbours);
                }
            }
        }
        Flow::Cancel
    }

    fn block_signal(&self, level: &dyn LevelHost, event: &mut BlockSignalEvent) {
        let _in = dims::enter(event.dimension);
        event.signal = 0;
        let Some(text) = level.state_string(event.state).filter(|t| flag(t, "receiver")) else {
            return;
        };
        let side = dir_from_api(event.face).opposite();
        if dims::runs() && (!event.direct || side == facing_of(&text)) {
            event.signal = redstone().links.get(&at(event.pos)).map_or(0, |l| l.received);
        }
    }

    fn is_signal_source(&self, level: &dyn LevelHost, event: &mut IsSignalSourceEvent) {
        let text = level.state_string(event.state);
        event.source = text.is_some_and(|t| flag(&t, "receiver") && flag(&t, "powered"));
    }

    fn should_redstone_wire_connect_to(&self, _: &dyn LevelHost, event: &mut ShouldRedstoneWireConnectToEvent) {
        event.connected = event.direction.is_some();
    }
}

struct DiodePart;

/// `DiodeBlock.getInputSignal`, or a latch's `isPoweredOnSides`, on one side.
fn powered_from(level: &dyn LevelWriteHost, pos: Pos, side: Dir, direction: Direction) -> bool {
    let from = add(pos, side.vector());
    level.signal(from, direction) > 0
        || level
            .block_state(from)
            .and_then(|s| level.state_string(s))
            .is_some_and(|t| id_of(&t) == "minecraft:redstone_wire" && prop(&t, "power") != Some("0"))
}

fn input(level: &dyn LevelWriteHost, pos: Pos, side: Dir) -> bool {
    let direction = match side {
        Dir::Down => Direction::Down,
        Dir::Up => Direction::Up,
        Dir::North => Direction::North,
        Dir::South => Direction::South,
        Dir::West => Direction::West,
        Dir::East => Direction::East,
    };
    powered_from(level, pos, side, direction)
}

fn sides(level: &dyn LevelWriteHost, pos: Pos, facing: Dir) -> bool {
    let left = facing.clockwise(Axis::Y);
    input(level, pos, left) || input(level, pos, left.opposite())
}

/// `PoweredLatchBlock.tick`
fn latched(text: &str, back: bool, side: bool) -> String {
    let (was_back, was_side) = (flag(text, "powered"), flag(text, "powered_side"));
    let mut powering = flag(text, "powering");
    if was_back != back {
        if back {
            powering = true;
        } else if was_side {
            powering = false;
        }
    }
    if was_side != side {
        if side {
            powering = false;
        } else if was_back {
            powering = true;
        }
    }
    set(&set(&set(text, "powered", back), "powered_side", side), "powering", powering)
}

impl BlockPart for DiodePart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::NeighborChanged),
            Some(HookId::TickBlock),
            Some(HookId::BlockSignal),
            Some(HookId::IsSignalSource),
            Some(HookId::ShouldRedstoneWireConnectTo),
        ]
    }

    /// `checkTickOnNeighbor`. The template's own check follows and finds the tick scheduled.
    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let _in = dims::enter(event.dimension);
        let Some(text) = level.state_string(event.state) else { return };
        let (pos, facing) = (at(event.pos), facing_of(&text));
        let back = input(level, pos, facing) != flag(&text, "powered");
        let side = id_of(&text) == LATCH && sides(level, pos, facing) != flag(&text, "powered_side");
        if back || side {
            let delay = if Kind::of(id_of(&text)).is_some() { 2 } else { 1 };
            level.schedule_block_tick(pos, event.state.block(), delay);
        }
    }

    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        let _in = dims::enter(event.dimension);
        let Some(text) = level.state_string(event.state) else { return Flow::Cancel };
        let (pos, facing) = (at(event.pos), facing_of(&text));
        let (was, on) = (flag(&text, "powered"), input(level, pos, facing));
        let latch = Kind::of(id_of(&text)).is_none();
        let write = |new: &str, level: &mut dyn LevelWriteHost| {
            if new != text
                && let Some(state) = level.block_state_id(new)
            {
                level.set_block(pos, state, BlockUpdateFlags::CLIENTS);
            }
        };
        if id_of(&text) == LATCH {
            write(&latched(&text, on, sides(level, pos, facing)), level);
            return Flow::Cancel;
        }
        // `DiodeBlock.tick`: a pulse that is over already still counts.
        write(&set(&text, "powered", !was || on), level);
        if !was && !on {
            level.schedule_block_tick(pos, event.state.block(), if latch { 1 } else { 2 });
        }
        if !was && latch {
            let powering = !flag(&text, "powering");
            write(&set(&set(&text, "powered", true), "powering", powering), level);
        }
        Flow::Cancel
    }

    fn block_signal(&self, level: &dyn LevelHost, event: &mut BlockSignalEvent) {
        let _in = dims::enter(event.dimension);
        let on = level.state_string(event.state).is_some_and(|t| {
            dir_from_api(event.face).opposite() == facing_of(&t)
                && flag(&t, "powering") != flag(&t, "inverted")
        });
        event.signal = if on { 15 } else { 0 };
    }

    fn is_signal_source(&self, _: &dyn LevelHost, event: &mut IsSignalSourceEvent) {
        event.source = true;
    }

    fn should_redstone_wire_connect_to(&self, level: &dyn LevelHost, event: &mut ShouldRedstoneWireConnectToEvent) {
        event.connected = event.direction.is_some_and(|d| {
            let axis = dir_from_api(d).axis();
            let text = level.state_string(event.state).unwrap_or_default();
            if id_of(&text) == LATCH { axis != Axis::Y } else { axis == facing_of(&text).axis() }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a pulse block with an input that is on for `held` ticks: when its output is on.
    fn run(kind: Kind, interval: i32, held: usize, ticks: usize) -> Vec<usize> {
        let mut diode = Diode::new(kind, Dir::North);
        diode.set_interval(interval);
        let mut powering = false;
        (0..ticks)
            .filter(|t| {
                powering = diode.step(*t < held, powering);
                powering
            })
            .collect()
    }

    #[test]
    fn a_pulse_repeater_answers_once_with_two_ticks() {
        assert_eq!(run(Kind::Repeater, 10, 40, 60), [8, 9]);
        assert_eq!(run(Kind::Repeater, 10, 2, 60), [8, 9]);
    }

    #[test]
    fn a_pulse_extender_holds_on() {
        assert_eq!(run(Kind::Extender, 5, 3, 20), [0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_pulse_timer_runs_until_it_is_powered() {
        assert_eq!(run(Kind::Timer, 20, 0, 45), [0, 19, 20, 39, 40]);
        assert_eq!(run(Kind::Timer, 20, 45, 45), [0; 0]);
    }

    #[test]
    fn intervals_read_as_they_are_set() {
        for (row, value, label) in [(0, 1, "2t"), (0, 45, "45t"), (1, 5, "5s"), (2, 3, "3m")] {
            let mut diode = Diode::new(Kind::Repeater, Dir::North);
            diode.set_interval(interval_of(row, value));
            assert_eq!(diode.label(), label);
            assert_eq!(diode.setting(), (row, if value == 1 { 2 } else { value }));
        }
    }

    #[test]
    fn a_latch_keeps_what_it_was_told() {
        let off = "create:powered_latch[facing=north,powered=false,powered_side=false,powering=false]";
        let set_ = latched(off, true, false);
        assert!(flag(&set_, "powering"));
        let kept = latched(&set_, false, false);
        assert!(flag(&kept, "powering"));
        assert!(!flag(&latched(&kept, false, true), "powering"));
    }

    fn link(text: &str, r: &mut Redstone, pos: Pos) {
        r.set_state(pos, Some(text));
        r.set_online(pos, true);
    }

    #[test]
    fn links_hear_the_strongest_in_range() {
        let mut r = Redstone::default();
        let (tx, rx) = ("create:redstone_link[facing=up]", "create:redstone_link[facing=up,receiver=true]");
        link(rx, &mut r, [0, 0, 0]);
        link(tx, &mut r, [255, 0, 0]);
        link(tx, &mut r, [3, 0, 0]);
        r.transmit([255, 0, 0], 9);
        assert_eq!(r.links[&[0, 0, 0]].received, 9);
        r.transmit([3, 0, 0], 12);
        assert_eq!(r.links[&[0, 0, 0]].received, 12);
        r.set_state([3, 0, 0], None);
        assert_eq!(r.links[&[0, 0, 0]].received, 9);
        r.set_online([255, 0, 0], false);
        assert_eq!(r.links[&[0, 0, 0]].received, 0);
        link(tx, &mut r, [-256, 0, 0]);
        r.transmit([-256, 0, 0], 15);
        assert_eq!(r.links[&[0, 0, 0]].received, 0);
    }

    #[test]
    fn the_two_slots_are_apart() {
        for facing in Dir::ALL {
            for i in 0..2 {
                let centre = link_slot(facing, i == 0).centre.map(f64::from);
                assert_eq!(aimed_tone(facing, [0; 3], centre), Some(i), "{facing:?}");
            }
        }
    }
}
