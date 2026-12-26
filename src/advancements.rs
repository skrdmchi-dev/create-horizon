//! `AdvancementBehaviour` and `CreateAdvancement`: who placed a machine, and what they are awarded
//! for it.

use std::sync::Arc;

use mod_api::*;

use crate::world_kinetics::Pos;
use crate::{CreateState, state};

/// The machines that remember who placed them.
const OWNED: [&str; 12] = [
    "create:windmill_bearing",
    "create:mechanical_bearing",
    "create:clockwork_bearing",
    "create:mechanical_piston",
    "create:sticky_mechanical_piston",
    "create:rope_pulley",
    "create:gantry_carriage",
    "create:packager",
    "create:package_frogport",
    crate::fixtures::CLOCK,
    crate::fixtures::SURPRISE_CLOCK,
    "create:factory_gauge",
];

pub fn is_owned(id: &str) -> bool {
    OWNED.contains(&id)
}

/// `AdvancementBehaviour.setPlacedBy`
struct OwnedPart;

impl BlockPart for OwnedPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::SetPlacedBy)]
    }

    fn set_placed_by(&self, host: &mut dyn ServerHost, event: &mut SetPlacedByEvent<'_>) {
        let _in = crate::dims::at(&*host);
        let players = host.players().server_players();
        let placer = players.into_iter().find(|p| Some(p.entity()) == event.placer);
        if let (Some(player), Ok(mut st)) = (placer, state().lock()) {
            st.storage.owners.insert(event.pos, player.uuid());
        }
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    let part: Arc<dyn BlockPart> = Arc::new(OwnedPart);
    for id in OWNED {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_owner", Arc::clone(&part));
    }
}

/// `SmartBlockEntity.award`: told at the end of the tick.
pub fn award(st: &mut CreateState, pos: Pos, name: &'static str) {
    if let Some(owner) = st.storage.owners.get(&pos) {
        st.awards.push((*owner, name));
    }
}

/// `Contraption.containsBlockBreakers`
pub fn breaks_blocks(id: &str) -> bool {
    matches!(
        id,
        "create:mechanical_drill" | "create:mechanical_saw" | "create:mechanical_plough"
            | "create:mechanical_roller" | "create:mechanical_harvester"
    )
}

/// `CreateAdvancement.awardTo`. Mods can't add criteria triggers, so theirs are
/// `minecraft:impossible` and awarded outright.
pub fn give(host: &mut dyn ServerHost, awards: Vec<(u128, &'static str)>) {
    for (player, name) in awards {
        if let (Some(player), Ok(id)) = (host.player(player), Identifier::parse(&format!("create:{name}"))) {
            player.award_advancement(host, &id, None);
        }
    }
}
