//! Horizon side of Item Vaults: comparators, clicks, filling a whole layer, and the block states.
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use mod_api::{
    AnalogOutputEvent, BlockPart, BlockUpdateFlags, HasAnalogOutputEvent, HookId, Host, LevelHost,
    LevelRef, NeighbourUpdate, ServerHost, SoundSource,
};

use crate::dims::{self, PerLevel};
use crate::belt_hooks::block_string;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::tunnels::add;
use crate::vaults::{self, ID, Look};
use crate::{CreateState, consume_held_in_survival, is_replaceable_state};

pub type Vaults = vaults::Vaults<mod_api::ItemStack>;

/// What comparators read, apart from the mod's state: they ask while it may be in use.
static SIGNALS: PerLevel<Option<HashMap<Pos, u8>>> = PerLevel::new([const { Mutex::new(None) }; crate::dims::SLOTS]);

pub fn forget_world() {
    if let Ok(mut signals) = SIGNALS.here().lock() {
        *signals = None;
    }
}

pub struct VaultPart;

impl BlockPart for VaultPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::HasAnalogOutput), Some(HookId::AnalogOutput)]
    }

    fn has_analog_output(&self, _level: &dyn LevelHost, event: &mut HasAnalogOutputEvent) {
        event.output = true;
    }

    fn analog_output(&self, _level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        let _in = dims::enter(event.dimension);
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let signal = SIGNALS.here().lock().ok().and_then(|s| s.as_ref()?.get(&pos).copied());
        event.output = signal.unwrap_or(0).into();
    }
}

/// `ItemVaultBlock.getStateForPlacement`
pub fn placement_axis(clicked: Option<Axis>, sneaking: bool, look: Dir) -> Axis {
    clicked.filter(|_| !sneaking).unwrap_or(look.axis())
}

// ---------------------------------------------------------------------------------------------
// The server tick
// ---------------------------------------------------------------------------------------------

/// A vault just clicked onto another one.
pub struct Placing {
    pub player: u128,
    pub on: Pos,
    pub face: Dir,
}

/// A layer to fill, and how many vaults the player has to have for it.
struct Layer {
    player: u128,
    blocks: Vec<Pos>,
    state: String,
}

#[derive(Default)]
pub struct VaultWrites {
    looks: Vec<(Pos, Look)>,
    comparators: Vec<Pos>,
    layers: Vec<Layer>,
}

pub fn tick(st: &mut CreateState, writes: &mut VaultWrites) {
    // Before the new block joins, as `ItemVaultItem` looks at the vault it was placed on.
    for placing in std::mem::take(&mut st.placing_vaults) {
        writes.layers.extend(layer(&st.storage.vaults, &placing));
    }
    let vaults = &mut st.storage.vaults;
    vaults.tick();
    for pos in std::mem::take(&mut vaults.restate) {
        writes.looks.extend(vaults.look(pos).map(|look| (pos, look)));
    }
    if vaults.touched.is_empty() {
        return;
    }
    let Ok(mut signals) = SIGNALS.here().lock() else { return };
    let signals = signals.get_or_insert_default();
    let mut read: BTreeMap<Pos, u8> = BTreeMap::new();
    for pos in std::mem::take(&mut vaults.touched) {
        let Some(blocks) = vaults.inventory(pos) else {
            signals.remove(&pos);
            continue;
        };
        if read.contains_key(&pos) {
            continue;
        }
        let signal = vaults.signal(pos);
        read.extend(blocks.into_iter().map(|p| (p, signal)));
    }
    for (pos, signal) in read {
        if signals.insert(pos, signal).unwrap_or(0) != signal {
            writes.comparators.push(pos);
        }
    }
}

/// `ItemVaultItem.tryMultiPlace`: a vault set on the end of a wide one brings the rest of its layer.
fn layer(vaults: &Vaults, placing: &Placing) -> Option<Layer> {
    let origin = vaults.controller(placing.on)?;
    let vault = vaults.get(origin)?;
    let placed = add(placing.on, placing.face.vector());
    if vault.radius == 1 || placing.face.axis() != vault.axis || vaults.get(placed).is_none() {
        return None;
    }
    let along = if vault.axis == Axis::X { 0 } else { 2 };
    let ahead = placing.face.vector()[along] > 0;
    let mut start = origin;
    start[along] += if ahead { vault.length } else { -1 };
    if start[along] != placed[along] {
        return None;
    }
    Some(Layer {
        player: placing.player,
        blocks: vaults::blocks(start, vault.axis, vault.radius, 1).collect(),
        state: format!("{ID}[axis={}]", vault.axis.name()),
    })
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: VaultWrites) {
    for layer in writes.layers {
        fill_layer(host, level, &layer);
    }
    let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::KNOWN_SHAPE;
    for (pos, look) in writes.looks {
        let wanted = look.state_string();
        let is_vault = |s: &String| s.starts_with(ID) && *s != wanted;
        if block_string(host, level, pos).filter(is_vault).is_some()
            && let Some(state) = host.block_state_id(&wanted)
        {
            let _ = level.set_block(host, pos, state, flags);
        }
    }
    for pos in writes.comparators {
        if let Some(state) = level.block_state(host, pos) {
            let _ = level.update_neighbors(host, pos, state, NeighbourUpdate::OutputSignal);
        }
    }
}

fn fill_layer(host: &mut dyn ServerHost, level: LevelRef, layer: &Layer) {
    let mut free = Vec::new();
    for &pos in &layer.blocks {
        match block_string(host, level, pos) {
            Some(s) if s.starts_with(ID) => {}
            Some(s) if is_replaceable_state(&s) => free.push(pos),
            _ => return,
        }
    }
    let Some(player) = host.player(layer.player) else { return };
    let creative = player.is_creative(host).unwrap_or(false);
    let slots = player.inventory_slots(host).unwrap_or_default();
    let hand = player.selected_slot(host).map(|s| s as u32);
    let held = [hand, Some(40)].into_iter().flatten().find_map(|hand| {
        let (_, stack) = slots.iter().find(|(slot, _)| *slot == hand)?;
        (crate::resolve_item_id(host, stack.item()).as_deref() == Some(ID)).then(|| stack.count())
    });
    if !creative && held.unwrap_or(0) < free.len() as _ {
        return;
    }
    let Some(state) = host.block_state_id(&layer.state) else { return };
    for pos in free {
        let low = pos.map(f64::from);
        let blocked = level
            .entities_in(host, low.map(|v| v + 0.001), low.map(|v| v + 0.999))
            .unwrap_or_default()
            .into_iter()
            .any(|e| host.item_entity(e).is_none());
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        if blocked || !level.set_block(host, pos, state, flags).unwrap_or(false) {
            continue;
        }
        consume_held_in_survival(host, layer.player, ID);
        // `SILENCED_METAL`, as `BlockItem.place` plays it.
        let sound = "minecraft:block.netherite_block.place";
        let _ = level.play_sound(host, sound, low.map(|v| v + 0.5), SoundSource::Blocks, 0.55, 1.2);
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VaultClick {
    Turn,
    Dismantle,
    /// A wrench on a side changes nothing.
    Nothing,
}

pub fn classify(state: &str, held: Option<&str>, sneaking: bool, face: Option<Dir>) -> Option<VaultClick> {
    vaults::axis_of(state)?;
    if held != Some("create:wrench") {
        return None;
    }
    Some(match face {
        _ if sneaking => VaultClick::Dismantle,
        Some(Dir::Up | Dir::Down) => VaultClick::Turn,
        _ => VaultClick::Nothing,
    })
}

pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    state: &str,
    player: u128,
    click: VaultClick,
) {
    match click {
        VaultClick::Dismantle => crate::funnel_hooks::dismantle(host, level, pos, player),
        VaultClick::Turn => {
            let axis = if vaults::axis_of(state) == Some(Axis::X) { "z" } else { "x" };
            // The block change splits the vault it was part of.
            if crate::belt_hooks::set_state(host, level, pos, &format!("{ID}[axis={axis}]")) {
                let at = pos.map(|v| f64::from(v) + 0.5);
                let _ = level.play_sound(host, "create:wrench_rotate", at, SoundSource::Blocks, 1.0, 1.0);
            }
        }
        VaultClick::Nothing => {}
    }
}

/// The blocks a funnel or chute at a vault reaches; none in chunks that are not loaded.
pub fn reach(host: &dyn Host, level: LevelRef, vaults: &Vaults, pos: Pos) -> Option<Vec<Pos>> {
    let mut loaded: HashMap<[i32; 2], bool> = HashMap::new();
    let mut all = vaults.inventory(pos)?;
    all.retain(|p| {
        let chunk = crate::persistence::chunk_of(*p);
        *loaded
            .entry(chunk)
            .or_insert_with(|| level.chunk_ref(host, chunk).is_some_and(|c| c.loaded(host)))
    });
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placing_follows_the_vault_clicked_unless_sneaking() {
        assert_eq!(placement_axis(Some(Axis::X), false, Dir::North), Axis::X);
        assert_eq!(placement_axis(Some(Axis::X), true, Dir::North), Axis::Z);
        assert_eq!(placement_axis(None, false, Dir::East), Axis::X);
    }

    #[test]
    fn a_wide_vault_brings_its_layer_at_its_ends_only() {
        let mut v = Vaults::default();
        for x in 0..2 {
            for y in 0..2 {
                v.set_state([x, y, 0], Some(Axis::Z));
            }
        }
        v.tick();
        v.set_state([1, 0, 1], Some(Axis::Z));
        let placing = |on, face| Placing { player: 0, on, face };
        let filled = layer(&v, &placing([1, 0, 0], Dir::South)).unwrap();
        assert_eq!(filled.blocks, vec![[0, 0, 1], [0, 1, 1], [1, 0, 1], [1, 1, 1]]);
        v.set_state([2, 0, 0], Some(Axis::Z));
        assert!(layer(&v, &placing([1, 0, 0], Dir::East)).is_none());
    }
}
