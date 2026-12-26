//! `AddressEditBox` from Create 6.0.10: a field for an address that offers the ones written on Clipboards.
use std::cell::Cell;
use std::ops::{Deref, DerefMut};

use mod_api::{ClientHost, DrawContext, ItemStack, Text};

use crate::stock_screen::{Field, inside, line};

const LIMIT: usize = 25;
/// `suggestionLineLimit`
const ROWS: usize = 7;
const ROW: f32 = 12.0;
const BACK: u32 = 0xEE30_3030;
const MARKED: u32 = 0xFF00_00FF;

#[derive(Default)]
pub struct AddressBox {
    field: Field,
    /// Those on Clipboards at hand when the window opened.
    pub known: Vec<String>,
    shown: Vec<String>,
    picked: Cell<usize>,
    offset: usize,
    /// Where the mouse was last seen.
    mouse: Cell<[f32; 2]>,
    previous: Option<String>,
    active: bool,
    /// The whole text is marked, as after the first click.
    marked: bool,
}

impl Deref for AddressBox {
    type Target = Field;

    fn deref(&self) -> &Field {
        &self.field
    }
}

impl DerefMut for AddressBox {
    fn deref_mut(&mut self) -> &mut Field {
        &mut self.field
    }
}

/// Where the field is: its corner, and its size.
#[derive(Clone, Copy)]
pub struct Spot {
    pub at: [f32; 2],
    pub size: [f32; 2],
    /// `anchorToBottom`: the suggestions are above.
    pub above: bool,
}

impl AddressBox {
    pub fn new(text: String) -> Self {
        Self { field: Field::new(text, LIMIT), ..Self::default() }
    }

    pub fn clear(&mut self) {
        self.set(String::new());
    }

    fn set(&mut self, text: String) {
        self.field = Field::new(text.chars().take(LIMIT).collect(), LIMIT);
        self.marked = false;
        self.update();
    }

    pub fn type_char(&mut self, c: char) {
        if std::mem::take(&mut self.marked) && !c.is_control() {
            self.field = Field::new(String::new(), LIMIT);
        }
        self.field.type_char(c);
        self.update();
    }

    /// True when the key was for the suggestions.
    pub fn steer(&mut self, key: &str) -> bool {
        if self.shown.is_empty() {
            return false;
        }
        match key {
            "key.keyboard.up" => self.cycle(-1),
            "key.keyboard.down" => self.cycle(1),
            "key.keyboard.tab" => self.take(),
            "key.keyboard.escape" => self.shown.clear(),
            _ => return false,
        }
        true
    }

    pub fn key(&mut self, key: &str) {
        let marked = std::mem::take(&mut self.marked);
        if marked && matches!(key, "key.keyboard.backspace" | "key.keyboard.delete") {
            self.field = Field::new(String::new(), LIMIT);
        } else if key.contains("shift") || key.contains("control") || key.contains("alt") {
            self.marked = marked;
        } else {
            self.field.key(key);
        }
        self.update();
    }

    /// `tick`, after anything that may have moved the focus.
    pub fn follow(&mut self, focused: bool) {
        if focused && !self.active {
            self.marked = true;
        }
        self.active = focused;
        if focused {
            self.update();
        } else {
            self.shown.clear();
            self.marked = false;
        }
    }

    /// The window opens with the cursor in it.
    pub fn start(&mut self) {
        self.active = true;
        self.update();
    }

    /// `DestinationSuggestions.updateCommandInfo`
    fn update(&mut self) {
        let value = if self.marked { String::new() } else { self.field.before() };
        if self.previous.as_ref() == Some(&value) {
            return;
        }
        if !self.active {
            self.shown.clear();
            return;
        }
        let start = value.to_lowercase();
        let fits = |a: &&String| **a != value && a.to_lowercase().starts_with(&start);
        self.shown = self.known.iter().filter(fits).cloned().collect();
        self.previous = Some(value);
        self.picked.set(0);
        self.offset = 0;
    }

    fn cycle(&mut self, by: isize) {
        let all = self.shown.len() as isize;
        let picked = (self.picked.get() as isize + by).rem_euclid(all) as usize;
        self.picked.set(picked);
        self.offset = self.offset.clamp((picked + 1).saturating_sub(ROWS), picked);
    }

    /// `useSuggestion`
    fn take(&mut self) {
        if let Some(text) = self.shown.get(self.picked.get()).cloned() {
            self.set(text);
        }
    }

    fn rows(&self) -> usize {
        self.shown.len().min(ROWS)
    }

    fn list(&self, spot: Spot, measure: &dyn Fn(&str) -> f32) -> [f32; 4] {
        let width = self.shown.iter().map(|s| measure(s)).fold(0.0, f32::max);
        let x = spot.at[0].min(spot.at[0] + spot.size[0] - width).max(0.0);
        let height = self.rows() as f32 * ROW;
        let y = if spot.above { spot.at[1] - 3.0 - height } else { spot.at[1] + spot.size[1] };
        [x - 1.0, y, width + 1.0, height]
    }

    fn row(&self, mouse: [f32; 2], list: [f32; 4]) -> Option<usize> {
        (!self.shown.is_empty() && inside(mouse, list)).then(|| self.offset + ((mouse[1] - list[1]) / ROW) as usize)
    }

    /// True when the click was on a suggestion.
    pub fn click(&mut self, host: &dyn ClientHost, spot: Spot, mouse: [f32; 2]) -> bool {
        let list = self.list(spot, &|text| measured(host, text));
        let Some(row) = self.row(mouse, list).filter(|r| *r < self.shown.len()) else { return false };
        self.picked.set(row);
        self.take();
        true
    }

    /// True when the wheel moved the suggestions.
    pub fn scroll(&mut self, host: &dyn ClientHost, spot: Spot, mouse: [f32; 2], up: bool) -> bool {
        let list = self.list(spot, &|text| measured(host, text));
        if self.row(mouse, list).is_none() {
            return false;
        }
        let most = self.shown.len() - self.rows();
        self.offset = if up { self.offset.saturating_sub(1) } else { (self.offset + 1).min(most) };
        true
    }

    pub fn draw(&self, draw: &mut dyn DrawContext, at: [f32; 2], width: f32, color: u32, focused: bool, blink: bool) {
        if focused && self.marked && !self.field.text.is_empty() {
            let marked = draw.text_width(&self.field.text).min(width);
            draw.fill([at[0], at[1] - 1.0, marked, 10.0], MARKED);
        }
        self.field.draw(draw, at, width, color, focused, blink);
        // `EditBox.setSuggestion`
        let text = &self.field.text;
        let rest = self.shown.get(self.picked.get()).and_then(|s| s.strip_prefix(text.as_str()));
        if let Some(rest) = rest.filter(|_| focused && self.field.before() == *text) {
            let before = draw.text_width(text);
            if before < width {
                draw.text(rest, [at[0] + before, at[1]], 0xFF80_8080, false);
            }
        }
    }

    /// What lies over the window: the suggestions, or how to get some.
    pub fn draw_over(&self, host: &dyn ClientHost, draw: &mut dyn DrawContext, spot: Spot, mouse: [f32; 2]) {
        if self.known.is_empty() {
            let at = [spot.at[0] + spot.size[0] + 4.0, spot.at[1] - 4.0];
            if let Some(clipboard) = clipboard(host) {
                draw.item_stack(&clipboard, at, 16.0);
            }
            if inside(mouse, [at[0], at[1], 16.0, 16.0]) {
                let tip = [("", "#5391E1"), ("_1", "gray"), ("_2", "gray"), ("_3", "gray"), ("_4", "dark_gray")];
                let words = |key| host.translate(&format!("create.gui.address_box.clipboard_tip{key}")).unwrap_or_default();
                let tip = tip.map(|(key, color)| line(words(key), color, false));
                let _ = draw.gui_tooltip(&tip, mouse);
            }
            return;
        }
        if self.shown.is_empty() {
            return;
        }
        let list = self.list(spot, &|text| measured(host, text));
        if self.mouse.replace(mouse) != mouse
            && let Some(row) = self.row(mouse, list).filter(|r| *r < self.shown.len())
        {
            self.picked.set(row);
        }
        let [x, y, w, h] = list;
        let (more_above, more_below) = (self.offset > 0, self.shown.len() > self.offset + self.rows());
        for (edge, more) in [(y - 1.0, more_above), (y + h, more_below)] {
            if more_above || more_below {
                draw.fill([x, edge, w, 1.0], BACK);
            }
            for i in (0..w as usize).step_by(2).filter(|_| more) {
                draw.fill([x + i as f32, edge, 1.0, 1.0], 0xFFFF_FFFF);
            }
        }
        draw.fill(list, BACK);
        for (i, text) in self.shown.iter().enumerate().skip(self.offset).take(self.rows()) {
            let color = if i == self.picked.get() { 0xFFFF_FF00 } else { 0xFFAA_AAAA };
            draw.text(text, [x + 1.0, y + 2.0 + (i - self.offset) as f32 * ROW], color, true);
        }
    }
}

fn clipboard(host: &dyn ClientHost) -> Option<ItemStack> {
    crate::make_stack(host, crate::clipboard::ID, 1)
}

fn measured(host: &dyn ClientHost, text: &str) -> f32 {
    host.text_width(&Text::literal(text.to_owned())).unwrap_or(0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(known: &[&str], text: &str) -> AddressBox {
        AddressBox { known: known.iter().map(|s| (*s).to_owned()).collect(), ..AddressBox::new(text.into()) }
    }

    #[test]
    fn offers_what_starts_the_same() {
        let mut it = with(&["Storage", "Factory", "farm"], "old");
        it.follow(true);
        assert_eq!(it.shown.len(), 3);
        it.type_char('F');
        assert_eq!((it.text.as_str(), &it.shown[..]), ("F", &["Factory".to_owned(), "farm".to_owned()][..]));
        assert!(it.steer("key.keyboard.down"));
        assert!(it.steer("key.keyboard.tab"));
        assert_eq!(it.text, "farm");
        assert!(it.shown.is_empty() && !it.steer("key.keyboard.up"));
    }

    #[test]
    fn the_list_follows_the_choice() {
        let names: Vec<String> = (0..9).map(|i| format!("a{i}")).collect();
        let mut it = with(&names.iter().map(String::as_str).collect::<Vec<_>>(), "");
        it.follow(true);
        it.cycle(-1);
        assert_eq!((it.picked.get(), it.offset), (8, 2));
        it.cycle(1);
        assert_eq!((it.picked.get(), it.offset), (0, 0));
        it.follow(false);
        assert!(it.shown.is_empty());
        let mut it = with(&["Mine"], "");
        it.start();
        assert_eq!(it.shown, ["Mine"]);
    }
}
