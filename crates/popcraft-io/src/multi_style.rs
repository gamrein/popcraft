//! Automatic 3D primitive fitting & multi-style pop-up synthesis (inspired by Ruiz et al. 2014).
//!
//! Decomposes an arbitrary [`TexturedModel`] into volumetric primitives along the spine axis,
//! optionally splits pitched-roof blocks vertically into nested `Box-Fold` + `Tent-Fold` pairs,
//! classifies each primitive as `Box-Fold`, `Step-Fold`, `Tent-Fold`, or `V-Fold`, bakes
//! sub-volume orthographic textures + alpha contours, and produces a guaranteed flat-folding
//! 180° PopCraft [`Document`].

use popcraft_core::{Document, MechanismKind, Rgb};
use popcraft_math::Vec3;

use crate::auto_popup::{AutoPopupMode, AutoPopupOptions, AutoPopupResult, apply_base_card_style};
use crate::contour::extract_alpha_contour;
use crate::image_codec::encode_png_base64 as encode_b64;
use crate::popup_baker::{OrthoView, TexturedModel, render_ortho_view};

/// High-level mechanism archetype assigned to a volumetric primitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveStyle {
    BoxFold,
    StepFold,
    TentFold,
    VFold,
}

impl PrimitiveStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::BoxFold => "Box-Fold",
            Self::StepFold => "Step-Fold",
            Self::TentFold => "Tent-Fold",
            Self::VFold => "V-Fold",
        }
    }
}

/// Fitted volumetric bounding primitive extracted from the input 3D mesh.
#[derive(Debug, Clone)]
struct VolumetricPrimitive {
    z_min: f64,
    z_max: f64,
    x_min: f64,
    x_max: f64,
    y_min: f64,
    y_max: f64,
    roof_split_y: Option<f64>,
    style: PrimitiveStyle,
}

#[derive(Debug, Clone)]
struct DepthBin {
    has_data: bool,
    z0: f64,
    z1: f64,
    x_min: f64,
    x_max: f64,
    y_min: f64,
    y_max: f64,
    area: f64,
    top_taper: f64,
    pts: Vec<Vec3>,
}

fn clip_model_volume(
    model: &TexturedModel,
    z_lo: f64,
    z_hi: f64,
    y_lo: f64,
    y_hi: f64,
) -> TexturedModel {
    let pad_z = (z_hi - z_lo).abs() * 0.06 + 1e-4;
    let pad_y = (y_hi - y_lo).abs() * 0.06 + 1e-4;
    let tris: Vec<_> = model
        .tris
        .iter()
        .copied()
        .filter(|tri| {
            let depth_min = tri.verts[0].z.min(tri.verts[1].z).min(tri.verts[2].z);
            let depth_max = tri.verts[0].z.max(tri.verts[1].z).max(tri.verts[2].z);
            let height_min = tri.verts[0].y.min(tri.verts[1].y).min(tri.verts[2].y);
            let height_max = tri.verts[0].y.max(tri.verts[1].y).max(tri.verts[2].y);
            depth_max >= z_lo - pad_z
                && depth_min <= z_hi + pad_z
                && height_max >= y_lo - pad_y
                && height_min <= y_hi + pad_y
        })
        .collect();
    if tris.len() < 3 {
        return model.clone();
    }
    let mut sub = TexturedModel {
        tris,
        texture: model.texture.clone(),
        extra_textures: model.extra_textures.clone(),
        min: Vec3::ZERO,
        max: Vec3::ZERO,
    };
    sub.recompute_bounds();
    sub
}

fn compute_taper_ratio(points: &[Vec3], y_min: f64, y_max: f64) -> f64 {
    let h = (y_max - y_min).max(1e-6);
    let mut bot_min = f64::INFINITY;
    let mut bot_max = f64::NEG_INFINITY;
    let mut top_min = f64::INFINITY;
    let mut top_max = f64::NEG_INFINITY;
    for p in points {
        let fy = (p.y - y_min) / h;
        if fy <= 0.62 {
            bot_min = bot_min.min(p.x);
            bot_max = bot_max.max(p.x);
        }
        if fy >= 0.72 {
            top_min = top_min.min(p.x);
            top_max = top_max.max(p.x);
        }
    }
    let bot_w = (bot_max - bot_min).max(0.0);
    let top_w = (top_max - top_min).max(0.0);
    if bot_w < 1e-5 {
        1.0
    } else {
        (top_w / bot_w).clamp(0.0, 1.5)
    }
}

fn clip_poly_halfspace_z(poly: &[Vec3], z_plane: f64, keep_ge: bool) -> Vec<Vec3> {
    if poly.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(poly.len() + 1);
    let inside = |p: Vec3| {
        if keep_ge {
            p.z >= z_plane
        } else {
            p.z <= z_plane
        }
    };
    let mut prev = poly[poly.len() - 1];
    let mut prev_in = inside(prev);
    for &cur in poly {
        let cur_in = inside(cur);
        if cur_in != prev_in {
            let dz = cur.z - prev.z;
            let t = if dz.abs() > 1e-12 {
                ((z_plane - prev.z) / dz).clamp(0.0, 1.0)
            } else {
                0.0
            };
            out.push(Vec3::new(
                prev.x + t * (cur.x - prev.x),
                prev.y + t * (cur.y - prev.y),
                z_plane,
            ));
        }
        if cur_in {
            out.push(cur);
        }
        prev = cur;
        prev_in = cur_in;
    }
    out
}

fn clip_tri_to_z_slab(verts: [Vec3; 3], z0: f64, z1: f64) -> Vec<Vec3> {
    let p = clip_poly_halfspace_z(&verts, z0, true);
    clip_poly_halfspace_z(&p, z1, false)
}

fn poly_area_3d(poly: &[Vec3]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let p0 = poly[0];
    let mut area2 = 0.0;
    for i in 1..(poly.len() - 1) {
        area2 += (poly[i] - p0).cross(poly[i + 1] - p0).len();
    }
    area2 * 0.5
}

/// Checks if a primitive has a rectangular lower wall supporting a triangular/pitched roof above.
fn detect_roof_split_y(
    model: &TexturedModel,
    z0: f64,
    z1: f64,
    y_min: f64,
    y_max: f64,
) -> Option<f64> {
    let span_y = y_max - y_min;
    if span_y < 1e-4 {
        return None;
    }
    let mut lower_min = f64::INFINITY;
    let mut lower_max = f64::NEG_INFINITY;
    let mut upper_min = f64::INFINITY;
    let mut upper_max = f64::NEG_INFINITY;
    let mut mid_band = [(f64::INFINITY, f64::NEG_INFINITY); 10];

    for tri in &model.tris {
        let tz_min = tri.verts[0].z.min(tri.verts[1].z).min(tri.verts[2].z);
        let tz_max = tri.verts[0].z.max(tri.verts[1].z).max(tri.verts[2].z);
        if tz_max < z0 - 1e-5 || tz_min > z1 + 1e-5 {
            continue;
        }
        let clipped = clip_tri_to_z_slab(tri.verts, z0, z1);
        for v in clipped {
            let fy = ((v.y - y_min) / span_y).clamp(0.0, 0.9999);
            if fy <= 0.48 {
                lower_min = lower_min.min(v.x);
                lower_max = lower_max.max(v.x);
            }
            if fy >= 0.80 {
                upper_min = upper_min.min(v.x);
                upper_max = upper_max.max(v.x);
            }
            let b = (fy * 10.0) as usize;
            mid_band[b].0 = mid_band[b].0.min(v.x);
            mid_band[b].1 = mid_band[b].1.max(v.x);
        }
    }
    let lower_w = (lower_max - lower_min).max(0.0);
    let upper_w = (upper_max - upper_min).max(0.0);
    if lower_w < 1e-5 || upper_w / lower_w > 0.65 {
        return None;
    }
    for (b, &(mn, mx)) in mid_band.iter().enumerate().skip(5).take(4) {
        if mx > mn && (mx - mn) < lower_w * 0.82 {
            let split_frac = (b as f64 / 10.0).clamp(0.45, 0.72);
            return Some(y_min + split_frac * span_y);
        }
    }
    None
}

/// Fits 1..=4 volumetric primitives along the spine (`Z`) using exact Z-slab clipping
/// and greedy error-bounded merging.
fn fit_volumetric_primitives(model: &TexturedModel) -> Vec<VolumetricPrimitive> {
    let sz = model.size();
    let span_z = sz.z.max(1e-6);
    let bin_count = 24usize;
    let mut bins: Vec<DepthBin> = (0..bin_count)
        .map(|i| DepthBin {
            has_data: false,
            z0: model.min.z + (i as f64) / (bin_count as f64) * span_z,
            z1: model.min.z + ((i + 1) as f64) / (bin_count as f64) * span_z,
            x_min: f64::INFINITY,
            x_max: f64::NEG_INFINITY,
            y_min: f64::INFINITY,
            y_max: f64::NEG_INFINITY,
            area: 0.0,
            top_taper: 1.0,
            pts: Vec::new(),
        })
        .collect();

    for tri in &model.tris {
        let tz_min = tri.verts[0].z.min(tri.verts[1].z).min(tri.verts[2].z);
        let tz_max = tri.verts[0].z.max(tri.verts[1].z).max(tri.verts[2].z);
        let b0 = (((tz_min - model.min.z) / span_z) * (bin_count as f64))
            .floor()
            .clamp(0.0, (bin_count - 1) as f64) as usize;
        let b1 = (((tz_max - model.min.z) / span_z) * (bin_count as f64))
            .floor()
            .clamp(0.0, (bin_count - 1) as f64) as usize;
        for bin in bins.iter_mut().take(b1 + 1).skip(b0) {
            let poly = clip_tri_to_z_slab(tri.verts, bin.z0, bin.z1);
            if poly.is_empty() {
                continue;
            }
            bin.has_data = true;
            bin.area += poly_area_3d(&poly);
            for v in poly {
                bin.x_min = bin.x_min.min(v.x);
                bin.x_max = bin.x_max.max(v.x);
                bin.y_min = bin.y_min.min(v.y);
                bin.y_max = bin.y_max.max(v.y);
                bin.pts.push(v);
            }
        }
    }

    let mut groups: Vec<DepthBin> = Vec::new();
    for mut bin in bins {
        if !bin.has_data {
            continue;
        }
        bin.top_taper = compute_taper_ratio(&bin.pts, bin.y_min, bin.y_max);
        groups.push(bin);
    }
    if groups.is_empty() {
        return vec![VolumetricPrimitive {
            z_min: model.min.z,
            z_max: model.max.z,
            x_min: model.min.x,
            x_max: model.max.x,
            y_min: model.min.y,
            y_max: model.max.y,
            roof_split_y: None,
            style: PrimitiveStyle::BoxFold,
        }];
    }

    let max_h = sz.y.max(1e-6);
    let max_w = sz.x.max(1e-6);
    let total_area: f64 = groups.iter().map(|g| g.area).sum();

    // Gently trim only truly negligible ground-skirt bins (< 8% height AND < 2% surface area)
    // so architectural courtyards and platforms are preserved.
    let is_negligible_skirt = |g: &DepthBin| -> bool {
        let h_ok = (g.y_max - g.y_min) < 0.08 * max_h;
        let a_ok = total_area <= 1e-9 || (g.area / total_area) < 0.02;
        h_ok && a_ok
    };
    while groups.len() > 1 && is_negligible_skirt(&groups[0]) {
        groups.remove(0);
    }
    while groups.len() > 1 && is_negligible_skirt(&groups[groups.len() - 1]) {
        groups.pop();
    }

    // Greedily merge the two most similar adjacent depth groups until <= 4 remain
    // (or remaining transitions are distinct architectural/object steps).
    while groups.len() > 2 {
        let mut best_idx = 0usize;
        let mut best_cost = f64::INFINITY;
        for i in 0..(groups.len() - 1) {
            let left = &groups[i];
            let right = &groups[i + 1];
            let h_diff = ((left.y_max - left.y_min) - (right.y_max - right.y_min)).abs() / max_h;
            let w_diff = ((left.x_max - left.x_min) - (right.x_max - right.x_min)).abs() / max_w;
            let taper_diff = (left.top_taper - right.top_taper).abs();
            let cost = h_diff * 1.4 + w_diff * 1.1 + taper_diff * 0.7;
            if cost < best_cost {
                best_cost = cost;
                best_idx = i;
            }
        }
        if groups.len() <= 4 && best_cost > 0.28 {
            break;
        }
        let right = groups.remove(best_idx + 1);
        let left = &mut groups[best_idx];
        left.z1 = right.z1;
        left.x_min = left.x_min.min(right.x_min);
        left.x_max = left.x_max.max(right.x_max);
        left.y_min = left.y_min.min(right.y_min);
        left.y_max = left.y_max.max(right.y_max);
        left.area += right.area;
        left.pts.extend(right.pts);
        left.top_taper = compute_taper_ratio(&left.pts, left.y_min, left.y_max);
    }

    // Absorb narrow low-height edge/middle slivers (< 15% of Z span) into their nearest neighbor
    while groups.len() > 1 {
        let sliver = groups.iter().position(|g| {
            (g.z1 - g.z0) < 0.15 * span_z && (g.y_max - g.y_min) < 0.55 * max_h
        });
        let Some(idx) = sliver else {
            break;
        };
        let target_idx = if idx == 0 {
            1
        } else if idx + 1 == groups.len() {
            idx - 1
        } else {
            let cur_h = groups[idx].y_max - groups[idx].y_min;
            let dl = ((groups[idx - 1].y_max - groups[idx - 1].y_min) - cur_h).abs();
            let dr = ((groups[idx + 1].y_max - groups[idx + 1].y_min) - cur_h).abs();
            if dl <= dr { idx - 1 } else { idx + 1 }
        };
        let removed = groups.remove(idx);
        let dst = if target_idx > idx {
            &mut groups[target_idx - 1]
        } else {
            &mut groups[target_idx]
        };
        dst.z0 = dst.z0.min(removed.z0);
        dst.z1 = dst.z1.max(removed.z1);
        dst.x_min = dst.x_min.min(removed.x_min);
        dst.x_max = dst.x_max.max(removed.x_max);
        dst.y_min = dst.y_min.min(removed.y_min);
        dst.y_max = dst.y_max.max(removed.y_max);
        dst.area += removed.area;
        dst.pts.extend(removed.pts);
        dst.top_taper = compute_taper_ratio(&dst.pts, dst.y_min, dst.y_max);
    }

    // Build VolumetricPrimitives and classify into Box-Fold / Step-Fold / Tent-Fold / V-Fold
    let total_groups = groups.len();
    groups
        .into_iter()
        .enumerate()
        .map(|(idx, g)| {
            let p_w = (g.x_max - g.x_min).max(1e-5);
            let p_h = (g.y_max - g.y_min).max(1e-5);
            let p_z = (g.z1 - g.z0).max(1e-5);
            let is_end = idx == 0 || idx + 1 == total_groups;
            let roof_split_y = if p_h >= 0.55 * max_h {
                detect_roof_split_y(model, g.z0, g.z1, g.y_min, g.y_max)
            } else {
                None
            };
            let style = if roof_split_y.is_some() {
                // Split later into Box-Fold base + nested Tent-Fold roof
                PrimitiveStyle::BoxFold
            } else if g.top_taper < 0.70 {
                PrimitiveStyle::TentFold
            } else if is_end && (p_z / p_w) < 0.36 && p_h > 0.25 * max_h {
                PrimitiveStyle::VFold
            } else if p_h >= 0.55 * max_h {
                PrimitiveStyle::BoxFold
            } else {
                PrimitiveStyle::StepFold
            };
            VolumetricPrimitive {
                z_min: g.z0,
                z_max: g.z1,
                x_min: g.x_min,
                x_max: g.x_max,
                y_min: g.y_min,
                y_max: g.y_max,
                roof_split_y,
                style,
            }
        })
        .collect()
}

const CARDSTOCK_BG: [u8; 3] = [245, 239, 228];

fn bake_box_textures(
    doc: &mut Document,
    sub: &TexturedModel,
    top_model: &TexturedModel,
    prefix: &str,
    dims: (f64, f64, f64),
    eps: f64,
) {
    let (height_mm, depth_mm, len_mm) = dims;
    let side_aspect = (len_mm / height_mm.max(1.0)).clamp(0.25, 5.0);
    let (side_w, side_h) = if side_aspect >= 1.0 {
        let tw = 420u32;
        (tw, ((f64::from(tw) / side_aspect).round() as u32).clamp(64, 420))
    } else {
        let th = 420u32;
        (((f64::from(th) * side_aspect).round() as u32).clamp(64, 420), th)
    };
    let top_aspect = ((depth_mm * 2.0) / len_mm.max(1.0)).clamp(0.25, 5.0);
    let (top_w, top_h) = if top_aspect >= 1.0 {
        let tw = 420u32;
        (tw, ((f64::from(tw) / top_aspect).round() as u32).clamp(64, 420))
    } else {
        let th = 420u32;
        (((f64::from(th) * top_aspect).round() as u32).clamp(64, 420), th)
    };

    for (suffix, src_model, view, iw, ih) in [
        ("left", sub, OrthoView::LeftNegX, side_w, side_h),
        ("right", sub, OrthoView::RightPosX, side_w, side_h),
        ("top", top_model, OrthoView::TopPosY, top_w, top_h),
    ] {
        let mut img = render_ortho_view(src_model, view, iw, ih, 0.015, 0);
        let slot = format!("{prefix}_{suffix}");
        let contour = extract_alpha_contour(&img, 24, eps);
        img.dilate_bleed(4);
        let solid = img.composite_on_rgb(CARDSTOCK_BG);
        doc.set_texture(&slot, encode_b64(&solid));
        if contour.len() >= 4 {
            doc.set_contour(&slot, contour);
        }
    }
}

fn bake_tent_textures(
    doc: &mut Document,
    sub: &TexturedModel,
    prefix: &str,
    panel_len_mm: f64,
    len_mm: f64,
    eps: f64,
) {
    let slope_aspect = (len_mm / panel_len_mm.max(1.0)).clamp(0.25, 5.0);
    let (sw, sh) = if slope_aspect >= 1.0 {
        let tw = 420u32;
        (tw, ((f64::from(tw) / slope_aspect).round() as u32).clamp(64, 420))
    } else {
        let th = 420u32;
        (((f64::from(th) * slope_aspect).round() as u32).clamp(64, 420), th)
    };
    for (suffix, view) in [("left", OrthoView::RoofLeft), ("right", OrthoView::RoofRight)] {
        let mut img = render_ortho_view(sub, view, sw, sh, 0.015, 0);
        let slot = format!("{prefix}_{suffix}");
        let contour = extract_alpha_contour(&img, 24, eps);
        img.dilate_bleed(4);
        let solid = img.composite_on_rgb(CARDSTOCK_BG);
        doc.set_texture(&slot, encode_b64(&solid));
        if contour.len() >= 4 {
            doc.set_contour(&slot, contour);
        }
    }
}

fn bake_vfold_texture(doc: &mut Document, sub: &TexturedModel, slot: &str, eps: f64) {
    let mut img = render_ortho_view(sub, OrthoView::FrontPosZ, 360, 360, 0.015, 0);
    let contour = extract_alpha_contour(&img, 24, eps);
    img.dilate_bleed(4);
    let solid = img.composite_on_rgb(CARDSTOCK_BG);
    doc.set_texture(slot, encode_b64(&solid));
    if contour.len() >= 4 {
        doc.set_contour(slot, contour);
    }
}

/// Generates a guaranteed flat-folding multi-style 180° pop-up card from an oriented
/// [`TexturedModel`] by fitting volumetric primitives and assigning `Box-Fold`, `Step-Fold`,
/// `Tent-Fold` (including nested roofs on boxes), and `V-Fold` mechanisms.
pub fn generate_multi_style_popup(
    model: &TexturedModel,
    opts: &AutoPopupOptions,
) -> AutoPopupResult {
    let card = &opts.card;
    let mut doc = Document::new(&opts.title, card.clone());
    let primitives = fit_volumetric_primitives(model);

    let sz = model.size();
    let span_z = sz.z.max(1e-6);
    let max_spine = (card.page_height_mm - 32.0).max(60.0);
    let max_reach_x = (card.page_width_mm - 8.0).max(40.0);

    // Uniform 3D-to-card scale guaranteeing every primitive folds flat inside page bounds
    let worst_reach = primitives
        .iter()
        .map(|p| {
            let hw = (p.x_max - p.x_min) * 0.5;
            let ph = p.y_max - p.y_min;
            match p.style {
                PrimitiveStyle::BoxFold | PrimitiveStyle::StepFold => {
                    if let Some(split_y) = p.roof_split_y {
                        let base_h = split_y - p.y_min;
                        let roof_h = p.y_max - split_y;
                        hw + base_h + hw.hypot(roof_h)
                    } else {
                        hw + ph
                    }
                }
                PrimitiveStyle::TentFold => hw + hw.hypot(ph),
                PrimitiveStyle::VFold => ph.max(hw),
            }
        })
        .fold(1e-6_f64, f64::max);

    let scale = (max_spine / span_z).min(max_reach_x / worst_reach);
    let scaled_span_z = (span_z * scale).min(max_spine);
    let y_start = ((card.page_height_mm - scaled_span_z) * 0.5).max(12.0);
    let footprint_w = (sz.x * scale).clamp(24.0, card.spread_width_mm() - 16.0);

    let palette = [
        Rgb::new(76, 132, 200),  // Box-Fold
        Rgb::new(129, 178, 154), // Step-Fold
        Rgb::new(224, 122, 95),  // Tent-Fold
        Rgb::new(242, 204, 143), // V-Fold
    ];

    let mut mech_count = 0usize;
    let mut prev_y_end = y_start;

    for (idx, prim) in primitives.iter().enumerate() {
        // Map model Z (max.z = front y_start, min.z = back y_start + scaled_span_z)
        let raw_y0 = y_start + (model.max.z - prim.z_max) * scale;
        let raw_y1 = y_start + (model.max.z - prim.z_min) * scale;
        let mut y_min = raw_y0.max(prev_y_end + if idx == 0 { 0.0 } else { 1.5 });
        let mut y_max = raw_y1.max(y_min + 14.0);
        if y_max > card.page_height_mm - 10.0 {
            y_max = card.page_height_mm - 10.0;
            y_min = y_min.min(y_max - 10.0).max(8.0);
        }
        prev_y_end = y_max;
        let prim_len = (y_max - y_min).max(10.0);
        let half_w = ((prim.x_max - prim.x_min) * 0.5 * scale).clamp(10.0, max_reach_x * 0.48);
        let full_h = ((prim.y_max - prim.y_min) * scale).clamp(10.0, max_reach_x * 0.65);

        let sub = clip_model_volume(model, prim.z_min, prim.z_max, prim.y_min, prim.y_max);
        let label_num = idx + 1;

        match prim.style {
            PrimitiveStyle::BoxFold | PrimitiveStyle::StepFold => {
                if let Some(split_y) = prim.roof_split_y {
                    let base_h = ((split_y - prim.y_min) * scale).clamp(10.0, max_reach_x - half_w - 4.0);
                    let roof_h = ((prim.y_max - split_y) * scale).max(8.0);
                    let depth = half_w.min(card.page_width_mm - base_h - 6.0).max(10.0);

                    let box_id = doc.add_mechanism(
                        format!("Block {label_num} (Box-Fold)"),
                        palette[0],
                        MechanismKind::ParallelBox {
                            y_min,
                            y_max,
                            depth,
                            height: base_h,
                        },
                    );
                    let box_prefix = format!("ms_{label_num}_box");
                    let box_sub = clip_model_volume(model, prim.z_min, prim.z_max, prim.y_min, split_y);
                    bake_box_textures(
                        &mut doc,
                        &box_sub,
                        &sub,
                        &box_prefix,
                        (base_h, depth, prim_len),
                        opts.contour_epsilon_px,
                    );
                    doc.set_mechanism_texture(box_id, box_prefix);
                    mech_count += 1;

                    // Nested Tent-Fold roof mounted cleanly onto the box's top deck
                    let roof_base = (depth - 2.0).max(8.0);
                    let max_panel = (card.page_width_mm - 6.0 - roof_base).max(roof_base + 1.0);
                    let panel_len = roof_base.hypot(roof_h).min(max_panel).max(roof_base + 1.0);
                    let roof_id = doc.add_child_mechanism(
                        format!("Dach {label_num} (Tent-Fold)"),
                        palette[2],
                        Some(box_id),
                        MechanismKind::ParallelTent {
                            y_min,
                            y_max,
                            base_offset: roof_base,
                            panel_len,
                        },
                    );
                    let roof_prefix = format!("ms_{label_num}_roof");
                    let roof_sub = clip_model_volume(model, prim.z_min, prim.z_max, split_y, prim.y_max);
                    bake_tent_textures(
                        &mut doc,
                        &roof_sub,
                        &roof_prefix,
                        panel_len,
                        prim_len,
                        opts.contour_epsilon_px,
                    );
                    doc.set_mechanism_texture(roof_id, roof_prefix);
                    mech_count += 1;
                } else {
                    let is_step = prim.style == PrimitiveStyle::StepFold;
                    let height = full_h.min(card.page_width_mm - half_w - 6.0).max(8.0);
                    let depth = half_w.min(card.page_width_mm - height - 6.0).max(10.0);
                    let name = if is_step {
                        format!("Stufe {label_num} (Step-Fold)")
                    } else {
                        format!("Block {label_num} (Box-Fold)")
                    };
                    let col = if is_step { palette[1] } else { palette[0] };
                    let bid = doc.add_mechanism(
                        name,
                        col,
                        MechanismKind::ParallelBox {
                            y_min,
                            y_max,
                            depth,
                            height,
                        },
                    );
                    let prefix = format!("ms_{label_num}_box");
                    bake_box_textures(
                        &mut doc,
                        &sub,
                        &sub,
                        &prefix,
                        (height, depth, prim_len),
                        opts.contour_epsilon_px,
                    );
                    doc.set_mechanism_texture(bid, prefix);
                    mech_count += 1;
                }
            }
            PrimitiveStyle::TentFold => {
                let base_offset = half_w.min((card.page_width_mm - 8.0) * 0.45).max(8.0);
                let max_panel = (card.page_width_mm - 6.0 - base_offset).max(base_offset + 1.0);
                let panel_len = base_offset.hypot(full_h).min(max_panel).max(base_offset + 1.0);
                let tid = doc.add_mechanism(
                    format!("First {label_num} (Tent-Fold)"),
                    palette[2],
                    MechanismKind::ParallelTent {
                        y_min,
                        y_max,
                        base_offset,
                        panel_len,
                    },
                );
                let prefix = format!("ms_{label_num}_tent");
                bake_tent_textures(
                    &mut doc,
                    &sub,
                    &prefix,
                    panel_len,
                    prim_len,
                    opts.contour_epsilon_px,
                );
                doc.set_mechanism_texture(tid, prefix);
                mech_count += 1;
            }
            PrimitiveStyle::VFold => {
                let y_origin = y_min.clamp(12.0, card.page_height_mm - 34.0);
                let max_len = (card.page_height_mm - y_origin - 8.0)
                    .min(card.page_width_mm - 10.0)
                    .max(14.0);
                let length = (full_h.max(half_w)).min(max_len).max(14.0);
                let alpha_deg = 32.0;
                let beta_deg = 56.0;
                let vid = doc.add_mechanism(
                    format!("Keil {label_num} (V-Fold)"),
                    palette[3],
                    MechanismKind::VFold {
                        y_origin,
                        alpha_deg,
                        beta_deg,
                        length,
                    },
                );
                let slot = format!("ms_{label_num}_vfold");
                bake_vfold_texture(&mut doc, &sub, &slot, opts.contour_epsilon_px);
                doc.set_mechanism_texture(vid, slot);
                mech_count += 1;
            }
        }
    }

    // Fallback safety: if no mechanisms were added, add a single Box-Fold
    if mech_count == 0 {
        doc.add_mechanism(
            "Block 1 (Box-Fold)",
            palette[0],
            MechanismKind::ParallelBox {
                y_min: 50.0,
                y_max: 110.0,
                depth: 28.0,
                height: 36.0,
            },
        );
        mech_count = 1;
    }

    apply_base_card_style(
        &mut doc,
        model,
        opts.base_style,
        footprint_w,
        y_start,
        prev_y_end.max(y_start + 14.0),
    );

    AutoPopupResult {
        doc,
        chosen_mode: AutoPopupMode::MultiStyle,
        layer_count: mech_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup_baker::TexturedTri;
    use crate::texture::TextureImage;
    use popcraft_math::Vec2;

    fn add_box(tris: &mut Vec<TexturedTri>, x0: f64, x1: f64, y0: f64, y1: f64, z0: f64, z1: f64) {
        let uv = [
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ];
        let mut quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| {
            tris.push(TexturedTri {
                verts: [a, b, c],
                uvs: [uv[0], uv[1], uv[2]],
                tex_idx: 0,
            });
            tris.push(TexturedTri {
                verts: [a, c, d],
                uvs: [uv[0], uv[2], uv[3]],
                tex_idx: 0,
            });
        };
        let (v000, v100, v110, v010) = (
            Vec3::new(x0, y0, z0),
            Vec3::new(x1, y0, z0),
            Vec3::new(x1, y1, z0),
            Vec3::new(x0, y1, z0),
        );
        let (v001, v101, v111, v011) = (
            Vec3::new(x0, y0, z1),
            Vec3::new(x1, y0, z1),
            Vec3::new(x1, y1, z1),
            Vec3::new(x0, y1, z1),
        );
        quad(v001, v101, v111, v011);
        quad(v100, v000, v010, v110);
        quad(v000, v001, v011, v010);
        quad(v101, v100, v110, v111);
        quad(v011, v111, v110, v010);
    }

    fn make_castle_like_model() -> TexturedModel {
        let tex = TextureImage::new(4, 4, vec![190u8; 4 * 4 * 4]).expect("4x4");
        let mut tris = Vec::new();
        // Low front courtyard step
        add_box(&mut tris, -0.9, 0.9, 0.0, 0.45, 0.6, 1.4);
        // Tall middle keep block
        add_box(&mut tris, -0.85, 0.85, 0.0, 1.2, -0.5, 0.55);
        // Tapered pitched roof atop middle keep
        let uv = [Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(0.5, 1.0)];
        let (r0, r1, r2, r3) = (
            Vec3::new(-0.85, 1.2, -0.5),
            Vec3::new(0.85, 1.2, -0.5),
            Vec3::new(0.85, 1.2, 0.55),
            Vec3::new(-0.85, 1.2, 0.55),
        );
        let (p0, p1) = (Vec3::new(0.0, 2.0, -0.5), Vec3::new(0.0, 2.0, 0.55));
        tris.push(TexturedTri { verts: [r0, r3, p1], uvs: uv, tex_idx: 0 });
        tris.push(TexturedTri { verts: [r0, p1, p0], uvs: uv, tex_idx: 0 });
        tris.push(TexturedTri { verts: [r2, r1, p0], uvs: uv, tex_idx: 0 });
        tris.push(TexturedTri { verts: [r2, p0, p1], uvs: uv, tex_idx: 0 });
        // Rear gable wall
        add_box(&mut tris, -0.7, 0.7, 0.0, 0.9, -1.3, -0.55);

        let mut model = TexturedModel {
            tris,
            texture: tex,
            extra_textures: Vec::new(),
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        };
        model.recompute_bounds();
        model
    }

    #[test]
    fn multi_style_decomposes_into_mixed_valid_mechanisms_with_textures() {
        let model = make_castle_like_model();
        let opts = AutoPopupOptions {
            title: "Multi-Style Castle".to_string(),
            mode: AutoPopupMode::MultiStyle,
            ..AutoPopupOptions::default()
        };
        let res = generate_multi_style_popup(&model, &opts);
        assert_eq!(res.chosen_mode, AutoPopupMode::MultiStyle);
        assert!(res.doc.mechanisms.len() >= 3);
        let has_box = res
            .doc
            .mechanisms
            .iter()
            .any(|m| matches!(m.kind, MechanismKind::ParallelBox { .. }));
        let has_tent = res
            .doc
            .mechanisms
            .iter()
            .any(|m| matches!(m.kind, MechanismKind::ParallelTent { .. }));
        assert!(has_box, "expected at least one Box/Step-Fold");
        assert!(has_tent, "expected a nested or standalone Tent-Fold roof");
        assert!(
            res.doc.mechanisms.iter().any(|m| m.texture_slot.is_some()),
            "mechanisms should carry baked sub-volume texture slots"
        );
        let issues = res.doc.validate();
        assert!(
            issues.is_empty(),
            "multi-style pop-up must validate cleanly: {issues:?}"
        );
    }
}
