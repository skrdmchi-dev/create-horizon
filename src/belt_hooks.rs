//! Horizon side of Mechanical Belts: placement, interaction, server tick and client passengers.
use std::collections::HashMap;

use mod_api::{
    BlockFace, BlockUpdateFlags, ClientHost, CrosshairTarget, EntityRef, Hand, Host, ItemKey,
    ItemStack, LevelRef, ParticleOptions, ServerHost, SoundSource, StateCollision, SupportType,
};

use crate::belts::{BeltAccess, BeltSegment, BeltWorld, Carry, Casing, Ejected, Lookup, carry};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::pressing::{
    BeltDecision, BeltPressContext, BeltPressState, PressMode, belt_held, belt_received,
};
use crate::engine::transport::{
    self, Chain, DEFAULT_MAX_LENGTH, Part, ProcessingResult, ProcessingUpdate, Pulley, Space,
    Stack, Transported,
};
use crate::deployer_hooks;
use crate::funnel_hooks::{self, Funnels};
use crate::funnels::FunnelState;
use crate::recipes::{self, HeldItem, MachineStorage};
use crate::tunnels::{self, TunnelState, Tunnels, above, takes_items};
use crate::world_kinetics::{KineticWorld, axis_from_str};
use crate::{CreateState, is_replaceable_state, make_stack, parse_state_str, state};

/// Small deterministic stand-in for `TransportedItemStack`'s shared `java.util.Random`.
#[derive(Default)]
pub struct BeltRandom(u32);

impl BeltRandom {
    pub fn next(&mut self, bound: u32) -> u32 {
        let mut x = if self.0 == 0 { 0x9E37_79B9 } else { self.0 };
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x % bound
    }
}

pub fn block_string(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<String> {
    level
        .block_state(host, pos)
        .and_then(|bs| host.block_state_string(bs))
}

fn lookup(host: &dyn Host, level: LevelRef, pos: Pos) -> Lookup {
    match block_string(host, level, pos) {
        None => Lookup::Unloaded,
        Some(s) => BeltSegment::from_state(&s).map_or(Lookup::Other, Lookup::Belt),
    }
}

/// `ShaftBlock.isShaft`: plain shafts only, never encased ones.
fn shaft_axis(state: &str) -> Option<Axis> {
    let parsed = parse_state_str(state);
    (parsed.id == "create:shaft").then(|| parsed.axis.map_or(Axis::Y, axis_from_str))
}

/// `BeltConnectorItem.canConnect`.
fn can_connect(
    host: &dyn Host,
    level: LevelRef,
    kinetics: &KineticWorld,
    first: Pos,
    second: Pos,
) -> Option<Chain> {
    let pulley = |pos: Pos| {
        let axis = block_string(host, level, pos).as_deref().and_then(shaft_axis);
        Pulley {
            pos,
            axis: axis.unwrap_or(Axis::Y),
            rpm: kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm),
            loaded: true,
            shaft: axis.is_some(),
        }
    };
    transport::connect(pulley(first), pulley(second), DEFAULT_MAX_LENGTH, |pos| {
        match block_string(host, level, pos) {
            Some(s) => match shaft_axis(&s) {
                Some(axis) => Space::Shaft(axis),
                None if is_replaceable_state(&s) => Space::Replaceable,
                None => Space::Blocked,
            },
            None => Space::Blocked,
        }
    })
    .ok()
}

/// What a right click with `held` on `state` does to a belt or its shafts, decided the same way
/// on both sides so the client swings and never falls through to a vanilla use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeltClick {
    /// Puts a casing on the belt, or takes it off.
    Encase(Casing),
    ClearConnector,
    Connect,
    /// Connector on an existing belt: consumed, as extending belts is not ported yet.
    Refuse,
    AddPulley,
    RemovePulley,
    TakeItems,
    PutPackage,
}

pub fn classify(state: &str, held: Option<&str>, sneaking: bool) -> Option<BeltClick> {
    let belt = BeltSegment::from_state(state);
    if held == Some("create:belt_connector") {
        if sneaking {
            return Some(BeltClick::ClearConnector);
        }
        if belt.is_some() {
            return Some(BeltClick::Refuse);
        }
        return shaft_axis(state).map(|_| BeltClick::Connect);
    }
    let belt = belt?;
    if sneaking {
        return None;
    }
    match held {
        None => Some(BeltClick::TakeItems),
        Some(id) if crate::packages::is_package(id) => Some(BeltClick::PutPackage),
        Some("create:shaft") if belt.part == Part::Middle => Some(BeltClick::AddPulley),
        Some("create:wrench") if belt.casing != Casing::None => {
            Some(BeltClick::Encase(Casing::None))
        }
        Some("create:wrench") if belt.part == Part::Pulley => Some(BeltClick::RemovePulley),
        // Belts must not fall through to the generic wrench rotation.
        Some("create:wrench") => Some(BeltClick::Refuse),
        Some(id) => Casing::from_item(id).map(BeltClick::Encase),
    }
}

fn is_creative(server: &dyn ServerHost, player: u128) -> bool {
    server
        .player(player)
        .and_then(|p| p.is_creative(server))
        .unwrap_or(false)
}

pub fn set_state(server: &mut dyn ServerHost, level: LevelRef, pos: Pos, state: &str) -> bool {
    let Some(new_state) = server.block_state_id(state) else {
        return false;
    };
    level
        .set_block(
            server,
            pos,
            new_state,
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
        )
        .is_ok()
}

pub fn is_wet(state: &str) -> bool {
    state.starts_with("minecraft:water") || state.contains("waterlogged=true")
}

/// `BeltBlock.isBlockCoveringBelt`.
pub fn covers_belt(host: &dyn ServerHost, level: LevelRef, pos: Pos) -> bool {
    use mod_api::HostBlockStates;
    let Some(block) = level.block_state(host, pos) else {
        return false;
    };
    let name = host.block_state_string(block).unwrap_or_default();
    if name.starts_with("create:crushing_wheel_controller")
        || TunnelState::from_state(&name).is_some()
        || FunnelState::from_state(&name).is_some_and(|f| f.facing != Dir::Up)
    {
        return false;
    }
    let boxes = match host.block_states().collision(block) {
        Some(StateCollision::Fixed(b) | StateCollision::Contextual(b)) => b,
        _ => return false,
    };
    let bound = |i: usize, pick: fn(f64, f64) -> f64| boxes.iter().map(|b| b[i]).reduce(pick);
    let (Some(x0), Some(x1)) = (bound(0, f64::min), bound(3, f64::max)) else {
        return false;
    };
    let (Some(z0), Some(z1)) = (bound(2, f64::min), bound(5, f64::max)) else {
        return false;
    };
    x1 - x0 >= 0.5 && z1 - z0 >= 0.5 && bound(1, f64::min).is_some_and(|y| y <= 0.0)
}

/// Runs a [`BeltClick`] on the server. Returns whether it did anything.
pub fn click_server(
    server: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    block: &str,
    player: u128,
    click: BeltClick,
) -> bool {
    match click {
        BeltClick::Refuse => false,
        BeltClick::ClearConnector => {
            if let Ok(mut st) = state().lock() {
                st.belt_first.remove(&player);
            }
            true
        }
        BeltClick::Connect => connect_server(server, level, pos, player),
        BeltClick::Encase(casing) => {
            let Some(old) = BeltSegment::from_state(block) else {
                return false;
            };
            // `BeltBlockEntity.setCasingType`
            if old.casing != casing {
                let shown = old.casing.block().and_then(|id| server.block_state_id(id));
                if let Some(shown) = shown {
                    let _ = level.block_break_effect(server, pos, shown);
                }
                let new = BeltSegment {
                    casing,
                    covered: old.slope == transport::Slope::Horizontal
                        && covers_belt(server, level, above(pos)),
                    ..old
                };
                set_state(server, level, pos, &new.state_string(is_wet(block)));
            }
            if casing != Casing::None {
                let at = pos.map(|v| f64::from(v) + 0.5);
                let sound = "minecraft:block.wood.place";
                let _ = level.play_sound(server, sound, at, SoundSource::Blocks, 1.0, 0.8);
            }
            true
        }
        BeltClick::AddPulley | BeltClick::RemovePulley => {
            let Some(mut segment) = BeltSegment::from_state(block) else {
                return false;
            };
            let adding = click == BeltClick::AddPulley;
            segment.part = if adding { Part::Pulley } else { Part::Middle };
            if !set_state(server, level, pos, &segment.state_string(is_wet(block))) {
                return false;
            }
            if adding {
                crate::consume_held_in_survival(server, player, "create:shaft");
            } else if !is_creative(server, player) {
                if let (Some(p), Some(shaft)) =
                    (server.player(player), make_stack(server, "create:shaft", 1))
                {
                    let _ = p.give_stack(server, shaft);
                }
            }
            true
        }
        BeltClick::PutPackage => {
            let held = server.player(player).and_then(|p| {
                let slot = p.selected_slot(server)? as u32;
                p.inventory_slots(server)?.into_iter().find(|(s, _)| *s == slot).map(|(_, stack)| stack)
            });
            let Some(stack) = held.and_then(|s| to_stack(server, &s)) else { return true };
            let id = stack.payload.item().id(server);
            let left = match state().lock() {
                Ok(mut st) if crate::packages::is_package(&id) => {
                    let angle = st.belt_random.next(360) as i32;
                    st.belts.insert_item(pos, stack, angle, false).count
                }
                _ => return true,
            };
            if left == 0 {
                crate::consume_held_in_survival(server, player, &id);
            }
            true
        }
        BeltClick::TakeItems => {
            let (taken, pitch) = match state().lock() {
                Ok(mut st) => {
                    let pitch = 1.0 + st.belt_random.next(1000) as f32 / 1000.0;
                    (st.belts.take_items(pos), pitch)
                }
                Err(_) => return false,
            };
            if taken.is_empty() {
                return true;
            }
            if let Some(p) = server.player(player) {
                for stack in taken {
                    if let Some(stack) = to_item(&stack) {
                        let _ = p.give_stack(server, stack);
                    }
                }
            }
            let _ = level.play_sound(
                server,
                "minecraft:entity.item.pickup",
                std::array::from_fn(|i| f64::from(pos[i]) + 0.5),
                SoundSource::Players,
                0.2,
                pitch,
            );
            true
        }
    }
}

/// `BeltConnectorItem.useOn`, server side.
fn connect_server(server: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128) -> bool {
    let first = state()
        .lock()
        .ok()
        .and_then(|st| st.belt_first.get(&player).copied());
    // Forget a first shaft that is gone or too far away.
    let first = first.filter(|f| {
        let distance: f64 = (0..3).map(|i| f64::from(f[i] - pos[i]).powi(2)).sum();
        distance < (DEFAULT_MAX_LENGTH * 2.0).powi(2)
            && block_string(server, level, *f)
                .as_deref()
                .and_then(shaft_axis)
                .is_some()
    });
    let Some(first) = first else {
        if let Ok(mut st) = state().lock() {
            st.belt_first.insert(player, pos);
        }
        return true;
    };
    let chain = match state().lock() {
        Ok(st) => can_connect(server, level, &st.kinetics, first, pos),
        Err(_) => None,
    };
    let Some(chain) = chain else {
        return false;
    };
    create_belts(server, level, &chain);
    crate::consume_held_in_survival(server, player, "create:belt_connector");
    if let Ok(mut st) = state().lock() {
        st.belt_first.remove(&player);
    }
    true
}

/// `BeltConnectorItem.createBelts`.
fn create_belts(server: &mut dyn ServerHost, level: LevelRef, chain: &Chain) {
    let (first, last) = (
        chain.segments[0].pos,
        chain.segments[chain.segments.len() - 1].pos,
    );
    let _ = level.play_sound(
        server,
        "minecraft:block.wool.place",
        std::array::from_fn(|i| f64::from(first[i] + last[i]) / 2.0 + 0.5),
        SoundSource::Blocks,
        0.5,
        1.0,
    );
    for segment in &chain.segments {
        let wet = block_string(server, level, segment.pos).is_some_and(|s| is_wet(&s));
        let belt = BeltSegment {
            facing: chain.facing,
            slope: chain.slope,
            part: segment.part,
            casing: Casing::None,
            covered: false,
        };
        set_state(server, level, segment.pos, &belt.state_string(wet));
    }
}

pub fn to_stack(host: &dyn Host, item: &ItemStack) -> Option<Stack<ItemStack>> {
    let count = item.count();
    let mut payload = item.clone();
    payload.set_count(1).ok()?;
    Some(Stack {
        maximum: host.max_stack_size(item.item()).unwrap_or(64),
        payload,
        count,
    })
}

pub fn to_item(stack: &Stack<ItemStack>) -> Option<ItemStack> {
    let mut item = stack.payload.clone();
    item.set_count(stack.count).ok()?;
    Some(item)
}

struct ServerAccess<'a> {
    host: &'a mut dyn ServerHost,
    level: LevelRef,
    names: &'a HashMap<ItemKey, String>,
    kinetics: &'a mut KineticWorld,
    storage: &'a mut MachineStorage,
    random: &'a mut BeltRandom,
    particles: &'a mut Vec<([f64; 3], String, u32, bool)>,
    funnels: &'a mut Funnels,
    tunnels: &'a mut Tunnels<ItemStack>,
    flapped: &'a mut Vec<Pos>,
}

impl ServerAccess<'_> {
    /// The Deployer's answer, if the machine above the belt is one.
    fn deploy(
        &mut self,
        pos: Pos,
        item: &mut Transported<ItemStack>,
        holding: bool,
    ) -> Option<ProcessingUpdate<ItemStack>> {
        let node = self.kinetics.nodes.get(&pos).filter(|n| n.block_id == deployer_hooks::ID)?;
        let at = (pos, node.facing, node.rpm);
        Some(deployer_hooks::on_belt(
            self.host,
            self.level,
            self.names,
            self.storage,
            self.random,
            self.particles,
            at,
            item,
            holding,
        ))
    }
}

impl BeltAccess<ItemStack> for ServerAccess<'_> {
    fn accepts_input(&self, pos: Pos) -> bool {
        block_string(self.host, self.level, pos).is_some_and(|s| {
            matches!(
                parse_state_str(&s).id,
                "create:depot"
                    | "create:basin"
                    | "create:millstone"
                    | crate::spout_hooks::DRAIN
                    | "create:chute"
                    | "create:smart_chute"
                    | crate::saw::ID
                    | crate::crusher::ID
            ) || FunnelState::from_state(&s).is_some()
        })
    }

    fn belt_funnel(&self, pos: Pos) -> Option<FunnelState> {
        self.funnels.get(pos).map(|f| f.state).filter(|s| s.belt.is_some())
    }

    fn feed_funnel(&mut self, pos: Pos, stack: &Stack<ItemStack>) -> Option<Stack<ItemStack>> {
        funnel_hooks::feed_from_belt(
            self.host,
            self.level,
            self.storage,
            self.names,
            self.funnels,
            self.flapped,
            pos,
            stack,
        )
    }

    fn tunnels(&mut self) -> Option<&mut Tunnels<ItemStack>> {
        Some(self.tunnels)
    }

    fn lets(&self, filter: &ItemStack, item: &ItemStack) -> bool {
        crate::filters::test(&*self.host, Some(filter), item)
    }

    fn neighbour_passes(&self, pos: Pos, item: &ItemStack) -> bool {
        self.funnels.get(pos).is_none_or(|f| f.passes(&*self.host, item))
    }

    fn random(&mut self, bound: u32) -> u32 {
        self.random.next(bound)
    }

    fn takes_from(&self, pos: Pos, _side: Dir) -> bool {
        if let Some(chute) = self.storage.chutes.get(pos) {
            return chute.open_to_input;
        }
        block_string(self.host, self.level, pos).is_some_and(|s| takes_items(&s))
    }

    fn insert(
        &mut self,
        pos: Pos,
        item: &Transported<ItemStack>,
        side: Dir,
        simulate: bool,
    ) -> Stack<ItemStack> {
        if self.funnels.get(pos).is_some() {
            return funnel_hooks::feed_from_belt_end(
                self.host,
                self.level,
                self.storage,
                self.names,
                self.funnels,
                pos,
                &item.stack,
                simulate,
            );
        }
        let mut left = item.stack.clone();
        if let Some(chute) = self.storage.chutes.get_mut(pos) {
            if chute.open_to_input {
                left.count -= chute.insert(&item.stack, simulate, &crate::filters::lets(&*self.host));
            }
            return left;
        }
        let Some(block) = block_string(self.host, self.level, pos) else {
            return left;
        };
        let held = HeldItem::of(self.host, &item.stack.payload).with_count(left.count);
        match parse_state_str(&block).id {
            "create:depot" => {
                if self.storage.depots.get(&pos).is_none_or(|h| h.count == 0) {
                    if !simulate {
                        self.storage.put_on_depot(pos, held, (side.axis() != Axis::Y).then_some(side), item.angle);
                    }
                    left.count = 0;
                }
            }
            "create:basin" => {
                left.count = self.storage.basin(pos).insert(held.kind(), left.count, left.maximum, simulate);
            }
            crate::millstone::ID => {
                let mill = self.storage.millstones.entry(pos).or_default();
                left.count -= mill.insert(&held, left.maximum, simulate);
            }
            crate::spout_hooks::DRAIN => {
                let drain = self.storage.drains.entry(pos).or_default();
                left.count -= drain.insert(&held, side, item.side_offset, simulate);
            }
            crate::saw::ID if block.contains("facing=up") => {
                if self.storage.saws.get(&pos).is_none_or(|s| s.is_empty()) {
                    if !simulate {
                        self.storage.saws.entry(pos).or_default().insert(held, &crate::filters::lets_id(&*self.host));
                    }
                    left.count -= 1;
                }
            }
            crate::crusher::ID if crate::crusher::takes_from_side(&block, side) => {
                let mut trial;
                let crusher = self.storage.crushers.entry(pos).or_default();
                let into = if simulate {
                    trial = crusher.clone();
                    &mut trial
                } else {
                    crusher
                };
                if into.insert(held) {
                    left.count = 0;
                }
            }
            _ => {}
        }
        left
    }

    fn feed_crusher(&mut self, pos: Pos, movement: Dir, stack: &Stack<ItemStack>) -> Option<bool> {
        let block = block_string(self.host, self.level, pos)?;
        if !crate::crusher::faces(&block, movement) {
            return None;
        }
        let crusher = self.storage.crushers.entry(pos).or_default();
        Some(crusher.insert(HeldItem::of(self.host, &stack.payload).with_count(stack.count)))
    }

    fn solid_side(&self, pos: Pos, side: Dir) -> bool {
        let face = match side {
            Dir::Down => BlockFace::Down,
            Dir::Up => BlockFace::Up,
            Dir::North => BlockFace::North,
            Dir::South => BlockFace::South,
            Dir::West => BlockFace::West,
            Dir::East => BlockFace::East,
        };
        self.level
            .block_face_sturdy(self.host, pos, face, SupportType::Full)
            .unwrap_or(false)
    }

    fn has_processor(&self, pos: Pos) -> bool {
        self.storage.spouts.contains_key(&pos) || self.kinetics
            .nodes
            .get(&pos)
            .is_some_and(|n| matches!(n.block_id.as_str(), "create:mechanical_press" | deployer_hooks::ID))
    }

    fn processing_blocked(&self, pos: Pos) -> bool {
        let above = [pos[0], pos[1] + 1, pos[2]];
        let state = block_string(self.host, self.level, above).unwrap_or_default();
        if state.is_empty() || state == "minecraft:air" || parse_state_str(&state).id.ends_with("funnel") {
            return false;
        }
        let [x, y, z] = above.map(f64::from);
        self.level
            .has_collisions(self.host, [x, y, z, x + 1.0, y + 1.0, z + 1.0])
            .unwrap_or(false)
    }

    fn received(
        &mut self,
        processor: Pos,
        item: &mut Transported<ItemStack>,
    ) -> ProcessingUpdate<ItemStack> {
        if let Some(update) = crate::spout_hooks::on_belt(self.host, self.storage, self.random, processor, item, false) {
            return update;
        }
        if let Some(update) = self.deploy(processor, item, false) {
            return update;
        }
        let recipe = self
            .names
            .get(&item.stack.payload.item())
            .and_then(|id| recipes::pressing_result(id))
            .is_some();
        let Some(press) = self.kinetics.nodes.get_mut(&processor) else {
            return ProcessingResult::Pass.into();
        };
        let entry = belt_received(&mut press.press_cycle, press.rpm, || recipe);
        if entry.started {
            press.press_mode = PressMode::Belt;
            press.prev_press_ticks = 0;
        }
        decision(entry.decision).into()
    }

    fn held(
        &mut self,
        processor: Pos,
        item: &mut Transported<ItemStack>,
    ) -> ProcessingUpdate<ItemStack> {
        if let Some(update) = crate::spout_hooks::on_belt(self.host, self.storage, self.random, processor, item, true) {
            return update;
        }
        if let Some(update) = self.deploy(processor, item, true) {
            return update;
        }
        let Some(press) = self.kinetics.nodes.get(&processor) else {
            return ProcessingResult::Pass.into();
        };
        let press_state = BeltPressState {
            running: press.press_cycle.running,
            ticks: press.press_cycle.ticks,
            rpm: press.rpm,
            bulk: false,
        };
        let mut context = PressRecipes {
            host: self.host,
            names: self.names,
            random: self.random,
            pressed: None,
        };
        let held = belt_held(item, press_state, &mut context);
        if let Some(id) = context.pressed {
            self.particles.push((
                [
                    f64::from(processor[0]) + 0.5,
                    f64::from(processor[1]) - 1.0,
                    f64::from(processor[2]) + 0.5,
                ],
                id,
                12,
                false,
            ));
        }
        ProcessingUpdate {
            decision: decision(held.decision),
            conversion: Some(held.conversion),
        }
    }
}

fn decision(d: BeltDecision) -> ProcessingResult {
    match d {
        BeltDecision::Pass => ProcessingResult::Pass,
        BeltDecision::Hold => ProcessingResult::Hold,
    }
}

struct PressRecipes<'a> {
    host: &'a dyn Host,
    names: &'a HashMap<ItemKey, String>,
    random: &'a mut BeltRandom,
    pressed: Option<String>,
}

impl BeltPressContext<ItemStack> for PressRecipes<'_> {
    fn process(&mut self, input: &Transported<ItemStack>) -> Option<Vec<Stack<ItemStack>>> {
        let id = self.names.get(&input.stack.payload.item())?;
        let (out, count) = recipes::pressing_result(id)?;
        let result = to_stack(self.host, &make_stack(self.host, out, count)?)?;
        self.pressed = Some(id.clone());
        Some(vec![result])
    }

    fn upright(&mut self, _stack: &Stack<ItemStack>) -> bool {
        false
    }

    fn create_angle(&mut self) -> i32 {
        self.random.next(360) as i32
    }

    fn on_source_copy(&mut self, _input: &Stack<ItemStack>) {}
}

/// Belt work of one server tick, applied once the state lock is released.
#[derive(Default)]
pub struct BeltWrites {
    ejected: Vec<Ejected<ItemStack>>,
    remains: Vec<(Pos, BeltSegment)>,
    orphans: Vec<Pos>,
    discards: Vec<EntityRef>,
    shrinks: Vec<(EntityRef, ItemStack)>,
    carried: Vec<(EntityRef, Carry)>,
}

/// Whether a machine can push its output into the block at `pos`.
pub(crate) fn takes_from_machine(
    host: &dyn Host,
    level: LevelRef,
    st: &CreateState,
    pos: Pos,
) -> bool {
    st.belts.segment(pos).is_some()
        || block_string(host, level, pos).is_some_and(|s| {
            matches!(
                parse_state_str(&s).id,
                "create:depot"
                    | "create:basin"
                    | "create:millstone"
                    | crate::spout_hooks::DRAIN
                    | "create:chute"
                    | "create:smart_chute"
            ) || (parse_state_str(&s).id == crate::saw::ID && s.contains("facing=up"))
                || s.starts_with(crate::crusher::ID)
        })
}

/// `DirectBeltInputBehaviour.handleInsertion` from a machine: returns how many are left.
pub(crate) fn insert_from_machine(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    item: &crate::recipes::HeldItem,
    side: Dir,
) -> u32 {
    crate::ensure_item_cache(host, st);
    let Some(stack) = item.with_count(1).stack(host).and_then(|s| to_stack(host, &s)) else {
        return item.count;
    };
    let CreateState {
        belts,
        kinetics,
        storage,
        item_names,
        belt_random,
        pending_item_particles,
        funnels,
        tunnels,
        ..
    } = st;
    let angle = belt_random.next(360) as i32;
    let moving = Transported::new(
        Stack {
            count: item.count,
            ..stack
        },
        angle,
    );
    let mut access = ServerAccess {
        host,
        level,
        names: item_names,
        kinetics,
        storage,
        random: belt_random,
        particles: pending_item_particles,
        funnels,
        tunnels,
        flapped: &mut Vec::new(),
    };
    belts.insert_at(&mut access, pos, &moving, side, false).count
}

/// Breaks and rebuilds chains. Runs before the kinetic solve so new belts turn the same tick.
pub(crate) fn update_chains(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    writes: &mut BeltWrites,
) {
    if st.belts.is_empty() {
        return;
    }
    let broken = st.belts.take_broken();
    writes.ejected.extend(broken.ejected);
    writes.remains.extend(broken.remains);
    if st.tick_counter % 20 == 0 {
        for pos in st.belts.forget_missing(|p| lookup(host, level, p)) {
            st.kinetics.nodes.remove(&pos);
            st.kinetics.dirty = true;
        }
    }
    let rebuilt = st.belts.rebuild(|p| lookup(host, level, p));
    writes.orphans.extend(rebuilt.orphans);
    for (pos, segment, link) in rebuilt.links {
        st.kinetics.set_belt(pos, segment, link);
    }
    crate::persistence::fill_belts(&mut st.belts, &mut st.saves);
}

/// `BeltBlockEntity.tick` and `BeltBlock.entityInside`. Runs after the presses have advanced.
pub(crate) fn tick_belts(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    world_items: &[(EntityRef, ItemStack, [f64; 3])],
    taken: &mut std::collections::HashSet<usize>,
    writes: &mut BeltWrites,
    flapped: &mut Vec<Pos>,
) {
    if st.belts.is_empty() {
        return;
    }
    crate::ensure_item_cache(host, st);
    let CreateState {
        belts,
        kinetics,
        storage,
        item_names,
        belt_random,
        pending_item_particles,
        funnels,
        tunnels,
        ..
    } = st;
    let speeds: HashMap<Pos, f32> = belts
        .chains()
        .map(|(p, _)| (p, kinetics.nodes.get(&p).map_or(0.0, |n| n.rpm)))
        .collect();
    tunnels.tick_flaps();
    let mut access = ServerAccess {
        host,
        level,
        names: item_names,
        kinetics,
        storage,
        random: belt_random,
        particles: pending_item_particles,
        funnels,
        tunnels,
        flapped,
    };
    let ejected = belts.tick(|p| speeds.get(&p).copied().unwrap_or(0.0), &mut access);
    writes.ejected.extend(ejected);
    writes.ejected.extend(tunnels::tick(belts, &mut access));

    for (i, (entity, stack, at)) in world_items.iter().enumerate() {
        if taken.contains(&i) {
            continue;
        }
        let Some(cell) = touched_belt(belts, *at, 0.125, 0.25) else {
            continue;
        };
        // An item still rising was just thrown off a belt.
        if entity.velocity(host).is_none_or(|v| v[1] > 0.0) {
            continue;
        }
        let Some(stack) = to_stack(host, stack) else {
            continue;
        };
        let count = stack.count;
        let left = belts.insert_item(cell, stack, belt_random.next(360) as i32, false);
        if left.count != count {
            // Later machines this tick must not process an item the belt already has.
            taken.insert(i);
        }
        if left.count == 0 {
            writes.discards.push(*entity);
        } else if left.count != count {
            if let Some(left) = to_item(&left) {
                writes.shrinks.push((*entity, left));
            }
        }
    }

    let players: Vec<EntityRef> = level
        .online_players(host)
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.entity())
        .collect();
    let mut seen: Vec<EntityRef> = Vec::new();
    for (_, chain) in belts.chains() {
        if chain.rpm.abs() < 1.0 || !chain.slope.transports() {
            continue;
        }
        let (a, b) = (chain.segments[0], chain.segments[chain.segments.len() - 1]);
        let min = std::array::from_fn(|i| f64::from(a[i].min(b[i])));
        let mut max: [f64; 3] = std::array::from_fn(|i| f64::from(a[i].max(b[i])) + 1.0);
        max[1] += 0.5;
        for entity in level.entities_in(host, min, max).unwrap_or_default() {
            // Players move themselves on their own client; items were handled above.
            if seen.contains(&entity)
                || players.contains(&entity)
                || host.item_entity(entity).is_some()
                || crate::package_entity::is(entity)
            {
                continue;
            }
            let Some(at) = entity.position(host) else {
                continue;
            };
            let Some(cell) = touched_belt(belts, at, 0.0, 0.0) else {
                continue;
            };
            if let Some(segment) = belts.segment(cell) {
                let rpm = kinetics.nodes.get(&cell).map_or(0.0, |n| n.rpm);
                if let Some(c) = carry(segment, rpm, cell, at, false) {
                    seen.push(entity);
                    writes.carried.push((entity, c));
                }
            }
        }
    }
}

/// The transporting belt an entity's box touches, preferring the block its feet are in.
fn touched_belt(
    belts: &BeltWorld<ItemStack>,
    at: [f64; 3],
    half_width: f64,
    height: f64,
) -> Option<Pos> {
    let transports = |p: &Pos| belts.segment(*p).is_some_and(|s| s.slope.transports());
    let feet = at.map(|v| v.floor() as i32);
    if transports(&feet) {
        return Some(feet);
    }
    let low = [at[0] - half_width, at[1], at[2] - half_width].map(|v| v.floor() as i32);
    let high = [at[0] + half_width, at[1] + height, at[2] + half_width].map(|v| v.floor() as i32);
    for y in low[1]..=high[1] {
        for x in low[0]..=high[0] {
            for z in low[2]..=high[2] {
                if transports(&[x, y, z]) {
                    return Some([x, y, z]);
                }
            }
        }
    }
    // Standing on the lip of a slope: `updateEntityAfterFallOn` looks one block down.
    let below = [feet[0], feet[1] - 1, feet[2]];
    transports(&below).then_some(below)
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: BeltWrites) {
    for (pos, segment) in writes.remains {
        // Only ever replace a belt: the state may be stale or from another dimension.
        let Some(now) = block_string(host, level, pos) else {
            continue;
        };
        if BeltSegment::from_state(&now).is_none() {
            continue;
        }
        if let Some(old) = level.block_state(host, pos) {
            let _ = level.block_break_effect(host, pos, old);
        }
        let wet = is_wet(&now);
        let replacement = if segment.has_pulley() {
            format!(
                "create:shaft[axis={},waterlogged={wet}]",
                segment.rotation_axis().name()
            )
        } else if wet {
            "minecraft:water".to_owned()
        } else {
            "minecraft:air".to_owned()
        };
        set_state(host, level, pos, &replacement);
    }
    for pos in writes.orphans {
        if matches!(lookup(host, level, pos), Lookup::Belt(_)) {
            let _ = level.destroy_block(host, pos, true, None, false);
        }
    }
    for entity in writes.discards {
        let _ = entity.discard(host);
    }
    for (entity, stack) in writes.shrinks {
        if let Some(item) = host.item_entity(entity) {
            let _ = item.set_stack(host, stack);
        }
    }
    for (stack, at, velocity) in writes.ejected {
        if let Some(stack) = to_item(&stack) {
            let _ = level.spawn_item_with_motion(host, at[0], at[1], at[2], stack, velocity, 10);
        }
    }
    for (entity, c) in writes.carried {
        let _ = entity.reset_fall_distance(host);
        for step in c.moves.into_iter().filter(|m| *m != [0.0; 3]) {
            let _ = entity.move_self(host, step);
        }
        if c.past_slope_y != 0.0 && over_belt(host, level, entity.position(host)) {
            let _ = entity.move_self(host, [0.0, c.past_slope_y, 0.0]);
        }
    }
}

fn over_belt(host: &dyn Host, level: LevelRef, at: Option<[f64; 3]>) -> bool {
    let Some(at) = at else { return false };
    let feet = at.map(|v| v.floor() as i32);
    [feet, [feet[0], feet[1] - 1, feet[2]]]
        .into_iter()
        .any(|p| matches!(lookup(host, level, p), Lookup::Belt(_)))
}

/// `BeltMovementHandler` for the local player, whose movement the client owns.
pub fn carry_local_player(host: &mut dyn ClientHost) {
    let (Some(level), Some(player)) = (host.client_session().client_level(), host.local_player())
    else {
        return;
    };
    let down = |k: &str| host.mapping(k).ok().flatten().is_some_and(|m| m.down);
    if down("key.sneak")
        || player.abilities(host).is_some_and(|a| a.flying)
        || player.is_spectator(host).unwrap_or(false)
    {
        return;
    }
    let Some(at) = player.entity().position(host) else {
        return;
    };
    let walking = ["key.forward", "key.back", "key.left", "key.right"]
        .into_iter()
        .any(down);
    let found = state().lock().ok().and_then(|st| {
        if st.belts.is_empty() {
            return None;
        }
        let cell = touched_belt(&st.belts, at, 0.3, 0.0)?;
        let rpm = st.kinetics.nodes.get(&cell)?.rpm;
        Some((cell, rpm))
    });
    let Some((cell, rpm)) = found else { return };
    // The client's own level decides, so nothing happens in another dimension.
    let Lookup::Belt(segment) = lookup(host, level, cell) else {
        return;
    };
    let Some(c) = carry(segment, rpm, cell, at, walking) else {
        return;
    };
    if entity_in_the_way(host, level, player.entity(), c.direction) {
        return;
    }
    for step in c.moves.into_iter().filter(|m| *m != [0.0; 3]) {
        let _ = host.move_local_player_by(step);
    }
    if c.past_slope_y != 0.0 && over_belt(host, level, player.entity().position(host)) {
        let _ = host.move_local_player_by([0.0, c.past_slope_y, 0.0]);
    }
}

/// The entity check of `transportEntity`: passengers don't push into each other.
fn entity_in_the_way(host: &dyn Host, level: LevelRef, me: EntityRef, movement: [f64; 3]) -> bool {
    let Some([min, max]) = me.bounding_box(host) else {
        return false;
    };
    let length = movement.iter().map(|v| v * v).sum::<f64>().sqrt();
    if length == 0.0 {
        return false;
    }
    let ahead = movement.map(|v| v / length * 0.5);
    let (mut low, mut high) = ([0.0; 3], [0.0; 3]);
    for i in 0..3 {
        let a = min[i] + ahead[i] + ahead[i].abs();
        let b = max[i] + ahead[i] - ahead[i].abs();
        (low[i], high[i]) = (a.min(b), a.max(b));
    }
    level
        .entities_in(host, low, high)
        .unwrap_or_default()
        .into_iter()
        .any(|e| e != me)
}

/// `BeltConnectorHandler.tick`: the green or pink dust line while a first shaft is chosen.
pub fn connector_preview(host: &mut dyn ClientHost) {
    if host.current_screen().is_some() {
        return;
    }
    let (Some(level), Some(player)) = (host.client_session().client_level(), host.local_player())
    else {
        return;
    };
    let Some(held) = host.local_held_stack(Hand::Main).map(|s| s.item()) else {
        return;
    };
    let Some((first, dust)) = state().lock().ok().and_then(|st| {
        let first = st.belt_first.get(&player.uuid()).copied()?;
        Some((first, st.dust_particle_key?))
    }) else {
        return;
    };
    if crate::resolve_item_id(host, held).as_deref() != Some("create:belt_connector") {
        return;
    }
    let Some(axis) = block_string(host, level, first).as_deref().and_then(shaft_axis) else {
        return;
    };
    let roll = |bound: u32| {
        state()
            .lock()
            .map(|mut st| st.belt_random.next(bound))
            .unwrap_or(1)
    };
    const VALID: [f32; 3] = [0.3, 0.9, 0.5];
    const INVALID: [f32; 3] = [0.9, 0.3, 0.5];

    let Some(CrosshairTarget::Block { pos, hit, .. }) = host.crosshair_target() else {
        if roll(50) == 0 {
            let at = first.map(|v| f64::from(v) + 0.25 + f64::from(roll(1000)) / 2000.0);
            host.add_particle(&ParticleOptions::dust(dust, VALID, 1.0), at, [0.0; 3]);
        }
        return;
    };
    let mut selected = [pos.x, pos.y, pos.z];
    let Some(target) = block_string(host, level, selected) else {
        return;
    };
    if is_replaceable_state(&target) {
        return;
    }
    if shaft_axis(&target).is_none() {
        selected = std::array::from_fn(|i| selected[i] + hit.face[i]);
    }
    let Some((step, samples)) = transport::preview_line(first, selected, axis) else {
        return;
    };
    let valid = state()
        .lock()
        .is_ok_and(|st| can_connect(host, level, &st.kinetics, first, selected).is_some());
    let options = ParticleOptions::dust(dust, if valid { VALID } else { INVALID }, 1.0);
    for i in 0..samples {
        if roll(10) == 0 {
            let along = f64::from(i) / 16.0;
            let at = std::array::from_fn(|k| f64::from(first[k]) + 0.5 + f64::from(step[k]) * along);
            host.add_particle(&options, at, [0.0; 3]);
        }
    }
}
