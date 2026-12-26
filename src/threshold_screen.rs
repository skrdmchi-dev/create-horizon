//! `ThresholdSwitchScreen`
use mod_api::*;

use crate::gearshifts::{Stage, inside, line, prop};
use crate::observers::{Edit, Holds, Kind, THRESHOLD, Threshold, aimed_slot, clamp, looks};
use crate::redstone::redstone;
use crate::tunnels::add;
use crate::{CreateState, resolve_item_id, state};

type Pos = [i32; 3];

const SHEET: &str = "create:gui/threshold_switch";
const SIZE: [f32; 2] = [182.0, 103.0];
const TORCH: &str = "minecraft:redstone_torch";

pub struct Ui {
    pos: Pos,
    on: Input,
    off: Input,
    stacks: bool,
    /// `lastModification`
    modified: i32,
    ticks: u32,
    sounded: bool,
    stage: Stage,
}

/// A `ScrollInput`; `max` is out of its range.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Input {
    value: i32,
    min: i32,
    max: i32,
}

impl Input {
    fn set(&mut self, value: i32) {
        self.value = value.min(self.max - 1).max(self.min);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    On,
    Off,
    Measure,
    Confirm,
    Flip,
    Target,
    /// The upper or the lower torch.
    Torch(bool),
}

/// `getValueStep`
fn step_of(t: &Threshold, stacks: bool) -> i32 {
    match t.holds {
        Holds::Fluid => 1000,
        _ if stacks => 64,
        _ => 1,
    }
}

impl Ui {
    /// What `init` sets up.
    fn new(pos: Pos, t: &Threshold) -> Self {
        let step = step_of(t, t.stacks);
        let mut ui = Self {
            pos,
            on: Input { value: 0, min: t.min + step, max: t.max + 1 },
            off: Input { value: 0, min: t.min, max: t.max + 1 - step },
            stacks: t.stacks,
            modified: -1,
            ticks: 0,
            sounded: false,
            stage: Stage::Opening,
        };
        ui.off.set(t.off);
        ui.on.set(t.on);
        ui.on_changed(step, 0);
        ui.off_changed(step, 0);
        ui.update(t);
        ui
    }

    /// The upper number pushes the lower one along, and the other way round.
    fn on_changed(&mut self, step: i32, depth: u8) {
        self.modified = 0;
        let (on, off) = (self.on.value, self.off.value);
        if off / step == 0 && on / step == 0 || off / step < on / step || depth > 3 {
            return;
        }
        self.off.set((on - step) / step * step);
        self.off_changed(step, depth + 1);
    }

    fn off_changed(&mut self, step: i32, depth: u8) {
        self.modified = 0;
        let (on, off) = (self.on.value, self.off.value);
        if off / step == 0 && on / step == 0 || on / step > off / step || depth > 3 {
            return;
        }
        self.on.set((off + step) / step * step);
        self.on_changed(step, depth + 1);
    }

    /// `updateInputBoxes`
    fn update(&mut self, t: &Threshold) {
        let step = step_of(t, self.stacks);
        let (min, max) = (t.min + step, t.max);
        (self.on.min, self.on.max) = (min, max + 1);
        let rounded = clamp(self.on.value / step * step, min, max);
        if rounded != self.on.value {
            self.on.set(rounded);
            self.on_changed(step, 0);
        }
        let (min, max) = (t.min, t.max - step);
        (self.off.min, self.off.max) = (min, max + 1);
        let rounded = clamp(self.off.value / step * step, min, max);
        if rounded != self.off.value {
            self.off.set(rounded);
            self.off_changed(step, 0);
        }
    }

    /// `ScrollInput.mouseScrolled`. How far along the value is, if it changed.
    fn scroll(&mut self, t: &Threshold, spot: Spot, up: bool, shift: bool) -> Option<f32> {
        let step = step_of(t, self.stacks);
        let input = match spot {
            Spot::On => &mut self.on,
            Spot::Off => &mut self.off,
            Spot::Measure => {
                // Lists scroll the other way round.
                let new = !up;
                let changed = new != self.stacks;
                self.stacks = new;
                return changed.then_some(f32::from(u8::from(new)) / 2.0);
            }
            _ => return None,
        };
        let old = input.value;
        let by = if shift { 10 * step } else { step };
        let mut value = old + if up { by } else { -by };
        if shift {
            value -= value % 5;
        }
        input.set(value);
        let new = *input;
        if new.value == old {
            return None;
        }
        if spot == Spot::On { self.on_changed(step, 0) } else { self.off_changed(step, 0) }
        Some((new.value - new.min) as f32 / (new.max - new.min) as f32)
    }

    fn spot(&self, t: &Threshold, [x, y]: [f32; 2], mouse: [f32; 2]) -> Option<Spot> {
        let items = t.holds == Holds::Items;
        let wide = if items { 48.0 } else { 103.0 };
        let some = t.holds != Holds::Nothing;
        let [w, h] = SIZE;
        [
            (Spot::On, some, [48.0, 23.0, wide, 18.0]),
            (Spot::Off, some, [48.0, 47.0, wide, 18.0]),
            (Spot::Measure, items, [100.0, 23.0, 52.0, 42.0]),
            (Spot::Confirm, true, [w - 33.0, h - 24.0, 18.0, 18.0]),
            (Spot::Flip, true, [w - 62.0, h - 24.0, 18.0, 18.0]),
            (Spot::Target, true, [13.0, 80.0, 16.0, 16.0]),
            (Spot::Torch(true), true, [23.0, 24.0, 16.0, 16.0]),
            (Spot::Torch(false), true, [23.0, 50.0, 16.0, 16.0]),
        ]
        .into_iter()
        .find_map(|(spot, shown, [dx, dy, w, h])| (shown && inside(mouse, [x + dx, y + dy, w, h])).then_some(spot))
    }

    fn send(&self, host: &dyn ClientHost, invert: bool) {
        if let Some(player) = host.local_player() {
            let (player, pos, stacks) = (player.uuid(), self.pos, self.stacks);
            redstone().edits.push(Edit { player, pos, off: self.off.value, on: self.on.value, invert, stacks });
        }
    }
}

fn corner([w, h]: [f32; 2]) -> [f32; 2] {
    [((w - SIZE[0]) / 2.0).trunc() - 20.0, ((h - SIZE[1]) / 2.0).trunc()]
}

fn threshold(pos: Pos) -> Option<Threshold> {
    match &redstone().watchers.get(&pos)?.kind {
        Kind::Threshold(t) => Some(t.clone()),
        Kind::Smart(_) | Kind::Hatch => None,
    }
}

fn is_open(host: &dyn ClientHost, st: &CreateState) -> bool {
    host.mod_screen() == Some("create") && st.threshold_ui.is_some()
}

/// `ThresholdSwitchBlock.useItemOn` on the client. True when it opens the screen.
pub fn click_client(host: &dyn ClientHost) -> bool {
    let Some(CrosshairTarget::Block { pos, state: block, .. }) = crate::contraptions::crosshair(host) else { return false };
    let Some(text) = host.block_state_string(block).filter(|t| t.starts_with(THRESHOLD)) else { return false };
    if aimed_slot(host).is_some() || prop(&text, "level").is_none() {
        return false;
    }
    let held = |hand| host.local_held_stack(hand).and_then(|s| resolve_item_id(host, s.item()));
    let main = held(Hand::Main);
    let empty = |id: &Option<String>| id.as_deref().is_none_or(|id| id == "minecraft:air");
    let sneaks = host.local_player().and_then(|p| p.entity().is_shift_key_down(host)).unwrap_or(false);
    if sneaks && !(empty(&main) && empty(&held(Hand::Off))) || main.as_deref() == Some("create:wrench") {
        return false;
    }
    let pos = [pos.x, pos.y, pos.z];
    let Some(t) = threshold(pos) else { return false };
    let Ok(mut st) = state().lock() else { return false };
    st.threshold_ui = Some(Ui::new(pos, &t));
    true
}

/// `removed`
fn finish(host: &dyn ClientHost, st: &mut CreateState) {
    if let Some(ui) = st.threshold_ui.take()
        && let Some(t) = threshold(ui.pos)
    {
        ui.send(host, t.inverted);
    }
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let shown = host.mod_screen() == Some("create");
    let stage = {
        let Ok(mut st) = state().lock() else { return };
        let Some(ui) = st.threshold_ui.as_mut() else { return };
        ui.sounded = false;
        ui.ticks += 1;
        let mut stage = std::mem::replace(&mut ui.stage, Stage::Open);
        match threshold(ui.pos) {
            Some(t) => {
                if ui.modified >= 0 {
                    ui.modified += 1;
                }
                if ui.modified >= 20 {
                    ui.modified = -1;
                    ui.send(&*host, t.inverted);
                }
                ui.update(&t);
            }
            None => stage = Stage::Closing,
        }
        if stage == Stage::Closing || stage == Stage::Open && !shown && ui.ticks > 3 {
            finish(&*host, &mut st);
        }
        stage
    };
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
        finish(host, &mut st);
    }
}

fn say(host: &dyn ClientHost, key: &str, with: &[&str]) -> String {
    let mut text = host.translate(&format!("create.{key}")).unwrap_or_else(|| key.to_owned());
    for (i, value) in with.iter().enumerate() {
        text = text.replace(&format!("%{}$s", i + 1), value);
    }
    text
}

/// `ThresholdSwitchBlockEntity.format`
fn amount(host: &dyn ClientHost, t: &Threshold, value: i32, stacks: bool) -> String {
    let unit = match t.holds {
        Holds::Items if stacks => "stacks",
        Holds::Items => "items",
        _ => "buckets",
    };
    format!("{value} {}", say(host, &format!("schedule.condition.threshold.{unit}"), &[]))
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Ok(st) = state().lock() else { return };
    if !is_open(host, &st) {
        return;
    }
    let Some(ui) = &st.threshold_ui else { return };
    let Some(t) = threshold(ui.pos) else { return };
    let draw = &mut *event.draw;
    let mouse = event.screen.mouse;
    let [w, h] = draw.size();
    draw.fill_gradient([0.0, 0.0, w, h], 0xC010_1010, 0xD010_1010);
    let [x, y] = corner([w, h]);
    let image = |draw: &mut dyn DrawContext, sheet: &str, src: [f32; 4], x: f32, y: f32| {
        draw.sprite(sheet, src, [x, y, src[2], src[3]], None);
    };
    image(draw, SHEET, [0.0, 0.0, SIZE[0], SIZE[1]], x, y);
    let title = say(host, "gui.threshold_switch.title", &[]);
    let half = (draw.text_width(&title) / 2.0).trunc();
    draw.text(&title, [x + 91.0 - half, y + 4.0], 0xFF59_2424, false);

    let (items, step) = (t.holds == Holds::Items, step_of(&t, ui.stacks));
    let back = [0.0, if items { 105.0 } else { 129.0 }, 115.0, 22.0];
    for (row, sign, value) in [(0.0, '\u{2265}', ui.on.value), (24.0, '\u{2264}', ui.off.value)] {
        image(draw, SHEET, back, x + 44.0, y + 21.0 + row);
        if items {
            let unit = say(host, &format!("schedule.condition.threshold.{}", if ui.stacks { "stacks" } else { "items" }), &[]);
            draw.text(&unit, [x + 105.0, y + 28.0 + row], 0xFFFF_FFFF, true);
        }
        let number = match t.holds {
            Holds::Nothing => String::new(),
            Holds::Items => (value / step).to_string(),
            Holds::Fluid => amount(host, &t, value / step, ui.stacks),
        };
        draw.text(&format!("{sign} {number}"), [x + 53.0, y + 28.0 + row], 0xFFFF_FFFF, true);
    }
    let icon = |id: &str| Identifier::parse(id).ok().and_then(|id| host.item_key(&id));
    if let Some(item) = icon(THRESHOLD) {
        draw.item(item, [x + SIZE[0] + 6.0, y + SIZE[1] - 56.0], 80.0);
    }
    let watched = host.client_session().client_level().and_then(|level| {
        let text = |at| level.block_state(host, at).and_then(|s| host.block_state_string(s));
        let there = text(add(ui.pos, looks(&text(ui.pos)?).vector()))?;
        icon(there.split('[').next()?).filter(|_| !there.starts_with("minecraft:air"))
    });
    if let Some(item) = watched.or_else(|| icon("minecraft:barrier")) {
        draw.item(item, [x + 13.0, y + 80.0], 16.0);
    }
    let lit_row = if t.inverted != t.powered { 0.0 } else { 24.0 };
    image(draw, SHEET, [0.0, 153.0, 24.0, 24.0], x + 20.0, y + 20.0 + lit_row);
    for (row, power) in [(0.0, true), (26.0, false)] {
        let Some(torch) = host.block_state_id(&format!("{TORCH}[lit={}]", t.inverted != power)) else { continue };
        // Turned by 45 and tilted by 22.5 degrees about its block's corner, at 20 pixels a block.
        let (cx, cy) = (x + 18.0 + 14.14, y + 38.0 - 9.24 + row);
        let block = SceneBlock::new([0; 3], torch, None);
        let view = SceneView::new([0.5; 3], 45.0, 22.5, 20.0);
        let _ = draw.draw_scene([cx - 14.0, cy - 14.0, cx + 14.0, cy + 14.0], &Scene::new(vec![block]), view);
    }
    let spot = ui.spot(&t, [x, y], mouse);
    for (which, dx, u, v) in [(Spot::Confirm, 33.0, 0.0, 16.0), (Spot::Flip, 62.0, 128.0, 64.0)] {
        let at = [x + SIZE[0] - dx, y + SIZE[1] - 24.0];
        let hovered = if spot == Some(which) { 18.0 } else { 0.0 };
        image(draw, "create:gui/widgets", [hovered, 0.0, 18.0, 18.0], at[0], at[1]);
        image(draw, "create:gui/icons", [u, v, 16.0, 16.0], at[0] + 1.0, at[1] + 1.0);
    }
    let Some(spot) = spot else { return };
    let gui = |key: &str, with: &[&str]| say(host, &format!("gui.threshold_switch.{key}"), with);
    let header = |text: &str| line(text, "#5391E1", false);
    let compatible = || line(&say(host, "display_link.view_compatible", &[]), "dark_gray", false);
    let lines = match spot {
        Spot::Confirm => return,
        Spot::Flip => vec![line(&gui("invert_signal", &[]), "white", false)],
        Spot::On | Spot::Off => {
            let key = if spot == Spot::On { "upper_threshold" } else { "lower_threshold" };
            vec![
                header(&gui(key, &[])),
                line(&say(host, "gui.scrollInput.scrollToModify", &[]), "dark_gray", true),
                line(&say(host, "gui.scrollInput.shiftScrollsFaster", &[]), "dark_gray", true),
            ]
        }
        Spot::Measure => {
            let mut lines = vec![header(&say(host, "schedule.condition.threshold.item_measure", &[]))];
            for (key, chosen) in [("items", !ui.stacks), ("stacks", ui.stacks)] {
                let name = say(host, &format!("schedule.condition.threshold.{key}"), &[]);
                let (mark, color) = if chosen { ("->", "white") } else { (">", "gray") };
                lines.push(line(&format!("{mark} {name}"), color, false));
            }
            lines.push(line(&say(host, "gui.scrollInput.scrollToSelect", &[]), "dark_gray", true));
            lines
        }
        Spot::Torch(power) => {
            vec![header(&gui(if power != t.inverted { "power_on_when" } else { "power_off_when" }, &[]))]
        }
        Spot::Target => match watched {
            None => vec![line(&gui("not_attached", &[]), "white", false), compatible()],
            Some(item) => {
                let id = item.id(host).replacen(':', ".", 1);
                let name = [format!("block.{id}"), format!("item.{id}")].iter().find_map(|k| host.translate(k));
                let mut lines = vec![line(&name.unwrap_or(id), "white", false)];
                if t.holds == Holds::Nothing {
                    lines.push(line(&gui("incompatible", &[]), "gray", false));
                } else {
                    let shown = |value: i32| amount(host, &t, value / step, ui.stacks);
                    lines.push(line(&gui("currently", &[&shown(t.level)]), "dark_aqua", false));
                    lines.push(line(&gui("range_max", &[&shown(t.max)]), "gray", false));
                }
                lines.push(compatible());
                lines
            }
        },
    };
    let _ = draw.gui_tooltip(&lines, mouse);
}

/// True when the click was on this screen.
pub fn screen_pressed(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32) -> bool {
    let Ok(mut st) = state().lock() else { return false };
    if !is_open(host, &st) {
        return false;
    }
    let [_, _, w, h] = screen.rect;
    let Some(ui) = st.threshold_ui.as_mut() else { return true };
    let Some(t) = threshold(ui.pos) else { return true };
    let spot = ui.spot(&t, corner([w, h]), screen.mouse).filter(|_| button == 0);
    match spot {
        Some(Spot::Confirm) => ui.stage = Stage::Closing,
        Some(Spot::Flip) => ui.send(host, !t.inverted),
        _ => return true,
    }
    let mut click = SoundPlay::ui("minecraft:ui.button.click");
    click.volume = 0.25;
    let _ = host.play_local_sound(&click, 0);
    true
}

pub fn screen_key(host: &dyn ClientHost, key: &str) -> bool {
    let Ok(mut st) = state().lock() else { return false };
    if !is_open(host, &st) || key != "key.keyboard.e" {
        return false;
    }
    if let Some(ui) = st.threshold_ui.as_mut() {
        ui.stage = Stage::Closing;
    }
    true
}

pub fn screen_scrolled(host: &dyn ClientHost, screen: &ScreenView<'_>, up: bool, shift: bool) -> bool {
    let along = {
        let Ok(mut st) = state().lock() else { return false };
        if !is_open(host, &st) {
            return false;
        }
        let Some(ui) = st.threshold_ui.as_mut() else { return false };
        let Some(t) = threshold(ui.pos) else { return true };
        let [_, _, w, h] = screen.rect;
        let spot = ui.spot(&t, corner([w, h]), screen.mouse);
        let along = spot.and_then(|spot| ui.scroll(&t, spot, up, shift));
        along.filter(|_| !std::mem::replace(&mut ui.sounded, true))
    };
    if let Some(along) = along {
        crate::play_ui_click(host, 1.5 + 0.1 * along);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chest() -> Threshold {
        Threshold { min: 0, max: 1728, level: 0, holds: Holds::Items, ..Threshold::default() }
    }

    #[test]
    fn the_two_numbers_push_each_other() {
        let t = chest();
        let mut ui = Ui::new([0; 3], &t);
        assert_eq!((ui.on.value, ui.off.value), (128, 64));
        for _ in 0..70 {
            ui.scroll(&t, Spot::On, false, false);
        }
        assert_eq!((ui.on.value, ui.off.value), (58, 57));
        ui.scroll(&t, Spot::Off, true, true);
        assert_eq!((ui.on.value, ui.off.value), (66, 65));
    }

    #[test]
    fn stacks_and_buckets_round_to_whole_ones() {
        let mut t = chest();
        let mut ui = Ui::new([0; 3], &t);
        ui.scroll(&t, Spot::On, true, false);
        assert_eq!(ui.scroll(&t, Spot::Measure, false, false), Some(0.5));
        ui.update(&t);
        assert_eq!((ui.on.value, ui.off.value), (128, 64));
        (t.holds, t.max) = (Holds::Fluid, 8000);
        let ui = Ui::new([0; 3], &t);
        assert_eq!((ui.on.value, ui.off.value), (1000, 0));
    }
}
