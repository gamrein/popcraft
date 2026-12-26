pub mod auto_popup;
pub mod contour;
pub mod deflate;
pub mod error;
pub mod image_codec;
pub mod layered_png;
pub mod model_loader;
pub mod multi_style;
pub mod popup_baker;
pub mod project;
pub mod texture;

pub use auto_popup::{
    AutoPopupMode, AutoPopupOptions, AutoPopupResult, BaseCardStyle, detect_is_z_up,
    generate_popup_from_model,
};
pub use contour::{
    AlphaContourSet, add_ground_bridge, clean_alpha_speckles, extract_alpha_contour,
    extract_alpha_contours_with_holes, offset_alpha_mask,
};
pub use error::IoError;
pub use layered_png::{
    BorderStyle, LayeredPngOptions, LayeredPngResult, append_png_layer_to_document,
    generate_popup_from_png_files, generate_popup_from_png_images,
};
pub use model_loader::{load_from_glb_bytes, load_from_zip_bytes, load_textured_model};
pub use multi_style::{PrimitiveStyle, generate_multi_style_popup};
pub use popup_baker::{
    OrthoView, TexturedModel, bake_cozy_interior_texture, bake_garden_spread_texture,
    load_textured_obj, punch_cutout_windows, render_ortho_depth_slice, render_ortho_view,
    write_contact_sheet_png, write_textured_popup_pdf,
};
pub use project::{deserialize_project, read_project, serialize_project, write_project};
pub use texture::TextureImage;

use popcraft_core::{CutPiece2D, Document, LineKind, MechanismKind};
use std::fmt::Write;
use std::fs;
use std::path::Path;

const MM_TO_PT: f64 = 72.0 / 25.4;

/// A placed cut piece on a sheet (in mm, origin top-left).
#[derive(Debug, Clone)]
pub struct PackedPiece {
    pub x: f64,
    pub y: f64,
    pub piece: CutPiece2D,
}

/// Simple shelf-packer for placing all cut pieces onto a sheet.
pub fn pack_pieces(doc: &Document, sheet_w: f64, margin: f64, gap: f64) -> Vec<PackedPiece> {
    let mut out = Vec::new();
    let mut cursor_x = margin;
    let mut cursor_y = margin;
    let mut row_h = 0.0_f64;

    for m in &doc.mechanisms {
        let piece = doc.cut_piece_2d_with_targets(m);
        if cursor_x + piece.width > sheet_w - margin && cursor_x > margin {
            cursor_x = margin;
            cursor_y += row_h + gap;
            row_h = 0.0;
        }
        out.push(PackedPiece {
            x: cursor_x,
            y: cursor_y,
            piece: piece.clone(),
        });
        cursor_x += piece.width + gap;
        row_h = row_h.max(piece.height);
    }
    out
}

/// Exports the unfolded base card spread (with glue-target footprints) and all cut pieces
/// to a single millimeter-accurate SVG with plotter-friendly `<g id="...">` layers.
pub fn export_svg_string(doc: &Document) -> String {
    let margin = 12.0;
    let spread_w = doc.card.spread_width_mm();
    let spread_h = doc.card.page_height_mm;
    let gap = 12.0;

    let packed = pack_pieces(doc, spread_w + 2.0 * margin, margin, 10.0);
    let parts_h = packed
        .iter()
        .map(|p| p.y + p.piece.height)
        .fold(margin, f64::max)
        - margin;

    let total_w = spread_w + 2.0 * margin;
    let total_h = margin + spread_h + gap + parts_h.max(20.0) + margin + 10.0;
    let half_w = doc.card.page_width_mm;

    let mut s = String::new();
    let _ = writeln!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{total_w:.2}mm" height="{total_h:.2}mm" viewBox="0 0 {total_w:.2} {total_h:.2}">"#
    );
    let _ = writeln!(
        s,
        r#"  <rect width="100%" height="100%" fill="white"/>"#
    );

    // Layer: base-card spread
    let _ = writeln!(s, r#"  <g id="base-card">"#);
    let _ = writeln!(
        s,
        r##"    <rect x="{margin:.2}" y="{margin:.2}" width="{spread_w:.2}" height="{spread_h:.2}" fill="#faf7f0" stroke="#111" stroke-width="0.4"/>"##
    );
    let spine_x = margin + half_w;
    let _ = writeln!(
        s,
        r##"    <line x1="{spine_x:.2}" y1="{margin:.2}" x2="{spine_x:.2}" y2="{:.2}" stroke="#1d4ed8" stroke-width="0.35" stroke-dasharray="4 2 1 2"/>"##,
        margin + spread_h
    );
    let _ = writeln!(s, "  </g>");

    // Layer: glue-targets on base card
    let _ = writeln!(s, r#"  <g id="glue-targets">"#);
    for m in &doc.mechanisms {
        if m.parent.is_some() {
            continue;
        }
        for gt in doc.glue_targets_on_spread_for(m) {
            let pts: Vec<String> = gt
                .quad
                .iter()
                .map(|p| format!("{:.2},{:.2}", spine_x + p.x, margin + (spread_h - p.y)))
                .collect();
            let _ = writeln!(
                s,
                r#"    <polygon points="{}" fill="{}" fill-opacity="0.22" stroke="{}" stroke-width="0.3" stroke-dasharray="2 1.5"/>"#,
                pts.join(" "),
                gt.color.to_hex(),
                gt.color.to_hex()
            );
            let cx = gt.quad.iter().map(|p| spine_x + p.x).sum::<f64>() * 0.25;
            let cy = gt
                .quad
                .iter()
                .map(|p| margin + (spread_h - p.y))
                .sum::<f64>()
                * 0.25;
            let _ = writeln!(
                s,
                r##"    <text x="{cx:.2}" y="{cy:.2}" font-family="sans-serif" font-size="3.2" fill="#222" text-anchor="middle" dominant-baseline="middle">{}</text>"##,
                xml_escape(&gt.label)
            );
        }
    }
    let _ = writeln!(s, "  </g>");

    // Parts section offset below the base card
    let parts_origin_y = margin + spread_h + gap - margin;

    let mut cut_lines = String::new();
    let mut mountain_lines = String::new();
    let mut valley_lines = String::new();
    let mut ann_lines = String::new();

    for pp in &packed {
        let ox = pp.x;
        let oy = pp.y + parts_origin_y;
        let _ = writeln!(
            ann_lines,
            r##"    <text x="{ox:.2}" y="{:.2}" font-family="sans-serif" font-size="3.0" fill="#333">{} (#{})</text>"##,
            oy - 1.5,
            xml_escape(&pp.piece.label),
            pp.piece.id.0
        );
        for seg in &pp.piece.segments {
            let x1 = ox + seg.a.x;
            let y1 = oy + seg.a.y;
            let x2 = ox + seg.b.x;
            let y2 = oy + seg.b.y;
            match seg.kind {
                LineKind::Cut => {
                    let _ = writeln!(
                        cut_lines,
                        r##"    <line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="#111" stroke-width="0.35"/>"##
                    );
                }
                LineKind::Mountain => {
                    let _ = writeln!(
                        mountain_lines,
                        r##"    <line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="#dc2626" stroke-width="0.3" stroke-dasharray="3 1.5"/>"##
                    );
                }
                LineKind::Valley => {
                    let _ = writeln!(
                        valley_lines,
                        r##"    <line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="#2563eb" stroke-width="0.3" stroke-dasharray="3 1.2 0.8 1.2"/>"##
                    );
                }
                LineKind::GlueArea => {}
            }
        }
        for (pos, text) in &pp.piece.annotations {
            let _ = writeln!(
                ann_lines,
                r##"    <text x="{:.2}" y="{:.2}" font-family="sans-serif" font-size="2.8" fill="#444" text-anchor="middle" dominant-baseline="middle">{}</text>"##,
                ox + pos.x,
                oy + pos.y,
                xml_escape(text)
            );
        }
        for gt in &pp.piece.embedded_targets {
            let pts: Vec<String> = gt
                .quad
                .iter()
                .map(|p| format!("{:.2},{:.2}", ox + p.x, oy + p.y))
                .collect();
            let _ = writeln!(
                ann_lines,
                r#"    <polygon points="{}" fill="{}" fill-opacity="0.24" stroke="{}" stroke-width="0.3" stroke-dasharray="2 1.2"/>"#,
                pts.join(" "),
                gt.color.to_hex(),
                gt.color.to_hex()
            );
            let cx = gt.quad.iter().map(|p| ox + p.x).sum::<f64>() * 0.25;
            let cy = gt.quad.iter().map(|p| oy + p.y).sum::<f64>() * 0.25;
            let _ = writeln!(
                ann_lines,
                r##"    <text x="{cx:.2}" y="{cy:.2}" font-family="sans-serif" font-size="2.6" fill="#222" text-anchor="middle" dominant-baseline="middle">{}</text>"##,
                xml_escape(&gt.label)
            );
        }
    }

    let _ = writeln!(s, r#"  <g id="cut-lines">"#);
    s.push_str(&cut_lines);
    let _ = writeln!(s, "  </g>");
    let _ = writeln!(s, r#"  <g id="mountain-folds">"#);
    s.push_str(&mountain_lines);
    let _ = writeln!(s, "  </g>");
    let _ = writeln!(s, r#"  <g id="valley-folds">"#);
    s.push_str(&valley_lines);
    let _ = writeln!(s, "  </g>");
    let _ = writeln!(s, r#"  <g id="annotations">"#);
    s.push_str(&ann_lines);
    // 50 mm printer calibration bar
    let bar_y = total_h - 6.0;
    let _ = writeln!(
        s,
        r##"    <line x1="{margin:.2}" y1="{bar_y:.2}" x2="{:.2}" y2="{bar_y:.2}" stroke="#111" stroke-width="0.5"/>"##,
        margin + 50.0
    );
    let _ = writeln!(
        s,
        r##"    <text x="{:.2}" y="{:.2}" font-family="sans-serif" font-size="2.8" fill="#111">50 mm Kontrollmass</text>"##,
        margin + 52.0,
        bar_y + 1.0
    );
    let _ = writeln!(s, "  </g>");
    let _ = writeln!(s, "</svg>");
    s
}

pub fn write_svg(doc: &Document, path: &Path) -> std::io::Result<()> {
    fs::write(path, export_svg_string(doc))
}

/// Pure-Rust 1:1 millimeter multi-page PDF exporter (zero external dependencies):
/// - Page 1: Base card spread with spine fold & color-coded glue-target areas
/// - Page 2: All cut pieces shelf-packed with cut/mountain/valley lines & tab IDs
pub fn export_pdf_bytes(doc: &Document) -> Vec<u8> {
    // A4 landscape (297 x 210 mm) with >= 10 mm printable margin, or expand if custom card is larger
    let sheet_width_mm = (doc.card.spread_width_mm() + 20.0).max(297.0);
    let sheet_height_mm = (doc.card.page_height_mm + 20.0).max(210.0);
    let sheet_width_pt = sheet_width_mm * MM_TO_PT;
    let sheet_height_pt = sheet_height_mm * MM_TO_PT;

    let spread_w = doc.card.spread_width_mm();
    let spread_h = doc.card.page_height_mm;
    let ox = (sheet_width_mm - spread_w) * 0.5;
    let oy = (sheet_height_mm - spread_h) * 0.5;
    let spine_x = ox + doc.card.page_width_mm;

    // Decode any embedded PNG textures from the project for PDF /XObject embedding.
    // Apply ~2 mm edge color bleed (10 px on ~350-450 px textures) for contoured die-cut pieces.
    let mut pdf_images: Vec<(String, String, u32, u32, Vec<u8>)> = Vec::new();
    for tex in &doc.textures {
        if let Ok(png_bytes) = image_codec::base64_decode(&tex.png_base64)
            && let Ok(mut img) = image_codec::decode_image_bytes(&png_bytes)
        {
            let key = format!("Im{}", pdf_images.len());
            let bleed_px = if doc.contour_for(&tex.slot).is_some() { 10 } else { 0 };
            if bleed_px > 0 {
                img.dilate_bleed(bleed_px);
            }
            if !doc.cutouts_for(&tex.slot).is_empty() {
                punch_cutout_windows(&mut img, &doc.cutouts, &tex.slot);
            }
            let rgb = img.to_rgb_on_white();
            let comp = deflate::zlib_compress(&rgb);
            pdf_images.push((tex.slot.clone(), key, img.width, img.height, comp));
        }
    }

    // Page 1 content stream: base card (optionally full-bleed textured) + glue targets
    let mut p1 = String::new();
    let _ = writeln!(p1, "0.98 0.97 0.94 rg");
    let _ = writeln!(
        p1,
        "{:.2} {:.2} {:.2} {:.2} re f",
        ox * MM_TO_PT,
        oy * MM_TO_PT,
        spread_w * MM_TO_PT,
        spread_h * MM_TO_PT
    );
    if let Some(ref bslot) = doc.base_texture_slot
        && let Some((_, key, _, _, _)) = pdf_images.iter().find(|(s, _, _, _, _)| s == bslot)
    {
        let _ = writeln!(
            p1,
            "q {:.2} 0 0 {:.2} {:.2} {:.2} cm /{key} Do Q",
            spread_w * MM_TO_PT,
            spread_h * MM_TO_PT,
            ox * MM_TO_PT,
            oy * MM_TO_PT
        );
    }
    let _ = writeln!(p1, "0.1 0.1 0.1 RG 0.9 w [] 0 d");
    let _ = writeln!(
        p1,
        "{:.2} {:.2} {:.2} {:.2} re S",
        ox * MM_TO_PT,
        oy * MM_TO_PT,
        spread_w * MM_TO_PT,
        spread_h * MM_TO_PT
    );
    // Spine valley fold
    let _ = writeln!(p1, "0.15 0.35 0.85 RG 0.8 w [6 3 2 3] 0 d");
    let _ = writeln!(
        p1,
        "{:.2} {:.2} m {:.2} {:.2} l S",
        spine_x * MM_TO_PT,
        oy * MM_TO_PT,
        spine_x * MM_TO_PT,
        (oy + spread_h) * MM_TO_PT
    );
    // Glue targets (root mechanisms only; color-coded border with soft ivory interior)
    for m in &doc.mechanisms {
        if m.parent.is_some() {
            continue;
        }
        for gt in doc.glue_targets_on_spread_for(m) {
            let (gr, gg, gb) = gt.color.to_pdf_rgb();
            let _ = writeln!(p1, "0.98 0.96 0.92 rg {gr:.3} {gg:.3} {gb:.3} RG 0.75 w [3 2] 0 d");
            for (i, pt) in gt.quad.iter().enumerate() {
                let px = (spine_x + pt.x) * MM_TO_PT;
                let py = (oy + pt.y) * MM_TO_PT;
                if i == 0 {
                    let _ = write!(p1, "{px:.2} {py:.2} m ");
                } else {
                    let _ = write!(p1, "{px:.2} {py:.2} l ");
                }
            }
            let _ = writeln!(p1, "h B");
            let cx = gt.quad.iter().map(|p| spine_x + p.x).sum::<f64>() * 0.25 * MM_TO_PT;
            let cy = gt.quad.iter().map(|p| oy + p.y).sum::<f64>() * 0.25 * MM_TO_PT;
            let _ = writeln!(
                p1,
                "0.12 0.12 0.12 rg BT /F1 7.5 Tf {:.2} {:.2} Td ({}) Tj ET",
                cx - 4.0,
                cy - 2.5,
                pdf_escape(&gt.label)
            );
        }
    }
    // Orientation hints, title & 50 mm scale bar with 10 mm ticks
    let _ = writeln!(
        p1,
        "0.35 0.38 0.42 rg BT /F1 6.5 Tf {:.2} {:.2} Td ({}) Tj ET",
        (spine_x + 3.0) * MM_TO_PT,
        (oy + spread_h - 4.0) * MM_TO_PT,
        pdf_escape("HINTEN / OBEN")
    );
    let _ = writeln!(
        p1,
        "0.35 0.38 0.42 rg BT /F1 6.5 Tf {:.2} {:.2} Td ({}) Tj ET",
        (spine_x + 3.0) * MM_TO_PT,
        (oy + 2.5) * MM_TO_PT,
        pdf_escape("VORNE / UNTEN - Mittelfalz (Tal)")
    );
    let _ = writeln!(
        p1,
        "0.1 0.1 0.1 rg BT /F1 8.6 Tf {:.2} {:.2} Td (PopCraft - {} [Seite 1: Grundkarte | Druck: 100%, A4 quer]) Tj ET",
        13.5 * MM_TO_PT,
        (sheet_height_mm - 7.0) * MM_TO_PT,
        pdf_escape(&doc.title)
    );
    draw_scale_bar(&mut p1, 13.5, 5.2);

    // Page 2 content stream: cut pieces (with embedded textures & tinted glue tabs)
    let packed = pack_pieces(doc, sheet_width_mm, 14.0, 10.0);
    let max_parts_bottom = packed
        .iter()
        .map(|p| p.y + p.piece.height)
        .fold(0.0_f64, f64::max);
    let p2_height_mm = (max_parts_bottom + 30.0).max(sheet_height_mm);
    let p2_height_pt = p2_height_mm * MM_TO_PT;

    let mut p2 = String::new();
    let p2_overflow_note = if p2_height_mm > sheet_height_mm + 0.5 {
        format!(" | Ueberhoehe {p2_height_mm:.0} mm > A4: A3/Poster oder Teile aufteilen")
    } else {
        " | Druck: 100%, A4 quer".to_string()
    };
    let _ = writeln!(
        p2,
        "0.1 0.1 0.1 rg BT /F1 8.6 Tf {:.2} {:.2} Td ({}) Tj ET",
        12.0 * MM_TO_PT,
        (p2_height_mm - 7.0) * MM_TO_PT,
        pdf_escape(&format!(
            "PopCraft - {} [Seite 2: Mechanismen{p2_overflow_note}]",
            doc.title
        ))
    );
    for pp in &packed {
        let px_off = pp.x;
        let py_top = p2_height_mm - pp.y - 14.0;
        let _ = writeln!(
            p2,
            "0.2 0.2 0.2 rg BT /F1 8 Tf {:.2} {:.2} Td ({} [{}]) Tj ET",
            px_off * MM_TO_PT,
            (py_top + 2.0) * MM_TO_PT,
            pdf_escape(&pp.piece.label),
            pp.piece.id.0
        );
        // Color-tinted glue tabs underneath textures & cut/fold lines
        for (quad, rgb) in &pp.piece.glue_tab_fills {
            let (r, g, b) = rgb.to_pdf_rgb();
            let _ = write!(p2, "{r:.3} {g:.3} {b:.3} rg ");
            for (i, pt) in quad.iter().enumerate() {
                let px = (px_off + pt.x) * MM_TO_PT;
                let py = (py_top - pt.y) * MM_TO_PT;
                if i == 0 {
                    let _ = write!(p2, "{px:.2} {py:.2} m ");
                } else {
                    let _ = write!(p2, "{px:.2} {py:.2} l ");
                }
            }
            let _ = writeln!(p2, "h f");
        }
        let mech_beta_deg = doc
            .mechanisms
            .iter()
            .find(|m| m.id == pp.piece.id)
            .and_then(|m| match m.kind {
                MechanismKind::VFold { beta_deg, .. } => Some(beta_deg),
                _ => None,
            });
        // Draw embedded texture image(s) underneath cut & fold lines
        if let Some(ref slot) = pp.piece.texture_slot
            && let Some((tx, ty, tw, th)) = pp.piece.texture_rect
            && let Some((_, key, _, _, _)) = pdf_images.iter().find(|(s, _, _, _, _)| s == slot)
        {
            let draw_left_pt = (px_off + tx) * MM_TO_PT;
            let draw_bottom_pt = (py_top - ty - th) * MM_TO_PT;
            let draw_width_pt = tw * MM_TO_PT;
            let draw_height_pt = th * MM_TO_PT;
            if let Some(beta_deg) = mech_beta_deg {
                let cb = beta_deg.to_radians().clamp(0.1, 1.45).cos();
                let apex_x = (px_off + tx + tw * 0.5) * MM_TO_PT;
                let apex_y = (py_top - ty) * MM_TO_PT;
                let left_x = draw_left_pt;
                let side_y = (py_top - (ty + th * cb)) * MM_TO_PT;
                let bot_y = draw_bottom_pt;
                let right_x = draw_left_pt + draw_width_pt;
                let _ = writeln!(
                    p2,
                    "q {apex_x:.2} {apex_y:.2} m {left_x:.2} {side_y:.2} l {apex_x:.2} {bot_y:.2} l {right_x:.2} {side_y:.2} l h W n"
                );
                let _ = writeln!(
                    p2,
                    "{draw_width_pt:.2} 0 0 {draw_height_pt:.2} {draw_left_pt:.2} {draw_bottom_pt:.2} cm /{key} Do Q"
                );
            } else {
                let _ = writeln!(
                    p2,
                    "q {draw_width_pt:.2} 0 0 {draw_height_pt:.2} {draw_left_pt:.2} {draw_bottom_pt:.2} cm /{key} Do Q"
                );
            }
        }
        for tp in &pp.piece.extra_textures {
            if let Some((_, key, _, _, _)) = pdf_images.iter().find(|(s, _, _, _, _)| s == &tp.slot)
            {
                let left = (px_off + tp.x) * MM_TO_PT;
                let bottom = (py_top - tp.y - tp.h) * MM_TO_PT;
                let width_pt = tp.w * MM_TO_PT;
                let height_pt = tp.h * MM_TO_PT;
                let [m00, m01, m10, m11, shift_x, shift_y] =
                    pdf_image_matrix(tp.rot_quarters, left, bottom, width_pt, height_pt);
                let _ = writeln!(p2, "q {m00:.2} {m01:.2} {m10:.2} {m11:.2} {shift_x:.2} {shift_y:.2} cm /{key} Do Q");
            }
        }
        for seg in &pp.piece.segments {
            match seg.kind {
                LineKind::Cut => {
                    let _ = writeln!(p2, "0.08 0.08 0.08 RG 1.0 w [] 0 d");
                }
                LineKind::Mountain => {
                    let _ = writeln!(p2, "0.86 0.15 0.15 RG 0.7 w [6 3] 0 d");
                }
                LineKind::Valley => {
                    let _ = writeln!(p2, "0.15 0.38 0.92 RG 0.7 w [6 2.5 1.5 2.5] 0 d");
                }
                LineKind::GlueArea => continue,
            }
            let x1 = (px_off + seg.a.x) * MM_TO_PT;
            let y1 = (py_top - seg.a.y) * MM_TO_PT;
            let x2 = (px_off + seg.b.x) * MM_TO_PT;
            let y2 = (py_top - seg.b.y) * MM_TO_PT;
            let _ = writeln!(p2, "{x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S");
        }
        for (pos, text) in &pp.piece.annotations {
            let tx = (px_off + pos.x) * MM_TO_PT;
            let ty = (py_top - pos.y) * MM_TO_PT;
            let box_w = (text.len() as f64 * 3.8).max(12.0) + 5.0;
            let _ = writeln!(
                p2,
                "1 1 1 rg {:.2} {:.2} {box_w:.2} 8.5 re f",
                tx - box_w * 0.5,
                ty - 3.5
            );
            let _ = writeln!(
                p2,
                "0.12 0.12 0.12 rg BT /F1 6.5 Tf {:.2} {:.2} Td ({}) Tj ET",
                tx - box_w * 0.5 + 2.5,
                ty - 1.5,
                pdf_escape(text)
            );
        }
        for gt in &pp.piece.embedded_targets {
            let (r, g, b) = gt.color.to_pdf_rgb();
            let _ = writeln!(p2, "{r:.3} {g:.3} {b:.3} RG 0.6 w [3 2] 0 d");
            for (i, pt) in gt.quad.iter().enumerate() {
                let px = (px_off + pt.x) * MM_TO_PT;
                let py = (py_top - pt.y) * MM_TO_PT;
                if i == 0 {
                    let _ = write!(p2, "{px:.2} {py:.2} m ");
                } else {
                    let _ = write!(p2, "{px:.2} {py:.2} l ");
                }
            }
            let _ = writeln!(p2, "h S");
            let cx = gt.quad.iter().map(|p| px_off + p.x).sum::<f64>() * 0.25 * MM_TO_PT;
            let cy = gt.quad.iter().map(|p| py_top - p.y).sum::<f64>() * 0.25 * MM_TO_PT;
            let _ = writeln!(
                p2,
                "0.15 0.15 0.15 rg BT /F1 6.5 Tf {:.2} {:.2} Td ({}) Tj ET",
                cx - 4.0,
                cy - 2.0,
                pdf_escape(&gt.label)
            );
        }
    }
    // Page 2 registration marks (for duplex alignment with Page 3), 50 mm scale bar & dynamic legend footer
    let has_gable = doc
        .mechanisms
        .iter()
        .any(|m| matches!(m.kind, MechanismKind::GableHouse { .. }));
    let has_cross_model = doc
        .mechanisms
        .iter()
        .any(|m| matches!(m.kind, MechanismKind::FloatingPlane { .. }))
        && doc
            .mechanisms
            .iter()
            .any(|m| matches!(m.kind, MechanismKind::SideWall { .. }));
    let has_multi_style = !has_gable
        && doc.mechanisms.iter().any(|m| {
            matches!(
                m.kind,
                MechanismKind::ParallelBox { .. }
                    | MechanismKind::ParallelTent { .. }
                    | MechanismKind::VFold { .. }
                    | MechanismKind::AsymmetricVFold { .. }
            )
        });
    let p2_legend = if has_gable {
        "Legende: Schnitt = schwarz | Bergfalz = rot gestrichelt | Talfalz = blau strichpunktiert | Laschen: 1L/1R Grundkarte, FL/FR/RL/RR Giebel, IL/IR Innenraum"
    } else if has_cross_model {
        "Legende: Schnitt = schwarz | Bergfalz = rot gestrichelt | Talfalz = blau strichpunktiert | 1L/1R..NL/NR an Innenseite Seitenprofil L/R | 6L/7R auf Grundkarte"
    } else if has_multi_style {
        "Legende: Schnitt = schwarz | Bergfalz = rot gestrichelt | Talfalz = blau strichpunktiert | Box-/Step-/Tent-/V-Fold (Montage: [auf #X] = auf Oberdeck)"
    } else {
        "Legende: Schnitt = schwarz | Bergfalz = rot gestrichelt | Talfalz = blau strichpunktiert | Laschen: 1L/1R hinten .. NL/NR vorne (passend zu Seite 1)"
    };
    draw_registration_marks(&mut p2, sheet_width_mm, p2_height_mm);
    draw_scale_bar(&mut p2, 12.0, 9.5);
    let _ = writeln!(
        p2,
        "0.15 0.15 0.15 rg BT /F1 7.2 Tf {:.2} {:.2} Td ({}) Tj ET",
        12.0 * MM_TO_PT,
        4.2 * MM_TO_PT,
        pdf_escape(p2_legend)
    );

    // Page 3 content stream: Horizontally mirrored Duplex back-side print
    // (warm interior tone + timber roof-rafter underside + mirrored piece labels for exact alignment)
    let mut p3 = String::new();
    draw_registration_marks(&mut p3, sheet_width_mm, p2_height_mm);
    let _ = writeln!(
        p3,
        "0.2 0.2 0.2 rg BT /F2 9 Tf {:.2} {:.2} Td ({}) Tj ET",
        12.0 * MM_TO_PT,
        (p2_height_mm - 7.0) * MM_TO_PT,
        pdf_escape(&format!(
            "PopCraft - {} [Seite 3: Duplex-Rückseite, gespiegelt]",
            doc.title
        ))
    );
    let _ = writeln!(
        p3,
        "0.35 0.35 0.35 rg BT /F1 7.2 Tf {:.2} {:.2} Td ({}) Tj ET",
        12.0 * MM_TO_PT,
        4.2 * MM_TO_PT,
        pdf_escape("Duplex-Hinweis: Seite 2 + Seite 3 beidseitig drucken [an kurzer Kante spiegeln / Querformat]. Fadenkreuze in den Ecken dienen der Passerkontrolle.")
    );
    for pp in &packed {
        let px_off = pp.x;
        let py_top = p2_height_mm - pp.y - 14.0;
        let mirror_x = |x_mm: f64| -> f64 { (sheet_width_mm - x_mm) * MM_TO_PT };

        let is_house_piece = doc
            .mechanisms
            .iter()
            .find(|m| m.id == pp.piece.id)
            .is_some_and(|m| matches!(m.kind, MechanismKind::GableHouse { .. }));

        // Fill mirrored panels: warm plaster/timber rafters for GableHouse interiors,
        // or the horizontally mirrored real artwork for all other mechanisms.
        for tp in &pp.piece.extra_textures {
            let is_house_part = is_house_piece && !tp.slot.contains("slice");
            if is_house_part {
                let is_roof = tp.slot.contains("roof");
                if is_roof {
                    let _ = writeln!(p3, "0.58 0.41 0.28 rg"); // warm dark timber rafters
                } else {
                    let _ = writeln!(p3, "0.94 0.90 0.81 rg"); // warm cozy interior plaster
                }
                let x_left_mm = sheet_width_mm - (px_off + tp.x + tp.w) - 1.5;
                let y_bot_mm = py_top - tp.y - tp.h - 1.5;
                let _ = writeln!(
                    p3,
                    "{:.2} {:.2} {:.2} {:.2} re f",
                    x_left_mm * MM_TO_PT,
                    y_bot_mm * MM_TO_PT,
                    (tp.w + 3.0) * MM_TO_PT,
                    (tp.h + 3.0) * MM_TO_PT
                );
                if is_roof {
                    let _ = writeln!(p3, "0.46 0.31 0.20 RG 0.4 w [] 0 d");
                    let beams = 6usize;
                    for i in 1..beams {
                        let bx = (x_left_mm + (tp.w + 3.0) * (i as f64) / (beams as f64)) * MM_TO_PT;
                        let _ = writeln!(
                            p3,
                            "{bx:.2} {:.2} m {bx:.2} {:.2} l S",
                            y_bot_mm * MM_TO_PT,
                            (y_bot_mm + tp.h + 3.0) * MM_TO_PT
                        );
                    }
                }
            } else if let Some((_, key, _, _, _)) =
                pdf_images.iter().find(|(s, _, _, _, _)| s == &tp.slot)
            {
                let left = (px_off + tp.x) * MM_TO_PT;
                let bottom = (py_top - tp.y - tp.h) * MM_TO_PT;
                let width_pt = tp.w * MM_TO_PT;
                let height_pt = tp.h * MM_TO_PT;
                let [m00, m01, m10, m11, shift_x, shift_y] =
                    pdf_image_matrix(tp.rot_quarters, left, bottom, width_pt, height_pt);
                let sheet_width_pt = sheet_width_mm * MM_TO_PT;
                let _ = writeln!(
                    p3,
                    "q {:.2} {m01:.2} {:.2} {m11:.2} {:.2} {shift_y:.2} cm /{key} Do Q",
                    -m00,
                    -m10,
                    sheet_width_pt - shift_x
                );
            }
        }
        let mech_beta_deg = doc
            .mechanisms
            .iter()
            .find(|m| m.id == pp.piece.id)
            .and_then(|m| match m.kind {
                MechanismKind::VFold { beta_deg, .. } => Some(beta_deg),
                _ => None,
            });
        if let Some((tx, ty, tw, th)) = pp.piece.texture_rect {
            let drew_mirrored_img = if !is_house_piece
                && let Some(ref slot) = pp.piece.texture_slot
                && let Some((_, key, _, _, _)) = pdf_images.iter().find(|(s, _, _, _, _)| s == slot)
            {
                let right = mirror_x(px_off + tx);
                let bottom = (py_top - ty - th) * MM_TO_PT;
                let width_pt = tw * MM_TO_PT;
                let height_pt = th * MM_TO_PT;
                if let Some(beta_deg) = mech_beta_deg {
                    let cb = beta_deg.to_radians().clamp(0.1, 1.45).cos();
                    let apex_x = mirror_x(px_off + tx + tw * 0.5);
                    let apex_y = (py_top - ty) * MM_TO_PT;
                    let left_x = right - width_pt;
                    let side_y = (py_top - (ty + th * cb)) * MM_TO_PT;
                    let bot_y = bottom;
                    let _ = writeln!(
                        p3,
                        "q {apex_x:.2} {apex_y:.2} m {left_x:.2} {side_y:.2} l {apex_x:.2} {bot_y:.2} l {right:.2} {side_y:.2} l h W n"
                    );
                    let _ = writeln!(
                        p3,
                        "-{width_pt:.2} 0 0 {height_pt:.2} {right:.2} {bottom:.2} cm /{key} Do Q"
                    );
                } else {
                    let _ = writeln!(
                        p3,
                        "q -{width_pt:.2} 0 0 {height_pt:.2} {right:.2} {bottom:.2} cm /{key} Do Q"
                    );
                }
                true
            } else {
                false
            };
            if !drew_mirrored_img {
                let _ = writeln!(p3, "0.94 0.90 0.81 rg");
                let x_left_mm = sheet_width_mm - (px_off + tx + tw) - 1.5;
                let y_bot_mm = py_top - ty - th - 1.5;
                let _ = writeln!(
                    p3,
                    "{:.2} {:.2} {:.2} {:.2} re f",
                    x_left_mm * MM_TO_PT,
                    y_bot_mm * MM_TO_PT,
                    (tw + 3.0) * MM_TO_PT,
                    (th + 3.0) * MM_TO_PT
                );
            }
        }
        // Subtle mirrored fold helper lines on back side
        for seg in &pp.piece.segments {
            match seg.kind {
                LineKind::Mountain | LineKind::Valley => {
                    let _ = writeln!(p3, "0.45 0.40 0.35 RG 0.45 w [4 3] 0 d");
                }
                LineKind::Cut | LineKind::GlueArea => continue,
            }
            let x1 = mirror_x(px_off + seg.a.x);
            let y1 = (py_top - seg.a.y) * MM_TO_PT;
            let x2 = mirror_x(px_off + seg.b.x);
            let y2 = (py_top - seg.b.y) * MM_TO_PT;
            let _ = writeln!(p3, "{x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S");
        }
        // Horizontally mirrored embedded glue targets on back side (e.g., tunnel layer marks on inner SideWalls)
        for gt in &pp.piece.embedded_targets {
            let (r, g, b) = gt.color.to_pdf_rgb();
            let _ = writeln!(p3, "{r:.3} {g:.3} {b:.3} RG 0.65 w [3 2] 0 d");
            for (i, pt) in gt.quad.iter().enumerate() {
                let px = mirror_x(px_off + pt.x);
                let py = (py_top - pt.y) * MM_TO_PT;
                if i == 0 {
                    let _ = write!(p3, "{px:.2} {py:.2} m ");
                } else {
                    let _ = write!(p3, "{px:.2} {py:.2} l ");
                }
            }
            let _ = writeln!(p3, "h S");
            let cx = gt
                .quad
                .iter()
                .map(|p| mirror_x(px_off + p.x))
                .sum::<f64>()
                * 0.25;
            let cy = gt
                .quad
                .iter()
                .map(|p| (py_top - p.y) * MM_TO_PT)
                .sum::<f64>()
                * 0.25;
            let _ = writeln!(
                p3,
                "0.18 0.16 0.14 rg BT /F1 6.5 Tf {:.2} {:.2} Td ({}) Tj ET",
                cx - 4.0,
                cy - 2.0,
                pdf_escape(&gt.label)
            );
        }
        // Subtle back-side identification label above each mirrored piece
        let label_x = mirror_x(px_off + pp.piece.width);
        let label_y = (py_top + 1.8) * MM_TO_PT;
        let _ = writeln!(
            p3,
            "0.42 0.38 0.34 rg BT /F1 6.8 Tf {label_x:.2} {label_y:.2} Td ({}) Tj ET",
            pdf_escape(&format!("Rückseite: #{} - {}", pp.piece.id.0, pp.piece.label))
        );
    }

    // Page 4 content stream: Illustrated Step-by-Step Assembly Guide & Parts List
    let p4 = build_assembly_guide_page(doc, sheet_width_mm, sheet_height_mm);

    let pages = [
        (sheet_width_pt, sheet_height_pt, p1.as_str()),
        (sheet_width_pt, p2_height_pt, p2.as_str()),
        (sheet_width_pt, p2_height_pt, p3.as_str()),
        (sheet_width_pt, sheet_height_pt, p4.as_str()),
    ];
    build_multi_page_pdf(&pages, &pdf_images)
}

pub fn write_pdf(doc: &Document, path: &Path) -> std::io::Result<()> {
    fs::write(path, export_pdf_bytes(doc))
}

fn draw_registration_marks(s: &mut String, w_mm: f64, h_mm: f64) {
    let corners = [
        (7.0, 7.0),
        (w_mm - 7.0, 7.0),
        (7.0, h_mm - 7.0),
        (w_mm - 7.0, h_mm - 7.0),
    ];
    let _ = writeln!(s, "0.25 0.25 0.25 RG 0.45 w [] 0 d");
    for (cx_mm, cy_mm) in corners {
        let cx = cx_mm * MM_TO_PT;
        let cy = cy_mm * MM_TO_PT;
        let arm = 3.2 * MM_TO_PT;
        let box_r = 1.4 * MM_TO_PT;
        let _ = writeln!(s, "{:.2} {cy:.2} m {:.2} {cy:.2} l S", cx - arm, cx + arm);
        let _ = writeln!(s, "{cx:.2} {:.2} m {cx:.2} {:.2} l S", cy - arm, cy + arm);
        let _ = writeln!(
            s,
            "{:.2} {:.2} {:.2} {:.2} re S",
            cx - box_r,
            cy - box_r,
            box_r * 2.0,
            box_r * 2.0
        );
    }
}

fn build_assembly_guide_page(doc: &Document, w_mm: f64, h_mm: f64) -> String {
    let mut s = String::new();
    // Soft warm header banner
    let _ = writeln!(s, "0.95 0.93 0.88 rg");
    let _ = writeln!(
        s,
        "{:.2} {:.2} {:.2} {:.2} re f",
        10.0 * MM_TO_PT,
        (h_mm - 24.0) * MM_TO_PT,
        (w_mm - 20.0) * MM_TO_PT,
        14.0 * MM_TO_PT
    );
    let _ = writeln!(
        s,
        "0.12 0.14 0.18 rg BT /F2 13 Tf {:.2} {:.2} Td (PopCraft - Bauanleitung: {}) Tj ET",
        14.0 * MM_TO_PT,
        (h_mm - 18.5) * MM_TO_PT,
        pdf_escape(&doc.title)
    );
    let _ = writeln!(
        s,
        "0.35 0.38 0.42 rg BT /F1 8.5 Tf {:.2} {:.2} Td ({}) Tj ET",
        14.0 * MM_TO_PT,
        (h_mm - 22.8) * MM_TO_PT,
        pdf_escape("Seite 4 von 4 | 180°-Klappkarte zum Ausschneiden, Rillen, Falzen und Kleben")
    );

    // Left column: 6 numbered assembly steps
    let left_x = 14.0_f64;
    let mut cur_y = h_mm - 34.0;
    let _ = writeln!(
        s,
        "0.15 0.25 0.45 rg BT /F2 10.5 Tf {:.2} {:.2} Td ({}) Tj ET",
        left_x * MM_TO_PT,
        cur_y * MM_TO_PT,
        pdf_escape("Schritt-für-Schritt-Zusammenbau")
    );
    cur_y -= 8.0;

    let has_gable = doc
        .mechanisms
        .iter()
        .any(|m| matches!(m.kind, MechanismKind::GableHouse { .. }));
    let slice_count = doc
        .mechanisms
        .iter()
        .filter(|m| {
            matches!(
                m.kind,
                MechanismKind::FloatingPlane { .. } | MechanismKind::TunnelFrame { .. }
            )
        })
        .count();
    let side_wall_count = doc
        .mechanisms
        .iter()
        .filter(|m| matches!(m.kind, MechanismKind::SideWall { .. }))
        .count();
    let has_cross_model = slice_count > 0 && side_wall_count > 0;
    let has_multi_style = !has_gable
        && doc.mechanisms.iter().any(|m| {
            matches!(
                m.kind,
                MechanismKind::ParallelBox { .. }
                    | MechanismKind::ParallelTent { .. }
                    | MechanismKind::VFold { .. }
                    | MechanismKind::AsymmetricVFold { .. }
            )
        });

    let has_cutouts = !doc.cutouts.is_empty();
    let steps: Vec<(&str, String, String)> = if has_gable {
        vec![
            (
                "1. Drucken & Massstab prüfen",
                "Seite 1 (Grundkarte) und Seite 2 (Teile) im Massstab 100% (ohne Seitenanpassung) auf".to_string(),
                "200-250 g/m² Karton drucken. Optional Seite 3 als Duplex-Rückseite auf Seite 2 drucken.".to_string(),
            ),
            (
                "2. Alle Falzlinien vorrillen",
                "Vor dem Ausschneiden alle roten (Bergfalz) und blauen (Talfalz) Linien mit Lineal und".to_string(),
                "Falzbein (oder leerem Kugelschreiber) leicht anrillen - so knickt der Karton sauber.".to_string(),
            ),
            if has_cutouts {
                (
                    "3. Konturen, Fenster & Klapptür schneiden",
                    "Alle schwarzen Linien ausschneiden (Dach entlang der Kontur). Fenster-Innenflächen".to_string(),
                    "mit Bastelmesser austrennen; bei Klapptüren die rote Falzlinie NICHT durchschneiden.".to_string(),
                )
            } else {
                (
                    "3. Konturen ausschneiden",
                    "Alle schwarzen Aussenlinien sauber ausschneiden (Dach entlang der Kontur).".to_string(),
                    "Dabei die roten Bergfalz- und blauen Talfalz-Linien nicht einschneiden.".to_string(),
                )
            },
            (
                "4. Hauskörper & Dach vorfalten",
                "Streifen [1L | WAND L | DACH L | DACH R | WAND R | 1R]: 1L/1R als Talfalz nach aussen,".to_string(),
                "Traufen (BERG) und Dachfirst (FIRST) als Bergfalz sauber vorfalten.".to_string(),
            ),
            (
                "5. Giebel & Innenraum einkleben",
                "FRONT (TAL) & INNENRAUM (TAL) nach hinten, RÜCK (BERG) nach vorne falten. FL/FR vorne, RL/RR hinten".to_string(),
                "und IL/IR mittig an WAND L/R kleben. WICHTIG: Dachschrägen NICHT an die Giebel kleben!".to_string(),
            ),
            (
                "6. Auf Grundkarte kleben & Klapp-Test",
                "Grundkarte entlang der blauen Mittelfalz falten. Laschen 1L und 1R auf die markierten".to_string(),
                "Felder 1L / 1R der Grundkarte kleben, kurz trocknen lassen und langsam auf 0°-180° testen.".to_string(),
            ),
        ]
    } else if has_cross_model {
        vec![
            (
                "1. Drucken & Massstab prüfen",
                "Seite 1 (Grundkarte) und Seite 2 (Quer-Ebenen + Seitenprofile) im Massstab 100% auf".to_string(),
                "200-250 g/m² Karton drucken. Optional Seite 3 gespiegelt als Duplex-Rückseite drucken.".to_string(),
            ),
            (
                "2. Alle Falzlinien vorrillen",
                "Blaue Talfalz-Linien (Mitte der Ebenen & 6L/7R) sowie rote Bergfalz-Linien an den".to_string(),
                "seitlichen Klebelaschen (1L/1R..NL/NR) mit Lineal und Falzbein anrillen.".to_string(),
            ),
            (
                "3. Quer-Ebenen & Seitenprofile schneiden",
                format!("Alle {slice_count} Quer-Ebenen und beide Seitenprofile (Links/Rechts) entlang der schwarzen Kontur"),
                if has_cutouts {
                    "ausschneiden. Fenster-/Klapptür-Ausschnitte vorsichtig mit Bastelmesser öffnen.".to_string()
                } else {
                    "sauber ausschneiden (rote und blaue Falzlinien nicht durchschneiden).".to_string()
                },
            ),
            (
                "4. Quer-Ebenen an Seitenprofile kleben",
                "Seitliche Laschen (rot/Bergfalz) nach hinten, Mittelfalz (blau/Tal) nach hinten knicken.".to_string(),
                format!("1L..{slice_count}L / 1R..{slice_count}R an die Innenseiten der Seitenprofile L & R kleben (siehe Markierungen)."),
            ),
            (
                "5. Tunnel auf Grundkarte kleben",
                "Beide unteren Längslaschen der Seitenprofile (blau/Tal) nach aussen umlegen und plan".to_string(),
                "auf die Felder L/R der Grundkarte kleben - die Ebenen bleiben unten frei beweglich.".to_string(),
            ),
            (
                "6. Trocknen & 180°-Klapp-Test",
                "2-3 Minuten trocknen lassen. Grundkarte langsam entlang der Mittelfalz schliessen und öffnen:".to_string(),
                "Alle Quer-Ebenen und Seitenprofile falten synchron flach und zeigen bei 180° volles 3D-Volumen.".to_string(),
            ),
        ]
    } else if has_multi_style {
        vec![
            (
                "1. Drucken & Massstab prüfen",
                "Seite 1 (Grundkarte) und Seite 2 (Box-/Step-/Tent-/V-Fold-Teile) im Massstab 100% auf".to_string(),
                "200-250 g/m² Karton drucken. Optional Seite 3 gespiegelt als Duplex-Rückseite drucken.".to_string(),
            ),
            (
                "2. Alle Falzlinien vorrillen",
                "Vor dem Schneiden alle roten Bergfalze und blauen Talfalze mit Lineal und Falzbein".to_string(),
                "anrillen - dadurch rasten Boxen, Stufen, Zeltdächer und V-Folds exakt bei 180° ein.".to_string(),
            ),
            (
                "3. Volumen-Teile ausschneiden",
                format!("Alle {} zerlegten Bauteile entlang der schwarzen Aussenkontur ausschneiden.", doc.mechanisms.len()),
                if has_cutouts {
                    "Fenster-/Klapptür-Ausschnitte öffnen (rote Scharnierlinie nicht durchschneiden).".to_string()
                } else {
                    "Rote Bergfalz- und blaue Talfalz-Linien dabei nicht durchschneiden.".to_string()
                },
            ),
            (
                "4. Haupt-Mechanismen auf Grundkarte",
                "Box-/Step-Fold: Traufen nach oben (Berg), Deck-Mittelfalz nach innen (Tal), Laschen L/R nach aussen (Tal).".to_string(),
                "Von hinten nach vorne plan auf die zugehörigen Felder (z. B. 1L/1R) der Grundkarte kleben.".to_string(),
            ),
            (
                "5. Aufgesetzte Dächer & V-Folds kleben",
                "Bauteile mit Hinweis [auf #X] (z. B. Tent-Fold-Dächer) direkt auf die gestrichelten".to_string(),
                "Zielfelder auf dem Oberdeck des jeweiligen Box-Folds kleben; V-Folds an die Mittelfalz setzen.".to_string(),
            ),
            (
                "6. Trocknen & 180°-Klapp-Test",
                "Kleber 2-3 Minuten anziehen lassen. Karte langsam schliessen und wieder öffnen: Alle".to_string(),
                "Volumen-Primitive falten synchron flach und richten sich bei 180° mehrstufig auf.".to_string(),
            ),
        ]
    } else if slice_count > 0 {
        vec![
            (
                "1. Drucken & Massstab prüfen",
                "Seite 1 (Grundkarte) und Seite 2 (Tiefen-Ebenen) im Massstab 100% (ohne Anpassung) auf".to_string(),
                "200-250 g/m² Karton drucken. Optional Seite 3 als Duplex-Rückseite auf Seite 2 drucken.".to_string(),
            ),
            (
                "2. Falzlinien vorrillen",
                "Alle blauen Talfalz-Linien (in der Mitte sowie an den Klebelaschen 1L/1R ..".to_string(),
                format!("{slice_count}L/{slice_count}R) vor dem Ausschneiden mit Lineal und Falzbein leicht anrillen."),
            ),
            (
                "3. Tiefen-Ebenen ausschneiden",
                format!("Jede Ebene (#1 hinten bis #{slice_count} vorne) sauber entlang der schwarzen Kontur ausschneiden."),
                if has_cutouts {
                    "Fenster-/Klapptür-Ausschnitte mit Bastelmesser austrennen (rote Linie = nicht schneiden).".to_string()
                } else {
                    "Blaue Talfalz-Linien dabei nur rillen und nicht durchschneiden.".to_string()
                },
            ),
            (
                "4. Akkordeon-Vorfaltung",
                "Pro Ebene: Mittelfalz (blau strichpunktiert) nach hinten als Talfalz knicken; die beiden unteren".to_string(),
                "Klebelaschen (blau strichpunktiert) nach aussen als Talfalz umlegen.".to_string(),
            ),
            (
                "5. Von hinten nach vorne einkleben",
                format!("Zuerst Ebene #1 (Laschen 1L/1R) auf die hintersten Felder der Grundkarte kleben, dann #2 .. #{slice_count}."),
                "Achten Sie darauf, dass jede Ebene plan auf den passenden Feldern (z. B. 3L auf 3L, 3R auf 3R) sitzt.".to_string(),
            ),
            (
                "6. Trocknen & 180°-Klapp-Test",
                "Kleber 2-3 Minuten anziehen lassen. Grundkarte langsam entlang der blauen Mittelfalz schliessen".to_string(),
                "und wieder öffnen: Alle Tiefen-Ebenen falten sich flach ein und richten sich bei 180° gestaffelt auf.".to_string(),
            ),
        ]
    } else {
        vec![
            (
                "1. Drucken & Massstab prüfen",
                "Seite 1 (Grundkarte) und Seite 2 (Teile) im Massstab 100% (ohne Seitenanpassung) drucken.".to_string(),
                "Mit dem 50 mm Kontrollmass prüfen, ob die Ausdrucke exakt 1:1 skaliert sind.".to_string(),
            ),
            (
                "2. Alle Falzlinien vorrillen",
                "Rote Linien (Bergfalz) und blaue Linien (Talfalz) mit Lineal und Falzbein sauber anrillen,".to_string(),
                "bevor Sie die Bauteile entlang der schwarzen Linien ausschneiden.".to_string(),
            ),
            (
                "3. Teile ausschneiden & vorfalten",
                "Schwarze Aussenkonturen ausschneiden und alle Klebelaschen nach Markierung vorfalten.".to_string(),
                "Innen-Ausschnitte mit einem Bastelmesser vorsichtig heraustrennen.".to_string(),
            ),
            (
                "4. Grundkarte falzen",
                "Die Grundkarte entlang der blauen Mittelfalz falten und flach drücken.".to_string(),
                "Passende Zielfelder (1L/1R, 2L/2R, ...) orientieren jedes Bauteil exakt.".to_string(),
            ),
            (
                "5. Bauteile aufkleben",
                "Alle Mechanismen nacheinander von hinten nach vorne auf die markierten Klebefelder kleben.".to_string(),
                "Verschachtelte Teile (mit [auf #X]) direkt auf das Oberdeck des Elternteils kleben.".to_string(),
            ),
            (
                "6. Klapp-Test (0°-180°)",
                "Kurz trocknen lassen, dann die Karte langsam zusammenklappen und wieder öffnen.".to_string(),
                "Alle Teile legen sich flach in den Falz und stellen sich beim Öffnen sauber auf.".to_string(),
            ),
        ]
    };

    for (heading, line1, line2) in &steps {
        let _ = writeln!(
            s,
            "0.12 0.14 0.18 rg BT /F2 9 Tf {:.2} {:.2} Td ({}) Tj ET",
            left_x * MM_TO_PT,
            cur_y * MM_TO_PT,
            pdf_escape(heading)
        );
        cur_y -= 4.4;
        let _ = writeln!(
            s,
            "0.25 0.27 0.30 rg BT /F1 8 Tf {:.2} {:.2} Td ({}) Tj ET",
            (left_x + 3.0) * MM_TO_PT,
            cur_y * MM_TO_PT,
            pdf_escape(line1)
        );
        cur_y -= 3.9;
        let _ = writeln!(
            s,
            "0.25 0.27 0.30 rg BT /F1 8 Tf {:.2} {:.2} Td ({}) Tj ET",
            (left_x + 3.0) * MM_TO_PT,
            cur_y * MM_TO_PT,
            pdf_escape(line2)
        );
        cur_y -= 7.2;
    }

    // Right column: Legend box + Cross-section schematic + Parts list
    let rx = 166.0_f64;
    let rw = 117.0_f64;

    // Box 1: Line & Fold Legend
    let ly_top = h_mm - 32.0;
    let _ = writeln!(s, "0.97 0.97 0.96 rg 0.78 0.78 0.76 RG 0.6 w [] 0 d");
    let _ = writeln!(
        s,
        "{:.2} {:.2} {:.2} {:.2} re B",
        rx * MM_TO_PT,
        (ly_top - 36.0) * MM_TO_PT,
        rw * MM_TO_PT,
        36.0 * MM_TO_PT
    );
    let _ = writeln!(
        s,
        "0.15 0.25 0.45 rg BT /F2 9.5 Tf {:.2} {:.2} Td (Linien- & Falz-Legende) Tj ET",
        (rx + 4.0) * MM_TO_PT,
        (ly_top - 6.0) * MM_TO_PT
    );
    let glue_desc = if has_gable {
        "Klebeziel auf Grundkarte (1L / 1R)".to_string()
    } else if has_cross_model {
        "Klebeziel (Tunnel-Seitenwände / Grundkarte)".to_string()
    } else if slice_count > 1 {
        format!("Klebeziel auf Grundkarte (1L/1R .. {slice_count}L/{slice_count}R)")
    } else {
        "Klebeziel auf Grundkarte".to_string()
    };
    let legend_rows = [
        ("0.08 0.08 0.08 RG 1.1 w [] 0 d", "Schnittlinie (durchschneiden)"),
        ("0.86 0.15 0.15 RG 1.1 w [6 3] 0 d", "Bergfalz (nach aussen knicken)"),
        ("0.15 0.38 0.92 RG 1.1 w [6 2.5 1.5 2.5] 0 d", "Talfalz (nach innen knicken)"),
        ("0.45 0.32 0.12 RG 0.9 w [3 2] 0 d", glue_desc.as_str()),
    ];
    for (idx, (style, desc)) in legend_rows.iter().enumerate() {
        let y_row = ly_top - 13.0 - (idx as f64) * 6.2;
        let _ = writeln!(s, "{style}");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l S",
            (rx + 4.0) * MM_TO_PT,
            (y_row + 1.0) * MM_TO_PT,
            (rx + 26.0) * MM_TO_PT,
            (y_row + 1.0) * MM_TO_PT
        );
        let _ = writeln!(
            s,
            "0.2 0.2 0.2 rg BT /F1 8 Tf {:.2} {:.2} Td ({}) Tj ET",
            (rx + 29.0) * MM_TO_PT,
            y_row * MM_TO_PT,
            pdf_escape(desc)
        );
    }

    // Box 2: Vector Schematic (GableHouse cross-section OR Tiefen-Kulisse layered side view)
    let sy_top = ly_top - 42.0;
    let sh = 54.0;
    let _ = writeln!(s, "0.97 0.97 0.96 rg 0.78 0.78 0.76 RG 0.6 w [] 0 d");
    let _ = writeln!(
        s,
        "{:.2} {:.2} {:.2} {:.2} re B",
        rx * MM_TO_PT,
        (sy_top - sh) * MM_TO_PT,
        rw * MM_TO_PT,
        sh * MM_TO_PT
    );
    let base_y = sy_top - 44.0;
    let mid_x = rx + rw * 0.5;
    if has_gable {
        let _ = writeln!(
            s,
            "0.15 0.25 0.45 rg BT /F2 9.5 Tf {:.2} {:.2} Td ({}) Tj ET",
            (rx + 4.0) * MM_TO_PT,
            (sy_top - 6.0) * MM_TO_PT,
            pdf_escape("Aufbau-Schema: Querschnitt bei 180°")
        );
        let _ = writeln!(s, "0.35 0.52 0.28 RG 1.8 w [] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l S",
            (rx + 12.0) * MM_TO_PT,
            base_y * MM_TO_PT,
            (rx + rw - 12.0) * MM_TO_PT,
            base_y * MM_TO_PT
        );
        let _ = writeln!(s, "0.80 0.18 0.16 RG 1.5 w [] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l {:.2} {:.2} l {:.2} {:.2} l {:.2} {:.2} l S",
            (mid_x - 30.0) * MM_TO_PT,
            base_y * MM_TO_PT,
            (mid_x - 22.0) * MM_TO_PT,
            base_y * MM_TO_PT,
            (mid_x - 22.0) * MM_TO_PT,
            (base_y + 18.0) * MM_TO_PT,
            mid_x * MM_TO_PT,
            (base_y + 33.0) * MM_TO_PT,
            (mid_x + 22.0) * MM_TO_PT,
            (base_y + 18.0) * MM_TO_PT,
            (mid_x + 22.0) * MM_TO_PT,
            base_y * MM_TO_PT
        );
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l S",
            (mid_x + 22.0) * MM_TO_PT,
            base_y * MM_TO_PT,
            (mid_x + 30.0) * MM_TO_PT,
            base_y * MM_TO_PT
        );
        let _ = writeln!(s, "0.15 0.38 0.92 RG 0.8 w [4 2 1 2] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l S",
            mid_x * MM_TO_PT,
            (base_y - 4.0) * MM_TO_PT,
            mid_x * MM_TO_PT,
            (base_y + 35.0) * MM_TO_PT
        );
        let labels = [
            (mid_x - 28.0, base_y - 4.0, "1L"),
            (mid_x + 25.0, base_y - 4.0, "1R"),
            (mid_x - 36.0, base_y + 9.0, "WAND L"),
            (mid_x + 24.0, base_y + 9.0, "WAND R"),
            (mid_x - 22.0, base_y + 27.0, "DACH L"),
            (mid_x + 11.0, base_y + 27.0, "DACH R"),
            (mid_x - 5.0, base_y + 35.5, "FIRST"),
            (mid_x - 10.0, base_y + 6.0, "INNENRAUM"),
        ];
        for (lx, ly, txt) in labels {
            let _ = writeln!(
                s,
                "0.15 0.15 0.15 rg BT /F1 6.8 Tf {:.2} {:.2} Td ({}) Tj ET",
                lx * MM_TO_PT,
                ly * MM_TO_PT,
                pdf_escape(txt)
            );
        }
    } else if has_cross_model {
        // Interlocking top-down grid schematic showing left/right SideWalls enclosing ribs #1..#N
        let _ = writeln!(
            s,
            "0.15 0.25 0.45 rg BT /F2 9.5 Tf {:.2} {:.2} Td ({}) Tj ET",
            (rx + 4.0) * MM_TO_PT,
            (sy_top - 6.0) * MM_TO_PT,
            pdf_escape("Aufbau-Schema: Draufsicht bei 180°")
        );
        let box_w = 56.0_f64;
        let box_h = 30.0_f64;
        let bx0 = mid_x - box_w * 0.5;
        let bx1 = mid_x + box_w * 0.5;
        let by0 = sy_top - 44.0;
        let by1 = by0 + box_h;

        // Spine valley fold line
        let _ = writeln!(s, "0.15 0.38 0.92 RG 0.8 w [4 2 1 2] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l S",
            mid_x * MM_TO_PT,
            (by0 - 4.0) * MM_TO_PT,
            mid_x * MM_TO_PT,
            (by1 + 4.0) * MM_TO_PT
        );
        // Longitudinal left & right SideWall profiles
        let _ = writeln!(s, "0.20 0.38 0.62 RG 2.2 w [] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l S",
            bx0 * MM_TO_PT,
            by0 * MM_TO_PT,
            bx0 * MM_TO_PT,
            by1 * MM_TO_PT
        );
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l S",
            bx1 * MM_TO_PT,
            by0 * MM_TO_PT,
            bx1 * MM_TO_PT,
            by1 * MM_TO_PT
        );
        // Transverse depth ribs (#1 at back/top .. #N at front/bottom)
        let n_layers = slice_count.clamp(1, 5);
        for i in 0..n_layers {
            let frac = if n_layers == 1 {
                0.5
            } else {
                (i as f64) / ((n_layers - 1) as f64)
            };
            let ry_pt = (by1 - frac * box_h) * MM_TO_PT;
            let _ = writeln!(s, "0.80 0.18 0.16 RG 1.6 w [] 0 d");
            let _ = writeln!(
                s,
                "{:.2} {ry_pt:.2} m {:.2} {ry_pt:.2} l S",
                bx0 * MM_TO_PT,
                bx1 * MM_TO_PT
            );
            let _ = writeln!(
                s,
                "0.15 0.15 0.15 rg BT /F2 6.6 Tf {:.2} {:.2} Td (#{}) Tj ET",
                (mid_x + 2.0) * MM_TO_PT,
                (by1 - frac * box_h + 1.0) * MM_TO_PT,
                i + 1
            );
        }
        let _ = writeln!(
            s,
            "0.20 0.35 0.55 rg BT /F1 6.6 Tf {:.2} {:.2} Td ({}) Tj ET",
            (bx0 - 20.0) * MM_TO_PT,
            f64::midpoint(by0, by1) * MM_TO_PT,
            pdf_escape("Seitenprofil L")
        );
        let _ = writeln!(
            s,
            "0.20 0.35 0.55 rg BT /F1 6.6 Tf {:.2} {:.2} Td ({}) Tj ET",
            (bx1 + 3.0) * MM_TO_PT,
            f64::midpoint(by0, by1) * MM_TO_PT,
            pdf_escape("Seitenprofil R")
        );
        let _ = writeln!(
            s,
            "0.35 0.38 0.42 rg BT /F1 6.6 Tf {:.2} {:.2} Td (Hinten) Tj ET",
            (mid_x - 5.0) * MM_TO_PT,
            (by1 + 5.0) * MM_TO_PT
        );
        let _ = writeln!(
            s,
            "0.35 0.38 0.42 rg BT /F1 6.6 Tf {:.2} {:.2} Td (Vorne) Tj ET",
            (mid_x - 4.5) * MM_TO_PT,
            (by0 - 7.5) * MM_TO_PT
        );
    } else if has_multi_style {
        // Multi-Style architectural cross-section showing Box-Fold, nested Tent-Fold, Step-Fold, and V-Fold
        let _ = writeln!(
            s,
            "0.15 0.25 0.45 rg BT /F2 9.5 Tf {:.2} {:.2} Td ({}) Tj ET",
            (rx + 4.0) * MM_TO_PT,
            (sy_top - 6.0) * MM_TO_PT,
            pdf_escape("Aufbau-Schema: Multi-Style bei 180°")
        );
        let _ = writeln!(s, "0.25 0.40 0.72 RG 1.5 w [] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l S",
            (rx + 10.0) * MM_TO_PT,
            base_y * MM_TO_PT,
            (rx + rw - 10.0) * MM_TO_PT,
            base_y * MM_TO_PT
        );
        // Box-Fold (left-center)
        let bx0 = rx + 20.0;
        let bx1 = rx + 50.0;
        let bh = 18.0;
        let _ = writeln!(s, "0.30 0.52 0.78 RG 1.6 w [] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l {:.2} {:.2} l S",
            bx0 * MM_TO_PT,
            base_y * MM_TO_PT,
            bx0 * MM_TO_PT,
            (base_y + bh) * MM_TO_PT,
            bx1 * MM_TO_PT,
            (base_y + bh) * MM_TO_PT,
            bx1 * MM_TO_PT,
            base_y * MM_TO_PT
        );
        // Nested Tent-Fold roof on top of Box-Fold
        let _ = writeln!(s, "0.86 0.42 0.32 RG 1.6 w [] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l S",
            (bx0 + 3.0) * MM_TO_PT,
            (base_y + bh) * MM_TO_PT,
            f64::midpoint(bx0, bx1) * MM_TO_PT,
            (base_y + bh + 13.0) * MM_TO_PT,
            (bx1 - 3.0) * MM_TO_PT,
            (base_y + bh) * MM_TO_PT
        );
        // Step-Fold (middle-right low platform)
        let sx0 = rx + 58.0;
        let sx1 = rx + 78.0;
        let sh_step = 10.0;
        let _ = writeln!(s, "0.45 0.68 0.56 RG 1.6 w [] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l {:.2} {:.2} l S",
            sx0 * MM_TO_PT,
            base_y * MM_TO_PT,
            sx0 * MM_TO_PT,
            (base_y + sh_step) * MM_TO_PT,
            sx1 * MM_TO_PT,
            (base_y + sh_step) * MM_TO_PT,
            sx1 * MM_TO_PT,
            base_y * MM_TO_PT
        );
        // V-Fold (front wedge)
        let vx0 = rx + 85.0;
        let _ = writeln!(s, "0.86 0.66 0.25 RG 1.6 w [] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l S",
            vx0 * MM_TO_PT,
            base_y * MM_TO_PT,
            (vx0 + 10.0) * MM_TO_PT,
            (base_y + 18.0) * MM_TO_PT,
            (vx0 + 18.0) * MM_TO_PT,
            base_y * MM_TO_PT
        );
        for (lx, ly, txt) in [
            (bx0 + 6.0, base_y + 8.0, "Box-Fold"),
            (bx0 + 5.5, base_y + bh + 15.0, "Tent-Fold"),
            (sx0 + 1.0, base_y + sh_step + 2.5, "Step-Fold"),
            (vx0 + 2.5, base_y + 20.0, "V-Fold"),
            (bx0 + 4.0, base_y - 4.2, "1L / 1R"),
            (sx0 + 3.0, base_y - 4.2, "2L / 2R"),
            (vx0 + 2.0, base_y - 4.2, "3L / 3R"),
        ] {
            let _ = writeln!(
                s,
                "0.18 0.20 0.24 rg BT /F1 6.4 Tf {:.2} {:.2} Td ({}) Tj ET",
                lx * MM_TO_PT,
                ly * MM_TO_PT,
                pdf_escape(txt)
            );
        }
    } else {
        // Layered side-profile schematic showing back-to-front order (1 = hinten .. N = vorne)
        let _ = writeln!(
            s,
            "0.15 0.25 0.45 rg BT /F2 9.5 Tf {:.2} {:.2} Td ({}) Tj ET",
            (rx + 4.0) * MM_TO_PT,
            (sy_top - 6.0) * MM_TO_PT,
            pdf_escape("Aufbau-Schema: Seitenprofil bei 180°")
        );
        let _ = writeln!(s, "0.25 0.40 0.72 RG 1.5 w [] 0 d");
        let _ = writeln!(
            s,
            "{:.2} {:.2} m {:.2} {:.2} l S",
            (rx + 12.0) * MM_TO_PT,
            base_y * MM_TO_PT,
            (rx + rw - 12.0) * MM_TO_PT,
            base_y * MM_TO_PT
        );
        let n_layers = slice_count.clamp(1, 5);
        let span_x = 68.0_f64;
        let x0 = mid_x - span_x * 0.5;
        for i in 0..n_layers {
            let frac = if n_layers == 1 {
                0.5
            } else {
                (i as f64) / ((n_layers - 1) as f64)
            };
            let px = x0 + frac * span_x;
            let px_pt = px * MM_TO_PT;
            let bar_h = 28.0 - frac * 3.0;
            // Upright slice
            let _ = writeln!(s, "0.80 0.18 0.16 RG 1.8 w [] 0 d");
            let _ = writeln!(
                s,
                "{px_pt:.2} {:.2} m {px_pt:.2} {:.2} l S",
                base_y * MM_TO_PT,
                (base_y + bar_h) * MM_TO_PT
            );
            // Glue-tab foot bar
            let _ = writeln!(s, "0.45 0.32 0.12 RG 1.2 w [] 0 d");
            let _ = writeln!(
                s,
                "{:.2} {:.2} m {:.2} {:.2} l S",
                (px - 3.0) * MM_TO_PT,
                base_y * MM_TO_PT,
                (px + 3.0) * MM_TO_PT,
                base_y * MM_TO_PT
            );
            // Label above & glue tab id below
            let _ = writeln!(
                s,
                "0.15 0.15 0.15 rg BT /F2 7 Tf {:.2} {:.2} Td (#{}) Tj ET",
                (px - 2.0) * MM_TO_PT,
                (base_y + bar_h + 2.0) * MM_TO_PT,
                i + 1
            );
            let _ = writeln!(
                s,
                "0.30 0.30 0.30 rg BT /F1 6.4 Tf {:.2} {:.2} Td ({}L/{}R) Tj ET",
                (px - 4.8) * MM_TO_PT,
                (base_y - 4.2) * MM_TO_PT,
                i + 1,
                i + 1
            );
        }
        let _ = writeln!(
            s,
            "0.35 0.38 0.42 rg BT /F1 6.8 Tf {:.2} {:.2} Td ({}) Tj ET",
            (rx + 5.0) * MM_TO_PT,
            (base_y + 12.0) * MM_TO_PT,
            pdf_escape("Hinten")
        );
        let _ = writeln!(
            s,
            "0.35 0.38 0.42 rg BT /F1 6.8 Tf {:.2} {:.2} Td ({}) Tj ET",
            (rx + rw - 16.0) * MM_TO_PT,
            (base_y + 12.0) * MM_TO_PT,
            pdf_escape("Vorne")
        );
    }

    // Box 3: Dimensioned Parts List & Tools
    let py_top = sy_top - sh - 6.0;
    let ph = (py_top - 14.0).max(34.0);
    let _ = writeln!(s, "0.97 0.97 0.96 rg 0.78 0.78 0.76 RG 0.6 w [] 0 d");
    let _ = writeln!(
        s,
        "{:.2} {:.2} {:.2} {:.2} re B",
        rx * MM_TO_PT,
        (py_top - ph) * MM_TO_PT,
        rw * MM_TO_PT,
        ph * MM_TO_PT
    );
    let _ = writeln!(
        s,
        "0.15 0.25 0.45 rg BT /F2 9.5 Tf {:.2} {:.2} Td ({}) Tj ET",
        (rx + 4.0) * MM_TO_PT,
        (py_top - 6.0) * MM_TO_PT,
        pdf_escape("Stückliste & Material")
    );
    let mut item_y = py_top - 12.0;
    let _ = writeln!(
        s,
        "0.2 0.2 0.2 rg BT /F1 7.6 Tf {:.2} {:.2} Td (Grundkarte: {:.0} x {:.0} mm [aufgeklappt], Laschen: {:.0} mm) Tj ET",
        (rx + 4.0) * MM_TO_PT,
        item_y * MM_TO_PT,
        doc.card.spread_width_mm(),
        doc.card.page_height_mm,
        doc.card.glue_tab_width_mm
    );
    item_y -= 4.6;
    let max_rows = 14usize;
    let shown_count = doc.mechanisms.len().min(max_rows);
    let row_step = if shown_count > 7 {
        ((ph - 22.0) / (shown_count as f64)).clamp(2.8, 4.1)
    } else {
        4.1
    };
    let row_font = if shown_count > 10 { 6.6 } else { 7.4 };
    for m in doc.mechanisms.iter().take(max_rows) {
        let parent_tag = m
            .parent
            .map_or_else(String::new, |p| format!(" [auf #{}]", p.0));
        let dims = match m.kind {
            MechanismKind::ParallelBox {
                y_min,
                y_max,
                depth,
                height,
            } => format!(" ({:.0}x{height:.0} mm, T={depth:.0}){parent_tag}", y_max - y_min),
            MechanismKind::ParallelTent {
                y_min,
                y_max,
                panel_len,
                ..
            } => format!(" ({:.0}x{panel_len:.0} mm){parent_tag}", y_max - y_min),
            MechanismKind::VFold {
                y_origin,
                length,
                ..
            } => format!(" (L={length:.0} mm, Y={y_origin:.0}){parent_tag}"),
            MechanismKind::FloatingPlane {
                y_origin,
                width,
                height,
                ..
            } => format!(" ({width:.0}x{height:.0} mm, Y={y_origin:.0})"),
            MechanismKind::TunnelFrame {
                y_origin,
                width,
                height,
                arched,
                ..
            } => format!(
                " ({width:.0}x{height:.0} mm, {}, Y={y_origin:.0})",
                if arched { "Bogen" } else { "Rahmen" }
            ),
            MechanismKind::SideWall {
                y_min,
                y_max,
                height,
                ..
            } => format!(" ({:.0}x{height:.0} mm, Y={y_min:.0}..{y_max:.0})", y_max - y_min),
            MechanismKind::GableHouse {
                width,
                wall_height,
                roof_height,
                ..
            } => format!(" ({width:.0}x{:.0} mm)", wall_height + roof_height),
            MechanismKind::AsymmetricVFold {
                y_origin,
                alpha_l_deg,
                alpha_r_deg,
                length,
                ..
            } => format!(" (L={length:.0} mm, a={alpha_l_deg:.0}/{alpha_r_deg:.0}, Y={y_origin:.0}){parent_tag}"),
        };
        let _ = writeln!(
            s,
            "0.2 0.2 0.2 rg BT /F1 {row_font:.1} Tf {:.2} {:.2} Td ({}) Tj ET",
            (rx + 4.0) * MM_TO_PT,
            item_y * MM_TO_PT,
            pdf_escape(&format!("- #{}: {}{dims}", m.id.0, m.name))
        );
        item_y -= row_step;
    }
    if doc.mechanisms.len() > max_rows {
        let extra = doc.mechanisms.len() - max_rows;
        let _ = writeln!(
            s,
            "0.35 0.35 0.38 rg BT /F1 6.6 Tf {:.2} {:.2} Td ({}) Tj ET",
            (rx + 4.0) * MM_TO_PT,
            item_y * MM_TO_PT,
            pdf_escape(&format!("... (+{extra} weitere Teile auf Seite 2)"))
        );
    }
    let _ = writeln!(
        s,
        "0.32 0.34 0.38 rg BT /F1 7.3 Tf {:.2} {:.2} Td (Werkzeug: Bastelmesser/Schere, Lineal, Falzbein, Weissleim) Tj ET",
        (rx + 4.0) * MM_TO_PT,
        (py_top - ph + 4.0) * MM_TO_PT
    );

    s
}

fn draw_scale_bar(s: &mut String, x_mm: f64, y_mm: f64) {
    let y_pt = y_mm * MM_TO_PT;
    let _ = writeln!(s, "0.1 0.1 0.1 RG 1.0 w [] 0 d");
    let _ = writeln!(
        s,
        "{:.2} {y_pt:.2} m {:.2} {y_pt:.2} l S",
        x_mm * MM_TO_PT,
        (x_mm + 50.0) * MM_TO_PT
    );
    let _ = writeln!(s, "0.1 0.1 0.1 RG 0.6 w [] 0 d");
    for tick in 0..=5 {
        let tx = (x_mm + f64::from(tick) * 10.0) * MM_TO_PT;
        let th = if tick == 0 || tick == 5 { 2.4 } else { 1.4 };
        let _ = writeln!(s, "{tx:.2} {:.2} m {tx:.2} {:.2} l S", y_pt, y_pt + th * MM_TO_PT);
    }
    let _ = writeln!(
        s,
        "0.1 0.1 0.1 rg BT /F1 6.8 Tf {:.2} {:.2} Td (50 mm Kontrollmass [10 mm Teilung]) Tj ET",
        (x_mm + 52.0) * MM_TO_PT,
        (y_mm - 1.0) * MM_TO_PT
    );
}

fn build_multi_page_pdf(
    pages: &[(f64, f64, &str)],
    images: &[(String, String, u32, u32, Vec<u8>)],
) -> Vec<u8> {
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = vec![0usize];

    let push_obj = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &str| {
        offsets.push(pdf.len());
        let id = offsets.len() - 1;
        pdf.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    };
    let push_stream = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, hdr: &str, data: &[u8]| {
        offsets.push(pdf.len());
        let id = offsets.len() - 1;
        pdf.extend_from_slice(format!("{id} 0 obj\n{hdr}\nstream\n").as_bytes());
        pdf.extend_from_slice(data);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
    };

    // Object layout:
    //   1 = Catalog
    //   2 = Pages
    //   3 = Font /F1 (Helvetica)
    //   4 = Font /F2 (Helvetica-Bold)
    //   5 .. 5 + n_pages - 1 = Page objects
    //   5 + n_pages .. 5 + 2*n_pages - 1 = Content streams
    //   5 + 2*n_pages .. = Image XObjects
    let n_pages = pages.len();
    let first_page_id = 5usize;
    let first_content_id = first_page_id + n_pages;
    let first_image_id = first_content_id + n_pages;

    let mut xobj_dict = String::new();
    for (idx, (_, key, _, _, _)) in images.iter().enumerate() {
        let _ = write!(xobj_dict, "/{key} {} 0 R ", first_image_id + idx);
    }
    let page_res = if xobj_dict.is_empty() {
        "<< /Font << /F1 3 0 R /F2 4 0 R >> >>".to_string()
    } else {
        format!("<< /Font << /F1 3 0 R /F2 4 0 R >> /XObject << {xobj_dict}>> >>")
    };

    let kids: Vec<String> = (0..n_pages)
        .map(|i| format!("{} 0 R", first_page_id + i))
        .collect();

    push_obj(&mut pdf, &mut offsets, "<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(
        &mut pdf,
        &mut offsets,
        &format!("<< /Type /Pages /Kids [{}] /Count {n_pages} >>", kids.join(" ")),
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
    );
    for (i, &(w_pt, h_pt, _)) in pages.iter().enumerate() {
        let cid = first_content_id + i;
        push_obj(
            &mut pdf,
            &mut offsets,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w_pt:.2} {h_pt:.2}] /Resources {page_res} /Contents {cid} 0 R >>"
            ),
        );
    }
    for &(_, _, content) in pages {
        push_stream(
            &mut pdf,
            &mut offsets,
            &format!("<< /Length {} >>", content.len()),
            content.as_bytes(),
        );
    }
    for (_, _, iw, ih, comp) in images {
        let hdr = format!(
            "<< /Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>",
            comp.len()
        );
        push_stream(&mut pdf, &mut offsets, &hdr, comp);
    }

    let xref_pos = pdf.len();
    let _ = writeln!(pdf, "xref\n0 {}", offsets.len());
    let _ = writeln!(pdf, "0000000000 65535 f ");
    for off in &offsets[1..] {
        let _ = writeln!(pdf, "{off:010} 00000 n ");
    }
    let _ = writeln!(
        pdf,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF",
        offsets.len()
    );
    pdf
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn pdf_image_matrix(
    rot_quarters: u8,
    left: f64,
    bottom: f64,
    width_pt: f64,
    height_pt: f64,
) -> [f64; 6] {
    match rot_quarters % 4 {
        1 => [0.0, -height_pt, width_pt, 0.0, left, bottom + height_pt],
        2 => [-width_pt, 0.0, 0.0, -height_pt, left + width_pt, bottom + height_pt],
        3 => [0.0, height_pt, -width_pt, 0.0, left + width_pt, bottom],
        _ => [width_pt, 0.0, 0.0, height_pt, left, bottom],
    }
}

pub(crate) fn pdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '–' | '—' => out.push('-'),
            '…' => out.push_str("..."),
            '×' => out.push('x'),
            '→' => out.push_str("->"),
            '←' => out.push_str("<-"),
            '↔' => out.push_str("<->"),
            '•' => out.push('*'),
            '„' | '“' | '”' => out.push('"'),
            '≥' => out.push_str(">="),
            '≤' => out.push_str("<="),
            c if c.is_ascii() => out.push(c),
            c if (c as u32) <= 0xFF => {
                let _ = write!(out, "\\{:03o}", c as u32);
            }
            _ => out.push('?'),
        }
    }
    out
}

use std::io::Write as _;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_contains_expected_plotter_layers() {
        let doc = Document::sample_stage_card();
        let svg = export_svg_string(&doc);
        assert!(svg.contains(r#"id="base-card""#));
        assert!(svg.contains(r#"id="glue-targets""#));
        assert!(svg.contains(r#"id="cut-lines""#));
        assert!(svg.contains(r#"id="mountain-folds""#));
        assert!(svg.contains(r#"id="valley-folds""#));
        assert!(svg.contains("50 mm Kontrollmass"));
    }

    #[test]
    fn pdf_header_and_trailer_are_valid() {
        let doc = Document::sample_stage_card();
        let bytes = export_pdf_bytes(&doc);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("%PDF-1.4\n"));
        assert!(text.contains("/Count 4"));
        assert!(text.contains("Bauanleitung"));
        assert!(text.contains("%%EOF"));
    }

    #[test]
    fn textured_pdf_embeds_xobject_images() {
        let mut doc = Document::new("Textured Test", popcraft_core::CardSpec::default());
        let img = TextureImage::new(4, 4, vec![220u8; 4 * 4 * 4]).expect("valid 4x4");
        let png = image_codec::encode_png(&img);
        doc.set_texture("front", image_codec::base64_encode(&png));
        let fid = doc.add_mechanism(
            "Front",
            popcraft_core::Rgb::new(200, 180, 150),
            popcraft_core::MechanismKind::FloatingPlane {
                y_origin: 40.0,
                width: 80.0,
                height: 60.0,
                depth: 20.0,
                silhouette: popcraft_core::SilhouetteKind::Rect,
            },
        );
        doc.set_mechanism_texture(fid, "front");

        let bytes = export_pdf_bytes(&doc);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/XObject"), "PDF must declare /XObject");
        assert!(text.contains("/Subtype /Image"), "PDF must embed /Image");
        assert!(text.contains("/Im0 Do"), "PDF page 2 must draw /Im0");
    }

    #[test]
    fn depth_slice_pdf_has_tailored_4_page_guide() {
        let mut doc = Document::new("Auto Import", popcraft_core::CardSpec::default());
        let img = TextureImage::new(4, 4, vec![210u8; 4 * 4 * 4]).expect("valid 4x4");
        let png = image_codec::encode_png(&img);
        doc.set_texture("slice_1", image_codec::base64_encode(&png));
        for (i, y) in [40.0, 80.0, 120.0].into_iter().enumerate() {
            let id = doc.add_mechanism(
                format!("Ebene {}", i + 1),
                popcraft_core::Rgb::new(180, 90, 80),
                popcraft_core::MechanismKind::FloatingPlane {
                    y_origin: y,
                    width: 90.0,
                    height: 45.0,
                    depth: 18.0,
                    silhouette: popcraft_core::SilhouetteKind::Rect,
                },
            );
            if i == 0 {
                doc.set_mechanism_texture(id, "slice_1");
            }
        }
        let bytes = export_pdf_bytes(&doc);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Count 4"));
        assert!(text.contains("Seitenprofil bei 180"));
        assert!(text.contains("Tiefen-Ebenen"));
        assert!(text.contains("1L/1R .. 3L/3R"));
        assert!(text.contains("R\\374ckseite: #1"));
        assert!(!text.contains("Dachfirst"));
        // Page 3 must emit horizontally mirrored image XObject (negative width scale)
        assert!(
            text.contains("q -255.12 0 0 127.56"),
            "expected horizontally mirrored /Im0 XObject on Page 3"
        );
        // Page 4 red vertical slice bars must sit inside the right-hand schematic box (x >= 166 mm)
        let bar_line_count = text
            .lines()
            .filter(|l| l.ends_with(" l S") && l.contains(" m "))
            .filter(|l| {
                let parts: Vec<&str> = l.split_whitespace().collect();
                parts.len() == 7 && parts[0] == parts[3] && parts[1] != parts[4]
            })
            .filter(|l| {
                let x_pt: f64 = l.split_whitespace().next().unwrap_or("0").parse().unwrap_or(0.0);
                x_pt > 166.0 * MM_TO_PT && x_pt < 283.0 * MM_TO_PT
            })
            .count();
        assert!(
            bar_line_count >= 3,
            "expected >=3 vertical slice bars inside right schematic box, got {bar_line_count}"
        );
    }
}
