//! Horizon side of tunnels: placement, block updates, clicks and what they do to the world.
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use mod_api::{
    BlockPart, BlockState, BlockUpdateFlags, Flow, HookId, ItemStack, LevelHost, LevelRef,
    LevelWriteHost, OnPlaceEvent, ServerHost, SoundSource, StateForPlacementEvent,
};

use crate::belt_hooks::{block_string, covers_belt, is_wet, set_state, to_item};
use crate::belts::{BeltSegment, Casing};
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Slope;
use crate::filters;
use crate::funnel_hooks::{self, FilterChange};
use crate::tunnels::{self, HORIZONTAL, MODE_SLOT, SameItem, TunnelState, add, above, below};
use crate::{CreateState, state};

pub const TUNNEL_BLOCKS: [&str; 2] = ["create:andesite_tunnel", "create:brass_tunnel"];

impl SameItem for ItemStack {
    fn same_item(&self, other: &Self) -> bool {
        self.item() == other.item()
    }
}

// ---------------------------------------------------------------------------------------------
// Placement
// ---------------------------------------------------------------------------------------------

thread_local! {
    /// The tunnel an item is about to place, for the `on_place` that follows.
    static PLACING: Cell<Option<(Pos, bool)>> = const { Cell::new(None) };
}

pub struct TunnelPart;

impl BlockPart for TunnelPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::StateForPlacement), Some(HookId::OnPlace)]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let brass = TunnelState::from_state(&level.state_string(event.state)?)?.brass;
        let at = event.context.pos;
        let pos = [at.x, at.y, at.z];
        let read = |pos: Pos| level.block_state(pos).and_then(|s| level.state_string(s));
        if !tunnels::stands_on(read(below(pos)).as_deref(), false) {
            return Some(None);
        }
        PLACING.set(Some((pos, brass)));
        Some(level.block_state_id(&TunnelState::at(brass, pos, read).state_string()))
    }

    /// `BeltTunnelItem.updateCustomBlockEntityTag`: a tunnel placed from an item encases the
    /// belt below it.
    fn on_place(&self, level: &mut dyn LevelWriteHost, event: &mut OnPlaceEvent) -> Flow {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let Some((_, brass)) = PLACING.take().filter(|(at, _)| *at == pos) else {
            return Flow::Continue;
        };
        let under = below(pos);
        let belt = level.block_state(under).and_then(|s| level.state_string(s));
        let Some(belt) = belt else {
            return Flow::Continue;
        };
        if let Some(old) = BeltSegment::from_state(&belt).filter(|b| b.casing == Casing::None) {
            let new = BeltSegment {
                casing: if brass { Casing::Brass } else { Casing::Andesite },
                covered: false,
                ..old
            };
            if let Some(new) = level.block_state_id(&new.state_string(is_wet(&belt))) {
                level.set_block(under, new, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
            }
        }
        Flow::Continue
    }
}

// ---------------------------------------------------------------------------------------------
// Block updates
// ---------------------------------------------------------------------------------------------

/// Tunnel work of one server tick, applied once the state lock is released.
#[derive(Default)]
pub struct TunnelWrites {
    states: Vec<(Pos, String)>,
    destroyed: BTreeSet<Pos>,
    drops: Vec<(Pos, ItemStack)>,
}

/// What `BeltTunnelBlock` and `BeltBlock` do about blocks that changed beside them.
pub(crate) fn update_blocks(
    host: &dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    writes: &mut TunnelWrites,
) {
    let read = |pos: Pos| block_string(host, level, pos);
    for (pos, stack) in std::mem::take(&mut st.dropped_stacks) {
        writes.drops.extend(to_item(&stack).map(|s| (pos, s)));
    }
    let changed: BTreeSet<Pos> = std::mem::take(&mut st.changed_blocks).into_iter().collect();
    let mut updated: BTreeMap<Pos, TunnelState> = BTreeMap::new();
    for &pos in &changed {
        // `BeltTunnelBlock.neighborChanged`
        let over = above(pos);
        if st.tunnels.get(over).is_some() && !tunnels::stands_on(read(pos).as_deref(), true) {
            writes.destroyed.insert(over);
        }
        for side in HORIZONTAL {
            let next = add(pos, side.vector());
            if let Some(tunnel) = st.tunnels.get(next) {
                let old = tunnel.state;
                let new = old.updated(TunnelState::at(old.brass, next, read));
                if new != old {
                    updated.entry(next).or_insert(new);
                }
            }
            // `BeltBlock.updateTunnelConnections`
            let over = above(next);
            if let Some(tunnel) = st.tunnels.get(over).filter(|_| st.belts.segment(next).is_some()) {
                let old = tunnel.state;
                let new = TunnelState::at(old.brass, over, read);
                if new != old {
                    updated.insert(over, new);
                }
            }
        }
    }
    // `BeltBlock.updateCoverProperty`
    let belts: BTreeSet<Pos> = changed.iter().flat_map(|p| [*p, below(*p)]).collect();
    for pos in belts {
        let Some(belt) = st
            .belts
            .segment(pos)
            .filter(|b| b.casing != Casing::None && b.slope == Slope::Horizontal)
        else {
            continue;
        };
        let covered = covers_belt(host, level, above(pos));
        let Some(now) = read(pos).filter(|_| covered != belt.covered) else {
            continue;
        };
        if BeltSegment::from_state(&now) == Some(belt) {
            let new = BeltSegment { covered, ..belt };
            writes.states.push((pos, new.state_string(is_wet(&now))));
        }
    }
    updated.retain(|pos, _| !writes.destroyed.contains(pos));
    writes.states.extend(updated.into_iter().map(|(p, s)| (p, s.state_string())));
    let CreateState {
        tunnels, funnels, ..
    } = st;
    for (pos, filter) in tunnels.connect(|pos| funnels.get(pos).map(|f| f.state)) {
        if filters::is_filter(&filter.item().id(host)) {
            writes.drops.push((pos, filter));
        }
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: TunnelWrites) {
    for pos in writes.destroyed {
        let still = block_string(host, level, pos).and_then(|s| TunnelState::from_state(&s));
        if still.is_some() {
            let _ = level.destroy_block(host, pos, true, None, false);
        }
    }
    for (pos, new) in writes.states {
        // The state may be stale: only ever replace the same block.
        let id = |s: &str| s.split('[').next().unwrap_or(s).to_owned();
        if block_string(host, level, pos).is_some_and(|now| id(&now) == id(&new)) {
            set_state(host, level, pos, &new);
        }
    }
    for (pos, stack) in writes.drops {
        let [x, y, z] = pos.map(|v| f64::from(v) + 0.5);
        let _ = level.spawn_item_with_motion(host, x, y, z, stack, [0.0, 0.2, 0.0], 10);
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TunnelClick {
    Filter(Dir),
    /// On the mode slot: holding opens the board.
    Mode,
    /// Takes back what a brass tunnel is distributing.
    Take,
    Wrench,
    Dismantle,
    Refuse,
}

/// The slot under the crosshair.
pub fn aimed_slot(state: TunnelState, distributes: bool, face: Dir, local: [f64; 3]) -> Option<TunnelClick> {
    if !state.brass {
        return None;
    }
    if state.sides().any(|d| d == face) && tunnels::hits(tunnels::filter_slot(face), local) {
        return Some(TunnelClick::Filter(face));
    }
    (face == Dir::Up && distributes && tunnels::hits(MODE_SLOT, local)).then_some(TunnelClick::Mode)
}

/// Decided the same way on both sides.
pub fn classify(
    block: &str,
    pos: Pos,
    held: Option<&str>,
    sneaking: bool,
    face: Dir,
    hit: [f64; 3],
) -> Option<TunnelClick> {
    let tunnel = TunnelState::from_state(block)?;
    let (distributes, holding) = state().lock().map_or((false, false), |st| {
        (
            st.tunnels.get(pos).is_some_and(|t| t.has_distribution()),
            !st.tunnels.held_by_row(pos).is_empty(),
        )
    });
    let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    if let Some(slot) = aimed_slot(tunnel, distributes, face, local).filter(|_| !sneaking) {
        return Some(slot);
    }
    if holding && (!sneaking || held.is_none()) {
        return Some(TunnelClick::Take);
    }
    match held {
        Some("create:wrench") if sneaking => Some(TunnelClick::Dismantle),
        Some("create:wrench") if tunnel.wrenched().is_some() => Some(TunnelClick::Wrench),
        Some("create:wrench") => Some(TunnelClick::Refuse),
        _ => None,
    }
}

pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    block: &str,
    player: u128,
    click: TunnelClick,
) {
    match click {
        // The client opens the board.
        TunnelClick::Mode | TunnelClick::Refuse => {}
        TunnelClick::Filter(side) => {
            if let Ok(mut st) = state().lock() {
                st.pending_filters.push((pos, FilterChange::TunnelItem { player, side }));
            }
        }
        TunnelClick::Wrench => {
            let new = TunnelState::from_state(block).and_then(TunnelState::wrenched);
            if let Some(new) = new.and_then(|s| host.block_state_id(&s.state_string())) {
                let _ = level.set_block(host, pos, new, BlockUpdateFlags::CLIENTS);
            }
        }
        TunnelClick::Dismantle => funnel_hooks::dismantle(host, level, pos, player),
        TunnelClick::Take => {
            let (taken, pitch) = match state().lock() {
                Ok(mut st) => {
                    let pitch = 1.0 + st.belt_random.next(1000) as f32 / 1000.0;
                    (st.tunnels.take_from_row(pos), pitch)
                }
                Err(_) => return,
            };
            if let Some(p) = host.player(player) {
                for stack in taken.iter().filter_map(to_item) {
                    let _ = p.give_stack(host, stack);
                }
            }
            let at = pos.map(|v| f64::from(v) + 0.5);
            let sound = "minecraft:entity.item.pickup";
            let _ = level.play_sound(host, sound, at, SoundSource::Players, 0.2, pitch);
        }
    }
}
