//! Mechanical Arms (`ArmBlock`, `ArmBlockEntity`, `ArmItem`, `ArmInteractionPointHandler` and
//! `AllArmInteractionPointTypes`).
use crate::belt_hooks::{block_string, to_item, to_stack};
use crate::engine::burner::{Fuel, Heat};
use crate::engine::kinetics::Pos;
use crate::engine::mechanical_arm::{self as core, Angles, Phase, Point, PointKind};
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Stack;
use crate::fan_hooks::unit;
use crate::funnel_hooks::{self, FunnelWrites, Target};
use crate::funnels::{Slot, Slots, horizontal_angle};
use crate::recipes::HeldItem;
use crate::tunnels::add;
use crate::{CreateState, state};
use mod_api::text::{Text, TextStyle};
use mod_api::*;

pub const ID: &str = "create:mechanical_arm";
const GOGGLES: &str = "create:goggles";
/// `ArmInteractionPoint.Mode`
const TAKE: u32 = 0x7F_CDE0;
const DEPOSIT: u32 = 0xDD_C166;
const CAMPFIRE_SLOTS: i32 = 4;

pub type Arm = core::Arm<Stack<ItemStack>>;

/// `ArmInteractionPointHandler`: what the arm in the player's hand will reach for.
#[derive(Default)]
pub struct Selection {
    pub points: Vec<Point>,
    /// `currentItem`
    pub holding: bool,
    /// Where an arm is about to stand, and its points. The client's hand may already be empty
    /// when the server puts the block down.
    placing: Option<(Pos, Vec<Point>)>,
    messages: Vec<Text>,
}

impl Selection {
    /// The start of `tick`
    pub fn hold(&mut self, holding: bool) {
        if !holding {
            self.points.clear();
        }
        self.holding = holding;
    }

    /// `ArmItem` is being placed at `pos`.
    pub fn place(&mut self, pos: Pos) {
        if !self.points.is_empty() || self.placing.as_ref().is_some_and(|p| p.0 != pos) {
            self.placing = Some((pos, self.points.clone()));
        }
    }

    /// `rightClickingBlocksSelectsThem`
    fn click(&mut self, pos: Pos, kind: PointKind, block: &str) {
        let at = self.points.iter().position(|p| p.pos == pos);
        let point = match at {
            Some(i) => {
                self.points[i].cycle();
                self.points[i]
            }
            None => {
                self.points.push(Point::new(pos, kind));
                self.points[self.points.len() - 1]
            }
        };
        let (key, plain, color) = if point.take {
            ("create.mechanical_arm.extract_from", "Take items from %1$s", TAKE)
        } else {
            ("create.mechanical_arm.deposit_to", "Deposit items to %1$s", DEPOSIT)
        };
        let id = block.split('[').next().unwrap_or(block);
        let name = Text::translate(format!("block.{}", id.replace(':', ".")), Vec::new());
        let name = name.with_style(style("white"));
        let line = Text::translate_with_fallback(key, plain, vec![name]);
        self.messages.push(line.with_style(style(&format!("#{color:06X}"))));
    }

    /// `flushSettings`, once the arm stands at `pos`.
    fn flush(&mut self, pos: Pos) -> Option<Vec<Point>> {
        let (_, mut points) = self.placing.take_if(|p| p.0 == pos)?;
        let all = points.len();
        points.retain(|p| p.in_range(pos));
        let number = |n: usize| Text::literal(n.to_string());
        if points.len() < all {
            let line = Text::translate_with_fallback(
                "create.mechanical_arm.points_outside_range",
                "%1$s selected interaction point(s) removed due to range limitations.",
                vec![number(all - points.len())],
            );
            self.messages.push(line.with_style(style("red")));
        } else if all > 0 {
            let inputs = points.iter().filter(|p| p.take).count();
            let line = Text::translate_with_fallback(
                "create.mechanical_arm.summary",
                "Mechanical Arm has %1$s input(s) and %2$s output(s).",
                vec![number(inputs), number(all - inputs)],
            );
            self.messages.push(line.with_style(style("white")));
        }
        self.points.clear();
        Some(points)
    }
}

fn style(color: &str) -> TextStyle {
    let mut style = TextStyle::default();
    style.color = Some(color.to_owned());
    style
}

pub fn point_color(point: &Point) -> u32 {
    0xFF00_0000 | if point.take { TAKE } else { DEPOSIT }
}

/// The block at `pos` changed to `ceiling`, or is no arm. Returns what a broken arm held.
pub fn set_state(st: &mut CreateState, pos: Pos, ceiling: Option<bool>) -> Option<Stack<ItemStack>> {
    let Some(ceiling) = ceiling else {
        return st.storage.arms.remove(&pos)?.held;
    };
    let arm = st.storage.arms.entry(pos).or_default();
    arm.ceiling = ceiling;
    if let Some(points) = st.arm_selection.flush(pos) {
        arm.set_points(&points);
    }
    None
}

/// `SelectionModeValueBox`
pub fn mode_slot(ceiling: bool, side: Dir) -> Slot {
    let [x, _, z] = side.vector();
    Slot {
        centre: [
            0.5 + x as f32 * 7.5 / 16.0,
            if ceiling { 13.0 / 16.0 } else { 3.0 / 16.0 },
            0.5 + z as f32 * 7.5 / 16.0,
        ],
        y_rot: horizontal_angle(side) + 180.0,
        x_rot: 0.0,
    }
}

fn hits_mode_slot(ceiling: bool, side: Dir, local: [f64; 3]) -> bool {
    !matches!(side, Dir::Up | Dir::Down) && crate::tunnels::hits(mode_slot(ceiling, side), local)
}

/// The arm whose mode slot is under the crosshair, and the side of it.
pub fn aimed_slot(host: &dyn ClientHost) -> Option<(Pos, bool, Dir)> {
    let CrosshairTarget::Block { pos, hit, state, .. } = host.crosshair_target()? else {
        return None;
    };
    let block = host.block_state_string(state)?;
    if !block.starts_with(ID) {
        return None;
    }
    let (pos, ceiling) = ([pos.x, pos.y, pos.z], block.contains("ceiling=true"));
    let side = Dir::from_vector(hit.face)?;
    let local = std::array::from_fn(|i| hit.point[i] - f64::from(pos[i]));
    hits_mode_slot(ceiling, side, local).then_some((pos, ceiling, side))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmClick {
    /// With an arm in hand, on something it can reach for.
    Select(PointKind),
    /// On the mode slot: holding opens the board.
    Mode,
    Goggles,
    /// Takes what the claw holds.
    Take,
}

/// `type.canCreatePoint`
fn kind_at(host: &dyn Host, level: LevelRef, st: &CreateState, pos: Pos) -> Option<PointKind> {
    let kind = PointKind::from_state(&block_string(host, level, pos)?)?;
    let above = || block_string(host, level, add(pos, [0, 1, 0]));
    match kind {
        PointKind::Belt if above().is_some_and(|s| s.contains("_tunnel")) => None,
        PointKind::Saw if st.kinetics.nodes.get(&pos).is_none_or(|n| n.rpm == 0.0) => None,
        _ => Some(kind),
    }
}

pub fn classify(
    host: &dyn Host,
    level: LevelRef,
    block: &str,
    pos: Pos,
    held: Option<&str>,
    sneaking: bool,
    face: Dir,
    hit: [f64; 3],
) -> Option<ArmClick> {
    let st = state().lock().ok()?;
    if held == Some(ID)
        && let Some(kind) = kind_at(host, level, &st, pos)
    {
        return Some(ArmClick::Select(kind));
    }
    let arm = st.storage.arms.get(&pos).filter(|_| block.starts_with(ID))?;
    if sneaking && held.is_some() {
        return None;
    }
    let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    if !sneaking && hits_mode_slot(arm.ceiling, face, local) {
        return Some(ArmClick::Mode);
    }
    if held == Some(GOGGLES) && !arm.goggles {
        return Some(ArmClick::Goggles);
    }
    arm.held.is_some().then_some(ArmClick::Take)
}

pub fn click_server(host: &mut dyn ServerHost, pos: Pos, block: &str, player: u128, click: ArmClick) {
    let taken = {
        let Ok(mut st) = state().lock() else { return };
        match click {
            ArmClick::Select(kind) => {
                st.arm_selection.holding = true;
                st.arm_selection.click(pos, kind, block);
                None
            }
            ArmClick::Mode => None,
            ArmClick::Goggles => {
                if let Some(arm) = st.storage.arms.get_mut(&pos) {
                    arm.goggles = true;
                }
                None
            }
            ArmClick::Take => st.storage.arms.get_mut(&pos).and_then(|arm| {
                arm.phase = Phase::SearchInputs;
                to_item(&arm.held.take()?)
            }),
        }
    };
    // `placeItemBackInInventory`
    if let (Some(stack), Some(player)) = (taken, host.player(player)) {
        let _ = player.give_stack(host, stack);
    }
}

/// `leftClickingBlocksDeselectsThem` and `ArmItem.canAttackBlock`: whether the click is ours.
pub fn left_click(host: &dyn Host, level: LevelRef, pos: Pos) -> bool {
    let Ok(mut st) = state().lock() else { return false };
    if !st.arm_selection.holding {
        return false;
    }
    let before = st.arm_selection.points.len();
    st.arm_selection.points.retain(|p| p.pos != pos);
    before != st.arm_selection.points.len() || kind_at(host, level, &st, pos).is_some()
}

/// The same before the client shows the block breaking. In survival it does show cracks in a
/// block that wasn't selected, as in Create, and `left_click` keeps the block whole.
pub fn left_click_client(host: &dyn ClientHost) -> bool {
    let Some(CrosshairTarget::Block { pos, .. }) = host.crosshair_target() else { return false };
    let Some(level) = host.client_session().client_level() else { return false };
    let creative = host.local_player().and_then(|p| p.is_creative(host)).unwrap_or(false);
    let pos = [pos.x, pos.y, pos.z];
    let selected = state().lock().is_ok_and(|st| st.arm_selection.points.iter().any(|p| p.pos == pos));
    (selected || creative) && left_click(host, level, pos)
}

/// What to do once the state lock is released.
#[derive(Default)]
pub struct ArmWrites {
    messages: Vec<Text>,
    pickups: Vec<(Pos, f32)>,
    burners: Vec<(Pos, Heat)>,
    drops: Vec<(Pos, ItemStack)>,
    anchors: Vec<Pos>,
    campfires: Vec<(Pos, ItemStack, i32)>,
}

/// The points of one arm at work.
struct Reach<'a> {
    host: &'a mut dyn ServerHost,
    level: LevelRef,
    st: &'a mut CreateState,
    writes: &'a mut ArmWrites,
    funnels: &'a mut FunnelWrites,
}

impl Reach<'_> {
    /// `isValid`
    fn valid(&self, point: &Point) -> bool {
        kind_at(&*self.host, self.level, self.st, point.pos) == Some(point.kind)
    }

    /// `getHandler`: the inventory seen from above.
    fn inventory(&mut self, pos: Pos, side: Dir) -> Option<Target<'_>> {
        let angle = self.st.belt_random.next(360) as i32;
        let CreateState { storage, belts, item_names, .. } = &mut *self.st;
        let from = add(pos, side.vector());
        Target::find(self.host, self.level, storage, Some(belts), item_names, angle, from, side)
    }

    /// `insert`: what the claw is left with, which may be another item.
    fn insert(&mut self, point: &Point, stack: &Stack<ItemStack>, simulate: bool) -> Option<Stack<ItemStack>> {
        let less = |n: u32| (stack.count > n).then(|| Stack { count: stack.count - n, ..stack.clone() });
        match point.kind {
            PointKind::BlazeBurner => self.feed_burner(point.pos, stack, simulate),
            PointKind::Funnel => {
                let left = funnel_hooks::insert_from_arm(
                    self.host, self.level, self.st, point.pos, stack, simulate, self.funnels,
                );
                (left > 0).then(|| Stack { count: left, ..stack.clone() })
            }
            PointKind::Campfire => {
                let used = self.cooking_time(point.pos, stack).is_some_and(|time| {
                    if !simulate && let Some(item) = to_item(&Stack { count: 1, ..stack.clone() }) {
                        self.writes.campfires.push((point.pos, item, time));
                    }
                    true
                });
                less(u32::from(used))
            }
            PointKind::RespawnAnchor => {
                let glowstone = HeldItem::of(self.host, &stack.payload).item_id == "minecraft:glowstone";
                let full = block_string(self.host, self.level, point.pos).is_none_or(|s| s.contains("charges=4"));
                let used = glowstone && !full;
                if used && !simulate {
                    self.writes.anchors.push(point.pos);
                }
                less(u32::from(used))
            }
            PointKind::Jukebox => {
                let playing = block_string(self.host, self.level, point.pos).is_none_or(|s| s.contains("has_record=true"));
                if playing { Some(stack.clone()) } else { self.put(point.pos, stack, simulate) }
            }
            _ => self.put(point.pos, stack, simulate),
        }
    }

    /// `ItemHandlerHelper.insertItem`
    fn put(&mut self, pos: Pos, stack: &Stack<ItemStack>, simulate: bool) -> Option<Stack<ItemStack>> {
        let Some(mut target) = self.inventory(pos, Dir::Up) else { return Some(stack.clone()) };
        let mut left = stack.clone();
        for slot in 0..target.slots() {
            if left.count == 0 {
                break;
            }
            left.count -= target.put(slot, &left, simulate).min(left.count);
        }
        target.finish();
        (left.count > 0).then_some(left)
    }

    /// `getSlotCount`
    fn slots(&mut self, point: &Point) -> usize {
        if point.kind.deposit_only() {
            return 0;
        }
        if point.kind == PointKind::Crafter {
            return 1;
        }
        self.inventory(point.pos, Self::out(point)).map_or(0, |mut t| t.slots())
    }

    fn out(point: &Point) -> Dir {
        if point.kind == PointKind::Composter { Dir::Down } else { Dir::Up }
    }

    /// `extract`
    fn extract(&mut self, point: &Point, slot: usize, amount: u32, simulate: bool) -> Option<Stack<ItemStack>> {
        if point.kind == PointKind::Crafter {
            // `CrafterPoint.extract` opens only its own crafter's slot.
            let crafter = self.st.storage.crafters.get_mut(point.pos)?;
            let item = if simulate { crafter.slot.clone() } else { crafter.slot.take() }?;
            return to_stack(self.host, &item);
        }
        let mut target = self.inventory(point.pos, Self::out(point))?;
        let stack = target.stack(slot).filter(|s| s.count > 0)?;
        let count = target.take(slot, amount.min(stack.maximum), simulate);
        target.finish();
        (count > 0).then_some(Stack { count, ..stack })
    }

    /// `getDistributableAmount`
    fn distributable(&mut self, point: &Point, slot: usize, outputs: &[Point]) -> u32 {
        let Some(stack) = self.extract(point, slot, u32::MAX, true) else { return 0 };
        // `simulateInsertion`
        let mut left = Some(stack.clone());
        for output in outputs {
            let Some(rest) = left.take() else { break };
            left = if self.valid(output) { self.insert(output, &rest, true) } else { Some(rest) };
        }
        match left {
            Some(rest) if rest.payload.item() == stack.payload.item() => stack.count.saturating_sub(rest.count),
            _ => stack.count,
        }
    }

    /// `BlazeBurnerBlock.tryInsert`. A creative cake is never taken off the claw.
    fn feed_burner(&mut self, pos: Pos, stack: &Stack<ItemStack>, simulate: bool) -> Option<Stack<ItemStack>> {
        let id = HeldItem::of(self.host, &stack.payload).item_id;
        let fuel = crate::burner_fuel(&*self.host, stack.payload.item(), &id);
        let mut heat = None;
        let burns = fuel.fuel != Fuel::None
            && self.st.burners.get_mut(&pos).is_some_and(|b| {
                b.burner.heat != Heat::None && b.burner.insert(fuel, false, simulate, |h| heat = Some(h))
            });
        if !burns {
            return Some(stack.clone());
        }
        let bucket = self.host.item_crafting_remainder(&stack.payload);
        if !simulate {
            let heat = heat.unwrap_or(self.st.burners[&pos].burner.heat);
            self.st.pending_flame_bursts.push((pos, heat >= Heat::Seething));
            self.writes.burners.push((pos, heat));
        }
        if stack.count == 1 {
            return bucket.and_then(|b| to_stack(self.host, &b));
        }
        if !simulate && let Some(bucket) = bucket {
            self.writes.drops.push((pos, bucket));
        }
        Some(Stack { count: stack.count - 1, ..stack.clone() })
    }

    /// `CampfireBlockEntity.getCookableRecipe`, when there is room.
    fn cooking_time(&self, pos: Pos, stack: &Stack<ItemStack>) -> Option<i32> {
        let data = self.host.block_entity(self.level, pos)?.data(self.host)?;
        free_campfire_slot(&data)?;
        let kind = Identifier::parse("minecraft:campfire_cooking").ok()?;
        let input = RecipeInput::Single(stack.payload.clone());
        let found = self.level.recipe_for(self.host, &kind, &input).ok()??;
        Some(found.processing_time as i32)
    }

    fn state_of(&self, pos: Pos) -> String {
        block_string(&*self.host, self.level, pos).unwrap_or_default()
    }

    /// `getTargetAngles`
    fn angles(&self, arm: Pos, ceiling: bool, point: &Point) -> Angles {
        let (at, claw) = point.kind.reach(&self.state_of(point.pos));
        Angles::new(arm, std::array::from_fn(|i| f64::from(point.pos[i]) + at[i]), claw, ceiling)
    }

    /// `checkForMusicAmong`
    fn music(&self, arm: &Arm) -> bool {
        let mut points = arm.inputs.iter().chain(&arm.outputs);
        points.any(|p| p.kind == PointKind::Jukebox && self.state_of(p.pos).contains("has_record=true"))
    }

    fn search_for_item(&mut self, arm: &mut Arm) {
        let outputs = arm.outputs.clone();
        arm.search_for_item(|p| {
            self.valid(p) && (0..self.slots(p)).any(|slot| self.distributable(p, slot, &outputs) > 0)
        });
    }

    /// `ArmBlockEntity.lazyTick`
    fn lazy_tick(&mut self, arm: &mut Arm) {
        if arm.progress < 0.5 {
            return;
        }
        if matches!(arm.phase, Phase::SearchInputs | Phase::Dancing) {
            arm.phase = if self.music(arm) { Phase::Dancing } else { Phase::SearchInputs };
        }
        if arm.phase == Phase::SearchOutputs
            && let Some(held) = arm.held.clone()
        {
            arm.search_for_destination(|p| {
                self.valid(p) && self.insert(p, &held, true).as_ref() != Some(&held)
            });
        }
    }

    /// `collectItem`
    fn collect(&mut self, pos: Pos, arm: &mut Arm) {
        if let Some(point) = arm.target().filter(|p| self.valid(p)) {
            let outputs = arm.outputs.clone();
            for slot in 0..self.slots(&point) {
                let amount = self.distributable(&point, slot, &outputs);
                if amount == 0 {
                    continue;
                }
                let before = arm.held.take();
                arm.held = self.extract(&point, slot, amount, false);
                arm.go(Phase::SearchOutputs, None);
                let item = |s: &Option<Stack<ItemStack>>| s.as_ref().map(|s| s.payload.item());
                if item(&before) != item(&arm.held) {
                    self.writes.pickups.push((pos, 0.5 + unit(&mut self.st.belt_random) * 0.25));
                }
                return;
            }
        }
        arm.go(Phase::SearchInputs, None);
    }

    /// `depositItem`
    fn deposit(&mut self, arm: &mut Arm) {
        if let Some(point) = arm.target().filter(|p| self.valid(p))
            && let Some(held) = arm.held.take()
        {
            arm.held = self.insert(&point, &held, false);
        }
        arm.go(if arm.held.is_none() { Phase::SearchInputs } else { Phase::SearchOutputs }, None);
    }

    /// `ArmBlockEntity.tick`
    fn tick(&mut self, pos: Pos, arm: &mut Arm) {
        // `redstoneUpdate`. Create also searches while the claw is full, and loses the item then.
        let powered = self.level.has_neighbor_signal(self.host, pos);
        if std::mem::replace(&mut arm.powered, powered) && !powered && arm.held.is_none()
            && matches!(arm.phase, Phase::SearchInputs | Phase::Dancing)
        {
            self.search_for_item(arm);
        }
        let rpm = self.st.kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm);
        let turn = arm.step(rpm);
        if turn.lazy {
            self.lazy_tick(arm);
        }
        if !turn.arrived {
            if arm.phase == Phase::MoveToInput
                && let Some(p) = arm.target().filter(|p| p.kind == PointKind::Belt)
            {
                self.st.belts.hold_item(p.pos);
            }
            return;
        }
        match arm.phase {
            Phase::MoveToInput => self.collect(pos, arm),
            Phase::MoveToOutput => self.deposit(arm),
            Phase::SearchInputs | Phase::Dancing => self.search_for_item(arm),
            Phase::SearchOutputs => {}
        }
        if turn.just_arrived {
            self.lazy_tick(arm);
        }
    }
}

pub(crate) fn tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    writes: &mut ArmWrites,
    funnels: &mut FunnelWrites,
) {
    writes.messages.append(&mut st.arm_selection.messages);
    if st.storage.arms.is_empty() {
        return;
    }
    crate::ensure_item_cache(host, st);
    let all: Vec<Pos> = st.storage.arms.keys().copied().collect();
    for pos in all {
        if level.block_state(host, pos).is_none() {
            continue;
        }
        let Some(mut arm) = st.storage.arms.remove(&pos) else { continue };
        let mut reach = Reach { host: &mut *host, level, st: &mut *st, writes: &mut *writes, funnels: &mut *funnels };
        let before = (arm.phase, arm.index, arm.target());
        reach.tick(pos, &mut arm);
        // `read` on the client, whenever the target changed.
        if (arm.phase, arm.index) != (before.0, before.1) {
            let left = before.2.map(|p| reach.angles(pos, arm.ceiling, &p));
            arm.motion.leave(left);
        }
        let target = arm.target().map(|p| reach.angles(pos, arm.ceiling, &p));
        arm.motion.tick(arm.progress, target);
        st.storage.arms.insert(pos, arm);
    }
}

/// The first slot of a campfire with nothing on it.
fn free_campfire_slot(data: &Compound) -> Option<i32> {
    let used = crate::persistence::item_slots(data, "Items");
    (0..CAMPFIRE_SLOTS).find(|slot| !used.contains(slot))
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: ArmWrites) {
    for message in writes.messages {
        for player in level.online_players(host).unwrap_or_default() {
            let _ = player.action_bar(host, message.clone());
        }
    }
    let middle = |pos: Pos| pos.map(|v| f64::from(v) + 0.5);
    for (pos, pitch) in writes.pickups {
        let _ = level.play_sound(host, "minecraft:entity.item.pickup", middle(pos), SoundSource::Blocks, 0.125, pitch);
    }
    for (pos, heat) in writes.burners {
        crate::set_burner_heat(host, level, pos, heat);
    }
    for (pos, stack) in writes.drops {
        let at = pos.map(f64::from);
        let _ = level.spawn_item(host, at[0], at[1], at[2], stack, 10);
    }
    for pos in writes.anchors {
        let Some(state) = block_string(host, level, pos) else { continue };
        let charges = (0..4).find(|n| state.contains(&format!("charges={n}")));
        if let Some(n) = charges {
            let new = crate::replace_prop_in_state_str(&state, "charges", &(n + 1).to_string());
            crate::belt_hooks::set_state(host, level, pos, &new);
            let _ = level.play_sound(host, "minecraft:block.respawn_anchor.charge", middle(pos), SoundSource::Blocks, 1.0, 1.0);
        }
    }
    for (pos, stack, time) in writes.campfires {
        let Some(entity) = host.block_entity(level, pos) else { continue };
        let Some(data) = entity.data(host) else { continue };
        if let Some(new) = free_campfire_slot(&data)
            .and_then(|slot| crate::persistence::with_campfire_item(host, &data, slot, &stack, time))
        {
            let _ = entity.merge_data(host, new);
        }
    }
}
