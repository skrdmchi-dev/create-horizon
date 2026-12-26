//! Items whose own data changes how they look (enchantment glint, dyed leather, potions, armour
//! trims) are drawn by the game's item renderer. Only block entities get to use it, so every block
//! that shows items has one. It holds nothing, and all other items stay on the faster model batches.
use mod_api::*;
use std::collections::HashMap;
use std::sync::Arc;

/// The blocks whose block entity draws. Any one of them in view draws the items of all.
const SHOWS_ITEMS: [&str; 15] = [
    "create:depot",
    "create:belt",
    "create:basin",
    "create:deployer",
    "create:mechanical_saw",
    "create:mechanical_crafter",
    crate::arm_hooks::ID,
    "create:chute",
    "create:smart_chute",
    "create:andesite_funnel",
    "create:brass_funnel",
    "create:andesite_belt_funnel",
    "create:brass_belt_funnel",
    "create:andesite_tunnel",
    "create:brass_tunnel",
];

pub fn register(registrar: &mut dyn Registrar) {
    let blocks = SHOWS_ITEMS.map(str::to_owned).to_vec();
    let kind = registrar.declare_block_entity_type("shown_items", blocks);
    if let Err(error) = registrar.attach_block_entity_part(&kind, "create_shown_items", Arc::new(ShownItems)) {
        eprintln!("[create] items with data are drawn plain: {error:?}");
    }
}

struct ShownItems;

#[horizon_mod]
impl BlockPart for ShownItems {}

#[horizon_mod]
impl BlockEntityPart for ShownItems {
    fn block_entity_submit(&self, _host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        if let Ok(mut st) = crate::state().lock() {
            st.models.real_items.draw(event.pos, event.draw);
        }
    }
}

/// One item, waiting for the next block entity to draw it.
#[derive(Clone)]
struct Shown {
    stack: ItemStack,
    /// The block its pose starts from.
    pos: [i32; 3],
    /// Rows of the turn and scale, then the place.
    pose: ([[f32; 3]; 3], [f32; 3]),
    display: &'static str,
    light: u32,
}

#[derive(Clone, Default)]
pub struct RealItems {
    waiting: Vec<Shown>,
    /// A block entity drew since the last frame. Without one (a world from before they existed)
    /// the plain models are better than nothing.
    drawing: bool,
    ready: bool,
    /// Each item without data, and whether even that glints, as a Nether Star does.
    plain: HashMap<String, Option<(ItemStack, bool)>>,
}

impl RealItems {
    /// The start of a frame.
    pub fn frame(&mut self) {
        self.waiting.clear();
        self.ready = std::mem::take(&mut self.drawing);
    }

    /// Queues an item that the plain model would get wrong. False: draw the plain model.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        host: &dyn Host,
        id: &str,
        stack: Option<&ItemStack>,
        pos: [i32; 3],
        pose: ([[f32; 3]; 3], [f32; 3]),
        display: &'static str,
        light: LightCoords,
    ) -> bool {
        // What is in a package doesn't show.
        if !self.ready || crate::packages::is_package(id) {
            return false;
        }
        if !self.plain.contains_key(id) {
            let plain = crate::make_stack(host, id, 1);
            let plain = plain.map(|s| {
                let glints = ItemResource::of(&s).foil(host);
                (s, glints)
            });
            self.plain.insert(id.to_owned(), plain);
        }
        let Some(Some((plain, glints))) = self.plain.get(id) else { return false };
        let mut one = stack.unwrap_or(plain).clone();
        if one.set_count(1).is_err() || !glints && one == *plain {
            return false;
        }
        let light = 16 * u32::from(light.sky) | 16 * u32::from(light.block) << 8;
        self.waiting.push(Shown { stack: one, pos, pose, display, light });
        true
    }

    /// `block_entity_submit` of the block at `at`.
    pub fn draw(&mut self, at: [i32; 3], draw: &mut dyn BlockEntityDrawContext) {
        self.drawing = true;
        for item in self.waiting.drain(..) {
            let Some(display) = ItemDisplayContext::from_name(item.display) else { continue };
            let (m, t) = item.pose;
            let ([axis_x, axis_y, axis_z], degrees, scale) = turn_of(m);
            draw.push();
            draw.translate(std::array::from_fn(|i| (item.pos[i] - at[i]) as f32 + t[i]));
            draw.rotate_about([axis_x, axis_y, axis_z], degrees, [0.0; 3]);
            draw.scale([scale; 3]);
            draw.set_light(item.light);
            draw.item(&item.stack, display, None, 0);
            draw.pop();
        }
    }
}

/// The axis, the degrees and the scale of a turn with an even scale.
fn turn_of(m: [[f32; 3]; 3]) -> ([f32; 3], f32, f32) {
    let scale = (m[0][0].powi(2) + m[1][0].powi(2) + m[2][0].powi(2)).sqrt();
    if scale < 1e-6 {
        return ([0.0, 1.0, 0.0], 0.0, 0.0);
    }
    let m = m.map(|row| row.map(|v| v / scale));
    // A quaternion, from its largest part so that half turns stay exact.
    let squares = [
        1.0 + m[0][0] + m[1][1] + m[2][2],
        1.0 + m[0][0] - m[1][1] - m[2][2],
        1.0 - m[0][0] + m[1][1] - m[2][2],
        1.0 - m[0][0] - m[1][1] + m[2][2],
    ];
    let largest = (0..4).max_by(|a, b| squares[*a].total_cmp(&squares[*b])).unwrap_or(0);
    let twist = [m[2][1] - m[1][2], m[0][2] - m[2][0], m[1][0] - m[0][1]];
    let (xy, xz, yz) = (m[0][1] + m[1][0], m[0][2] + m[2][0], m[1][2] + m[2][1]);
    let s = squares[largest];
    let [w, x, y, z] = match largest {
        0 => [s, twist[0], twist[1], twist[2]],
        1 => [twist[0], s, xy, xz],
        2 => [twist[1], xy, s, yz],
        _ => [twist[2], xz, yz, s],
    };
    let length = (x * x + y * y + z * z).sqrt();
    if length < 1e-6 {
        return ([0.0, 1.0, 0.0], 0.0, scale);
    }
    ([x / length, y / length, z / length], 2.0 * length.atan2(w).to_degrees(), scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix([x, y, z]: [f32; 3], degrees: f32, scale: f32) -> [[f32; 3]; 3] {
        let (s, c) = degrees.to_radians().sin_cos();
        let t = 1.0 - c;
        [
            [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
            [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
            [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
        ]
        .map(|row| row.map(|v| v * scale))
    }

    #[test]
    fn a_turn_comes_back_out_of_its_matrix() {
        let slanted = [0.6, 0.0, 0.8];
        for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], slanted, [0.0, -1.0, 0.0]] {
            for degrees in [0.0, 20.0, 90.0, 179.0, 180.0, 270.0, 350.0] {
                let m = matrix(axis, degrees, 0.5);
                let (a, d, s) = turn_of(m);
                let back = matrix(a, d, s);
                for (row, wanted) in back.iter().flatten().zip(m.iter().flatten()) {
                    assert!((row - wanted).abs() < 1e-4, "{axis:?} by {degrees}: {back:?}");
                }
            }
        }
    }
}
