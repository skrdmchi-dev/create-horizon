//! Geometry with no game calls: where the item list goes beside a screen, which of its cells
//! are clear of other mods' panels, how its pages count, and where the recipe view sits.

/// A rectangle in GUI pixels.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn from_array(a: [f32; 4]) -> Self {
        Self::new(a[0], a[1], a[2], a[3])
    }
    pub fn to_array(self) -> [f32; 4] {
        [self.x, self.y, self.w, self.h]
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn contains(&self, p: [f32; 2]) -> bool {
        p[0] >= self.x && p[0] < self.right() && p[1] >= self.y && p[1] < self.bottom()
    }
    /// The same rectangle seen in a mirror down the middle of a GUI `width` wide.
    pub fn mirrored(self, width: f32) -> Rect {
        Rect::new(width - self.x - self.w, self.y, self.w, self.h)
    }
    /// Whether the two overlap with a positive area.
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

/// The side of one cell of the item list (an 18-pixel slot holding a 16-pixel icon).
pub const CELL: f32 = 18.0;
/// The gap kept from the screen's panel and the window's edges.
pub const BORDER: f32 = 4.0;
/// The height of the page bar above the list.
pub const NAV_H: f32 = 20.0;
/// The height of the search box under the list.
pub const SEARCH_H: f32 = 18.0;
/// Fewer columns than this and the list is not shown (no room beside the screen).
pub const MIN_COLUMNS: usize = 2;

/// The overlay's three parts, as laid out beside one screen.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayLayout {
    /// The whole column the overlay may use (reported as an exclusion area).
    pub area: Rect,
    /// The page bar: previous button, page counter, next button.
    pub nav: Rect,
    pub prev_button: Rect,
    pub next_button: Rect,
    /// The search box.
    pub search: Rect,
    /// The cheat-mode button right of the search box (JEI's config button).
    pub cheat_button: Rect,
    /// The hide-items (edit mode) button, left of the cheat-mode button.
    pub edit_button: Rect,
    /// The top-left corner of every visible cell, in reading order.
    pub cells: Vec<[f32; 2]>,
}

/// Cells mirrored down the middle of a GUI `width` wide, back in reading order.
fn mirror_cells(cells: &[[f32; 2]], width: f32) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = cells.iter().map(|c| [width - c[0] - CELL, c[1]]).collect();
    out.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])));
    out
}

impl OverlayLayout {
    /// The layout made for the right of a mirrored screen, put on the left (the list-on-the-left
    /// setting): every part mirrored, the page buttons kept previous-left, next-right.
    pub fn mirrored(&self, width: f32) -> Self {
        Self {
            area: self.area.mirrored(width),
            nav: self.nav.mirrored(width),
            prev_button: self.next_button.mirrored(width),
            next_button: self.prev_button.mirrored(width),
            search: self.search.mirrored(width),
            cheat_button: self.cheat_button.mirrored(width),
            edit_button: self.edit_button.mirrored(width),
            cells: mirror_cells(&self.cells, width),
        }
    }
}

/// Lays the item list out to the right of `panel` (the screen's container rect) on a GUI of
/// `gui` size, skipping cells that touch any of `exclusions` (the recipe book, the active
/// effects, other mods' panels). None when the space is too narrow.
pub fn overlay(gui: [f32; 2], panel: Rect, exclusions: &[Rect]) -> Option<OverlayLayout> {
    overlay_with(gui, panel, exclusions, usize::MAX, usize::MAX)
}

/// 0.4.0: `overlay` with JEI's `maxColumns` and `maxRows`: the grid is at most that big and,
/// as JEI's default (right alignment, shrink to fit), the whole overlay hugs the window's
/// right edge at the grid's width.
pub fn overlay_with(gui: [f32; 2], panel: Rect, exclusions: &[Rect], max_columns: usize, max_rows: usize) -> Option<OverlayLayout> {
    let room_left = (panel.right() + BORDER).max(BORDER);
    let right = gui[0] - BORDER;
    let room = right - room_left;
    let columns = ((room / CELL).floor().max(0.0) as usize).min(max_columns.max(MIN_COLUMNS));
    if columns < MIN_COLUMNS {
        return None;
    }
    // The search bar and its button need room for two cells at least.
    let width = (columns as f32 * CELL).max(2.0 * SEARCH_H + 2.0 * CELL).min(room);
    let left = right - width;
    let area = Rect::new(left, BORDER, width, gui[1] - 2.0 * BORDER);
    let nav = Rect::new(left, BORDER, width, NAV_H);
    let prev_button = Rect::new(left, BORDER, NAV_H, NAV_H);
    let next_button = Rect::new(right - NAV_H, BORDER, NAV_H, NAV_H);
    // 0.4.0: as JEI, the search bar takes the row but for the config button.
    let search = Rect::new(left, gui[1] - BORDER - SEARCH_H, width - (SEARCH_H + 2.0), SEARCH_H);
    let cheat_button = Rect::new(right - SEARCH_H, search.y, SEARCH_H, SEARCH_H);
    let edit_button = Rect::new(right - 2.0 * SEARCH_H - 2.0, search.y, SEARCH_H, SEARCH_H);
    let list_top = nav.bottom() + 2.0;
    let list_bottom = (search.y - 2.0).min(list_top + max_rows.min(1000) as f32 * CELL);
    let cells = grid(left, width, columns, list_top, list_bottom, exclusions);
    Some(OverlayLayout { area, nav, prev_button, next_button, search, cheat_button, edit_button, cells })
}

/// The cells of a grid of `columns` centred in a column at `left`, `width` wide, from `top`
/// to `bottom`, leaving out those touching `exclusions`.
fn grid(left: f32, width: f32, columns: usize, top: f32, bottom: f32, exclusions: &[Rect]) -> Vec<[f32; 2]> {
    let rows = ((bottom - top) / CELL).floor().max(0.0) as usize;
    // Centre the grid in the column, as JEI does.
    let grid_w = columns as f32 * CELL;
    let x0 = left + ((width - grid_w) / 2.0).floor();
    let mut cells = Vec::with_capacity(rows * columns);
    for r in 0..rows {
        for c in 0..columns {
            let cell = Rect::new(x0 + c as f32 * CELL, top + r as f32 * CELL, CELL, CELL);
            if !exclusions.iter().any(|e| e.intersects(&cell)) {
                cells.push([cell.x, cell.y]);
            }
        }
    }
    cells
}

/// The bookmark panel's parts, left of the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct BookmarkLayout {
    /// The whole column (reported as an exclusion area).
    pub area: Rect,
    pub nav: Rect,
    pub prev_button: Rect,
    pub next_button: Rect,
    pub cells: Vec<[f32; 2]>,
}

impl BookmarkLayout {
    /// As `OverlayLayout::mirrored`: the bookmarks on the right.
    pub fn mirrored(&self, width: f32) -> Self {
        Self {
            area: self.area.mirrored(width),
            nav: self.nav.mirrored(width),
            prev_button: self.next_button.mirrored(width),
            next_button: self.prev_button.mirrored(width),
            cells: mirror_cells(&self.cells, width),
        }
    }
}

/// Lays the bookmark list out to the left of `panel`, from the top of the window to its
/// bottom, skipping cells under `exclusions` (the recipe book, effects, other mods). Its width
/// is what the bookmarks need, up to the room there is: `count` bookmarks fill columns from
/// the right (the side next to the screen) as rows allow. None when there is no room or
/// nothing to show.
pub fn bookmark_overlay(gui: [f32; 2], panel: Rect, exclusions: &[Rect], count: usize) -> Option<BookmarkLayout> {
    if count == 0 {
        return None;
    }
    let right = panel.x - BORDER;
    let room = right - BORDER;
    let max_columns = (room / CELL).floor().max(0.0) as usize;
    if max_columns < MIN_COLUMNS {
        return None;
    }
    let top = BORDER + NAV_H + 2.0;
    // 0.4.0: the bottom row is JEI's bookmark button's.
    let bottom = gui[1] - BORDER - SEARCH_H - 2.0;
    let rows = ((bottom - top) / CELL).floor().max(1.0) as usize;
    let _ = rows;
    // 0.3.1: as JEI, the list takes all the room left of the screen whatever the count, its
    // page bar from the screen's edge to the inventory with the counter in the middle.
    let columns = max_columns;
    let width = room;
    let left = right - width;
    let area = Rect::new(left, BORDER, width, gui[1] - 2.0 * BORDER);
    let nav = Rect::new(left, BORDER, width, NAV_H);
    let prev_button = Rect::new(left, BORDER, NAV_H, NAV_H);
    let next_button = Rect::new(right - NAV_H, BORDER, NAV_H, NAV_H);
    let cells = grid(left, width, columns, top, bottom, exclusions);
    Some(BookmarkLayout { area, nav, prev_button, next_button, cells })
}

/// 0.4.0: JEI's bookmark button (show or hide the bookmarks), bottom left of the window, on
/// the search bar's row. None when there is no room left of the screen.
pub fn bookmark_button(gui: [f32; 2], panel: Rect) -> Option<Rect> {
    if panel.x - BORDER < BORDER + SEARCH_H {
        return None;
    }
    Some(Rect::new(BORDER, gui[1] - BORDER - SEARCH_H, SEARCH_H, SEARCH_H))
}

/// 0.4.2: the vanilla recipe book's tab buttons (35x27, 30 px left of the book's panel:
/// `RecipeBookComponent.initVisuals`, `xOffset - 30`), which the host leaves out of the screen's
/// exclusion areas. Room this wide is added to the left of every area that sits left of the
/// screen's panel `panel` beside it (the book), as far as the window's edge.
pub const BOOK_TABS: f32 = 32.0;

pub fn with_book_tabs(areas: &[Rect], panel: Rect) -> Vec<Rect> {
    areas
        .iter()
        .map(|a| {
            let left_of_panel = a.right() <= panel.x + 1.0 && a.right() >= panel.x - 8.0;
            let beside = a.y < panel.bottom() && panel.y < a.bottom();
            if left_of_panel && beside && a.w >= 100.0 {
                let x = (a.x - BOOK_TABS).max(0.0);
                Rect::new(x, a.y, a.right() - x, a.h)
            } else {
                *a
            }
        })
        .collect()
}

/// 0.4.2: the box round a list's cells and its page bar: where it really draws.
pub fn occupied(cells: &[[f32; 2]], nav: Rect) -> Option<Rect> {
    let mut r = nav;
    for c in cells {
        let x0 = r.x.min(c[0]);
        let y0 = r.y.min(c[1]);
        let x1 = r.right().max(c[0] + CELL);
        let y1 = r.bottom().max(c[1] + CELL);
        r = Rect::new(x0, y0, x1 - x0, y1 - y0);
    }
    (r.w > 0.0 && r.h > 0.0).then_some(r)
}

/// How many pages `total` entries make at `per_page` a page (at least one).
pub fn page_count(total: usize, per_page: usize) -> usize {
    if per_page == 0 {
        return 1;
    }
    total.div_ceil(per_page).max(1)
}

/// `page` moved by `delta`, wrapping round as JEI's page buttons do.
pub fn step_page(page: usize, delta: isize, pages: usize) -> usize {
    let pages = pages.max(1) as isize;
    ((page as isize + delta).rem_euclid(pages)) as usize
}

/// The index range of `page`'s entries.
pub fn page_range(page: usize, per_page: usize, total: usize) -> std::ops::Range<usize> {
    let start = (page * per_page).min(total);
    start..(start + per_page).min(total)
}

/// The recipe view's frame, centred on the GUI.
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeFrame {
    /// The background panel.
    pub panel: Rect,
    /// Where the category tabs sit, above the panel.
    pub tabs: Rect,
    /// Category title bar with its two arrow buttons.
    pub prev_category: Rect,
    pub next_category: Rect,
    /// Page bar with its two arrow buttons.
    pub prev_page: Rect,
    pub next_page: Rect,
    /// Where the recipes are stacked.
    pub body: Rect,
    /// A line at the panel's foot: what was looked up.
    pub foot: Rect,
}

pub const TAB: f32 = 24.0;
pub const FRAME_W: f32 = 176.0;
const ARROW_BTN: f32 = 13.0;
const FOOT_H: f32 = 10.0;

/// Places the recipe view on a GUI of `gui` size: tabs on top, then the panel down to the
/// bottom margin, at most `max_h` tall.
pub fn recipe_frame(gui: [f32; 2], max_h: f32) -> RecipeFrame {
    let w = FRAME_W;
    let h = (gui[1] - 2.0 * BORDER - TAB + 2.0).min(max_h).max(80.0);
    let x = ((gui[0] - w) / 2.0).floor();
    let total_h = TAB - 2.0 + h;
    let top = ((gui[1] - total_h) / 2.0).floor().max(BORDER);
    let tabs = Rect::new(x, top, w, TAB);
    let panel = Rect::new(x, top + TAB - 2.0, w, h);
    let title_y = panel.y + 5.0;
    let page_y = panel.y + 21.0;
    RecipeFrame {
        panel,
        tabs,
        prev_category: Rect::new(panel.x + 5.0, title_y, ARROW_BTN, ARROW_BTN),
        next_category: Rect::new(panel.right() - 5.0 - ARROW_BTN, title_y, ARROW_BTN, ARROW_BTN),
        prev_page: Rect::new(panel.x + 5.0, page_y, ARROW_BTN, ARROW_BTN),
        next_page: Rect::new(panel.right() - 5.0 - ARROW_BTN, page_y, ARROW_BTN, ARROW_BTN),
        body: Rect::new(panel.x + 6.0, page_y + ARROW_BTN + 6.0, w - 12.0, panel.bottom() - (page_y + ARROW_BTN + 6.0) - 6.0 - FOOT_H),
        foot: Rect::new(panel.x + 6.0, panel.bottom() - 5.0 - FOOT_H, w - 12.0, FOOT_H),
    }
}

/// How many recipes of height `recipe_h` fit in `body_h`, `gap` apart (at least one).
pub fn recipes_per_page(body_h: f32, recipe_h: f32, gap: f32) -> usize {
    (((body_h + gap) / (recipe_h + gap)).floor() as usize).max(1)
}

/// The first tab shown so that `selected` is visible among `visible` tabs of `count`.
pub fn tab_window(selected: usize, count: usize, visible: usize) -> usize {
    if count <= visible || visible == 0 {
        return 0;
    }
    let half = visible / 2;
    selected.saturating_sub(half).min(count - visible)
}


/// A nine-slice sprite drawn into `dst`: the `(source, destination)` rectangles of its nine
/// parts, the corners kept, the edges and middle stretched. `size` is the texture's
/// `[width, height]`, `border` its `[left, right, top, bottom]` (from the sprite's `.mcmeta`).
pub fn nine_slice(size: [f32; 2], border: [f32; 4], dst: Rect) -> Vec<([f32; 4], [f32; 4])> {
    let [tw, th] = size;
    let [l, r, t, b] = border;
    // A destination smaller than the borders squeezes them.
    let l2 = l.min(dst.w / 2.0);
    let r2 = r.min(dst.w / 2.0);
    let t2 = t.min(dst.h / 2.0);
    let b2 = b.min(dst.h / 2.0);
    let sx = [0.0, l, tw - r, tw];
    let sy = [0.0, t, th - b, th];
    let dx = [dst.x, dst.x + l2, dst.right() - r2, dst.right()];
    let dy = [dst.y, dst.y + t2, dst.bottom() - b2, dst.bottom()];
    let mut out = Vec::with_capacity(9);
    for j in 0..3 {
        for i in 0..3 {
            let d = [dx[i], dy[j], dx[i + 1] - dx[i], dy[j + 1] - dy[j]];
            if d[2] <= 0.0 || d[3] <= 0.0 {
                continue;
            }
            out.push(([sx[i], sy[j], sx[i + 1] - sx[i], sy[j + 1] - sy[j]], d));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_fills_the_space_right_of_the_panel() {
        // A 176x166 inventory centred on a 427x240 GUI (1280x720 at scale 3).
        let panel = Rect::new(125.0, 37.0, 176.0, 166.0);
        let l = overlay([427.0, 240.0], panel, &[]).unwrap();
        // 0.4.0: as JEI (shrink to fit, right aligned), 6 columns of 18 hug the right edge.
        assert_eq!(l.area.x, 315.0);
        assert_eq!(l.cells[0], [315.0, 26.0]);
        assert_eq!(l.cells[5], [405.0, 26.0]);
        assert_eq!(l.cells[6], [315.0, 44.0]);
        // Rows between the page bar (ends 24, +2) and the search box (starts 218, -2): 190/18 = 10.
        assert_eq!(l.cells.len(), 60);
        // The search box leaves room for the cheat-mode button at its right.
        assert_eq!(l.search, Rect::new(315.0, 218.0, 88.0, 18.0));
        assert_eq!(l.cheat_button, Rect::new(405.0, 218.0, 18.0, 18.0));
        assert_eq!(l.edit_button, Rect::new(385.0, 218.0, 18.0, 18.0));
        // Mirrored for the list-on-the-left setting: the same parts, on the left, page buttons in order.
        let m = l.mirrored(427.0);
        assert_eq!(m.area.x, 427.0 - l.area.right());
        assert!(m.prev_button.x < m.next_button.x);
        assert_eq!(m.cells.len(), l.cells.len());
        assert!(m.cells[0][0] < m.cells[1][0] && m.cells[0][1] == m.cells[1][1], "reading order");
        assert_eq!(Rect::new(10.0, 5.0, 20.0, 3.0).mirrored(100.0), Rect::new(70.0, 5.0, 20.0, 3.0));
        assert!(overlay([427.0, 240.0], Rect::new(100.0, 0.0, 300.0, 240.0), &[]).is_none());
    }

    #[test]
    fn overlay_skips_cells_under_exclusion_areas() {
        let panel = Rect::new(125.0, 37.0, 176.0, 166.0);
        let free = overlay([427.0, 240.0], panel, &[]).unwrap().cells;
        // Another mod's 20x40 panel over the list's top-left corner.
        let blocked = overlay([427.0, 240.0], panel, &[Rect::new(305.0, 20.0, 20.0, 40.0)]).unwrap();
        // It reaches x 325 (columns at 315 and 333 → only the first) and y 60 (rows 26, 44).
        assert_eq!(blocked.cells.len(), free.len() - 2);
        assert!(!blocked.cells.contains(&[315.0, 26.0]));
        assert!(!blocked.cells.contains(&[315.0, 44.0]));
        assert!(blocked.cells.contains(&[315.0, 62.0]));
        assert!(blocked.cells.contains(&[333.0, 26.0]));
    }

    #[test]
    fn bookmarks_sit_left_of_the_panel_and_avoid_exclusions() {
        let panel = Rect::new(125.0, 37.0, 176.0, 166.0);
        assert!(bookmark_overlay([427.0, 240.0], panel, &[], 0).is_none(), "nothing bookmarked, no panel");
        // 0.3.1: even 3 bookmarks take all the room, as JEI: (121-4)/18 = 6 columns of 10 rows (0.4.0: the bottom row is the bookmark button's).
        let l = bookmark_overlay([427.0, 240.0], panel, &[], 3).unwrap();
        assert_eq!(l.area.right(), 121.0);
        assert_eq!(l.area.w, 117.0);
        assert_eq!(l.prev_button.x, 4.0, "page bar from the screen's edge");
        assert_eq!(l.cells[0][1], 26.0, "first row under the page bar");
        assert_eq!(l.cells.len(), 60);
        let wide = bookmark_overlay([427.0, 240.0], panel, &[], 40).unwrap();
        assert_eq!(wide.cells.len(), 60);
        assert!(wide.cells.iter().all(|c| c[0] >= BORDER && c[0] + CELL <= 121.0 + 0.01));
        // 1000 bookmarks use all the room: (121-4)/18 = 6 columns.
        assert_eq!(bookmark_overlay([427.0, 240.0], panel, &[], 1000).unwrap().cells.len(), 60);
        // The recipe book's 147-wide panel left of the screen covers its rows.
        let book = Rect::new(0.0, 37.0, 124.0, 166.0);
        let blocked = bookmark_overlay([427.0, 240.0], panel, &[book], 3).unwrap();
        assert!(blocked.cells.iter().all(|c| !book.intersects(&Rect::new(c[0], c[1], CELL, CELL))));
        assert!(blocked.cells.len() < 60);
        // No room left of a wide screen.
        assert!(bookmark_overlay([427.0, 240.0], Rect::new(20.0, 0.0, 380.0, 240.0), &[], 5).is_none());
    }

    #[test]
    fn the_recipe_books_tabs_are_kept_clear() {
        // 0.4.2: the book open: the inventory moved right, the book's 147x166 panel left of it.
        let panel = Rect::new(201.0, 37.0, 176.0, 166.0);
        let book = Rect::new(54.0, 37.0, 147.0, 166.0);
        let effects = Rect::new(379.0, 37.0, 40.0, 100.0);
        let grown = with_book_tabs(&[book, effects], panel);
        assert_eq!(grown[0], Rect::new(22.0, 37.0, 179.0, 166.0), "30 px of tabs (35 wide) plus a margin");
        assert_eq!(grown[1], effects, "other areas stay as they are");
        // No bookmark cell may sit on a tab: tabs are at book.x - 30 .. book.x + 5.
        let l = bookmark_overlay([427.0, 240.0], panel, &grown, 3).unwrap();
        let tab = Rect::new(book.x - 30.0, book.y + 3.0, 35.0, 27.0);
        assert!(l.cells.iter().all(|c| !tab.intersects(&Rect::new(c[0], c[1], CELL, CELL))));
        assert!(l.cells.iter().all(|c| !book.intersects(&Rect::new(c[0], c[1], CELL, CELL))));
        // A small panel left of the screen (not the book) is not grown.
        let small = Rect::new(150.0, 40.0, 40.0, 40.0);
        assert_eq!(with_book_tabs(&[small], panel)[0], small);
    }

    #[test]
    fn occupied_boxes_cells_and_bar() {
        let nav = Rect::new(4.0, 4.0, 40.0, 20.0);
        assert_eq!(occupied(&[], nav), Some(nav));
        let r = occupied(&[[4.0, 26.0], [22.0, 44.0]], nav).unwrap();
        assert_eq!(r, Rect::new(4.0, 4.0, 40.0, 58.0));
        assert!(!r.contains([10.0, 100.0]));
    }

    #[test]
    fn pagination_counts_and_wraps() {
        assert_eq!(page_count(0, 60), 1);
        assert_eq!(page_count(60, 60), 1);
        assert_eq!(page_count(61, 60), 2);
        assert_eq!(page_count(5, 0), 1);
        assert_eq!(step_page(0, -1, 3), 2);
        assert_eq!(step_page(2, 1, 3), 0);
        assert_eq!(step_page(1, 1, 3), 2);
        assert_eq!(page_range(1, 60, 100), 60..100);
        assert_eq!(page_range(5, 60, 100), 100..100);
    }

    #[test]
    fn recipe_frame_and_pages() {
        let f = recipe_frame([427.0, 240.0], 1000.0);
        assert_eq!(f.panel.w, FRAME_W);
        assert_eq!(f.panel.x, 125.0);
        assert!(f.panel.bottom() <= 240.0 - BORDER + 0.01);
        assert!(f.body.y > f.prev_page.bottom());
        assert!(f.body.bottom() <= f.foot.y && f.foot.bottom() < f.panel.bottom(), "the foot line sits inside the panel, under the recipes");
        // A 54-tall crafting recipe: body of 171 holds (171+6)/(54+6) = 2.
        assert_eq!(recipes_per_page(171.0, 54.0, 6.0), 2);
        assert_eq!(recipes_per_page(10.0, 54.0, 6.0), 1);
        assert_eq!(tab_window(0, 10, 7), 0);
        assert_eq!(tab_window(5, 10, 7), 2);
        assert_eq!(tab_window(9, 10, 7), 3);
        assert_eq!(tab_window(3, 4, 7), 0);
    }

    #[test]
    fn nine_slice_keeps_corners_and_stretches_the_middle() {
        let parts = nine_slice([20.0, 20.0], [6.0, 6.0, 6.0, 6.0], Rect::new(10.0, 10.0, 100.0, 18.0));
        assert_eq!(parts.len(), 9);
        assert_eq!(parts[0], ([0.0, 0.0, 6.0, 6.0], [10.0, 10.0, 6.0, 6.0]));
        // Middle: texture 6..14 stretched over 16..104 by 7..21.
        assert_eq!(parts[4], ([6.0, 6.0, 8.0, 8.0], [16.0, 16.0, 88.0, 6.0]));
        assert_eq!(parts[8], ([14.0, 14.0, 6.0, 6.0], [104.0, 22.0, 6.0, 6.0]));
        // Too small for its borders: the corners share the space, the middle disappears.
        let tiny = nine_slice([20.0, 20.0], [6.0, 6.0, 6.0, 6.0], Rect::new(0.0, 0.0, 8.0, 8.0));
        assert_eq!(tiny.len(), 4);
    }
}
