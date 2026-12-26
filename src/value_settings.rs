use mod_api::{DrawContext, ScreenView, WorldDepth, WorldDrawContext, WorldQuad};

use crate::engine::kinetics::{Axis, Pos};
use crate::engine::mechanical_arm::SelectionMode;
use crate::engine::placement::Direction as Dir;
use crate::tunnels::Mode;

const SPRITE_A: &str = "create:gui/value_settings";
const SPRITE_B: &str = "create:value_settings";

// Exact Create ValueSettingsScreen ARGB palette (from create-horizon/mixins/create/motor_value_ui.rs)
const BACKDROP: u32 = 0xD818_100C;
const FRAME: u32 = 0xFFB5_7D3D;
const LABEL: u32 = 0xFFDD_B268;
const TRACK: u32 = 0xFF3F_2B1C;
const MILESTONE: u32 = 0xFF7B_5633;
const CURSOR: u32 = 0xFFFA_D381;
const TEXT_LIGHT: u32 = 0xFFDD_DDDD;
const TEXT_DARK: u32 = 0xFF44_2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    /// 0 = CCW (-), 1 = CW (+)
    pub row: i32,
    /// 1..=256
    pub value: i32,
}

impl Setting {
    pub fn from_rpm(rpm: f32) -> Self {
        let r = rpm.round() as i32;
        Self {
            row: i32::from(r >= 0),
            value: r.abs().clamp(1, 256),
        }
    }

    pub fn to_rpm(self) -> f32 {
        let mag = self.value.clamp(1, 256) as f32;
        if self.row == 0 { -mag } else { mag }
    }

    pub fn formatted(self, board: Board) -> String {
        if board == Board::Tunnel {
            return Mode::from_index(self.value).label().to_owned();
        }
        if board == Board::Arm {
            return SelectionMode::from_index(self.value).label().to_owned();
        }
        if board == Board::Windmill {
            return ["Clockwise", "Counter-Clockwise"][self.value.clamp(0, 1) as usize].to_owned();
        }
        if board == Board::Bearing {
            return crate::windmills::MODES[self.value.clamp(0, 2) as usize].1.to_owned();
        }
        if board == Board::Clock {
            return crate::windmills::HANDS[self.value.clamp(0, 2) as usize].1.to_owned();
        }
        if board == Board::Actuator {
            return crate::actuators::MODES[self.value.clamp(0, 2) as usize].1.to_owned();
        }
        if let Board::Chassis { .. } = board {
            return (self.value + 1).to_string();
        }
        if board == Board::Valve {
            return format!("{}°", self.value.max(1));
        }
        if board == Board::Interval {
            // `BrassDiodeScrollValueBehaviour.formatSettings`
            let value = self.value.max(1);
            return match self.row {
                0 => format!("{}t", value.max(2)),
                1 => format!("0:{value:02}"),
                _ => format!("{value}:00"),
            };
        }
        if board == Board::Gauge {
            // `FactoryPanelBehaviour.formatValue`
            return match (self.value, self.row) {
                (0, _) => " Inactive ".to_owned(),
                (value, 0) => value.to_string(),
                (value, _) => format!("{value}\u{25A4}"),
            };
        }
        if board == Board::Price {
            return self.value.max(1).to_string();
        }
        if let Board::Filter { max } = board {
            // `FilteringBehaviour.formatValue`
            return match self.row {
                0 if self.value == max => "Any".to_owned(),
                0 => format!("≤{}", self.value.max(1)),
                _ => format!("={}", self.value.max(1)),
            };
        }
        let arrow = if self.row == 0 { "↺" } else { "↻" };
        format!("{}{}", self.value.clamp(1, 256), arrow)
    }
}

/// `ValueSettingsBoard`: what the open screen edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Board {
    Motor,
    Controller,
    /// `FilteringBehaviour.createBoard`, up to the filter's stack size.
    Filter { max: i32 },
    /// `ScrollOptionBehaviour.createBoard` of a brass tunnel: icons instead of rows.
    Tunnel,
    /// The same for a Mechanical Arm.
    Arm,
    /// The same for a Windmill Bearing.
    Windmill,
    /// The movement mode of a Mechanical Bearing.
    Bearing,
    /// Which hand of a Clockwork Bearing shows what.
    Clock,
    /// The movement mode of a piston or a pulley.
    Actuator,
    /// `BrassDiodeScrollValueBehaviour.createBoard`
    Interval,
    /// `ValveHandleScrollValueBehaviour.createBoard`
    Valve,
    /// `ChassisScrollValueBehaviour.createBoard`, whose values start at one.
    Chassis { radial: bool },
    /// `FactoryPanelBehaviour.createBoard`
    Gauge,
    /// `TableClothFilteringBehaviour.createBoard`
    Price,
}

impl Board {
    fn title(self) -> &'static str {
        match self {
            Self::Motor => "Generated Speed in RPM",
            Self::Controller => "Targeted Speed in RPM",
            Self::Filter { .. } => "Extracted Amount",
            Self::Tunnel | Self::Arm => "Distribution Method",
            Self::Windmill => "Rotation Direction",
            Self::Bearing | Self::Actuator => "Movement Mode",
            Self::Clock => crate::windmills::Kind::Clockwork.label(),
            Self::Interval => "Redstone Interval",
            Self::Valve => "Rotation when used",
            Self::Chassis { radial } => crate::chassis::label(radial),
            Self::Gauge => "Target Amount in Storage",
            Self::Price => "Price per Order",
        }
    }

    fn rows(self) -> &'static [&'static str] {
        match self {
            Self::Filter { .. } => &["Up to", "Exactly"],
            Self::Tunnel | Self::Arm | Self::Windmill | Self::Bearing | Self::Clock | Self::Actuator => &["Select"],
            Self::Interval => &["Ticks", "Seconds", "Minutes"],
            Self::Valve => &["\u{27F3}", "\u{27F2}"],
            Self::Chassis { .. } => &["Distance"],
            Self::Gauge => &["Items", "Stacks"],
            Self::Price => &["Amount"],
            _ => &["↺", "↻"],
        }
    }

    /// `ValueSettingsScreen.iconMode`
    fn icons(self) -> bool {
        matches!(self, Self::Tunnel | Self::Arm | Self::Windmill | Self::Bearing | Self::Clock | Self::Actuator)
    }

    pub fn max(self) -> i32 {
        match self {
            Self::Filter { max } => max,
            Self::Tunnel => Mode::ALL.len() as i32 - 1,
            Self::Arm => SelectionMode::ALL.len() as i32 - 1,
            Self::Windmill => 1,
            Self::Bearing | Self::Clock | Self::Actuator => 2,
            Self::Interval => 60,
            Self::Valve => 180,
            Self::Chassis { .. } => 15,
            Self::Gauge | Self::Price => 100,
            _ => 256,
        }
    }

    pub fn milestone(self) -> i32 {
        match self {
            Self::Filter { .. } => 16,
            Self::Tunnel | Self::Arm | Self::Windmill | Self::Bearing | Self::Clock | Self::Actuator | Self::Chassis { .. } => 1,
            Self::Valve => 45,
            Self::Interval | Self::Gauge | Self::Price => 10,
            _ => 32,
        }
    }

    fn scale(self) -> i32 {
        if self.max() > 128 { 1 } else { 2 }
    }

    fn milestones(self) -> i32 {
        self.max() / self.milestone() + 1
    }

    pub fn pitch(self, value: i32) -> f32 {
        1.15 + (value as f32 / self.max() as f32) * (1.5 - 1.15)
    }

    /// The lowest value the board can be left on.
    fn min(self) -> i32 {
        i32::from(!self.icons() && self != Self::Gauge && !matches!(self, Self::Chassis { .. }))
    }

    /// `ValueSettingsScreen.mouseScrolled` for the filter and tunnel boards.
    pub fn scrolled(self, from: Setting, up: bool, fast: bool) -> Setting {
        let step = if fast { self.milestone() } else { 1 };
        Setting {
            value: (from.value + if up { step } else { -step }).clamp(self.min(), self.max()),
            ..from
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Holding {
    pub pos: Pos,
    pub is_controller: bool,
    pub ticks: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct Panel {
    pub pos: Pos,
    pub board: Board,
    /// Width of the row labels, known once the screen has been drawn.
    pub label_width: f32,
    pub ticks: u32,
    pub hovered: Setting,
    pub sound_cooldown: u8,
    pub saw_use_down: bool,
    pub initial_mouse: Option<[f32; 2]>,
    pub cursor_moved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueBoxTarget {
    Motor(Dir),
    SpeedController(Axis),
}

#[derive(Clone, Copy, Debug)]
pub struct LastAimedMotor {
    pub pos: Pos,
    pub target: ValueBoxTarget,
    pub active_face: Option<Dir>,
    pub last_active_face: Option<Dir>,
    pub ticks_left: u8,
}

#[derive(Default)]
pub struct ValueUiState {
    pub holding: Option<Holding>,
    /// A funnel filter slot being clicked, and for how many ticks.
    pub filter_hold: Option<(Pos, u8)>,
    pub panel: Option<Panel>,
    pub close_requested: bool,
    pub last_motor: Option<LastAimedMotor>,
}

struct Layout {
    board: Board,
    x: i32,
    y: i32,
    label: i32,
    bar: i32,
    width: i32,
    height: i32,
}

impl Layout {
    fn from_size(sw: f32, sh: f32, label_w: f32, board: Board) -> Self {
        let label = if board.icons() { -18 } else { label_w.max(10.0) as i32 };
        // `ValueSettingsScreen.init`, with a milestone size of 4
        let bar = (board.max() + 1) * board.scale() + 1 + board.milestones() * 4;
        let width = label + 14 + bar + 10;
        let height = board.rows().len() as i32 * 11;
        Self {
            board,
            x: (sw as i32 - width) / 2,
            y: (sh as i32 - height) / 2,
            label,
            bar,
            width,
            height,
        }
    }

    fn compute(draw: &dyn DrawContext, board: Board) -> Self {
        let [sw, sh] = draw.size();
        let label = board.rows().iter().map(|r| draw.text_width(r)).fold(10.0, f32::max);
        Self::from_size(sw, sh, label, board)
    }

    fn coordinate(&self, s: Setting) -> [f32; 2] {
        let val = s.value.clamp(0, self.board.max());
        let y = (self.y + s.row * 11 + 5) as f32;
        if !matches!(self.board, Board::Motor | Board::Controller) {
            // `getCoordinateOfValue`
            let interval = self.board.milestone();
            let mut x = (self.x + self.label + 18) as f32
                + ((val.max(1) - 1) / interval * 4 + val * self.board.scale()) as f32
                + 1.5;
            if val % interval == 0 {
                x += 2.0;
            }
            if val > 0 {
                x += 4.0;
            }
            return [x, y];
        }
        let milestones = val / 32;
        let x = self.x + self.label + 18 + val + milestones * 4 + 3;
        [x as f32, y]
    }

    fn closest(&self, mouse: [f32; 2], shift: bool) -> Setting {
        let last = self.board.rows().len() as i32 - 1;
        let row = ((mouse[1] - self.y as f32) / 11.0).floor().clamp(0.0, last as f32) as i32;
        let step = if shift { self.board.milestone() } else { 1 };
        let mut best = (f32::MAX, self.board.min());
        for i in 0..=self.board.max() / step {
            let value = (i * step).max(self.board.min());
            let d = (self.coordinate(Setting { row, value })[0] - mouse[0]).abs();
            if d < best.0 {
                best = (d, value);
            }
        }
        Setting { row, value: best.1 }
    }
}

fn draw_quad(draw: &mut dyn DrawContext, src: [f32; 4], dst: [f32; 4], fallback: u32) {
    if dst[2] <= 0.0 || dst[3] <= 0.0 {
        return;
    }
    if !draw.sprite(SPRITE_A, src, dst, None) && !draw.sprite(SPRITE_B, src, dst, None) {
        draw.fill(dst, fallback);
    }
}

fn draw_crop(
    draw: &mut dyn DrawContext,
    source: [i32; 2],
    at: [i32; 2],
    size: [i32; 2],
    fallback: u32,
) {
    let mut dy = 0;
    while dy < size[1] {
        let sy = (source[1] + dy).rem_euclid(256);
        let h = (256 - sy).min(size[1] - dy);
        let mut dx = 0;
        while dx < size[0] {
            let sx = (source[0] + dx).rem_euclid(256);
            let w = (256 - sx).min(size[0] - dx);
            draw_quad(
                draw,
                [sx as f32, sy as f32, w as f32, h as f32],
                [(at[0] + dx) as f32, (at[1] + dy) as f32, w as f32, h as f32],
                fallback,
            );
            dx += w;
        }
        dy += h;
    }
}

fn draw_frame_border(draw: &mut dyn DrawContext, x: i32, y: i32, w: i32, h: i32) {
    for (src, at) in [
        ([65, 9], [x, y]),
        ([70, 9], [x + w - 4, y]),
        ([65, 19], [x, y + h - 4]),
        ([70, 19], [x + w - 4, y + h - 4]),
    ] {
        draw_crop(draw, src, at, [4, 4], FRAME);
    }
    if h > 8 {
        draw_quad(
            draw,
            [65.0, 14.0, 3.0, 4.0],
            [x as f32, (y + 4) as f32, 3.0, (h - 8) as f32],
            FRAME,
        );
        draw_quad(
            draw,
            [71.0, 14.0, 3.0, 4.0],
            [(x + w - 3) as f32, (y + 4) as f32, 3.0, (h - 8) as f32],
            FRAME,
        );
    }
    if w > 8 {
        draw_crop(draw, [0, 24], [x + 4, y], [w - 8, 3], FRAME);
        draw_crop(draw, [0, 27], [x + 4, y + h - 3], [w - 8, 3], FRAME);
    }
}

/// Synchronize `panel.hovered` directly from `ScreenView` (e.g. on fast mouse release before
/// the next render frame, so quick flicks and `horizon-ctl drag-at` always confirm exact RPM!).
pub fn sync_hovered_from_screen(panel: &mut Panel, screen: &ScreenView<'_>, shift: bool) {
    let l = Layout::from_size(screen.rect[2], screen.rect[3], panel.label_width, panel.board);
    let init = *panel.initial_mouse.get_or_insert(screen.mouse);
    if !panel.cursor_moved {
        let dx = screen.mouse[0] - init[0];
        let dy = screen.mouse[1] - init[1];
        if dx * dx + dy * dy >= 9.0 {
            panel.cursor_moved = true;
        }
    }
    if panel.cursor_moved {
        panel.hovered = l.closest(screen.mouse, shift);
    }
}

thread_local! {
    static TAKEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `showHoverTip` keeps only the last tip, and a clipboard's comes last. Draws it, if there is one, and
/// skips every other this frame.
pub fn draw_last_tip(draw: &mut dyn DrawContext, tip: Option<Vec<String>>) {
    TAKEN.set(false);
    if let Some(tip) = tip {
        draw_hover_tip(draw, &tip.iter().map(String::as_str).collect::<Vec<_>>());
        TAKEN.set(true);
    }
}

/// `ValueSettingsClient.render`: a title and tips centred above the hotbar.
pub fn draw_hover_tip(draw: &mut dyn DrawContext, lines: &[&str]) {
    if TAKEN.get() {
        return;
    }
    let [sw, sh] = draw.size();
    let mut y = sh - 75.0 - 12.0 * lines.len() as f32;
    y = y.max(sh * 0.5 + 24.0);
    for (i, line) in lines.iter().enumerate() {
        let color = if i == 0 { LABEL } else { 0xFFFF_FFFF };
        let width = draw.text_width(line);
        draw.text(line, [(sw - width) * 0.5, y], color, true);
        y += 12.0;
    }
}

pub fn draw_hover_prompt(draw: &mut dyn DrawContext, is_controller: bool) {
    let board = if is_controller { Board::Controller } else { Board::Motor };
    draw_hover_tip(draw, &[board.title(), "Click and hold to edit"]);
}

/// Exact 1:1 Create 6.0.10 `ValueSettingsScreen` (`00:13-00:28` of the reference video!).
/// Returns `Some(pitch)` if the hovered setting changed and a click tick sound should play.
pub fn draw_screen(
    panel: &mut Panel,
    draw: &mut dyn DrawContext,
    screen: &ScreenView<'_>,
    shift: bool,
) -> Option<f32> {
    let [sw, sh] = draw.size();
    let board = panel.board;
    let l = Layout::compute(draw, board);
    panel.label_width = l.label as f32;
    let partial = screen.partial_tick;
    let extra_height = if board.icons() { 46 } else { 33 };

    // Subtle full-screen darken fade over 20 ticks
    let shade = (80.0 * ((panel.ticks as f32 + partial) / 20.0).min(1.0)) as u32;
    let dim_col = (shade << 24) | 0x0010_1010;
    draw.fill([0.0, 0.0, sw, sh], dim_col);

    let title = board.title();
    let tip = "Release Right Button to Confirm";
    let mut fattest = draw.text_width(title).max(draw.text_width(tip)) as i32;
    if board.icons() {
        for mode in Mode::ALL {
            fattest = fattest.max(draw.text_width(mode.label()) as i32);
        }
    }
    let fat_offset = (fattest + 10 - (l.width + 13)).max(0) / 2;
    let bg_width = (l.width + 13).max(fattest + 10);
    let fade = ((panel.ticks as f32 + partial) / 4.0).clamp(0.0, 1.0);
    let fade_width = (bg_width as f32 * fade) as i32;
    let fade_start = (bg_width - fade_width) / 2 - fat_offset;

    // Expanding backdrop panel
    draw_quad(
        draw,
        [80.0, 9.0, 1.0, 1.0],
        [
            (l.x - 11 + fade_start) as f32,
            (l.y - 17) as f32,
            fade_width as f32,
            (l.height + extra_height) as f32,
        ],
        BACKDROP,
    );
    draw_quad(
        draw,
        [80.0, 9.0, 1.0, 1.0],
        [
            (l.x - 10 + fade_start) as f32,
            (l.y - 18) as f32,
            (fade_width - 2).max(0) as f32,
            1.0,
        ],
        BACKDROP,
    );

    if fade_width > fattest {
        let center = l.x - 11 - fat_offset + bg_width / 2;
        let tw = draw.text_width(title) as i32;
        let tipw = draw.text_width(tip) as i32;
        draw.text(title, [(center - tw / 2) as f32, (l.y - 14) as f32], TEXT_LIGHT, true);
        draw.text(
            tip,
            [(center - tipw / 2) as f32, (l.y + l.height + extra_height - 27) as f32],
            TEXT_LIGHT,
            true,
        );
    }

    // Main horizontal bar frame + track
    draw_frame_border(draw, l.x + l.label + 14, l.y - 3, l.bar + 8, l.height + 5);
    draw_quad(
        draw,
        [75.0, 9.0, 1.0, 1.0],
        [
            (l.x + l.label + 17) as f32,
            l.y as f32,
            (l.bar + 2) as f32,
            (l.height - 1) as f32,
        ],
        TRACK,
    );

    // 2 rows (CCW = 0, CW = 1) + milestone ticks every 32 RPM
    for (row, name) in board.rows().iter().enumerate() {
        let row = row as i32;
        let y = l.y + row * 11;
        let bar_x = l.x + l.label + 18;
        let mut w_off = 0;
        if !board.icons() {
            draw_crop(draw, [0, 31], [l.x - 4, y], [l.label + 8, 11], LABEL);
            draw.text(name, [l.x as f32, (y + 1) as f32], TEXT_DARK, false);
        }
        while !board.icons() && w_off < l.bar {
            draw_crop(
                draw,
                [7, 0],
                [bar_x + w_off, y + 1],
                [(l.bar - w_off).min(249), 8],
                TRACK,
            );
            w_off += 248;
        }
        let spacing = 4 + board.milestone() * board.scale();
        for m in 0..board.milestones() {
            let (source, size) = if board.icons() { ([75, 14], [13, 8]) } else { ([0, 0], [7, 8]) };
            draw_crop(draw, source, [bar_x + m * spacing, y + 1], size, MILESTONE);
        }
    }

    // Left direction buttons border
    if !board.icons() {
        draw_frame_border(draw, l.x - 7, l.y - 3, l.label + 14, l.height + 5);
    }

    // Live interactive cursor pill: stay on the motor's current RPM until the user
    // actually moves the mouse >= 3px (prevents instant snap on open in `vid_current.mp4` 00:14!).
    let mut sound_pitch = None;
    let init = *panel.initial_mouse.get_or_insert(screen.mouse);
    if !panel.cursor_moved {
        let dx = screen.mouse[0] - init[0];
        let dy = screen.mouse[1] - init[1];
        if dx * dx + dy * dy >= 9.0 {
            panel.cursor_moved = true;
        }
    }
    let hovered = if panel.ticks >= 1 && panel.cursor_moved {
        let h = l.closest(screen.mouse, shift);
        if panel.hovered != h && panel.sound_cooldown == 0 {
            sound_pitch = Some(board.pitch(h.value));
            panel.sound_cooldown = 1;
        }
        panel.hovered = h;
        h
    } else {
        panel.hovered
    };

    let coord = l.coordinate(hovered);
    let label = hovered.formatted(board);
    if board.icons() {
        // `VALUE_SETTINGS_CURSOR_ICON` with the option's icon, and its name below the bar.
        let (x, y) = (coord[0] as i32 - 19 / 2, coord[1] as i32 - 7);
        draw_crop(draw, [0, 44], [x - 2, y - 3], [22, 20], CURSOR);
        let icon = match board {
            Board::Windmill => {
                format!("create:rotation_mode/{}", crate::windmills::DIRECTIONS[hovered.value.clamp(0, 1) as usize])
            }
            Board::Bearing => {
                format!("create:movement_mode/{}", crate::windmills::MODES[hovered.value.clamp(0, 2) as usize].0)
            }
            Board::Clock => {
                format!("create:clock_hands/{}", crate::windmills::HANDS[hovered.value.clamp(0, 2) as usize].0)
            }
            Board::Actuator => {
                format!("create:movement_mode/{}", crate::actuators::MODES[hovered.value.clamp(0, 2) as usize].0)
            }
            Board::Arm => format!("create:arm_mode/{}", SelectionMode::from_index(hovered.value).icon()),
            _ => format!("create:tunnel_mode/{}", Mode::from_index(hovered.value).icon()),
        };
        let at = [(x + 1) as f32, (y - 1) as f32, 16.0, 16.0];
        draw.sprite(&icon, [0.0, 0.0, 16.0, 16.0], at, None);
        if fade_width > fattest {
            let x = l.x - 11 - fat_offset + (bg_width - draw.text_width(&label) as i32) / 2;
            let y = l.y + l.height + extra_height - 40;
            draw.text(&label, [x as f32, y as f32], 0xFFFB_DC7D, false);
        }
        return sound_pitch;
    }
    let cursor_width = ((draw.text_width(&label) as i32) / 2) * 2 + 5;
    let cx = coord[0] as i32 - cursor_width / 2;
    let cy = coord[1] as i32 - 7;

    draw_crop(draw, [0, 9], [cx - 3, cy], [3, 14], CURSOR);
    draw_crop(draw, [4, 9], [cx, cy], [cursor_width, 14], CURSOR);
    draw_crop(draw, [61, 9], [cx + cursor_width, cy], [3, 14], CURSOR);

    let lw = draw.text_width(&label);
    draw.text(
        &label,
        [cx as f32 + (cursor_width as f32 - lw) * 0.5, (cy + 3) as f32],
        TEXT_DARK,
        false,
    );

    sound_pitch
}

/// Exact 1:1 `motor_value_world.rs` line 181: which faces of a Creative Motor have a Value Box.
pub fn motor_side_active(motor_facing: Dir, side: Dir) -> bool {
    side.axis() != motor_facing.axis() && !(motor_facing.axis() != Axis::Y && side == Dir::Down)
}

/// Exact 1:1 `SpeedControllerBlockEntity.ControllerValueBoxTransform.isSideActive`:
/// ONLY the two horizontal brass side panels perpendicular to the controller's shaft axis!
pub fn controller_side_active(shaft_axis: Axis, side: Dir) -> bool {
    side.axis() != Axis::Y && side.axis() != shaft_axis
}

pub fn target_side_active(target: ValueBoxTarget, side: Dir) -> bool {
    match target {
        ValueBoxTarget::Motor(f) => motor_side_active(f, side),
        ValueBoxTarget::SpeedController(ax) => controller_side_active(ax, side),
    }
}

/// Exact 1:1 Value Box outer surface center:
/// - Creative Motor: `5.0/16` from center along `side`, shifted `-1.0/16` along `facing`
/// - Speed Controller (`SpeedControllerBlockEntity.java:133`): `VecHelper.voxelSpace(8, 11, 15.5)`
///   -> horizontal center, `11/16` high, flush on the outer brass side panel at `7.5/16` from center!
pub fn value_box_center(pos: Pos, target: ValueBoxTarget, side: Dir) -> [f64; 3] {
    let sv = side.vector();
    match target {
        ValueBoxTarget::Motor(facing) => {
            let fv = facing.vector();
            [
                pos[0] as f64 + 0.5 + sv[0] as f64 * (5.0 / 16.0) - fv[0] as f64 * (1.0 / 16.0),
                pos[1] as f64 + 0.5 + sv[1] as f64 * (5.0 / 16.0) - fv[1] as f64 * (1.0 / 16.0),
                pos[2] as f64 + 0.5 + sv[2] as f64 * (5.0 / 16.0) - fv[2] as f64 * (1.0 / 16.0),
            ]
        }
        ValueBoxTarget::SpeedController(_) => [
            pos[0] as f64 + 0.5 + sv[0] as f64 * (8.0 / 16.0),
            pos[1] as f64 + (11.0 / 16.0),
            pos[2] as f64 + 0.5 + sv[2] as f64 * (8.0 / 16.0),
        ],
    }
}

/// Exact 1:1 Create `ValueBoxTransform.testHit`: returns true ONLY when the crosshair hit point
/// lies on the compact recessed Value Box panel (so aiming elsewhere on a Creative Motor shows
/// `Generator Stats:` Goggles instead of `Generated Speed in RPM`, matching `vid_actual` 00:05-00:13!).
pub fn hit_value_box(pos: Pos, target: ValueBoxTarget, side: Dir, hit_point: [f64; 3]) -> bool {
    if !target_side_active(target, side) {
        return false;
    }
    let c = value_box_center(pos, target, side);
    let ax = side.axis().index();
    let mut tan_sq = 0.0f64;
    for i in 0..3 {
        if i != ax {
            let d = hit_point[i] - c[i];
            tan_sq += d * d;
        }
    }
    tan_sq <= 0.24 * 0.24
}

/// Crisp 5x7 Minecraft-style bitmap glyph rows (bit 4 = leftmost pixel, bit 0 = rightmost pixel).
pub fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b10001, 0b01110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '*' => [0b10100, 0b01000, 0b10100, 0b00000, 0b00000, 0b00000, 0b00000],
        's' => [0b00000, 0b00000, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110],
        't' => [0b01000, 0b01000, 0b11100, 0b01000, 0b01000, 0b01000, 0b00100],
        'm' => [0b00000, 0b00000, 0b11010, 0b10101, 0b10101, 0b10001, 0b10001],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '°' => [0b01100, 0b10010, 0b01100, 0b00000, 0b00000, 0b00000, 0b00000],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        '?' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100],
        '\u{221E}' => [0b00000, 0b00000, 0b01010, 0b10101, 0b10101, 0b01010, 0b00000],
        '\u{23F6}' => [0b00000, 0b00100, 0b01110, 0b11111, 0b00000, 0b00000, 0b00000],
        '\u{25A4}' => [0b11111, 0b10001, 0b11111, 0b10001, 0b11111, 0b10001, 0b11111],
        _ => [0; 7],
    }
}

/// Draw Create 6.0.10's EXACT 3D Value Box on a Creative Motor / Speed Controller face:
/// - **ONLY visible when `active` (looking directly at that Value Box!)** — never floats on its own!
/// - Draws the **4 thick, bright-white L-shaped corner brackets** flush on the face plane.
/// - Draws the RPM digits as **flat, face-locked 3D `WorldQuad` pixel-font** directly ON the block
///   model surface (ZERO camera-facing billboard rotation!) with a 1px dark drop shadow!
pub fn draw_world_value_box(
    draw: &mut dyn WorldDrawContext,
    pos: Pos,
    target: ValueBoxTarget,
    face: Dir,
    rpm: f32,
    active: bool,
) {
    // Exact Create `ValueBoxRenderer`: ONLY draw when the player is looking directly at this Value Box!
    if !active || !target_side_active(target, face) {
        return;
    }
    let [fx, fy, fz] = face.vector();
    let c = value_box_center(pos, target, face);
    // Flush directly on top of the dial surface (`+0.003` off surface to prevent z-fighting)
    let cx = c[0] + fx as f64 * 0.003;
    let cy = c[1] + fy as f64 * 0.003;
    let cz = c[2] + fz as f64 * 0.003;

    // Right-handed `(right, up)` basis on `face` (`right x up == face_normal`), locked to the model!
    let (ux, vx): ([f64; 3], [f64; 3]) = match face {
        Dir::South => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        Dir::North => ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        Dir::East => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        Dir::West => ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        Dir::Up => match target {
            ValueBoxTarget::Motor(Dir::South) => ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ValueBoxTarget::Motor(Dir::East) => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            ValueBoxTarget::Motor(Dir::West) => ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0]),
            _ => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        },
        Dir::Down => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    };

    let pt = |u: f64, v: f64, n_off: f64| -> [f64; 3] {
        [
            cx + ux[0] * u + vx[0] * v + fx as f64 * n_off,
            cy + ux[1] * u + vx[1] * v + fy as f64 * n_off,
            cz + ux[2] * u + vx[2] * v + fz as f64 * n_off,
        ]
    };

    let px = if matches!(target, ValueBoxTarget::SpeedController(_)) {
        0.82 / 16.0
    } else {
        1.005 / 16.0
    };
    let white = 0xFFFF_FFFF;
    let shadow_col = 0xFF22_2222;
    let mut quads = Vec::with_capacity(180);
    let mut push_rect = |u0: f64, u1: f64, v0: f64, v1: f64, n: f64, col: u32| {
        let q0 = pt(u0, v0, n);
        let q1 = pt(u1, v0, n);
        let q2 = pt(u1, v1, n);
        let q3 = pt(u0, v1, n);
        quads.push(WorldQuad::new([q0, q1, q2, q3], col, WorldDepth::Tested));
        quads.push(WorldQuad::new([q0, q3, q2, q1], col, WorldDepth::Tested));
    };

    // 1. 4 thick bright-white L-brackets (`icons.png` tile `(2,8)`) glued flat on the face!
    let cn = 0.004;
    // Top-left L-bracket
    push_rect(-3.0 * px, -1.0 * px, 2.0 * px, 3.0 * px, cn, white);
    push_rect(-3.0 * px, -2.0 * px, 1.0 * px, 2.0 * px, cn, white);
    // Top-right L-bracket
    push_rect(1.0 * px, 3.0 * px, 2.0 * px, 3.0 * px, cn, white);
    push_rect(2.0 * px, 3.0 * px, 1.0 * px, 2.0 * px, cn, white);
    // Bottom-left L-bracket
    push_rect(-3.0 * px, -1.0 * px, -3.0 * px, -2.0 * px, cn, white);
    push_rect(-3.0 * px, -2.0 * px, -2.0 * px, -1.0 * px, cn, white);
    // Bottom-right L-bracket
    push_rect(1.0 * px, 3.0 * px, -3.0 * px, -2.0 * px, cn, white);
    push_rect(2.0 * px, 3.0 * px, -2.0 * px, -1.0 * px, cn, white);

    // 2. Crisp flat 3D pixel-font RPM digits painted directly onto the block face (ZERO billboard!)
    let label = format!("{}", rpm.round().abs() as i32);
    let chars: Vec<char> = label.chars().collect();
    let total_cols = (chars.len() * 6).saturating_sub(1) as f64;
    let total_rows = 7.0f64;
    // Fit cleanly inside the `±2.4 * px` inner dial window (`0.82` for 3 digits, `1.0` for 1-2 digits)
    let box_inner_w = 4.6 * px;
    let box_inner_h = 3.2 * px;
    let dot = (box_inner_w / total_cols).min(box_inner_h / total_rows);
    let start_u = -0.5 * total_cols * dot;
    let start_v = 0.5 * total_rows * dot;
    let n_shadow = 0.0045;
    let n_front = 0.0065;

    for (ci, &ch) in chars.iter().enumerate() {
        let rows = glyph_5x7(ch);
        let col_off = (ci * 6) as f64;
        for (ri, &bits) in rows.iter().enumerate() {
            for bit in 0..5 {
                if (bits >> (4 - bit)) & 1 != 0 {
                    let u0 = start_u + (col_off + bit as f64) * dot;
                    let u1 = u0 + dot;
                    let v1 = start_v - (ri as f64) * dot;
                    let v0 = v1 - dot;
                    // 1px dark drop shadow behind, bright white pixel on top
                    push_rect(u0 + dot * 0.5, u1 + dot * 0.5, v0 - dot * 0.5, v1 - dot * 0.5, n_shadow, shadow_col);
                    push_rect(u0, u1, v0, v1, n_front, white);
                }
            }
        }
    }

    let _ = draw.quads(&quads);
}
