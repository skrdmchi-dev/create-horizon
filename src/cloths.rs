//! Table Cloths, the shops made of them and the Shopping List: `tableCloth/` and the shop half of
//! `StockTickerInteractionHandler` from Create 6.0.10.
use std::collections::HashMap;

use mod_api::{
    BlockDropsEvent, BlockShapeKind, BlockUpdateFlags, ClientHost, Compound, CrosshairTarget, DrawContext,
    EntityPlaceEvent, Hand, Host, ItemStack, ItemTooltipEvent, LevelRef, ServerHost, SoundSource, Tag, Text,
};

use crate::belt_hooks::{block_string, to_item, to_stack};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Stack;
use crate::funnels::Slot;
use crate::persistence::{child, children, get, int, list, put, put_int, put_text, text};
use crate::requester::{self, Order};
use crate::stock::Summary;
use crate::stock_hooks::{self, TICKER, colored, hand_stack, id_tag, read_id, tell};
use crate::tunnels::{HORIZONTAL, add};
use crate::{CreateState, resolve_item_id, state};

pub const LIST: &str = "create:shopping_list";
const MOST: usize = 4;
/// `lazyTick`
const LAZY: u64 = 10;
/// `isTooBusyFor(PLAYER)`
const BUSY: usize = 50;
/// How many slots a Stock Ticker keeps payments in.
pub const REGISTER_SLOTS: usize = 27;

pub fn is_cloth(state: &str) -> bool {
    let id = state.split('[').next().unwrap_or(state);
    id.starts_with("create:") && id.ends_with("_table_cloth")
}

/// `TableClothBlockEntity`
#[derive(Clone, Debug)]
pub struct Cloth {
    pub id: String,
    pub facing: Dir,
    /// `manuallyAddedItems`
    pub items: Vec<ItemStack>,
    /// `requestData`: what one purchase gives, and where the ticker is from here.
    pub order: Order,
    pub target: Pos,
    pub owner: Option<u128>,
    /// `sideOccluded`: the price tag lies on top.
    pub covered: bool,
    /// `priceTag`
    pub price: Option<ItemStack>,
    pub amount: u32,
    /// What a shop drops as, made ahead: the drops hook can make no items.
    item: Option<ItemStack>,
}

impl Default for Cloth {
    fn default() -> Self {
        Self {
            id: String::new(),
            facing: Dir::South,
            items: Vec::new(),
            order: Order::default(),
            target: [0; 3],
            owner: None,
            covered: false,
            price: None,
            amount: 1,
            item: None,
        }
    }
}

impl Cloth {
    pub fn is_shop(&self) -> bool {
        !self.order.items.is_empty()
    }

    /// `HAS_BE`
    pub fn has_contents(&self) -> bool {
        self.is_shop() || !self.items.is_empty()
    }

    /// `getItemsForRender`
    pub fn shown(&self) -> impl Iterator<Item = &ItemStack> {
        let sold = self.order.items.iter().map(|s| &s.payload).take(MOST);
        sold.chain(self.items.iter().filter(|_| !self.is_shop()))
    }

    fn payment(&self) -> Option<Stack<ItemStack>> {
        Some(Stack { payload: self.price.clone()?, count: self.amount, maximum: 64 })
    }
}

#[derive(Default)]
pub struct Cloths {
    pub all: HashMap<Pos, Cloth>,
    /// Shops about to stand.
    placing: HashMap<Pos, Cloth>,
    /// Shops that just broke, for what they drop.
    gone: HashMap<Pos, Cloth>,
}

/// `receivedPayments` of a Stock Ticker.
#[derive(Clone, Debug)]
pub struct Register<T>(pub Vec<Option<Stack<T>>>);

impl<T> Default for Register<T> {
    fn default() -> Self {
        Self((0..REGISTER_SLOTS).map(|_| None).collect())
    }
}

impl<T: Clone + PartialEq> Register<T> {
    pub fn put(&mut self, slot: usize, stack: &Stack<T>, simulate: bool) -> u32 {
        let Some(place) = self.0.get_mut(slot) else { return 0 };
        let there = match place {
            Some(there) if there.payload != stack.payload => return 0,
            Some(there) => there.count,
            None => 0,
        };
        let n = stack.count.min(stack.maximum.min(64).saturating_sub(there));
        if n > 0 && !simulate {
            *place = Some(Stack { count: there + n, ..stack.clone() });
        }
        n
    }

    pub fn take(&mut self, slot: usize, amount: u32, simulate: bool) -> u32 {
        let Some(place) = self.0.get_mut(slot) else { return 0 };
        let n = place.as_ref().map_or(0, |s| s.count).min(amount);
        if n > 0 && !simulate {
            place.as_mut().unwrap().count -= n;
            place.take_if(|s| s.count == 0);
        }
        n
    }

    /// `ItemHandlerHelper.insertItemStacked`: onto what is there first.
    fn store(&mut self, mut stack: Stack<T>) {
        for free in [false, true] {
            for slot in 0..self.0.len() {
                if self.0[slot].is_none() == free {
                    stack.count -= self.put(slot, &stack, false);
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

// ---------------------------------------------------------------------------------------------
// Where things are
// ---------------------------------------------------------------------------------------------

/// `Direction.toYRot`
pub fn y_rot(d: Dir) -> f32 {
    match d {
        Dir::West => 90.0,
        Dir::North => 180.0,
        Dir::East => 270.0,
        _ => 0.0,
    }
}

/// `TableClothFilterSlot`
pub fn slot(facing: Dir, covered: bool) -> Slot {
    let [x, y, z]: [f32; 3] = if covered { [8.0, 0.75, 15.25] } else { [12.0, -2.75, 16.75] };
    let (dx, dz) = (x / 16.0 - 0.5, z / 16.0 - 0.5);
    let (sin, cos) = (-y_rot(facing)).to_radians().sin_cos();
    Slot {
        centre: [0.5 + dx * cos + dz * sin, y / 16.0, 0.5 + dz * cos - dx * sin],
        y_rot: 180.0 - y_rot(facing),
        x_rot: if covered { 90.0 } else { 0.0 },
    }
}

fn hits(cloth: &Cloth, pos: Pos, point: [f64; 3]) -> bool {
    let centre = slot(cloth.facing, cloth.covered).centre;
    let away: f64 = (0..3).map(|i| (point[i] - f64::from(pos[i]) - f64::from(centre[i])).powi(2)).sum();
    away.sqrt() < 0.25
}

/// `AllShapes.TABLE_CLOTH`
const SHAPE: [[f64; 3]; 2] = [[-0.0625, -0.5625, -0.0625], [1.0625, 0.0625, 1.0625]];

/// Where a ray enters the cloth at `pos`, as a part of its length, and the side it enters by.
fn clip(pos: Pos, from: [f64; 3], ray: [f64; 3]) -> Option<(f64, Dir)> {
    let (mut enter, mut leave, mut side) = (0.0, 1.0, None);
    for i in 0..3 {
        let to = |edge: usize| (f64::from(pos[i]) + SHAPE[edge][i] - from[i]) / ray[i];
        if ray[i] == 0.0 {
            if to(0) > 0.0 || to(1) < 0.0 {
                return None;
            }
            continue;
        }
        let (near, far) = if ray[i] > 0.0 { (to(0), to(1)) } else { (to(1), to(0)) };
        if near > enter {
            let mut out = [0; 3];
            out[i] = if ray[i] > 0.0 { -1 } else { 1 };
            (enter, side) = (near, Dir::from_vector(out));
        }
        leave = f64::min(leave, far);
    }
    side.filter(|_| enter <= leave).map(|side| (enter, side))
}

/// `BigOutlines.pick`: a cloth hangs out of its own block, so the game finds what is behind it. The
/// cloth between the eye and the point the game found.
fn pick(cloths: &Cloths, eye: [f64; 3], hit: [f64; 3]) -> Option<(Pos, Dir, [f64; 3])> {
    let length = |v: [f64; 3]| v.iter().map(|v| v * v).sum::<f64>();
    let to_hit: [f64; 3] = std::array::from_fn(|i| hit[i] - eye[i]);
    let far = length(to_hit).sqrt();
    if far < 1e-6 {
        return None;
    }
    let ray = to_hit.map(|v| v * (far + 1.0) / far);
    let most = far * far + 0.5;
    let away = |p: &Pos| length(std::array::from_fn(|i| f64::from(p[i]) + 0.5 - eye[i]));
    let found = cloths.all.keys().filter(|p| away(p) < (far + 3.0).powi(2)).filter_map(|&pos| {
        let (part, side) = clip(pos, eye, ray)?;
        let way = ray.map(|v| v * part);
        (length(way) < most).then(|| (pos, side, std::array::from_fn(|i| eye[i] + way[i])))
    });
    found.min_by(|a, b| away(&a.0).total_cmp(&away(&b.0)))
}

/// The cloth a player clicked, given where the game says the click went.
pub fn clicked(host: &dyn Host, player: mod_api::EntityRef, hit: [f64; 3]) -> Option<(Pos, Dir, [f64; 3])> {
    let eye = player.eye_position(host)?;
    pick(&state().lock().ok()?.cloths, eye, hit)
}

/// The cloth looked at, and where.
fn aimed_at(host: &dyn ClientHost, cloths: &Cloths) -> Option<(Pos, [f64; 3])> {
    if cloths.all.is_empty() {
        return None;
    }
    let CrosshairTarget::Block { hit, .. } = crate::contraptions::crosshair(host)? else { return None };
    let eye = host.local_player()?.entity().eye_position(host)?;
    pick(cloths, eye, hit.point).map(|(pos, _, point)| (pos, point))
}

/// `TableClothModel.getQuads`: which corners hang down, given the sides that show nothing. In the
/// order south west, north west, north east, south east.
pub fn corners(culled: impl Fn(Dir) -> bool) -> [bool; 4] {
    let culled = HORIZONTAL.map(culled);
    std::array::from_fn(|i| !culled[i] && !culled[(i + 1) % 4])
}

/// `Block.isFaceFull`
pub fn is_face_full(boxes: &[[f64; 6]], face: Dir) -> bool {
    let axis = match face.axis() {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    };
    let far = face.vector()[axis] > 0;
    boxes.iter().any(|b| {
        let touches = if far { b[axis + 3] >= 1.0 } else { b[axis] <= 0.0 };
        touches && (0..3).filter(|i| *i != axis).all(|i| b[i] <= 0.0 && b[i + 3] >= 1.0)
    })
}

/// `getStockLevelForTrade`
fn stock_level<T: Clone + PartialEq>(order: &[Stack<T>], stock: &Summary<T>, taken: &Summary<T>) -> i32 {
    let left = |s: &Stack<T>| stock.count_of(&s.payload) as i32 - taken.count_of(&s.payload) as i32;
    order.iter().filter(|s| s.count > 0).map(|s| left(s) / s.count as i32).min().unwrap_or(i32::MAX)
}

/// How many slots a payment takes.
fn slots_for<T>(payment: &Summary<T>) -> usize {
    payment.entries.iter().map(|s| s.count.div_ceil(s.maximum.max(1)) as usize).sum()
}

// ---------------------------------------------------------------------------------------------
// The Shopping List
// ---------------------------------------------------------------------------------------------

/// `ShoppingList` and `SHOPPING_LIST_ADDRESS`
#[derive(Clone, Debug, PartialEq)]
pub struct Shopping {
    pub purchases: Vec<(Pos, u32)>,
    pub owner: u128,
    pub network: u128,
    pub address: String,
}

impl Shopping {
    pub fn count(&self, cloth: Pos) -> u32 {
        self.purchases.iter().find(|p| p.0 == cloth).map_or(0, |p| p.1)
    }

    /// `addPurchases`
    fn add(&mut self, cloth: Pos) {
        match self.purchases.iter_mut().find(|p| p.0 == cloth) {
            Some(known) => known.1 += 1,
            None => self.purchases.push((cloth, 1)),
        }
    }

    /// `bakeEntries`: what is bought, and what it costs.
    fn bake(&self, cloths: &Cloths, except: Option<Pos>) -> [Summary<ItemStack>; 2] {
        let mut baked = [Summary::default(), Summary::default()];
        for &(pos, times) in self.purchases.iter().filter(|p| Some(p.0) != except) {
            let Some(cloth) = cloths.all.get(&pos).filter(|c| c.has_contents()) else { continue };
            for stack in &cloth.order.items {
                baked[0].add(&Stack { count: stack.count * times, ..stack.clone() });
            }
            if let Some(cost) = cloth.payment() {
                baked[1].add(&Stack { count: cost.count * times, ..cost });
            }
        }
        baked.map(Summary::sorted)
    }
}

const DATA: &str = "minecraft:custom_data";

pub fn is_list(host: &dyn Host, stack: &ItemStack) -> bool {
    resolve_item_id(host, stack.item()).as_deref() == Some(LIST)
}

fn read_list(host: &dyn Host, stack: &ItemStack) -> Option<Shopping> {
    if !is_list(host, stack) {
        return None;
    }
    let saved = stack.to_saved_nbt(host)?;
    let data = child(child(&saved, "components")?, DATA)?;
    let purchases = children(data, "Purchases").filter_map(|c| {
        let Some(Tag::IntArray(at)) = get(c, "At") else { return None };
        Some((Pos::try_from(at.as_slice()).ok()?, u32::try_from(int(c, "Count")?).ok()?))
    });
    Some(Shopping {
        purchases: purchases.collect(),
        owner: read_id(data, "ShopOwner")?,
        network: read_id(data, "ShopNetwork")?,
        address: text(data, "Address").unwrap_or_default(),
    })
}

fn write_list(host: &dyn Host, shopping: &Shopping) -> Option<ItemStack> {
    let mut saved = crate::make_stack(host, LIST, 1)?.to_saved_nbt(host)?;
    let mut data = Compound::new();
    put(&mut data, "Purchases", list(shopping.purchases.iter().map(|&(pos, count)| {
        let mut c = Compound::new();
        put(&mut c, "At", Tag::IntArray(pos.to_vec()));
        put_int(&mut c, "Count", count as i32);
        c
    })));
    put(&mut data, "ShopOwner", id_tag(shopping.owner));
    put(&mut data, "ShopNetwork", id_tag(shopping.network));
    put_text(&mut data, "Address", &shopping.address);
    let mut components = Compound::new();
    put(&mut components, DATA, Tag::Compound(data));
    put(&mut saved, "components", Tag::Compound(components));
    ItemStack::from_saved_nbt(host, &saved)
}

/// A sneaking click throws the list away.
pub fn discard(host: &mut dyn ServerHost, player: u128) {
    let Some(who) = host.player(player) else { return };
    let Some((slot, _)) = hand_stack(&*host, who).filter(|(_, s)| is_list(&*host, s)) else { return };
    let _ = who.set_inventory_slot(host, slot, None);
    tell(host, player, "table_cloth.shopping_list_discarded", "Shopping list discarded", "white");
    let entity = who.entity();
    if let (Some(level), Some(at)) = (entity.level(&*host), entity.position(&*host)) {
        let _ = level.play_sound(host, "minecraft:item.book.page_turn", at, SoundSource::Players, 1.0, 1.0);
    }
}

// ---------------------------------------------------------------------------------------------
// The block
// ---------------------------------------------------------------------------------------------

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, id: &str) {
    if id == TICKER {
        st.storage.registers.entry(pos).or_default();
    } else if let Some(register) = st.storage.registers.remove(&pos) {
        st.dropped_stacks.extend(register.0.into_iter().flatten().map(|s| (pos, s)));
    }
    if is_cloth(id) {
        let placing = &mut st.cloths.placing;
        let cloth = st.cloths.all.entry(pos).or_insert_with(|| placing.remove(&pos).unwrap_or_default());
        id.clone_into(&mut cloth.id);
    } else if let Some(mut gone) = st.cloths.all.remove(&pos) {
        let one = |payload| (pos, Stack { payload, count: 1, maximum: 64 });
        st.dropped_stacks.extend(std::mem::take(&mut gone.items).into_iter().map(one));
        if gone.is_shop() {
            st.cloths.gone.insert(pos, gone);
        }
    }
}

/// `getDrops`: a shop drops as the item it was placed from.
fn as_item(pos: Pos, stack: &ItemStack) -> Option<ItemStack> {
    let st = state().lock().ok()?;
    let item = st.cloths.all.get(&pos).or_else(|| st.cloths.gone.get(&pos))?.item.clone()?;
    (item.item() == stack.item()).then_some(item)
}

pub fn block_drops(event: &mut BlockDropsEvent<'_>) {
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    for drop in event.drops.iter_mut() {
        if let Some(stack) = as_item(pos, &drop.stack) {
            drop.stack = stack;
        }
    }
}

/// The same for what a wrench picks up.
pub fn picked_up(pos: Pos, stack: ItemStack) -> ItemStack {
    as_item(pos, &stack).unwrap_or(stack)
}

/// `setPlacedBy`: remembers what the cloth in hand sells.
pub fn block_placed(host: &mut dyn ServerHost, event: &EntityPlaceEvent) {
    if !host.block_state_string(event.state).is_some_and(|s| is_cloth(&s)) {
        return;
    }
    let Some(player) = event.placer.and_then(|e| e.uuid(host)).and_then(|id| host.player(id)) else { return };
    let held = hand_stack(&*host, player).map(|(_, s)| s);
    prepare(host, [event.pos.x, event.pos.y, event.pos.z], player.uuid(), held.as_ref());
}

/// `Player.getDirection().getOpposite()`
fn towards(host: &dyn Host, player: mod_api::PlayerRef) -> Dir {
    let yaw = player.entity().rotation(host).map_or(0.0, |r| r[0]);
    crate::horizontal_from_yaw(yaw).opposite()
}

fn prepare(host: &mut dyn ServerHost, pos: Pos, player: u128, held: Option<&ItemStack>) {
    let programmed = held.and_then(|s| requester::programmed(&*host, s));
    let facing = host.player(player).map_or(Dir::South, |p| towards(&*host, p));
    {
        let Ok(mut st) = state().lock() else { return };
        st.cloths.placing.clear();
        let Some((order, ticker)) = programmed.clone() else { return };
        let target = std::array::from_fn(|i| ticker[i] - pos[i]);
        let cloth = Cloth { facing, order, target, owner: Some(player), ..Cloth::default() };
        st.cloths.placing.insert(pos, cloth);
        st.awards.push((player, "table_cloth_shop"));
    }
    // `AutoRequestData.readFromItem`
    let near = programmed.is_some_and(|(_, ticker)| requester::in_reach(pos, ticker));
    let (key, plain, color) = if near {
        ("redstone_requester.keeper_connected", "Connected to Stock keeper successfully", "white")
    } else {
        ("redstone_requester.keeper_too_far_away", "Requester too far away from Stock keeper", "red")
    };
    tell(host, player, key, plain, color);
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// The price tag without a price takes the item in hand at once.
    Price,
    /// One with a price: the client tells a short click from holding.
    Hold,
    /// `PlacementHelper`: another cloth goes beside this one.
    Beside,
    Use,
}

/// `ValueSettingsInputHandler` and `useItemOn`.
pub fn classify(
    state: &str,
    pos: Pos,
    held: Option<&str>,
    player: u128,
    sneaking: bool,
    face: Dir,
    point: [f64; 3],
) -> Option<Click> {
    if !is_cloth(state) {
        return None;
    }
    let st = crate::state().lock().ok()?;
    let cloth = st.cloths.all.get(&pos);
    let sells = |c: &&Cloth| c.is_shop() && c.owner.is_none_or(|o| o == player);
    if let Some(cloth) = cloth.filter(sells).filter(|c| !sneaking && hits(c, pos, point)) {
        return Some(if cloth.price.is_some() { Click::Hold } else { Click::Price });
    }
    if face == Dir::Down || (sneaking && held.is_some()) {
        return None;
    }
    if held.is_some_and(is_cloth) {
        return Some(Click::Beside);
    }
    (held.is_some() || cloth.is_some_and(Cloth::has_contents)).then_some(Click::Use)
}

pub fn click_client(st: &mut CreateState, pos: Pos, click: Click) {
    if click == Click::Hold {
        st.value_ui.filter_hold.get_or_insert((pos, 0));
    }
}

/// False when the click does nothing at all.
pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128, point: [f64; 3], click: Click) -> bool {
    if host.player(player).and_then(|p| p.may_build(&*host)) == Some(false) {
        return false;
    }
    match click {
        Click::Hold => {}
        Click::Price => {
            if let Ok(mut st) = state().lock() {
                st.pending_filters.push((pos, crate::funnel_hooks::FilterChange::Item { player }));
            }
        }
        Click::Beside => beside(host, level, pos, player, point),
        Click::Use => {
            let sells = {
                let Ok(mut st) = state().lock() else { return true };
                crate::adopt_block(&*host, level, &mut st, pos);
                st.cloths.all.get(&pos).is_some_and(Cloth::is_shop)
            };
            if sells { buy(host, level, pos, player) } else { lay(host, level, pos, player) }
        }
    }
    true
}

/// `IPlacementHelper.orderedByDistanceExceptAxis`
fn nearest_sides(pos: Pos, point: [f64; 3]) -> [Dir; 4] {
    let mut sides = [Dir::North, Dir::South, Dir::West, Dir::East];
    let away = |d: &Dir| -> f64 {
        let v = d.vector();
        (0..3).map(|i| (point[i] - f64::from(pos[i]) - 0.5 - f64::from(v[i])).powi(2)).sum()
    };
    sides.sort_by(|a, b| away(a).total_cmp(&away(b)));
    sides
}

fn beside(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128, point: [f64; 3]) {
    let free = |at: &Pos| block_string(&*host, level, *at).is_some_and(|s| crate::is_replaceable_state(&s));
    let Some(at) = nearest_sides(pos, point).map(|d| add(pos, d.vector())).into_iter().find(free) else { return };
    let Some(held) = host.player(player).and_then(|p| hand_stack(&*host, p)).map(|(_, s)| s) else { return };
    let Some(id) = resolve_item_id(&*host, held.item()).filter(|id| is_cloth(id)) else { return };
    let Some(block) = host.block_state_id(&id) else { return };
    prepare(host, at, player, Some(&held));
    if level.set_block(host, at, block, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS) != Ok(true) {
        return;
    }
    let sound = match id.as_str() {
        "create:andesite_table_cloth" => "minecraft:block.stone.place",
        "create:brass_table_cloth" => "minecraft:block.metal.place",
        "create:copper_table_cloth" => "minecraft:block.copper.place",
        _ => "minecraft:block.wool.place",
    };
    let _ = level.play_sound(host, sound, middle(at), SoundSource::Blocks, 1.0, 0.8);
    crate::consume_held_in_survival(host, player, &id);
}

/// `use` on a cloth that sells nothing: items are put on it and taken off again.
fn lay(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128) {
    let Some(who) = host.player(player) else { return };
    let Some(slot) = who.selected_slot(&*host).map(|s| s as u32) else { return };
    let held = hand_stack(&*host, who).map(|(_, s)| s);
    let facing = towards(&*host, who);
    let sound = {
        let Ok(mut st) = state().lock() else { return };
        let Some(cloth) = st.cloths.all.get_mut(&pos) else { return };
        let (left, sound) = match held {
            None => {
                let Some(item) = cloth.items.pop() else { return };
                (Some(item), "minecraft:entity.item_frame.remove_item")
            }
            Some(held) => {
                let Some(one) = to_stack(&*host, &held).filter(|_| cloth.items.len() < MOST) else { return };
                cloth.items.push(one.payload.clone());
                cloth.facing = facing;
                let left = to_item(&Stack { count: one.count - 1, ..one }).filter(|s| s.count() > 0);
                (left, "minecraft:entity.item_frame.add_item")
            }
        };
        drop(st);
        let _ = who.set_inventory_slot(host, slot, left);
        sound
    };
    let _ = level.play_sound(host, sound, middle(pos), SoundSource::Blocks, 0.5, 1.0);
}

fn deny(host: &mut dyn ServerHost, level: LevelRef, at: [f64; 3], volume: f32) {
    let _ = level.play_sound(host, "create:deny", at, SoundSource::Blocks, volume, 1.0);
}

/// `placeItemBackInInventory`, or into the hand when that is free.
fn give_list(host: &mut dyn ServerHost, player: u128, stack: ItemStack) {
    let Some(who) = host.player(player) else { return };
    let free = hand_stack(&*host, who).is_none();
    match who.selected_slot(&*host).filter(|_| free) {
        Some(slot) => drop(who.set_inventory_slot(host, slot as u32, Some(stack))),
        None => drop(who.give_stack(host, stack)),
    }
}

/// `useShop`
fn buy(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128) {
    let Some(who) = host.player(player) else { return };
    let Some(hand) = who.selected_slot(&*host).map(|s| s as u32) else { return };
    let mut slots = who.inventory_slots(&*host).unwrap_or_default();
    slots.retain(|(slot, _)| *slot < 9);
    slots.sort_by_key(|(slot, _)| *slot);
    let in_hand = slots.iter().find(|(slot, _)| *slot == hand).map(|(_, s)| s.clone());
    let mut old = None;
    for (slot, stack) in slots {
        if is_list(&*host, &stack) {
            let _ = who.set_inventory_slot(host, slot, None);
            old = Some(stack);
        }
    }
    if let Some(stack) = in_hand.as_ref().filter(|s| is_list(&*host, s)) {
        old = Some(stack.clone());
    }
    let refuse = |host: &mut dyn ServerHost, key: &str, plain: &str, color: &str| {
        tell(host, player, &format!("stock_keeper.{key}"), plain, color);
        deny(host, level, middle(pos), 0.5);
    };
    if in_hand.is_some() && old.is_none() {
        return refuse(host, "shopping_list_empty_hand", "Empty hand required to start a shopping list", "white");
    }
    let known = old.as_ref().and_then(|s| read_list(&*host, s));
    let (owner, address, network, stock) = {
        let Ok(mut st) = state().lock() else { return };
        let Some(cloth) = st.cloths.all.get(&pos).cloned() else { return };
        if cloth.price.is_none() {
            drop(st);
            return refuse(host, "no_price_set", "Shop owner must set a price first", "white");
        }
        let ticker = add(pos, cloth.target);
        let network = st.stock.tickers.get(&ticker).map(|t| t.freq).filter(|_| stock_hooks::has_keeper(&*host, level, &st, ticker));
        let Some(network) = network else {
            drop(st);
            return refuse(host, "keeper_missing", "Stock keeper missing", "red");
        };
        let stock = stock_hooks::summary(host, level, &mut st, network);
        let taken = known.as_ref().map(|l| l.bake(&st.cloths, Some(pos))[0].clone()).unwrap_or_default();
        let stock = stock_level(&cloth.order.items, &stock, &taken);
        (cloth.owner.unwrap_or(0), cloth.order.address, network, stock)
    };
    if stock == 0 {
        refuse(host, "out_of_stock", "Out of Stock", "red");
        if let Some(old) = old {
            give_list(host, player, old);
        }
        return;
    }
    let goes_on = known.filter(|l| l.owner == owner && l.network == network);
    let fresh = goes_on.is_none();
    let mut shopping = goes_on.unwrap_or(Shopping { purchases: Vec::new(), owner, network, address: String::new() });
    shopping.address = address;
    if shopping.count(pos) as i32 >= stock {
        if let Some(entry) = shopping.purchases.iter_mut().find(|p| p.0 == pos) {
            entry.1 = entry.1.min(stock.max(0) as u32);
        }
        tell(host, player, "stock_keeper.limited_stock", "Stock limit reached", "red");
    } else {
        let _ = level.play_sound(host, "create:confirm_2", middle(pos), SoundSource::Blocks, 0.5, 1.0);
        shopping.add(pos);
        if fresh {
            let plain = "Use this list to add more to your purchase";
            tell(host, player, "stock_keeper.use_list_to_add_purchases", plain, "#EEEEEE");
            let page = "minecraft:item.book.page_turn";
            let _ = level.play_sound(host, page, middle(pos), SoundSource::Blocks, 1.0, 1.5);
        }
    }
    if let Some(stack) = write_list(&*host, &shopping) {
        give_list(host, player, stack);
    }
}

/// `interactWithShop`: the list in hand is paid for at the ticker. False without a list.
pub fn check_out(host: &mut dyn ServerHost, level: LevelRef, ticker: Pos, player: u128) -> bool {
    let Some(who) = host.player(player) else { return false };
    let Some((hand, stack)) = hand_stack(&*host, who).filter(|(_, s)| is_list(&*host, s)) else { return false };
    let Some(shopping) = read_list(&*host, &stack) else { return true };
    let here = who.entity().position(&*host).unwrap_or(middle(ticker));
    let refuse = |host: &mut dyn ServerHost, key: &str, plain: &str| {
        deny(host, level, here, 1.0);
        tell(host, player, &format!("stock_keeper.{key}"), plain, "red");
    };
    let (order, cost) = {
        let Ok(mut st) = state().lock() else { return true };
        let Some(network) = st.stock.tickers.get(&ticker).map(|t| t.freq) else { return true };
        if network != shopping.network {
            drop(st);
            refuse(host, "wrong_network", "This list is for another shop");
            return true;
        }
        let [order, cost] = shopping.bake(&st.cloths, None);
        let stock = stock_hooks::fresh_summary(host, level, &mut st, network);
        if order.entries.iter().any(|e| stock.count_of(&e.payload) < e.count) {
            drop(st);
            refuse(host, "stock_level_too_low", "Purchase cancelled: Stock levels lower than expected");
            return true;
        }
        let free = st.storage.registers.get(&ticker).map_or(0, |r| r.0.iter().filter(|s| s.is_none()).count());
        if slots_for(&cost) > free {
            drop(st);
            refuse(host, "cash_register_full", "Purchase cancelled: Not enough space in Cash Register");
            return true;
        }
        (order.entries, cost.entries)
    };
    // The payment: first only counted, then taken.
    let mut slots = who.inventory_slots(&*host).unwrap_or_default();
    slots.retain(|(slot, _)| *slot < 36);
    slots.sort_by_key(|(slot, _)| *slot);
    let mut due = cost;
    let mut paid = Vec::new();
    for (slot, stack) in slots {
        let Some(mut had) = to_stack(&*host, &stack) else { continue };
        let Some(wanted) = due.iter_mut().find(|d| d.payload == had.payload && d.count > 0) else { continue };
        let n = had.count.min(wanted.count);
        wanted.count -= n;
        had.count -= n;
        paid.push((slot, had, n));
    }
    if due.iter().any(|d| d.count > 0) {
        refuse(host, "too_broke", "You cannot afford this purchase");
        return true;
    }
    for (slot, left, _) in &paid {
        let left = Some(left).filter(|s| s.count > 0).and_then(to_item);
        let _ = who.set_inventory_slot(host, *slot, left);
    }
    let mut sounds = Vec::new();
    {
        let Ok(mut st) = state().lock() else { return true };
        if let Some(register) = st.storage.registers.get_mut(&ticker) {
            for (_, stack, n) in paid {
                register.store(Stack { count: n, ..stack });
            }
        }
        if let Some(at) = st.stock.tickers.get_mut(&ticker) {
            at.address.clone_from(&shopping.address);
        }
        let mut flashes = Vec::new();
        stock_hooks::request(host, level, &mut st, shopping.network, (&order, &[]), &shopping.address, BUSY, &mut flashes);
        stock_hooks::flash(&mut st, flashes, &mut sounds);
    }
    let _ = who.set_inventory_slot(host, hand, None);
    if !order.is_empty() {
        sounds.push((ticker, "create:stock_ticker_trade", 1.0, 1.0));
    }
    for (pos, sound, volume, pitch) in sounds {
        let _ = level.play_sound(host, sound, middle(pos), SoundSource::Blocks, volume, pitch);
    }
    true
}

/// A click on a ticker hands out the payments it holds. False when there are none.
pub fn cash_out(host: &mut dyn ServerHost, level: LevelRef, ticker: Pos, player: u128) -> bool {
    let paid: Vec<_> = {
        let Ok(mut st) = state().lock() else { return false };
        let Some(register) = st.storage.registers.get_mut(&ticker).filter(|r| !r.is_empty()) else { return false };
        std::mem::take(register).0.into_iter().flatten().collect()
    };
    let Some(who) = host.player(player) else { return true };
    for stack in paid.iter().filter_map(to_item) {
        let _ = who.give_stack(host, stack);
    }
    if let Some(at) = who.entity().position(&*host) {
        let pitch = 1.0 + stock_hooks::random_id() as u8 as f32 / 255.0;
        let _ = level.play_sound(host, "minecraft:entity.item.pickup", at, SoundSource::Players, 0.2, pitch);
    }
    true
}

/// `lazyTick`
pub fn tick(host: &dyn ServerHost, level: LevelRef, st: &mut CreateState) {
    st.cloths.gone.clear();
    for (&pos, cloth) in st.cloths.all.iter_mut().filter(|(_, c)| c.is_shop() && c.item.is_none()) {
        cloth.item = crate::make_stack(host, &cloth.id, 1)
            .and_then(|s| requester::program(host, &s, None, &cloth.order, add(pos, cloth.target)));
    }
    if st.tick_counter % LAZY != 0 {
        return;
    }
    for (&pos, cloth) in st.cloths.all.iter_mut().filter(|(_, c)| c.is_shop()) {
        let front = add(pos, cloth.facing.vector());
        let below = add(front, [0, -1, 0]);
        let boxes = || level.block_shape(host, level.block_state(host, below)?, below, BlockShapeKind::Collision);
        cloth.covered = block_string(host, level, front).is_some_and(|s| is_cloth(&s))
            || boxes().is_some_and(|b| is_face_full(&b, cloth.facing.opposite()));
    }
}

fn middle(pos: Pos) -> [f64; 3] {
    pos.map(|v| f64::from(v) + 0.5)
}

// ---------------------------------------------------------------------------------------------
// The client
// ---------------------------------------------------------------------------------------------

/// The shop looked at, and whether its price tag can be set there.
fn looked_at(host: &dyn ClientHost, st: &CreateState) -> Option<(Pos, bool)> {
    let (pos, point) = aimed_at(host, &st.cloths)?;
    let cloth = st.cloths.all.get(&pos).filter(|c| c.is_shop())?;
    let player = host.local_player()?.uuid();
    Some((pos, cloth.owner.is_none_or(|o| o == player) && hits(cloth, pos, point)))
}

/// The price tag under the crosshair.
pub fn aimed(host: &dyn ClientHost) -> Option<Pos> {
    let st = state().lock().ok()?;
    looked_at(host, &st).filter(|a| a.1).map(|a| a.0)
}

/// The shop whose price its owner sees, and whether the tag is aimed at.
pub fn priced(host: &dyn ClientHost, cloths: &Cloths) -> Option<(Pos, bool)> {
    if host.is_key_down("key.keyboard.left.shift") {
        return None;
    }
    let (pos, point) = aimed_at(host, cloths)?;
    let player = host.local_player()?.uuid();
    let cloth = cloths.all.get(&pos).filter(|c| c.is_shop() && c.owner.is_none_or(|o| o == player))?;
    Some((pos, hits(cloth, pos, point)))
}

/// `refreshClientStockSnapshot` for the shop looked at.
pub fn client_tick(host: &dyn ClientHost) {
    let Ok(mut st) = state().lock() else { return };
    if st.cloths.all.is_empty() || st.tick_counter % 15 != 0 {
        return;
    }
    if let Some((pos, _)) = looked_at(host, &st) {
        let ticker = add(pos, st.cloths.all[&pos].target);
        st.stock.asks.push(stock_hooks::Ask::Stock { ticker });
    }
}

fn words(host: &dyn ClientHost, key: &str, plain: &str) -> String {
    let key = format!("create.{key}");
    host.translate(&key).filter(|f| *f != key).unwrap_or_else(|| plain.to_owned())
}

/// `FilteringRenderer.tick` on a price tag.
pub fn hover_tip(host: &dyn ClientHost) -> Option<Vec<String>> {
    if host.is_key_down("key.keyboard.left.shift") {
        return None;
    }
    let pos = aimed(host)?;
    let priced = state().lock().ok()?.cloths.all.get(&pos)?.price.is_some();
    let mut tip = vec![words(host, "table_cloth.price_per_order", "Price per Order")];
    if priced {
        tip.push(words(host, "logistics.filter.click_to_replace", "Click with item to replace"));
        tip.push(words(host, "logistics.filter.hold_to_set_amount", "Click and hold to set amount"));
    } else {
        tip.push(words(host, "logistics.filter.click_to_set", "Click with item to set"));
    }
    Some(tip)
}

/// What a Stock Ticker says about its payments, as lines of a goggle box.
pub fn register_lines(host: &dyn ClientHost, ticker: Pos) -> Option<Vec<Vec<(String, u32)>>> {
    let player = host.local_player()?.uuid();
    let paid = {
        let st = state().lock().ok()?;
        let register = st.storage.registers.get(&ticker).filter(|r| !r.is_empty())?;
        let freq = st.stock.freq_at(ticker)?;
        if !st.stock.may_administrate(freq, player) {
            return None;
        }
        let mut paid = Summary::default();
        register.0.iter().flatten().for_each(|s| paid.add(s));
        paid.sorted().entries
    };
    let mut lines = vec![vec![(words(host, "stock_ticker.contains_payments", "Contains payments:"), 0xFFFF_FFFF)]];
    for stack in paid {
        lines.push(vec![(format!("{} x{}", host.hover_name(&stack.payload), stack.count), 0xFF55_FF55)]);
    }
    lines.push(vec![(words(host, "stock_ticker.click_to_retrieve", "Click to retrieve"), 0xFFAA_AAAA)]);
    Some(lines)
}

const WIDGETS: &str = "create:gui/widgets";

/// `BlueprintOverlayRenderer` with a shop in it.
struct Overlay {
    /// What it costs, and whether the slot is lit.
    ingredients: Vec<(Stack<ItemStack>, bool)>,
    results: Vec<Stack<ItemStack>>,
    /// Nothing is for sale: `invalidShop`.
    broken: bool,
    lit: bool,
    bought: u32,
    checkout: bool,
}

/// `TableClothOverlayRenderer`. True when it draws something.
pub fn draw_overlay(host: &dyn ClientHost, draw: &mut dyn DrawContext) -> bool {
    let held = host.local_held_stack(Hand::Main);
    if held.as_ref().is_some_and(|s| resolve_item_id(host, s.item()).as_deref() == Some("create:clipboard")) {
        return false;
    }
    let shopping = held.as_ref().and_then(|s| read_list(host, s));
    let Some(overlay) = shop_overlay(host, shopping.as_ref()).or_else(|| check_out_overlay(host, shopping?)) else {
        return false;
    };
    let ticks = state().lock().map_or(0, |st| st.tick_counter);
    overlay.draw(host, draw, ticks);
    true
}

/// `displayClothShop`
fn shop_overlay(host: &dyn ClientHost, shopping: Option<&Shopping>) -> Option<Overlay> {
    let st = state().lock().ok()?;
    let (pos, false) = looked_at(host, &st)? else { return None };
    let cloth = &st.cloths.all[&pos];
    let stock = st.stock.tickers.get(&add(pos, cloth.target)).and_then(|t| st.stock.known(t.freq));
    let taken = shopping.map(|l| l.bake(&st.cloths, Some(pos))[0].clone()).unwrap_or_default();
    let level = stock.map_or(0, |s| stock_level(&cloth.order.items, s, &taken));
    let bought = shopping.map_or(0, |l| l.count(pos));
    let left = level > bought as i32;
    let price = cloth.payment();
    Some(Overlay {
        broken: price.is_none() || level == 0,
        // An empty slot stands for a missing price.
        ingredients: price.into_iter().map(|p| (p, left)).collect(),
        results: cloth.order.items.clone(),
        lit: left,
        bought,
        checkout: false,
    })
}

/// `displayShoppingList`, for the keeper looked at.
fn check_out_overlay(host: &dyn ClientHost, shopping: Shopping) -> Option<Overlay> {
    let CrosshairTarget::Entity { entity, .. } = crate::contraptions::crosshair(host)? else { return None };
    let level = host.client_session().client_level()?;
    let ticker = crate::keepers::ticker_of(host, level, entity)?;
    let [order, cost] = {
        let st = state().lock().ok()?;
        st.stock.tickers.get(&ticker).filter(|t| t.freq == shopping.network)?;
        shopping.bake(&st.cloths, None)
    };
    let mut has = Summary::default();
    let inventory = host.local_inventory().unwrap_or_default();
    inventory.iter().take(36).flatten().filter_map(|s| to_stack(host, s)).for_each(|s| has.add(&s));
    let affords = |s: &Stack<ItemStack>| has.count_of(&s.payload) >= s.count;
    Some(Overlay {
        broken: cost.entries.is_empty(),
        ingredients: cost.entries.into_iter().map(|s| (s.clone(), affords(&s))).collect(),
        results: order.entries,
        lit: true,
        bought: 0,
        checkout: true,
    })
}

impl Overlay {
    fn draw(&self, host: &dyn ClientHost, draw: &mut dyn DrawContext, ticks: u64) {
        let [wide, high] = draw.size();
        // The shop keeps the slot of its price when there is none.
        let costs = if self.checkout { self.ingredients.len() } else { 1 };
        let w = 21.0 * (costs + self.results.len()) as f32 + 30.0;
        let (mut x, y) = (((wide - w) / 2.0).trunc(), high - 100.0);
        let image = |draw: &mut dyn DrawContext, src: [f32; 4], x: f32, y: f32| {
            draw.sprite(WIDGETS, src, [x, y, src[2], src[3]], None);
        };

        // `TooltipRenderUtil.renderTooltipBackground`
        let (bx, by, bw, bh) = (x - 5.0, y - 2.0, w + 10.0, 25.0);
        for part in [
            [bx, by - 1.0, bw, 1.0],
            [bx, by + bh, bw, 1.0],
            [bx, by, bw, bh],
            [bx - 1.0, by, 1.0, bh],
            [bx + bw, by, 1.0, bh],
        ] {
            draw.fill(part, 0x5500_0000);
        }
        let centre = (wide / 2.0).trunc();
        image(draw, [128.0, 98.0, 96.0, 46.0], centre - 48.0, y - 19.0);
        if self.bought > 0 {
            if let Some(list) = crate::make_stack(host, LIST, 1) {
                draw.item_stack(&list, [centre + 20.0, y - 20.0], 16.0);
            }
            draw.text(&format!("x{}", self.bought), [centre + 36.0, y - 16.0], 0xFFEE_EEEE, true);
        }
        let slot = |lit: bool| if lit { [0.0, 46.0, 22.0, 22.0] } else { [0.0, 68.0, 22.0, 22.0] };
        let item = |draw: &mut dyn DrawContext, stack: &Stack<ItemStack>, short: bool, x: f32| {
            let at = [x + 3.0, y + 3.0];
            draw.item_stack(&stack.payload, at, 16.0);
            let label = match short {
                true => Some(format!("\u{a7}6{}", stack.count)),
                false => (stack.count != 1).then(|| stack.count.to_string()),
            };
            draw.gui_draw_item_decorations_with(&stack.payload, at, label.as_deref());
        };
        if self.ingredients.is_empty() && !self.checkout {
            image(draw, slot(false), x, y);
            x += 21.0;
        }
        for (stack, lit) in &self.ingredients {
            image(draw, slot(*lit), x, y);
            item(draw, stack, self.checkout && !lit, x);
            x += 21.0;
        }
        x += 5.0;
        image(draw, if self.broken { [52.0, 51.0, 20.0, 15.0] } else { [24.0, 51.0, 20.0, 12.0] }, x, y + 4.0);
        x += 25.0;
        for stack in &self.results {
            image(draw, slot(!self.broken && self.lit), x, y);
            item(draw, stack, false, x);
            x += 21.0;
        }
        if self.checkout {
            return;
        }
        // The tooltips of what is sold take turns.
        let tips: Vec<_> = self.results.iter().map(|s| crate::stock_screen::tooltip(host, &s.payload)).collect();
        let many = tips.iter().filter(|t| t.len() > 1).count() as u64;
        if many > 0
            && let Some(tip) = tips.get((ticks / 40 % many) as usize).filter(|t| t.len() > 1)
        {
            let _ = draw.gui_tooltip(tip, [wide, high]);
        }
    }
}

/// `appendHoverText` of a cloth that sells something, and of the Shopping List.
pub fn item_tooltip(host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
    let Some(id) = resolve_item_id(host, event.stack.item()) else { return };
    let said = |key: &str, plain: &str, color: &str| {
        colored(Text::translate_with_fallback(format!("create.{key}"), plain, Vec::new()), color)
    };
    let mut lines = Vec::new();
    if is_cloth(&id) {
        let Some((order, _)) = requester::programmed(host, event.stack) else { return };
        lines.push(said("table_cloth.shop_configured", "Item shop configured", "gold"));
        lines.extend(requester::order_lines(host, &order));
    } else if id == LIST {
        if let Some(shopping) = read_list(host, event.stack) {
            // Asked for while a screen is being drawn, the state may be taken.
            let baked = state().try_lock().ok().map(|st| shopping.bake(&st.cloths, None));
            for (cost, items) in [false, true].into_iter().zip(baked.into_iter().flatten()) {
                let color = if cost { "yellow" } else { "gray" };
                let line = |s: &Stack<ItemStack>| format!("{} x{}", host.hover_name(&s.payload), s.count);
                if cost {
                    lines.push(Text::literal(String::new()));
                    let total = words(host, "table_cloth.total_cost", "Total cost: ");
                    if let [one] = &items.entries[..] {
                        let one = colored(Text::literal(line(one)), color);
                        lines.push(colored(Text::literal(total), "gold").append(one));
                        continue;
                    }
                    lines.push(colored(Text::literal(total), "gold"));
                }
                lines.extend(items.entries.iter().map(|s| colored(Text::literal(line(s)), color)));
            }
        }
        lines.push(said("table_cloth.hand_to_shop_keeper", "Hand this to a shop keeper", "gray"));
        lines.push(said("table_cloth.sneak_click_discard", "Sneak-Click to discard", "dark_gray"));
    }
    event.lines.extend(lines.into_iter().map(|line| (line, u32::MAX)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(payload: u8, count: u32) -> Stack<u8> {
        Stack { payload, count, maximum: 64 }
    }

    fn summary(all: &[(u8, u32)]) -> Summary<u8> {
        let mut found = Summary::default();
        all.iter().for_each(|&(p, n)| found.add(&stack(p, n)));
        found
    }

    #[test]
    fn a_shop_sells_what_the_scarcest_item_allows() {
        let order = [stack(1, 4), stack(2, 1)];
        assert_eq!(stock_level(&order, &summary(&[(1, 17), (2, 9)]), &summary(&[])), 4);
        assert_eq!(stock_level(&order, &summary(&[(1, 17), (2, 9)]), &summary(&[(2, 7)])), 2);
        assert_eq!(stock_level(&order, &summary(&[(1, 17)]), &summary(&[])), 0);
    }

    #[test]
    fn payments_fill_the_register() {
        let mut register = Register::default();
        register.0[1] = Some(stack(1, 60));
        register.store(stack(1, 10));
        assert_eq!((register.0[0].clone(), register.0[1].clone()), (Some(stack(1, 6)), Some(stack(1, 64))));
        assert_eq!((register.take(0, 9, true), register.take(0, 9, false)), (6, 6));
        assert!(register.0[0].is_none() && !register.is_empty());
        assert_eq!(slots_for(&summary(&[(1, 65), (2, 1)])), 3);
    }

    #[test]
    fn a_list_counts_each_cloth() {
        let mut shopping = Shopping { purchases: Vec::new(), owner: 1, network: 2, address: String::new() };
        for pos in [[0; 3], [1; 3], [0; 3]] {
            shopping.add(pos);
        }
        assert_eq!((shopping.count([0; 3]), shopping.count([1; 3]), shopping.count([2; 3])), (2, 1, 0));
    }

    #[test]
    fn the_price_tag_hangs_where_the_owner_stood() {
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5);
        assert!(near(slot(Dir::South, false).centre, [0.75, -2.75 / 16.0, 16.75 / 16.0]));
        assert!(near(slot(Dir::North, false).centre, [0.25, -2.75 / 16.0, -0.75 / 16.0]));
        assert!(near(slot(Dir::West, false).centre, [-0.75 / 16.0, -2.75 / 16.0, 0.75]));
        assert!(near(slot(Dir::East, true).centre, [15.25 / 16.0, 0.75 / 16.0, 0.5]));
    }

    #[test]
    fn corners_need_both_of_their_sides() {
        assert_eq!(corners(|_| false), [true; 4]);
        assert_eq!(corners(|d| d == Dir::West), [false, false, true, true]);
        assert_eq!(corners(|d| d == Dir::South), [false, true, true, false]);
    }

    #[test]
    fn the_skirt_is_found_before_the_table() {
        let mut cloths = Cloths::default();
        cloths.all.insert([0, 1, 0], Cloth::default());
        // At the side of the table below: the skirt hangs a pixel before it.
        let (pos, side, at) = pick(&cloths, [0.5, 1.6, 3.0], [0.5, 0.8, 1.0]).unwrap();
        assert_eq!((pos, side), ([0, 1, 0], Dir::South));
        assert!((at[2] - 1.0625).abs() < 1e-9 && at[1] > 0.8);
        assert_eq!(pick(&cloths, [0.5, 1.0, 3.0], [0.5, 0.1, 1.0]), None);
        assert_eq!(pick(&cloths, [0.5, 3.0, 0.5], [0.5, 1.0625, 0.5]).unwrap().1, Dir::Up);
    }

    #[test]
    fn a_slab_has_no_full_side() {
        let (cube, slab) = ([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]);
        assert!(is_face_full(&[cube], Dir::North) && !is_face_full(&[slab], Dir::North));
        assert!(is_face_full(&[slab], Dir::Down) && !is_face_full(&[slab], Dir::Up));
    }

    #[test]
    fn a_cloth_goes_where_the_click_was() {
        assert_eq!(nearest_sides([0; 3], [0.9, 0.06, 0.6])[..2], [Dir::East, Dir::South]);
        assert!(is_cloth("create:red_table_cloth") && !is_cloth("create:stock_ticker[facing=north]"));
    }
}
