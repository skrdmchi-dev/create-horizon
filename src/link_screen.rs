//! `DisplayLinkScreen`
use mod_api::*;

use crate::belt_hooks::block_string;
use crate::gearshifts::{Stage, inside, line};
use crate::links::{self, Choice, Edit, Settings, Source, Target};
use crate::observers::id_of;
use crate::persistence::{int, put_int, put_text, text};
use crate::stock_screen::Field;
use crate::{CreateState, resolve_item_id, state};

type Pos = [i32; 3];

const SHEET: &str = "create:gui/display_link";
const SIZE: [f32; 2] = [235.0, 162.0];
/// The two rows of a source's own settings.
const ROWS: [f32; 2] = [46.0, 67.0];

pub struct Ui {
    pos: Pos,
    set: Settings,
    sources: &'static [Source],
    source: usize,
    /// What is chosen in each row, if it has a list.
    chosen: [i32; 2],
    label: Field,
    focused: bool,
    row: i32,
    rows: i32,
    ticks: u32,
    sounded: bool,
    stage: Stage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Source,
    SourceItem,
    Choice(usize),
    Label,
    Line,
    TargetItem,
    Confirm,
}

/// `ScrollInput.mouseScrolled`, for one that is inverted. How far along it is, if it changed.
fn scroll(value: &mut i32, max: i32, up: bool, shift: bool) -> Option<f32> {
    let old = *value;
    *value += if up { -1 } else { 1 } * if shift { 5 } else { 1 };
    if shift {
        *value -= *value % 5;
    }
    *value = (*value).min(max - 1).max(0);
    (*value != old).then_some(*value as f32 / max as f32)
}

impl Ui {
    fn new(host: &dyn Host, level: LevelRef, pos: Pos, set: Settings) -> Self {
        let mut ui = Self {
            pos,
            sources: Source::all_at(&set.source_state),
            source: 0,
            chosen: [0; 2],
            label: Field::new(String::new(), 32),
            focused: false,
            row: 0,
            rows: set.target.map_or(1, |t| t.size(host, level, set.target_pos).0 as i32),
            ticks: 0,
            sounded: false,
            stage: Stage::Opening,
            set,
        };
        ui.row = ui.set.line.min(ui.rows - 1).max(0);
        ui.source = ui.sources.iter().position(|s| Some(*s) == ui.set.source).unwrap_or(0);
        ui.load();
        ui
    }

    fn active(&self) -> Option<Source> {
        self.sources.get(self.source).copied()
    }

    fn choice(&self, row: usize) -> Option<Choice> {
        self.active()?.choice(row == 0)
    }

    fn labels(&self) -> bool {
        self.active().is_some_and(|s| s.labels(self.set.target))
    }

    /// `initGathererSourceSubOptions`: each source starts from what the link has kept.
    fn load(&mut self) {
        for row in 0..2 {
            let Some(choice) = self.choice(row) else { continue };
            let kept = int(&self.set.config, choice.key).unwrap_or(0);
            self.chosen[row] = kept.clamp(0, choice.options.len() as i32 - 1);
        }
        self.label = Field::new(text(&self.set.config, "Label").unwrap_or_default(), 32);
        self.focused = false;
    }

    /// `onClose`
    fn config(&self) -> Compound {
        let mut config = Compound::new();
        let Some(source) = self.active() else { return config };
        put_text(&mut config, "Id", &source.id());
        if self.labels() {
            put_text(&mut config, "Label", &self.label.text);
        }
        for row in 0..2 {
            if let Some(choice) = self.choice(row) {
                put_int(&mut config, choice.key, self.chosen[row]);
            }
        }
        config
    }

    fn spot(&self, [x, y]: [f32; 2], mouse: [f32; 2]) -> Option<Spot> {
        let width = |row| self.choice(row).map_or(0.0, |c| c.width);
        [
            (Spot::Source, self.sources.len() > 1, [61.0, 26.0, 135.0, 16.0]),
            (Spot::SourceItem, true, [37.0, 26.0, 16.0, 16.0]),
            (Spot::Label, self.labels(), [60.0, 47.0, 137.0, 18.0]),
            (Spot::Choice(0), true, [60.0, 47.0, width(0), 18.0]),
            (Spot::Choice(1), true, [60.0, 68.0, width(1), 18.0]),
            (Spot::Line, self.set.target.is_some() && self.rows > 1, [61.0, 105.0, 135.0, 16.0]),
            (Spot::TargetItem, true, [37.0, 105.0, 16.0, 16.0]),
            (Spot::Confirm, true, [SIZE[0] - 33.0, SIZE[1] - 24.0, 18.0, 18.0]),
        ]
        .into_iter()
        .find_map(|(spot, shown, [dx, dy, w, h])| (shown && inside(mouse, [x + dx, y + dy, w, h])).then_some(spot))
    }

    fn scroll(&mut self, spot: Spot, up: bool, shift: bool) -> Option<f32> {
        match spot {
            Spot::Source => {
                let mut source = self.source as i32;
                let along = scroll(&mut source, self.sources.len() as i32, up, shift)?;
                self.source = source as usize;
                self.load();
                Some(along)
            }
            Spot::Choice(row) => {
                let options = self.choice(row)?.options.len() as i32;
                scroll(&mut self.chosen[row], options, up, shift)
            }
            Spot::Line => scroll(&mut self.row, self.rows, up, shift),
            _ => None,
        }
    }
}

fn corner([w, h]: [f32; 2]) -> [f32; 2] {
    [((w - SIZE[0]) / 2.0).trunc(), ((h - SIZE[1]) / 2.0).trunc()]
}

fn with_ui<R>(host: &dyn ClientHost, act: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    if host.mod_screen() != Some("create") {
        return None;
    }
    state().lock().ok()?.link_ui.as_mut().map(act)
}

fn say(host: &dyn ClientHost, key: &str) -> String {
    host.translate(&format!("create.{key}")).unwrap_or_else(|| key.to_owned())
}

/// `DisplayLinkBlock.useWithoutItem` on the client. True when the click ends here.
pub fn click_client(host: &dyn ClientHost) -> bool {
    let target = crate::contraptions::crosshair(host);
    let Some(CrosshairTarget::Block { pos, state: block, .. }) = target else { return false };
    if host.block_state_string(block).is_none_or(|t| id_of(&t) != links::ID) {
        return false;
    }
    let sneaks = host.local_player().and_then(|p| p.entity().is_shift_key_down(host)).unwrap_or(false);
    let held = host.local_held_stack(Hand::Main).and_then(|s| resolve_item_id(host, s.item()));
    if sneaks || held.as_deref() == Some("create:wrench") {
        return false;
    }
    let pos = [pos.x, pos.y, pos.z];
    let Some(level) = host.client_session().client_level() else { return false };
    // The server says so when it points nowhere.
    let Some(set) = links::settings(host, level, pos) else { return false };
    let ui = Ui::new(host, level, pos, set);
    if let Ok(mut st) = state().lock() {
        st.link_ui = Some(ui);
    }
    true
}

fn finish(host: &dyn ClientHost, st: &mut CreateState) {
    if let (Some(ui), Some(player)) = (st.link_ui.take(), host.local_player()) {
        let line = if ui.rows > 1 { ui.row } else { 0 };
        st.links.edits.push(Edit { player: player.uuid(), pos: ui.pos, config: ui.config(), line });
    }
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let shown = host.mod_screen() == Some("create");
    let open = state().lock().ok().and_then(|st| st.link_ui.as_ref().map(|ui| ui.pos));
    let Some(pos) = open else { return };
    // Asked before the lock: the game may ask us something in turn.
    let level = host.client_session().client_level();
    let set = level.and_then(|level| Some((level, links::settings(&*host, level, pos)?)));
    let stage = {
        let Ok(mut st) = state().lock() else { return };
        let Some(ui) = st.link_ui.as_mut() else { return };
        ui.sounded = false;
        ui.ticks += 1;
        let mut stage = std::mem::replace(&mut ui.stage, Stage::Open);
        match set {
            // `tick`: another block on either end starts over.
            Some((level, set)) => {
                let same = |a: &str, b: &str| id_of(a) == id_of(b);
                if !same(&set.source_state, &ui.set.source_state) || !same(&set.target_state, &ui.set.target_state) {
                    *ui = Ui { stage: Stage::Open, ticks: ui.ticks, ..Ui::new(&*host, level, pos, set) };
                }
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
    if host.mod_screen() == Some("create")
        && let Ok(mut st) = state().lock()
    {
        finish(host, &mut st);
    }
}

/// `ModularGuiLine.box`
fn draw_box(draw: &mut dyn DrawContext, x: f32, y: f32, width: f32) {
    draw.sprite(SHEET, [3.0, 163.0, 1.0, 18.0], [x, y, width, 18.0], None);
    draw.sprite(SHEET, [0.0, 163.0, 2.0, 18.0], [x, y, 2.0, 18.0], None);
    draw.sprite(SHEET, [5.0, 163.0, 2.0, 18.0], [x + width - 2.0, y, 2.0, 18.0], None);
}

/// The block's item, and its name.
fn icon(host: &dyn ClientHost, state: &str) -> (Option<ItemKey>, String) {
    let id = id_of(state);
    let item = |id: &str| Identifier::parse(id).ok().and_then(|id| host.item_key(&id));
    // Blocks on a wall, and belts, are other items than blocks.
    let as_item = match id {
        "create:belt" => "create:belt_connector".to_owned(),
        _ => id.replace("_wall_sign", "_sign").replace("_wall_hanging_sign", "_hanging_sign"),
    };
    let key = item(&as_item).filter(|_| id != "minecraft:air" && !id.is_empty());
    let name = host.translate(&format!("block.{}", id.replacen(':', ".", 1)));
    (key.or_else(|| item("minecraft:barrier")), name.unwrap_or_else(|| id.to_owned()))
}

fn line_name(host: &dyn ClientHost, target: Target, line: i32) -> String {
    let key = match target {
        Target::Nixie => return say(host, "display_target.single_line"),
        Target::Lectern => "display_target.page",
        _ => "display_target.line",
    };
    say(host, key).replace("%1$s", &(line + 1).to_string())
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    if host.mod_screen() != Some("create") {
        return;
    }
    let Ok(st) = state().lock() else { return };
    let Some(ui) = &st.link_ui else { return };
    let draw = &mut *event.draw;
    let mouse = event.screen.mouse;
    let [w, h] = draw.size();
    draw.fill_gradient([0.0, 0.0, w, h], 0xC010_1010, 0xD010_1010);
    let [x, y] = corner([w, h]);
    draw.sprite(SHEET, [0.0, 0.0, SIZE[0], SIZE[1]], [x, y, SIZE[0], SIZE[1]], None);
    let title = say(host, "display_link.title");
    let half = (draw.text_width(&title) / 2.0).trunc();
    draw.text(&title, [x + 117.0 - half, y + 4.0], 0xFF59_2424, false);

    match ui.active() {
        Some(source) => draw.text(&say(host, &source.name_key()), [x + 65.0, y + 30.0], 0xFFFF_FFFF, true),
        None => draw.text(&say(host, "display_link.no_source"), [x + 65.0, y + 30.0], 0xFFD3_D3D3, true),
    };
    match ui.set.target {
        Some(target) => draw.text(&line_name(host, target, ui.row), [x + 65.0, y + 109.0], 0xFFFF_FFFF, true),
        None => draw.text(&say(host, "display_link.no_target"), [x + 65.0, y + 109.0], 0xFFD3_D3D3, true),
    };
    let option = |choice: &Choice, i: usize| say(host, &format!("{}.{}", choice.prefix, choice.options[i]));
    for (row, top) in ROWS.into_iter().enumerate() {
        if row == 0 && ui.labels() {
            draw_box(draw, x + 60.0, y + top, 137.0);
            let blink = ui.ticks / 6 % 2 == 0;
            ui.label.draw(draw, [x + 65.0, y + top + 5.0], 128.0, 0xFFFF_FFFF, ui.focused, blink);
        } else if let Some(choice) = ui.choice(row) {
            draw_box(draw, x + 60.0, y + top, choice.width);
            draw.text(&option(&choice, ui.chosen[row] as usize), [x + 65.0, y + top + 5.0], 0xFFFF_FFFF, true);
        }
    }
    let ends = [(&ui.set.source_state, 26.0), (&ui.set.target_state, 105.0)];
    let names = ends.map(|(state, dy)| {
        let (item, name) = icon(host, state);
        if let Some(item) = item {
            draw.item(item, [x + 37.0, y + dy], 16.0);
        }
        name
    });
    if let Some(block) = host.block_state_id(&format!("{}[facing=up,powered=false]", links::ID)) {
        // Turned by 63 and tilted by 22 degrees about its block's corner, at 40 pixels a block.
        let (cx, cy) = (x + SIZE[0] + 4.0 + 26.9, y + SIZE[1] + 4.0 - 21.8);
        let view = SceneView::new([0.5; 3], 63.0, 22.0, 40.0);
        let scene = Scene::new(vec![SceneBlock::new([0; 3], block, None)]);
        let _ = draw.draw_scene([cx - 36.0, cy - 36.0, cx + 36.0, cy + 36.0], &scene, view);
    }
    let spot = ui.spot([x, y], mouse);
    let at = [x + SIZE[0] - 33.0, y + SIZE[1] - 24.0];
    let hovered = if spot == Some(Spot::Confirm) { 18.0 } else { 0.0 };
    draw.sprite("create:gui/widgets", [hovered, 0.0, 18.0, 18.0], [at[0], at[1], 18.0, 18.0], None);
    draw.sprite("create:gui/icons", [0.0, 16.0, 16.0, 16.0], [at[0] + 1.0, at[1] + 1.0, 16.0, 16.0], None);

    let header = |key: &str| line(&say(host, key), "#5391E1", false);
    let hint = |key: &str| line(&say(host, key), "dark_gray", true);
    let list = |title: &str, options: Vec<String>, chosen: usize| {
        let mut lines = vec![header(title)];
        lines.extend(options.iter().enumerate().map(|(i, name)| {
            let (mark, color) = if i == chosen { ("->", "white") } else { (">", "gray") };
            line(&format!("{mark} {name}"), color, false)
        }));
        lines.push(hint("gui.scrollInput.scrollToSelect"));
        lines
    };
    let end = |verb: &str, name: &str, works: bool, place: &str| {
        vec![
            line(&say(host, verb), "white", false),
            line(name, if works { "#F2C16D" } else { "#F68989" }, false),
            line(&say(host, place), "white", false),
            line(&say(host, "display_link.view_compatible"), "gray", false),
        ]
    };
    let lines = match spot {
        None | Some(Spot::Confirm) => return,
        Some(Spot::Source) => {
            let names = ui.sources.iter().map(|s| say(host, &s.name_key())).collect();
            list("display_link.information_type", names, ui.source)
        }
        Some(Spot::Choice(row)) => {
            let Some(choice) = ui.choice(row) else { return };
            let names = (0..choice.options.len()).map(|i| option(&choice, i)).collect();
            list(choice.title, names, ui.chosen[row] as usize)
        }
        Some(Spot::Label) => vec![header("display_source.label"), hint("gui.schedule.lmb_edit")],
        Some(Spot::Line) => {
            let single = ui.active().is_none_or(Source::single);
            vec![
                header(if single { "display_link.display_on" } else { "display_link.display_on_multiline" }),
                hint("gui.scrollInput.scrollToModify"),
                hint("gui.scrollInput.shiftScrollsFaster"),
            ]
        }
        Some(Spot::SourceItem) => {
            end("display_link.reading_from", &names[0], !ui.sources.is_empty(), "display_link.attached_side")
        }
        Some(Spot::TargetItem) => {
            end("display_link.writing_to", &names[1], ui.set.target.is_some(), "display_link.targeted_location")
        }
    };
    let _ = draw.gui_tooltip(&lines, mouse);
}

/// True when the click was on this screen.
pub fn screen_pressed(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32) -> bool {
    let at = corner([screen.rect[2], screen.rect[3]]);
    let confirmed = with_ui(host, |ui| {
        let spot = ui.spot(at, screen.mouse).filter(|_| button == 0);
        ui.focused = spot == Some(Spot::Label);
        if spot == Some(Spot::Confirm) {
            ui.stage = Stage::Closing;
        }
        spot == Some(Spot::Confirm)
    });
    if confirmed == Some(true) {
        let mut click = SoundPlay::ui("minecraft:ui.button.click");
        click.volume = 0.25;
        let _ = host.play_local_sound(&click, 0);
    }
    confirmed.is_some()
}

pub fn screen_key(host: &dyn ClientHost, key: &str) -> bool {
    with_ui(host, |ui| {
        match key {
            "key.keyboard.escape" => return false,
            _ if ui.focused => {
                ui.label.key(key);
            }
            "key.keyboard.e" => ui.stage = Stage::Closing,
            _ => return false,
        }
        true
    })
    .unwrap_or(false)
}

pub fn screen_char(host: &dyn ClientHost, c: char) -> bool {
    with_ui(host, |ui| {
        if ui.focused {
            ui.label.type_char(c);
        }
    })
    .is_some()
}

pub fn screen_scrolled(host: &dyn ClientHost, screen: &ScreenView<'_>, up: bool, shift: bool) -> bool {
    let at = corner([screen.rect[2], screen.rect[3]]);
    let along = with_ui(host, |ui| {
        let along = ui.spot(at, screen.mouse).and_then(|spot| ui.scroll(spot, up, shift));
        along.filter(|_| !std::mem::replace(&mut ui.sounded, true))
    });
    if let Some(along) = along.flatten() {
        crate::play_ui_click(host, 1.5 + 0.1 * along);
    }
    along.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_scroll_the_other_way_round() {
        let mut value = 0;
        assert_eq!(scroll(&mut value, 4, true, false), None);
        assert_eq!(scroll(&mut value, 4, false, false), Some(0.25));
        assert_eq!((scroll(&mut value, 4, false, true), value), (Some(0.75), 3));
        let mut line = 7;
        scroll(&mut line, 50, false, true);
        assert_eq!(line, 10);
    }
}
