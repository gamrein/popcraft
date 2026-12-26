//! Direct 2D PNG layer & tunnel-book pop-up importer (`layered_png`).
//!
//! Converts 1..N flat RGBA8 PNG illustrations (ordered back-to-front) into a valid,
//! 100% flat-folding 180° PopCraft [`Document`] without requiring a 3D mesh:
//! - Optional rounded **white sticker border** (`offset_mm`) via Euclidean mask dilation
//! - Automatic **outer silhouette + interior hole cutouts** (arches, windows, frames)
//! - Clean aspect-preserving sizing guaranteed to fit closed inside the card bounds
//! - Optional left/right Leporello `SideWall` strips forming a freestanding Tunnel Book

use std::path::Path;

use popcraft_core::{CardSpec, Document, MechanismKind, Rgb, SilhouetteKind};

use crate::IoError;
use crate::contour::{
    add_ground_bridge, clean_alpha_speckles, extract_alpha_contours_with_holes, offset_alpha_mask,
};
use crate::image_codec::{decode_image_file, encode_png_base64};
use crate::texture::TextureImage;

/// Cutting border style for flat 2D PNG pop-up layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderStyle {
    /// Clean transparent edges in 3D (no white halo); PDF automatically extends matching
    /// artwork edge colors (full-bleed) outside the cut line so no white paper flashes.
    #[default]
    EdgeBleed,
    /// Rounded opaque white sticker-style cutting margin around the artwork (`offset_mm`).
    WhiteSticker,
    /// Tight die-cut strictly on the artwork silhouette with no extra border.
    None,
}

/// Options controlling direct 2D PNG layer / tunnel-book import.
#[derive(Debug, Clone)]
pub struct LayeredPngOptions {
    pub title: String,
    pub card: CardSpec,
    /// Cutting border style (default: [`BorderStyle::EdgeBleed`] for seamless 3D depth).
    pub border_style: BorderStyle,
    /// Extra border width in mm when using [`BorderStyle::WhiteSticker`].
    pub offset_mm: f64,
    /// Alpha threshold (`1..=254`) separating artwork from transparent background.
    pub alpha_threshold: u8,
    /// Douglas-Peucker contour simplification tolerance, in pixels.
    pub simplify_px: f64,
    /// Remove stray isolated dust pixels before tracing silhouettes.
    pub speckle_cleanup: bool,
    /// Connect floating mid-air layers downward to the bottom fold line with a muted ground base.
    pub ground_bridge: bool,
    /// Add matching left/right `SideWall` strips framing the layers like a Tunnel Book.
    pub include_side_walls: bool,
    /// Cardstock color reference (retained for API compatibility).
    pub paper_bg: [u8; 3],
}

impl Default for LayeredPngOptions {
    fn default() -> Self {
        Self {
            title: "PopCraft Layered Tunnel".to_string(),
            card: CardSpec::default(),
            border_style: BorderStyle::EdgeBleed,
            offset_mm: 1.2,
            alpha_threshold: 24,
            simplify_px: 1.8,
            speckle_cleanup: true,
            ground_bridge: true,
            include_side_walls: false,
            paper_bg: [245, 239, 228],
        }
    }
}

/// Summary returned alongside a generated layered PNG [`Document`].
#[derive(Debug, Clone)]
pub struct LayeredPngResult {
    pub doc: Document,
    pub layer_count: usize,
    pub hole_count: usize,
    pub bridged_count: usize,
}

/// Loads PNG/BMP/PPM layer files ordered **back-to-front** and builds a flat-folding 180° pop-up.
pub fn generate_popup_from_png_files(
    paths: &[&Path],
    opts: &LayeredPngOptions,
) -> Result<LayeredPngResult, IoError> {
    if paths.is_empty() {
        return Err(IoError::Parse {
            format: "LAYER",
            line: None,
            message: "Mindestens eine Bilddatei (PNG/BMP/PPM) angeben.".to_string(),
        });
    }
    let mut layers = Vec::with_capacity(paths.len());
    for path in paths {
        let img = decode_image_file(path)?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Ebene")
            .to_string();
        layers.push((stem, img));
    }
    Ok(generate_popup_from_png_images(&layers, opts))
}

/// Builds a flat-folding 180° pop-up from pre-decoded RGBA8 images ordered **back-to-front**.
pub fn generate_popup_from_png_images(
    layers: &[(String, TextureImage)],
    opts: &LayeredPngOptions,
) -> LayeredPngResult {
    let card = &opts.card;
    let mut doc = Document::new(&opts.title, card.clone());
    if layers.is_empty() {
        return LayeredPngResult {
            doc,
            layer_count: 0,
            hole_count: 0,
            bridged_count: 0,
        };
    }

    let n = layers.len();
    let palette = [
        Rgb::new(112, 146, 178),
        Rgb::new(138, 168, 134),
        Rgb::new(208, 166, 118),
        Rgb::new(186, 134, 128),
        Rgb::new(146, 132, 174),
    ];

    // Reserve clean spine margins and depth spacing so layers never touch closed card edges:
    //   y_origin + half_w <= page_height_mm - 4
    //   half_w + height   <= page_width_mm - 6
    let usable_depth = if n <= 1 {
        0.0
    } else {
        (card.page_height_mm * 0.28).min(52.0)
    };
    let step_y = if n <= 1 {
        0.0
    } else {
        usable_depth / ((n - 1) as f64)
    };

    // Determine common physical scale so all layers share consistent proportions.
    let max_aspect = layers
        .iter()
        .map(|(_, img)| f64::from(img.width.max(1)) / f64::from(img.height.max(1)))
        .fold(1.0_f64, f64::max);
    let max_w_from_card = (card.page_width_mm - 14.0).max(40.0) * 1.1;
    let max_w_by_fold = (card.page_width_mm - 8.0) / (0.5 + 1.0 / max_aspect.max(0.3));
    let target_width = max_w_from_card.min(max_w_by_fold).clamp(40.0, 110.0);

    // Compute tallest layer height to anchor the back-to-front stack cleanly inside the card.
    let mut dims: Vec<(f64, f64)> = Vec::with_capacity(n);
    let mut max_half_w = 0.0_f64;
    let mut max_height = 0.0_f64;
    for (_, img) in layers {
        let aspect = (f64::from(img.width.max(1)) / f64::from(img.height.max(1))).clamp(0.25, 4.0);
        let mut w_mm = target_width;
        let mut h_mm = w_mm / aspect;
        let reach_limit = (card.page_width_mm - 6.0).max(30.0);
        if w_mm * 0.5 + h_mm > reach_limit {
            let scale = reach_limit / (w_mm * 0.5 + h_mm);
            w_mm *= scale;
            h_mm *= scale;
        }
        max_half_w = max_half_w.max(w_mm * 0.5);
        max_height = max_height.max(h_mm);
        dims.push((w_mm, h_mm));
    }

    let y_front = ((card.page_height_mm - usable_depth - max_half_w) * 0.48)
        .max(14.0 + card.glue_tab_width_mm);
    let y_back = (y_front + usable_depth).min(card.page_height_mm - max_half_w - 4.0);
    let actual_step = if n <= 1 {
        0.0
    } else {
        (y_back - y_front).max(0.0) / ((n - 1) as f64)
    };
    let _ = step_y;

    let mut total_holes = 0usize;
    let mut bridged_count = 0usize;
    for (idx, ((name, raw_img), &(w_mm, h_mm))) in layers.iter().zip(dims.iter()).enumerate() {
        let y_origin = y_back - (idx as f64) * actual_step;
        let mut working = if opts.speckle_cleanup {
            let px_area = (raw_img.width as usize).saturating_mul(raw_img.height as usize);
            let min_area = (px_area / 2000).clamp(40, 600);
            clean_alpha_speckles(raw_img, opts.alpha_threshold, min_area)
        } else {
            raw_img.clone()
        };

        if opts.ground_bridge {
            let (bridged, did_bridge) = add_ground_bridge(&working, opts.alpha_threshold);
            working = bridged;
            if did_bridge {
                bridged_count += 1;
            }
        }

        if opts.border_style == BorderStyle::WhiteSticker && opts.offset_mm > 0.05 {
            let offset_px =
                (opts.offset_mm * f64::from(raw_img.width) / w_mm.max(1.0)).clamp(0.0, 24.0);
            if offset_px >= 0.5 {
                working = offset_alpha_mask(&working, offset_px, opts.alpha_threshold);
            }
        }

        let contour_set =
            extract_alpha_contours_with_holes(&working, opts.alpha_threshold, opts.simplify_px);
        total_holes += contour_set.holes.len();

        // Keep true RGBA alpha so the 3D viewport lets you see straight through front layers
        // into deeper layers with ZERO white halo; PDF export adds matching colored edge bleed.
        let slot = format!("layer_{}", idx + 1);
        doc.set_texture(&slot, encode_png_base64(&working));
        if contour_set.outer.len() >= 4 || !contour_set.holes.is_empty() {
            doc.set_contour_with_holes(&slot, contour_set.outer, contour_set.holes);
        }

        let id = doc.add_mechanism(
            name.clone(),
            palette[idx % palette.len()],
            MechanismKind::FloatingPlane {
                y_origin,
                width: w_mm,
                height: h_mm,
                depth: actual_step.max(8.0),
                silhouette: SilhouetteKind::Rect,
            },
        );
        if let Some(m) = doc.mechanisms.iter_mut().find(|m| m.id == id) {
            m.texture_slot = Some(slot);
        }
    }

    if opts.include_side_walls && n >= 2 {
        let wall_h = max_height.min(card.page_width_mm - max_half_w - 6.0).max(16.0);
        doc.add_mechanism(
            "Tunnelwand L",
            Rgb::new(196, 184, 162),
            MechanismKind::SideWall {
                is_right: false,
                x_offset: max_half_w,
                y_min: y_front,
                y_max: y_back,
                height: wall_h,
            },
        );
        doc.add_mechanism(
            "Tunnelwand R",
            Rgb::new(186, 174, 152),
            MechanismKind::SideWall {
                is_right: true,
                x_offset: max_half_w,
                y_min: y_front,
                y_max: y_back,
                height: wall_h,
            },
        );
    }

    LayeredPngResult {
        doc,
        layer_count: n,
        hole_count: total_holes,
        bridged_count,
    }
}

/// Convenience helper that appends a single flat PNG layer (speckle-cleaned, auto-bridged,
/// and preserving true RGBA transparency for seamless 3D depth) to an existing [`Document`].
pub fn append_png_layer_to_document(
    doc: &mut Document,
    name: impl Into<String>,
    raw_img: &TextureImage,
    offset_mm: f64,
    alpha_threshold: u8,
) -> (popcraft_core::MechanismId, usize) {
    let idx = doc.mechanisms.len() + 1;
    let slot = format!("png_layer_{}_{idx}", doc.next_id);
    let aspect = (f64::from(raw_img.width.max(1)) / f64::from(raw_img.height.max(1))).clamp(0.25, 4.0);
    let reach_limit = (doc.card.page_width_mm - 10.0).max(30.0);
    let mut w_mm = 78.0_f64.min(reach_limit);
    let mut h_mm = w_mm / aspect;
    if w_mm * 0.5 + h_mm > reach_limit {
        let scale = reach_limit / (w_mm * 0.5 + h_mm);
        w_mm *= scale;
        h_mm *= scale;
    }
    let y_origin = (doc.card.page_height_mm * 0.45)
        .clamp(16.0, (doc.card.page_height_mm - w_mm * 0.5 - 6.0).max(16.0));
    let px_area = (raw_img.width as usize).saturating_mul(raw_img.height as usize);
    let min_area = (px_area / 2000).clamp(40, 600);
    let cleaned = clean_alpha_speckles(raw_img, alpha_threshold, min_area);
    let (mut working, _) = add_ground_bridge(&cleaned, alpha_threshold);
    if offset_mm > 0.05 {
        let offset_px =
            (offset_mm * f64::from(raw_img.width) / w_mm.max(1.0)).clamp(0.0, 24.0);
        if offset_px >= 0.5 {
            working = offset_alpha_mask(&working, offset_px, alpha_threshold);
        }
    }
    let contour_set = extract_alpha_contours_with_holes(&working, alpha_threshold, 1.8);
    let hole_count = contour_set.holes.len();
    doc.set_texture(&slot, encode_png_base64(&working));
    if contour_set.outer.len() >= 4 || hole_count > 0 {
        doc.set_contour_with_holes(&slot, contour_set.outer, contour_set.holes);
    }
    let id = doc.add_mechanism(
        name,
        Rgb::new(150, 170, 145),
        MechanismKind::FloatingPlane {
            y_origin,
            width: w_mm,
            height: h_mm,
            depth: 12.0,
            silhouette: SilhouetteKind::Rect,
        },
    );
    if let Some(m) = doc.mechanisms.iter_mut().find(|m| m.id == id) {
        m.texture_slot = Some(slot);
    }
    (id, hole_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_arch_frame_png(width: u32, height: u32, rgb: [u8; 3]) -> TextureImage {
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        let cx = f64::from(width) * 0.5;
        for y in 0..height {
            for x in 0..width {
                let in_outer = (6..(width - 6)).contains(&x) && (6..(height - 4)).contains(&y);
                let in_rect_win = (20..(width - 20)).contains(&x) && (30..(height - 14)).contains(&y);
                let dx = f64::from(x) - cx;
                let dy = f64::from(y) - 30.0;
                let in_arch =
                    dy <= 0.0 && (dx * dx + dy * dy) <= (f64::from(width) * 0.5 - 20.0).powi(2);
                if in_outer && !in_rect_win && !in_arch {
                    let idx = ((y * width + x) * 4) as usize;
                    rgba[idx] = rgb[0];
                    rgba[idx + 1] = rgb[1];
                    rgba[idx + 2] = rgb[2];
                    rgba[idx + 3] = 255;
                }
            }
        }
        TextureImage::new(width, height, rgba).expect("arch frame")
    }

    #[test]
    fn layered_png_builds_valid_tunnel_with_holes_and_sticker_border() {
        let back = TextureImage::new(64, 64, [210, 224, 240, 255].repeat(64 * 64)).expect("bg");
        let arch = make_arch_frame_png(80, 80, [120, 80, 56]);
        let opts = LayeredPngOptions {
            title: "Alice Tunnel Test".to_string(),
            offset_mm: 1.5,
            include_side_walls: true,
            ..LayeredPngOptions::default()
        };
        let res = generate_popup_from_png_images(
            &[("Hintergrund".to_string(), back), ("Torbogen".to_string(), arch)],
            &opts,
        );
        assert_eq!(res.layer_count, 2);
        assert!(res.hole_count >= 1, "arch frame must yield an interior hole");
        assert_eq!(res.doc.mechanisms.len(), 4, "2 layers + 2 tunnel side walls");
        let issues = res.doc.validate();
        assert!(issues.is_empty(), "layered tunnel must validate cleanly: {issues:?}");
        let collisions = res.doc.check_collisions();
        assert!(collisions.is_empty(), "layered tunnel must not collide: {collisions:?}");

        // Embedded arch layer must retain alpha = 0 inside the viewing window for 3D see-through preview
        let layer2 = res
            .doc
            .textures
            .iter()
            .find(|t| t.slot == "layer_2")
            .expect("layer_2 embedded texture");
        let png = crate::image_codec::base64_decode(&layer2.png_base64).expect("base64");
        let decoded = crate::image_codec::decode_image_bytes(&png).expect("png");
        assert_eq!(
            decoded.get_pixel(40, 44)[3],
            0,
            "arch hole must stay transparent in embedded RGBA PNG for 3D preview"
        );
    }
}
