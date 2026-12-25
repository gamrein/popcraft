//! Universal 3D-to-Pop-Up generator (`auto_popup`).
//!
//! Converts any loaded [`TexturedModel`] (`.obj`, `.glb`, or `.zip`) into a valid,
//! flat-folding 180° PopCraft [`Document`] using either:
//! - **Depth-Slicing (`DepthSlices`)**: 2..=5 parallel [`MechanismKind::FloatingPlane`] layers
//!   with exact alpha silhouettes (works for *any* 3D object: animals, trees, castles, characters).
//! - **3D Gable House (`GableHouse`)**: automatic eaves/roof proportion analysis + 6 baked faces
//!   + interior backdrop wall.
//! - **Auto**: heuristic selection based on the 3D model's vertical width profile.

use popcraft_core::{CardSpec, Document, MechanismKind, Rgb, SilhouetteKind};

use crate::contour::extract_alpha_contour;
use crate::image_codec::encode_png_base64 as encode_b64;
use crate::popup_baker::{
    OrthoView, TexturedModel, bake_cozy_interior_texture, bake_garden_spread_texture,
    render_ortho_depth_slice, render_ortho_view,
};
use crate::texture::TextureImage;

/// Pop-Up generation archetype.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoPopupMode {
    /// Automatic depth-slicing into `layers` (`2..=5`) parallel die-cut layers.
    DepthSlices { layers: usize },
    /// Interlocking cross/layered model: `layers` (`2..=5`) transverse depth slices
    /// framed by longitudinal left & right `SideWall` profiles for full 360° volume.
    CrossSlices { layers: usize },
    /// Automatic 3D primitive fitting assigning `Box-Fold`, `Step-Fold`, `Tent-Fold`,
    /// and `V-Fold` mechanisms with sub-volume textures and nested roofs (Ruiz et al. 2014).
    MultiStyle,
    /// 3D flat-folding GableHouse with automatic wall/roof proportion analysis.
    GableHouse,
    /// Heuristic auto-selection between `GableHouse` and `DepthSlices`.
    Auto,
}

/// Base card spread background style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseCardStyle {
    /// Orthographic top-down view rendered from the 3D model onto warm paper.
    ModelTopDown,
    /// Illustrated storybook meadow with cobblestone path.
    StorybookMeadow,
    /// Clean neutral cardstock without base texture.
    NeutralPaper,
}

/// Options controlling universal 3D-to-Pop-Up generation.
#[derive(Debug, Clone)]
pub struct AutoPopupOptions {
    pub title: String,
    pub mode: AutoPopupMode,
    pub base_style: BaseCardStyle,
    pub card: CardSpec,
    /// Quarter-turns around vertical Y axis (`0..=3`) to orient the model's front toward `+Z`.
    pub yaw_quarters: u8,
    /// Convert Z-up models (e.g. raw Blender exports) to Y-up before baking.
    pub swap_y_z: bool,
    /// Douglas-Peucker contour simplification tolerance in pixels.
    pub contour_epsilon_px: f64,
}

impl Default for AutoPopupOptions {
    fn default() -> Self {
        Self {
            title: "PopCraft 3D Pop-Up".to_string(),
            mode: AutoPopupMode::Auto,
            base_style: BaseCardStyle::ModelTopDown,
            card: CardSpec::default(),
            yaw_quarters: 0,
            swap_y_z: false,
            contour_epsilon_px: 2.2,
        }
    }
}

/// Result summary returned alongside the generated [`Document`].
#[derive(Debug, Clone)]
pub struct AutoPopupResult {
    pub doc: Document,
    pub chosen_mode: AutoPopupMode,
    pub layer_count: usize,
}

#[derive(Debug, Clone, Copy)]
enum ResolvedAutoMode {
    GableHouse,
    DepthSlices(usize),
    CrossSlices(usize),
    MultiStyle,
}

/// Detects whether a loaded 3D model is Z-up (common in Blender/CAD exports)
/// rather than Y-up by comparing area-weighted normal projections onto Z and Y.
pub fn detect_is_z_up(model: &TexturedModel) -> bool {
    let mut sum_z = 0.0_f64;
    let mut sum_y = 0.0_f64;
    for tri in &model.tris {
        let e1 = tri.verts[1] - tri.verts[0];
        let e2 = tri.verts[2] - tri.verts[0];
        let n = e1.cross(e2);
        // |n| = 2 * tri_area, so |n.z| and |n.y| are exact area-weighted projections.
        sum_z += n.z.abs();
        sum_y += n.y.abs();
    }
    sum_z > 1e-6 && sum_z > sum_y * 1.4
}

/// Generates a complete, flat-folding 180° PopCraft [`Document`] from any [`TexturedModel`].
pub fn generate_popup_from_model(
    source_model: &TexturedModel,
    opts: &AutoPopupOptions,
) -> AutoPopupResult {
    let mut model = source_model.clone();
    if opts.swap_y_z {
        model.swap_y_z();
    }
    if !opts.yaw_quarters.is_multiple_of(4) {
        model.rotate_y_90(opts.yaw_quarters);
    }

    let resolved_mode = match opts.mode {
        AutoPopupMode::Auto => {
            if looks_like_gable_house(&model) {
                ResolvedAutoMode::GableHouse
            } else {
                ResolvedAutoMode::DepthSlices(3)
            }
        }
        AutoPopupMode::GableHouse => ResolvedAutoMode::GableHouse,
        AutoPopupMode::DepthSlices { layers } => ResolvedAutoMode::DepthSlices(layers.clamp(2, 5)),
        AutoPopupMode::CrossSlices { layers } => ResolvedAutoMode::CrossSlices(layers.clamp(2, 5)),
        AutoPopupMode::MultiStyle => ResolvedAutoMode::MultiStyle,
    };

    match resolved_mode {
        ResolvedAutoMode::GableHouse => generate_gable_house_popup(&model, opts),
        ResolvedAutoMode::DepthSlices(layers) => {
            generate_depth_slices_popup_inner(&model, opts, layers, false)
        }
        ResolvedAutoMode::CrossSlices(layers) => {
            generate_depth_slices_popup_inner(&model, opts, layers, true)
        }
        ResolvedAutoMode::MultiStyle => crate::multi_style::generate_multi_style_popup(&model, opts),
    }
}

/// Heuristic: checks whether the mesh has a building-like lower wall band that tapers cleanly
/// into a central roof ridge in the upper half.
fn looks_like_gable_house(model: &TexturedModel) -> bool {
    let sz = model.size();
    if sz.x < 1e-4 || sz.y < 1e-4 || sz.z < 1e-4 {
        return false;
    }
    // Houses are roughly compact in X/Y/Z (not ultra-flat or ultra-wide like crabs/ships)
    let aspect_xy = sz.x / sz.y;
    if !(0.65..=1.65).contains(&aspect_xy) {
        return false;
    }
    let profile = horizontal_width_profile(model, 10);
    let lower_w = (profile[2] + profile[3] + profile[4]) / 3.0;
    let upper_w = profile[8];
    let top_w = profile[9];
    lower_w > 0.35 && upper_w < lower_w * 0.72 && top_w < lower_w * 0.45
}

/// Samples normalized X-width (`0..=1`) across `bins` vertical Y-bands from bottom (0) to top (`bins-1`)
/// using exact triangle-edge intersections against band midplanes to avoid vertex-only holes.
fn horizontal_width_profile(model: &TexturedModel, bins: usize) -> Vec<f64> {
    let sz = model.size();
    let span_x = sz.x.max(1e-6);
    let span_y = sz.y.max(1e-6);
    let mut min_xs = vec![f64::INFINITY; bins];
    let mut max_xs = vec![f64::NEG_INFINITY; bins];
    for tri in &model.tris {
        let ty_min = tri.verts[0].y.min(tri.verts[1].y).min(tri.verts[2].y);
        let ty_max = tri.verts[0].y.max(tri.verts[1].y).max(tri.verts[2].y);
        let b0 = (((ty_min - model.min.y) / span_y) * (bins as f64))
            .floor()
            .clamp(0.0, (bins - 1) as f64) as usize;
        let b1 = (((ty_max - model.min.y) / span_y) * (bins as f64))
            .floor()
            .clamp(0.0, (bins - 1) as f64) as usize;
        for b in b0..=b1 {
            let y0 = model.min.y + (b as f64) / (bins as f64) * span_y;
            let y1 = model.min.y + ((b + 1) as f64) / (bins as f64) * span_y;
            let y_mid = f64::midpoint(y0, y1);
            // Include vertices inside the Y-band
            for &v in &tri.verts {
                if v.y >= y0 && v.y <= y1 {
                    min_xs[b] = min_xs[b].min(v.x);
                    max_xs[b] = max_xs[b].max(v.x);
                }
            }
            // Include triangle edge intersections with the band midplane (prevents 0.0 holes on tall walls)
            for &(a, c) in &[
                (tri.verts[0], tri.verts[1]),
                (tri.verts[1], tri.verts[2]),
                (tri.verts[2], tri.verts[0]),
            ] {
                if (a.y <= y_mid && c.y >= y_mid) || (c.y <= y_mid && a.y >= y_mid) {
                    let dy = c.y - a.y;
                    let x = if dy.abs() > 1e-12 {
                        a.x + ((y_mid - a.y) / dy) * (c.x - a.x)
                    } else {
                        f64::midpoint(a.x, c.x)
                    };
                    min_xs[b] = min_xs[b].min(x);
                    max_xs[b] = max_xs[b].max(x);
                }
            }
        }
    }
    (0..bins)
        .map(|b| {
            if max_xs[b] > min_xs[b] {
                ((max_xs[b] - min_xs[b]) / span_x).clamp(0.0, 1.0)
            } else {
                0.0
            }
        })
        .collect()
}

fn generate_depth_slices_popup_inner(
    model: &TexturedModel,
    opts: &AutoPopupOptions,
    layers: usize,
    with_side_walls: bool,
) -> AutoPopupResult {
    let card = &opts.card;
    let mut doc = Document::new(&opts.title, card.clone());

    let sz = model.size();
    let aspect_xy = (sz.x / sz.y.max(1e-6)).clamp(0.30, 4.0);
    let depth_ratio = (sz.z / sz.x.max(1e-6)).clamp(0.15, 4.5);

    // Guarantee every layer fits cleanly inside the folded card (width*0.5 + depth <= page_w - 6)
    let max_depth = 34.0_f64.min(card.page_width_mm * 0.25);
    let max_w = ((card.page_width_mm - max_depth - 8.0) * 2.0).min(136.0);
    let max_spine = (card.page_height_mm - 24.0).max(40.0);

    // Match pixel canvas aspect ratio exactly to panel mm aspect ratio (zero squishing!)
    let tex_w = 512u32;
    let tex_h = ((f64::from(tex_w) / aspect_xy).round() as u32).clamp(96, 512);
    let exact_aspect = f64::from(tex_w) / f64::from(tex_h);

    // Uniform 3D scaling across ALL three axes (X = width, Y = height, Z = spine depth)
    // so long models (e.g. cars, trains, ships) never have their depth squished.
    // Flat-fold bounds:
    //   1) Spine:    y_front + y_span + plane_h <= card.page_height_mm
    //   2) SideWall: plane_w * 0.5 + plane_h <= card.page_width_mm - 6 (when enabled)
    let plane_w_from_spine = max_spine / (depth_ratio + 1.0 / exact_aspect);
    let plane_w_from_side = if with_side_walls {
        (card.page_width_mm - 6.0) / (0.5 + 1.0 / exact_aspect)
    } else {
        f64::INFINITY
    };
    let plane_w = max_w
        .min(plane_w_from_spine)
        .min(plane_w_from_side)
        .max(24.0);
    let plane_h = plane_w / exact_aspect;
    let y_span = (plane_w * depth_ratio).min((max_spine - plane_h).max(12.0));

    let y_front = ((card.page_height_mm - (y_span + plane_h)) * 0.5).max(12.0);
    let overlap = 0.04_f64;

    let mut created_layers = 0usize;
    let mut actual_y_min = f64::INFINITY;
    let mut actual_y_max = f64::NEG_INFINITY;
    let palette = [
        Rgb::new(196, 112, 92),
        Rgb::new(124, 162, 198),
        Rgb::new(136, 178, 134),
        Rgb::new(224, 178, 108),
        Rgb::new(168, 132, 186),
    ];

    for i in 0..layers {
        // i = 0 is farthest back (depth_frac 0..1/N), i = layers-1 is closest front
        let d0 = ((i as f64) / (layers as f64) - overlap).clamp(0.0, 1.0);
        let d1 = (((i + 1) as f64) / (layers as f64) + overlap).clamp(0.0, 1.0);
        let slice_img = render_ortho_depth_slice(
            model,
            OrthoView::FrontPosZ,
            tex_w,
            tex_h,
            0.03,
            0,
            (d0, d1),
        );

        let opaque_count = slice_img
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 24)
            .count();
        if opaque_count < 60 {
            continue;
        }

        let contour = extract_alpha_contour(&slice_img, 24, opts.contour_epsilon_px);
        let slot = format!("slice_{}", created_layers + 1);
        doc.set_texture(&slot, encode_b64(&slice_img));
        if contour.len() >= 4 {
            doc.set_contour(&slot, contour);
        }

        // Back slice sits higher on card (larger y_origin), front slice sits lower (smaller y_origin)
        let t = if layers <= 1 {
            0.5
        } else {
            1.0 - (i as f64) / ((layers - 1) as f64)
        };
        let y_origin = y_front + t * y_span;
        actual_y_min = actual_y_min.min(y_origin);
        actual_y_max = actual_y_max.max(y_origin);
        let depth = (12.0 + (1.0 - t) * (max_depth - 12.0))
            .min(card.page_width_mm - plane_w * 0.5 - 4.0)
            .max(8.0);

        let layer_name = match (i, layers) {
            (0, _) => format!("Ebene {} (Hinten)", created_layers + 1),
            (idx, n) if idx + 1 == n => format!("Ebene {} (Vorne)", created_layers + 1),
            _ => format!("Ebene {} (Mitte)", created_layers + 1),
        };
        let mid = doc.add_mechanism(
            layer_name,
            palette[created_layers % palette.len()],
            MechanismKind::FloatingPlane {
                y_origin,
                width: plane_w,
                height: plane_h,
                depth,
                silhouette: SilhouetteKind::Rect,
            },
        );
        doc.set_mechanism_texture(mid, slot);
        created_layers += 1;
    }

    let side_y_min = if actual_y_min.is_finite() {
        actual_y_min
    } else {
        y_front
    };
    let side_y_max = if actual_y_max.is_finite() && actual_y_max > side_y_min + 1.0 {
        actual_y_max
    } else {
        y_front + y_span
    };

    if with_side_walls && side_y_max > side_y_min + 1.0 {
        // Match (tex_side_w / tex_side_h) to the model's true Z/Y side aspect ratio so
        // render_ortho_view uses the exact same vertical fill (1 - 2*pad_frac) as the front slices.
        // Previously clamping tex_side_w to 512 while keeping tex_h tall shrank long models
        // (e.g. sports cars) vertically by ~2x.
        let side_aspect = (sz.z / sz.y.max(1e-6)).clamp(0.25, 6.0);
        let (tex_side_w, tex_side_h) = if side_aspect >= 1.0 {
            let tw = 640u32;
            let th = ((f64::from(tw) / side_aspect).round() as u32).clamp(64, 512);
            (tw, th)
        } else {
            let th = 512u32;
            let tw = ((f64::from(th) * side_aspect).round() as u32).clamp(64, 512);
            (tw, th)
        };
        let half_w = plane_w * 0.5;
        for (is_right, view, slot, label, col) in [
            (
                false,
                OrthoView::LeftNegX,
                "side_left",
                "Seitenprofil Links",
                Rgb::new(112, 134, 168),
            ),
            (
                true,
                OrthoView::RightPosX,
                "side_right",
                "Seitenprofil Rechts",
                Rgb::new(104, 126, 158),
            ),
        ] {
            let side_img = render_ortho_view(model, view, tex_side_w, tex_side_h, 0.03, 0);
            let contour = extract_alpha_contour(&side_img, 24, opts.contour_epsilon_px);
            doc.set_texture(slot, encode_b64(&side_img));
            if contour.len() >= 4 {
                doc.set_contour(slot, contour);
            }
            let sid = doc.add_mechanism(
                label,
                col,
                MechanismKind::SideWall {
                    is_right,
                    x_offset: half_w,
                    y_min: side_y_min,
                    y_max: side_y_max,
                    height: plane_h,
                },
            );
            doc.set_mechanism_texture(sid, slot);
        }
    }

    // Apply chosen base card style
    apply_base_card_style(
        &mut doc,
        model,
        opts.base_style,
        plane_w,
        side_y_min,
        side_y_max,
    );

    let chosen_mode = if with_side_walls {
        AutoPopupMode::CrossSlices {
            layers: created_layers,
        }
    } else {
        AutoPopupMode::DepthSlices {
            layers: created_layers,
        }
    };
    AutoPopupResult {
        doc,
        chosen_mode,
        layer_count: created_layers,
    }
}

fn generate_gable_house_popup(
    model: &TexturedModel,
    opts: &AutoPopupOptions,
) -> AutoPopupResult {
    let card = &opts.card;
    let mut doc = Document::new(&opts.title, card.clone());

    // Measure wall-to-roof transition automatically from the vertical width profile
    let profile = horizontal_width_profile(model, 16);
    let max_lower = profile[1..7]
        .iter()
        .copied()
        .fold(0.1_f64, f64::max);
    let mut eave_bin = 8usize;
    for (b, &w) in profile.iter().enumerate().skip(4) {
        if w < max_lower * 0.82 {
            eave_bin = b;
            break;
        }
    }
    let wall_frac = (eave_bin as f64 / 16.0).clamp(0.35, 0.62);
    let eave_v = (1.0 - wall_frac).clamp(0.38, 0.65);

    // Bake tight front/back first so we lock 3D/2D proportions to the exact rendered aspect ratio
    let render_tight = |view: OrthoView, w: u32, h: u32| {
        render_ortho_view(model, view, w, h, 0.01, 0).crop_to_opaque_bbox(0)
    };
    let img_front = render_tight(OrthoView::FrontPosZ, 512, 512);
    let img_back = render_tight(OrthoView::BackNegZ, 512, 512);
    let img_left = render_tight(OrthoView::LeftNegX, 460, 460).crop_uv(0.0, eave_v, 1.0, 1.0);
    let img_right = render_tight(OrthoView::RightPosX, 460, 460).crop_uv(0.0, eave_v, 1.0, 1.0);
    let img_roof_l = render_tight(OrthoView::RoofLeft, 480, 480).crop_uv(0.05, 0.06, 0.95, eave_v);
    let img_roof_r = render_tight(OrthoView::RoofRight, 480, 480).crop_uv(0.05, 0.06, 0.95, eave_v);
    let img_interior = bake_cozy_interior_texture(420, 240);

    let sz = model.size();
    let front_aspect =
        (f64::from(img_front.width) / f64::from(img_front.height.max(1))).clamp(0.45, 3.8);
    let depth_ratio = (sz.z / sz.x.max(1e-6)).clamp(0.20, 3.50);

    // Preserve exact front aspect ratio (uniform scaling only!) so circles/wheels never squish
    let mut width = (92.0_f64).min(card.page_width_mm * 0.72);
    let mut total_h = (width / front_aspect).clamp(18.0, 86.0);
    width = total_h * front_aspect;
    let mut wall_height = total_h * wall_frac;
    let mut roof_height = total_h - wall_height;
    let mut house_len = width * depth_ratio;

    let closed_reach = width * 0.5 + wall_height + (width * 0.5).hypot(roof_height);
    let limit_w = card.page_width_mm - 12.0;
    let limit_y = (card.page_height_mm - 32.0).max(40.0);
    let scale_w = if closed_reach > limit_w {
        limit_w / closed_reach
    } else {
        1.0
    };
    let scale_y = if house_len + width * 0.5 > limit_y {
        limit_y / (house_len + width * 0.5)
    } else {
        1.0
    };
    let uniform_scale = scale_w.min(scale_y);
    width *= uniform_scale;
    total_h *= uniform_scale;
    wall_height = total_h * wall_frac;
    roof_height = total_h - wall_height;
    house_len = (house_len * uniform_scale).max(20.0);

    let y_min = ((card.page_height_mm - house_len) * 0.48).max(20.0);
    let y_max = y_min + house_len;

    let contour_front = extract_alpha_contour(&img_front, 24, opts.contour_epsilon_px);
    let contour_back = extract_alpha_contour(&img_back, 24, opts.contour_epsilon_px);

    doc.set_texture("house_front", encode_b64(&img_front));
    doc.set_texture("house_back", encode_b64(&img_back));
    doc.set_texture("house_left", encode_b64(&img_left));
    doc.set_texture("house_right", encode_b64(&img_right));
    doc.set_texture("house_roof_l", encode_b64(&img_roof_l));
    doc.set_texture("house_roof_r", encode_b64(&img_roof_r));
    doc.set_texture("house_interior", encode_b64(&img_interior));
    if contour_front.len() >= 4 {
        doc.set_contour("house_front", contour_front);
    }
    if contour_back.len() >= 4 {
        doc.set_contour("house_back", contour_back);
    }

    let house_id = doc.add_mechanism(
        format!("{} (3D-Haus)", opts.title),
        Rgb::new(236, 224, 198),
        MechanismKind::GableHouse {
            y_min,
            y_max,
            width,
            wall_height,
            roof_height,
            eaves_overhang: 2.5,
        },
    );
    doc.set_mechanism_texture(house_id, "house");

    apply_base_card_style(&mut doc, model, opts.base_style, width, y_min, y_max);

    AutoPopupResult {
        doc,
        chosen_mode: AutoPopupMode::GableHouse,
        layer_count: 1,
    }
}

pub(crate) fn apply_base_card_style(
    doc: &mut Document,
    model: &TexturedModel,
    style: BaseCardStyle,
    footprint_w_mm: f64,
    y_min_mm: f64,
    y_max_mm: f64,
) {
    match style {
        BaseCardStyle::NeutralPaper => {}
        BaseCardStyle::StorybookMeadow => {
            let img = bake_garden_spread_texture(
                doc.card.spread_width_mm(),
                doc.card.page_height_mm,
                footprint_w_mm,
                y_min_mm,
                y_max_mm,
                640,
                448,
            );
            doc.set_texture("base_spread", encode_b64(&img));
            doc.set_base_texture("base_spread");
        }
        BaseCardStyle::ModelTopDown => {
            // Render orthographic top-down model footprint aligned 1:1 with the pop-up mechanisms
            let canvas_w = 640u32;
            let canvas_h = 448u32;
            let bg = [244u8, 240u8, 230u8];
            let mut rgba = vec![255u8; (canvas_w * canvas_h * 4) as usize];
            for px in rgba.as_chunks_mut::<4>().0 {
                px[0] = bg[0];
                px[1] = bg[1];
                px[2] = bg[2];
                px[3] = 255;
            }

            let spread_w = doc.card.spread_width_mm().max(1.0);
            let card_h = doc.card.page_height_mm.max(1.0);
            let footprint_cols = ((footprint_w_mm / spread_w) * f64::from(canvas_w))
                .round()
                .clamp(16.0, f64::from(canvas_w)) as u32;
            let footprint_rows = (((y_max_mm - y_min_mm).max(8.0) / card_h) * f64::from(canvas_h))
                .round()
                .clamp(16.0, f64::from(canvas_h)) as u32;

            let top_raw = render_ortho_view(
                model,
                OrthoView::TopPosY,
                footprint_cols,
                footprint_rows,
                0.0,
                0,
            );
            let origin_col = (canvas_w.saturating_sub(footprint_cols)) / 2;
            let origin_row = (((card_h - y_max_mm) / card_h) * f64::from(canvas_h))
                .round()
                .clamp(0.0, f64::from(canvas_h.saturating_sub(footprint_rows))) as u32;

            for src_row in 0..footprint_rows {
                let dst_row = origin_row + src_row;
                if dst_row >= canvas_h {
                    continue;
                }
                for src_col in 0..footprint_cols {
                    let dst_col = origin_col + src_col;
                    if dst_col >= canvas_w {
                        continue;
                    }
                    let s_idx = ((src_row * footprint_cols + src_col) * 4) as usize;
                    let a = f64::from(top_raw.rgba[s_idx + 3]) / 255.0 * 0.35;
                    if a <= 0.001 {
                        continue;
                    }
                    let d_idx = ((dst_row * canvas_w + dst_col) * 4) as usize;
                    for c in 0..3 {
                        rgba[d_idx + c] =
                            (f64::from(top_raw.rgba[s_idx + c]) * a + f64::from(bg[c]) * (1.0 - a))
                                .round() as u8;
                    }
                }
            }

            let img = TextureImage {
                width: canvas_w,
                height: canvas_h,
                rgba,
            };
            doc.set_texture("base_spread", encode_b64(&img));
            doc.set_base_texture("base_spread");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup_baker::TexturedTri;
    use popcraft_math::{Vec2, Vec3};

    fn synthetic_cube_model() -> TexturedModel {
        let mut rgba = Vec::with_capacity(4 * 4 * 4);
        for _ in 0..16 {
            rgba.extend_from_slice(&[200, 70, 60, 255]);
        }
        let tex = TextureImage::new(4, 4, rgba).expect("4x4");
        // Simple front/middle/back quads spanning Z in [-1..+1], X in [-1..+1], Y in [0..1.5]
        let make_quad = |z: f64| {
            let v0 = Vec3::new(-1.0, 0.0, z);
            let v1 = Vec3::new(1.0, 0.0, z);
            let v2 = Vec3::new(1.0, 1.5, z);
            let v3 = Vec3::new(-1.0, 1.5, z);
            let uv = [
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(1.0, 1.0),
                Vec2::new(0.0, 1.0),
            ];
            [
                TexturedTri {
                    verts: [v0, v1, v2],
                    uvs: [uv[0], uv[1], uv[2]],
                    tex_idx: 0,
                },
                TexturedTri {
                    verts: [v0, v2, v3],
                    uvs: [uv[0], uv[2], uv[3]],
                    tex_idx: 0,
                },
            ]
        };
        let mut tris = Vec::new();
        for z in [-0.9, 0.0, 0.9] {
            tris.extend(make_quad(z));
        }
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
    fn depth_slices_generates_valid_flat_folding_document() {
        let model = synthetic_cube_model();
        let opts = AutoPopupOptions {
            title: "Test Cube".to_string(),
            mode: AutoPopupMode::DepthSlices { layers: 3 },
            base_style: BaseCardStyle::ModelTopDown,
            ..AutoPopupOptions::default()
        };
        let res = generate_popup_from_model(&model, &opts);
        assert_eq!(res.layer_count, 3);
        assert_eq!(res.doc.mechanisms.len(), 3);
        assert!(res.doc.base_texture_slot.is_some());
        let issues = res.doc.validate();
        assert!(
            issues.is_empty(),
            "auto depth-slice popup should validate cleanly: {issues:?}"
        );
    }

    #[test]
    fn wide_low_model_preserves_aspect_ratio_without_squishing() {
        let mut model = synthetic_cube_model();
        // Stretch into a low, sleek sports-car proportion: X=3.0, Y=0.9, Z=1.2 (aspect ~ 3.33)
        for tri in &mut model.tris {
            for v in &mut tri.verts {
                v.x *= 1.5;
                v.y *= 0.6;
                v.z *= 0.65;
            }
        }
        model.recompute_bounds();

        let opts = AutoPopupOptions {
            title: "Sports Car".to_string(),
            mode: AutoPopupMode::GableHouse,
            ..AutoPopupOptions::default()
        };
        let res = generate_popup_from_model(&model, &opts);
        if let MechanismKind::GableHouse {
            width,
            wall_height,
            roof_height,
            ..
        } = res.doc.mechanisms[0].kind
        {
            let panel_aspect = width / (wall_height + roof_height);
            assert!(
                (panel_aspect - 3.33).abs() < 0.25,
                "sports car aspect ratio should stay ~3.33, got {panel_aspect:.2}"
            );
        } else {
            panic!("expected GableHouse");
        }
    }

    #[test]
    fn long_car_preserves_true_3d_depth_span() {
        let mut model = synthetic_cube_model();
        // Long sports car facing front: X=1.0 (width), Y=0.55 (height), Z=2.2 (length/depth)
        for tri in &mut model.tris {
            for v in &mut tri.verts {
                v.x *= 0.5;
                v.y *= 0.55 / 1.5;
                v.z *= 2.2 / 1.8;
            }
        }
        model.recompute_bounds();

        let opts = AutoPopupOptions {
            title: "Long Sports Car".to_string(),
            mode: AutoPopupMode::DepthSlices { layers: 3 },
            base_style: BaseCardStyle::ModelTopDown,
            ..AutoPopupOptions::default()
        };
        let res = generate_popup_from_model(&model, &opts);
        assert!(res.doc.validate().is_empty(), "must fold flat with no issues");

        let mut ys = Vec::new();
        let mut w_mm = 0.0_f64;
        for m in &res.doc.mechanisms {
            if let MechanismKind::FloatingPlane { y_origin, width, .. } = m.kind {
                ys.push(y_origin);
                w_mm = width;
            }
        }
        assert!(ys.len() >= 2);
        let y_span = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            - ys.iter().copied().fold(f64::INFINITY, f64::min);
        let actual_depth_ratio = y_span / w_mm;
        assert!(
            (actual_depth_ratio - 2.2).abs() < 0.15,
            "depth/width ratio should stay ~2.2, got {actual_depth_ratio:.2} (y_span={y_span:.1}, w={w_mm:.1})"
        );
    }

    #[test]
    fn cross_slices_generates_valid_interlocking_model() {
        let mut model = synthetic_cube_model();
        // Add left & right side quads so the synthetic cube is visible from LeftNegX/RightPosX too
        for x in [-1.0, 1.0] {
            let v0 = Vec3::new(x, 0.0, -0.9);
            let v1 = Vec3::new(x, 0.0, 0.9);
            let v2 = Vec3::new(x, 1.5, 0.9);
            let v3 = Vec3::new(x, 1.5, -0.9);
            let uv = [
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(1.0, 1.0),
                Vec2::new(0.0, 1.0),
            ];
            model.tris.push(TexturedTri {
                verts: [v0, v1, v2],
                uvs: [uv[0], uv[1], uv[2]],
                tex_idx: 0,
            });
            model.tris.push(TexturedTri {
                verts: [v0, v2, v3],
                uvs: [uv[0], uv[2], uv[3]],
                tex_idx: 0,
            });
        }
        model.recompute_bounds();
        let opts = AutoPopupOptions {
            title: "Cross Model".to_string(),
            mode: AutoPopupMode::CrossSlices { layers: 3 },
            base_style: BaseCardStyle::ModelTopDown,
            ..AutoPopupOptions::default()
        };
        let res = generate_popup_from_model(&model, &opts);
        assert_eq!(res.chosen_mode, AutoPopupMode::CrossSlices { layers: 3 });
        assert_eq!(res.layer_count, 3);
        let slices = res
            .doc
            .mechanisms
            .iter()
            .filter(|m| matches!(m.kind, MechanismKind::FloatingPlane { .. }))
            .count();
        let sides = res
            .doc
            .mechanisms
            .iter()
            .filter(|m| matches!(m.kind, MechanismKind::SideWall { .. }))
            .count();
        assert_eq!(slices, 3);
        assert_eq!(sides, 2);
        assert!(res.doc.contour_for("side_left").is_some());
        assert!(res.doc.contour_for("side_right").is_some());
        let issues = res.doc.validate();
        assert!(
            issues.is_empty(),
            "cross model should fold flat cleanly with no issues: {issues:?}"
        );
    }

    #[test]
    fn cross_slices_long_car_side_walls_match_front_height() {
        use crate::image_codec::{base64_decode, decode_image_bytes};

        let mut model = synthetic_cube_model();
        // Long sleek sports car: X=1.2 (width), Y=0.55 (height), Z=3.6 (length -> side aspect ~6.5)
        model.tris.clear();
        let make_box_face = |verts: [Vec3; 4]| {
            let uv = [
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(1.0, 1.0),
                Vec2::new(0.0, 1.0),
            ];
            [
                TexturedTri {
                    verts: [verts[0], verts[1], verts[2]],
                    uvs: [uv[0], uv[1], uv[2]],
                    tex_idx: 0,
                },
                TexturedTri {
                    verts: [verts[0], verts[2], verts[3]],
                    uvs: [uv[0], uv[2], uv[3]],
                    tex_idx: 0,
                },
            ]
        };
        let (hx, hy, hz) = (0.6, 0.55, 1.8);
        model.tris.extend(make_box_face([
            Vec3::new(-hx, 0.0, hz),
            Vec3::new(hx, 0.0, hz),
            Vec3::new(hx, hy, hz),
            Vec3::new(-hx, hy, hz),
        ]));
        model.tris.extend(make_box_face([
            Vec3::new(-hx, 0.0, -hz),
            Vec3::new(hx, 0.0, -hz),
            Vec3::new(hx, hy, -hz),
            Vec3::new(-hx, hy, -hz),
        ]));
        model.tris.extend(make_box_face([
            Vec3::new(-hx, 0.0, -hz),
            Vec3::new(-hx, 0.0, hz),
            Vec3::new(-hx, hy, hz),
            Vec3::new(-hx, hy, -hz),
        ]));
        model.tris.extend(make_box_face([
            Vec3::new(hx, 0.0, -hz),
            Vec3::new(hx, 0.0, hz),
            Vec3::new(hx, hy, hz),
            Vec3::new(hx, hy, -hz),
        ]));
        model.recompute_bounds();

        let opts = AutoPopupOptions {
            title: "Long Car Cross".to_string(),
            mode: AutoPopupMode::CrossSlices { layers: 3 },
            ..AutoPopupOptions::default()
        };
        let res = generate_popup_from_model(&model, &opts);
        assert!(res.doc.validate().is_empty(), "must validate cleanly");

        let vertical_fill = |slot: &str| -> f64 {
            let tex = res
                .doc
                .textures
                .iter()
                .find(|t| t.slot == slot)
                .expect("texture slot present");
            let img = decode_image_bytes(&base64_decode(&tex.png_base64).expect("b64"))
                .expect("png");
            let mut min_y = img.height;
            let mut max_y = 0u32;
            for py in 0..img.height {
                for px in 0..img.width {
                    if img.get_pixel(px, py)[3] > 24 {
                        min_y = min_y.min(py);
                        max_y = max_y.max(py);
                    }
                }
            }
            f64::from(max_y.saturating_sub(min_y) + 1) / f64::from(img.height)
        };

        let front_fill = vertical_fill("slice_1");
        let left_fill = vertical_fill("side_left");
        let right_fill = vertical_fill("side_right");
        assert!(
            left_fill > 0.80 && (front_fill - left_fill).abs() < 0.12,
            "side_left vertical fill ({left_fill:.3}) must match front slice ({front_fill:.3})"
        );
        assert!(
            right_fill > 0.80 && (front_fill - right_fill).abs() < 0.12,
            "side_right vertical fill ({right_fill:.3}) must match front slice ({front_fill:.3})"
        );
    }
}
