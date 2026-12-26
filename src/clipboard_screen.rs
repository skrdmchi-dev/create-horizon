//! `ClipboardScreen` from Create 6.0.10.
use std::time::Instant;

use mod_api::{ClientHost, ItemStack, ScreenRenderPostEvent, ScreenView, Text};

use crate::clipboard::{Content, Edit, Entry, Kind};
use crate::engine::kinetics::Pos;
use crate::stock_screen::{SHIFT, inside, line, play};
use crate::{CreateState, state};

const CONTROL: u32 = 2;
const SIZE: f32 = 256.0;
const WIDTH: f32 = 150.0;
const INK: u32 = 0xFF31_1A00;
const DONE: u32 = 0xFF31_B25D;
const BOX: u32 = 0xFF8D_7F6B;
const FADED: u32 = 0x668D_7F6B;
/// Blue over inverted paper, and the ink on it: `renderHighlight` inverts what is below.
const MARKED: u32 = 0xFF18_24FF;
const MARKED_INK: u32 = 0xFFCE_E5FF;
const LAST_PAGE: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Opening,
    Open,
    Closing,
}

/// `TextFieldHelper`. Places are counted in characters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Cursor {
    at: usize,
    /// The other end of what is marked.
    mark: usize,
}

impl Cursor {
    fn put(&mut self, at: usize, marking: bool) {
        self.at = at;
        if !marking {
            self.mark = at;
        }
    }

    fn marked(self) -> std::ops::Range<usize> {
        self.at.min(self.mark)..self.at.max(self.mark)
    }
}

pub struct Ui {
    player: u128,
    slot: u32,
    block: Option<Pos>,
    stage: Stage,
    ticks: u32,
    content: Content,
    page: usize,
    /// `editingIndex`
    editing: Option<usize>,
    cursor: Cursor,
    clicked: Option<(usize, Instant)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Close,
    Clear,
    Forward,
    Backward,
    /// An entry, the last plus one for a new one, and whether it is its box.
    Entry(usize, bool),
}

type Measure<'a> = &'a dyn Fn(&str) -> f32;

/// `StringSplitter.splitLines`: where each line starts and ends, its line break included.
fn split(text: &[char], width: f32, measure: Measure) -> Vec<std::ops::Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut space = None;
        let mut used = String::new();
        let mut end = text.len();
        for (i, &c) in text.iter().enumerate().skip(start) {
            if c == '\n' {
                end = i;
                break;
            }
            if c == ' ' {
                space = Some(i);
            }
            used.push(c);
            if i > start && measure(&used) > width {
                end = space.unwrap_or(i);
                break;
            }
        }
        let broken = text.get(end).is_some_and(|c| matches!(c, ' ' | '\n'));
        let next = end + usize::from(broken);
        lines.push(start..next);
        start = next;
    }
    lines
}

fn words_of(text: &[char], range: std::ops::Range<usize>) -> String {
    let line: String = text[range].iter().collect();
    line.trim_end_matches([' ', '\n']).to_owned()
}

/// `Font.split`: the lines to draw.
fn lines_of(text: &str, width: f32, measure: Measure) -> Vec<String> {
    let text: Vec<char> = text.chars().collect();
    let mut lines: Vec<_> = split(&text, width, measure).into_iter().map(|r| words_of(&text, r)).collect();
    if text.last() == Some(&'\n') {
        lines.push(String::new());
    }
    lines
}

fn height(text: &str, width: f32, measure: Measure) -> f32 {
    (lines_of(text, width, measure).len() as f32 * 9.0 + 3.0).max(12.0)
}

/// `StringSplitter.getWordPosition`
fn word(text: &[char], by: i32, from: usize) -> usize {
    let mut at = from;
    let gap = |i: usize| matches!(text[i], ' ' | '\n');
    if by < 0 {
        while at > 0 && gap(at - 1) {
            at -= 1;
        }
        while at > 0 && !gap(at - 1) {
            at -= 1;
        }
    } else {
        while at < text.len() && !gap(at) {
            at += 1;
        }
        while at < text.len() && gap(at) {
            at += 1;
        }
    }
    at
}

/// How many characters of a "#" line come before its address.
fn hidden(text: &str) -> usize {
    match text.strip_prefix('#') {
        Some(rest) if !rest.trim().is_empty() => text.chars().count() - rest.trim_start().chars().count(),
        _ => 0,
    }
}

/// `DisplayCache`: the entry being written, as it is shown.
struct Shown {
    text: Vec<char>,
    /// Characters of the entry before `text`.
    offset: usize,
    lines: Vec<std::ops::Range<usize>>,
}

impl Shown {
    fn of(text: &str, measure: Measure) -> Self {
        let offset = hidden(text);
        let text: Vec<char> = text.chars().skip(offset).collect();
        let lines = split(&text, WIDTH, measure);
        Self { text, offset, lines }
    }

    fn line_at(&self, at: usize) -> usize {
        self.lines.iter().rposition(|l| l.start <= at).unwrap_or(0)
    }

    fn within(&self, at: usize) -> usize {
        at.saturating_sub(self.offset).min(self.text.len())
    }

    fn width(&self, from: usize, to: usize, measure: Measure) -> f32 {
        measure(&self.text[from..to.max(from)].iter().collect::<String>())
    }

    /// Where the cursor goes, and whether it is at the very end.
    fn place(&self, at: usize, measure: Measure) -> ([f32; 2], bool) {
        let at = self.within(at);
        let end = at == self.text.len();
        if end && self.text.last() == Some(&'\n') || self.lines.is_empty() {
            return ([0.0, self.lines.len() as f32 * 9.0], end);
        }
        let row = self.line_at(at);
        ([self.width(self.lines[row].start, at, measure), row as f32 * 9.0], end)
    }

    /// `getIndexAtPosition`
    fn index(&self, [x, y]: [f32; 2], measure: Measure) -> usize {
        if y < 0.0 {
            return self.offset;
        }
        let row = (y / 9.0) as usize;
        let Some(line) = self.lines.get(row) else { return self.offset + self.text.len() };
        let shown = words_of(&self.text, line.clone()).chars().count();
        let fits = (0..=shown).rev().find(|n| self.width(line.start, line.start + n, measure) <= x.max(0.0));
        self.offset + line.start + fits.unwrap_or(0)
    }

    fn change_line(&self, at: usize, by: i32) -> usize {
        let at = self.within(at);
        let row = self.line_at(at);
        let to = row as i32 + by;
        let Some(line) = usize::try_from(to).ok().and_then(|r| self.lines.get(r)) else { return self.offset + at };
        let shown = words_of(&self.text, line.clone()).chars().count();
        self.offset + line.start + (at - self.lines[row].start).min(shown)
    }

    fn line_start(&self, at: usize) -> usize {
        let line = self.lines.get(self.line_at(self.within(at)));
        self.offset + line.map_or(0, |l| l.start)
    }

    fn line_end(&self, at: usize) -> usize {
        let line = self.lines.get(self.line_at(self.within(at)));
        self.offset + line.map_or(0, |l| l.start + words_of(&self.text, l.clone()).chars().count())
    }
}

/// What a key wants from the system's clipboard.
enum Copying {
    None,
    Copy(String),
}

impl Ui {
    fn new(player: u128, slot: u32, block: Option<Pos>, mut content: Content) -> Self {
        if content.pages.is_empty() {
            content.pages.push(Vec::new());
        }
        let page = content.page.min(content.pages.len() - 1);
        let empty = content.pages[page].is_empty();
        if empty {
            content.pages[page].push(Entry::default());
        }
        let editing = Some(0).filter(|_| empty && !content.read_only);
        Self {
            player,
            slot,
            block,
            stage: Stage::Opening,
            ticks: 0,
            content,
            page,
            editing,
            cursor: Cursor::default(),
            clicked: None,
        }
    }

    fn entries(&self) -> &[Entry] {
        &self.content.pages[self.page]
    }

    fn entries_mut(&mut self) -> &mut Vec<Entry> {
        &mut self.content.pages[self.page]
    }

    fn text(&self) -> &str {
        self.editing.and_then(|i| self.entries().get(i)).map_or("", |e| &e.text)
    }

    fn end(&mut self) {
        self.cursor.put(self.text().chars().count(), false);
    }

    /// `validateTextForEntry`
    fn fits(&self, new: &str, measure: Measure) -> bool {
        let text = |(i, e): (usize, &Entry)| if Some(i) == self.editing { new.to_owned() } else { e.text.clone() };
        self.entries().iter().enumerate().map(|e| height(&text(e), WIDTH, measure)).sum::<f32>() < 185.0
    }

    fn above(&self, measure: Measure) -> f32 {
        let before = self.entries().iter().take(self.editing.unwrap_or(0));
        before.map(|e| height(&e.text, WIDTH, measure)).sum()
    }

    /// Puts `new` in place of what is marked, or at the cursor.
    fn insert(&mut self, new: &str, measure: Measure) {
        let text: Vec<char> = self.text().chars().collect();
        let marked = self.cursor.marked();
        let (from, to) = (marked.start.min(text.len()), marked.end.min(text.len()));
        let whole: String = text[..from].iter().copied().chain(new.chars()).chain(text[to..].iter().copied()).collect();
        if self.fits(&whole, measure) {
            self.write(whole);
            self.cursor.put(from + new.chars().count(), false);
        }
    }

    fn write(&mut self, text: String) {
        if let Some(entry) = self.editing.and_then(|i| self.entries_mut().get_mut(i)) {
            entry.text = text;
        }
    }

    /// Takes away what is marked, or everything up to `to`.
    fn remove(&mut self, to: usize, measure: Measure) {
        if self.cursor.at == self.cursor.mark {
            self.cursor.mark = to;
        }
        self.insert("", measure);
    }

    /// `changePage`. True when it turned.
    fn turn(&mut self, next: bool) -> bool {
        let to = if next { self.page + 1 } else { self.page.wrapping_sub(1) };
        if to > LAST_PAGE || to >= self.content.pages.len() && self.content.read_only {
            return false;
        }
        if to == self.content.pages.len() {
            self.content.pages.push(Vec::new());
        }
        self.editing = None;
        self.page = to;
        if self.entries().is_empty() {
            self.entries_mut().push(Entry::default());
            if !self.content.read_only {
                self.editing = Some(0);
                self.end();
            }
        }
        if !next && self.content.pages[to + 1].iter().all(|e| e.text.trim().is_empty()) {
            self.content.pages.remove(to + 1);
        }
        true
    }

    fn can_turn(&self, next: bool) -> bool {
        if next {
            self.page < LAST_PAGE && (!self.content.read_only || self.page + 1 < self.content.pages.len())
        } else {
            self.page > 0
        }
    }

    fn clear_checked(&mut self) {
        self.editing = None;
        self.entries_mut().retain(|e| !e.checked);
        if self.entries().is_empty() {
            self.entries_mut().push(Entry::default());
        }
    }

    fn spot(&self, [x, y]: [f32; 2], mouse: [f32; 2], measure: Measure) -> Option<Spot> {
        let over = |dx, dy, w, h| inside(mouse, [x + dx, y - 8.0 + dy, w, h]);
        if over(234.0, 175.0, 18.0, 18.0) {
            return Some(Spot::Close);
        }
        if over(234.0, 153.0, 18.0, 18.0) {
            return Some(Spot::Clear);
        }
        if self.can_turn(true) && over(176.0, 229.0, 23.0, 13.0) {
            return Some(Spot::Forward);
        }
        if self.can_turn(false) && over(53.0, 229.0, 23.0, 13.0) {
            return Some(Spot::Backward);
        }
        let [mx, my] = [(mouse[0] - x - 35.0).floor(), (mouse[1] - y - 41.0).floor()];
        if !(mx > 0.0 && mx < 183.0 && my > 0.0 && my < 190.0) {
            return None;
        }
        let mut total = 0.0;
        for (i, entry) in self.entries().iter().enumerate() {
            total += height(&entry.text, if entry.icon.is_some() { 130.0 } else { WIDTH }, measure);
            if total > my {
                return Some(Spot::Entry(i, mx < 20.0));
            }
        }
        Some(Spot::Entry(self.entries().len(), mx < 20.0))
    }

    /// `keyPressedWhileEditing`
    fn key(&mut self, key: &str, modifiers: u32, pasted: impl FnOnce() -> Option<String>, measure: Measure) -> Copying {
        let Some(editing) = self.editing else { return Copying::None };
        let (shift, control) = (modifiers & SHIFT != 0, modifiers & CONTROL != 0);
        let text: Vec<char> = self.text().chars().collect();
        let Cursor { at, .. } = self.cursor;
        let marked: String = text[self.cursor.marked()].iter().collect();
        let shown = Shown::of(self.text(), measure);
        match key {
            "key.keyboard.a" if control && !shift => self.cursor = Cursor { at: text.len(), mark: 0 },
            "key.keyboard.c" if control && !shift => return Copying::Copy(marked),
            "key.keyboard.x" if control && !shift => {
                if !marked.is_empty() {
                    self.insert("", measure);
                }
                return Copying::Copy(marked);
            }
            "key.keyboard.v" if control && !shift => {
                let clean = pasted().unwrap_or_default().replace("\r\n", "\n");
                let clean: String = clean.chars().filter(|c| *c == '\n' || !c.is_control() && *c != '§').collect();
                self.insert(&clean, measure);
            }
            "key.keyboard.enter" | "key.keyboard.keypad.enter" => {
                if shift {
                    self.insert("\n", measure);
                } else if control {
                    self.editing = None;
                } else {
                    let entries = self.entries_mut();
                    let new = entries.get(editing + 1).is_none_or(|e| !e.text.is_empty());
                    if new {
                        entries.insert(editing + 1, Entry::default());
                    }
                    self.editing = Some(editing + 1);
                    if !self.fits(" ", measure) {
                        self.entries_mut().remove(editing + 1);
                        self.editing = Some(editing);
                    }
                    self.end();
                }
            }
            "key.keyboard.backspace" => {
                if text.is_empty() && self.entries().len() > 1 {
                    self.entries_mut().remove(editing);
                    self.editing = Some(editing.saturating_sub(1));
                    self.end();
                } else {
                    self.remove(if control { word(&text, -1, at) } else { at.saturating_sub(1) }, measure);
                }
            }
            "key.keyboard.delete" => {
                self.remove(if control { word(&text, 1, at) } else { (at + 1).min(text.len()) }, measure);
            }
            "key.keyboard.right" => {
                self.cursor.put(if control { word(&text, 1, at) } else { (at + 1).min(text.len()) }, shift);
            }
            "key.keyboard.left" => {
                self.cursor.put(if control { word(&text, -1, at) } else { at.saturating_sub(1) }, shift);
            }
            "key.keyboard.down" => self.cursor.put(shown.change_line(at, 1), shift),
            "key.keyboard.up" => self.cursor.put(shown.change_line(at, -1), shift),
            "key.keyboard.home" => self.cursor.put(shown.line_start(at), shift),
            "key.keyboard.end" => self.cursor.put(shown.line_end(at), shift),
            _ => {}
        }
        Copying::None
    }

    /// The place in the text under the mouse.
    fn index(&self, [x, y]: [f32; 2], mouse: [f32; 2], measure: Measure) -> usize {
        let local = [mouse[0] - x - 58.0, mouse[1] - y - 42.0 - self.above(measure)];
        Shown::of(self.text(), measure).index(local, measure)
    }

    /// `removed`: blank lines and pages go.
    fn finish(mut self) -> Edit {
        let current = self.page;
        let mut page = 0;
        let mut kept = Vec::new();
        for (i, mut entries) in std::mem::take(&mut self.content.pages).into_iter().enumerate() {
            entries.retain(|e| !e.text.trim().is_empty());
            if !entries.is_empty() {
                if i == current {
                    page = kept.len();
                }
                kept.push(entries);
            }
        }
        let empty = kept.is_empty();
        let content = Content { kind: Kind::Written, pages: kept, page, ..self.content };
        Edit { player: self.player, slot: self.slot, content: (!empty).then_some(content), block: self.block }
    }
}

fn measured(host: &dyn ClientHost) -> impl Fn(&str) -> f32 + '_ {
    |text| host.text_width(&Text::literal(text.to_owned())).unwrap_or(0) as f32
}

fn corner([w, h]: [f32; 2]) -> [f32; 2] {
    [((w - SIZE) / 2.0).trunc(), ((h - SIZE) / 2.0).trunc()]
}

fn is_open(host: &dyn ClientHost, st: &CreateState) -> bool {
    host.mod_screen() == Some("create") && st.clipboard_ui.is_some()
}

/// Opens the clipboard in hand, or the block.
pub fn open(host: &dyn ClientHost, stack: Option<&ItemStack>, block: Option<Pos>) {
    let Some(player) = host.local_player() else { return };
    let slot = player.selected_slot(host).unwrap_or(0) as u32;
    let Ok(mut st) = state().lock() else { return };
    let there = block.and_then(|pos| st.clipboards.all.get(&pos)?.clone());
    let content = stack.or(there.as_ref()).and_then(|s| Content::of(host, s)).unwrap_or_default();
    st.clipboard_ui = Some(Ui::new(player.uuid(), slot, block, content));
}

fn finish(st: &mut CreateState) {
    if let Some(ui) = st.clipboard_ui.take() {
        st.clipboards.edits.push(ui.finish());
    }
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let shown = host.mod_screen() == Some("create");
    let eye = host.local_player().and_then(|p| p.entity().position(&*host));
    let stage = {
        let Ok(mut st) = state().lock() else { return };
        let st = &mut *st;
        let Some(ui) = st.clipboard_ui.as_mut() else { return };
        ui.ticks += 1;
        let mut stage = std::mem::replace(&mut ui.stage, Stage::Open);
        if let Some(pos) = ui.block {
            let near = eye.is_some_and(|e| (0..3).all(|i| (e[i] - f64::from(pos[i]) - 0.5).abs() < 14.5));
            if !near || !st.clipboards.all.contains_key(&pos) {
                stage = Stage::Closing;
            }
        }
        if stage == Stage::Closing || stage == Stage::Open && !shown && ui.ticks > 3 {
            finish(st);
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
        finish(&mut st);
    }
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Ok(st) = state().lock() else { return };
    if !is_open(host, &st) {
        return;
    }
    let Some(ui) = &st.clipboard_ui else { return };
    let measure = measured(host);
    let draw = &mut *event.draw;
    let mouse = event.screen.mouse;
    let [w, h] = draw.size();
    let at = corner([w, h]);
    let [x, mut y] = at;
    y -= 8.0;
    let hovered = ui.spot(at, mouse, &measure);
    draw.fill_gradient([0.0, 0.0, w, h], 0xC010_1010, 0xD010_1010);
    draw.sprite("create:gui/clipboard", [0.0, 0.0, SIZE, SIZE], [x, y, SIZE, SIZE], None);
    let pages = host.translate("book.pageIndicator").unwrap_or_default();
    let mut pages = pages.replace("%1$s", &(ui.page + 1).to_string());
    pages = pages.replace("%2$s", &ui.content.pages.len().to_string());
    draw.text(&pages, [x + 150.0, y + 9.0], 0x43FF_FFFF, false);

    for (dy, icon, spot) in [(175.0, [4.0, 0.0], Spot::Close), (153.0, [4.0, 7.0], Spot::Clear)] {
        let place = [x + 234.0, y + dy];
        let u = if hovered == Some(spot) { 18.0 } else { 0.0 };
        draw.sprite("create:gui/widgets", [u, 0.0, 18.0, 18.0], [place[0], place[1], 18.0, 18.0], None);
        let src = [icon[0] * 16.0, icon[1] * 16.0, 16.0, 16.0];
        draw.sprite("create:gui/icons", src, [place[0] + 1.0, place[1] + 1.0, 16.0, 16.0], None);
    }
    for (dx, name, spot) in [(176.0, "forward", Spot::Forward), (53.0, "backward", Spot::Backward)] {
        if ui.can_turn(spot == Spot::Forward) {
            let lit = if hovered == Some(spot) { "_highlighted" } else { "" };
            let sprite = format!("minecraft:widget/page_{name}{lit}");
            draw.sprite(&sprite, [0.0, 0.0, 23.0, 13.0], [x + dx, y + 229.0, 23.0, 13.0], None);
        }
    }

    for (i, entry) in ui.entries().iter().enumerate() {
        let shift = if entry.icon.is_some() { 16.0 } else { 0.0 };
        let mut text = entry.text.as_str();
        let address = hidden(text) > 0;
        if address {
            let u = if entry.checked { 125.0 } else { 116.0 };
            draw.sprite("create:gui/widgets", [u, 7.0, 8.0, 8.0], [x + 44.0, y + 50.0, 8.0, 8.0], None);
            text = text[1..].trim_start();
        } else {
            draw.text("\u{25A1}", [x + 45.0, y + 51.0], if entry.checked { FADED } else { BOX }, false);
            if entry.checked {
                draw.text("\u{2714}", [x + 45.0, y + 50.0], DONE, false);
            }
        }
        let lines = lines_of(text, WIDTH - shift, &measure);
        if lines.is_empty() {
            y += 12.0;
            continue;
        }
        if let Some(icon) = &entry.icon {
            draw.item_stack(icon, [x + 54.0, y + 50.0], 16.0);
        }
        let color = match (entry.checked, address) {
            (true, true) => FADED,
            (true, false) => DONE,
            _ => INK,
        };
        for text in lines {
            if ui.editing != Some(i) {
                draw.text(&text, [x + 58.0 + shift, y + 50.0], color, false);
            }
            y += 9.0;
        }
        y += 3.0;
    }

    if ui.editing.is_some() {
        let shown = Shown::of(ui.text(), &measure);
        let [left, top] = [x + 58.0, at[1] + 42.0 + ui.above(&measure)];
        let marked = ui.cursor.marked();
        let (from, to) = (shown.within(marked.start), shown.within(marked.end));
        for (row, line) in shown.lines.iter().enumerate() {
            let top = top + row as f32 * 9.0;
            draw.text(&words_of(&shown.text, line.clone()), [left, top], INK, false);
            let (from, to) = (from.max(line.start), to.min(line.end));
            if from < to {
                let left = left + shown.width(line.start, from, &measure);
                draw.fill([left, top, shown.width(from, to, &measure), 9.0], MARKED);
                draw.text(&words_of(&shown.text, from..to), [left, top], MARKED_INK, false);
            }
        }
        if ui.ticks / 6 % 2 == 0 {
            let ([dx, dy], end) = shown.place(ui.cursor.at, &measure);
            if end {
                draw.text("_", [left + dx, top + dy], 0xFF00_0000, false);
            } else {
                draw.fill([left + dx, top + dy - 1.0, 1.0, 10.0], 0xFF00_0000);
            }
        }
    }
    let key = match hovered {
        Some(Spot::Close) => "create.station.close",
        Some(Spot::Clear) => "create.gui.clipboard.erase_checked",
        _ => return,
    };
    let tip = line(host.translate(key).unwrap_or_default(), "white", false);
    let _ = draw.gui_tooltip(&[tip], mouse);
}

fn with_ui<R>(host: &dyn ClientHost, act: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let mut st = state().lock().ok()?;
    if !is_open(host, &st) {
        return None;
    }
    st.clipboard_ui.as_mut().map(act)
}

fn random() -> f32 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    (nanos / 100 % 1000) as f32 / 1000.0
}

pub fn screen_pressed(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32, modifiers: u32) -> bool {
    let measure = measured(host);
    let at = corner([screen.rect[2], screen.rect[3]]);
    let mouse = screen.mouse;
    let sound = with_ui(host, |ui| {
        if button != 0 {
            return None;
        }
        const PRESS: (&str, f32, f32) = ("minecraft:ui.button.click", 0.25, 1.0);
        const PAGE: (&str, f32, f32) = ("minecraft:item.book.page_turn", 0.25, 1.0);
        match ui.spot(at, mouse, &measure) {
            Some(Spot::Close) => {
                ui.stage = Stage::Closing;
                return Some(PRESS);
            }
            Some(Spot::Clear) => {
                ui.clear_checked();
                return Some(PRESS);
            }
            Some(spot @ (Spot::Forward | Spot::Backward)) => {
                ui.turn(spot == Spot::Forward);
                return Some(PAGE);
            }
            Some(Spot::Entry(i, true)) => {
                ui.editing = None;
                let entry = ui.entries_mut().get_mut(i)?;
                entry.checked ^= true;
                return Some(if entry.checked {
                    ("create:clipboard_check", 0.25, 0.95 + random() * 0.05)
                } else {
                    ("create:clipboard_erase", 0.25, 0.9 + random() * 0.2)
                });
            }
            Some(Spot::Entry(i, false)) if Some(i) != ui.editing && !ui.content.read_only => {
                ui.editing = Some(i);
                if i >= ui.entries().len() {
                    ui.entries_mut().push(Entry::default());
                    if !ui.fits(" ", &measure) {
                        ui.entries_mut().pop();
                        ui.editing = None;
                        return None;
                    }
                }
                ui.end();
            }
            _ => {}
        }
        ui.editing?;
        let [x, y] = at;
        if mouse[0] < x + 50.0 || mouse[0] > x + 220.0 || mouse[1] < y + 30.0 || mouse[1] > y + 230.0 {
            ui.editing = None;
            return None;
        }
        let place = ui.index(at, mouse, &measure);
        let twice = ui.clicked.is_some_and(|(last, when)| last == place && when.elapsed().as_millis() < 250);
        if !twice {
            ui.cursor.put(place, modifiers & SHIFT != 0);
        } else {
            let text: Vec<char> = ui.text().chars().collect();
            ui.cursor = if ui.cursor.at == ui.cursor.mark {
                let from = word(&text, -1, place);
                Cursor { mark: from, at: word_end(&text, place) }
            } else {
                Cursor { mark: 0, at: text.len() }
            };
        }
        ui.clicked = Some((place, Instant::now()));
        None
    });
    if let Some((name, volume, pitch)) = sound.flatten() {
        play(host, name, volume, pitch);
    }
    sound.is_some()
}

/// `getWordPosition` forwards without the gap after it.
fn word_end(text: &[char], from: usize) -> usize {
    (from..text.len()).find(|i| matches!(text[*i], ' ' | '\n')).unwrap_or(text.len())
}

pub fn screen_dragged(host: &dyn ClientHost, screen: &ScreenView<'_>) -> bool {
    let measure = measured(host);
    let at = corner([screen.rect[2], screen.rect[3]]);
    with_ui(host, |ui| {
        if ui.editing.is_some() {
            let place = ui.index(at, screen.mouse, &measure);
            ui.cursor.put(place, true);
        }
    })
    .is_some()
}

pub fn screen_scrolled(host: &dyn ClientHost, down: bool) -> bool {
    with_ui(host, |ui| ui.turn(down)).is_some()
}

pub fn screen_key(host: &dyn ClientHost, key: &str, modifiers: u32) -> bool {
    let measure = measured(host);
    let done = with_ui(host, |ui| {
        match key {
            "key.keyboard.escape" => return None,
            "key.keyboard.page.up" => drop(ui.turn(false)),
            "key.keyboard.page.down" => drop(ui.turn(true)),
            "key.keyboard.e" if ui.editing.is_none() => ui.stage = Stage::Closing,
            _ => return Some(ui.key(key, modifiers, || host.clipboard_text(), &measure)),
        }
        Some(Copying::None)
    });
    if let Some(Some(Copying::Copy(text))) = &done {
        host.set_clipboard_text(text);
    }
    done.flatten().is_some()
}

pub fn screen_char(host: &dyn ClientHost, c: char) -> bool {
    let measure = measured(host);
    with_ui(host, |ui| {
        // The key that opened the window comes too late to be meant for it.
        if ui.editing.is_some() && ui.ticks > 1 && !c.is_control() && c != '§' {
            ui.insert(&c.to_string(), &measure);
        }
    })
    .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every letter is six wide.
    fn six(text: &str) -> f32 {
        text.chars().count() as f32 * 6.0
    }

    fn chars(text: &str) -> Vec<char> {
        text.chars().collect()
    }

    fn typed(text: &str) -> Ui {
        let mut ui = Ui::new(0, 0, None, Content::default());
        text.chars().for_each(|c| ui.insert(&c.to_string(), &six));
        ui
    }

    #[test]
    fn lines_break_at_spaces() {
        assert_eq!(lines_of("one two three", 42.0, &six), ["one two", "three"]);
        assert_eq!(lines_of("abcdefgh", 30.0, &six), ["abcde", "fgh"]);
        assert_eq!(lines_of("a\n", 42.0, &six), ["a", ""]);
        assert!(lines_of("", 42.0, &six).is_empty());
    }

    #[test]
    fn enter_starts_a_new_line_until_the_page_is_full() {
        let mut ui = typed("iron");
        for _ in 0..30 {
            ui.key("key.keyboard.enter", 0, || None, &six);
            ui.insert("x", &six);
        }
        assert_eq!(ui.entries().len(), 15);
        assert!(ui.fits(ui.text(), &six));
    }

    #[test]
    fn marked_text_is_replaced() {
        let mut ui = typed("iron ingot");
        ui.key("key.keyboard.left", CONTROL | SHIFT, || None, &six);
        ui.insert("ore", &six);
        assert_eq!((ui.text(), ui.cursor.at), ("iron ore", 8));
        ui.key("key.keyboard.a", CONTROL, || None, &six);
        ui.key("key.keyboard.v", CONTROL, || Some("gold".into()), &six);
        ui.key("key.keyboard.backspace", 0, || None, &six);
        assert_eq!(ui.text(), "gol");
        assert_eq!(word(&chars("a bc  d"), 1, 2), 6);
        assert_eq!(word(&chars("a bc  d"), -1, 6), 2);
    }

    #[test]
    fn an_address_hides_its_hash() {
        let shown = Shown::of("# Main", &six);
        assert_eq!((shown.offset, shown.text.len()), (2, 4));
        assert_eq!(shown.place(3, &six), ([6.0, 0.0], false));
        assert_eq!(shown.index([13.0, 4.0], &six), 4);
        assert_eq!(hidden("#  "), 0);
    }

    #[test]
    fn pages_turn_and_blank_ones_go() {
        let mut ui = typed("one");
        assert!(!ui.turn(false));
        assert!(ui.turn(true));
        assert_eq!((ui.page, ui.content.pages.len()), (1, 2));
        ui.turn(false);
        assert_eq!(ui.content.pages.len(), 1);
        ui.turn(true);
        ui.insert("two", &six);
        let edit = ui.finish().content.unwrap();
        assert_eq!((edit.page, edit.pages.len()), (1, 2));
        assert!(typed(" ").finish().content.is_none());
    }
}
