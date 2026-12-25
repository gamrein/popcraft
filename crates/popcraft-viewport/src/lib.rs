use popcraft_core::{Document, MechanismId, Panel3D, Rgb};
use popcraft_math::Vec3;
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

/// Subdivided 3D polygon piece used for accurate Painter's-algorithm occlusion between
/// large oblique or intersecting pop-up panels (without visible internal grid seams).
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
    /// Outer border edge segments belonging to this sub-polygon (empty for interior seams).
    pub border_edges: Vec<((f64, f64), (f64, f64))>,
}

fn bilerp(v0: Vec3, v1: Vec3, v2: Vec3, v3: Vec3, u: f64, v: f64) -> Vec3 {
    let a = v0.lerp(v1, u);
    let b = v3.lerp(v2, u);
    a.lerp(b, v)
}

/// Builds depth-sorted, subdivided 3D render polygons for both the headless SVG renderer
/// and the native `egui` desktop viewport.
///
/// Base card pages stay unsplit in Layer 0 (front-facing) or Layer 2 (back-facing).
/// Pop-up mechanism panels are subdivided (`steps x steps`) in Layer 1 so crossing or
/// tightly nested walls sort cleanly at arbitrary orbit angles.
pub fn build_sorted_render_polys(
    doc: &Document,
    open_angle_deg: f64,
    camera: Camera3D,
    cx: f64,
    cy: f64,
    scale: f64,
    steps: usize,
) -> Vec<RenderSubPoly> {
    let angle_rad = open_angle_deg.clamp(0.0, 180.0).to_radians();
    let panels = doc.evaluate_scene_3d(angle_rad);
    let view_dir = camera.view_dir();
    let sub_n = steps.clamp(1, 8);
    let mut out = Vec::new();

    for p in &panels {
        let layer = panel_sort_layer(p, view_dir);
        let fill = shade_color(p.color, panel_normal(p));

        let has_uv = p.texture_slot.is_some() && p.uvs.len() == p.vertices.len();

        if p.is_base_page || sub_n == 1 || has_uv {
            let mut sum_z = 0.0;
            let mut points = Vec::with_capacity(p.vertices.len());
            for &v in &p.vertices {
                let (px, py, pz) = camera.project(v, cx, cy, scale);
                points.push((px, py));
                sum_z += pz;
            }
            let uvs = if has_uv {
                p.uvs.iter().map(|uv| (uv.x as f32, uv.y as f32)).collect()
            } else {
                Vec::new()
            };
            let border_edges = if has_uv {
                Vec::new()
            } else {
                (0..points.len())
                    .map(|i| (points[i], points[(i + 1) % points.len()]))
                    .collect()
            };
            out.push(RenderSubPoly {
                layer,
                depth: sum_z / (p.vertices.len().max(1) as f64),
                is_base: p.is_base_page,
                mechanism_id: p.mechanism_id,
                fill,
                points,
                texture_slot: p.texture_slot.clone(),
                uvs,
                border_edges,
            });
            continue;
        }

        if p.vertices.len() == 4 {
            let (v0, v1, v2, v3) = (p.vertices[0], p.vertices[1], p.vertices[2], p.vertices[3]);
            for iu in 0..sub_n {
                let u0 = (iu as f64) / (sub_n as f64);
                let u1 = ((iu + 1) as f64) / (sub_n as f64);
                for iv in 0..sub_n {
                    let t0 = (iv as f64) / (sub_n as f64);
                    let t1 = ((iv + 1) as f64) / (sub_n as f64);
                    let q = [
                        bilerp(v0, v1, v2, v3, u0, t0),
                        bilerp(v0, v1, v2, v3, u1, t0),
                        bilerp(v0, v1, v2, v3, u1, t1),
                        bilerp(v0, v1, v2, v3, u0, t1),
                    ];
                    let mut sum_z = 0.0;
                    let mut pts = Vec::with_capacity(4);
                    for &pt in &q {
                        let (px, py, pz) = camera.project(pt, cx, cy, scale);
                        pts.push((px, py));
                        sum_z += pz;
                    }
                    let mut border_edges = Vec::new();
                    if iv == 0 {
                        border_edges.push((pts[0], pts[1]));
                    }
                    if iu + 1 == sub_n {
                        border_edges.push((pts[1], pts[2]));
                    }
                    if iv + 1 == sub_n {
                        border_edges.push((pts[2], pts[3]));
                    }
                    if iu == 0 {
                        border_edges.push((pts[3], pts[0]));
                    }
                    out.push(RenderSubPoly {
                        layer,
                        depth: sum_z * 0.25,
                        is_base: false,
                        mechanism_id: p.mechanism_id,
                        fill,
                        points: pts,
                        texture_slot: None,
                        uvs: Vec::new(),
                        border_edges,
                    });
                }
            }
        } else if p.vertices.len() == 3 {
            let (v0, v1, v2) = (p.vertices[0], p.vertices[1], p.vertices[2]);
            let tri_pt = |i: usize, j: usize| -> Vec3 {
                let s = (i as f64) / (sub_n as f64);
                let t = (j as f64) / (sub_n as f64);
                v0 * (1.0 - s - t) + v1 * s + v2 * t
            };
            for i in 0..sub_n {
                for j in 0..(sub_n - i) {
                    let a = tri_pt(i, j);
                    let b = tri_pt(i + 1, j);
                    let c = tri_pt(i, j + 1);
                    let mut push_tri = |verts: [Vec3; 3], edges: [bool; 3]| {
                        let mut sum_z = 0.0;
                        let mut pts = Vec::with_capacity(3);
                        for &pt in &verts {
                            let (px, py, pz) = camera.project(pt, cx, cy, scale);
                            pts.push((px, py));
                            sum_z += pz;
                        }
                        let mut border_edges = Vec::new();
                        for (ei, &is_border) in edges.iter().enumerate() {
                            if is_border {
                                border_edges.push((pts[ei], pts[(ei + 1) % 3]));
                            }
                        }
                        out.push(RenderSubPoly {
                            layer,
                            depth: sum_z / 3.0,
                            is_base: false,
                            mechanism_id: p.mechanism_id,
                            fill,
                            points: pts,
                            texture_slot: None,
                            uvs: Vec::new(),
                            border_edges,
                        });
                    };
                    push_tri([a, b, c], [j == 0, i + j + 1 == sub_n, i == 0]);
                    if i + j + 1 < sub_n {
                        let d = tri_pt(i + 1, j + 1);
                        push_tri([b, d, c], [false, false, false]);
                    }
                }
            }
        }
    }

    out.sort_by(|a, b| a.layer.cmp(&b.layer).then_with(|| a.depth.total_cmp(&b.depth)));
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
    fn subdivided_popup_panels_keep_outer_borders_and_base_first() {
        let doc = Document::sample_stage_card();
        let polys = build_sorted_render_polys(&doc, 135.0, Camera3D::default(), 400.0, 260.0, 1.5, 4);
        assert!(polys.len() > 100, "pop-up panels should be subdivided");
        assert!(polys[0].is_base, "front-facing base page should draw first");
        assert!(polys[1].is_base, "both front-facing base pages draw first");
        let border_count: usize = polys.iter().map(|p| p.border_edges.len()).sum();
        assert!(border_count > 20, "outer borders must be preserved");
    }
}
