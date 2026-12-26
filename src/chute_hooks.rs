//! Horizon side of chutes: placement, block updates, clicks, inventories, the server tick and the
//! air particles.
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

use mod_api::{
    BlockFace, BlockPart, BlockState, BlockUpdateFlags, ClientHost, Direction, EntityRef, Flow,
    HookId, Host, HostBlockStates, ItemKey, ItemStack, LevelHost, LevelRef, LevelTicksHost,
    LevelWriteHost, ModParticle, NeighborChangedEvent, ParticleOptions, ParticleProvider,
    PlacementSource, ServerHost, SoundSource, StateForPlacementEvent, SupportType, TickBlockEvent,
    UpdateShapeEvent,
};

use crate::dims::PerLevel;
use crate::belt_hooks::{BeltRandom, block_string, set_state, to_item, to_stack};
use crate::belts::BeltWorld;
use crate::chutes::{
    self, ANY_AMOUNT, ChuteAccess, ChuteState, Shape, air_particle_at, air_particles,
};
use crate::engine::fan::shape_depth;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Stack;
use crate::funnel_hooks::{self, FilterChange, Target};
use crate::filters;
use crate::funnels::{FunnelState, extract, insert_stacked};
use crate::recipes::MachineStorage;
use crate::tunnels::{add, above, below};
use crate::world_kinetics::KineticWorld;
use crate::{CreateState, dir_from_api, is_replaceable_state, state};

pub const CHUTE_BLOCKS: [&str; 2] = ["create:chute", "create:smart_chute"];
pub type Chutes = chutes::Chutes<ItemStack>;

/// `FilteringBehaviour.getMaxStackSize`.
pub fn max_count(host: &dyn Host, filter: Option<&ItemStack>) -> u32 {
    filter.map_or(ANY_AMOUNT, |f| host.max_stack_size(f.item()).unwrap_or(64))
}

// ---------------------------------------------------------------------------------------------
// Placement and block updates
// ---------------------------------------------------------------------------------------------

pub struct ChutePart;

impl BlockPart for ChutePart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::StateForPlacement),
            Some(HookId::UpdateShape),
            Some(HookId::NeighborChanged),
            Some(HookId::TickBlock),
        ]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let default = ChuteState::from_state(&level.state_string(event.state)?)?;
        let ctx = event.context;
        let pos = [ctx.pos.x, ctx.pos.y, ctx.pos.z];
        let read = |pos: Pos| level.block_state(pos).and_then(|s| level.state_string(s));
        let placed = if default.smart {
            ChuteState {
                powered: level.try_has_neighbor_signal(pos).unwrap_or(false),
                ..default
            }
        } else {
            let sneaking = matches!(ctx.source, PlacementSource::Player { sneaking: true, .. });
            let face = dir_from_api(ctx.face);
            let fresh = ChuteState {
                waterlogged: read(pos).is_some_and(|s| s == "minecraft:water[level=0]"),
                ..ChuteState::DEFAULT
            };
            if face.axis() == Axis::Y || sneaking {
                fresh
            } else {
                ChuteState { facing: face, ..fresh }.updated(pos, read)
            }
        };
        if !placed.survives(read(above(pos)).as_deref()) {
            return Some(None);
        }
        Some(level.block_state_id(&placed.state_string()))
    }

    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        if event.direction != Direction::Up {
            return None;
        }
        let old = ChuteState::from_state(&level.state_string(event.state)?)?;
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let new = old.updated(pos, |at| {
            let state = if at == above(pos) {
                Some(event.neighbour)
            } else {
                level.block_state(at)
            };
            state.and_then(|s| level.state_string(s))
        });
        (new != old).then(|| level.block_state_id(&new.state_string()))?
    }

    /// `SmartChuteBlock`: only it reacts to redstone.
    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let state = level.state_string(event.state);
        if state.and_then(|s| ChuteState::from_state(&s)).is_some_and(|c| c.smart) {
            let pos = [event.pos.x, event.pos.y, event.pos.z];
            level.schedule_block_tick(pos, event.state.block(), 1);
        }
    }

    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let old = level
            .state_string(event.state)
            .and_then(|s| ChuteState::from_state(&s));
        let powered = level.has_neighbor_signal(pos);
        if let Some(old) = old.filter(|c| c.smart && c.powered != powered) {
            let new = ChuteState { powered, ..old };
            if let Some(new) = level.block_state_id(&new.state_string()) {
                level.set_block(pos, new, BlockUpdateFlags::CLIENTS);
            }
        }
        Flow::Cancel
    }
}

/// The chutes around a fan being placed decide where it faces
/// (`EncasedFanBlock.getStateForPlacement`).
pub fn fan_facing(level: &dyn LevelHost, pos: Pos, face: Dir) -> Option<Dir> {
    let chute = |side: Dir| {
        level
            .block_state(add(pos, side.vector()))
            .and_then(|s| level.state_string(s))
            .is_some_and(|s| ChuteState::from_state(&s).is_some())
    };
    [face.opposite(), face].into_iter().find(|d| chute(*d))
}

// ---------------------------------------------------------------------------------------------
// Server tick
// ---------------------------------------------------------------------------------------------

/// Chute work of one server tick, applied once the state lock is released.
#[derive(Default)]
pub struct ChuteWrites {
    states: Vec<(Pos, ChuteState)>,
    dropped: Vec<(ItemStack, [f64; 3], [f64; 3])>,
    entities: Vec<(EntityRef, Option<ItemStack>)>,
}

type WorldItem = (EntityRef, ItemStack, [f64; 3]);

struct Access<'a> {
    host: &'a mut dyn ServerHost,
    level: LevelRef,
    storage: &'a mut MachineStorage,
    belts: &'a mut BeltWorld<ItemStack>,
    kinetics: &'a KineticWorld,
    names: &'a HashMap<ItemKey, String>,
    random: &'a mut BeltRandom,
    items: &'a [WorldItem],
    taken: &'a mut HashSet<usize>,
    writes: &'a mut ChuteWrites,
}

impl Access<'_> {
    fn target(&mut self, pos: Pos, side: Dir) -> Option<Target<'_>> {
        let angle = self.random.next(360) as i32;
        let from = add(pos, side.vector());
        Target::find(
            self.host,
            self.level,
            self.storage,
            Some(self.belts),
            self.names,
            angle,
            from,
            side,
        )
    }

    fn read(&self, pos: Pos) -> Option<String> {
        block_string(self.host, self.level, pos)
    }

    fn funnel_faces(&self, pos: Pos, facing: Dir) -> bool {
        self.read(pos)
            .and_then(|s| FunnelState::from_state(&s))
            .is_some_and(|f| f.facing == facing)
    }

    fn sturdy(&self, pos: Pos, face: BlockFace, support: SupportType) -> bool {
        self.level
            .block_face_sturdy(self.host, pos, face, support)
            .unwrap_or(false)
    }
}

/// The collision boxes of one block, local to it.
pub fn block_boxes(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<Vec<[f64; 6]>> {
    let [x, y, z] = pos.map(f64::from);
    let e = 1e-3;
    let cell = [x + e, y + e, z + e, x + 1.0 - e, y + 1.0 - e, z + 1.0 - e];
    let boxes = level.collision_boxes(host, cell)?;
    let local = |b: [f64; 6]| [b[0] - x, b[1] - y, b[2] - z, b[3] - x, b[4] - y, b[5] - z];
    Some(boxes.into_iter().map(local).collect())
}

impl ChuteAccess<ItemStack> for Access<'_> {
    fn fan(&self, pos: Pos, facing: Dir) -> Option<f32> {
        self.kinetics
            .nodes
            .get(&pos)
            .filter(|n| n.block_id == "create:encased_fan" && n.facing == facing)
            .map(|n| n.rpm)
    }

    fn lets(&self, filter: &ItemStack, item: &ItemStack) -> bool {
        filters::test(&*self.host, Some(filter), item)
    }

    fn pull(
        &mut self,
        pos: Pos,
        side: Dir,
        filter: Option<&ItemStack>,
        amount: u32,
        exact: bool,
    ) -> Option<Stack<ItemStack>> {
        let mut target = self.target(pos, side)?;
        let stack = extract(&mut target, |t, s| filters::test(t.host(), filter, &s.payload), exact, amount, false);
        target.finish();
        stack
    }

    fn insert(
        &mut self,
        pos: Pos,
        side: Dir,
        stack: &Stack<ItemStack>,
        simulate: bool,
    ) -> Option<Stack<ItemStack>> {
        let mut target = self.target(pos, side)?;
        let left = insert_stacked(&mut target, stack, simulate);
        target.finish();
        Some(left)
    }

    fn blocks_drop_below(&self, pos: Pos) -> bool {
        self.funnel_faces(pos, Dir::Down) || self.sturdy(pos, BlockFace::Up, SupportType::Rigid)
    }

    fn blocks_drop_above(&self, pos: Pos) -> bool {
        // `BlockHelper.hasBlockSolidSide` lets leaves through.
        let leaves = || {
            self.level
                .block_state(self.host, pos)
                .and_then(|s| self.host.block_in_tag(s.block(), "minecraft:leaves"))
                .unwrap_or(false)
        };
        self.funnel_faces(pos, Dir::Up)
            || self.sturdy(pos, BlockFace::Down, SupportType::Full) && !leaves()
    }

    fn flow_limit(&self, pos: Pos, max: f32) -> f32 {
        for i in (0..).take_while(|i| (*i as f32) < max) {
            let at = [pos[0], pos[1] - 1 - i, pos[2]];
            let Some(block) = self.level.block_state(self.host, at) else {
                return i as f32;
            };
            if self.host.block_in_tag(block.block(), "create:fan_transparent") == Some(true) {
                continue;
            }
            let boxes = block_boxes(self.host, self.level, at).unwrap_or_default();
            if boxes == [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]] {
                return i as f32;
            }
            let depth = shape_depth(&boxes, Dir::Down);
            if depth.is_finite() {
                return ((f64::from(i) + depth + 1.0 / 32.0) as f32).min(max);
            }
        }
        max
    }

    fn transports(&self, pos: Pos) -> bool {
        self.belts.segment(pos).is_some()
            || self.read(pos).is_some_and(|s| s.starts_with("create:depot"))
    }

    fn take_transported(
        &mut self,
        pos: Pos,
        filter: Option<&ItemStack>,
    ) -> Option<Stack<ItemStack>> {
        if self.belts.segment(pos).is_some() {
            return self.belts.take_centred(pos, &|i| filters::test(&*self.host, filter, i));
        }
        let held = self.storage.depots.get(&pos).filter(|h| h.count > 0)?;
        let item = held.stack(self.host)?;
        let stack = to_stack(self.host, &item).filter(|s| filters::test(&*self.host, filter, &s.payload))?;
        self.storage.depots.remove(&pos);
        Some(stack)
    }

    fn take_entity(
        &mut self,
        low: [f64; 3],
        high: [f64; 3],
        filter: Option<&ItemStack>,
    ) -> Option<(Stack<ItemStack>, f64)> {
        let (i, (entity, item, at)) = self.items.iter().enumerate().find(|(i, (_, item, at))| {
            let box_low = [at[0] - 0.125, at[1], at[2] - 0.125];
            let box_high = [at[0] + 0.125, at[1] + 0.25, at[2] + 0.125];
            !self.taken.contains(i)
                && (0..3).all(|k| box_low[k] < high[k] && box_high[k] > low[k])
                && filters::test(&*self.host, filter, item)
        })?;
        let stack = to_stack(self.host, item)?;
        self.taken.insert(i);
        self.writes.entities.push((*entity, None));
        Some((stack, at[1] + 0.125))
    }

    fn drop(&mut self, stack: Stack<ItemStack>, at: [f64; 3], motion: [f64; 3]) {
        self.writes.dropped.extend(to_item(&stack).map(|s| (s, at, motion)));
    }

    fn solid_neighbour(&self, pos: Pos) -> bool {
        self.level
            .block_state(self.host, pos)
            .and_then(|s| {
                let known = self.host.block_states().replaceable(s);
                known.or_else(|| self.read(pos).map(|s| is_replaceable_state(&s)))
            })
            .is_some_and(|replaceable| !replaceable)
    }
}

/// `SharedDepotBlockMethods.onLanded`: items that fall on a Depot go onto it.
pub(crate) fn land_on_depots(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    world_items: &[WorldItem],
    taken: &mut HashSet<usize>,
    writes: &mut ChuteWrites,
) {
    for (i, (entity, item, at)) in world_items.iter().enumerate() {
        let pos = at.map(|v| v.floor() as i32);
        if taken.contains(&i)
            || !crate::package_entity::landed(host, *entity)
            || !block_string(host, level, pos).is_some_and(|s| s.starts_with("create:depot"))
        {
            continue;
        }
        let Some(stack) = to_stack(host, item) else {
            continue;
        };
        crate::ensure_item_cache(host, st);
        let CreateState { belts, storage, item_names, .. } = &mut *st;
        let (belts, names) = (Some(belts), &*item_names);
        let from = above(pos);
        let Some(mut depot) = Target::find(host, level, storage, belts, names, 0, from, Dir::Up)
        else {
            continue;
        };
        let left = insert_stacked(&mut depot, &stack, false);
        depot.finish();
        if left.count != stack.count {
            // From above it lands in the middle.
            storage.depot_slides.remove(&pos);
            taken.insert(i);
            let left = to_item(&left).filter(|_| left.count > 0);
            writes.entities.push((*entity, left));
        }
    }
}

/// `ChuteBlockEntity.tick` and `AbstractChuteBlock.updateEntityAfterFallOn`.
pub(crate) fn tick_chutes(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    world_items: &[WorldItem],
    taken: &mut HashSet<usize>,
    writes: &mut ChuteWrites,
) {
    if st.storage.chutes.is_empty() {
        return;
    }
    crate::ensure_item_cache(host, st);
    // The chutes reach each other themselves; everything else goes through `Target`.
    let mut chutes = std::mem::take(&mut st.storage.chutes);
    writes
        .states
        .extend(chutes.take_reshaped(|pos| block_string(host, level, pos)));

    for (i, (entity, item, at)) in world_items.iter().enumerate() {
        let pos = below([at[0], at[1] + 0.5, at[2]].map(|v| v.floor() as i32));
        let Some(chute) = chutes.get_mut(pos).filter(|c| c.open_to_input) else {
            continue;
        };
        if taken.contains(&i) || !crate::package_entity::landed(host, *entity) {
            continue;
        }
        let Some(mut stack) = to_stack(host, item) else {
            continue;
        };
        let moved = chute.insert(&stack, false, &filters::lets(&*host));
        if moved > 0 {
            taken.insert(i);
            stack.count -= moved;
            let left = to_item(&stack).filter(|_| stack.count > 0);
            writes.entities.push((*entity, left));
        }
    }

    let CreateState {
        belts,
        kinetics,
        storage,
        item_names,
        belt_random,
        chute_crumbs,
        ..
    } = st;
    let filled = chutes.tick(&mut Access {
        host,
        level,
        storage,
        belts,
        kinetics,
        names: item_names,
        random: belt_random,
        items: world_items,
        taken,
        writes,
    });
    for pos in filled {
        let held = chutes.get(pos).and_then(|c| c.item.as_ref());
        // The client may be paused or gone.
        if let Some(item) = held.filter(|_| chute_crumbs.len() < 256) {
            chute_crumbs.push((pos, item.payload.clone()));
        }
    }
    storage.chutes = chutes;
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: ChuteWrites) {
    for (pos, new) in writes.states {
        // The state may be stale: only ever replace a chute.
        let now = block_string(host, level, pos).and_then(|s| ChuteState::from_state(&s));
        if now.is_some_and(|c| !c.smart && c != new) {
            set_state(host, level, pos, &new.state_string());
        }
    }
    for (entity, left) in writes.entities {
        match left {
            None => {
                let _ = entity.discard(host);
            }
            Some(stack) => {
                if let Some(item) = host.item_entity(entity) {
                    let _ = item.set_stack(host, stack);
                }
            }
        }
    }
    for (stack, at, motion) in writes.dropped {
        let _ = level.spawn_item_with_motion(host, at[0], at[1], at[2], stack, motion, 10);
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChuteClick {
    /// On a Smart Chute's filter slot.
    Filter,
    /// The wrench has nothing to change.
    Refuse,
    Wrench,
    Dismantle,
    Encase,
    /// An empty hand takes what is inside.
    Take,
    /// `ChuteItem.place` against a side.
    Place(Dir),
}

/// Decided the same way on both sides.
pub fn classify(
    block: &str,
    pos: Pos,
    held: Option<&str>,
    sneaking: bool,
    face: Dir,
    hit: [f64; 3],
) -> Option<ChuteClick> {
    let chute = ChuteState::from_state(block)?;
    let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    if !sneaking && chute.hits_slot(face, local) {
        return Some(ChuteClick::Filter);
    }
    let plain = matches!(chute.shape, Shape::Normal | Shape::Window) && !chute.smart;
    match held {
        Some("create:wrench") if sneaking => Some(ChuteClick::Dismantle),
        Some("create:wrench") if chute.smart || chute.shape == Shape::Intersection => {
            Some(ChuteClick::Refuse)
        }
        Some("create:wrench") => Some(ChuteClick::Wrench),
        // Sneaking with something in hand skips the block, as in vanilla.
        Some(_) if sneaking => None,
        Some("create:industrial_iron_block") if plain => Some(ChuteClick::Encase),
        Some("create:chute") if face.axis() != Axis::Y => Some(ChuteClick::Place(face)),
        None => Some(ChuteClick::Take),
        _ => None,
    }
}

/// Returns whether the click did something.
pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    block: &str,
    player: u128,
    click: ChuteClick,
) -> bool {
    let Some(old) = ChuteState::from_state(block) else {
        return false;
    };
    let centre = |pos: Pos| pos.map(|v| f64::from(v) + 0.5);
    match click {
        ChuteClick::Refuse => return false,
        ChuteClick::Filter => {
            // With an amount to set, the client tells a short click from holding.
            if let Ok(mut st) = state().lock() {
                if st.storage.chutes.get(pos).is_some_and(|c| !c.count_visible()) {
                    st.pending_filters.push((pos, FilterChange::Item { player }));
                }
            }
        }
        ChuteClick::Wrench => {
            let shape = match old.shape {
                Shape::Encased => Shape::Normal,
                _ if old.facing != Dir::Down => return true,
                Shape::Normal => Shape::Window,
                _ => Shape::Normal,
            };
            set_state(host, level, pos, &ChuteState { shape, ..old }.state_string());
            if old.shape == Shape::Encased {
                if let Some(iron) = host.block_state_id("create:industrial_iron_block") {
                    let _ = level.block_break_effect(host, pos, iron);
                }
            }
        }
        ChuteClick::Dismantle => funnel_hooks::dismantle(host, level, pos, player),
        ChuteClick::Encase => {
            let new = ChuteState { shape: Shape::Encased, ..old };
            set_state(host, level, pos, &new.state_string());
            let sound = "minecraft:block.netherite_block.hit";
            let _ = level.play_sound(host, sound, centre(pos), SoundSource::Blocks, 0.5, 1.05);
        }
        ChuteClick::Take => {
            let held = state().lock().ok().and_then(|mut st| {
                st.storage.chutes.get_mut(pos).and_then(|c| c.item.take())
            });
            let Some(stack) = held.as_ref().and_then(to_item) else {
                return false;
            };
            if let Some(p) = host.player(player) {
                let _ = p.give_stack(host, stack);
            }
        }
        ChuteClick::Place(face) => {
            let read = |at: Pos| block_string(host, level, at);
            let free = |at: Pos| {
                let replaceable = level
                    .block_state(host, at)
                    .and_then(|s| host.block_states().replaceable(s));
                replaceable.unwrap_or(false)
            };
            let Some((at, new, fresh)) = chutes::place_against(pos, face, free, read) else {
                return false;
            };
            let Some(id) = host.block_state_id(&new.state_string()) else {
                return false;
            };
            if fresh && !level.is_unobstructed(host, at, id).unwrap_or(true) {
                return false;
            }
            if !set_state(host, level, at, &new.state_string()) {
                return false;
            }
            if fresh {
                crate::consume_held_in_survival(host, player, "create:chute");
                // Netherite block sounds, as `BlockItem.place` plays them.
                let sound = "minecraft:block.netherite_block.place";
                let _ = level.play_sound(host, sound, centre(at), SoundSource::Blocks, 1.0, 0.8);
            }
        }
    }
    true
}

// ---------------------------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------------------------

/// `ChuteBlockEntity.addToGoggleTooltip`: `(text, color)` of every line.
pub fn goggle_lines(
    chute: &chutes::Chute<ItemStack>,
    item: Option<(String, u32)>,
) -> Vec<Vec<(String, u32)>> {
    const GRAY: u32 = 0xFFAA_AAAA;
    let mut lines = vec![("Chute Information".to_owned(), 0xFFFF_FFFF)];
    let (pull, push) = (chute.pull, chute.push);
    if pull == 0.0 && push == 0.0 {
        lines.push(("No attached fans".to_owned(), GRAY));
    }
    if pull != 0.0 {
        let verb = if pull > 0.0 { "pull" } else { "push" };
        lines.push((format!("Fans {verb} from Above"), GRAY));
    }
    if push != 0.0 {
        let verb = if push > 0.0 { "push" } else { "pull" };
        lines.push((format!("Fans {verb} from Below"), GRAY));
    }
    let way = if chute.motion() < 0.0 { "Downward" } else { "Upward" };
    lines.push((format!("-> Items move {way}"), 0xFFFF_FF55));
    if let Some((name, count)) = item {
        lines.push((format!("Contains: {name} x{count}"), 0xFF55_FF55));
    }
    lines.into_iter().map(|l| vec![l]).collect()
}

/// What one client tick adds to the world: air, and crumbs of items that just arrived.
#[derive(Default)]
pub struct Puffs {
    air: Vec<chutes::Air>,
    crumbs: Vec<([f64; 3], ItemStack)>,
}

pub fn collect_puffs(host: &dyn ClientHost, st: &mut CreateState) -> Puffs {
    let mut puffs = Puffs::default();
    let (Some(level), Some(camera)) = (host.client_session().client_level(), st.camera_pos) else {
        return puffs;
    };
    let near = |pos: Pos| {
        (0..3).map(|i| f64::from(pos[i] - camera[i]).powi(2)).sum::<f64>() < 32.0 * 32.0
    };
    let random = &mut st.chute_random;
    let mut next = || random.next(1 << 20) as f32 / (1 << 20) as f32;
    for (pos, item) in std::mem::take(&mut st.chute_crumbs) {
        if near(pos) && next() < 1.0 / 3.0 {
            let at = pos.map(|v| f64::from(v) + 0.5 + f64::from(next() - 0.5));
            puffs.crumbs.push((at, item));
        }
    }
    for (pos, chute) in st.storage.chutes.iter().filter(|(p, _)| near(*p)) {
        let free = |at: Pos| block_boxes(host, level, at).is_some_and(|b| b.is_empty());
        puffs.air.extend(air_particles(pos, chute, free, &mut next));
    }
    puffs
}

impl Puffs {
    pub fn emit(self, host: &mut dyn ClientHost, air: Option<mod_api::ParticleKey>) {
        if let Some(options) = air.map(ParticleOptions::simple) {
            for air in self.air {
                if let Ok(mut spawned) = SPAWNED.here().lock() {
                    // Particles the settings hold back never collect theirs.
                    if spawned.len() == 256 {
                        spawned.pop_front();
                    }
                    spawned.push_back(air);
                }
                host.add_particle(&options, air.0, [0.0; 3]);
            }
        }
        for (at, item) in self.crumbs {
            if let Some(options) = host.item_particle_options(&item) {
                host.add_particle(&options, at, [0.0; 3]);
            }
        }
    }
}

/// Air whose first tick is still to come, found again by where it starts: the game rescales the
/// velocity a particle is spawned with, so that cannot carry anything.
static SPAWNED: PerLevel<VecDeque<chutes::Air>> = PerLevel::new([const { Mutex::new(VecDeque::new()) }; crate::dims::SLOTS]);

/// `AirParticle`. Its state holds where it started, and its travel and drag in one number.
pub struct AirProvider;

impl ParticleProvider for AirProvider {
    fn tick(&self, p: &mut ModParticle) {
        let _in = crate::dims::client();
        // Every number a particle draws by chance comes from where it started.
        let noise = |origin: [f64; 3], salt: f64| {
            let dot = origin[0] * 12.9898 + origin[1] * 78.233 + origin[2] * 37.719 + salt;
            (dot.sin() * 43758.5453).rem_euclid(1.0)
        };
        if p.age <= 1 {
            let same = |a: &chutes::Air| (0..3).all(|i| (a.0[i] - p.position[i]).abs() < 1e-3);
            let air = SPAWNED.here().lock().ok().and_then(|mut spawned| {
                let i = spawned.iter().position(same)?;
                spawned.remove(i)
            });
            let Some((_, travel, drag, speed)) = air else {
                p.removed = true;
                return;
            };
            let [travel, drag, speed] = [travel, drag, speed].map(f64::from);
            p.state = [p.position[0], p.position[1], p.position[2], chutes::pack_air(travel, drag)];
            p.lifetime = ((travel.abs() / speed.max(1e-4)) as i32).min(60);
            let origin = p.position;
            p.size = (0.1 * (noise(origin, 1.0) * 0.5 + 0.5) * 2.0 * 0.75) as f32;
            p.rgba = [1.0, 1.0, 1.0, 0.25];
        }
        if p.age > p.lifetime {
            p.removed = true;
            return;
        }
        let origin = [p.state[0], p.state[1], p.state[2]];
        let (travel, drag) = chutes::unpack_air(p.state[3]);
        let twirl = (
            noise(origin, 2.0) / 6.0,
            noise(origin, 3.0) * 360.0,
            noise(origin, 4.0) < 0.5,
        );
        let (at, frame) = air_particle_at(origin, travel, drag, twirl, p.age, p.lifetime);
        p.position = at;
        p.frame = frame;
    }
}
