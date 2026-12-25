//! 0.4.1: the recipe screen's geometry, as JEI 26.3 lays it out (`RecipesGui`,
//! `RecipeGuiSizing`, `RecipeGuiGrid`, `RecipeGuiTabs`, `CraftingStations`,
//! `RecipeOptionButtons`, `RecipeLayout` and `RecipeLayoutWithButtons`), in GUI pixels.
//!
//! Pure arithmetic (no host), so it is tested here. Java's integer division truncates, so every
//! division here does too ([`idiv`]).

use crate::jei::layout::Rect;

/// A category tab (`RecipeGuiTab`): 24x24.
pub const TAB: f32 = 24.0;
/// The arrow buttons of the title and page bars, and a recipe's side buttons: 13x13.
pub const BTN: f32 = 13.0;
/// The padding of a recipe's own background (`single_recipe_background`) round the category.
pub const BORDER: f32 = 4.0;
/// `recipeGuiWidth` / `recipeGuiHeight` / `maxRecipeGuiColumns` defaults and minimums.
pub const MIN_WIDTH: f32 = 198.0;
pub const MIN_HEIGHT: f32 = 175.0;
pub const DEFAULT_HEIGHT: f32 = 350.0;
pub const DEFAULT_COLUMNS: usize = 2;
/// The two recipe sorting buttons (bookmarked first, craftable first) of `RecipeOptionButtons`.
pub const OPTION_BUTTONS: usize = 2;

/// Java's `int / int`.
pub fn idiv(a: f32, b: f32) -> f32 {
    if b == 0.0 { 0.0 } else { (a / b).trunc() }
}

fn div_ceil(a: usize, b: usize) -> usize {
    if b == 0 { 0 } else { a.div_ceil(b) }
}

/// Rows and columns of recipes on a page (`RecipeGuiGrid.calculate`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub rows: usize,
    pub cols: usize,
}

impl Grid {
    /// `area`: the recipe area's size; `size`: one recipe with its border; `total_w`: with its
    /// side buttons.
    pub fn calculate(area: [f32; 2], size: [f32; 2], total_w: f32, max_cols: usize) -> Grid {
        let rows = (idiv(area[1] + 4.0, size[1] + 4.0) as i64).max(1) as usize;
        let cols = (idiv(area[0] + 4.0, total_w + 4.0) as i64).clamp(1, max_cols.max(1) as i64) as usize;
        Grid { rows, cols }
    }
    pub fn per_page(&self) -> usize {
        self.rows * self.cols
    }
    /// Where recipe `i` of the page goes (`getRecipeArea`): the top-left of its border.
    pub fn recipe_at(&self, i: usize, area: Rect, size: [f32; 2], total_w: f32) -> [f32; 2] {
        let cols = self.cols.max(1) as f32;
        let col_w = idiv(area.w - (cols - 1.0) * 4.0, cols);
        let c = (i % self.cols.max(1)) as f32;
        let r = (i / self.cols.max(1)) as f32;
        let col_x = area.x + c * (col_w + 4.0);
        let buttons = total_w - size[0];
        let x = if col_w > size[0] + 2.0 * buttons { col_x + idiv(col_w - size[0], 2.0) } else { col_x + idiv(col_w - total_w, 2.0) };
        let h = area.h.max(size[1]);
        let rows = self.rows as f32;
        let spacing = idiv(h - rows * size[1], rows + 1.0);
        let y = area.y + spacing + r * (size[1] + spacing);
        [x, y]
    }
}

/// Side button `i` of a recipe whose category is `cw` x `ch` (`RecipeLayout.getSideButtonArea`):
/// its offset from the category's origin. Button 0 sits right of the bottom-right corner, the
/// next ones stack up, then go on in another column.
pub fn side_button(i: usize, cw: f32, ch: f32) -> [f32; 2] {
    let mut x = cw + BORDER + 2.0;
    let mut y = ch + BORDER - BTN;
    if i > 0 {
        let per_col = (idiv(ch + 2.0 * BORDER + 2.0, BTN + 2.0) as usize).max(1);
        let col = (i / per_col) as f32;
        let row = (i % per_col) as f32;
        x += col * (BTN + 2.0);
        y -= row * (BTN + 2.0);
    }
    [x, y]
}

/// A recipe's width with its border and `buttons` side buttons (`totalWidth`).
pub fn total_width(cw: f32, ch: f32, buttons: usize) -> f32 {
    let mut right = cw + BORDER;
    for i in 0..buttons {
        right = right.max(side_button(i, cw, ch)[0] + BTN);
    }
    BORDER + right
}

/// The crafting stations' tab left of the panel (`CraftingStations.calculateLayout`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stations {
    pub rect: Rect,
    pub per_col: usize,
}

impl Stations {
    /// Slot `i`'s 16x16 icon corner.
    pub fn slot(&self, i: usize) -> [f32; 2] {
        let per = self.per_col.max(1);
        let col = (i / per) as f32;
        let row = (i % per) as f32;
        [self.rect.x + 5.0 + col * 16.0 + 1.0, self.rect.y + 5.0 + row * 16.0 + 1.0]
    }
}

pub fn stations(count: usize, area: Rect, options_h: f32) -> Option<Stations> {
    if count == 0 {
        return None;
    }
    let avail = area.h - options_h - 8.0;
    let per = (idiv(avail - 12.0, 16.0) as i64).max(1) as usize;
    let cols = div_ceil(count, per);
    let per = div_ceil(count, cols);
    let w = 12.0 + cols as f32 * 16.0;
    let h = 12.0 + per as f32 * 16.0;
    Some(Stations { rect: Rect::new(area.x - w + 6.0, area.y, w, h), per_col: per })
}

/// The sorting buttons' tab, bottom left of the panel (`RecipeOptionButtons.updateLayout`).
pub fn options_tab(area: Rect) -> Rect {
    let h = 12.0 + OPTION_BUTTONS as f32 * 16.0;
    Rect::new(area.x - 28.0 + 6.0, area.bottom() - h, 28.0, h)
}

/// Option button `i` in the tab.
pub fn option_button(tab: Rect, i: usize) -> Rect {
    Rect::new(tab.x + 6.0, tab.y + 5.0 + i as f32 * 16.0 + 1.0, 16.0, 16.0)
}

/// The whole screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Geom {
    /// The panel (`area`, after it widened for wide recipes).
    pub area: Rect,
    /// The panel as the settings ask for it (`idealArea`): the bars and tabs follow it.
    pub ideal: Rect,
    pub prev_category: Rect,
    pub next_category: Rect,
    pub prev_page: Rect,
    pub next_page: Rect,
    /// Where the category title is centred.
    pub title: Rect,
    /// Where the recipes go.
    pub layouts: Rect,
    pub grid: Grid,
    /// One recipe with its border.
    pub size: [f32; 2],
    pub total_w: f32,
    /// The tabs row (only the tabs of a page), how many a page holds, how many pages.
    pub tabs: Rect,
    pub tabs_per_page: usize,
    pub tab_pages: usize,
    /// The row above the tabs with the tab pages' arrows (used when `tab_pages > 1`).
    pub tab_nav: Rect,
    pub stations: Option<Stations>,
    pub options: Rect,
}

pub struct Inputs {
    pub gui: [f32; 2],
    /// Settings: `recipeGuiWidth`, `recipeGuiHeight`, `maxRecipeGuiColumns`.
    pub width: f32,
    pub max_height: f32,
    pub max_cols: usize,
    /// The selected category's size, and the side buttons its recipes show.
    pub cat: [f32; 2],
    pub buttons: usize,
    pub categories: usize,
    pub stations: usize,
}

pub fn compute(i: &Inputs) -> Geom {
    let [sw, sh] = i.gui;
    // Room on the left for the stations' tab and the options' tab (`getLeftSideExtraWidth`).
    let y_size_guess = (sh - 58.0).max(MIN_HEIGHT).min(i.max_height.max(MIN_HEIGHT));
    let options_w = 28.0 - 6.0;
    let st_guess = stations(i.stations, Rect::new(0.0, 0.0, 0.0, y_size_guess), 12.0 + OPTION_BUTTONS as f32 * 16.0);
    let left_extra = st_guess.map_or(options_w, |s| (s.rect.w - 6.0).max(options_w));
    let max_w = MIN_WIDTH.max(sw - 2.0 * left_extra.max(6.0));
    let w = i.width.clamp(MIN_WIDTH, max_w).floor();
    // `RecipeGuiSizing.calculateInitialSize`: the search bar is not centred here (58).
    let mut y_size = (sh - 58.0).max(MIN_HEIGHT);
    let mut extra = 0.0;
    let max_h = i.max_height.max(MIN_HEIGHT);
    if y_size > max_h {
        extra = y_size - max_h;
        y_size = max_h;
    }
    let x = idiv(sw - w, 2.0);
    let y = 45.0 + idiv(extra, 2.0);
    let ideal = Rect::new(x, y, w, y_size);

    // `updateNavigation`.
    let right_x = x + w - 6.0 - BTN;
    let left_x = x + 6.0;
    let title_h = 9.0 + 6.0;
    let cat_y = y + title_h - BTN + 2.0;
    let page_y = cat_y + BTN + 2.0;
    let header = page_y + BTN - y;
    let prev_category = Rect::new(left_x, cat_y, BTN, BTN);
    let next_category = Rect::new(right_x, cat_y, BTN, BTN);
    let prev_page = Rect::new(left_x, page_y, BTN, BTN);
    let next_page = Rect::new(right_x, page_y, BTN, BTN);
    let title = Rect::new(left_x + BTN + 14.0, cat_y, (right_x + BTN - 14.0 - BTN) - (left_x + BTN + 14.0), BTN);

    let size = [i.cat[0] + 2.0 * BORDER, i.cat[1] + 2.0 * BORDER];
    let total_w = total_width(i.cat[0], i.cat[1], i.buttons);
    let layouts_of = |a: Rect| Rect::new(a.x + 6.0, a.y + header + 2.0, a.w - 12.0, a.h - (header + 6.0 + 2.0));
    let ideal_layouts = layouts_of(ideal);
    let grid = Grid::calculate([ideal_layouts.w, ideal_layouts.h], size, total_w, i.max_cols);
    // `calculateAreaToFitLayouts`: as wide as one recipe needs, centred on the screen.
    let aw = (w - 12.0).max(total_w) + 12.0;
    let area = Rect::new(idiv(sw - aw, 2.0), y, aw, y_size);
    let layouts = layouts_of(area);
    let options = options_tab(area);
    let stations = stations(i.stations, area, options.h);

    // `RecipeGuiTabs.initLayout`.
    let tab_row = Rect::new(x + 2.0, y - 21.0, w - 4.0, TAB);
    let per = (idiv(tab_row.w, TAB) as usize).min(i.categories).max(1);
    let tabs = Rect::new(tab_row.x, tab_row.y, per as f32 * TAB, TAB);
    let tab_pages = div_ceil(i.categories, per).max(1);
    let tab_nav = Rect::new(tab_row.x, tab_row.y - 22.0, tab_row.w, 20.0);

    Geom {
        area,
        ideal,
        prev_category,
        next_category,
        prev_page,
        next_page,
        title,
        layouts,
        grid,
        size,
        total_w,
        tabs,
        tabs_per_page: per,
        tab_pages,
        tab_nav,
        stations,
        options,
    }
}

/// The tab page that holds the selected tab.
pub fn tab_page_of(selected: usize, per_page: usize) -> usize {
    selected / per_page.max(1)
}

/// Every rectangle the screen covers (for other mods and for input).
pub fn covered(g: &Geom, show_tab_nav: bool) -> Vec<Rect> {
    let mut out = vec![g.area, g.tabs, g.options];
    if show_tab_nav {
        out.push(g.tab_nav);
    }
    if let Some(s) = g.stations {
        out.push(s.rect);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crafting(gui: [f32; 2], cats: usize) -> Geom {
        compute(&Inputs { gui, width: 198.0, max_height: 350.0, max_cols: 2, cat: [116.0, 54.0], buttons: 2, categories: cats, stations: 1 })
    }

    #[test]
    fn default_window_is_198_wide_and_centred() {
        let g = crafting([427.0, 240.0], 5);
        assert_eq!(g.ideal.w, 198.0);
        assert_eq!(g.ideal.x, 114.0);
        assert_eq!(g.ideal.y, 45.0);
        // 240 - 58 = 182 high.
        assert_eq!(g.ideal.h, 182.0);
        assert_eq!(g.prev_category, Rect::new(120.0, 49.0, 13.0, 13.0));
        assert_eq!(g.next_page, Rect::new(114.0 + 198.0 - 19.0, 64.0, 13.0, 13.0));
        // Header 32: recipes start 34 below the top.
        assert_eq!(g.layouts.y, 79.0);
        assert_eq!(g.layouts.h, 182.0 - 40.0);
    }

    #[test]
    fn crafting_recipes_two_a_page_in_one_column() {
        let g = crafting([427.0, 240.0], 5);
        // 116+8 wide with its border, 139 with the buttons; 62 high.
        assert_eq!(g.total_w, 139.0);
        assert_eq!(g.size, [124.0, 62.0]);
        assert_eq!(g.grid, Grid { rows: 2, cols: 1 });
    }

    #[test]
    fn tall_screens_cap_at_350_and_move_down_by_half_the_rest() {
        let g = crafting([600.0, 500.0], 5);
        assert_eq!(g.ideal.h, 350.0);
        assert_eq!(g.ideal.y, 45.0 + 46.0);
    }

    #[test]
    fn side_buttons_stack_upwards() {
        assert_eq!(side_button(0, 116.0, 54.0), [122.0, 45.0]);
        assert_eq!(side_button(1, 116.0, 54.0), [122.0, 30.0]);
        // A short recipe (18 high): one button a column, the second goes right.
        assert_eq!(side_button(1, 82.0, 18.0), [88.0 + 15.0, 9.0]);
    }

    #[test]
    fn tabs_page_when_they_do_not_fit() {
        let g = crafting([427.0, 240.0], 12);
        assert_eq!(g.tabs_per_page, 8);
        assert_eq!(g.tab_pages, 2);
        assert_eq!(g.tabs.y, 45.0 - 21.0);
        assert_eq!(tab_page_of(9, 8), 1);
    }

    #[test]
    fn stations_sit_left_of_the_panel() {
        let g = crafting([427.0, 240.0], 5);
        let s = g.stations.expect("one station");
        assert_eq!(s.rect.w, 28.0);
        assert_eq!(s.rect.x, g.area.x - 22.0);
        assert_eq!(s.slot(0), [s.rect.x + 6.0, s.rect.y + 6.0]);
        assert_eq!(g.options.bottom(), g.area.bottom());
    }

    #[test]
    fn odd_sizes_never_divide_by_zero() {
        // 0.4.2: tiny and huge windows, no categories, no stations, a zero-sized category.
        for gui in [[0.0, 0.0], [100.0, 80.0], [427.0, 240.0], [3000.0, 2000.0]] {
            for cats in [0, 1, 40] {
                for cat in [[0.0, 0.0], [142.0, 110.0], [500.0, 18.0]] {
                    let g = compute(&Inputs { gui, width: 198.0, max_height: 350.0, max_cols: 2, cat, buttons: 2, categories: cats, stations: 0 });
                    assert!(g.grid.rows >= 1 && g.grid.cols >= 1);
                    assert!(g.tabs_per_page >= 1 && g.tab_pages >= 1);
                    let at = g.grid.recipe_at(g.grid.per_page() - 1, g.layouts, g.size, g.total_w);
                    assert!(at[0].is_finite() && at[1].is_finite());
                    assert!(g.area.h >= MIN_HEIGHT);
                }
            }
        }
    }

    #[test]
    fn grid_centres_a_recipe_in_its_column() {
        let grid = Grid { rows: 2, cols: 1 };
        let area = Rect::new(120.0, 79.0, 186.0, 142.0);
        let at = grid.recipe_at(0, area, [124.0, 62.0], 139.0);
        // 186 > 124 + 2*15: centred on the recipe without buttons.
        assert_eq!(at[0], 120.0 + 31.0);
        // (142 - 124) / 3 = 6 spacing.
        assert_eq!(at[1], 85.0);
        assert_eq!(grid.recipe_at(1, area, [124.0, 62.0], 139.0)[1], 85.0 + 68.0);
    }
}
