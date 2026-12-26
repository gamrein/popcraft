use popcraft_core::{Document, MechanismId, Panel3D, Rgb};
use popcraft_math::{Vec2, Vec3};
use std::fmt::Write;

/// Simple orbit camera for headless 3D pop-up card previews.
#[derive(Debug, Clone, Copy)]
pub struct Camera3D {
    pub target: Vec3,
    pub yaw_rad: f64,
    pub pitch_rad: f64,
    pub distance: f64,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.0, 95.0, 15.0),
            yaw_rad: -0.58,
            pitch_rad: 0.42,
            distance: 430.0,
        }
    }
}

impl Camera3D {
    /// Projects a 3D point into 2D screen coordinates `(x, y, depth)` inside a rectangle.
    pub fn project(self, p: Vec3, cx: f64, cy: f64, scale: f64) -> (f64, f64, f64) {
        let rel = p - self.target;
        // Rotate world so camera looks from front-above at the open card
        let (sy, cyaw) = self.yaw_rad.sin_cos();
        let rx = rel.x * cyaw - rel.z * sy;
        let rz0 = rel.x * sy + rel.z * cyaw;
        let ry0 = rel.y;

        let (sp, cp) = self.pitch_rad.sin_cos();
        let ry = ry0 * cp - rz0 * sp;
        let rz = ry0 * sp + rz0 * cp;

        let persp = self.distance / (self.distance - rz).max(40.0);
        let sx = cx + rx * scale * persp;
        let sy_scr = cy - ry * scale * persp;
        (sx, sy_scr, rz)
    }

    /// Unit vector pointing from the camera target toward the camera eye in world space.
    pub fn view_dir(self) -> Vec3 {
        let (sy, cyaw) = self.yaw_rad.sin_cos();
        let (sp, cp) = self.pitch_rad.sin_cos();
        Vec3::new(sy * cp, sp, cyaw * cp).normalized()
    }

    /// World-space position of the camera eye corresponding to [`Self::project`].
    pub fn eye_pos(self) -> Vec3 {
        self.target + self.view_dir() * self.distance
    }
}

pub fn shade_color(c: Rgb, normal: Vec3) -> Rgb {
    let light = Vec3::new(0.45, 0.55, 0.70).normalized();
    let ndl = normal.dot(light).abs();
    let factor = 0.58 + 0.42 * ndl;
    Rgb::new(
        (f64::from(c.r) * factor).clamp(0.0, 255.0) as u8,
        (f64::from(c.g) * factor).clamp(0.0, 255.0) as u8,
        (f64::from(c.b) * factor).clamp(0.0, 255.0) as u8,
    )
}

pub fn panel_normal(p: &Panel3D) -> Vec3 {
    if p.vertices.len() < 3 {
        return Vec3::Z;
    }
    (p.vertices[1] - p.vertices[0])
        .cross(p.vertices[2] - p.vertices[0])
        .normalized()
}

/// Returns the sort layer for a panel relative to the camera:
/// - `0`: front-facing base card page (always behind pop-up objects)
/// - `1`: pop-up mechanism panel
/// - `2`: back-facing base card page (always occludes pop-up objects behind it)
pub fn panel_sort_layer(p: &Panel3D, view_dir: Vec3) -> u8 {
    if !p.is_base_page {
        return 1;
    }
    if panel_normal(p).dot(view_dir) > 0.0 {
        0
    } else {
        2
    }
}

/// 3D render polygon piece emitted in exact back-to-front order for both the headless SVG
/// renderer and the native `egui` desktop viewport.
#[derive(Debug, Clone)]
pub struct RenderSubPoly {
    pub layer: u8,
    pub depth: f64,
    pub is_base: bool,
    pub mechanism_id: Option<MechanismId>,
    pub fill: Rgb,
    pub points: Vec<(f64, f64)>,
    pub texture_slot: Option<String>,
    pub uvs: Vec<(f32, f32)>,
    /// Outer border edge segments belonging to this polygon (empty for interior BSP splits
    /// and for textured/contoured panels).
    pub border_edges: Vec<((f64, f64), (f64, f64))>,
}

const BSP_EPS: f64 = 1e-3;
const MAX_BSP_DEPTH: usize = 48;
const MAX_BSP_NODES: usize = 4096;

#[derive(Debug, Clone)]
struct BspPoly {
    verts: Vec<Vec3>,
    uvs: Vec<Vec2>,
    edge_is_border: Vec<bool>,
    normal: Vec3,
    d: f64,
    fill: Rgb,
    mechanism_id: Option<MechanismId>,
    texture_slot: Option<String>,
    orig_index: usize,
}

enum SplitResult {
    Front(BspPoly),
    Back(BspPoly),
    Coplanar(BspPoly),
    Split(BspPoly, BspPoly),
}

enum BspNode {
    Branch {
        normal: Vec3,
        d: f64,
        coplanar: Vec<BspPoly>,
        front: Option<Box<BspNode>>,
        back: Option<Box<BspNode>>,
    },
    Leaf(Vec<BspPoly>),
}

fn poly_plane(verts: &[Vec3]) -> Option<(Vec3, f64)> {
    if verts.len() < 3 {
        return None;
    }
    let mut n = Vec3::ZERO;
    let count = verts.len();
    for i in 0..count {
        let a = verts[i];
        let b = verts[(i + 1) % count];
        n.x += (a.y - b.y) * (a.z + b.z);
        n.y += (a.z - b.z) * (a.x + b.x);
        n.z += (a.x - b.x) * (a.y + b.y);
    }
    let len = n.len();
    if len < 1e-6 {
        return None;
    }
    let normal = n * (1.0 / len);
    Some((normal, normal.dot(verts[0])))
}

fn poly_area(verts: &[Vec3]) -> f64 {
    if verts.len() < 3 {
        return 0.0;
    }
    let mut sum = Vec3::ZERO;
    let v0 = verts[0];
    for i in 1..(verts.len() - 1) {
        sum += (verts[i] - v0).cross(verts[i + 1] - v0);
    }
    0.5 * sum.len()
}

fn build_frag(
    src: &BspPoly,
    raw_verts: &[Vec3],
    raw_uvs: &[Vec2],
    raw_border: &[bool],
) -> Option<BspPoly> {
    let has_uv = !raw_uvs.is_empty();
    let mut verts: Vec<Vec3> = Vec::with_capacity(raw_verts.len());
    let mut uvs: Vec<Vec2> = if has_uv {
        Vec::with_capacity(raw_uvs.len())
    } else {
        Vec::new()
    };
    let mut border: Vec<bool> = Vec::with_capacity(raw_border.len());
    for i in 0..raw_verts.len() {
        let v = raw_verts[i];
        if let Some(&prev) = verts.last()
            && prev.dist(v) < 1e-5
        {
            continue;
        }
        verts.push(v);
        if has_uv {
            uvs.push(raw_uvs[i]);
        }
        border.push(raw_border[i]);
    }
    if verts.len() >= 2 && verts[0].dist(*verts.last().unwrap()) < 1e-5 {
        verts.pop();
        if has_uv {
            uvs.pop();
        }
        border.pop();
    }
    if verts.len() < 3 || poly_area(&verts) < 1e-5 {
        return None;
    }
    Some(BspPoly {
        verts,
        uvs,
        edge_is_border: border,
        normal: src.normal,
        d: src.d,
        fill: src.fill,
        mechanism_id: src.mechanism_id,
        texture_slot: src.texture_slot.clone(),
        orig_index: src.orig_index,
    })
}

fn classify_and_split(poly: BspPoly, n: Vec3, d: f64) -> SplitResult {
    let count = poly.verts.len();
    let mut dists = Vec::with_capacity(count);
    let mut has_front = false;
    let mut has_back = false;
    for &v in &poly.verts {
        let s = n.dot(v) - d;
        if s > BSP_EPS {
            has_front = true;
        } else if s < -BSP_EPS {
            has_back = true;
        }
        dists.push(s);
    }
    if !has_front && !has_back {
        return SplitResult::Coplanar(poly);
    }
    if has_front && !has_back {
        return SplitResult::Front(poly);
    }
    if !has_front && has_back {
        return SplitResult::Back(poly);
    }

    let has_uv = poly.uvs.len() == count;
    let mut fv = Vec::with_capacity(count + 1);
    let mut fuv = if has_uv {
        Vec::with_capacity(count + 1)
    } else {
        Vec::new()
    };
    let mut fb = Vec::with_capacity(count + 1);

    let mut bv = Vec::with_capacity(count + 1);
    let mut buv = if has_uv {
        Vec::with_capacity(count + 1)
    } else {
        Vec::new()
    };
    let mut bb = Vec::with_capacity(count + 1);

    for i in 0..count {
        let j = (i + 1) % count;
        let si = dists[i];
        let sj = dists[j];
        let ci = if si > BSP_EPS {
            1
        } else if si < -BSP_EPS {
            -1
        } else {
            0
        };
        let cj = if sj > BSP_EPS {
            1
        } else if sj < -BSP_EPS {
            -1
        } else {
            0
        };
        let edge_b = poly.edge_is_border[i];

        match ci.cmp(&0) {
            std::cmp::Ordering::Greater => {
                fv.push(poly.verts[i]);
                if has_uv {
                    fuv.push(poly.uvs[i]);
                }
                fb.push(edge_b);
            }
            std::cmp::Ordering::Less => {
                bv.push(poly.verts[i]);
                if has_uv {
                    buv.push(poly.uvs[i]);
                }
                bb.push(edge_b);
            }
            std::cmp::Ordering::Equal => {
                fv.push(poly.verts[i]);
                if has_uv {
                    fuv.push(poly.uvs[i]);
                }
                fb.push(if cj < 0 { false } else { edge_b });

                bv.push(poly.verts[i]);
                if has_uv {
                    buv.push(poly.uvs[i]);
                }
                bb.push(if cj > 0 { false } else { edge_b });
            }
        }

        if (ci > 0 && cj < 0) || (ci < 0 && cj > 0) {
            let t = (si / (si - sj)).clamp(0.0, 1.0);
            let vm = poly.verts[i].lerp(poly.verts[j], t);
            let uvm = if has_uv {
                poly.uvs[i] + (poly.uvs[j] - poly.uvs[i]) * t
            } else {
                Vec2::ZERO
            };
            if ci > 0 {
                fv.push(vm);
                bv.push(vm);
                if has_uv {
                    fuv.push(uvm);
                    buv.push(uvm);
                }
                fb.push(false);
                bb.push(edge_b);
            } else {
                bv.push(vm);
                fv.push(vm);
                if has_uv {
                    buv.push(uvm);
                    fuv.push(uvm);
                }
                bb.push(false);
                fb.push(edge_b);
            }
        }
    }

    let front_opt = build_frag(&poly, &fv, &fuv, &fb);
    let back_opt = build_frag(&poly, &bv, &buv, &bb);
    match (front_opt, back_opt) {
        (Some(f), Some(b)) => SplitResult::Split(f, b),
        (Some(f), None) => SplitResult::Front(f),
        (None, Some(b)) => SplitResult::Back(b),
        (None, None) => SplitResult::Coplanar(poly),
    }
}

fn pick_best_splitter(polys: &[BspPoly]) -> usize {
    let n = polys.len();
    if n <= 2 {
        return 0;
    }
    let samples = n.min(16);
    let mut best_idx = 0;
    let mut best_score = usize::MAX;
    for s in 0..samples {
        let idx = (s * n) / samples;
        let pn = polys[idx].normal;
        let pd = polys[idx].d;
        let mut splits = 0usize;
        let mut front = 0usize;
        let mut back = 0usize;
        for (j, other) in polys.iter().enumerate() {
            if j == idx {
                continue;
            }
            let mut hf = false;
            let mut hb = false;
            for &v in &other.verts {
                let dist = pn.dot(v) - pd;
                if dist > BSP_EPS {
                    hf = true;
                } else if dist < -BSP_EPS {
                    hb = true;
                }
            }
            if hf && hb {
                splits += 1;
            } else if hf {
                front += 1;
            } else if hb {
                back += 1;
            }
        }
        let balance = front.abs_diff(back);
        // Slightly prefer untextured structural walls (fewer UV fragments) on ties
        let tex_penalty = usize::from(polys[idx].texture_slot.is_some());
        let score = splits * 12 + balance + tex_penalty;
        if score < best_score {
            best_score = score;
            best_idx = idx;
            if score == 0 {
                break;
            }
        }
    }
    best_idx
}

fn build_bsp(mut polys: Vec<BspPoly>, depth: usize, node_count: &mut usize) -> Option<Box<BspNode>> {
    if polys.is_empty() {
        return None;
    }
    if polys.len() == 1 || depth >= MAX_BSP_DEPTH || *node_count >= MAX_BSP_NODES {
        return Some(Box::new(BspNode::Leaf(polys)));
    }
    *node_count += 1;

    let split_idx = pick_best_splitter(&polys);
    let root = polys.swap_remove(split_idx);
    let n = root.normal;
    let d = root.d;
    let mut coplanar = vec![root];
    let mut front = Vec::new();
    let mut back = Vec::new();

    for p in polys {
        match classify_and_split(p, n, d) {
            SplitResult::Front(fp) => front.push(fp),
            SplitResult::Back(bp) => back.push(bp),
            SplitResult::Coplanar(cp) => coplanar.push(cp),
            SplitResult::Split(fp, bp) => {
                front.push(fp);
                back.push(bp);
            }
        }
    }

    coplanar.sort_by_key(|p| (p.mechanism_id.map_or(0, |id| id.0), p.orig_index));

    let front_node = build_bsp(front, depth + 1, node_count);
    let back_node = build_bsp(back, depth + 1, node_count);
    Some(Box::new(BspNode::Branch {
        normal: n,
        d,
        coplanar,
        front: front_node,
        back: back_node,
    }))
}

fn collect_bsp_back_to_front(node: &BspNode, eye: Vec3, out: &mut Vec<BspPoly>) {
    match node {
        BspNode::Leaf(polys) => {
            let mut items = polys.clone();
            items.sort_by(|a, b| {
                let ca = a.verts.iter().copied().fold(Vec3::ZERO, |acc, v| acc + v)
                    * (1.0 / a.verts.len().max(1) as f64);
                let cb = b.verts.iter().copied().fold(Vec3::ZERO, |acc, v| acc + v)
                    * (1.0 / b.verts.len().max(1) as f64);
                let da = (ca - eye).len();
                let db = (cb - eye).len();
                db.total_cmp(&da)
                    .then_with(|| a.orig_index.cmp(&b.orig_index))
            });
            out.extend(items);
        }
        BspNode::Branch {
            normal,
            d,
            coplanar,
            front,
            back,
        } => {
            let eye_side = normal.dot(eye) - *d;
            if eye_side >= 0.0 {
                if let Some(b) = back {
                    collect_bsp_back_to_front(b, eye, out);
                }
                out.extend(coplanar.iter().cloned());
                if let Some(f) = front {
                    collect_bsp_back_to_front(f, eye, out);
                }
            } else {
                if let Some(f) = front {
                    collect_bsp_back_to_front(f, eye, out);
                }
                out.extend(coplanar.iter().cloned());
                if let Some(b) = back {
                    collect_bsp_back_to_front(b, eye, out);
                }
            }
        }
    }
}

/// Builds exact back-to-front 3D render polygons for both the headless SVG renderer
/// and the native `egui` desktop viewport.
///
/// Base card pages stay in Layer 0 (front-facing) or Layer 2 (back-facing).
/// All pop-up mechanism panels in Layer 1 are sorted with a 3D Binary Space Partitioning
/// (BSP) tree so overlapping, angled, or tightly spaced tunnel layers never flicker or
/// bleed through outer walls at any orbit angle.
pub fn build_sorted_render_polys(
    doc: &Document,
    open_angle_deg: f64,
    camera: Camera3D,
    cx: f64,
    cy: f64,
    scale: f64,
    _steps: usize,
) -> Vec<RenderSubPoly> {
    let angle_rad = open_angle_deg.clamp(0.0, 180.0).to_radians();
    let panels = doc.evaluate_scene_3d(angle_rad);
    let view_dir = camera.view_dir();
    let eye = camera.eye_pos();

    let mut base_front = Vec::new();
    let mut base_back = Vec::new();
    let mut bsp_inputs = Vec::new();

    for (orig_index, p) in panels.iter().enumerate() {
        let layer = panel_sort_layer(p, view_dir);
        let fill = shade_color(p.color, panel_normal(p));
        let has_uv = p.texture_slot.is_some() && p.uvs.len() == p.vertices.len();

        if p.is_base_page {
            let mut sum_z = 0.0;
            let mut points = Vec::with_capacity(p.vertices.len());
            for &v in &p.vertices {
                let (px, py, pz) = camera.project(v, cx, cy, scale);
                points.push((px, py));
                sum_z += pz;
            }
            let border_edges = (0..points.len())
                .map(|i| (points[i], points[(i + 1) % points.len()]))
                .collect();
            let sub = RenderSubPoly {
                layer,
                depth: sum_z / (p.vertices.len().max(1) as f64),
                is_base: true,
                mechanism_id: p.mechanism_id,
                fill,
                points,
                texture_slot: None,
                uvs: Vec::new(),
                border_edges,
            };
            if layer == 0 {
                base_front.push(sub);
            } else {
                base_back.push(sub);
            }
            continue;
        }

        let Some((normal, d)) = poly_plane(&p.vertices) else {
            continue;
        };
        let is_textured = p.texture_slot.is_some();
        let uvs = if has_uv { p.uvs.clone() } else { Vec::new() };
        // Textured/contoured PNG layers never emit rectangular outer wireframe borders in 3D
        let edge_is_border = vec![!is_textured; p.vertices.len()];
        bsp_inputs.push(BspPoly {
            verts: p.vertices.clone(),
            uvs,
            edge_is_border,
            normal,
            d,
            fill,
            mechanism_id: p.mechanism_id,
            texture_slot: p.texture_slot.clone(),
            orig_index,
        });
    }

    base_front.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    base_back.sort_by(|a, b| a.depth.total_cmp(&b.depth));

    let mut ordered_bsp = Vec::with_capacity(bsp_inputs.len());
    let mut node_count = 0usize;
    if let Some(tree) = build_bsp(bsp_inputs, 0, &mut node_count) {
        collect_bsp_back_to_front(&tree, eye, &mut ordered_bsp);
    }

    let mut out = Vec::with_capacity(base_front.len() + ordered_bsp.len() + base_back.len());
    out.extend(base_front);

    for poly in ordered_bsp {
        let mut sum_z = 0.0;
        let mut points = Vec::with_capacity(poly.verts.len());
        for &v in &poly.verts {
            let (px, py, pz) = camera.project(v, cx, cy, scale);
            points.push((px, py));
            sum_z += pz;
        }
        let is_textured = poly.texture_slot.is_some();
        let mut border_edges = Vec::new();
        if !is_textured {
            let count = points.len();
            for i in 0..count {
                if poly.edge_is_border[i] {
                    border_edges.push((points[i], points[(i + 1) % count]));
                }
            }
        }
        let uvs = poly
            .uvs
            .into_iter()
            .map(|uv| (uv.x as f32, uv.y as f32))
            .collect();
        out.push(RenderSubPoly {
            layer: 1,
            depth: sum_z / (poly.verts.len().max(1) as f64),
            is_base: false,
            mechanism_id: poly.mechanism_id,
            fill: poly.fill,
            points,
            texture_slot: poly.texture_slot,
            uvs,
            border_edges,
        });
    }

    out.extend(base_back);
    out
}

/// Renders a headless 3D preview SVG of the pop-up card at opening angle `open_angle_deg`.
pub fn render_3d_preview_svg(
    doc: &Document,
    open_angle_deg: f64,
    width: f64,
    height: f64,
    camera: Camera3D,
) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width:.0}" height="{height:.0}" viewBox="0 0 {width:.0} {height:.0}">"#
    );
    let _ = writeln!(
        s,
        r##"  <rect width="100%" height="100%" fill="#1e2430"/>"##
    );
    let escaped_title = doc
        .title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;");
    let _ = writeln!(
        s,
        r##"  <text x="18" y="28" font-family="sans-serif" font-size="14" font-weight="600" fill="#e5e9f0">{escaped_title} — Öffnungswinkel: {open_angle_deg:.0}°</text>"##
    );

    let cx = width * 0.5;
    let cy = height * 0.55;
    let scale = (width.min(height) / 340.0).max(0.5);
    let polys = build_sorted_render_polys(doc, open_angle_deg, camera, cx, cy, scale, 4);

    for poly in polys {
        let pstr: Vec<String> = poly
            .points
            .iter()
            .map(|(x, y)| format!("{x:.1},{y:.1}"))
            .collect();
        let hex = poly.fill.to_hex();
        let _ = writeln!(
            s,
            r#"  <polygon points="{}" fill="{hex}" stroke="{hex}" stroke-width="0.4" stroke-linejoin="round"/>"#,
            pstr.join(" ")
        );
        let stroke = if poly.is_base { "#94a3b8" } else { "#111827" };
        let sw = if poly.is_base { "1.0" } else { "1.2" };
        for ((x1, y1), (x2, y2)) in poly.border_edges {
            let _ = writeln!(
                s,
                r#"  <line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{stroke}" stroke-width="{sw}" stroke-linecap="round"/>"#
            );
        }
    }

    let _ = writeln!(s, "</svg>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_preview_svg_with_polygons() {
        let doc = Document::sample_stage_card();
        let svg = render_3d_preview_svg(&doc, 135.0, 800.0, 520.0, Camera3D::default());
        assert!(svg.contains("<svg"));
        assert!(svg.contains("<polygon"));
        assert!(svg.contains("135°"));
    }

    #[test]
    fn base_pages_sort_behind_popups_from_front_and_in_front_from_back() {
        let doc = Document::sample_stage_card();
        let panels = doc.evaluate_scene_3d(std::f64::consts::PI);

        // Oblique front camera similar to screenshot (yaw ≈ 72°, pitch ≈ 10°)
        let front_cam = Camera3D {
            yaw_rad: 1.25,
            pitch_rad: 0.18,
            ..Camera3D::default()
        };
        let front_dir = front_cam.view_dir();
        for p in panels.iter().filter(|p| p.is_base_page) {
            assert_eq!(panel_sort_layer(p, front_dir), 0);
        }
        for p in panels.iter().filter(|p| !p.is_base_page) {
            assert_eq!(panel_sort_layer(p, front_dir), 1);
        }

        // Camera behind the open card (yaw ≈ 180°)
        let back_cam = Camera3D {
            yaw_rad: std::f64::consts::PI,
            pitch_rad: 0.0,
            ..Camera3D::default()
        };
        let back_dir = back_cam.view_dir();
        for p in panels.iter().filter(|p| p.is_base_page) {
            assert_eq!(panel_sort_layer(p, back_dir), 2);
        }
    }

    #[test]
    fn bsp_sorted_popup_panels_keep_outer_borders_and_base_first() {
        let doc = Document::sample_stage_card();
        let polys = build_sorted_render_polys(&doc, 135.0, Camera3D::default(), 400.0, 260.0, 1.5, 4);
        assert!(polys.len() >= 10, "pop-up panels should be emitted");
        assert!(polys[0].is_base, "front-facing base page should draw first");
        assert!(polys[1].is_base, "both front-facing base pages draw first");
        let border_count: usize = polys.iter().map(|p| p.border_edges.len()).sum();
        assert!(border_count > 20, "outer borders must be preserved");
    }

    #[test]
    fn eye_pos_matches_camera_projection_frame() {
        let cam = Camera3D {
            target: Vec3::new(10.0, 80.0, 20.0),
            yaw_rad: -0.73,
            pitch_rad: 0.39,
            distance: 420.0,
        };
        let eye = cam.eye_pos();
        let rel = eye - cam.target;
        let (sy, cyaw) = cam.yaw_rad.sin_cos();
        let (sp, cp) = cam.pitch_rad.sin_cos();
        let rx = rel.x * cyaw - rel.z * sy;
        let rz0 = rel.x * sy + rel.z * cyaw;
        let ry = rel.y * cp - rz0 * sp;
        let rz = rel.y * sp + rz0 * cp;
        assert!(rx.abs() < 1e-6 && ry.abs() < 1e-6);
        assert!((rz - cam.distance).abs() < 1e-6);
    }

    #[test]
    fn tunnel_sidewalls_never_occluded_by_inner_layers_across_orbit() {
        use popcraft_core::{CardSpec, MechanismKind, Rgb, SilhouetteKind};

        let mut doc = Document::new(
            "Tunnel Test",
            CardSpec {
                page_width_mm: 135.0,
                page_height_mm: 190.0,
                paper_thickness_mm: 0.25,
                glue_tab_width_mm: 8.0,
            },
        );
        let mut layer_ids = Vec::new();
        for i in 0..5 {
            let y_origin = 93.856 - f64::from(i) * 13.0;
            let id = doc.add_mechanism(
                format!("Layer {}", i + 1),
                Rgb::new(120, 150, 170),
                MechanismKind::FloatingPlane {
                    y_origin,
                    width: 101.6,
                    height: 76.2,
                    depth: 13.0,
                    silhouette: SilhouetteKind::Rect,
                },
            );
            doc.mechanisms.last_mut().unwrap().texture_slot = Some(format!("layer_{}", i + 1));
            layer_ids.push(id);
        }
        let wall_l = doc.add_mechanism(
            "Tunnelwand L",
            Rgb::new(196, 184, 162),
            MechanismKind::SideWall {
                is_right: false,
                x_offset: 50.8,
                y_min: 41.856,
                y_max: 93.856,
                height: 76.2,
            },
        );
        let wall_r = doc.add_mechanism(
            "Tunnelwand R",
            Rgb::new(186, 174, 152),
            MechanismKind::SideWall {
                is_right: true,
                x_offset: 50.8,
                y_min: 41.856,
                y_max: 93.856,
                height: 76.2,
            },
        );

        for &open_deg in &[60.0, 90.0, 120.0, 150.0, 180.0] {
            let half_angle = (open_deg * 0.5_f64).to_radians();
            let wall_x = 50.8 * half_angle.sin();
            for yaw_step in 0..16 {
                let yaw = -std::f64::consts::PI
                    + f64::from(yaw_step) * (std::f64::consts::TAU / 16.0);
                for &pitch in &[-0.6, -0.25, 0.1, 0.42, 0.8] {
                    let cam = Camera3D {
                        yaw_rad: yaw,
                        pitch_rad: pitch,
                        distance: 430.0,
                        target: Vec3::new(0.0, 75.0, 30.0),
                    };
                    let eye = cam.eye_pos();
                    let polys = build_sorted_render_polys(&doc, open_deg, cam, 400.0, 300.0, 1.5, 2);

                    // Textured PNG layers must never emit rectangular wireframe borders
                    for p in &polys {
                        if p.texture_slot.is_some() {
                            assert_eq!(p.border_edges, [] as [((f64, f64), (f64, f64)); 0]);
                        }
                    }

                    let pt_in_poly = |px: f64, py: f64, poly: &[(f64, f64)]| -> bool {
                        let mut inside = false;
                        let n = poly.len();
                        let mut j = n - 1;
                        for i in 0..n {
                            let (xi, yi) = poly[i];
                            let (xj, yj) = poly[j];
                            if ((yi > py) != (yj > py))
                                && (px < (xj - xi) * (py - yi) / (yj - yi) + xi)
                            {
                                inside = !inside;
                            }
                            j = i;
                        }
                        inside
                    };
                    let check_wall_occlusion = |wall_id: MechanismId, label: &str| {
                        let wall_idx = polys
                            .iter()
                            .position(|p| p.mechanism_id == Some(wall_id))
                            .expect("wall rendered");
                        let wall_pts = &polys[wall_idx].points;
                        for (idx, p) in polys.iter().enumerate() {
                            if idx <= wall_idx
                                || !p.mechanism_id.is_some_and(|id| layer_ids.contains(&id))
                            {
                                continue;
                            }
                            let c = p.points.iter().fold((0.0, 0.0), |acc, &(x, y)| (acc.0 + x, acc.1 + y));
                            let n = p.points.len() as f64;
                            let mid_x = c.0 / n;
                            let mid_y = c.1 / n;
                            let hits_wall = p.points.iter().any(|&(x, y)| {
                                // Pull slightly inward toward centroid to avoid shared-border ties
                                let ix = mid_x + (x - mid_x) * 0.85;
                                let iy = mid_y + (y - mid_y) * 0.85;
                                pt_in_poly(ix, iy, wall_pts)
                            });
                            assert!(
                                !hits_wall,
                                "open={open_deg} yaw={yaw:.2} pitch={pitch:.2}: inner layer visually bled in front of {label} wall"
                            );
                        }
                    };

                    if eye.x > wall_x + 5.0 {
                        check_wall_occlusion(wall_r, "right");
                    }
                    if eye.x < -wall_x - 5.0 {
                        check_wall_occlusion(wall_l, "left");
                    }
                }
            }
        }
    }

    #[test]
    fn intersecting_cross_planes_split_cleanly() {
        use popcraft_core::{CardSpec, MechanismKind, Rgb, SilhouetteKind};

        let mut doc = Document::new(
            "Cross Test",
            CardSpec {
                page_width_mm: 135.0,
                page_height_mm: 190.0,
                paper_thickness_mm: 0.25,
                glue_tab_width_mm: 8.0,
            },
        );
        doc.add_mechanism(
            "Cross Front",
            Rgb::new(120, 160, 200),
            MechanismKind::FloatingPlane {
                y_origin: 80.0,
                width: 80.0,
                height: 60.0,
                depth: 0.0,
                silhouette: SilhouetteKind::Rect,
            },
        );
        doc.add_mechanism(
            "Cross Side",
            Rgb::new(200, 160, 120),
            MechanismKind::SideWall {
                is_right: true,
                x_offset: 10.0,
                y_min: 50.0,
                y_max: 110.0,
                height: 60.0,
            },
        );
        let polys = build_sorted_render_polys(&doc, 180.0, Camera3D::default(), 400.0, 300.0, 1.5, 2);
        let mech_polys = polys.iter().filter(|p| !p.is_base).count();
        assert!(
            mech_polys > 5,
            "intersecting cross planes should be split along intersection line, got {mech_polys}"
        );
    }
}
