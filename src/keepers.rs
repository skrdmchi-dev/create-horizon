//! The mob on a seat beside a Stock Ticker: `StockTickerInteractionHandler` and `CreateHatArmorLayer`.
//! Left out: the hats of train conductors.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mod_api::{
    BlockEntityDrawContext, EntityInteractEvent, EntityLayers, EntityRef, EntityRenderLayer,
    EntityRenderState, EquipmentSlot, Hand, Host, HostSide, InteractionResult, LayerTarget, LevelRef,
    LivingModelPosedEvent, ModelRef, PartPose, PosedParts, ServerHost,
};

use crate::belt_hooks::block_string;
use crate::engine::kinetics::Pos;
use crate::hat_heads::HEADS;
use crate::observers::id_of;
use crate::stock_hooks::{self, TICKER};
use crate::tunnels::{HORIZONTAL, add};
use crate::{CreateState, stock_screen};

/// `isKeeperPresent` and `getStockTickerPosition`: beside the ticker, or one lower.
fn seats(ticker: Pos) -> impl Iterator<Item = Pos> {
    [0, -1].into_iter().flat_map(move |y| HORIZONTAL.map(|d| add(add(ticker, d.vector()), [0, y, 0])))
}

/// Whoever sits at a ticker. The last one found, as on Create's screen.
pub fn seated(host: &dyn Host, level: LevelRef, ticker: Pos) -> Option<EntityRef> {
    seats(ticker).filter_map(|p| crate::seats::rider(host, level, p)).last()
}

/// `getStockTickerPosition`: the only ticker beside a seated mob.
pub fn ticker_of(host: &dyn Host, level: LevelRef, entity: EntityRef) -> Option<Pos> {
    // Only the living sit, and no packages. A client cannot ask which of the two this is.
    let pos = entity.position(host)?.map(|v| v.floor() as i32);
    // Mobs with long legs have their feet in the block below the seat.
    let sits = [0, 1].into_iter().any(|y| crate::seats::rider(host, level, add(pos, [0, y, 0])) == Some(entity));
    if !sits {
        return None;
    }
    let beside = [0, 1].into_iter().flat_map(|y| HORIZONTAL.map(|d| add(add(pos, d.vector()), [0, y, 0])));
    let mut found = beside.filter(|p| block_string(host, level, *p).is_some_and(|s| id_of(&s) == TICKER));
    found.next().filter(|_| found.next().is_none())
}

/// `interactWithLogisticsManager`
pub fn interact(host: HostSide<'_>, event: &EntityInteractEvent<'_>) -> Option<InteractionResult> {
    if event.hand != Hand::Main {
        return None;
    }
    let id = u32::try_from(event.entity).ok()?;
    match host {
        HostSide::Client(client) => {
            let level = client.client_session().client_level()?;
            let ticker = ticker_of(&*client, level, client.entity(id)?)?;
            stock_screen::open(client, ticker);
        }
        HostSide::Server(server) => {
            let entity = server.entity(id)?;
            let level = entity.level(&*server)?;
            let ticker = ticker_of(&*server, level, entity)?;
            let player = server.players().acting_player()?.uuid();
            stock_hooks::keeper_clicked(server, level, ticker, player);
        }
    }
    Some(InteractionResult::Success)
}

// ---------------------------------------------------------------------------------------------
// The hat
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Hats {
    model: Option<ModelRef>,
    worn: HashMap<u32, Hat>,
}

struct Hat {
    /// Entities of all levels are in one list.
    level: LevelRef,
    /// How the head was last posed: the model, and its parts down to the head.
    head: Option<(usize, Vec<PartPose>)>,
}

static HATS: Mutex<Option<Hats>> = Mutex::new(None);

fn hats() -> MutexGuard<'static, Option<Hats>> {
    let mut hats = HATS.lock().unwrap_or_else(PoisonError::into_inner);
    hats.get_or_insert_default();
    hats
}

pub fn set_model(model: Option<ModelRef>) {
    hats().as_mut().unwrap().model = model;
}

pub fn forget_world() {
    hats().as_mut().unwrap().worn.clear();
}

/// `getLogisticsHatFor`, found out by the server: a client doesn't know what others wear.
pub fn tick(host: &dyn ServerHost, level: LevelRef, st: &CreateState) {
    if st.tick_counter % 4 != 0 {
        return;
    }
    let riders = st.stock.tickers.keys().copied().flat_map(seats);
    let riders = riders.filter_map(|p| crate::seats::rider(host, level, p));
    let wears = |e: &EntityRef| {
        host.living(*e).is_some_and(|l| l.equipment(host, EquipmentSlot::Head).is_none())
            && ticker_of(host, level, *e).is_some()
    };
    let ids: Vec<u32> = riders.filter(wears).map(|e| e.id()).collect();
    let mut hats = hats();
    let worn = &mut hats.as_mut().unwrap().worn;
    worn.retain(|id, hat| hat.level != level || ids.contains(id));
    for id in ids {
        worn.entry(id).or_insert(Hat { level, head: None });
    }
}

pub fn posed(event: &LivingModelPosedEvent<'_>) {
    let mut hats = hats();
    let Some(hat) = hats.as_mut().unwrap().worn.get_mut(&event.entity.id) else { return };
    let Some(at) = HEADS.iter().position(|h| h.0 == event.layer) else { return };
    let parts: Option<Vec<PartPose>> = HEADS[at].1.split('/').map(|part| event.model.pose_by_name(part)).collect();
    if let Some(parts) = parts {
        hat.head = Some((at, parts));
    }
}

struct HatLayer;

impl EntityRenderLayer for HatLayer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        _: Option<&PosedParts>,
        draw: &mut dyn BlockEntityDrawContext,
    ) -> Result<(), String> {
        let (model, head, parts) = {
            let hats = hats();
            let hats = hats.as_ref().unwrap();
            let Some((head, parts)) = hats.worn.get(&entity.id).and_then(|h| h.head.as_ref()) else { return Ok(()) };
            let Some(model) = hats.model else { return Ok(()) };
            (model, *head, parts.clone())
        };
        if !draw.model_frame() {
            return Ok(());
        }
        let turn = |draw: &mut dyn BlockEntityDrawContext, axis, degrees| draw.rotate_about(axis, degrees, [0.0; 3]);
        // `ModelPart.translateAndRotate`
        for p in parts {
            draw.translate([p.x / 16.0, p.y / 16.0, p.z / 16.0]);
            turn(draw, [0.0, 0.0, 1.0], p.z_rot.to_degrees());
            turn(draw, [0.0, 1.0, 0.0], p.y_rot.to_degrees());
            turn(draw, [1.0, 0.0, 0.0], p.x_rot.to_degrees());
            draw.scale([p.x_scale, p.y_scale, p.z_scale]);
        }
        let (_, _, offset, scale) = HEADS[head];
        draw.translate(offset.map(|v| v / 16.0));
        draw.scale([scale; 3]);
        draw.scale([1.0, -1.0, -1.0]);
        draw.translate([0.0, -2.25 / 16.0, 0.0]);
        turn(draw, [1.0, 0.0, 0.0], -8.5);
        draw.set_shade(false);
        draw.model(model, u32::MAX).map_err(|e| format!("{e:?}"))
    }
}

/// `CreateHatArmorLayer.registerOnAll`
pub fn register_layers(layers: &mut dyn EntityLayers) {
    let layer: Arc<dyn EntityRenderLayer> = Arc::new(HatLayer);
    let mobs = layers.entity_types().into_iter().filter(|t| layers.is_living(t)).map(LayerTarget::Entity);
    let players = layers.player_models().into_iter().map(LayerTarget::Player);
    for target in mobs.chain(players).collect::<Vec<_>>() {
        // Some kinds take no layers; they go without a hat.
        let _ = layers.add(target, Arc::clone(&layer));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keeper_sits_beside_the_ticker_or_one_lower() {
        let all: Vec<Pos> = seats([0, 5, 0]).collect();
        assert_eq!(all.len(), 8);
        assert!(all.contains(&[1, 5, 0]) && all.contains(&[0, 4, -1]) && !all.contains(&[0, 4, 0]));
    }

    #[test]
    fn hats_sit_on_top_of_the_head() {
        let of = |layer: &str| HEADS.iter().find(|h| h.0 == layer).unwrap();
        assert_eq!(*of("minecraft:zombie#main"), ("minecraft:zombie#main", "head", [0.0, -8.0, 0.0], 1.0));
        assert_eq!(of("minecraft:wolf#main").1, "head/real_head");
    }
}
