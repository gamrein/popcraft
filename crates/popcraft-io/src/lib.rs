pub mod contour;
pub mod deflate;
pub mod error;
pub mod image_codec;
pub mod popup_baker;
pub mod project;
pub mod texture;

pub use contour::extract_alpha_contour;
pub use error::IoError;
pub use popup_baker::{
    OrthoView, TexturedModel, bake_cozy_interior_texture, bake_garden_spread_texture,
    load_textured_obj, punch_cutout_windows, render_ortho_view, write_contact_sheet_png,
    write_textured_popup_pdf,
};
pub use project::{deserialize_project, read_project, serialize_project, write_project};
pub use texture::TextureImage;

use popcraft_core::{CutPiece2D, Document, LineKind};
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
    let tab_w = doc.card.glue_tab_width_mm;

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
        for gt in m.glue_targets_on_spread(tab_w) {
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
    // A4 landscape (297 x 210 mm) or fit to spread if larger
    let sheet_width_mm = (doc.card.spread_width_mm() + 24.0).max(297.0);
    let sheet_height_mm = (doc.card.page_height_mm + 24.0).max(210.0);
    let sheet_width_pt = sheet_width_mm * MM_TO_PT;
    let sheet_height_pt = sheet_height_mm * MM_TO_PT;

    let spread_w = doc.card.spread_width_mm();
    let spread_h = doc.card.page_height_mm;
    let ox = (sheet_width_mm - spread_w) * 0.5;
    let oy = (sheet_height_mm - spread_h) * 0.5;
    let spine_x = ox + doc.card.page_width_mm;
    let tab_w = doc.card.glue_tab_width_mm;

    // Decode any embedded PNG textures from the project for PDF /XObject embedding.
    // Apply ~2 mm edge color bleed (10 px on ~350-450 px textures) for contoured die-cut pieces.
    let mut pdf_images: Vec<(String, String, u32, u32, Vec<u8>)> = Vec::new();
    for tex in &doc.textures {
        if let Ok(png_bytes) = image_codec::base64_decode(&tex.png_base64)
            && let Ok(img) = image_codec::decode_image_bytes(&png_bytes)
        {
            let key = format!("Im{}", pdf_images.len());
            let bleed_px = if doc.contour_for(&tex.slot).is_some() { 10 } else { 0 };
            let rgb = img.to_rgb_on_white_with_bleed(bleed_px);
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
    let _ = writeln!(p1, "0.1 0.1 0.1 RG 0.8 w [] 0 d");
    let _ = writeln!(
        p1,
        "{:.2} {:.2} {:.2} {:.2} re S",
        ox * MM_TO_PT,
        oy * MM_TO_PT,
        spread_w * MM_TO_PT,
        spread_h * MM_TO_PT
    );
    // Spine valley fold
    let _ = writeln!(p1, "0.15 0.35 0.85 RG 0.85 w [6 3 2 3] 0 d");
    let _ = writeln!(
        p1,
        "{:.2} {:.2} m {:.2} {:.2} l S",
        spine_x * MM_TO_PT,
        oy * MM_TO_PT,
        spine_x * MM_TO_PT,
        (oy + spread_h) * MM_TO_PT
    );
    // Glue targets (root mechanisms only; nested children print on their parent deck)
    for m in &doc.mechanisms {
        if m.parent.is_some() {
            continue;
        }
        for gt in m.glue_targets_on_spread(tab_w) {
            let _ = writeln!(p1, "0.97 0.95 0.90 rg 0.45 0.32 0.12 RG 0.7 w [3 2] 0 d");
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
    // Title & 50 mm scale bar
    let _ = writeln!(
        p1,
        "0.1 0.1 0.1 rg BT /F1 9 Tf {:.2} {:.2} Td (PopCraft - {} [Seite 1: Grundkarte]) Tj ET",
        12.0 * MM_TO_PT,
        (sheet_height_mm - 7.0) * MM_TO_PT,
        pdf_escape(&doc.title)
    );
    let _ = writeln!(p1, "0.1 0.1 0.1 RG 1.0 w [] 0 d");
    let _ = writeln!(
        p1,
        "{:.2} {:.2} m {:.2} {:.2} l S",
        12.0 * MM_TO_PT,
        6.0 * MM_TO_PT,
        62.0 * MM_TO_PT,
        6.0 * MM_TO_PT
    );
    let _ = writeln!(
        p1,
        "BT /F1 7 Tf {:.2} {:.2} Td (50 mm Kontrollmass) Tj ET",
        64.0 * MM_TO_PT,
        4.5 * MM_TO_PT
    );

    // Page 2 content stream: cut pieces (with embedded textures & tinted glue tabs)
    let packed = pack_pieces(doc, sheet_width_mm, 14.0, 10.0);
    let max_parts_bottom = packed
        .iter()
        .map(|p| p.y + p.piece.height)
        .fold(0.0_f64, f64::max);
    let p2_height_mm = (max_parts_bottom + 26.0).max(sheet_height_mm);
    let p2_height_pt = p2_height_mm * MM_TO_PT;

    let mut p2 = String::new();
    let _ = writeln!(
        p2,
        "0.1 0.1 0.1 rg BT /F1 9 Tf {:.2} {:.2} Td (PopCraft - {} [Seite 2: Mechanismen]) Tj ET",
        12.0 * MM_TO_PT,
        (p2_height_mm - 7.0) * MM_TO_PT,
        pdf_escape(&doc.title)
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
        // Draw embedded texture image(s) underneath cut & fold lines
        if let Some(ref slot) = pp.piece.texture_slot
            && let Some((tx, ty, tw, th)) = pp.piece.texture_rect
            && let Some((_, key, _, _, _)) = pdf_images.iter().find(|(s, _, _, _, _)| s == slot)
        {
            let draw_left_pt = (px_off + tx) * MM_TO_PT;
            let draw_bottom_pt = (py_top - ty - th) * MM_TO_PT;
            let draw_width_pt = tw * MM_TO_PT;
            let draw_height_pt = th * MM_TO_PT;
            let _ = writeln!(
                p2,
                "q {draw_width_pt:.2} 0 0 {draw_height_pt:.2} {draw_left_pt:.2} {draw_bottom_pt:.2} cm /{key} Do Q"
            );
        }
        for tp in &pp.piece.extra_textures {
            if let Some((_, key, _, _, _)) = pdf_images.iter().find(|(s, _, _, _, _)| s == &tp.slot)
            {
                let left = (px_off + tp.x) * MM_TO_PT;
                let bottom = (py_top - tp.y - tp.h) * MM_TO_PT;
                let width_pt = tp.w * MM_TO_PT;
                let height_pt = tp.h * MM_TO_PT;
                let cm = match tp.rot_quarters % 4 {
                    1 => format!("0 {:.2} {width_pt:.2} 0 {left:.2} {:.2}", -height_pt, bottom + height_pt),
                    2 => format!("{:.2} 0 0 {:.2} {:.2} {:.2}", -width_pt, -height_pt, left + width_pt, bottom + height_pt),
                    3 => format!("0 {height_pt:.2} {:.2} 0 {:.2} {bottom:.2}", -width_pt, left + width_pt),
                    _ => format!("{width_pt:.2} 0 0 {height_pt:.2} {left:.2} {bottom:.2}"),
                };
                let _ = writeln!(p2, "q {cm} cm /{key} Do Q");
            }
        }
        for seg in &pp.piece.segments {
            match seg.kind {
                LineKind::Cut => {
                    let _ = writeln!(p2, "0.08 0.08 0.08 RG 0.85 w [] 0 d");
                }
                LineKind::Mountain => {
                    let _ = writeln!(p2, "0.86 0.15 0.15 RG 0.85 w [6 3] 0 d");
                }
                LineKind::Valley => {
                    let _ = writeln!(p2, "0.15 0.38 0.92 RG 0.85 w [6 2.5 1.5 2.5] 0 d");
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
    // Page 2 legend footer
    let _ = writeln!(
        p2,
        "0.15 0.15 0.15 rg BT /F1 7.5 Tf {:.2} {:.2} Td (Legende: Schnitt = schwarz durchgezogen | Bergfalz = rot gestrichelt | Talfalz = blau strichpunktiert | Klebelaschen: 1L/1R auf Grundkarte, FL/FR/RL/RR innen an Wand L/R) Tj ET",
        12.0 * MM_TO_PT,
        5.0 * MM_TO_PT
    );

    build_two_page_pdf(sheet_width_pt, sheet_height_pt, p2_height_pt, &p1, &p2, &pdf_images)
}

pub fn write_pdf(doc: &Document, path: &Path) -> std::io::Result<()> {
    fs::write(path, export_pdf_bytes(doc))
}

fn build_two_page_pdf(
    w_pt: f64,
    h1_pt: f64,
    h2_pt: f64,
    content1: &str,
    content2: &str,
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

    // Image object IDs start at 8
    let mut xobj_dict = String::new();
    for (idx, (_, key, _, _, _)) in images.iter().enumerate() {
        let _ = write!(xobj_dict, "/{key} {} 0 R ", 8 + idx);
    }
    let page_res = if xobj_dict.is_empty() {
        "<< /Font << /F1 5 0 R >> >>".to_string()
    } else {
        format!("<< /Font << /F1 5 0 R >> /XObject << {xobj_dict}>> >>")
    };

    push_obj(&mut pdf, &mut offsets, "<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(&mut pdf, &mut offsets, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>");
    push_obj(
        &mut pdf,
        &mut offsets,
        &format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w_pt:.2} {h1_pt:.2}] /Resources {page_res} /Contents 6 0 R >>"
        ),
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        &format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w_pt:.2} {h2_pt:.2}] /Resources {page_res} /Contents 7 0 R >>"
        ),
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    push_stream(
        &mut pdf,
        &mut offsets,
        &format!("<< /Length {} >>", content1.len()),
        content1.as_bytes(),
    );
    push_stream(
        &mut pdf,
        &mut offsets,
        &format!("<< /Length {} >>", content2.len()),
        content2.as_bytes(),
    );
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
}

fn pdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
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
        assert!(text.contains("/Count 2"));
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
}
