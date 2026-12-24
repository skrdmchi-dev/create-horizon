use mod_api::{DrawContext, ScreenView, WorldDepth, WorldDrawContext, WorldQuad, WorldText};

use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;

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

    pub fn formatted(self) -> String {
        let arrow = if self.row == 0 { "↺" } else { "↻" };
        format!("{}{}", self.value.clamp(1, 256), arrow)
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
    pub is_controller: bool,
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
    pub panel: Option<Panel>,
    pub close_requested: bool,
    pub last_motor: Option<LastAimedMotor>,
}

struct Layout {
    x: i32,
    y: i32,
    label: i32,
    bar: i32,
    width: i32,
    height: i32,
}

impl Layout {
    fn from_size(sw: f32, sh: f32, label_w: f32) -> Self {
        let label = label_w.max(10.0) as i32;
        // Exact motor_value_ui.rs layout for max=256, milestone=32, scale=1, milestone_size=4
        let bar = 257 + 1 + 9 * 4; // 294px
        let width = label + 14 + bar + 10;
        let height = 2 * 11; // 22px
        Self {
            x: (sw as i32 - width) / 2,
            y: (sh as i32 - height) / 2,
            label,
            bar,
            width,
            height,
        }
    }

    fn compute(draw: &dyn DrawContext) -> Self {
        let [sw, sh] = draw.size();
        let label = draw
            .text_width("↺")
            .max(draw.text_width("↻"))
            .max(10.0);
        Self::from_size(sw, sh, label)
    }

    fn coordinate(&self, s: Setting) -> [f32; 2] {
        let val = s.value.clamp(0, 256);
        let milestones = val / 32;
        let x = self.x + self.label + 18 + val + milestones * 4 + 3;
        let y = self.y + s.row * 11 + 5;
        [x as f32, y as f32]
    }

    fn closest(&self, mouse: [f32; 2], shift: bool) -> Setting {
        let row = if mouse[1] < (self.y + 11) as f32 { 0 } else { 1 };
        let mut best_dist = f32::MAX;
        let mut best_val = 1;
        if shift {
            for m in 0..=8 {
                let candidate = (m * 32).max(1);
                let cx = self.coordinate(Setting { row, value: candidate })[0];
                let d = (cx - mouse[0]).abs();
                if d < best_dist {
                    best_dist = d;
                    best_val = candidate;
                }
            }
        } else {
            for v in 1..=256 {
                let cx = self.coordinate(Setting { row, value: v })[0];
                let d = (cx - mouse[0]).abs();
                if d < best_dist {
                    best_dist = d;
                    best_val = v;
                }
            }
        }
        Setting {
            row,
            value: best_val,
        }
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
    let l = Layout::from_size(screen.rect[2], screen.rect[3], 10.0);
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

/// Exact 1:1 Create hover prompt (`00:03-00:13` of the reference video:
/// `y = sh - 75 - 24` from `motor_value_ui.rs` line 1148, cleanly above the hotbar!).
pub fn draw_hover_prompt(draw: &mut dyn DrawContext, is_controller: bool) {
    let [sw, sh] = draw.size();
    let title = if is_controller {
        "Targeted Speed in RPM"
    } else {
        "Generated Speed in RPM"
    };
    let sub = "Click and hold to edit";
    let tw = draw.text_width(title);
    let sw_sub = draw.text_width(sub);
    let cy = (sh - 99.0).max(sh * 0.5 + 24.0);
    draw.text(title, [(sw - tw) * 0.5, cy], LABEL, true);
    draw.text(sub, [(sw - sw_sub) * 0.5, cy + 12.0], 0xFFFF_FFFF, true);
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
    let l = Layout::compute(draw);
    let partial = screen.partial_tick;
    let extra_height = 33;

    // Subtle full-screen darken fade over 20 ticks
    let shade = (80.0 * ((panel.ticks as f32 + partial) / 20.0).min(1.0)) as u32;
    let dim_col = (shade << 24) | 0x0010_1010;
    draw.fill([0.0, 0.0, sw, sh], dim_col);

    let title = if panel.is_controller {
        "Targeted Speed in RPM"
    } else {
        "Generated Speed in RPM"
    };
    let tip = "Release Right Button to Confirm";
    let fattest = draw.text_width(title).max(draw.text_width(tip)) as i32;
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
    for row in 0..2 {
        let y = l.y + row * 11;
        let bar_x = l.x + l.label + 18;
        draw_crop(draw, [0, 31], [l.x - 4, y], [l.label + 8, 11], LABEL);
        let mut w_off = 0;
        while w_off < l.bar {
            draw_crop(
                draw,
                [7, 0],
                [bar_x + w_off, y + 1],
                [(l.bar - w_off).min(249), 8],
                TRACK,
            );
            w_off += 248;
        }
        let arrow = if row == 0 { "↺" } else { "↻" };
        draw.text(arrow, [l.x as f32, (y + 1) as f32], TEXT_DARK, false);
        let spacing = 4 + 32; // milestone_size + milestone * scale
        for m in 0..=8 {
            draw_crop(draw, [0, 0], [bar_x + m * spacing, y + 1], [7, 8], MILESTONE);
        }
    }

    // Left direction buttons border
    draw_frame_border(draw, l.x - 7, l.y - 3, l.label + 14, l.height + 5);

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
            sound_pitch = Some(1.15 + (h.value as f32 / 256.0) * (1.5 - 1.15));
            panel.sound_cooldown = 1;
        }
        panel.hovered = h;
        h
    } else {
        panel.hovered
    };

    let coord = l.coordinate(hovered);
    let label = hovered.formatted();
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

/// Draw Create 6.0.10's EXACT 3D Value Box on a Creative Motor / Speed Controller face
/// (`motor_value_world.rs` + `assets/create/textures/gui/icons.png` tile `(2,8)`):
///
/// - When `active` (crosshair directly on this Value Box): draws the **4 thick, bright-white
///   L-shaped corner brackets** (`icons.png` tile `(2,8)`: outer bounds `±3/16`, thickness `1/16`,
///   arm length `2/16`, `2/16` center gap on all 4 sides, pure full-bright `0xFFFF_FFFF`)!
/// - Draws bold pure-white outlined RPM text (`#EDEDED` with `#262626` dark 4-corner outline)
///   flush inside the dial face with NO dark rectangle backing!
pub fn draw_world_value_box(
    draw: &mut dyn WorldDrawContext,
    pos: Pos,
    target: ValueBoxTarget,
    face: Dir,
    rpm: f32,
    active: bool,
) {
    if !target_side_active(target, face) {
        return;
    }
    let [fx, fy, fz] = face.vector();
    let c = value_box_center(pos, target, face);
    // Cleanly outside the dial face (zero depth occlusion, tight against surface!)
    let cx = c[0] + fx as f64 * 0.004;
    let cy = c[1] + fy as f64 * 0.004;
    let cz = c[2] + fz as f64 * 0.004;

    // Unit tangent vectors `(u, v)` on `face`, scaled in block units (1 pixel = 1/16 = 0.0625)
    let (ux, vx): ([f64; 3], [f64; 3]) = match face {
        Dir::Up | Dir::Down => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        Dir::North | Dir::South => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        Dir::East | Dir::West => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    };

    let pt = |u: f64, v: f64, n_off: f64| -> [f64; 3] {
        [
            cx + ux[0] * u + vx[0] * v + fx as f64 * n_off,
            cy + ux[1] * u + vx[1] * v + fy as f64 * n_off,
            cz + ux[2] * u + vx[2] * v + fz as f64 * n_off,
        ]
    };

    // Exact 1:1 Create `ValueBox.java` lines 86-97:
    // NO dark/black square behind the number! Only the 4 THICK BRIGHT-WHITE L-CORNERS (`icons.png`
    // tile `(2,8)`) when `active`, drawn cleanly on top of the dial face!
    if active {
        let px = if matches!(target, ValueBoxTarget::SpeedController(_)) {
            0.82 / 16.0
        } else {
            1.005 / 16.0
        };
        let white = 0xFFFF_FFFF;
        let cn = 0.006;
        let mut quads = Vec::with_capacity(16);
        let mut push_rect = |u0: f64, u1: f64, v0: f64, v1: f64| {
            let q0 = pt(u0 * px, v0 * px, cn);
            let q1 = pt(u1 * px, v0 * px, cn);
            let q2 = pt(u1 * px, v1 * px, cn);
            let q3 = pt(u0 * px, v1 * px, cn);
            quads.push(WorldQuad::new([q0, q1, q2, q3], white, WorldDepth::Tested));
            quads.push(WorldQuad::new([q0, q3, q2, q1], white, WorldDepth::Tested));
        };
        // Top-left L-bracket
        push_rect(-3.0, -1.0, 2.0, 3.0);
        push_rect(-3.0, -2.0, 1.0, 2.0);
        // Top-right L-bracket
        push_rect(1.0, 3.0, 2.0, 3.0);
        push_rect(2.0, 3.0, 1.0, 2.0);
        // Bottom-left L-bracket
        push_rect(-3.0, -1.0, -3.0, -2.0);
        push_rect(-3.0, -2.0, -2.0, -1.0);
        // Bottom-right L-bracket
        push_rect(1.0, 3.0, -3.0, -2.0);
        push_rect(2.0, 3.0, -2.0, -1.0);
        let _ = draw.quads(&quads);
    }

    // Exact Create ValueBox bold outlined white RPM number (`#FFFFFF` front + `#242424` dark outline),
    // tightened flush (`0.011` / `0.009` off face — eliminates steep-angle parallax drift in BUG-04!).
    let label = format!("{}", rpm.round().abs() as i32);
    let base_scale = if matches!(target, ValueBoxTarget::SpeedController(_)) {
        if label.len() >= 3 { 0.36 } else { 0.44 }
    } else if label.len() >= 3 {
        0.46
    } else {
        0.56
    };
    let n_front = 0.011;
    let n_back = 0.009;
    let outline_d = 0.006;
    for &(du, dv) in &[
        (-outline_d, -outline_d),
        (outline_d, -outline_d),
        (-outline_d, outline_d),
        (outline_d, outline_d),
    ] {
        let shadow = WorldText::new(pt(du, dv, n_back), &label, 0xFF24_2424, WorldDepth::Tested)
            .scale(base_scale);
        let _ = draw.text(&shadow);
    }
    let front = WorldText::new(
        pt(0.0, 0.0, n_front),
        label,
        if active { 0xFFFF_FFFF } else { 0xFFED_EDED },
        WorldDepth::Tested,
    )
    .scale(base_scale);
    let _ = draw.text(&front);
}
