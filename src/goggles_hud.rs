use mod_api::{DrawContext, ItemKey};

use crate::engine::kinetics::Status;
use crate::recipes::{BasinState, display_fluid_name, display_item_name};
use crate::world_kinetics::KineticRecord;

#[derive(Default)]
pub struct GogglesHudState {
    pub hover_frames: u32,
}

fn format_commas(value: f32) -> String {
    let n = value.round().abs() as i64;
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn scale_alpha(argb: u32, fade: f32) -> u32 {
    let a = (((argb >> 24) & 0xFF) as f32 * fade).clamp(0.0, 255.0) as u32;
    (a << 24) | (argb & 0x00FF_FFFF)
}

fn render_goggle_box(
    hud: &mut GogglesHudState,
    draw: &mut dyn DrawContext,
    goggles_item: Option<ItemKey>,
    lines: &[Vec<(String, u32)>],
) {
    if lines.is_empty() {
        hud.hover_frames = 0;
        return;
    }

    hud.hover_frames = hud.hover_frames.saturating_add(1);
    let fade = (hud.hover_frames as f32 / 18.0).clamp(0.0, 1.0);
    let slide = (1.0 - fade).powi(3) * 8.0;

    let icon_pad = 18.0f32;
    let mut width = 0.0f32;
    for segs in lines {
        let mut lw = icon_pad;
        for (txt, _) in segs {
            lw += draw.text_width(txt);
        }
        width = width.max(lw);
    }
    let height = 8.0 + if lines.len() > 1 { 2.0 + (lines.len() - 1) as f32 * 10.0 } else { 0.0 };

    let [sw, sh] = draw.size();
    let x = ((sw * 0.5).floor() + 24.0 + slide).min(sw - width - 12.0);
    let y = ((sh * 0.5).floor() - 12.0).clamp(6.0, sh - height - 8.0);

    // Exact BoxElement / GoggleOverlayRenderer vanilla tooltip colors (`goggles.rs` lines 616-646)
    let bg = scale_alpha(0xB410_0010, fade);
    let top = scale_alpha(0x5050_00FF, fade);
    let bottom = scale_alpha(0x5028_007F, fade);

    draw.fill([x - 3.0, y - 4.0, width + 6.0, 1.0], bg);
    draw.fill([x - 3.0, y + height + 3.0, width + 6.0, 1.0], bg);
    draw.fill([x - 3.0, y - 3.0, width + 6.0, height + 6.0], bg);
    draw.fill([x - 4.0, y - 3.0, 1.0, height + 6.0], bg);
    draw.fill([x + width + 3.0, y - 3.0, 1.0, height + 6.0], bg);

    draw.fill_gradient([x - 3.0, y - 2.0, 1.0, height + 4.0], top, bottom);
    draw.fill_gradient([x + width + 2.0, y - 2.0, 1.0, height + 4.0], top, bottom);
    draw.fill([x - 3.0, y - 3.0, width + 6.0, 1.0], top);
    draw.fill([x - 3.0, y + height + 2.0, width + 6.0, 1.0], bottom);

    if let Some(key) = goggles_item {
        draw.item(key, [x - 1.0, y - 2.0], 16.0);
    }

    let mut cur_y = y;
    for (idx, segs) in lines.iter().enumerate() {
        let mut cur_x = x + icon_pad;
        for (txt, col) in segs {
            draw.text(txt, [cur_x, cur_y], *col, true);
            cur_x += draw.text_width(txt);
        }
        if idx == 0 {
            cur_y += 2.0;
        }
        cur_y += 10.0;
    }
}

/// Exact 1:1 Create 6.0.10 GoggleOverlayRenderer for Kinetic blocks!
pub fn draw_goggles_overlay(
    hud: &mut GogglesHudState,
    draw: &mut dyn DrawContext,
    goggles_item: Option<ItemKey>,
    rec: &KineticRecord,
    wearing_goggles: bool,
) {
    let is_gauge = matches!(
        rec.block_id.as_str(),
        "create:speedometer" | "create:stressometer"
    );
    let is_overstressed = rec.status == Status::Overstressed;

    if !wearing_goggles && !is_gauge && !is_overstressed {
        hud.hover_frames = 0;
        return;
    }

    let is_generator = rec.is_generator();
    let impact_per_rpm = rec.to_engine_node().impact();
    let is_consumer = impact_per_rpm > 0.0;

    let mut lines: Vec<Vec<(String, u32)>> = Vec::new();

    if is_overstressed {
        lines.push(vec![("Network Overstressed".to_owned(), 0xFFFF_5555)]);
        lines.push(vec![
            (format!("{}su", format_commas(rec.stress_used)), 0xFFFF_5555),
            (" / ".to_owned(), 0xFFAA_AAAA),
            (format!("{}su", format_commas(rec.stress_capacity)), 0xFF55_FFFF),
        ]);
    } else if is_generator && wearing_goggles {
        let cap_per_rpm = match rec.block_id.as_str() {
            "create:creative_motor" => 16384.0,
            "create:large_water_wheel" => 128.0,
            "create:water_wheel" => 32.0,
            "create:hand_crank" => 8.0,
            _ => 0.0,
        };
        let gen_su = cap_per_rpm * rec.rpm.abs();
        lines.push(vec![("Generator Stats:".to_owned(), 0xFFFF_FFFF)]);
        lines.push(vec![(" Kinetic Stress Capacity:".to_owned(), 0xFFAA_AAAA)]);
        lines.push(vec![
            (format!(" {}su", format_commas(gen_su)), 0xFF55_FFFF),
            (" at current speed".to_owned(), 0xFF55_5555),
        ]);
    } else if is_consumer && wearing_goggles {
        // Exact match to `vid_actual.mp4` 01:04, 01:10, 01:47:
        // Line 1: "Kinetic Stats:" (white)
        // Line 2: " Kinetic Stress Impact:" (gray)
        // Line 3: " 416su" (aqua) + " at current speed" (dark gray)
        let used_su = impact_per_rpm * rec.rpm.abs();
        lines.push(vec![("Kinetic Stats:".to_owned(), 0xFFFF_FFFF)]);
        lines.push(vec![(" Kinetic Stress Impact:".to_owned(), 0xFFAA_AAAA)]);
        lines.push(vec![
            (format!(" {}su", format_commas(used_su)), 0xFF55_FFFF),
            (" at current speed".to_owned(), 0xFF55_5555),
        ]);
    } else if is_gauge || wearing_goggles {
        lines.push(vec![("Kinetic Network Stats:".to_owned(), 0xFFFF_FFFF)]);
        let speed_col = if rec.rpm.abs() >= 100.0 {
            0xFFFF_55FF
        } else if rec.rpm.abs() >= 30.0 {
            0xFF55_FFFF
        } else if rec.rpm.abs() >= 1.0 {
            0xFF55_FF55
        } else {
            0xFF55_5555
        };
        lines.push(vec![
            (" Speed: ".to_owned(), 0xFFAA_AAAA),
            (format!("{} RPM", format_commas(rec.rpm)), speed_col),
        ]);
        lines.push(vec![
            (" Stress: ".to_owned(), 0xFFAA_AAAA),
            (format!("{}su", format_commas(rec.stress_used)), 0xFF55_FFFF),
            (" / ".to_owned(), 0xFF55_5555),
            (format!("{}su", format_commas(rec.stress_capacity)), 0xFF55_FFFF),
        ]);
    }

    render_goggle_box(hud, draw, goggles_item, &lines);
}

/// Exact 1:1 Create 6.0.10 `BasinBlockEntity.addToGoggleTooltip` (`basin_tooltip.rs` + `vid_actual` 02:29-02:51):
/// - `Basin Contents:` (white)
/// - ` Copper Ingot x1` (gray + green)
/// - ` Water 1,000mB` (gray + blue `0xFF55_55FF`)
pub fn draw_basin_goggles_overlay(
    hud: &mut GogglesHudState,
    draw: &mut dyn DrawContext,
    goggles_item: Option<ItemKey>,
    basin: &BasinState,
    wearing_goggles: bool,
) {
    if !wearing_goggles || basin.is_empty() {
        hud.hover_frames = 0;
        return;
    }

    let mut lines: Vec<Vec<(String, u32)>> = Vec::new();
    lines.push(vec![("Basin Contents:".to_owned(), 0xFFFF_FFFF)]);

    for item in &basin.items {
        if item.count == 0 {
            continue;
        }
        lines.push(vec![
            (format!(" {}", display_item_name(&item.item_id)), 0xFFAA_AAAA),
            (format!(" x{}", item.count), 0xFF55_FF55),
        ]);
    }

    if let Some((fluid_id, amt)) = &basin.fluid {
        if *amt > 0 {
            lines.push(vec![
                (format!(" {} ", display_fluid_name(fluid_id)), 0xFFAA_AAAA),
                (format!("{}mB", format_commas(*amt as f32)), 0xFF55_55FF),
            ]);
        }
    }

    if lines.len() <= 1 {
        hud.hover_frames = 0;
        return;
    }

    render_goggle_box(hud, draw, goggles_item, &lines);
}
