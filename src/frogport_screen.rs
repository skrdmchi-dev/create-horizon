//! `PackagePortScreen` from Create 6.0.10: what a Frogport holds, and what it catches.
use std::time::Instant;

use mod_api::{ClientHost, ScreenRenderPostEvent, ScreenView, Text};

use crate::engine::kinetics::Pos;
use crate::frogport_hooks::{Ask, Frogport, ID, Place};
use crate::frogports::SLOTS;
use crate::stock_screen::{Field, SHIFT, alpha, inside, line, play, tooltip};
use crate::{CreateState, state};

const SHEET: &str = "create:gui/frogport_and_mailbox";
const INVENTORY: &str = "create:gui/player_inventory";
const SIZE: [f32; 2] = [220.0, 82.0];
const INVENTORY_HEIGHT: f32 = 108.0;
/// The row of `I_SEND_ONLY` in the icon sheet.
const ICON_ROW: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Opening,
    Open,
    Closing,
}

pub struct Ui {
    pub pos: Pos,
    stage: Stage,
    opened: Instant,
    ticks: u32,
    address: Field,
    focused: bool,
    accepts: bool,
    /// The slot whose item the mouse carries.
    carried: Option<Place>,
    /// Inventory slots to swap at the next tick.
    swap: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Slot(Place),
    Address,
    Accept,
    SendOnly,
    Confirm,
}

fn corner([w, h]: [f32; 2]) -> [f32; 2] {
    [((w - SIZE[0]) / 2.0).trunc(), ((h - SIZE[1] - INVENTORY_HEIGHT) / 2.0).trunc()]
}

fn slot_at([x, y]: [f32; 2], place: Place) -> [f32; 2] {
    match place {
        Place::Port(i) => [x + 27.0 + 18.0 * (i % 9) as f32, y + 9.0 + 18.0 * (i / 9) as f32],
        Place::Player(i) => {
            let down = if i < 9 { 58.0 } else { 18.0 * (i / 9 - 1) as f32 };
            [x + 38.0 + 18.0 * (i % 9) as f32, y + 108.0 + down]
        }
    }
}

fn button_at([x, y]: [f32; 2], spot: Spot) -> [f32; 2] {
    let left = match spot {
        Spot::Accept => 37.0,
        Spot::SendOnly => 55.0,
        _ => SIZE[0] - 33.0,
    };
    [x + left, y + SIZE[1] - 24.0]
}

fn slots() -> impl Iterator<Item = Place> {
    (0..SLOTS).map(Place::Port).chain((0..36).map(Place::Player))
}

/// What the mouse is over. `name` is how wide the address is, and `targets` whether there are buttons for it.
fn spot(at: [f32; 2], mouse: [f32; 2], name: f32, targets: bool) -> Option<Spot> {
    let over = |[x, y]: [f32; 2], w, h| inside(mouse, [x, y, w, h]);
    if over([name_at(at, name), at[1] - 11.0], SIZE[0] - 20.0, 10.0) {
        return Some(Spot::Address);
    }
    let buttons = [Spot::Accept, Spot::SendOnly, Spot::Confirm].into_iter().skip(if targets { 0 } else { 2 });
    slots()
        .map(|p| (Spot::Slot(p), slot_at(at, p), 16.0))
        .chain(buttons.map(|b| (b, button_at(at, b), 18.0)))
        .find(|(_, p, size)| over(*p, *size, *size))
        .map(|(spot, ..)| spot)
}

/// `nameBoxX`
fn name_at([x, _]: [f32; 2], width: f32) -> f32 {
    (x + SIZE[0] / 2.0 - ((width.min(SIZE[0] - 20.0) + 10.0) / 2.0).trunc()).trunc()
}

impl Ui {
    pub fn new(pos: Pos, port: &Frogport) -> Self {
        Self {
            pos,
            stage: Stage::Opening,
            opened: Instant::now(),
            ticks: 0,
            address: Field::new(port.filter.clone(), 25),
            focused: false,
            accepts: port.accepts,
            carried: None,
            swap: None,
        }
    }
}

fn is_open(host: &dyn ClientHost, st: &CreateState) -> bool {
    host.mod_screen() == Some("create") && st.frog.ui.is_some()
}

/// `removed`
fn finish(st: &mut CreateState) {
    if let Some(ui) = st.frog.ui.take() {
        st.frog.asks.push(Ask::Configure { port: ui.pos, filter: ui.address.text, accepts: ui.accepts });
    }
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let shown = host.mod_screen() == Some("create");
    let (stage, swap) = {
        let Ok(mut st) = state().lock() else { return };
        let st = &mut *st;
        let Some(ui) = &mut st.frog.ui else { return };
        ui.ticks += 1;
        let there = st.storage.frogports.0.contains_key(&ui.pos);
        let (late, swap) = (!shown && ui.ticks > 3, ui.swap.take());
        let stage = std::mem::replace(&mut ui.stage, Stage::Open);
        if !there {
            st.frog.ui = None;
        } else if stage == Stage::Closing || stage == Stage::Open && late {
            finish(st);
        }
        (if there { stage } else { Stage::Closing }, swap)
    };
    if let Some((from, to)) = swap {
        host.swap_inventory_slots(from as u8, to as u8);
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
    if let Ok(mut st) = state().lock()
        && is_open(host, &st)
    {
        finish(&mut st);
    }
}

fn words(host: &dyn ClientHost, key: &str, plain: &str) -> String {
    let key = format!("create.gui.package_port.{key}");
    host.translate(&key).filter(|f| *f != key).unwrap_or_else(|| plain.to_owned())
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Ok(st) = state().lock() else { return };
    if !is_open(host, &st) {
        return;
    }
    let Some(ui) = &st.frog.ui else { return };
    let Some(port) = st.storage.frogports.0.get(&ui.pos) else { return };
    let draw = &mut *event.draw;
    let mouse = event.screen.mouse;
    let [w, h] = draw.size();
    let at @ [x, y] = corner([w, h]);
    let targets = port.target.is_some();
    let typed = draw.text_width(&ui.address.text);
    let hovered = spot(at, mouse, typed, targets);
    draw.fill_gradient([0.0, 0.0, w, h], 0xC010_1010, 0xD010_1010);
    draw.sprite(SHEET, [0.0, 0.0, 214.0, 17.0], [x, y - 17.0, 214.0, 17.0], None);
    draw.sprite(SHEET, [0.0, 47.0, SIZE[0], SIZE[1]], [x, y, SIZE[0], SIZE[1]], None);
    let blink = (ui.opened.elapsed().as_millis() / 300) % 2 == 0;
    let item = |id: &str| mod_api::Identifier::parse(id).ok().and_then(|id| host.item_key(&id));
    let mut name = ui.address.text.clone();
    if !ui.focused {
        if name.is_empty() {
            name = host.translate("block.create.package_frogport").unwrap_or_else(|| "Package Frogport".to_owned());
            let left = name_at(at, draw.text_width(&name));
            draw.text(&name, [left, y - 11.0], 0xFF3D_3C48, false);
        }
        let width = draw.text_width(&name);
        let left = name_at(at, width) + width + 5.0;
        draw.sprite(SHEET, [230.0, 3.0, 13.0, 13.0], [left, y - 14.0, 13.0, 13.0], None);
    }
    ui.address.draw(draw, [name_at(at, typed), y - 11.0], SIZE[0] - 20.0, 0xFF3D_3C48, ui.focused, blink);
    if let Some(frog) = item(ID) {
        draw.item(frog, [x + SIZE[0] + 6.0, y + SIZE[1] - 56.0], 64.0);
    }
    draw.sprite(INVENTORY, [0.0, 0.0, 176.0, 108.0], [x + 30.0, y + 90.0, 176.0, 108.0], None);
    let label = host.translate("container.inventory").unwrap_or_else(|| "Inventory".to_owned());
    draw.text(&label, [x + 38.0, y + 96.0], 0xFF40_4040, false);
    if targets {
        draw.sprite(SHEET, [26.0, 55.0, 18.0, 18.0], [x + 13.0, y + 58.0, 18.0, 18.0], None);
        if let Some(conveyor) = item(crate::conveyor_hooks::ID) {
            draw.item(conveyor, [x + 14.0, y + 59.0], 16.0);
        }
    }

    let pressed = host.is_key_down("key.mouse.left");
    for (button, green, icon) in [
        (Spot::Accept, ui.accepts, [1.0, ICON_ROW]),
        (Spot::SendOnly, !ui.accepts, [0.0, ICON_ROW]),
        (Spot::Confirm, false, [0.0, 1.0]),
    ] {
        if !targets && button != Spot::Confirm {
            continue;
        }
        let u = match (hovered == Some(button), pressed) {
            (true, true) => 36.0,
            (true, false) => 18.0,
            _ if green => 72.0,
            _ => 0.0,
        };
        let [bx, by] = button_at(at, button);
        draw.sprite("create:gui/widgets", [u, 0.0, 18.0, 18.0], [bx, by, 18.0, 18.0], None);
        let src = [icon[0] * 16.0, icon[1] * 16.0, 16.0, 16.0];
        draw.sprite("create:gui/icons", src, [bx + 1.0, by + 1.0, 16.0, 16.0], None);
    }

    let inventory = host.local_inventory().unwrap_or_default();
    let stack = |place: Place| match place {
        Place::Port(i) => port.slots[i].as_ref().map(|s| &s.payload),
        Place::Player(i) => inventory.get(i)?.as_ref(),
    };
    for place in slots().filter(|p| ui.carried != Some(*p)) {
        if let Some(stack) = stack(place) {
            let at = slot_at(at, place);
            draw.item_stack(stack, at, 16.0);
            draw.gui_draw_item_decorations_with(stack, at, None);
        }
    }
    if let Some(Spot::Slot(place)) = hovered {
        let [sx, sy] = slot_at(at, place);
        draw.fill([sx, sy, 16.0, 16.0], alpha(0xFF_FFFF, 0.5));
    }
    if let Some(stack) = ui.carried.and_then(stack) {
        let at = mouse.map(|v| v - 8.0);
        draw.item_stack(stack, at, 16.0);
        draw.gui_draw_item_decorations_with(stack, at, None);
        return;
    }
    let lines = match hovered {
        Some(Spot::Slot(place)) => {
            let Some(stack) = stack(place).cloned() else { return };
            // The tooltip hook wants the state.
            drop(st);
            tooltip(host, &stack)
        }
        Some(Spot::Address) if targets => vec![
            line(words(host, "catch_packages", "Catch packages addressed to..."), "#5391E1", false),
            line(words(host, "catch_packages_empty", "Leave empty to match non-addressed"), "gray", false),
            line(words(host, "catch_packages_wildcard", "Use * as a text wildcard"), "gray", false),
        ],
        Some(Spot::Accept) => vec![line(words(host, "send_and_receive", "Send and receive packages"), "white", false)],
        Some(Spot::SendOnly) => vec![line(words(host, "send_only", "Only send packages"), "white", false)],
        _ => return,
    };
    let _ = draw.gui_tooltip(&lines, mouse);
}

/// True when the click was on this screen.
pub fn screen_pressed(host: &dyn ClientHost, screen: &ScreenView<'_>, _button: i32, modifiers: u32) -> bool {
    let Some(player) = host.local_player().map(|p| p.uuid()) else { return false };
    let inventory = host.local_inventory().unwrap_or_default();
    let clicked = {
        let Ok(mut st) = state().lock() else { return false };
        if !is_open(host, &st) {
            return false;
        }
        let st = &mut *st;
        let Some(ui) = &mut st.frog.ui else { return false };
        let port = st.storage.frogports.0.get(&ui.pos);
        let targets = port.is_some_and(|p| p.target.is_some());
        let typed = host.text_width(&Text::literal(ui.address.text.clone())).unwrap_or(0) as f32;
        let over = spot(corner([screen.rect[2], screen.rect[3]]), screen.mouse, typed, targets);
        ui.focused = over == Some(Spot::Address);
        match over {
            Some(Spot::Slot(from)) if modifiers & SHIFT != 0 && ui.carried.is_none() => {
                st.frog.asks.push(Ask::Quick { port: ui.pos, from, player });
                false
            }
            Some(Spot::Slot(to)) => {
                match (ui.carried, to) {
                    (Some(Place::Player(from)), Place::Player(to)) => {
                        ui.swap = Some((from, to)).filter(|_| from != to);
                        ui.carried = None;
                    }
                    (Some(from), to) => {
                        if from != to {
                            st.frog.asks.push(Ask::Swap { port: ui.pos, from, to, player });
                        }
                        ui.carried = None;
                    }
                    (None, place) => {
                        let full = match place {
                            Place::Port(i) => port.is_some_and(|p| p.slots[i].is_some()),
                            Place::Player(i) => inventory.get(i).is_some_and(Option::is_some),
                        };
                        ui.carried = full.then_some(place);
                    }
                }
                false
            }
            Some(Spot::Accept | Spot::SendOnly) => {
                ui.accepts = over == Some(Spot::Accept);
                true
            }
            Some(Spot::Confirm) => {
                ui.stage = Stage::Closing;
                true
            }
            _ => false,
        }
    };
    if clicked {
        play(host, "minecraft:ui.button.click", 0.25, 1.0);
    }
    true
}

pub fn screen_key(host: &dyn ClientHost, key: &str) -> bool {
    let Ok(mut st) = state().lock() else { return false };
    if !is_open(host, &st) {
        return false;
    }
    let Some(ui) = &mut st.frog.ui else { return false };
    match key {
        "key.keyboard.escape" => return false,
        "key.keyboard.enter" | "key.keyboard.keypad.enter" => ui.focused = false,
        _ if ui.focused => {
            ui.address.key(key);
        }
        "key.keyboard.e" => ui.stage = Stage::Closing,
        _ => {}
    }
    true
}

pub fn screen_char(host: &dyn ClientHost, c: char) -> bool {
    let Ok(mut st) = state().lock() else { return false };
    if !is_open(host, &st) {
        return false;
    }
    let Some(ui) = &mut st.frog.ui else { return false };
    if ui.focused {
        ui.address.type_char(c);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_finds_its_parts() {
        let at = [100.0, 50.0];
        let find = |x, y| spot(at, [x, y], 40.0, true);
        assert_eq!(find(128.0, 60.0), Some(Spot::Slot(Place::Port(0))));
        assert_eq!(find(272.0, 78.0), Some(Spot::Slot(Place::Port(17))));
        assert_eq!(find(139.0, 159.0), Some(Spot::Slot(Place::Player(9))));
        assert_eq!(find(139.0, 217.0), Some(Spot::Slot(Place::Player(0))));
        assert_eq!(find(210.0, 42.0), Some(Spot::Address));
        assert_eq!(find(140.0, 112.0), Some(Spot::Accept));
        assert_eq!(find(158.0, 112.0), Some(Spot::SendOnly));
        assert_eq!(find(290.0, 112.0), Some(Spot::Confirm));
        assert_eq!(spot(at, [140.0, 112.0], 40.0, false), None);
    }
}
