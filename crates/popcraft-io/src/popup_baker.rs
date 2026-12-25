//! Pure-Rust Wavefront `.obj` + `.mtl` + PNG loader and orthographic texture baker
//! for turning textured 3D models (e.g. a fairytale house) into printable 180° pop-up templates.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use popcraft_math::{Vec2, Vec3};

use crate::deflate::zlib_compress;
use crate::error::IoError;
use crate::image_codec::{decode_image_file, encode_png};
use crate::texture::TextureImage;

const MM_TO_PT: f64 = 72.0 / 25.4;

/// Triangle with vertex positions and OBJ UV coordinates.
#[derive(Debug, Clone, Copy)]
pub struct TexturedTri {
    pub verts: [Vec3; 3],
    pub uvs: [Vec2; 3],
}

/// Loaded textured 3D model ready for orthographic pop-up baking.
#[derive(Debug, Clone)]
pub struct TexturedModel {
    pub tris: Vec<TexturedTri>,
    pub texture: TextureImage,
    pub min: Vec3,
    pub max: Vec3,
}

impl TexturedModel {
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}

/// Loads a Wavefront `.obj` together with its first referenced `map_Kd` PNG/BMP/PPM texture.
pub fn load_textured_obj(obj_path: &Path) -> Result<TexturedModel, IoError> {
    let text = fs::read_to_string(obj_path)?;
    let base_dir = obj_path.parent().unwrap_or_else(|| Path::new("."));

    let mut positions = Vec::new();
    let mut texcoords = Vec::new();
    let mut tris = Vec::new();
    let mut mtl_file: Option<String> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };
        match keyword {
            "mtllib" => {
                if let Some(name) = line.strip_prefix("mtllib").map(str::trim) {
                    mtl_file = Some(name.to_string());
                }
            }
            "v" => {
                let x = parse_next_f64(&mut parts)?;
                let y = parse_next_f64(&mut parts)?;
                let z = parse_next_f64(&mut parts)?;
                positions.push(Vec3::new(x, y, z));
            }
            "vt" => {
                let u = parse_next_f64(&mut parts)?;
                let v = parse_next_f64(&mut parts).unwrap_or(0.0);
                texcoords.push(Vec2::new(u, v));
            }
            "f" => {
                let mut face_items = Vec::new();
                for tok in parts {
                    let mut segs = tok.split('/');
                    let vi_raw: isize = segs
                        .next()
                        .ok_or_else(|| IoError::Parse {
                            format: "OBJ",
                            line: None,
                            message: format!("missing vertex index in '{tok}'"),
                        })?
                        .parse()
                        .map_err(|_| IoError::Parse {
                            format: "OBJ",
                            line: None,
                            message: format!("invalid vertex index in '{tok}'"),
                        })?;
                    let vi = resolve_index(vi_raw, positions.len())?;
                    let ti = segs
                        .next()
                        .filter(|s| !s.is_empty())
                        .and_then(|s| s.parse::<isize>().ok())
                        .and_then(|raw| resolve_index(raw, texcoords.len()).ok());
                    face_items.push((vi, ti));
                }
                for i in 1..face_items.len().saturating_sub(1) {
                    let (v0, t0) = face_items[0];
                    let (v1, t1) = face_items[i];
                    let (v2, t2) = face_items[i + 1];
                    tris.push(TexturedTri {
                        verts: [positions[v0], positions[v1], positions[v2]],
                        uvs: [
                            t0.map_or(Vec2::ZERO, |idx| texcoords[idx]),
                            t1.map_or(Vec2::ZERO, |idx| texcoords[idx]),
                            t2.map_or(Vec2::ZERO, |idx| texcoords[idx]),
                        ],
                    });
                }
            }
            _ => {}
        }
    }

    if positions.is_empty() || tris.is_empty() {
        return Err(IoError::Parse {
            format: "OBJ",
            line: None,
            message: "OBJ contains no geometry".to_string(),
        });
    }

    let mut min = positions[0];
    let mut max = positions[0];
    for &p in &positions[1..] {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        min.z = min.z.min(p.z);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
        max.z = max.z.max(p.z);
    }

    let tex_path = mtl_file
        .and_then(|mtl_name| find_map_kd(&base_dir.join(mtl_name)).ok().flatten())
        .map(|rel| base_dir.join(rel))
        .ok_or_else(|| IoError::Parse {
            format: "MTL",
            line: None,
            message: "no map_Kd texture referenced in MTL".to_string(),
        })?;
    let texture = decode_image_file(&tex_path)?;

    Ok(TexturedModel {
        tris,
        texture,
        min,
        max,
    })
}

fn find_map_kd(mtl_path: &Path) -> Result<Option<String>, IoError> {
    let text = fs::read_to_string(mtl_path)?;
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("map_Kd") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return Ok(Some(trimmed.to_string()));
            }
        }
    }
    Ok(None)
}

fn parse_next_f64<'a>(parts: &mut impl Iterator<Item = &'a str>) -> Result<f64, IoError> {
    parts
        .next()
        .ok_or_else(|| IoError::Parse {
            format: "OBJ",
            line: None,
            message: "missing float component".to_string(),
        })?
        .parse::<f64>()
        .map_err(|_| IoError::Parse {
            format: "OBJ",
            line: None,
            message: "invalid float value".to_string(),
        })
}

fn resolve_index(raw: isize, len: usize) -> Result<usize, IoError> {
    let idx = match raw.cmp(&0) {
        std::cmp::Ordering::Greater => raw - 1,
        std::cmp::Ordering::Less => len.cast_signed() + raw,
        std::cmp::Ordering::Equal => -1,
    };
    if idx < 0 || idx >= len.cast_signed() {
        return Err(IoError::Parse {
            format: "OBJ",
            line: None,
            message: format!("index {raw} out of bounds (len={len})"),
        });
    }
    Ok(idx.cast_unsigned())
}

/// Cardinal and sloped-roof orthographic view directions for baking a 3D model into pop-up panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrthoView {
    FrontPosZ,
    BackNegZ,
    RightPosX,
    LeftNegX,
    TopPosY,
    /// Perpendicular to the left roof slope (45° elevation from -X).
    RoofLeft,
    /// Perpendicular to the right roof slope (45° elevation from +X).
    RoofRight,
}

impl OrthoView {
    fn project(self, p: Vec3) -> (f64, f64, f64) {
        let inv_sqrt2 = std::f64::consts::FRAC_1_SQRT_2;
        match self {
            Self::FrontPosZ => (p.x, p.y, p.z),
            Self::BackNegZ => (-p.x, p.y, -p.z),
            Self::RightPosX => (-p.z, p.y, p.x),
            Self::LeftNegX => (p.z, p.y, -p.x),
            Self::TopPosY => (p.x, -p.z, p.y),
            Self::RoofLeft => (p.z, (p.y + p.x) * inv_sqrt2, (p.y - p.x) * inv_sqrt2),
            Self::RoofRight => (-p.z, (p.y - p.x) * inv_sqrt2, (p.y + p.x) * inv_sqrt2),
        }
    }
}

/// Renders an orthographic Z-buffered RGBA8 snapshot of `model` from `view` into a
/// `width_px x height_px` canvas, preserving aspect ratio inside the model's projected bounds.
pub fn render_ortho_view(
    model: &TexturedModel,
    view: OrthoView,
    width_px: u32,
    height_px: u32,
    pad_frac: f64,
    bleed_px: u32,
) -> TextureImage {
    let w = width_px as usize;
    let h = height_px as usize;
    let mut rgba = vec![0u8; w * h * 4];
    let mut zbuf = vec![f64::NEG_INFINITY; w * h];

    let (mut min_u, mut max_u) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_v, mut max_v) = (f64::INFINITY, f64::NEG_INFINITY);
    for tri in &model.tris {
        for &v in &tri.verts {
            let (u, vv, _) = view.project(v);
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            min_v = min_v.min(vv);
            max_v = max_v.max(vv);
        }
    }
    let u_span = (max_u - min_u).max(1e-6);
    let v_span = (max_v - min_v).max(1e-6);
    let u_c = f64::midpoint(min_u, max_u);
    let v_c = f64::midpoint(min_v, max_v);
    let scale = (f64::from(width_px) * (1.0 - 2.0 * pad_frac) / u_span)
        .min(f64::from(height_px) * (1.0 - 2.0 * pad_frac) / v_span);

    let half_w = f64::from(width_px) * 0.5;
    let half_h = f64::from(height_px) * 0.5;

    for tri in &model.tris {
        let p0 = view.project(tri.verts[0]);
        let p1 = view.project(tri.verts[1]);
        let p2 = view.project(tri.verts[2]);

        let x0 = half_w + (p0.0 - u_c) * scale;
        let y0 = half_h - (p0.1 - v_c) * scale;
        let x1 = half_w + (p1.0 - u_c) * scale;
        let y1 = half_h - (p1.1 - v_c) * scale;
        let x2 = half_w + (p2.0 - u_c) * scale;
        let y2 = half_h - (p2.1 - v_c) * scale;

        let denom = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2);
        if denom.abs() < 1e-8 {
            continue;
        }
        let inv_d = 1.0 / denom;

        let min_x = x0.min(x1).min(x2).floor().max(0.0) as usize;
        let max_x = x0.max(x1).max(x2).ceil().min(f64::from(width_px - 1)) as usize;
        let min_y = y0.min(y1).min(y2).floor().max(0.0) as usize;
        let max_y = y0.max(y1).max(y2).ceil().min(f64::from(height_px - 1)) as usize;

        for py in min_y..=max_y {
            let fpy = py as f64 + 0.5;
            for px in min_x..=max_x {
                let fpx = px as f64 + 0.5;
                let w0 = ((y1 - y2) * (fpx - x2) + (x2 - x1) * (fpy - y2)) * inv_d;
                let w1 = ((y2 - y0) * (fpx - x2) + (x0 - x2) * (fpy - y2)) * inv_d;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                    continue;
                }
                let z = w0 * p0.2 + w1 * p1.2 + w2 * p2.2;
                let idx = py * w + px;
                if z > zbuf[idx] {
                    zbuf[idx] = z;
                    let uv = tri.uvs[0] * w0 + tri.uvs[1] * w1 + tri.uvs[2] * w2;
                    let col = model.texture.sample_uv(uv);
                    let pidx = idx * 4;
                    rgba[pidx] = col[0];
                    rgba[pidx + 1] = col[1];
                    rgba[pidx + 2] = col[2];
                    rgba[pidx + 3] = 255;
                }
            }
        }
    }

    let mut img = TextureImage {
        width: width_px,
        height: height_px,
        rgba,
    };
    if bleed_px > 0 {
        img.dilate_bleed(bleed_px);
    }
    img
}

/// Saves a 2x2 contact sheet PNG showing all four sides (`Front`, `Right`, `Back`, `Left`)
/// over a dark slate background for quick visual verification.
pub fn write_contact_sheet_png(model: &TexturedModel, path: &Path) -> Result<(), IoError> {
    let cell = 420u32;
    let views = [
        render_ortho_view(model, OrthoView::FrontPosZ, cell, cell, 0.06, 0),
        render_ortho_view(model, OrthoView::RightPosX, cell, cell, 0.06, 0),
        render_ortho_view(model, OrthoView::BackNegZ, cell, cell, 0.06, 0),
        render_ortho_view(model, OrthoView::LeftNegX, cell, cell, 0.06, 0),
    ];
    let sw = cell * 2;
    let sh = cell * 2;
    let mut sheet = vec![0u8; (sw as usize) * (sh as usize) * 4];
    for (vi, view) in views.iter().enumerate() {
        let flat = view.composite_on_rgb([34, 40, 52]);
        let ox = ((vi % 2) as u32) * cell;
        let oy = ((vi / 2) as u32) * cell;
        for y in 0..cell {
            for x in 0..cell {
                let sidx = ((y * cell + x) * 4) as usize;
                let didx = (((oy + y) * sw + (ox + x)) * 4) as usize;
                sheet[didx..didx + 4].copy_from_slice(&flat.rgba[sidx..sidx + 4]);
            }
        }
    }
    let img = TextureImage {
        width: sw,
        height: sh,
        rgba: sheet,
    };
    fs::write(path, encode_png(&img))?;
    Ok(())
}

/// Writes a 2-page 1:1 millimeter printable **textured Pop-Up PDF** generated from a real 3D model:
/// - Page 1 (A4 landscape): Base card spread with top-down garden ground, spine fold & glue targets
/// - Page 2 (A4 landscape): Baked front facade, back facade, left wall, and right wall with
///   cut outlines, mountain/valley center folds, glue tabs, bleed, and 50 mm calibration bar.
pub fn write_textured_popup_pdf(
    model: &TexturedModel,
    title: &str,
    front_view: OrthoView,
    back_view: OrthoView,
    left_view: OrthoView,
    right_view: OrthoView,
    path: &Path,
) -> Result<(), IoError> {
    let sheet_width_mm = 297.0_f64;
    let sheet_height_mm = 210.0_f64;
    let sheet_width_pt = sheet_width_mm * MM_TO_PT;
    let sheet_height_pt = sheet_height_mm * MM_TO_PT;

    // Bake crisp textured views (~160 DPI equivalent at ~90 mm card size) with 6px bleed
    let tex_front = render_ortho_view(model, front_view, 520, 460, 0.05, 6);
    let tex_back = render_ortho_view(model, back_view, 520, 460, 0.05, 6);
    let tex_left = render_ortho_view(model, left_view, 360, 320, 0.05, 5);
    let tex_right = render_ortho_view(model, right_view, 360, 320, 0.05, 5);
    let tex_top = render_ortho_view(model, OrthoView::TopPosY, 560, 420, 0.06, 6);

    // Build compressed RGB image streams for PDF /FlateDecode
    let imgs = [
        (&tex_front, "ImF"),
        (&tex_back, "ImB"),
        (&tex_left, "ImL"),
        (&tex_right, "ImR"),
        (&tex_top, "ImT"),
    ];

    // Page 1: Base card spread (240 x 170 mm centered on A4 landscape)
    let spread_w = 240.0_f64;
    let spread_h = 170.0_f64;
    let ox = (sheet_width_mm - spread_w) * 0.5;
    let oy = (sheet_height_mm - spread_h) * 0.5;
    let spine_x = ox + spread_w * 0.5;

    let mut p1 = String::new();
    // Soft meadow backdrop
    let _ = writeln!(p1, "0.94 0.96 0.91 rg");
    let _ = writeln!(
        p1,
        "{:.2} {:.2} {:.2} {:.2} re f",
        ox * MM_TO_PT,
        oy * MM_TO_PT,
        spread_w * MM_TO_PT,
        spread_h * MM_TO_PT
    );
    // Top-down model footprint printed lightly on center of spread
    let top_w = 110.0_f64;
    let top_h = 82.5_f64;
    let _ = writeln!(
        p1,
        "q {:.2} 0 0 {:.2} {:.2} {:.2} cm /ImT Do Q",
        top_w * MM_TO_PT,
        top_h * MM_TO_PT,
        (spine_x - top_w * 0.5) * MM_TO_PT,
        (oy + 42.0) * MM_TO_PT
    );
    // Card outline & spine valley fold
    let _ = writeln!(p1, "0.1 0.1 0.1 RG 0.9 w [] 0 d");
    let _ = writeln!(
        p1,
        "{:.2} {:.2} {:.2} {:.2} re S",
        ox * MM_TO_PT,
        oy * MM_TO_PT,
        spread_w * MM_TO_PT,
        spread_h * MM_TO_PT
    );
    let _ = writeln!(p1, "0.15 0.35 0.85 RG 0.8 w [6 3 2 3] 0 d");
    let _ = writeln!(
        p1,
        "{:.2} {:.2} m {:.2} {:.2} l S",
        spine_x * MM_TO_PT,
        oy * MM_TO_PT,
        spine_x * MM_TO_PT,
        (oy + spread_h) * MM_TO_PT
    );
    // Glue targets for front billboard (1L/1R) & back billboard (2L/2R)
    for (x0, y0, w, h, rgb, lbl) in [
        (spine_x - 56.0, oy + 26.0, 8.0, 22.0, "0.86 0.25 0.20", "1L"),
        (spine_x + 48.0, oy + 26.0, 8.0, 22.0, "0.86 0.25 0.20", "1R"),
        (spine_x - 42.0, oy + 96.0, 8.0, 20.0, "0.20 0.45 0.82", "2L"),
        (spine_x + 34.0, oy + 96.0, 8.0, 20.0, "0.20 0.45 0.82", "2R"),
    ] {
        let _ = writeln!(p1, "{rgb} RG 0.7 w [3 2] 0 d");
        let _ = writeln!(
            p1,
            "{:.2} {:.2} {:.2} {:.2} re S",
            x0 * MM_TO_PT,
            y0 * MM_TO_PT,
            w * MM_TO_PT,
            h * MM_TO_PT
        );
        let _ = writeln!(
            p1,
            "0.1 0.1 0.1 rg BT /F1 7 Tf {:.2} {:.2} Td ({lbl}) Tj ET",
            (x0 + 1.2) * MM_TO_PT,
            (y0 + h * 0.4) * MM_TO_PT
        );
    }
    let _ = writeln!(
        p1,
        "0.1 0.1 0.1 rg BT /F1 10 Tf {:.2} {:.2} Td (PopCraft - {} [Seite 1: Grundkarte]) Tj ET",
        14.0 * MM_TO_PT,
        (sheet_height_mm - 10.0) * MM_TO_PT,
        pdf_escape(title)
    );
    let _ = writeln!(p1, "0.1 0.1 0.1 RG 1.0 w [] 0 d");
    let _ = writeln!(
        p1,
        "{:.2} {:.2} m {:.2} {:.2} l S",
        14.0 * MM_TO_PT,
        9.0 * MM_TO_PT,
        64.0 * MM_TO_PT,
        9.0 * MM_TO_PT
    );
    let _ = writeln!(
        p1,
        "BT /F1 7 Tf {:.2} {:.2} Td (50 mm Kontrollmass - 100% Skalierung drucken!) Tj ET",
        66.0 * MM_TO_PT,
        7.5 * MM_TO_PT
    );

    // Page 2: Baked textured pop-up cutouts with fold lines & glue tabs
    let mut p2 = String::new();
    let _ = writeln!(
        p2,
        "0.1 0.1 0.1 rg BT /F1 10 Tf {:.2} {:.2} Td (PopCraft - {} [Seite 2: Texturierte Bastelteile mit Bleed]) Tj ET",
        14.0 * MM_TO_PT,
        (sheet_height_mm - 10.0) * MM_TO_PT,
        pdf_escape(title)
    );

    let panels = [
        ("ImF", 22.0, 96.0, 108.0, 95.5, "1: Vorderseite (Hausfassade)", "1L", "1R"),
        ("ImB", 162.0, 96.0, 108.0, 95.5, "2: Rueckseite (Hinterfassade)", "2L", "2R"),
        ("ImL", 32.0, 18.0, 86.0, 76.0, "3: Linke Seitenwand", "3L", "3R"),
        ("ImR", 172.0, 18.0, 86.0, 76.0, "4: Rechte Seitenwand", "4L", "4R"),
    ];
    for (img_key, px, py, pw, ph, label, tab_l, tab_r) in panels {
        // Textured panel image
        let _ = writeln!(
            p2,
            "q {:.2} 0 0 {:.2} {:.2} {:.2} cm /{img_key} Do Q",
            pw * MM_TO_PT,
            ph * MM_TO_PT,
            px * MM_TO_PT,
            py * MM_TO_PT
        );
        // Outer cut border + glue tabs (8 mm wide on bottom left/right)
        let tab_w = 8.0_f64;
        let tab_h = 20.0_f64;
        let _ = writeln!(p2, "0.08 0.08 0.08 RG 0.8 w [] 0 d");
        let _ = writeln!(
            p2,
            "{:.2} {:.2} {:.2} {:.2} re S",
            px * MM_TO_PT,
            py * MM_TO_PT,
            pw * MM_TO_PT,
            ph * MM_TO_PT
        );
        // Left & right glue tabs
        for (tx, tl) in [(px - tab_w, tab_l), (px + pw, tab_r)] {
            let _ = writeln!(p2, "0.95 0.95 0.92 rg");
            let _ = writeln!(
                p2,
                "{:.2} {:.2} {:.2} {:.2} re f",
                tx * MM_TO_PT,
                py * MM_TO_PT,
                tab_w * MM_TO_PT,
                tab_h * MM_TO_PT
            );
            let _ = writeln!(p2, "0.08 0.08 0.08 RG 0.6 w [] 0 d");
            let _ = writeln!(
                p2,
                "{:.2} {:.2} {:.2} {:.2} re S",
                tx * MM_TO_PT,
                py * MM_TO_PT,
                tab_w * MM_TO_PT,
                tab_h * MM_TO_PT
            );
            let _ = writeln!(
                p2,
                "0.2 0.2 0.2 rg BT /F1 6.5 Tf {:.2} {:.2} Td ({tl}) Tj ET",
                (tx + 1.5) * MM_TO_PT,
                (py + tab_h * 0.4) * MM_TO_PT
            );
        }
        // Center mountain fold (red dashed)
        let _ = writeln!(p2, "0.86 0.15 0.15 RG 0.65 w [6 3] 0 d");
        let _ = writeln!(
            p2,
            "{:.2} {:.2} m {:.2} {:.2} l S",
            (px + pw * 0.5) * MM_TO_PT,
            py * MM_TO_PT,
            (px + pw * 0.5) * MM_TO_PT,
            (py + ph) * MM_TO_PT
        );
        // Label above piece
        let _ = writeln!(
            p2,
            "0.15 0.15 0.15 rg BT /F1 8 Tf {:.2} {:.2} Td ({}) Tj ET",
            px * MM_TO_PT,
            (py + ph + 2.0) * MM_TO_PT,
            pdf_escape(label)
        );
    }

    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = vec![0usize];

    let push_bytes = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, header: &str, data: &[u8]| {
        offsets.push(pdf.len());
        let id = offsets.len() - 1;
        pdf.extend_from_slice(format!("{id} 0 obj\n{header}\nstream\n").as_bytes());
        pdf.extend_from_slice(data);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
    };
    let push_obj = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &str| {
        offsets.push(pdf.len());
        let id = offsets.len() - 1;
        pdf.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    };

    // 1: Catalog, 2: Pages, 3: Page1, 4: Page2, 5: Font, 6: Content1, 7: Content2, 8..12: Images
    push_obj(&mut pdf, &mut offsets, "<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(&mut pdf, &mut offsets, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>");
    push_obj(
        &mut pdf,
        &mut offsets,
        &format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {sheet_width_pt:.2} {sheet_height_pt:.2}] /Resources << /Font << /F1 5 0 R >> /XObject << /ImT 12 0 R >> >> /Contents 6 0 R >>"
        ),
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        &format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {sheet_width_pt:.2} {sheet_height_pt:.2}] /Resources << /Font << /F1 5 0 R >> /XObject << /ImF 8 0 R /ImB 9 0 R /ImL 10 0 R /ImR 11 0 R >> >> /Contents 7 0 R >>"
        ),
    );
    push_obj(&mut pdf, &mut offsets, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
    push_bytes(
        &mut pdf,
        &mut offsets,
        &format!("<< /Length {} >>", p1.len()),
        p1.as_bytes(),
    );
    push_bytes(
        &mut pdf,
        &mut offsets,
        &format!("<< /Length {} >>", p2.len()),
        p2.as_bytes(),
    );

    for (img, _key) in imgs {
        let rgb = img.to_rgb_on_white();
        let comp = zlib_compress(&rgb);
        let hdr = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>",
            img.width,
            img.height,
            comp.len()
        );
        push_bytes(&mut pdf, &mut offsets, &hdr, &comp);
    }

    let xref_pos = pdf.len();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len());
    for off in &offsets[1..] {
        let _ = writeln!(xref, "{off:010} 00000 n ");
    }
    let _ = write!(
        xref,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
        offsets.len()
    );
    pdf.extend_from_slice(xref.as_bytes());
    fs::write(path, pdf)?;
    Ok(())
}

fn pdf_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

/// Generates a full-bleed storybook meadow & cobblestone-path base card spread texture
/// aligned to the millimeter with a centered house footprint `(house_w_mm, y_min_mm..y_max_mm)`.
///
/// UV convention: `u = 0..1` spans `[-page_w .. +page_w]` (spine at `0.5`);
/// `v = 0` is back/top (`y = page_h`), `v = 1` is front/bottom (`y = 0`).
pub fn bake_garden_spread_texture(
    spread_width_mm: f64,
    spread_height_mm: f64,
    house_w_mm: f64,
    house_y_min_mm: f64,
    house_y_max_mm: f64,
    width_px: u32,
    height_px: u32,
) -> TextureImage {
    let mut rgba = vec![255u8; (width_px as usize) * (height_px as usize) * 4];
    let half_w = spread_width_mm * 0.5;
    let house_hw = house_w_mm * 0.5;
    let house_cy = f64::midpoint(house_y_min_mm, house_y_max_mm);

    // Deterministic hash for subtle storybook grain & wildflower placement
    let hash01 = |ix: i32, iy: i32| -> f64 {
        let n = ix.wrapping_mul(374_761_393).wrapping_add(iy.wrapping_mul(668_265_263));
        let n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
        f64::from((n ^ (n >> 16)).cast_unsigned() & 0xFFFF) / 65535.0
    };

    // Precompute deterministic storybook wildflower positions outside the house & path
    let mut flowers: Vec<(f64, f64, [f64; 3], f64)> = Vec::new();
    let palette: [[f64; 3]; 4] = [
        [255.0, 248.0, 220.0], // daisy white
        [252.0, 214.0, 74.0],  // buttercup yellow
        [238.0, 128.0, 148.0], // wild rose pink
        [134.0, 178.0, 242.0], // forget-me-not blue
    ];
    for idx in 0..95_i32 {
        let fx = (hash01(idx, 11) - 0.5) * (spread_width_mm - 18.0);
        let fy = 8.0 + hash01(idx, 29) * (spread_height_mm - 16.0);
        // Keep house footprint & front path center clear of flowers
        let in_house = fx.abs() < house_hw + 8.0
            && fy > house_y_min_mm - 6.0
            && fy < house_y_max_mm + 6.0;
        let path_cx = (fy * 0.08).sin() * 9.0;
        let on_path = fy < house_y_min_mm + 2.0 && (fx - path_cx).abs() < 12.0;
        if !in_house && !on_path {
            let col = palette[(idx.cast_unsigned() as usize) % palette.len()];
            let radius = 1.4 + hash01(idx, 47) * 1.1;
            flowers.push((fx, fy, col, radius));
        }
    }

    for py in 0..height_px {
        let frac_v = (f64::from(py) + 0.5) / f64::from(height_px);
        let y_mm = (1.0 - frac_v) * spread_height_mm;
        for px in 0..width_px {
            let frac_u = (f64::from(px) + 0.5) / f64::from(width_px);
            let x_mm = (frac_u - 0.5) * spread_width_mm;

            // 1. Layered storybook meadow green with rolling wave shading
            let wave = (x_mm * 0.045 + (y_mm * 0.03).sin() * 1.4).sin() * 0.5
                + (y_mm * 0.055 - x_mm * 0.02).cos() * 0.5;
            let dist_center = (x_mm / half_w).hypot((y_mm - house_cy) / (spread_height_mm * 0.6));
            let vignette = (1.0 - dist_center * 0.22).clamp(0.76, 1.04);
            let grain = (hash01(px.cast_signed(), py.cast_signed()) - 0.5) * 6.0;

            let mut red = (158.0 + wave * 12.0) * vignette + grain;
            let mut green = (196.0 + wave * 14.0) * vignette + grain;
            let mut blue = (118.0 + wave * 8.0) * vignette + grain * 0.6;

            // Back meadow slightly softer sunlit sage behind the house
            if y_mm > house_y_max_mm {
                let back_t = ((y_mm - house_y_max_mm) / 55.0).clamp(0.0, 1.0);
                red += back_t * 14.0;
                green += back_t * 10.0;
                blue += back_t * 12.0;
            }

            // 2. Curved warm cobblestone garden path from front door (0, house_y_min_mm) to front edge (y = 0)
            if y_mm <= house_y_min_mm + 4.0 {
                let t_path = (1.0 - y_mm / house_y_min_mm.max(1.0)).clamp(0.0, 1.0);
                let path_cx = (t_path * std::f64::consts::PI * 1.1).sin() * 8.5;
                let path_hw = 7.5 + t_path * 5.5;
                let dx_path = (x_mm - path_cx).abs();
                if dx_path < path_hw + 3.0 {
                    let edge_blend = ((path_hw + 2.5 - dx_path) / 3.5).clamp(0.0, 1.0);
                    // Cobblestone tile pattern
                    let row = (y_mm / 5.5).floor();
                    let col_off = if (row as i32) % 2 == 0 { 0.0 } else { 3.2 };
                    let sx = ((x_mm - path_cx + col_off) / 6.4).fract();
                    let sy = (y_mm / 5.5).fract();
                    let in_stone = (sx - 0.5).abs() < 0.40 && (sy - 0.5).abs() < 0.38;
                    let stone_shade = if in_stone {
                        let jitter = hash01(
                            ((x_mm - path_cx + col_off) / 6.4).floor() as i32,
                            row as i32,
                        ) * 18.0
                            - 9.0;
                        [216.0 + jitter, 198.0 + jitter * 0.9, 166.0 + jitter * 0.8]
                    } else {
                        [174.0, 158.0, 130.0] // warm mortar
                    };
                    red = red * (1.0 - edge_blend) + stone_shade[0] * edge_blend;
                    green = green * (1.0 - edge_blend) + stone_shade[1] * edge_blend;
                    blue = blue * (1.0 - edge_blend) + stone_shade[2] * edge_blend;
                }
            }

            // 3. Soft warm ambient occlusion / house footprint shadow
            let gap_x = (x_mm.abs() - house_hw).max(0.0);
            let gap_y = if y_mm < house_y_min_mm {
                house_y_min_mm - y_mm
            } else if y_mm > house_y_max_mm {
                y_mm - house_y_max_mm
            } else {
                0.0
            };
            let dist_house = gap_x.hypot(gap_y);
            if dist_house < 8.0 {
                let shadow = if dist_house < 0.5 {
                    0.82
                } else {
                    0.82 + (dist_house / 8.0) * 0.18
                };
                red *= shadow;
                green *= shadow;
                blue *= shadow;
            }

            // 4. Tiny storybook wildflowers
            for &(fx, fy, fcol, fr) in &flowers {
                let dist_fl = (x_mm - fx).hypot(y_mm - fy);
                if dist_fl < fr {
                    if dist_fl < fr * 0.38 {
                        red = 248.0;
                        green = 198.0;
                        blue = 48.0;
                    } else {
                        red = fcol[0];
                        green = fcol[1];
                        blue = fcol[2];
                    }
                }
            }

            let idx = ((py * width_px + px) as usize) * 4;
            rgba[idx] = red.clamp(0.0, 255.0).round() as u8;
            rgba[idx + 1] = green.clamp(0.0, 255.0).round() as u8;
            rgba[idx + 2] = blue.clamp(0.0, 255.0).round() as u8;
            rgba[idx + 3] = 255;
        }
    }

    TextureImage {
        width: width_px,
        height: height_px,
        rgba,
    }
}

/// Punches crisp transparent window openings (`alpha = 0`) into `img` for all non-hinged cutouts
/// matching `slot` (leaving a small frame inset so painted window mullions/frames remain visible in 3D).
pub fn punch_cutout_windows(img: &mut TextureImage, cutouts: &[popcraft_core::PanelCutout], slot: &str) {
    let w_f = f64::from(img.width);
    let h_f = f64::from(img.height);
    let matching: Vec<&popcraft_core::PanelCutout> = cutouts
        .iter()
        .filter(|c| c.slot == slot && !c.hinged_left)
        .collect();
    if matching.is_empty() {
        return;
    }
    for py in 0..img.height {
        let v = (f64::from(py) + 0.5) / h_f;
        for px in 0..img.width {
            let u = (f64::from(px) + 0.5) / w_f;
            for cut in &matching {
                let inset_u = (cut.u1 - cut.u0) * 0.08;
                let inset_v = (cut.v1 - cut.v0) * 0.08;
                let u0 = cut.u0 + inset_u;
                let u1 = cut.u1 - inset_u;
                let v0 = cut.v0 + inset_v;
                let v1 = cut.v1 - inset_v;
                if u < u0 || u > u1 || v < v0 || v > v1 {
                    continue;
                }
                let inside = if cut.arched {
                    let half_du = (u1 - u0) * 0.5;
                    let arch_h = half_du.min((v1 - v0) * 0.45);
                    let v_spring = v0 + arch_h;
                    if v >= v_spring {
                        true
                    } else {
                        let du = (u - f64::midpoint(u0, u1)) / half_du.max(1e-6);
                        let dv = (v_spring - v) / arch_h.max(1e-6);
                        du * du + dv * dv <= 1.0
                    }
                } else {
                    true
                };
                if inside {
                    let idx = ((py * img.width + px) as usize) * 4;
                    img.rgba[idx + 3] = 0;
                    break;
                }
            }
        }
    }
}

/// Generates a warm, illustrated storybook cottage interior backdrop texture
/// (timber ceiling beam, stone fireplace with glowing golden hearth, bookshelf, framed painting,
/// and cozy wood wainscoting) seen through cut-out windows and open front door.
pub fn bake_cozy_interior_texture(width_px: u32, height_px: u32) -> TextureImage {
    let mut rgba = vec![255u8; (width_px as usize) * (height_px as usize) * 4];
    for py in 0..height_px {
        let frac_v = (f64::from(py) + 0.5) / f64::from(height_px);
        for px in 0..width_px {
            let frac_u = (f64::from(px) + 0.5) / f64::from(width_px);

            // Warm candlelit plaster wall with radial hearth glow around (0.5, 0.72)
            let dist_fire = ((frac_u - 0.5) * 1.4).hypot(frac_v - 0.72);
            let glow = (1.0 - dist_fire * 0.75).clamp(0.45, 1.15);
            let mut red = 228.0 * glow;
            let mut green = 188.0 * glow;
            let mut blue = 132.0 * glow;

            // Top timber ceiling beam
            if frac_v < 0.11 {
                let plank = ((frac_v * 55.0).sin() * 8.0) + ((frac_u * 24.0).cos() * 4.0);
                red = 112.0 + plank;
                green = 72.0 + plank * 0.7;
                blue = 44.0 + plank * 0.5;
            }
            // Bottom wooden wainscoting
            if frac_v > 0.78 {
                let board = if ((frac_u * 18.0).fract()) < 0.08 { -16.0 } else { 0.0 };
                red = 132.0 + board;
                green = 86.0 + board * 0.7;
                blue = 52.0 + board * 0.5;
                if frac_v < 0.81 {
                    red += 18.0;
                    green += 14.0;
                    blue += 10.0;
                }
            }

            // Left framed storybook painting (u in 0.10..0.30, v in 0.24..0.58)
            if (0.10..0.30).contains(&frac_u) && (0.24..0.58).contains(&frac_v) {
                let is_frame = frac_u < 0.12 || frac_u > 0.28 || frac_v < 0.27 || frac_v > 0.55;
                if is_frame {
                    red = 158.0;
                    green = 112.0;
                    blue = 54.0;
                } else if frac_v < 0.43 {
                    red = 156.0;
                    green = 198.0;
                    blue = 226.0; // sky
                } else {
                    red = 112.0;
                    green = 158.0;
                    blue = 92.0; // hills
                }
            }

            // Right wooden bookshelf with colorful storybook spines (u in 0.70..0.91, v in 0.22..0.76)
            if (0.70..0.91).contains(&frac_u) && (0.22..0.76).contains(&frac_v) {
                let is_border = frac_u < 0.72 || frac_u > 0.89 || frac_v < 0.25 || frac_v > 0.74;
                let shelf_row = ((frac_v - 0.25) / 0.165).fract();
                if is_border || shelf_row > 0.84 {
                    red = 118.0;
                    green = 76.0;
                    blue = 46.0;
                } else {
                    // Colorful books
                    let book_idx = ((frac_u - 0.72) * 34.0).floor() as i32;
                    let book_palette: [[f64; 3]; 5] = [
                        [184.0, 56.0, 48.0],
                        [52.0, 108.0, 154.0],
                        [68.0, 134.0, 82.0],
                        [204.0, 152.0, 58.0],
                        [134.0, 74.0, 138.0],
                    ];
                    let col = book_palette[(book_idx.cast_unsigned() as usize) % book_palette.len()];
                    red = col[0];
                    green = col[1];
                    blue = col[2];
                }
            }

            // Center stone fireplace & glowing hearth (u in 0.36..0.64, v in 0.36..0.98)
            if (0.36..0.64).contains(&frac_u) && frac_v >= 0.36 {
                // Wooden mantelpiece at v in 0.36..0.42
                if frac_v < 0.42 {
                    red = 104.0;
                    green = 66.0;
                    blue = 38.0;
                } else {
                    // Arched dark firebox opening (u in 0.42..0.58, v in 0.54..0.96)
                    let in_box = (0.42..0.58).contains(&frac_u) && (0.54..=0.96).contains(&frac_v);
                    let in_arch = if in_box && frac_v < 0.64 {
                        let du = (frac_u - 0.50) / 0.08;
                        let dv = (0.64 - frac_v) / 0.10;
                        du * du + dv * dv <= 1.0
                    } else {
                        in_box
                    };
                    if in_arch {
                        // Glowing warm golden-orange flame in center of hearth
                        let flame_d = ((frac_u - 0.50) / 0.065).hypot((frac_v - 0.84) / 0.15);
                        if flame_d < 0.55 {
                            red = 255.0;
                            green = 236.0;
                            blue = 126.0;
                        } else if flame_d < 0.95 {
                            red = 248.0;
                            green = 142.0;
                            blue = 42.0;
                        } else {
                            red = 54.0;
                            green = 36.0;
                            blue = 28.0;
                        }
                    } else {
                        // Warm grey-tan stone blocks
                        let stone_grid = ((frac_u * 26.0).fract() < 0.08)
                            || ((frac_v * 18.0).fract() < 0.09);
                        if stone_grid {
                            red = 112.0;
                            green = 104.0;
                            blue = 94.0;
                        } else {
                            red = 166.0;
                            green = 154.0;
                            blue = 138.0;
                        }
                    }
                }
            }

            let idx = ((py * width_px + px) as usize) * 4;
            rgba[idx] = red.clamp(0.0, 255.0).round() as u8;
            rgba[idx + 1] = green.clamp(0.0, 255.0).round() as u8;
            rgba[idx + 2] = blue.clamp(0.0, 255.0).round() as u8;
            rgba[idx + 3] = 255;
        }
    }
    TextureImage {
        width: width_px,
        height: height_px,
        rgba,
    }
}
