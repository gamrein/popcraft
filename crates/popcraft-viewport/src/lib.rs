use popcraft_core::{Document, Panel3D, Rgb};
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

fn shade_color(c: Rgb, normal: Vec3) -> Rgb {
    let light = Vec3::new(0.45, 0.55, 0.70).normalized();
    let ndl = normal.dot(light).abs();
    let factor = 0.58 + 0.42 * ndl;
    Rgb::new(
        (f64::from(c.r) * factor).clamp(0.0, 255.0) as u8,
        (f64::from(c.g) * factor).clamp(0.0, 255.0) as u8,
        (f64::from(c.b) * factor).clamp(0.0, 255.0) as u8,
    )
}

fn panel_normal(p: &Panel3D) -> Vec3 {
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

struct ProjectedPanel {
    layer: u8,
    depth: f64,
    is_base: bool,
    color_hex: String,
    points: Vec<(f64, f64)>,
}

/// Renders a headless 3D preview SVG of the pop-up card at opening angle `open_angle_deg`.
pub fn render_3d_preview_svg(
    doc: &Document,
    open_angle_deg: f64,
    width: f64,
    height: f64,
    camera: Camera3D,
) -> String {
    let angle_rad = open_angle_deg.clamp(0.0, 180.0).to_radians();
    let panels = doc.evaluate_scene_3d(angle_rad);
    let view_dir = camera.view_dir();

    let mut s = String::new();
    let _ = writeln!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width:.0}" height="{height:.0}" viewBox="0 0 {width:.0} {height:.0}">"#
    );
    let _ = writeln!(
        s,
        r##"  <rect width="100%" height="100%" fill="#1e2430"/>"##
    );
    let _ = writeln!(
        s,
        r##"  <text x="18" y="28" font-family="sans-serif" font-size="14" font-weight="600" fill="#e5e9f0">{} — Öffnungswinkel: {:.0}°</text>"##,
        doc.title, open_angle_deg
    );

    let cx = width * 0.5;
    let cy = height * 0.55;
    let scale = (width.min(height) / 340.0).max(0.5);

    // 3-layer Painter's sort: front base pages -> pop-ups -> back base pages
    let mut projected: Vec<ProjectedPanel> = panels
        .iter()
        .map(|p| {
            let mut sum_z = 0.0;
            let mut points = Vec::with_capacity(p.vertices.len());
            for &v in &p.vertices {
                let (px, py, pz) = camera.project(v, cx, cy, scale);
                points.push((px, py));
                sum_z += pz;
            }
            ProjectedPanel {
                layer: panel_sort_layer(p, view_dir),
                depth: sum_z / (p.vertices.len().max(1) as f64),
                is_base: p.is_base_page,
                color_hex: shade_color(p.color, panel_normal(p)).to_hex(),
                points,
            }
        })
        .collect();
    projected.sort_by(|a, b| a.layer.cmp(&b.layer).then_with(|| a.depth.total_cmp(&b.depth)));

    for panel in projected {
        let pstr: Vec<String> = panel
            .points
            .iter()
            .map(|(x, y)| format!("{x:.1},{y:.1}"))
            .collect();
        let stroke = if panel.is_base { "#94a3b8" } else { "#111827" };
        let sw = if panel.is_base { "1.0" } else { "1.2" };
        let _ = writeln!(
            s,
            r#"  <polygon points="{}" fill="{}" stroke="{stroke}" stroke-width="{sw}" stroke-linejoin="round"/>"#,
            pstr.join(" "),
            panel.color_hex
        );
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
}
