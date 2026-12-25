//! Create's 3D machines drawn inside a recipe page (`AnimatedKinetics`, `GuiGameElement`): block
//! models read from the resources, posed as the original's `PoseStack` poses them, shaded by its
//! two lights and handed to the game as textured quads.

use std::collections::HashMap;
use std::sync::Arc;

use mod_api::serde_json::{self, Value};
use mod_api::*;

/// One face of a model: its texture, its corners in blocks, its texture coordinates (0 to 1).
pub struct Face {
    sprite: String,
    pos: [[f32; 3]; 4],
    uv: [[f32; 2]; 4],
    normal: [f32; 3],
}

pub type Model = Arc<Vec<Face>>;

/// A `PoseStack` entry: rows of a 3x4 matrix. Every method multiplies from the right, as there.
#[derive(Clone, Copy)]
pub struct Pose([[f32; 4]; 3]);

#[derive(Clone, Copy)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Pose {
    pub const IDENTITY: Pose = Pose([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);

    pub fn translate(mut self, x: f32, y: f32, z: f32) -> Self {
        for r in &mut self.0 {
            r[3] += r[0] * x + r[1] * y + r[2] * z;
        }
        self
    }
    pub fn scale3(mut self, x: f32, y: f32, z: f32) -> Self {
        for r in &mut self.0 {
            r[0] *= x;
            r[1] *= y;
            r[2] *= z;
        }
        self
    }
    pub fn scale(self, s: f32) -> Self {
        self.scale3(s, s, s)
    }
    /// `Axis.*P.rotationDegrees`.
    pub fn rotate(mut self, axis: Axis, degrees: f32) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        let (a, b) = match axis {
            Axis::X => (1, 2),
            Axis::Y => (2, 0),
            Axis::Z => (0, 1),
        };
        for r in &mut self.0 {
            let (u, v) = (r[a], r[b]);
            r[a] = u * c + v * s;
            r[b] = v * c - u * s;
        }
        self
    }
    /// `UIRenderHelper.flipForGuiRender`.
    pub fn flip(self) -> Self {
        self.scale3(1.0, -1.0, 1.0)
    }
    fn point(&self, p: [f32; 3]) -> [f32; 3] {
        self.0.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
    }
    fn normal(&self, n: [f32; 3]) -> [f32; 3] {
        unit(self.0.map(|r| r[0] * n[0] + r[1] * n[1] + r[2] * n[2]))
    }
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 { v.map(|c| c / l) } else { v }
}

/// `AnimatedKinetics.DEFAULT_LIGHTING` through the item shader's `minecraft_mix_light`.
fn light(n: [f32; 3]) -> f32 {
    let lamp = |yaw: f32, pitch: f32| {
        let (sy, cy) = yaw.to_radians().sin_cos();
        // `Axis.XN` turns the other way round.
        let (sp, cp) = (-pitch).to_radians().sin_cos();
        let l = [sy, -cy * sp, cy * cp];
        (l[0] * n[0] + l[1] * n[1] + l[2] * n[2]).max(0.0)
    };
    ((lamp(12.5, -45.0) + lamp(-20.0, -50.0)) * 0.6 + 0.4).min(1.0)
}

fn shaded(argb: u32, s: f32) -> u32 {
    let ch = |k: u32| ((((argb >> k) & 255) as f32 * s) as u32).min(255) << k;
    (argb & 0xFF00_0000) | ch(0) | ch(8) | ch(16)
}

/// The quads of one page's machine, in the page's own pixels (x right, y down, z to the viewer).
#[derive(Default)]
pub struct Stage {
    quads: Vec<SceneTexturedQuad>,
}

impl Stage {
    fn face(&mut self, sprite: &str, pose: &Pose, pos: &[[f32; 3]; 4], uv: [[f32; 2]; 4], normal: [f32; 3], tint: u32) {
        let n = pose.normal(normal);
        // The original's render types leave out what faces away.
        if n[2] <= 0.0 {
            return;
        }
        // The scene looks along +z with x to the left and y up: the page mirrored in a point.
        let corners = pos.map(|p| pose.point(p).map(|c| -c));
        self.quads.push(SceneTexturedQuad::new(sprite, corners, uv, shaded(tint, light(n))));
    }

    pub fn model(&mut self, model: &Model, pose: &Pose) {
        for f in model.iter() {
            self.face(&f.sprite, pose, &f.pos, f.uv, f.normal, 0xFFFF_FFFF);
        }
    }

    /// The Blaze Burner's flame: its texture swapped for the scrolling one, twice the size.
    pub fn flame(&mut self, model: &Model, pose: &Pose, sprite: &str, scroll: [f32; 2]) {
        for f in model.iter() {
            let uv = f.uv.map(|[u, v]| [(u / 2.0 + scroll[0] / 2.0).clamp(0.0, 1.0), (v / 2.0 + scroll[1] / 2.0).clamp(0.0, 1.0)]);
            self.face(sprite, pose, &f.pos, uv, f.normal, 0xFFFF_FFFF);
        }
    }

    /// `FluidRenderHelper.renderFluidBox`: the still texture on every side, a tile per block.
    pub fn fluid_box(&mut self, pose: &Pose, sprite: &str, tint: u32, min: [f32; 3], max: [f32; 3]) {
        // (normal axis, side, the axis u runs along, the axis v runs along)
        for (n, positive, u, v) in [(0, true, 2, 1), (0, false, 2, 1), (1, true, 0, 2), (2, true, 0, 1), (2, false, 0, 1)] {
            let mut normal = [0.0; 3];
            normal[n] = if positive { 1.0 } else { -1.0 };
            let depth = if positive { max[n] } else { min[n] };
            let mut u0 = min[u];
            while u0 < max[u] - 1e-4 {
                let u1 = (u0.floor() + 1.0).min(max[u]);
                let mut v0 = min[v];
                while v0 < max[v] - 1e-4 {
                    let v1 = (v0.floor() + 1.0).min(max[v]);
                    let at = |a: f32, b: f32| {
                        let mut p = [0.0; 3];
                        p[n] = depth;
                        p[u] = a;
                        p[v] = b;
                        p
                    };
                    let (fu, fv) = (u0.floor(), v0.floor());
                    let tex = |a: f32, b: f32| [(a - fu).clamp(0.0, 1.0), if v == 1 { 1.0 - (b - fv) } else { b - fv }.clamp(0.0, 1.0)];
                    self.face(
                        sprite,
                        pose,
                        &[at(u0, v0), at(u0, v1), at(u1, v1), at(u1, v0)],
                        [tex(u0, v0), tex(u0, v1), tex(u1, v1), tex(u1, v0)],
                        normal,
                        tint,
                    );
                    v0 = v1;
                }
                u0 = u1;
            }
        }
    }

    /// Draws what was staged, with the page's corner at `o`, cut to `clip` (x, y, w, h).
    pub fn draw(self, draw: &mut dyn DrawContext, o: [f32; 2], clip: [f32; 4]) {
        if self.quads.is_empty() {
            return;
        }
        let rect = [clip[0], clip[1], clip[0] + clip[2], clip[1] + clip[3]];
        let middle = [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0];
        let view = SceneView::new([o[0] - middle[0], o[1] - middle[1], 0.0], 0.0, 0.0, 1.0);
        if let Err(why) = draw.draw_scene_with_quads(rect, &Scene::new(Vec::new()), view, &self.quads) {
            static TOLD: std::sync::Once = std::sync::Once::new();
            TOLD.call_once(|| eprintln!("[create] a recipe page's machine was refused: {why:?}"));
        }
    }
}

// ---------------------------------------------------------------- reading models

/// The models read so far.
#[derive(Default)]
pub struct Models {
    made: HashMap<String, Model>,
}

fn read(host: &dyn ClientHost, id: &str) -> Option<Vec<u8>> {
    Identifier::parse(id).ok().and_then(|i| host.resource(PackType::ClientResources, &i)).map(|b| b.to_vec())
}

/// `id` with its namespace, and `folder` before its path.
fn in_folder(id: &str, folder: &str, end: &str) -> String {
    let (space, path) = id.split_once(':').unwrap_or(("minecraft", id));
    format!("{space}:{folder}/{path}{end}")
}

impl Models {
    pub fn clear(&mut self) {
        self.made.clear();
    }

    /// Model `id` (`create:block/shaft`) turned as a block state's `x` and `y` turn it.
    pub fn get(&mut self, host: &dyn ClientHost, id: &str, x: f32, y: f32) -> Model {
        let key = format!("{id}|{x}|{y}");
        if let Some(m) = self.made.get(&key) {
            return m.clone();
        }
        let mut faces = load(host, id);
        if x != 0.0 || y != 0.0 {
            let turn = Pose::IDENTITY.translate(0.5, 0.5, 0.5).rotate(Axis::Y, -y).rotate(Axis::X, -x).translate(-0.5, -0.5, -0.5);
            for f in &mut faces {
                f.pos = f.pos.map(|p| turn.point(p));
                f.normal = turn.normal(f.normal);
            }
        }
        let m = Arc::new(faces);
        self.made.insert(key, m.clone());
        m
    }

    /// The model of block `id` in its default state (a log stands upright).
    pub fn block(&mut self, host: &dyn ClientHost, id: &str) -> Model {
        let key = format!("block {id}");
        if let Some(m) = self.made.get(&key) {
            return m.clone();
        }
        let first = |v: &Value| if let Value::Array(a) = v { a.first().cloned() } else { Some(v.clone()) };
        let chosen = read(host, &in_folder(id, "blockstates", ".json"))
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|state| {
                let variants = state.get("variants")?.as_object()?;
                let named = |part: &str| variants.iter().find(|(k, _)| k.split(',').any(|p| p == part)).map(|(_, v)| v);
                variants.get("").or_else(|| named("axis=y")).or_else(|| named("facing=north")).or_else(|| variants.values().next()).and_then(first)
            });
        let turn = |c: &Value, k: &str| c.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let m = match chosen {
            Some(c) => self.get(host, c.get("model").and_then(Value::as_str).unwrap_or(""), turn(&c, "x"), turn(&c, "y")),
            None => Arc::new(Vec::new()),
        };
        self.made.insert(key, m.clone());
        m
    }
}

fn load(host: &dyn ClientHost, id: &str) -> Vec<Face> {
    let mut textures: HashMap<String, String> = HashMap::new();
    let mut elements: Option<Value> = None;
    let mut obj: Option<(String, bool)> = None;
    let mut next = Some(id.to_string());
    for _ in 0..16 {
        let Some(name) = next.take() else { break };
        let Some(json) = read(host, &in_folder(&name, "models", ".json")).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { break };
        if let Some(t) = json.get("textures").and_then(Value::as_object) {
            for (k, v) in t {
                if let Some(v) = v.as_str().or_else(|| v.get("sprite").and_then(Value::as_str)) {
                    textures.entry(k.clone()).or_insert_with(|| v.to_string());
                }
            }
        }
        if elements.is_none() && obj.is_none() {
            elements = json.get("elements").cloned();
            if json.get("loader").and_then(Value::as_str) == Some("neoforge:obj")
                && let Some(m) = json.get("model").and_then(Value::as_str)
            {
                obj = Some((m.to_string(), json.get("flip_v").and_then(Value::as_bool).unwrap_or(false)));
            }
        }
        next = json.get("parent").and_then(Value::as_str).map(str::to_string);
    }
    let sprite = |name: &str| -> String {
        let mut t = name.to_string();
        for _ in 0..8 {
            match t.strip_prefix('#') {
                Some(k) => t = textures.get(k).cloned().unwrap_or_default(),
                None => break,
            }
        }
        if t.contains(':') { t } else { format!("minecraft:{t}") }
    };
    let faces = match (&obj, &elements) {
        (Some((file, flip)), _) => obj_faces(host, file, *flip, &sprite),
        (None, Some(Value::Array(list))) => list.iter().flat_map(|e| element_faces(e, &sprite)).collect(),
        _ => Vec::new(),
    };
    if faces.is_empty() {
        eprintln!("[create] the recipe pages found no model {id}");
    }
    faces
}

fn floats<const N: usize>(v: Option<&Value>) -> Option<[f32; N]> {
    let a = v?.as_array()?;
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_f64()? as f32;
    }
    Some(out)
}

/// `FaceBakery.bakeQuad` of each face of a model's box.
fn element_faces(e: &Value, sprite: &dyn Fn(&str) -> String) -> Vec<Face> {
    let (Some(from), Some(to)) = (floats::<3>(e.get("from")), floats::<3>(e.get("to"))) else { return Vec::new() };
    let mut turn = Pose::IDENTITY;
    if let Some(r) = e.get("rotation")
        && let Some(o) = floats::<3>(r.get("origin")).map(|o| o.map(|c| c / 16.0))
    {
        let angle = r.get("angle").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let grow = if r.get("rescale").and_then(Value::as_bool).unwrap_or(false) { 1.0 / angle.to_radians().cos() } else { 1.0 };
        let (axis, s) = match r.get("axis").and_then(Value::as_str) {
            Some("x") => (Axis::X, [1.0, grow, grow]),
            Some("z") => (Axis::Z, [grow, grow, 1.0]),
            _ => (Axis::Y, [grow, 1.0, grow]),
        };
        turn = turn.translate(o[0], o[1], o[2]).rotate(axis, angle).scale3(s[0], s[1], s[2]).translate(-o[0], -o[1], -o[2]);
    }
    let [x0, y0, z0] = from;
    let [x1, y1, z1] = to;
    let mut out = Vec::new();
    for (side, face) in e.get("faces").and_then(Value::as_object).into_iter().flatten() {
        // `FaceInfo`'s corners, and `BlockElement.uvsByFace`.
        let (corners, uv, normal) = match side.as_str() {
            "down" => ([[x0, y0, z1], [x0, y0, z0], [x1, y0, z0], [x1, y0, z1]], [x0, 16.0 - z1, x1, 16.0 - z0], [0.0, -1.0, 0.0]),
            "up" => ([[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]], [x0, z0, x1, z1], [0.0, 1.0, 0.0]),
            "north" => ([[x1, y1, z0], [x1, y0, z0], [x0, y0, z0], [x0, y1, z0]], [16.0 - x1, 16.0 - y1, 16.0 - x0, 16.0 - y0], [0.0, 0.0, -1.0]),
            "south" => ([[x0, y1, z1], [x0, y0, z1], [x1, y0, z1], [x1, y1, z1]], [x0, 16.0 - y1, x1, 16.0 - y0], [0.0, 0.0, 1.0]),
            "west" => ([[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]], [z0, 16.0 - y1, z1, 16.0 - y0], [-1.0, 0.0, 0.0]),
            "east" => ([[x1, y1, z1], [x1, y0, z1], [x1, y0, z0], [x1, y1, z0]], [16.0 - z1, 16.0 - y1, 16.0 - z0, 16.0 - y0], [1.0, 0.0, 0.0]),
            _ => continue,
        };
        let uv = floats::<4>(face.get("uv")).unwrap_or(uv).map(|c| (c / 16.0).clamp(0.0, 1.0));
        let quarter = (face.get("rotation").and_then(Value::as_f64).unwrap_or(0.0) / 90.0) as usize;
        let mut uvs = [[0.0; 2]; 4];
        for (i, c) in uvs.iter_mut().enumerate() {
            let k = (i + quarter) % 4;
            *c = [if k < 2 { uv[0] } else { uv[2] }, if k == 0 || k == 3 { uv[1] } else { uv[3] }];
        }
        out.push(Face {
            sprite: sprite(face.get("texture").and_then(Value::as_str).unwrap_or("")),
            pos: corners.map(|p| turn.point(p.map(|c| c / 16.0))),
            uv: uvs,
            normal: turn.normal(normal),
        });
    }
    out
}

/// The faces of an OBJ model, its materials naming the JSON model's textures.
fn obj_faces(host: &dyn ClientHost, file: &str, flip_v: bool, sprite: &dyn Fn(&str) -> String) -> Vec<Face> {
    let text = |id: &str| read(host, id).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let nums = |l: &str| -> Vec<f32> { l.split_whitespace().skip(1).filter_map(|n| n.parse().ok()).collect() };
    let (mut v, mut vt, mut out) = (Vec::new(), Vec::new(), Vec::new());
    let mut materials: HashMap<String, String> = HashMap::new();
    let mut now = String::new();
    for line in text(file).lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("mtllib") => {
                let folder = file.rsplit_once('/').map_or("", |f| f.0);
                let mut name = String::new();
                for l in text(&format!("{folder}/{}", words.next().unwrap_or(""))).lines() {
                    let mut w = l.split_whitespace();
                    match (w.next(), w.next()) {
                        (Some("newmtl"), Some(n)) => name = n.to_string(),
                        (Some("map_Kd"), Some(t)) => {
                            materials.insert(name.clone(), sprite(t));
                        }
                        _ => {}
                    }
                }
            }
            Some("usemtl") => now = words.next().and_then(|m| materials.get(m)).cloned().unwrap_or_default(),
            Some("v") => {
                let n = nums(line);
                v.push([n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0), n.get(2).copied().unwrap_or(0.0)]);
            }
            Some("vt") => {
                let n = nums(line);
                let t = n.get(1).copied().unwrap_or(0.0);
                vt.push([n.first().copied().unwrap_or(0.0).clamp(0.0, 1.0), if flip_v { 1.0 - t } else { t }.clamp(0.0, 1.0)]);
            }
            Some("f") => {
                let at = |i: Option<&str>, len: usize| i.and_then(|i| i.parse::<usize>().ok()).filter(|i| (1..=len).contains(i)).map(|i| i - 1);
                let corners: Vec<([f32; 3], [f32; 2])> = words
                    .filter_map(|w| {
                        let mut p = w.split('/');
                        let a = at(p.next(), v.len())?;
                        Some((v[a], at(p.next(), vt.len()).map_or([0.0; 2], |t| vt[t])))
                    })
                    .collect();
                if corners.len() < 3 {
                    continue;
                }
                let c = |i: usize| corners[i.min(corners.len() - 1)];
                let pos = [c(0).0, c(1).0, c(2).0, c(3).0];
                let side = |a: [f32; 3], b: [f32; 3]| [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let (a, b) = (side(pos[0], pos[1]), side(pos[0], pos[2]));
                let normal = unit([a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]);
                out.push(Face { sprite: now.clone(), pos, uv: [c(0).1, c(1).1, c(2).1, c(3).1], normal });
            }
            _ => {}
        }
    }
    out
}
