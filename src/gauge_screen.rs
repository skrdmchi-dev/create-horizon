//! `FactoryPanelScreen` and `FactoryPanelSetItemScreen` from Create 6.0.10.
use std::collections::HashSet;
use std::time::Instant;

use mod_api::*;

use crate::gauge_hooks::{Ask, ID, Settings, start_connecting};
use crate::gauges::{At, Gauges};
use crate::addresses::{self, AddressBox};
use crate::stock_screen::{SHIFT, alpha, centred, inside, line, play, tooltip};
use crate::{CreateState, state};

const SHEET: &str = "create:gui/factory_gauge";
const CHOOSE: &str = "create:gui/requester";
const INVENTORY: &str = "create:gui/player_inventory";
const RECIPE: [f32; 4] = [32.0, 0.0, 192.0, 96.0];
const RESTOCK: [f32; 4] = [32.0, 112.0, 192.0, 40.0];
const BOTTOM: [f32; 4] = [32.0, 176.0, 200.0, 64.0];
const INK: u32 = 0xFF3D_3C48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Opening,
    Open,
    Closing,
}

pub struct Ui {
    at: At,
    stage: Stage,
    opened: Instant,
    ticks: u32,
    kind: Kind,
}

enum Kind {
    Settings(Config),
    Choose(Choice),
}

/// The settings before they are sent.
struct Config {
    restocker: bool,
    /// Whether the connections have to be read again.
    stale: bool,
    inputs: Vec<(At, Option<ItemStack>, u32)>,
    item: Option<ItemStack>,
    output: u32,
    address: AddressBox,
    focused: bool,
    expiry: i32,
    /// `craftingActive`
    crafting: bool,
    /// `craftingIngredients`, and how many the recipe makes.
    recipe: Option<(Vec<Option<ItemStack>>, u32)>,
    reset: bool,
}

#[derive(Default)]
struct Choice {
    item: Option<ItemStack>,
    /// The inventory slot whose item the mouse carries.
    carried: Option<usize>,
    /// Inventory slots to swap at the next tick.
    swap: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Input(usize),
    Output,
    Address,
    Links,
    Promises,
    Expiry,
    Craft,
    Connect,
    Move,
    Reset,
    Confirm,
    Ghost,
    /// As `Inventory` counts: the hotbar first.
    Player(usize),
}

/// Width and height of the settings.
fn size(restocker: bool) -> [f32; 2] {
    [BOTTOM[2], BOTTOM[3] + if restocker { RESTOCK[3] } else { RECIPE[3] }]
}

fn corner([w, h]: [f32; 2], size: [f32; 2]) -> [f32; 2] {
    [((w - size[0]) / 2.0).trunc(), ((h - size[1]) / 2.0).trunc()]
}

/// Where a part of the settings is, and how large.
fn part([x, y]: [f32; 2], restocker: bool, spot: Spot) -> [f32; 4] {
    let h = size(restocker)[1];
    let (dx, dy, w, h) = match spot {
        Spot::Input(_) if restocker => (88.0, 12.0, 16.0, 16.0),
        Spot::Input(i) => (68.0 + 20.0 * (i % 3) as f32, 28.0 + 20.0 * (i / 3) as f32, 16.0, 16.0),
        Spot::Output => (160.0, 48.0, 16.0, 16.0),
        Spot::Address => (36.0, h - 51.0, 108.0, 10.0),
        Spot::Links => (9.0, h - 24.0, 16.0, 16.0),
        Spot::Promises => (68.0, h - 24.0, 16.0, 16.0),
        Spot::Expiry => (97.0, h - 24.0, 28.0, 16.0),
        Spot::Craft => (31.0, 27.0, 18.0, 18.0),
        Spot::Connect => (31.0, 47.0, 18.0, 18.0),
        Spot::Move => (31.0, 67.0, 18.0, 18.0),
        Spot::Reset => (145.0, h - 25.0, 18.0, 18.0),
        _ => (167.0, h - 25.0, 18.0, 18.0),
    };
    [x + dx, y + dy, w, h]
}

fn address_spot(at: [f32; 2], restocker: bool) -> addresses::Spot {
    let [x, y, w, h] = part(at, restocker, Spot::Address);
    addresses::Spot { at: [x, y], size: [w, h], above: false }
}

const CHOOSE_SIZE: [f32; 2] = [184.0, 196.0];

/// The same in the window that asks for an item.
fn choose_part([x, y]: [f32; 2], spot: Spot) -> [f32; 4] {
    let (dx, dy, size) = match spot {
        Spot::Ghost => (74.0, 28.0, 16.0),
        Spot::Player(i) => {
            let down = if i < 9 { 58.0 } else { 18.0 * (i / 9 - 1) as f32 };
            (13.0 + 18.0 * (i % 9) as f32, 112.0 + down, 16.0)
        }
        _ => (144.0, 63.0, 18.0),
    };
    [x + dx, y + dy, size, size]
}

impl Config {
    /// What can be clicked or pointed at.
    fn spots(&self) -> Vec<Spot> {
        let mut all = vec![Spot::Address, Spot::Links, Spot::Promises, Spot::Expiry, Spot::Reset, Spot::Confirm];
        if self.restocker {
            all.push(Spot::Input(0));
            return all;
        }
        all.extend([Spot::Output, Spot::Connect, Spot::Move]);
        all.extend(self.recipe.is_some().then_some(Spot::Craft));
        let cells = if self.crafting { 9 } else { self.inputs.len() };
        all.extend((0..cells).map(Spot::Input));
        all
    }

    fn spot(&self, at: [f32; 2], mouse: [f32; 2]) -> Option<Spot> {
        self.spots().into_iter().find(|s| inside(mouse, part(at, self.restocker, *s)))
    }

    /// `sendIt`
    fn settings(&self) -> Settings {
        let recipe = self.recipe.as_ref().filter(|_| self.crafting).map(|r| &r.0);
        let amount = |item: &Option<ItemStack>, count: u32| match recipe {
            Some(cells) => cells.iter().filter(|c| c.is_some() && *c == item).count() as u32,
            None => count,
        };
        Settings {
            address: self.address.text.clone(),
            inputs: self.inputs.iter().map(|(at, item, count)| (*at, amount(item, *count))).collect(),
            craft: recipe.cloned().unwrap_or_default(),
            output: self.output,
            expiry: self.expiry,
            reset: self.reset,
            ..Settings::default()
        }
    }
}

impl Ui {
    fn new(at: At, kind: Kind) -> Self {
        Self { at, stage: Stage::Opening, opened: Instant::now(), ticks: 0, kind }
    }

    /// `FactoryPanelSetItemScreen`
    pub fn choose(at: At) -> Self {
        Self::new(at, Kind::Choose(Choice::default()))
    }

    /// `FactoryPanelScreen`
    /// `known` are the addresses to offer.
    pub fn settings(gauges: &Gauges<ItemStack>, at: At, known: Vec<String>) -> Option<Self> {
        let gauge = gauges.get(at)?;
        let mut config = Config {
            restocker: gauges.0.get(&at.pos)?.restocker,
            stale: true,
            inputs: Vec::new(),
            item: gauge.filter.clone(),
            output: gauge.output,
            address: AddressBox::new(gauge.address.clone()),
            focused: false,
            expiry: gauge.expiry,
            crafting: !gauge.arrangement.is_empty(),
            recipe: None,
            reset: false,
        };
        config.address.known = known;
        Some(Self::new(at, Kind::Settings(config)))
    }
}

/// `convertRecipeToPackageOrderContext`: the cell of a 3x3 grid each ingredient belongs in.
fn cells(pattern: Option<&[String]>, count: usize) -> Vec<usize> {
    let place = |w: usize, h: usize, x: usize, y: usize| {
        (y + usize::from(h == 1)) * 3 + x + usize::from(w == 1)
    };
    match pattern {
        Some(rows) => {
            let full: Vec<(usize, usize)> = rows
                .iter()
                .enumerate()
                .flat_map(|(y, row)| row.chars().enumerate().filter(|(_, c)| *c != ' ').map(move |(x, _)| (x, y)))
                .collect();
            // `ShapedRecipePattern.shrink`: empty rows and columns at the edges don't count.
            let span = |of: fn(&(usize, usize)) -> usize| {
                let (low, high) = (full.iter().map(of).min().unwrap_or(0), full.iter().map(of).max().unwrap_or(0));
                (low, high - low + 1)
            };
            let ((left, w), (top, h)) = (span(|c| c.0), span(|c| c.1));
            full.iter().map(|(x, y)| place(w, h, x - left, y - top)).collect()
        }
        None => {
            let (w, h) = (count.min(3), (count / 3 + 1).min(3));
            (0..count).map(|i| place(w, h, i % w, i / w)).collect()
        }
    }
}

/// `searchForCraftingRecipe`: what goes into each crafter, and how many come out.
fn find_recipe(
    host: &dyn ClientHost,
    output: &ItemStack,
    inputs: &[(At, Option<ItemStack>, u32)],
) -> Option<(Vec<Option<ItemStack>>, u32)> {
    let there: Vec<&ItemStack> = inputs.iter().filter_map(|i| i.1.as_ref()).collect();
    if there.is_empty() {
        return None;
    }
    let kinds: HashSet<ItemKey> = there.iter().map(|s| s.item()).collect();
    host.recipes_of_type("minecraft:crafting").iter().find_map(|recipe| {
        let result = recipe.results.first().filter(|r| r.item() == output.item())?;
        // `shouldIgnoreInAutomation`
        if recipe.rule.is_some() || recipe.id.ends_with("_manual_only") {
            return None;
        }
        let pattern: Option<Vec<String>> = recipe.json.get("pattern").and_then(|p| p.as_array()).map(|rows| {
            rows.iter().filter_map(|r| r.as_str().map(str::to_owned)).collect()
        });
        let places = cells(pattern.as_deref(), recipe.ingredients.len());
        let mut grid = vec![None; 9];
        let mut used = HashSet::new();
        for (ingredient, place) in recipe.ingredients.iter().zip(places) {
            let item = there.iter().find(|s| ingredient.test(host, s))?;
            used.insert(item.item());
            *grid.get_mut(place)? = Some((*item).clone());
        }
        (used.len() >= kinds.len()).then(|| (grid, result.count()))
    })
}

fn is_open(host: &dyn ClientHost, st: &CreateState) -> bool {
    host.mod_screen() == Some("create") && st.gauges.client.ui.is_some()
}

/// `removed`
fn finish(st: &mut CreateState, player: u128) {
    let Some(ui) = st.gauges.client.ui.take() else { return };
    st.gauges.asks.push(match ui.kind {
        Kind::Settings(config) => Ask::Configure { at: ui.at, settings: config.settings() },
        Kind::Choose(choice) => Ask::SetItem { at: ui.at, item: choice.item, player },
    });
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let shown = host.mod_screen() == Some("create");
    let Some(player) = host.local_player().map(|p| p.uuid()) else { return };
    let (stage, swap, search) = {
        let Ok(mut st) = state().lock() else { return };
        let st = &mut *st;
        let Some(ui) = &mut st.gauges.client.ui else { return };
        ui.ticks += 1;
        let gauge = st.gauges.all.get(ui.at);
        let stage = std::mem::replace(&mut ui.stage, Stage::Open);
        let late = !shown && ui.ticks > 3;
        let (mut swap, mut search) = (None, None);
        match (&mut ui.kind, gauge) {
            (Kind::Choose(choice), _) => swap = choice.swap.take(),
            (Kind::Settings(config), Some(gauge)) => {
                if std::mem::take(&mut config.stale) || config.inputs.len() != gauge.inputs.len() {
                    let all = &st.gauges.all;
                    let item = |at: &At| all.get(*at).and_then(|g| g.filter.clone());
                    config.inputs = gauge.inputs.iter().map(|(at, c)| (*at, item(at), c.amount)).collect();
                    search = Some((config.item.clone(), config.inputs.clone()));
                }
            }
            _ => {}
        }
        let there = gauge.is_some();
        if !there {
            st.gauges.client.ui = None;
        } else if stage == Stage::Closing || stage == Stage::Open && late {
            finish(st, player);
        }
        (if there { stage } else { Stage::Closing }, swap, search)
    };
    if let Some((from, to)) = swap {
        host.swap_inventory_slots(from as u8, to as u8);
    }
    if let Some((item, inputs)) = search {
        let recipe = item.and_then(|item| find_recipe(&*host, &item, &inputs));
        if let Ok(mut st) = state().lock()
            && let Some(Ui { kind: Kind::Settings(config), .. }) = &mut st.gauges.client.ui
        {
            config.crafting &= recipe.is_some();
            config.recipe = recipe;
        }
    }
    match stage {
        Stage::Opening => {
            host.mod_screen_open("create");
        }
        Stage::Closing => host.mod_screen_close("create"),
        Stage::Open => {}
    }
}

pub fn screen_closing(host: &dyn ClientHost) {
    let Some(player) = host.local_player().map(|p| p.uuid()) else { return };
    if let Ok(mut st) = state().lock()
        && is_open(host, &st)
    {
        finish(&mut st, player);
    }
}

/// `CreateLang.translate`
pub fn words(host: &dyn ClientHost, key: &str, plain: &str) -> String {
    let key = format!("create.{key}");
    host.translate(&key).filter(|f| *f != key).unwrap_or_else(|| plain.to_owned())
}

/// An `IconButton`. `icon` is its column and row in the icon sheet.
fn button(draw: &mut dyn DrawContext, [x, y, ..]: [f32; 4], over: bool, pressed: bool, green: bool, icon: [f32; 2]) {
    let u = match (over, pressed) {
        (true, true) => 36.0,
        (true, false) => 18.0,
        _ if green => 72.0,
        _ => 0.0,
    };
    draw.sprite("create:gui/widgets", [u, 0.0, 18.0, 18.0], [x, y, 18.0, 18.0], None);
    let src = [icon[0] * 16.0, icon[1] * 16.0, 16.0, 16.0];
    draw.sprite("create:gui/icons", src, [x + 1.0, y + 1.0, 16.0, 16.0], None);
}

fn item_key(host: &dyn ClientHost, id: &str) -> Option<ItemKey> {
    Identifier::parse(id).ok().and_then(|id| host.item_key(&id))
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Ok(st) = state().lock() else { return };
    if !is_open(host, &st) {
        return;
    }
    let Some(ui) = &st.gauges.client.ui else { return };
    let draw = &mut *event.draw;
    let mouse = event.screen.mouse;
    let [w, h] = draw.size();
    draw.fill_gradient([0.0, 0.0, w, h], 0xC010_1010, 0xD010_1010);
    let lines = match &ui.kind {
        Kind::Settings(config) => {
            let Some(gauge) = st.gauges.all.get(ui.at) else { return };
            let blink = (ui.opened.elapsed().as_millis() / 300) % 2 == 0;
            render_settings(host, draw, mouse, config, (gauge.promised, !gauge.links.is_empty()), blink)
        }
        Kind::Choose(choice) => {
            let inventory = host.local_inventory().unwrap_or_default();
            match render_choice(host, draw, mouse, choice, &inventory) {
                Some(stack) => {
                    // The tooltip hook wants the state.
                    drop(st);
                    tooltip(host, &stack)
                }
                None => return,
            }
        }
    };
    if !lines.is_empty() {
        let _ = draw.gui_tooltip(&lines, mouse);
    }
}

fn render_choice(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    mouse: [f32; 2],
    choice: &Choice,
    inventory: &[Option<ItemStack>],
) -> Option<ItemStack> {
    let at @ [x, y] = corner(draw.size(), CHOOSE_SIZE);
    let hovered = choose_spot(at, mouse);
    draw.sprite(CHOOSE, [16.0, 160.0, 184.0, 88.0], [x - 5.0, y, 184.0, 88.0], None);
    draw.sprite(INVENTORY, [0.0, 0.0, 176.0, 108.0], [x + 5.0, y + 94.0, 176.0, 108.0], None);
    let label = host.translate("container.inventory").unwrap_or_else(|| "Inventory".to_owned());
    draw.text(&label, [x + 13.0, y + 100.0], 0xFF40_4040, false);
    let title = words(host, "gui.factory_panel.place_item_to_monitor", "Place Item to Monitor");
    centred(draw, &title, x + 87.0, y + 4.0, INK);
    if let Some(gauge) = item_key(host, ID) {
        draw.item(gauge, [x + 180.0, y + 48.0], 48.0);
    }
    let pressed = host.is_key_down("key.mouse.left");
    let over = hovered == Some(Spot::Confirm);
    button(draw, choose_part(at, Spot::Confirm), over, pressed, false, [0.0, 1.0]);
    for (i, stack) in inventory.iter().take(36).enumerate() {
        if let Some(stack) = stack.as_ref().filter(|_| choice.carried != Some(i)) {
            let [sx, sy, ..] = choose_part(at, Spot::Player(i));
            draw.item_stack(stack, [sx, sy], 16.0);
            draw.gui_draw_item_decorations_with(stack, [sx, sy], None);
        }
    }
    if let Some(stack) = &choice.item {
        let [sx, sy, ..] = choose_part(at, Spot::Ghost);
        draw.item_stack(stack, [sx, sy], 16.0);
    }
    if let Some(slot @ (Spot::Ghost | Spot::Player(_))) = hovered {
        draw.fill(choose_part(at, slot), alpha(0xFF_FFFF, 0.5));
    }
    if let Some(stack) = choice.carried.and_then(|i| inventory.get(i)?.as_ref()) {
        let at = mouse.map(|v| v - 8.0);
        draw.item_stack(stack, at, 16.0);
        draw.gui_draw_item_decorations_with(stack, at, None);
        return None;
    }
    match hovered? {
        Spot::Ghost => choice.item.clone(),
        Spot::Player(i) => inventory.get(i)?.clone(),
        _ => None,
    }
}

fn render_settings(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    mouse: [f32; 2],
    config: &Config,
    (promised, linked): (u32, bool),
    blink: bool,
) -> Vec<Text> {
    let restocker = config.restocker;
    let at @ [x, y] = corner(draw.size(), size(restocker));
    let place = |spot| part(at, restocker, spot);
    let hovered = config.spot(at, mouse);
    let mut image = |src: [f32; 4], y: f32| draw.sprite(SHEET, src, [x, y, src[2], src[3]], None);
    if restocker {
        image(RECIPE, y - 16.0);
        image(RESTOCK, y);
        image(BOTTOM, y + RESTOCK[3]);
    } else {
        image(RECIPE, y);
        image(BOTTOM, y + RECIPE[3]);
    }

    // The items, with their amounts.
    let mut item = |stack: &ItemStack, spot: Spot, count: Option<u32>| {
        let [x, y, ..] = place(spot);
        draw.item_stack(stack, [x, y], 16.0);
        if let Some(count) = count {
            draw.gui_draw_item_decorations_with(stack, [x, y], Some(&count.to_string()));
        }
    };
    let cells = config.recipe.as_ref().filter(|_| config.crafting).map(|r| &r.0);
    if restocker {
        config.item.iter().for_each(|i| item(i, Spot::Input(0), None));
    } else {
        for (i, stack) in cells.into_iter().flatten().enumerate() {
            stack.iter().for_each(|s| item(s, Spot::Input(i), None));
        }
        for (i, (_, stack, count)) in config.inputs.iter().enumerate().filter(|_| cells.is_none()) {
            stack.iter().for_each(|s| item(s, Spot::Input(i), Some(*count)));
        }
        config.item.iter().for_each(|i| item(i, Spot::Output, Some(config.output)));
    }

    let (key, plain) = match restocker {
        true => ("title_as_restocker", "Restocker Settings"),
        false => ("title_as_recipe", "Recipe Settings"),
    };
    let say = |key: &str, plain: &str| words(host, &format!("gui.factory_panel.{key}"), plain);
    centred(draw, &say(key, plain), x + 97.0, y + if restocker { -12.0 } else { 4.0 }, INK);

    // The gauge itself, with its item.
    let down = if restocker { 0.0 } else { 60.0 };
    if let Some(gauge) = item_key(host, ID) {
        draw.item(gauge, [x + 195.0, y + 55.0 + down], 64.0);
    }
    if let Some(stack) = &config.item {
        draw.item_stack(stack, [x + 214.0, y + 68.0 + down], 26.0);
    }

    let [ax, ay, aw, _] = place(Spot::Address);
    config.address.draw(draw, [ax, ay], aw, 0xFF55_5555, config.focused, blink);
    let pressed = host.is_key_down("key.mouse.left");
    for (spot, icon) in [
        (Spot::Craft, [2.0, 0.0]),
        (Spot::Connect, [0.0, 0.0]),
        (Spot::Move, [4.0, 12.0]),
        (Spot::Reset, [1.0, 0.0]),
        (Spot::Confirm, [0.0, 1.0]),
    ] {
        if config.spots().contains(&spot) {
            let green = spot == Spot::Craft && config.crafting;
            button(draw, place(spot), hovered == Some(spot), pressed, green, icon);
        }
    }
    if linked && let Some(link) = item_key(host, crate::redstone::LINK) {
        let [lx, ly, ..] = place(Spot::Links);
        draw.sprite("create:gui/frogport_and_mailbox", [26.0, 55.0, 18.0, 18.0], [lx - 1.0, ly - 1.0, 18.0, 18.0], None);
        draw.item(link, [lx, ly], 16.0);
    }
    let [ex, ey, ..] = place(Spot::Expiry);
    let after = match config.expiry {
        -1 => " /".to_owned(),
        0 => "30s".to_owned(),
        minutes => format!("{minutes}m"),
    };
    draw.text(&after, [ex + 3.0, ey + 4.0], 0xFFEE_EEEE, true);
    let [px, py, ..] = place(Spot::Promises);
    if let Some(package) = crate::make_stack(host, "create:cardboard_package_12x12", 1) {
        draw.item_stack(&package, [px, py], 16.0);
        draw.gui_draw_item_decorations_with(&package, [px, py], Some(&promised.to_string()));
    }

    config.address.draw_over(host, draw, address_spot(at, restocker), mouse);

    let blue = |text: String| line(text, "#5391E1", false);
    let head = |key: &str, plain: &str| blue(say(key, plain));
    let gray = |key: &str, plain: &str| line(say(key, plain), "gray", false);
    let hint = |key: &str, plain: &str| line(say(key, plain), "dark_gray", true);
    let white = |key: &str, plain: &str| vec![line(say(key, plain), "white", false)];
    let named = |key: &str, plain: &str, stack: &ItemStack, count: Option<u32>| {
        let count = count.map(|c| format!(" x{c}")).unwrap_or_default();
        blue(say(key, plain).replace("%1$s", &format!("{}{count}", host.hover_name(stack))))
    };
    let edit = || line(words(host, "gui.schedule.lmb_edit", "Left-Click to Edit"), "dark_gray", true);
    match hovered {
        None => {
            let [ix, iy, ..] = place(Spot::Input(0));
            if restocker || !config.inputs.is_empty() || !inside(mouse, [ix, iy, 60.0, 60.0]) {
                return Vec::new();
            }
            vec![
                head("unconfigured_input", "Recipe ingredients"),
                gray("unconfigured_input_tip", "Ingredients can be added by"),
                gray("unconfigured_input_tip_1", "connecting other factory gauges"),
            ]
        }
        Some(Spot::Input(_)) if restocker => match &config.item {
            Some(stack) => vec![
                named("sending_item", "Sending %1$s", stack, None),
                gray("sending_item_tip", "whenever local stock level"),
                gray("sending_item_tip_1", "is below the target amount"),
            ],
            None => Vec::new(),
        },
        Some(Spot::Input(_)) if cells.is_some() => vec![
            head("crafting_input", "Packaged Ingredients"),
            gray("crafting_input_tip", "Unpackage into connected"),
            gray("crafting_input_tip_1", "mechanical crafters (3x3)"),
        ],
        Some(Spot::Input(i)) => {
            let disconnect = hint("left_click_disconnect", "Left-Click to disconnect");
            match config.inputs.get(i) {
                Some((_, Some(stack), count)) => vec![
                    named("sending_item", "Sending %1$s", stack, Some(*count)),
                    hint("scroll_to_change_amount", "Scroll to change amount"),
                    disconnect,
                ],
                _ => vec![head("empty_panel", "Empty panel"), disconnect],
            }
        }
        Some(Spot::Output) => {
            let Some(stack) = &config.item else { return Vec::new() };
            let mut lines = vec![
                named("expected_output", "Expecting %1$s", stack, Some(config.output)),
                gray("expected_output_tip", "The amount of output returning"),
                gray("expected_output_tip_1", "after each successful request"),
            ];
            if !config.crafting {
                lines.push(hint("expected_output_tip_2", "Scroll to change"));
            }
            lines
        }
        Some(Spot::Address) if config.focused => Vec::new(),
        Some(Spot::Address) if !config.address.text.trim().is_empty() => vec![
            match restocker {
                true => head("restocker_address_given", "Sending to"),
                false => head("recipe_address_given", "Sending inputs to"),
            },
            line(format!("'{}'", config.address.text), "gray", false),
        ],
        Some(Spot::Address) if restocker => vec![
            head("restocker_address", "Send items to..."),
            gray("restocker_address_tip", "Enter the address that will"),
            gray("restocker_address_tip_1", "cause packages to arrive here."),
            edit(),
        ],
        Some(Spot::Address) => vec![
            head("recipe_address", "Send inputs to..."),
            gray("recipe_address_tip", "Enter the address where"),
            gray("recipe_address_tip_1", "this recipe is crafted."),
            edit(),
        ],
        Some(Spot::Links) if linked => vec![
            head("has_link_connections", "Gauge has connected links"),
            hint("left_click_disconnect", "Left-Click to disconnect"),
        ],
        Some(Spot::Promises) if promised == 0 => {
            let (tip, more) = match restocker {
                true => (
                    gray("restocker_promises_tip", "When items are sent, a promise"),
                    gray("restocker_promises_tip_1", "is held until they arrive."),
                ),
                false => (
                    gray("recipe_promises_tip", "When inputs are sent, a promise"),
                    gray("recipe_promises_tip_1", "is held until outputs arrive."),
                ),
            };
            let last = gray("promise_prevents_oversending", "This prevents over-sending.");
            vec![head("no_open_promises", "No open promises"), tip, more, last]
        }
        Some(Spot::Promises) => {
            let name = config.item.as_ref().map(|i| host.hover_name(i).to_string()).unwrap_or_default();
            vec![
                head("promised_items", "Promised items"),
                line(format!("{name} x{promised}"), "white", false),
                hint("left_click_reset", "Left-Click to reset"),
            ]
        }
        Some(Spot::Expiry) => {
            let title = match config.expiry {
                -1 => head("promises_do_not_expire", "Promises do not expire"),
                _ => head("promises_expire_title", "Promises expire after"),
            };
            let scroll = |key: &str, plain: &str| line(words(host, key, plain), "dark_gray", true);
            vec![
                title,
                scroll("gui.scrollInput.scrollToModify", "Scroll to Modify"),
                scroll("gui.scrollInput.shiftScrollsFaster", "Shift to Scroll Faster"),
            ]
        }
        Some(Spot::Craft) => white("activate_crafting", "Use Mechanical Crafting"),
        Some(Spot::Connect) => white("connect_input", "Add new connection"),
        Some(Spot::Move) => white("relocate", "Move this gauge"),
        Some(Spot::Reset) => white("reset", "Reset all settings"),
        Some(Spot::Confirm) => white("save_and_close", "Save and close"),
        _ => Vec::new(),
    }
}

fn choose_spot(at: [f32; 2], mouse: [f32; 2]) -> Option<Spot> {
    [Spot::Ghost, Spot::Confirm]
        .into_iter()
        .chain((0..36).map(Spot::Player))
        .find(|s| inside(mouse, choose_part(at, *s)))
}

/// True when the click was on one of these screens.
pub fn screen_pressed(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32, modifiers: u32) -> bool {
    let window = [screen.rect[2], screen.rect[3]];
    let inventory = host.local_inventory().unwrap_or_default();
    let clicked = {
        let Ok(mut st) = state().lock() else { return false };
        if !is_open(host, &st) {
            return false;
        }
        let crate::gauge_hooks::Gauging { client, asks, all, .. } = &mut st.gauges;
        let Some(ui) = &mut client.ui else { return false };
        match &mut ui.kind {
            Kind::Choose(choice) => {
                let over = choose_spot(corner(window, CHOOSE_SIZE), screen.mouse);
                let one = |slot: usize| {
                    let mut stack = inventory.get(slot)?.clone()?;
                    stack.set_count(1).ok()?;
                    Some(stack)
                };
                match over {
                    Some(Spot::Ghost) => choice.item = choice.carried.and_then(one),
                    // `quickMoveStack`
                    Some(Spot::Player(i)) if modifiers & SHIFT != 0 => choice.item = one(i),
                    Some(Spot::Player(i)) => match choice.carried.take() {
                        Some(from) => choice.swap = Some((from, i)).filter(|_| from != i),
                        None => choice.carried = inventory.get(i).and_then(|s| s.as_ref()).map(|_| i),
                    },
                    Some(Spot::Confirm) => ui.stage = Stage::Closing,
                    _ => {}
                }
                over == Some(Spot::Confirm)
            }
            Kind::Settings(config) => {
                let over = config.spot(corner(window, size(config.restocker)), screen.mouse);
                let place = address_spot(corner(window, size(config.restocker)), config.restocker);
                if config.focused && config.address.click(host, place, screen.mouse) {
                    return true;
                }
                config.focused = over == Some(Spot::Address);
                config.address.follow(config.focused);
                let mut send = |change: &dyn Fn(&mut Settings)| {
                    let mut settings = config.settings();
                    change(&mut settings);
                    asks.push(Ask::Configure { at: ui.at, settings });
                };
                match over {
                    Some(Spot::Address) if button == 1 => {
                        config.address.clear();
                        false
                    }
                    Some(Spot::Input(i)) if !config.crafting && !config.restocker => {
                        let from = config.inputs[i].0;
                        send(&|s| s.remove = Some(from));
                        true
                    }
                    Some(Spot::Promises) => {
                        send(&|s| s.clear_promises = true);
                        true
                    }
                    Some(Spot::Links) if all.get(ui.at).is_some_and(|g| !g.links.is_empty()) => {
                        send(&|s| s.redstone_reset = true);
                        true
                    }
                    Some(Spot::Craft) => {
                        config.crafting = !config.crafting;
                        if let Some((_, count)) = config.recipe.as_ref().filter(|_| config.crafting) {
                            config.output = *count;
                        }
                        true
                    }
                    Some(spot @ (Spot::Connect | Spot::Move | Spot::Reset | Spot::Confirm)) => {
                        config.reset = spot == Spot::Reset;
                        ui.stage = Stage::Closing;
                        let from = ui.at;
                        if matches!(spot, Spot::Connect | Spot::Move) {
                            start_connecting(client, from, spot == Spot::Move);
                        }
                        true
                    }
                    _ => false,
                }
            }
        }
    };
    if clicked {
        play(host, "minecraft:ui.button.click", 0.25, 1.0);
    }
    true
}

pub fn screen_scrolled(host: &dyn ClientHost, screen: &ScreenView<'_>, up: bool, shift: bool) -> bool {
    let window = [screen.rect[2], screen.rect[3]];
    let sound = {
        let Ok(mut st) = state().lock() else { return false };
        if !is_open(host, &st) {
            return false;
        }
        let Some(Ui { kind: Kind::Settings(config), .. }) = &mut st.gauges.client.ui else { return true };
        let at = corner(window, size(config.restocker));
        if config.address.scroll(host, address_spot(at, config.restocker), screen.mouse, up) {
            return true;
        }
        let change = |count: u32, stack: &ItemStack| {
            let step = if shift { 10 } else { 1 };
            let count = if up { count + step } else { count.saturating_sub(step) };
            count.clamp(1, host.max_stack_size(stack.item()).unwrap_or(64))
        };
        match config.spot(at, screen.mouse) {
            Some(Spot::Expiry) => {
                let was = config.expiry;
                // `ScrollInput.shiftStep`
                let step = if shift { 5 } else { 1 };
                let new = was + if up { step } else { -step };
                // Whole steps only, as `state -= state % shiftStep`.
                config.expiry = (if shift { new - new % step } else { new }).clamp(-1, 31);
                (config.expiry != was).then_some(1.5 + 0.1 * (config.expiry + 1) as f32 / 32.0)
            }
            Some(Spot::Input(i)) if !config.crafting && !config.restocker => {
                if let (_, Some(stack), count) = &mut config.inputs[i] {
                    *count = change(*count, stack);
                }
                None
            }
            Some(Spot::Output) if !config.crafting => {
                if let Some(stack) = &config.item {
                    config.output = change(config.output, stack);
                }
                None
            }
            _ => None,
        }
    };
    if let Some(pitch) = sound {
        play(host, "create:scroll_value", 0.25, pitch);
    }
    true
}

fn with_ui<R>(host: &dyn ClientHost, act: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let mut st = state().lock().ok()?;
    if !is_open(host, &st) {
        return None;
    }
    st.gauges.client.ui.as_mut().map(act)
}

pub fn screen_key(host: &dyn ClientHost, key: &str) -> bool {
    with_ui(host, |ui| {
        let typing = match &mut ui.kind {
            Kind::Settings(config) if config.focused => Some(config),
            _ => None,
        };
        let mut typing = typing;
        if typing.as_mut().is_some_and(|c| c.address.steer(key)) {
            return true;
        }
        match (key, typing) {
            ("key.keyboard.escape", _) => return false,
            ("key.keyboard.enter" | "key.keyboard.keypad.enter", Some(config)) => {
                config.focused = false;
                config.address.follow(false);
            }
            (_, Some(config)) => {
                config.address.key(key);
            }
            ("key.keyboard.e", None) => ui.stage = Stage::Closing,
            _ => {}
        }
        true
    })
    .unwrap_or(false)
}

pub fn screen_char(host: &dyn ClientHost, c: char) -> bool {
    with_ui(host, |ui| {
        if let Kind::Settings(config) = &mut ui.kind
            && config.focused
        {
            config.address.type_char(c);
        }
    })
    .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::kinetics::Pos;

    #[test]
    fn recipes_lie_in_the_crafters_as_in_create() {
        let rows = |rows: &[&str]| rows.iter().map(|r| r.to_string()).collect::<Vec<_>>();
        // One row lies in the middle, one column too, and a small square at the top left.
        assert_eq!(cells(Some(&rows(&["###"])), 3), [3, 4, 5]);
        assert_eq!(cells(Some(&rows(&["#", "#"])), 2), [1, 4]);
        assert_eq!(cells(Some(&rows(&["##", "##"])), 4), [0, 1, 3, 4]);
        assert_eq!(cells(Some(&rows(&["# #", " # "])), 3), [0, 2, 4]);
        // Its empty edges are left out.
        assert_eq!(cells(Some(&rows(&["   ", "## ", "## "])), 4), [0, 1, 3, 4]);
        assert_eq!(cells(Some(&rows(&["  #", "  #"])), 2), [1, 4]);
        assert_eq!(cells(None, 1), [4]);
        assert_eq!(cells(None, 2), [3, 4]);
        assert_eq!(cells(None, 4), [0, 1, 2, 3]);
    }

    #[test]
    fn the_settings_find_their_parts() {
        let config = |restocker| Config {
            restocker,
            stale: false,
            inputs: vec![(At { pos: Pos::default(), slot: crate::gauges::Slot::TopLeft }, None, 1); 4],
            item: None,
            output: 1,
            address: AddressBox::default(),
            focused: false,
            expiry: -1,
            crafting: false,
            recipe: None,
            reset: false,
        };
        let recipe = config(false);
        assert_eq!(recipe.spot([0.0; 2], [70.0, 50.0]), Some(Spot::Input(3)));
        assert_eq!(recipe.spot([0.0; 2], [40.0, 50.0]), Some(Spot::Connect));
        assert_eq!(recipe.spot([0.0; 2], [40.0, 30.0]), None);
        assert_eq!(recipe.spot([0.0; 2], [170.0, 140.0]), Some(Spot::Confirm));
        assert_eq!(config(true).spot([0.0; 2], [90.0, 14.0]), Some(Spot::Input(0)));
        assert_eq!(config(true).spot([0.0; 2], [40.0, 50.0]), None);
    }
}
