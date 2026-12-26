pub mod silhouette;

pub use silhouette::SilhouetteKind;

use popcraft_math::{
    Vec2, Vec3, base_page_point, solve_asymmetric_vfold, solve_parallel_box_fold,
    solve_symmetric_parallel_fold, solve_symmetric_vfold, triangles_intersect,
};

/// Unique identifier for a mechanism inside a card spread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MechanismId(pub u32);

/// RGB color in 0..=255 for previews and identification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn to_pdf_rgb(self) -> (f64, f64, f64) {
        (
            f64::from(self.r) / 255.0,
            f64::from(self.g) / 255.0,
            f64::from(self.b) / 255.0,
        )
    }
}

/// Physical dimensions of a single 180° bi-fold card spread.
#[derive(Debug, Clone, PartialEq)]
pub struct CardSpec {
    /// Width of ONE page (half of the unfolded spread), in mm.
    pub page_width_mm: f64,
    /// Height of the card, in mm.
    pub page_height_mm: f64,
    /// Cardstock thickness for caliper compensation, in mm.
    pub paper_thickness_mm: f64,
    /// Default width of glue flaps, in mm.
    pub glue_tab_width_mm: f64,
}

impl Default for CardSpec {
    fn default() -> Self {
        Self {
            // A4-landscape printable card (270 x 190 mm spread, >= 10 mm margin on all sides at 100%)
            page_width_mm: 135.0,
            page_height_mm: 190.0,
            paper_thickness_mm: 0.25,
            glue_tab_width_mm: 8.0,
        }
    }
}

impl CardSpec {
    pub fn spread_width_mm(&self) -> f64 {
        self.page_width_mm * 2.0
    }
}

/// Parametrized 180° pop-up mechanism types.
#[derive(Debug, Clone, PartialEq)]
pub enum MechanismKind {
    /// Rigid 5-fold parallel box / riser / stage straddling the center gutter.
    /// Stands straight up at 180° flat open and folds completely flat at 0°.
    ParallelBox {
        /// Bottom Y position along the spine (0 = bottom edge of card), in mm.
        y_min: f64,
        /// Top Y position along the spine, in mm.
        y_max: f64,
        /// Distance of the left/right glue lines from the spine, in mm.
        depth: f64,
        /// Vertical height rising above the base card at 180° open, in mm.
        height: f64,
    },
    /// Symmetric 3-fold parallel tent / gable straddling the gutter.
    /// If `panel_len > base_offset`, it remains raised even at 180° flat open.
    ParallelTent {
        y_min: f64,
        y_max: f64,
        base_offset: f64,
        panel_len: f64,
    },
    /// Symmetric V-fold (beak / angled wall / wing) glued to both pages at the spine.
    VFold {
        /// Pivot Y coordinate on the central spine, in mm.
        y_origin: f64,
        /// Angle between each glue line on the base page and the spine (+Y), in degrees.
        alpha_deg: f64,
        /// Angle between each glue line and the central mountain fold (in flat strip), in degrees.
        /// Must satisfy `beta_deg > alpha_deg` to pop outward at 180°.
        beta_deg: f64,
        /// Length of the glue hinge / central fold, in mm.
        length: f64,
    },
    /// Asymmetric V-fold with independent left/right glue angles (`alpha_l`, `alpha_r`)
    /// and independent strip angles (`beta_l`, `beta_r`).
    AsymmetricVFold {
        y_origin: f64,
        alpha_l_deg: f64,
        alpha_r_deg: f64,
        beta_l_deg: f64,
        beta_r_deg: f64,
        length: f64,
    },
    /// Decorative floating billboard / stage layer lifted above the base card on parallel
    /// risers, with a shaped cutout silhouette (`Rect`, `Gable`, `Arch`, `Pine`, `Crown`).
    FloatingPlane {
        y_origin: f64,
        width: f64,
        height: f64,
        depth: f64,
        silhouette: SilhouetteKind,
    },
    /// Flat die-cut tunnel / theater frame with an open rectangular or arched viewing window.
    /// Straddles the center gutter, stands upright at 180° open, and folds completely flat at 0°.
    TunnelFrame {
        y_origin: f64,
        width: f64,
        height: f64,
        /// Left/right border thickness around the viewing window, in mm.
        window_inset_x: f64,
        /// Bottom sill height below the viewing window, in mm.
        window_bottom: f64,
        /// Top lintel thickness above the viewing window, in mm.
        window_top: f64,
        /// When `true`, the top of the viewing window forms a semicircular/elliptical arch.
        arched: bool,
    },
    /// Upright side wall glued along `x = ±x_offset` on either the left or right base page,
    /// spanning `y_min..=y_max` and rising `height` along `+Z` (folds 100% flat at 0°).
    SideWall {
        is_right: bool,
        x_offset: f64,
        y_min: f64,
        y_max: f64,
        height: f64,
    },
    /// Complete 1-DOF flat-folding 3D house with 4 walls (front/back gable facades +
    /// left/right eaves walls) and 2 sloped roof planes with eaves overhang meeting at a ridge.
    /// Stands as a crisp 3D house at 180° and folds 100% flat at 0°.
    GableHouse {
        y_min: f64,
        y_max: f64,
        width: f64,
        wall_height: f64,
        roof_height: f64,
        eaves_overhang: f64,
    },
}

/// A single placed pop-up mechanism.
#[derive(Debug, Clone, PartialEq)]
pub struct Mechanism {
    pub id: MechanismId,
    pub name: String,
    pub color: Rgb,
    /// Optional parent `ParallelBox` onto whose top deck this mechanism is glued.
    pub parent: Option<MechanismId>,
    /// Optional embedded texture slot (e.g. `"front"`, or prefix `"house"` for `GableHouse`).
    pub texture_slot: Option<String>,
    pub kind: MechanismKind,
}

/// Self-contained embedded PNG texture stored as Base64 inside `.popcraft` files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedTexture {
    pub slot: String,
    pub png_base64: String,
}

/// Fold line classification following FoldCraft conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Cut,
    Mountain,
    Valley,
    GlueArea,
}

/// A 2D line segment on a pattern sheet (mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment2D {
    pub a: Vec2,
    pub b: Vec2,
    pub kind: LineKind,
}

/// A flat 2D pattern piece to be cut out and glued onto the base card.
#[derive(Debug, Clone, PartialEq)]
pub struct CutPiece2D {
    pub id: MechanismId,
    pub label: String,
    pub color: Rgb,
    /// Outer polygon (in local piece coordinates starting at `(0, 0)`).
    pub width: f64,
    pub height: f64,
    pub segments: Vec<Segment2D>,
    /// Text labels for glue tabs (`(position, text)`).
    pub annotations: Vec<(Vec2, String)>,
    /// Glue-target footprints of child mechanisms mounted onto this cut piece's top deck.
    pub embedded_targets: Vec<GlueTarget2D>,
    /// Optional embedded texture slot and `(x, y, w, h)` mm placement inside this cut piece.
    pub texture_slot: Option<String>,
    pub texture_rect: Option<(f64, f64, f64, f64)>,
    /// Additional textured regions for multi-panel pieces like `GableHouse`.
    pub extra_textures: Vec<TexturePlacement2D>,
    /// Optional color-tinted glue-tab quads `(quad_mm, fill_rgb)` drawn underneath fold/cut lines.
    pub glue_tab_fills: Vec<([Vec2; 4], Rgb)>,
}

/// A 2D texture placement on a cut piece, with optional 90° clockwise quarter-turn rotation.
#[derive(Debug, Clone, PartialEq)]
pub struct TexturePlacement2D {
    pub slot: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Clockwise quarter-turns: `0` = 0°, `1` = 90° CW, `2` = 180°, `3` = 270° CW.
    pub rot_quarters: u8,
}

/// A glue-target strip printed/marked directly on the base card spread or a parent deck.
/// Spread coordinates: X in `[-page_width, +page_width]` (0 = spine), Y in `[0, page_height]`.
#[derive(Debug, Clone, PartialEq)]
pub struct GlueTarget2D {
    pub id: MechanismId,
    pub label: String,
    pub color: Rgb,
    pub quad: [Vec2; 4],
}

/// A 3D polygon panel for viewport rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel3D {
    pub vertices: Vec<Vec3>,
    pub color: Rgb,
    pub label: String,
    pub is_base_page: bool,
    pub mechanism_id: Option<MechanismId>,
    /// Optional embedded texture slot and matching per-vertex UVs (`0..=1`, top-down).
    pub texture_slot: Option<String>,
    pub uvs: Vec<Vec2>,
}

impl Mechanism {
    /// Evaluates the 3D panels of this mechanism at card opening angle `open_angle_rad`.
    pub fn evaluate_3d(&self, open_angle_rad: f64) -> Vec<Panel3D> {
        let mut panels = Vec::with_capacity(4);
        match self.kind {
            MechanismKind::ParallelBox {
                y_min,
                y_max,
                depth,
                height,
            } => {
                let s0 = solve_parallel_box_fold(depth, height, y_min, open_angle_rad);
                let s1 = solve_parallel_box_fold(depth, height, y_max, open_angle_rad);
                let wall_col = self.color;
                let deck_col = Rgb::new(
                    wall_col.r.saturating_add(24),
                    wall_col.g.saturating_add(24),
                    wall_col.b.saturating_add(24),
                );
                let left_slot = self.texture_slot.as_ref().map(|p| format!("{p}_left"));
                let right_slot = self.texture_slot.as_ref().map(|p| format!("{p}_right"));
                let top_slot = self.texture_slot.as_ref().map(|p| format!("{p}_top"));
                // Left riser wall
                panels.push(Panel3D {
                    vertices: vec![s0.left_base, s0.left_top, s1.left_top, s1.left_base],
                    color: wall_col,
                    label: format!("{} L-Wand", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    uvs: if left_slot.is_some() {
                        vec![
                            Vec2::new(1.0, 1.0),
                            Vec2::new(1.0, 0.0),
                            Vec2::new(0.0, 0.0),
                            Vec2::new(0.0, 1.0),
                        ]
                    } else {
                        Vec::new()
                    },
                    texture_slot: left_slot,
                });
                // Left top deck
                panels.push(Panel3D {
                    vertices: vec![s0.left_top, s0.center_top, s1.center_top, s1.left_top],
                    color: deck_col,
                    label: format!("{} L-Deck", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    uvs: if top_slot.is_some() {
                        vec![
                            Vec2::new(0.0, 1.0),
                            Vec2::new(0.5, 1.0),
                            Vec2::new(0.5, 0.0),
                            Vec2::new(0.0, 0.0),
                        ]
                    } else {
                        Vec::new()
                    },
                    texture_slot: top_slot.clone(),
                });
                // Right top deck
                panels.push(Panel3D {
                    vertices: vec![s0.center_top, s0.right_top, s1.right_top, s1.center_top],
                    color: deck_col,
                    label: format!("{} R-Deck", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    uvs: if top_slot.is_some() {
                        vec![
                            Vec2::new(0.5, 1.0),
                            Vec2::new(1.0, 1.0),
                            Vec2::new(1.0, 0.0),
                            Vec2::new(0.5, 0.0),
                        ]
                    } else {
                        Vec::new()
                    },
                    texture_slot: top_slot,
                });
                // Right riser wall
                panels.push(Panel3D {
                    vertices: vec![s0.right_top, s0.right_base, s1.right_base, s1.right_top],
                    color: wall_col,
                    label: format!("{} R-Wand", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    uvs: if right_slot.is_some() {
                        vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(0.0, 1.0),
                            Vec2::new(1.0, 1.0),
                            Vec2::new(1.0, 0.0),
                        ]
                    } else {
                        Vec::new()
                    },
                    texture_slot: right_slot,
                });
            }
            MechanismKind::ParallelTent {
                y_min,
                y_max,
                base_offset,
                panel_len,
            } => {
                let s0 = solve_symmetric_parallel_fold(base_offset, panel_len, y_min, open_angle_rad);
                let s1 = solve_symmetric_parallel_fold(base_offset, panel_len, y_max, open_angle_rad);
                let shade = Rgb::new(
                    self.color.r.saturating_sub(18),
                    self.color.g.saturating_sub(18),
                    self.color.b.saturating_sub(18),
                );
                let left_slot = self.texture_slot.as_ref().map(|p| format!("{p}_left"));
                let right_slot = self.texture_slot.as_ref().map(|p| format!("{p}_right"));
                panels.push(Panel3D {
                    vertices: vec![s0.left_base, s0.apex, s1.apex, s1.left_base],
                    color: self.color,
                    label: format!("{} L", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    uvs: if left_slot.is_some() {
                        vec![
                            Vec2::new(1.0, 1.0),
                            Vec2::new(1.0, 0.0),
                            Vec2::new(0.0, 0.0),
                            Vec2::new(0.0, 1.0),
                        ]
                    } else {
                        Vec::new()
                    },
                    texture_slot: left_slot,
                });
                panels.push(Panel3D {
                    vertices: vec![s0.apex, s0.right_base, s1.right_base, s1.apex],
                    color: shade,
                    label: format!("{} R", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    uvs: if right_slot.is_some() {
                        vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(0.0, 1.0),
                            Vec2::new(1.0, 1.0),
                            Vec2::new(1.0, 0.0),
                        ]
                    } else {
                        Vec::new()
                    },
                    texture_slot: right_slot,
                });
            }
            MechanismKind::VFold {
                y_origin,
                alpha_deg,
                beta_deg,
                length,
            } => {
                let s = solve_symmetric_vfold(
                    y_origin,
                    alpha_deg.to_radians(),
                    beta_deg.to_radians(),
                    length,
                    open_angle_rad,
                );
                let shade = Rgb::new(
                    self.color.r.saturating_sub(20),
                    self.color.g.saturating_sub(20),
                    self.color.b.saturating_sub(20),
                );
                let has_tex = self.texture_slot.is_some();
                panels.push(Panel3D {
                    vertices: vec![s.origin, s.left_glue_end, s.center_fold_end],
                    color: self.color,
                    label: format!("{} L", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: self.texture_slot.clone(),
                    uvs: if has_tex {
                        vec![
                            Vec2::new(0.5, 1.0),
                            Vec2::new(0.0, 0.0),
                            Vec2::new(0.5, 0.0),
                        ]
                    } else {
                        Vec::new()
                    },
                });
                panels.push(Panel3D {
                    vertices: vec![s.origin, s.center_fold_end, s.right_glue_end],
                    color: shade,
                    label: format!("{} R", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: self.texture_slot.clone(),
                    uvs: if has_tex {
                        vec![
                            Vec2::new(0.5, 1.0),
                            Vec2::new(0.5, 0.0),
                            Vec2::new(1.0, 0.0),
                        ]
                    } else {
                        Vec::new()
                    },
                });
            }
            MechanismKind::AsymmetricVFold {
                y_origin,
                alpha_l_deg,
                alpha_r_deg,
                beta_l_deg,
                beta_r_deg,
                length,
            } => {
                let s = solve_asymmetric_vfold(
                    y_origin,
                    alpha_l_deg.to_radians(),
                    alpha_r_deg.to_radians(),
                    beta_l_deg.to_radians(),
                    beta_r_deg.to_radians(),
                    length,
                    open_angle_rad,
                );
                let shade = Rgb::new(
                    self.color.r.saturating_sub(22),
                    self.color.g.saturating_sub(22),
                    self.color.b.saturating_sub(22),
                );
                panels.push(Panel3D {
                    vertices: vec![s.origin, s.left_glue_end, s.center_fold_end],
                    color: self.color,
                    label: format!("{} L", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: None,
                    uvs: Vec::new(),
                });
                panels.push(Panel3D {
                    vertices: vec![s.origin, s.center_fold_end, s.right_glue_end],
                    color: shade,
                    label: format!("{} R", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: None,
                    uvs: Vec::new(),
                });
            }
            MechanismKind::FloatingPlane {
                y_origin,
                width,
                height,
                silhouette,
                ..
            } => {
                let half_w = width * 0.5;
                // Rigid 1-DOF accordion fold:
                // - Left & right outer edges track the base pages at ±half_w (matching SideWalls)
                // - Center vertical crease moves along +Y by half_w * cos(theta/2) at z = l_bot.z
                //   so both halves stay exact rigid rectangles of width half_w and height `height`,
                //   folding cleanly face-to-face at 0° and standing flat upright at 180°.
                let l_bot = base_page_point(false, half_w, y_origin, open_angle_rad);
                let r_bot = base_page_point(true, half_w, y_origin, open_angle_rad);
                let half_angle = 0.5 * open_angle_rad.clamp(0.0, std::f64::consts::PI);
                let c_bot = Vec3::new(0.0, y_origin + half_w * half_angle.cos(), l_bot.z);

                // Properly clip silhouette polygon at center fold u = 0.5 and triangulate
                // each half so concave shapes (Pine, Crown, Arch, Gable) render without artifacts.
                let poly = silhouette.polygon_uv();
                let to_world = |u: f64, v: f64| -> Vec3 {
                    let base = if u <= 0.5 {
                        l_bot.lerp(c_bot, u * 2.0)
                    } else {
                        c_bot.lerp(r_bot, (u - 0.5) * 2.0)
                    };
                    base + Vec3::new(0.0, 0.0, v * height)
                };
                let left_uv = clip_poly_u(&poly, 0.5, true);
                let right_uv = clip_poly_u(&poly, 0.5, false);
                let right_col = Rgb::new(
                    self.color.r.saturating_sub(14),
                    self.color.g.saturating_sub(14),
                    self.color.b.saturating_sub(14),
                );
                for tri in triangulate_uv(&left_uv) {
                    panels.push(Panel3D {
                        vertices: vec![
                            to_world(tri[0].0, tri[0].1),
                            to_world(tri[1].0, tri[1].1),
                            to_world(tri[2].0, tri[2].1),
                        ],
                        color: self.color,
                        label: format!("{} L", self.name),
                        is_base_page: false,
                        mechanism_id: Some(self.id),
                        texture_slot: self.texture_slot.clone(),
                        uvs: vec![
                            Vec2::new(tri[0].0, 1.0 - tri[0].1),
                            Vec2::new(tri[1].0, 1.0 - tri[1].1),
                            Vec2::new(tri[2].0, 1.0 - tri[2].1),
                        ],
                    });
                }
                for tri in triangulate_uv(&right_uv) {
                    panels.push(Panel3D {
                        vertices: vec![
                            to_world(tri[0].0, tri[0].1),
                            to_world(tri[1].0, tri[1].1),
                            to_world(tri[2].0, tri[2].1),
                        ],
                        color: right_col,
                        label: format!("{} R", self.name),
                        is_base_page: false,
                        mechanism_id: Some(self.id),
                        texture_slot: self.texture_slot.clone(),
                        uvs: vec![
                            Vec2::new(tri[0].0, 1.0 - tri[0].1),
                            Vec2::new(tri[1].0, 1.0 - tri[1].1),
                            Vec2::new(tri[2].0, 1.0 - tri[2].1),
                        ],
                    });
                }
            }
            MechanismKind::TunnelFrame {
                y_origin,
                width,
                height,
                window_inset_x,
                window_bottom,
                window_top,
                arched,
            } => {
                let (inset_x, win_bot, win_top_z, arch_ry) =
                    tunnel_frame_metrics(width, height, window_inset_x, window_bottom, window_top, arched);
                let half_w = width * 0.5;
                let l_bot = base_page_point(false, half_w, y_origin, open_angle_rad);
                let r_bot = base_page_point(true, half_w, y_origin, open_angle_rad);
                let half_angle = 0.5 * open_angle_rad.clamp(0.0, std::f64::consts::PI);
                let c_bot = Vec3::new(0.0, y_origin + half_w * half_angle.cos(), l_bot.z);
                let right_col = Rgb::new(
                    self.color.r.saturating_sub(14),
                    self.color.g.saturating_sub(14),
                    self.color.b.saturating_sub(14),
                );
                let to_world = |u: f64, v: f64| -> Vec3 {
                    let base = if u <= 0.5 {
                        l_bot.lerp(c_bot, u * 2.0)
                    } else {
                        c_bot.lerp(r_bot, (u - 0.5) * 2.0)
                    };
                    base + Vec3::new(0.0, 0.0, v * height)
                };
                let mut push_quad = |u0: f64, v0: f64, u1: f64, v1: f64, u2: f64, v2: f64, u3: f64, v3: f64, col: Rgb, suffix: &str| {
                    panels.push(Panel3D {
                        vertices: vec![to_world(u0, v0), to_world(u1, v1), to_world(u2, v2), to_world(u3, v3)],
                        color: col,
                        label: format!("{} {suffix}", self.name),
                        is_base_page: false,
                        mechanism_id: Some(self.id),
                        texture_slot: self.texture_slot.clone(),
                        uvs: vec![
                            Vec2::new(u0, 1.0 - v0),
                            Vec2::new(u1, 1.0 - v1),
                            Vec2::new(u2, 1.0 - v2),
                            Vec2::new(u3, 1.0 - v3),
                        ],
                    });
                };

                let u_l = inset_x / width;
                let u_r = 1.0 - u_l;
                let v_bot = win_bot / height;
                let arch_half_w = (half_w - inset_x).max(1e-5);
                let z_spring = win_top_z - arch_ry;
                let arch_v = |u: f64| -> f64 {
                    if !arched || arch_ry <= 1e-4 {
                        return win_top_z / height;
                    }
                    let dx = (u - 0.5) * width;
                    let t = (dx / arch_half_w).clamp(-1.0, 1.0);
                    let z = z_spring + arch_ry * (1.0 - t * t).max(0.0).sqrt();
                    (z / height).clamp(0.0, 1.0)
                };

                // Left & right full-height pillars
                push_quad(0.0, 0.0, u_l, 0.0, u_l, 1.0, 0.0, 1.0, self.color, "L");
                push_quad(u_r, 0.0, 1.0, 0.0, 1.0, 1.0, u_r, 1.0, right_col, "R");
                // Bottom sill (split at center fold u = 0.5)
                if win_bot > 0.5 {
                    push_quad(u_l, 0.0, 0.5, 0.0, 0.5, v_bot, u_l, v_bot, self.color, "BL");
                    push_quad(0.5, 0.0, u_r, 0.0, u_r, v_bot, 0.5, v_bot, right_col, "BR");
                }
                // Top lintel / arch spandrel strips (split cleanly at center fold u = 0.5)
                let segs = if arched { 8usize } else { 1usize };
                for i in 0..segs {
                    let t0 = (i as f64) / (segs as f64);
                    let t1 = ((i + 1) as f64) / (segs as f64);
                    let ua = u_l + t0 * (0.5 - u_l);
                    let ub = u_l + t1 * (0.5 - u_l);
                    push_quad(ua, arch_v(ua), ub, arch_v(ub), ub, 1.0, ua, 1.0, self.color, "TL");
                    let uc = 0.5 + t0 * (u_r - 0.5);
                    let ud = 0.5 + t1 * (u_r - 0.5);
                    push_quad(uc, arch_v(uc), ud, arch_v(ud), ud, 1.0, uc, 1.0, right_col, "TR");
                }
            }
            MechanismKind::SideWall {
                is_right,
                x_offset,
                y_min,
                y_max,
                height,
            } => {
                let p_front_bot = base_page_point(is_right, x_offset, y_min, open_angle_rad);
                let p_back_bot = base_page_point(is_right, x_offset, y_max, open_angle_rad);
                let rise = Vec3::new(0.0, 0.0, height);
                let p_front_top = p_front_bot + rise;
                let p_back_top = p_back_bot + rise;

                // Orient horizontal UV so exterior side view matches OrthoView LeftNegX / RightPosX
                let (u_front, u_back) = if is_right { (0.0, 1.0) } else { (1.0, 0.0) };
                panels.push(Panel3D {
                    vertices: vec![p_front_bot, p_back_bot, p_back_top, p_front_top],
                    color: self.color,
                    label: self.name.clone(),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: self.texture_slot.clone(),
                    uvs: vec![
                        Vec2::new(u_front, 1.0),
                        Vec2::new(u_back, 1.0),
                        Vec2::new(u_back, 0.0),
                        Vec2::new(u_front, 0.0),
                    ],
                });
            }
            MechanismKind::GableHouse {
                y_min,
                y_max,
                width,
                wall_height,
                roof_height,
                eaves_overhang,
            } => {
                let half_w = width * 0.5;
                let half_angle = 0.5 * open_angle_rad.clamp(0.0, std::f64::consts::PI);
                let sin_h = half_angle.sin();
                let cos_h = half_angle.cos();

                // Side wall base & eaves corners (exact rigid rectangles along +Z)
                let west_front_base = base_page_point(false, half_w, y_min, open_angle_rad);
                let west_back_base = base_page_point(false, half_w, y_max, open_angle_rad);
                let east_front_base = base_page_point(true, half_w, y_min, open_angle_rad);
                let east_back_base = base_page_point(true, half_w, y_max, open_angle_rad);

                let rise_w = Vec3::new(0.0, 0.0, wall_height);
                let west_front_eave = west_front_base + rise_w;
                let west_back_eave = west_back_base + rise_w;
                let east_front_eave = east_front_base + rise_w;
                let east_back_eave = east_back_base + rise_w;

                // Exact Pythagorean ridge height preserving rigid roof slope length L_roof
                let l_roof = half_w.hypot(roof_height);
                let span_x = half_w * sin_h;
                let ridge_dz = (l_roof * l_roof - span_x * span_x).max(0.0).sqrt();
                let ridge_front = Vec3::new(0.0, y_min, west_front_eave.z + ridge_dz);
                let ridge_back = Vec3::new(0.0, y_max, west_back_eave.z + ridge_dz);

                // Rigid accordion center fold for front & back gable facades
                let total_h = (wall_height + roof_height).max(1.0);
                let eave_v = 1.0 - (wall_height / total_h);
                let gable_front_base = Vec3::new(0.0, y_min + half_w * cos_h, west_front_base.z);
                let gable_front_peak = gable_front_base + Vec3::new(0.0, 0.0, total_h);
                let gable_back_base = Vec3::new(0.0, y_max + half_w * cos_h, west_back_base.z);
                let gable_back_peak = gable_back_base + Vec3::new(0.0, 0.0, total_h);

                let slot_for = |suffix: &str| -> Option<String> {
                    self.texture_slot.as_ref().map(|p| format!("{p}_{suffix}"))
                };

                let wall_col = self.color;
                let side_col = Rgb::new(
                    wall_col.r.saturating_sub(14),
                    wall_col.g.saturating_sub(14),
                    wall_col.b.saturating_sub(14),
                );
                let roof_west_col = Rgb::new(196, 46, 40);
                let roof_east_col = Rgb::new(174, 38, 34);

                // 1. Left & Right side walls (lower eaves walls; match OrthoView LeftNegX/RightPosX u)
                panels.push(Panel3D {
                    vertices: vec![
                        west_front_base,
                        west_back_base,
                        west_back_eave,
                        west_front_eave,
                    ],
                    color: side_col,
                    label: format!("{} Wand L", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: slot_for("left"),
                    uvs: vec![
                        Vec2::new(1.0, 1.0),
                        Vec2::new(0.0, 1.0),
                        Vec2::new(0.0, 0.0),
                        Vec2::new(1.0, 0.0),
                    ],
                });
                panels.push(Panel3D {
                    vertices: vec![
                        east_front_base,
                        east_back_base,
                        east_back_eave,
                        east_front_eave,
                    ],
                    color: side_col,
                    label: format!("{} Wand R", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: slot_for("right"),
                    uvs: vec![
                        Vec2::new(0.0, 1.0),
                        Vec2::new(1.0, 1.0),
                        Vec2::new(1.0, 0.0),
                        Vec2::new(0.0, 0.0),
                    ],
                });

                // 2. Front Gable Facade (left & right halves meeting at center crease)
                let front_slot = slot_for("front");
                panels.push(Panel3D {
                    vertices: vec![
                        west_front_base,
                        gable_front_base,
                        gable_front_peak,
                        west_front_eave,
                    ],
                    color: wall_col,
                    label: format!("{} Front L", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: front_slot.clone(),
                    uvs: vec![
                        Vec2::new(0.0, 1.0),
                        Vec2::new(0.5, 1.0),
                        Vec2::new(0.5, 0.0),
                        Vec2::new(0.0, eave_v),
                    ],
                });
                panels.push(Panel3D {
                    vertices: vec![
                        gable_front_base,
                        east_front_base,
                        east_front_eave,
                        gable_front_peak,
                    ],
                    color: side_col,
                    label: format!("{} Front R", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: front_slot,
                    uvs: vec![
                        Vec2::new(0.5, 1.0),
                        Vec2::new(1.0, 1.0),
                        Vec2::new(1.0, eave_v),
                        Vec2::new(0.5, 0.0),
                    ],
                });

                // 3. Back Gable Facade (left & right halves meeting at center crease)
                let back_slot = slot_for("back");
                panels.push(Panel3D {
                    vertices: vec![
                        west_back_base,
                        gable_back_base,
                        gable_back_peak,
                        west_back_eave,
                    ],
                    color: wall_col,
                    label: format!("{} Rück L", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: back_slot.clone(),
                    uvs: vec![
                        Vec2::new(1.0, 1.0),
                        Vec2::new(0.5, 1.0),
                        Vec2::new(0.5, 0.0),
                        Vec2::new(1.0, eave_v),
                    ],
                });
                panels.push(Panel3D {
                    vertices: vec![
                        gable_back_base,
                        east_back_base,
                        east_back_eave,
                        gable_back_peak,
                    ],
                    color: side_col,
                    label: format!("{} Rück R", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: back_slot,
                    uvs: vec![
                        Vec2::new(0.5, 1.0),
                        Vec2::new(0.0, 1.0),
                        Vec2::new(0.0, eave_v),
                        Vec2::new(0.5, 0.0),
                    ],
                });

                // 4. Left & Right Sloped Roof Planes with eaves overhang
                let ov = eaves_overhang.max(0.0);
                let y_ov = Vec3::new(0.0, ov, 0.0);
                let slope_west = (west_front_eave - ridge_front).normalized();
                let slope_east = (east_front_eave - ridge_front).normalized();

                panels.push(Panel3D {
                    vertices: vec![
                        west_front_eave + slope_west * ov - y_ov,
                        west_back_eave + slope_west * ov + y_ov,
                        ridge_back + y_ov,
                        ridge_front - y_ov,
                    ],
                    color: roof_west_col,
                    label: format!("{} Dach L", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: slot_for("roof_l"),
                    uvs: vec![
                        Vec2::new(1.0, 1.0),
                        Vec2::new(0.0, 1.0),
                        Vec2::new(0.0, 0.0),
                        Vec2::new(1.0, 0.0),
                    ],
                });
                panels.push(Panel3D {
                    vertices: vec![
                        east_front_eave + slope_east * ov - y_ov,
                        east_back_eave + slope_east * ov + y_ov,
                        ridge_back + y_ov,
                        ridge_front - y_ov,
                    ],
                    color: roof_east_col,
                    label: format!("{} Dach R", self.name),
                    is_base_page: false,
                    mechanism_id: Some(self.id),
                    texture_slot: slot_for("roof_r"),
                    uvs: vec![
                        Vec2::new(0.0, 1.0),
                        Vec2::new(1.0, 1.0),
                        Vec2::new(1.0, 0.0),
                        Vec2::new(0.0, 0.0),
                    ],
                });

                // 5. Optional Cozy Interior Backdrop Wall at y_mid (rigid 1-DOF accordion fold)
                if let Some(interior_slot) = slot_for("interior") {
                    let y_mid = f64::midpoint(y_min, y_max);
                    let mid_west_base = base_page_point(false, half_w, y_mid, open_angle_rad);
                    let mid_east_base = base_page_point(true, half_w, y_mid, open_angle_rad);
                    let mid_center_base = Vec3::new(0.0, y_mid + half_w * cos_h, mid_west_base.z);
                    let mid_west_top = mid_west_base + rise_w;
                    let mid_east_top = mid_east_base + rise_w;
                    let mid_center_top = mid_center_base + rise_w;
                    let interior_col = Rgb::new(238, 212, 168);

                    panels.push(Panel3D {
                        vertices: vec![
                            mid_west_base,
                            mid_center_base,
                            mid_center_top,
                            mid_west_top,
                        ],
                        color: interior_col,
                        label: format!("{} Innen L", self.name),
                        is_base_page: false,
                        mechanism_id: Some(self.id),
                        texture_slot: Some(interior_slot.clone()),
                        uvs: vec![
                            Vec2::new(0.0, 1.0),
                            Vec2::new(0.5, 1.0),
                            Vec2::new(0.5, 0.0),
                            Vec2::new(0.0, 0.0),
                        ],
                    });
                    panels.push(Panel3D {
                        vertices: vec![
                            mid_center_base,
                            mid_east_base,
                            mid_east_top,
                            mid_center_top,
                        ],
                        color: interior_col,
                        label: format!("{} Innen R", self.name),
                        is_base_page: false,
                        mechanism_id: Some(self.id),
                        texture_slot: Some(interior_slot),
                        uvs: vec![
                            Vec2::new(0.5, 1.0),
                            Vec2::new(1.0, 1.0),
                            Vec2::new(1.0, 0.0),
                            Vec2::new(0.5, 0.0),
                        ],
                    });
                }
            }
        }
        panels
    }

    /// Generates the flat 2D cut-and-fold pattern piece (in local coordinates, mm).
    pub fn cut_piece_2d(&self, tab_w: f64) -> CutPiece2D {
        let mut segments = Vec::new();
        let mut annotations = Vec::new();
        match self.kind {
            MechanismKind::ParallelBox {
                y_min,
                y_max,
                depth,
                height,
            } => {
                let h = (y_max - y_min).max(1.0);
                let total_w = tab_w + height + depth + depth + height + tab_w;
                let x0 = 0.0;
                let x1 = tab_w;
                let x2 = x1 + height;
                let x3 = x2 + depth;
                let x4 = x3 + depth;
                let x5 = x4 + height;
                let x6 = total_w;

                // Outer cut boundary with tapered paper-engineering glue tabs
                let ch = (tab_w * 0.45).min(h * 0.22);
                let l_tab = [
                    Vec2::new(x1, 0.0),
                    Vec2::new(x0, ch),
                    Vec2::new(x0, h - ch),
                    Vec2::new(x1, h),
                ];
                let r_tab = [
                    Vec2::new(x5, 0.0),
                    Vec2::new(x6, ch),
                    Vec2::new(x6, h - ch),
                    Vec2::new(x5, h),
                ];
                segments.push(Segment2D { a: l_tab[0], b: r_tab[0], kind: LineKind::Cut });
                segments.push(Segment2D { a: r_tab[0], b: r_tab[1], kind: LineKind::Cut });
                segments.push(Segment2D { a: r_tab[1], b: r_tab[2], kind: LineKind::Cut });
                segments.push(Segment2D { a: r_tab[2], b: r_tab[3], kind: LineKind::Cut });
                segments.push(Segment2D { a: r_tab[3], b: l_tab[3], kind: LineKind::Cut });
                segments.push(Segment2D { a: l_tab[3], b: l_tab[2], kind: LineKind::Cut });
                segments.push(Segment2D { a: l_tab[2], b: l_tab[1], kind: LineKind::Cut });
                segments.push(Segment2D { a: l_tab[1], b: l_tab[0], kind: LineKind::Cut });

                // Internal fold lines
                segments.push(Segment2D { a: Vec2::new(x1, 0.0), b: Vec2::new(x1, h), kind: LineKind::Valley });
                segments.push(Segment2D { a: Vec2::new(x2, 0.0), b: Vec2::new(x2, h), kind: LineKind::Mountain });
                segments.push(Segment2D { a: Vec2::new(x3, 0.0), b: Vec2::new(x3, h), kind: LineKind::Valley });
                segments.push(Segment2D { a: Vec2::new(x4, 0.0), b: Vec2::new(x4, h), kind: LineKind::Mountain });
                segments.push(Segment2D { a: Vec2::new(x5, 0.0), b: Vec2::new(x5, h), kind: LineKind::Valley });

                annotations.push((Vec2::new(x1 * 0.52, h * 0.5), format!("{}L", self.id.0)));
                annotations.push((Vec2::new(x5 + tab_w * 0.48, h * 0.5), format!("{}R", self.id.0)));

                let tab_col = Rgb::new(244, 238, 224);
                let glue_tab_fills = vec![(l_tab, tab_col), (r_tab, tab_col)];

                let extra_textures = if let Some(ref prefix) = self.texture_slot {
                    vec![
                        TexturePlacement2D {
                            slot: format!("{prefix}_left"),
                            x: x1,
                            y: 0.0,
                            w: height,
                            h,
                            rot_quarters: 1,
                        },
                        TexturePlacement2D {
                            slot: format!("{prefix}_top"),
                            x: x2,
                            y: 0.0,
                            w: depth * 2.0,
                            h,
                            rot_quarters: 0,
                        },
                        TexturePlacement2D {
                            slot: format!("{prefix}_right"),
                            x: x4,
                            y: 0.0,
                            w: height,
                            h,
                            rot_quarters: 3,
                        },
                    ]
                } else {
                    Vec::new()
                };

                CutPiece2D {
                    id: self.id,
                    label: self.name.clone(),
                    color: self.color,
                    width: total_w,
                    height: h,
                    segments,
                    annotations,
                    embedded_targets: Vec::new(),
                    texture_slot: None,
                    texture_rect: None,
                    extra_textures,
                    glue_tab_fills,
                }
            }
            MechanismKind::ParallelTent {
                y_min,
                y_max,
                panel_len,
                ..
            } => {
                let h = (y_max - y_min).max(1.0);
                let total_w = tab_w + panel_len + panel_len + tab_w;
                let x1 = tab_w;
                let x2 = x1 + panel_len;
                let x3 = x2 + panel_len;
                let ch = (tab_w * 0.45).min(h * 0.22);
                let l_tab = [
                    Vec2::new(x1, 0.0),
                    Vec2::new(0.0, ch),
                    Vec2::new(0.0, h - ch),
                    Vec2::new(x1, h),
                ];
                let r_tab = [
                    Vec2::new(x3, 0.0),
                    Vec2::new(total_w, ch),
                    Vec2::new(total_w, h - ch),
                    Vec2::new(x3, h),
                ];

                segments.push(Segment2D { a: l_tab[0], b: r_tab[0], kind: LineKind::Cut });
                segments.push(Segment2D { a: r_tab[0], b: r_tab[1], kind: LineKind::Cut });
                segments.push(Segment2D { a: r_tab[1], b: r_tab[2], kind: LineKind::Cut });
                segments.push(Segment2D { a: r_tab[2], b: r_tab[3], kind: LineKind::Cut });
                segments.push(Segment2D { a: r_tab[3], b: l_tab[3], kind: LineKind::Cut });
                segments.push(Segment2D { a: l_tab[3], b: l_tab[2], kind: LineKind::Cut });
                segments.push(Segment2D { a: l_tab[2], b: l_tab[1], kind: LineKind::Cut });
                segments.push(Segment2D { a: l_tab[1], b: l_tab[0], kind: LineKind::Cut });

                segments.push(Segment2D { a: Vec2::new(x1, 0.0), b: Vec2::new(x1, h), kind: LineKind::Valley });
                segments.push(Segment2D { a: Vec2::new(x2, 0.0), b: Vec2::new(x2, h), kind: LineKind::Mountain });
                segments.push(Segment2D { a: Vec2::new(x3, 0.0), b: Vec2::new(x3, h), kind: LineKind::Valley });

                annotations.push((Vec2::new(x1 * 0.52, h * 0.5), format!("{}L", self.id.0)));
                annotations.push((Vec2::new(x3 + tab_w * 0.48, h * 0.5), format!("{}R", self.id.0)));

                let tab_col = Rgb::new(244, 238, 224);
                let glue_tab_fills = vec![(l_tab, tab_col), (r_tab, tab_col)];

                let extra_textures = if let Some(ref prefix) = self.texture_slot {
                    vec![
                        TexturePlacement2D {
                            slot: format!("{prefix}_left"),
                            x: x1,
                            y: 0.0,
                            w: panel_len,
                            h,
                            rot_quarters: 1,
                        },
                        TexturePlacement2D {
                            slot: format!("{prefix}_right"),
                            x: x2,
                            y: 0.0,
                            w: panel_len,
                            h,
                            rot_quarters: 3,
                        },
                    ]
                } else {
                    Vec::new()
                };

                CutPiece2D {
                    id: self.id,
                    label: self.name.clone(),
                    color: self.color,
                    width: total_w,
                    height: h,
                    segments,
                    annotations,
                    embedded_targets: Vec::new(),
                    texture_slot: None,
                    texture_rect: None,
                    extra_textures,
                    glue_tab_fills,
                }
            }
            MechanismKind::VFold {
                beta_deg, length, ..
            } => {
                let beta = beta_deg.to_radians().clamp(0.1, 1.45);
                let (sb, cb) = beta.sin_cos();
                let apex = Vec2::new(tab_w + length * sb, 0.0);
                let left_end = Vec2::new(tab_w, length * cb);
                let right_end = Vec2::new(tab_w + 2.0 * length * sb, length * cb);
                let center_end = Vec2::new(apex.x, length);

                // Glue tab outer corners perpendicular (outward) to each glue edge
                let l_dir = (left_end - apex).normalized();
                let l_n = Vec2::new(-l_dir.y, l_dir.x);
                let lt0 = apex + l_n * tab_w;
                let lt1 = left_end + l_n * tab_w;

                let r_dir = (right_end - apex).normalized();
                let r_n = Vec2::new(r_dir.y, -r_dir.x);
                let rt0 = apex + r_n * tab_w;
                let rt1 = right_end + r_n * tab_w;

                let pts = [apex, left_end, center_end, right_end, lt0, lt1, rt0, rt1];
                let min_x = pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
                let min_y = pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
                let max_x = pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
                let max_y = pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
                let shift = |p: Vec2| Vec2::new(p.x - min_x, p.y - min_y);

                let a = shift(apex);
                let le = shift(left_end);
                let re = shift(right_end);
                let ce = shift(center_end);
                let lt0s = shift(lt0);
                let lt1s = shift(lt1);
                let rt0s = shift(rt0);
                let rt1s = shift(rt1);

                // Outer cut contour
                segments.push(Segment2D { a: lt0s, b: lt1s, kind: LineKind::Cut });
                segments.push(Segment2D { a: lt1s, b: le, kind: LineKind::Cut });
                segments.push(Segment2D { a: le, b: ce, kind: LineKind::Cut });
                segments.push(Segment2D { a: ce, b: re, kind: LineKind::Cut });
                segments.push(Segment2D { a: re, b: rt1s, kind: LineKind::Cut });
                segments.push(Segment2D { a: rt1s, b: rt0s, kind: LineKind::Cut });
                segments.push(Segment2D { a: rt0s, b: a, kind: LineKind::Cut });
                segments.push(Segment2D { a, b: lt0s, kind: LineKind::Cut });

                // Fold lines
                segments.push(Segment2D { a, b: le, kind: LineKind::Valley });
                segments.push(Segment2D { a, b: re, kind: LineKind::Valley });
                segments.push(Segment2D { a, b: ce, kind: LineKind::Mountain });

                annotations.push(((lt0s + lt1s + a + le) * 0.25, format!("{}L", self.id.0)));
                annotations.push(((rt0s + rt1s + a + re) * 0.25, format!("{}R", self.id.0)));

                let tab_col = Rgb::new(244, 238, 224);
                let glue_tab_fills = vec![([a, lt0s, lt1s, le], tab_col), ([a, rt0s, rt1s, re], tab_col)];

                let tex_rect = self
                    .texture_slot
                    .as_ref()
                    .map(|_| (le.x, a.y, (re.x - le.x).max(1.0), (ce.y - a.y).max(1.0)));

                CutPiece2D {
                    id: self.id,
                    label: self.name.clone(),
                    color: self.color,
                    width: max_x - min_x,
                    height: max_y - min_y,
                    segments,
                    annotations,
                    embedded_targets: Vec::new(),
                    texture_slot: self.texture_slot.clone(),
                    texture_rect: tex_rect,
                    extra_textures: Vec::new(),
                    glue_tab_fills,
                }
            }
            MechanismKind::AsymmetricVFold {
                beta_l_deg,
                beta_r_deg,
                length,
                ..
            } => {
                let bl = beta_l_deg.to_radians().clamp(0.05, 1.52);
                let br = beta_r_deg.to_radians().clamp(0.05, 1.52);
                let apex = Vec2::new(0.0, 0.0);
                let left_end = Vec2::new(-length * bl.sin(), length * bl.cos());
                let right_end = Vec2::new(length * br.sin(), length * br.cos());
                let center_end = Vec2::new(0.0, length);

                let l_dir = (left_end - apex).normalized();
                let l_n = Vec2::new(-l_dir.y, l_dir.x);
                let lt0 = apex + l_n * tab_w;
                let lt1 = left_end + l_n * tab_w;

                let r_dir = (right_end - apex).normalized();
                let r_n = Vec2::new(r_dir.y, -r_dir.x);
                let rt0 = apex + r_n * tab_w;
                let rt1 = right_end + r_n * tab_w;

                let pts = [apex, left_end, center_end, right_end, lt0, lt1, rt0, rt1];
                let min_x = pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
                let min_y = pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
                let max_x = pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
                let max_y = pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
                let shift = |p: Vec2| Vec2::new(p.x - min_x, p.y - min_y);

                let a = shift(apex);
                let le = shift(left_end);
                let re = shift(right_end);
                let ce = shift(center_end);
                let lt0s = shift(lt0);
                let lt1s = shift(lt1);
                let rt0s = shift(rt0);
                let rt1s = shift(rt1);

                segments.push(Segment2D { a: lt0s, b: lt1s, kind: LineKind::Cut });
                segments.push(Segment2D { a: lt1s, b: le, kind: LineKind::Cut });
                segments.push(Segment2D { a: le, b: ce, kind: LineKind::Cut });
                segments.push(Segment2D { a: ce, b: re, kind: LineKind::Cut });
                segments.push(Segment2D { a: re, b: rt1s, kind: LineKind::Cut });
                segments.push(Segment2D { a: rt1s, b: rt0s, kind: LineKind::Cut });
                segments.push(Segment2D { a: rt0s, b: a, kind: LineKind::Cut });
                segments.push(Segment2D { a, b: lt0s, kind: LineKind::Cut });

                segments.push(Segment2D { a, b: le, kind: LineKind::Valley });
                segments.push(Segment2D { a, b: re, kind: LineKind::Valley });
                segments.push(Segment2D { a, b: ce, kind: LineKind::Mountain });

                annotations.push(((lt0s + lt1s + a + le) * 0.25, format!("{}L", self.id.0)));
                annotations.push(((rt0s + rt1s + a + re) * 0.25, format!("{}R", self.id.0)));

                let tab_col = Rgb::new(244, 238, 224);
                let glue_tab_fills = vec![([a, lt0s, lt1s, le], tab_col), ([a, rt0s, rt1s, re], tab_col)];

                CutPiece2D {
                    id: self.id,
                    label: self.name.clone(),
                    color: self.color,
                    width: max_x - min_x,
                    height: max_y - min_y,
                    segments,
                    annotations,
                    embedded_targets: Vec::new(),
                    texture_slot: None,
                    texture_rect: None,
                    extra_textures: Vec::new(),
                    glue_tab_fills,
                }
            }
            MechanismKind::FloatingPlane {
                width,
                height,
                silhouette,
                ..
            } => {
                // Flat pattern for upright 180° facade:
                // - Top [0..width, 0..height]: shaped silhouette / textured artwork
                // - Bottom line y = height: valley fold glued along spine line y = y_origin
                // - Bottom strip [height..height+tab_w]: left (L) and right (R) glue flaps
                let half_w = width * 0.5;
                let total_h = height + tab_w;
                let poly = silhouette.polygon_uv();

                // Shaped silhouette contour (top-down SVG Y)
                for i in 0..poly.len() {
                    let (u0, v0) = poly[i];
                    let (u1, v1) = poly[(i + 1) % poly.len()];
                    let is_bottom = v0.abs() < 1e-6 && v1.abs() < 1e-6;
                    segments.push(Segment2D {
                        a: Vec2::new(u0 * width, (1.0 - v0) * height),
                        b: Vec2::new(u1 * width, (1.0 - v1) * height),
                        kind: if is_bottom { LineKind::Valley } else { LineKind::Cut },
                    });
                }

                // Center valley fold across the facade (folds toward +Y when closing, face-to-face)
                segments.push(Segment2D {
                    a: Vec2::new(half_w, 0.0),
                    b: Vec2::new(half_w, height),
                    kind: LineKind::Valley,
                });

                // Bottom glue flaps clipped to real base contact width (split at center fold)
                let (mut base_u_min, mut base_u_max) = (1.0_f64, 0.0_f64);
                for &(u, v) in &poly {
                    if v.abs() < 1e-6 {
                        base_u_min = base_u_min.min(u);
                        base_u_max = base_u_max.max(u);
                    }
                }
                let flap_left = if base_u_max > base_u_min {
                    base_u_min * width
                } else {
                    0.0
                };
                let flap_right = if base_u_max > base_u_min {
                    base_u_max * width
                } else {
                    width
                };
                segments.push(Segment2D { a: Vec2::new(flap_left, height), b: Vec2::new(flap_left, total_h), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(flap_left, total_h), b: Vec2::new(flap_right, total_h), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(flap_right, total_h), b: Vec2::new(flap_right, height), kind: LineKind::Cut });
                if half_w > flap_left + 1e-3 && half_w < flap_right - 1e-3 {
                    segments.push(Segment2D { a: Vec2::new(half_w, height), b: Vec2::new(half_w, total_h), kind: LineKind::Cut });
                    annotations.push((Vec2::new(f64::midpoint(flap_left, half_w), height + tab_w * 0.5), format!("{}L", self.id.0)));
                    annotations.push((Vec2::new(f64::midpoint(half_w, flap_right), height + tab_w * 0.5), format!("{}R", self.id.0)));
                } else {
                    annotations.push((Vec2::new(f64::midpoint(flap_left, flap_right), height + tab_w * 0.5), format!("{}", self.id.0)));
                }

                CutPiece2D {
                    id: self.id,
                    label: self.name.clone(),
                    color: self.color,
                    width,
                    height: total_h,
                    segments,
                    annotations,
                    embedded_targets: Vec::new(),
                    texture_slot: self.texture_slot.clone(),
                    texture_rect: Some((0.0, 0.0, width, height)),
                    extra_textures: Vec::new(),
                    glue_tab_fills: Vec::new(),
                }
            }
            MechanismKind::TunnelFrame {
                width,
                height,
                window_inset_x,
                window_bottom,
                window_top,
                arched,
                ..
            } => {
                let (inset_x, win_bot, win_top_z, arch_ry) =
                    tunnel_frame_metrics(width, height, window_inset_x, window_bottom, window_top, arched);
                let half_w = width * 0.5;
                let total_h = height + tab_w;
                let win_top_y2d = height - win_top_z;
                let win_bot_y2d = height - win_bot;

                // Outer frame contour (top-down SVG Y: 0 = top, height = bottom hinge)
                segments.push(Segment2D { a: Vec2::new(0.0, 0.0), b: Vec2::new(width, 0.0), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(width, 0.0), b: Vec2::new(width, height), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(width, height), b: Vec2::new(0.0, height), kind: LineKind::Valley });
                segments.push(Segment2D { a: Vec2::new(0.0, height), b: Vec2::new(0.0, 0.0), kind: LineKind::Cut });

                // Center valley fold ONLY on the solid top lintel & bottom sill (interrupted across window!)
                if win_top_y2d > 0.25 {
                    segments.push(Segment2D {
                        a: Vec2::new(half_w, 0.0),
                        b: Vec2::new(half_w, win_top_y2d),
                        kind: LineKind::Valley,
                    });
                }
                if win_bot > 0.5 {
                    segments.push(Segment2D {
                        a: Vec2::new(half_w, win_bot_y2d),
                        b: Vec2::new(half_w, height),
                        kind: LineKind::Valley,
                    });
                }

                // Interior viewing window cut contour
                let x_l = inset_x;
                let x_r = width - inset_x;
                let z_spring = win_top_z - arch_ry;
                let y_spring_2d = height - z_spring;
                segments.push(Segment2D { a: Vec2::new(x_l, win_bot_y2d), b: Vec2::new(x_l, y_spring_2d), kind: LineKind::Cut });
                if arched && arch_ry > 1e-4 {
                    let rx = (half_w - inset_x).max(1e-5);
                    let steps = 18usize;
                    let mut prev = Vec2::new(x_l, y_spring_2d);
                    for i in 1..=steps {
                        let angle = std::f64::consts::PI * (1.0 - (i as f64) / (steps as f64));
                        let nx = half_w + rx * angle.cos();
                        let ny = y_spring_2d - arch_ry * angle.sin();
                        let cur = Vec2::new(nx, ny);
                        segments.push(Segment2D { a: prev, b: cur, kind: LineKind::Cut });
                        prev = cur;
                    }
                } else {
                    segments.push(Segment2D { a: Vec2::new(x_l, win_top_y2d), b: Vec2::new(x_r, win_top_y2d), kind: LineKind::Cut });
                }
                segments.push(Segment2D { a: Vec2::new(x_r, y_spring_2d), b: Vec2::new(x_r, win_bot_y2d), kind: LineKind::Cut });
                if win_bot > 0.5 {
                    segments.push(Segment2D { a: Vec2::new(x_r, win_bot_y2d), b: Vec2::new(x_l, win_bot_y2d), kind: LineKind::Cut });
                }

                // Bottom glue flaps (split at center fold)
                segments.push(Segment2D { a: Vec2::new(0.0, height), b: Vec2::new(0.0, total_h), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(0.0, total_h), b: Vec2::new(width, total_h), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(width, total_h), b: Vec2::new(width, height), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(half_w, height), b: Vec2::new(half_w, total_h), kind: LineKind::Cut });
                annotations.push((Vec2::new(half_w * 0.5, height + tab_w * 0.5), format!("{}L", self.id.0)));
                annotations.push((Vec2::new(half_w * 1.5, height + tab_w * 0.5), format!("{}R", self.id.0)));

                CutPiece2D {
                    id: self.id,
                    label: self.name.clone(),
                    color: self.color,
                    width,
                    height: total_h,
                    segments,
                    annotations,
                    embedded_targets: Vec::new(),
                    texture_slot: self.texture_slot.clone(),
                    texture_rect: Some((0.0, 0.0, width, height)),
                    extra_textures: Vec::new(),
                    glue_tab_fills: vec![
                        (
                            [
                                Vec2::new(0.0, height),
                                Vec2::new(half_w, height),
                                Vec2::new(half_w, total_h),
                                Vec2::new(0.0, total_h),
                            ],
                            Rgb::new(240, 232, 214),
                        ),
                        (
                            [
                                Vec2::new(half_w, height),
                                Vec2::new(width, height),
                                Vec2::new(width, total_h),
                                Vec2::new(half_w, total_h),
                            ],
                            Rgb::new(240, 232, 214),
                        ),
                    ],
                }
            }
            MechanismKind::SideWall {
                is_right,
                y_min,
                y_max,
                height,
                ..
            } => {
                let w = (y_max - y_min).max(1.0);
                let total_h = height + tab_w;
                segments.push(Segment2D { a: Vec2::new(0.0, 0.0), b: Vec2::new(w, 0.0), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(w, 0.0), b: Vec2::new(w, total_h), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(w, total_h), b: Vec2::new(0.0, total_h), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(0.0, total_h), b: Vec2::new(0.0, 0.0), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(0.0, height), b: Vec2::new(w, height), kind: LineKind::Valley });
                let side_tag = if is_right { "R" } else { "L" };
                annotations.push((Vec2::new(w * 0.5, height + tab_w * 0.5), format!("{}{side_tag}", self.id.0)));
                CutPiece2D {
                    id: self.id,
                    label: self.name.clone(),
                    color: self.color,
                    width: w,
                    height: total_h,
                    segments,
                    annotations,
                    embedded_targets: Vec::new(),
                    texture_slot: self.texture_slot.clone(),
                    texture_rect: Some((0.0, 0.0, w, height)),
                    extra_textures: Vec::new(),
                    glue_tab_fills: Vec::new(),
                }
            }
            MechanismKind::GableHouse {
                y_min,
                y_max,
                width,
                wall_height,
                roof_height,
                ..
            } => {
                // Row 1: Single foldable strip [Tab L | Wall L | Roof L | Roof R | Wall R | Tab R]
                let half_w = width * 0.5;
                let house_len = (y_max - y_min).max(1.0);
                let l_roof = half_w.hypot(roof_height);
                let strip_w = tab_w + wall_height + l_roof + l_roof + wall_height + tab_w;

                let x1 = tab_w;
                let x2 = x1 + wall_height;
                let x3 = x2 + l_roof;
                let x4 = x3 + l_roof;
                let x5 = x4 + wall_height;

                segments.push(Segment2D { a: Vec2::new(0.0, 0.0), b: Vec2::new(strip_w, 0.0), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(strip_w, 0.0), b: Vec2::new(strip_w, house_len), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(strip_w, house_len), b: Vec2::new(0.0, house_len), kind: LineKind::Cut });
                segments.push(Segment2D { a: Vec2::new(0.0, house_len), b: Vec2::new(0.0, 0.0), kind: LineKind::Cut });

                segments.push(Segment2D { a: Vec2::new(x1, 0.0), b: Vec2::new(x1, house_len), kind: LineKind::Valley });
                segments.push(Segment2D { a: Vec2::new(x2, 0.0), b: Vec2::new(x2, house_len), kind: LineKind::Mountain });
                segments.push(Segment2D { a: Vec2::new(x3, 0.0), b: Vec2::new(x3, house_len), kind: LineKind::Mountain });
                segments.push(Segment2D { a: Vec2::new(x4, 0.0), b: Vec2::new(x4, house_len), kind: LineKind::Mountain });
                segments.push(Segment2D { a: Vec2::new(x5, 0.0), b: Vec2::new(x5, house_len), kind: LineKind::Valley });

                annotations.push((Vec2::new(tab_w * 0.5, house_len * 0.5), format!("{}L", self.id.0)));
                annotations.push((Vec2::new(x5 + tab_w * 0.5, house_len * 0.5), format!("{}R", self.id.0)));

                // Clear part names & fold-line labels on Row 1 strip
                annotations.push((Vec2::new(f64::midpoint(x1, x2), house_len * 0.5), "WAND L".to_string()));
                annotations.push((Vec2::new(f64::midpoint(x2, x3), house_len * 0.5), "DACH L".to_string()));
                annotations.push((Vec2::new(f64::midpoint(x3, x4), house_len * 0.5), "DACH R".to_string()));
                annotations.push((Vec2::new(f64::midpoint(x4, x5), house_len * 0.5), "WAND R".to_string()));

                annotations.push((Vec2::new(x1, 4.0), "TAL".to_string()));
                annotations.push((Vec2::new(x2, 4.0), "BERG".to_string()));
                annotations.push((Vec2::new(x3, 4.0), "FIRST".to_string()));
                annotations.push((Vec2::new(x4, 4.0), "BERG".to_string()));
                annotations.push((Vec2::new(x5, 4.0), "TAL".to_string()));

                // Gable-to-wall glue hints: rot_quarters = 1/3 places BACK at y=0 and FRONT at y=house_len
                annotations.push((Vec2::new(f64::midpoint(x1, x2), 9.0), "RL".to_string()));
                annotations.push((Vec2::new(f64::midpoint(x1, x2), house_len - 5.0), "FL".to_string()));
                annotations.push((Vec2::new(f64::midpoint(x4, x5), 9.0), "RR".to_string()));
                annotations.push((Vec2::new(f64::midpoint(x4, x5), house_len - 5.0), "FR".to_string()));

                // Row 2: Front & Back Gable facades (with side glue tabs connecting to Wall L/R)
                let gap = 10.0;
                let gy0 = house_len + gap;
                let total_h = wall_height + roof_height;
                let mut extra_textures = Vec::new();
                // Color-tinted glue tabs: meadow green for base tabs 1L/1R (blend into garden),
                // warm cream for gable side tabs FL/FR/RL/RR (blend into interior walls).
                let meadow_tab = Rgb::new(152, 186, 114);
                let wall_tab = Rgb::new(236, 224, 198);
                let mut glue_tab_fills = vec![
                    (
                        [
                            Vec2::new(0.0, 0.0),
                            Vec2::new(tab_w, 0.0),
                            Vec2::new(tab_w, house_len),
                            Vec2::new(0.0, house_len),
                        ],
                        meadow_tab,
                    ),
                    (
                        [
                            Vec2::new(x5, 0.0),
                            Vec2::new(strip_w, 0.0),
                            Vec2::new(strip_w, house_len),
                            Vec2::new(x5, house_len),
                        ],
                        meadow_tab,
                    ),
                ];
                if let Some(ref prefix) = self.texture_slot {
                    // Rotate strip textures 90° CW (left side) / 270° CW (right side) so ground meets
                    // tabs 1L/1R, eaves meet roof eaves, and ridge meets ridge without distortion.
                    extra_textures.push(TexturePlacement2D {
                        slot: format!("{prefix}_left"),
                        x: x1,
                        y: 0.0,
                        w: wall_height,
                        h: house_len,
                        rot_quarters: 1,
                    });
                    extra_textures.push(TexturePlacement2D {
                        slot: format!("{prefix}_roof_l"),
                        x: x2,
                        y: 0.0,
                        w: l_roof,
                        h: house_len,
                        rot_quarters: 1,
                    });
                    extra_textures.push(TexturePlacement2D {
                        slot: format!("{prefix}_roof_r"),
                        x: x3,
                        y: 0.0,
                        w: l_roof,
                        h: house_len,
                        rot_quarters: 3,
                    });
                    extra_textures.push(TexturePlacement2D {
                        slot: format!("{prefix}_right"),
                        x: x4,
                        y: 0.0,
                        w: wall_height,
                        h: house_len,
                        rot_quarters: 3,
                    });
                }

                let gable_specs = [
                    ("front", "FRONT", "FL", "FR", LineKind::Valley, "TAL"),
                    ("back", "RÜCK", "RL", "RR", LineKind::Mountain, "BERG"),
                ];
                for (idx, (suffix, title, tab_l, tab_r, center_kind, center_lbl)) in
                    gable_specs.iter().enumerate()
                {
                    let gx = (idx as f64) * (width + 2.0 * tab_w + 12.0) + tab_w;
                    let y_eave = gy0 + roof_height;
                    let y_bot = gy0 + total_h;
                    // Pentagon gable outline
                    segments.push(Segment2D { a: Vec2::new(gx, y_bot), b: Vec2::new(gx + width, y_bot), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(gx + width, y_bot), b: Vec2::new(gx + width, y_eave), kind: LineKind::Mountain });
                    segments.push(Segment2D { a: Vec2::new(gx + width, y_eave), b: Vec2::new(gx + half_w, gy0), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(gx + half_w, gy0), b: Vec2::new(gx, y_eave), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(gx, y_eave), b: Vec2::new(gx, y_bot), kind: LineKind::Mountain });
                    // Center vertical fold (FRONT folds inward as Valley; RÜCK viewed from +Y is Mountain)
                    segments.push(Segment2D { a: Vec2::new(gx + half_w, gy0), b: Vec2::new(gx + half_w, y_bot), kind: *center_kind });
                    // Left & right side glue tabs (glue onto inside of SideWall L/R)
                    segments.push(Segment2D { a: Vec2::new(gx - tab_w, y_eave), b: Vec2::new(gx, y_eave), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(gx - tab_w, y_eave), b: Vec2::new(gx - tab_w, y_bot), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(gx - tab_w, y_bot), b: Vec2::new(gx, y_bot), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(gx + width, y_eave), b: Vec2::new(gx + width + tab_w, y_eave), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(gx + width + tab_w, y_eave), b: Vec2::new(gx + width + tab_w, y_bot), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(gx + width + tab_w, y_bot), b: Vec2::new(gx + width, y_bot), kind: LineKind::Cut });

                    glue_tab_fills.push((
                        [
                            Vec2::new(gx - tab_w, y_eave),
                            Vec2::new(gx, y_eave),
                            Vec2::new(gx, y_bot),
                            Vec2::new(gx - tab_w, y_bot),
                        ],
                        wall_tab,
                    ));
                    glue_tab_fills.push((
                        [
                            Vec2::new(gx + width, y_eave),
                            Vec2::new(gx + width + tab_w, y_eave),
                            Vec2::new(gx + width + tab_w, y_bot),
                            Vec2::new(gx + width, y_bot),
                        ],
                        wall_tab,
                    ));

                    let tab_mid_y = f64::midpoint(y_eave, y_bot);
                    annotations.push((Vec2::new(gx - tab_w * 0.5, tab_mid_y), (*tab_l).to_string()));
                    annotations.push((Vec2::new(gx + width + tab_w * 0.5, tab_mid_y), (*tab_r).to_string()));
                    annotations.push((Vec2::new(gx + half_w, gy0 + 4.5), format!("{title} ({center_lbl})")));

                    if let Some(ref prefix) = self.texture_slot {
                        extra_textures.push(TexturePlacement2D {
                            slot: format!("{prefix}_{suffix}"),
                            x: gx,
                            y: gy0,
                            w: width,
                            h: total_h,
                            rot_quarters: 0,
                        });
                    }
                }

                let mut total_piece_h = gy0 + total_h;
                // Row 3: Cozy Interior Backdrop Wall (with side glue tabs IL / IR) when textured
                if let Some(ref prefix) = self.texture_slot {
                    let iy0 = gy0 + total_h + 8.0;
                    let iy_bot = iy0 + wall_height;
                    let ix = tab_w;
                    // Outer cut + side glue tabs IL / IR
                    segments.push(Segment2D { a: Vec2::new(ix - tab_w, iy0), b: Vec2::new(ix + width + tab_w, iy0), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(ix + width + tab_w, iy0), b: Vec2::new(ix + width + tab_w, iy_bot), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(ix + width + tab_w, iy_bot), b: Vec2::new(ix - tab_w, iy_bot), kind: LineKind::Cut });
                    segments.push(Segment2D { a: Vec2::new(ix - tab_w, iy_bot), b: Vec2::new(ix - tab_w, iy0), kind: LineKind::Cut });
                    // Left & right Mountain folds, center Valley fold (folds toward +Y)
                    segments.push(Segment2D { a: Vec2::new(ix, iy0), b: Vec2::new(ix, iy_bot), kind: LineKind::Mountain });
                    segments.push(Segment2D { a: Vec2::new(ix + half_w, iy0), b: Vec2::new(ix + half_w, iy_bot), kind: LineKind::Valley });
                    segments.push(Segment2D { a: Vec2::new(ix + width, iy0), b: Vec2::new(ix + width, iy_bot), kind: LineKind::Mountain });

                    glue_tab_fills.push((
                        [
                            Vec2::new(ix - tab_w, iy0),
                            Vec2::new(ix, iy0),
                            Vec2::new(ix, iy_bot),
                            Vec2::new(ix - tab_w, iy_bot),
                        ],
                        wall_tab,
                    ));
                    glue_tab_fills.push((
                        [
                            Vec2::new(ix + width, iy0),
                            Vec2::new(ix + width + tab_w, iy0),
                            Vec2::new(ix + width + tab_w, iy_bot),
                            Vec2::new(ix + width, iy_bot),
                        ],
                        wall_tab,
                    ));

                    let iy_mid = f64::midpoint(iy0, iy_bot);
                    annotations.push((Vec2::new(ix - tab_w * 0.5, iy_mid), "IL".to_string()));
                    annotations.push((Vec2::new(ix + width + tab_w * 0.5, iy_mid), "IR".to_string()));
                    annotations.push((Vec2::new(ix + half_w, iy0 + 4.5), "INNENRAUM (TAL)".to_string()));
                    extra_textures.push(TexturePlacement2D {
                        slot: format!("{prefix}_interior"),
                        x: ix,
                        y: iy0,
                        w: width,
                        h: wall_height,
                        rot_quarters: 0,
                    });
                    total_piece_h = iy_bot;
                }

                let row2_w = 2.0 * (width + 2.0 * tab_w) + 12.0;
                CutPiece2D {
                    id: self.id,
                    label: self.name.clone(),
                    color: self.color,
                    width: strip_w.max(row2_w),
                    height: total_piece_h,
                    segments,
                    annotations,
                    embedded_targets: Vec::new(),
                    texture_slot: None,
                    texture_rect: None,
                    extra_textures,
                    glue_tab_fills,
                }
            }
        }
    }

    /// Generates the left and right glue-target strips directly on the unfolded base card spread.
    /// Coordinates: X in `[-page_width, +page_width]` (0 = spine), Y in `[0, page_height]`.
    pub fn glue_targets_on_spread(&self, tab_w: f64) -> Vec<GlueTarget2D> {
        match self.kind {
            MechanismKind::ParallelBox {
                y_min,
                y_max,
                depth,
                ..
            } => vec![
                GlueTarget2D {
                    id: self.id,
                    label: format!("{}L", self.id.0),
                    color: self.color,
                    quad: [
                        Vec2::new(-depth - tab_w, y_min),
                        Vec2::new(-depth, y_min),
                        Vec2::new(-depth, y_max),
                        Vec2::new(-depth - tab_w, y_max),
                    ],
                },
                GlueTarget2D {
                    id: self.id,
                    label: format!("{}R", self.id.0),
                    color: self.color,
                    quad: [
                        Vec2::new(depth, y_min),
                        Vec2::new(depth + tab_w, y_min),
                        Vec2::new(depth + tab_w, y_max),
                        Vec2::new(depth, y_max),
                    ],
                },
            ],
            MechanismKind::ParallelTent {
                y_min,
                y_max,
                base_offset,
                ..
            } => vec![
                GlueTarget2D {
                    id: self.id,
                    label: format!("{}L", self.id.0),
                    color: self.color,
                    quad: [
                        Vec2::new(-base_offset - tab_w, y_min),
                        Vec2::new(-base_offset, y_min),
                        Vec2::new(-base_offset, y_max),
                        Vec2::new(-base_offset - tab_w, y_max),
                    ],
                },
                GlueTarget2D {
                    id: self.id,
                    label: format!("{}R", self.id.0),
                    color: self.color,
                    quad: [
                        Vec2::new(base_offset, y_min),
                        Vec2::new(base_offset + tab_w, y_min),
                        Vec2::new(base_offset + tab_w, y_max),
                        Vec2::new(base_offset, y_max),
                    ],
                },
            ],
            MechanismKind::VFold {
                y_origin,
                alpha_deg,
                length,
                ..
            } => {
                let alpha = alpha_deg.to_radians();
                let (sa, ca) = alpha.sin_cos();
                let p0 = Vec2::new(0.0, y_origin);
                let l_end = Vec2::new(-sa * length, y_origin + ca * length);
                let r_end = Vec2::new(sa * length, y_origin + ca * length);

                let l_dir = (l_end - p0).normalized();
                let l_n = Vec2::new(-l_dir.y, l_dir.x); // outward (-X side of left edge)
                let r_dir = (r_end - p0).normalized();
                let r_n = Vec2::new(r_dir.y, -r_dir.x); // outward (+X side of right edge)

                vec![
                    GlueTarget2D {
                        id: self.id,
                        label: format!("{}L", self.id.0),
                        color: self.color,
                        quad: [p0, l_end, l_end + l_n * tab_w, p0 + l_n * tab_w],
                    },
                    GlueTarget2D {
                        id: self.id,
                        label: format!("{}R", self.id.0),
                        color: self.color,
                        quad: [p0, r_end, r_end + r_n * tab_w, p0 + r_n * tab_w],
                    },
                ]
            }
            MechanismKind::AsymmetricVFold {
                y_origin,
                alpha_l_deg,
                alpha_r_deg,
                length,
                ..
            } => {
                let (sal, cal) = alpha_l_deg.to_radians().sin_cos();
                let (sar, car) = alpha_r_deg.to_radians().sin_cos();
                let p0 = Vec2::new(0.0, y_origin);
                let l_end = Vec2::new(-sal * length, y_origin + cal * length);
                let r_end = Vec2::new(sar * length, y_origin + car * length);

                let l_dir = (l_end - p0).normalized();
                let l_n = Vec2::new(-l_dir.y, l_dir.x); // outward (-X side of left edge)
                let r_dir = (r_end - p0).normalized();
                let r_n = Vec2::new(r_dir.y, -r_dir.x); // outward (+X side of right edge)

                vec![
                    GlueTarget2D {
                        id: self.id,
                        label: format!("{}L", self.id.0),
                        color: self.color,
                        quad: [p0, l_end, l_end + l_n * tab_w, p0 + l_n * tab_w],
                    },
                    GlueTarget2D {
                        id: self.id,
                        label: format!("{}R", self.id.0),
                        color: self.color,
                        quad: [p0, r_end, r_end + r_n * tab_w, p0 + r_n * tab_w],
                    },
                ]
            }
            MechanismKind::FloatingPlane {
                y_origin,
                width,
                ..
            }
            | MechanismKind::TunnelFrame {
                y_origin,
                width,
                ..
            } => {
                let half_w = width * 0.5;
                vec![
                    GlueTarget2D {
                        id: self.id,
                        label: format!("{}L", self.id.0),
                        color: self.color,
                        quad: [
                            Vec2::new(-half_w, y_origin - tab_w),
                            Vec2::new(0.0, y_origin - tab_w),
                            Vec2::new(0.0, y_origin),
                            Vec2::new(-half_w, y_origin),
                        ],
                    },
                    GlueTarget2D {
                        id: self.id,
                        label: format!("{}R", self.id.0),
                        color: self.color,
                        quad: [
                            Vec2::new(0.0, y_origin - tab_w),
                            Vec2::new(half_w, y_origin - tab_w),
                            Vec2::new(half_w, y_origin),
                            Vec2::new(0.0, y_origin),
                        ],
                    },
                ]
            }
            MechanismKind::SideWall {
                is_right,
                x_offset,
                y_min,
                y_max,
                ..
            } => {
                let (x0, x1, tag) = if is_right {
                    (x_offset, x_offset + tab_w, "R")
                } else {
                    (-x_offset - tab_w, -x_offset, "L")
                };
                vec![GlueTarget2D {
                    id: self.id,
                    label: format!("{}{tag}", self.id.0),
                    color: self.color,
                    quad: [
                        Vec2::new(x0, y_min),
                        Vec2::new(x1, y_min),
                        Vec2::new(x1, y_max),
                        Vec2::new(x0, y_max),
                    ],
                }]
            }
            MechanismKind::GableHouse {
                y_min,
                y_max,
                width,
                ..
            } => {
                let half_w = width * 0.5;
                vec![
                    GlueTarget2D {
                        id: self.id,
                        label: format!("{}L", self.id.0),
                        color: self.color,
                        quad: [
                            Vec2::new(-half_w - tab_w, y_min),
                            Vec2::new(-half_w, y_min),
                            Vec2::new(-half_w, y_max),
                            Vec2::new(-half_w - tab_w, y_max),
                        ],
                    },
                    GlueTarget2D {
                        id: self.id,
                        label: format!("{}R", self.id.0),
                        color: self.color,
                        quad: [
                            Vec2::new(half_w, y_min),
                            Vec2::new(half_w + tab_w, y_min),
                            Vec2::new(half_w + tab_w, y_max),
                            Vec2::new(half_w, y_max),
                        ],
                    },
                ]
            }
        }
    }
}

/// Severity of a live validation finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Warning,
    Error,
}

/// Validation finding reported by the flat-foldability & overhang checker.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidationIssue {
    pub mechanism_id: MechanismId,
    pub severity: Severity,
    pub message: String,
}

/// Pairwise 3D collision detected during the 0°..=180° opening sweep.
#[derive(Debug, Clone, PartialEq)]
pub struct CollisionFinding {
    pub a: MechanismId,
    pub b: MechanismId,
    pub angle_deg: f64,
    pub message: String,
}

/// A normalized `[0..=1] x [0..=1]` (top-down UV) die-cut silhouette contour for a texture slot,
/// optionally accompanied by interior cutout holes (e.g. arches, windows, tunnel openings).
#[derive(Debug, Clone, PartialEq)]
pub struct TextureContour {
    pub slot: String,
    pub points_uv: Vec<Vec2>,
    pub holes_uv: Vec<Vec<Vec2>>,
}

/// An interior window or hinged-door cutout in normalized `[0..=1]` UV coordinates on a texture slot.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelCutout {
    pub slot: String,
    pub u0: f64,
    pub v0: f64,
    pub u1: f64,
    pub v1: f64,
    /// When `true`, the top of the opening forms a semicircular arch.
    pub arched: bool,
    /// When `true`, the left vertical edge is a Mountain fold hinge (swing-open door) instead of a cut.
    pub hinged_left: bool,
    pub label: String,
}

/// Pure-data PopCraft card document.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub title: String,
    pub card: CardSpec,
    pub mechanisms: Vec<Mechanism>,
    /// Self-contained Base64-encoded PNG textures embedded in `.popcraft` files.
    pub textures: Vec<EmbeddedTexture>,
    /// Optional embedded texture slot printed full-bleed across the unfolded base card spread.
    pub base_texture_slot: Option<String>,
    /// Optional alpha-extracted die-cut silhouette contours keyed by texture slot.
    pub contours: Vec<TextureContour>,
    /// Optional window and hinged-door cutouts keyed by texture slot.
    pub cutouts: Vec<PanelCutout>,
    pub next_id: u32,
}

impl Document {
    pub fn new(title: impl Into<String>, card: CardSpec) -> Self {
        Self {
            title: title.into(),
            card,
            mechanisms: Vec::new(),
            textures: Vec::new(),
            base_texture_slot: None,
            contours: Vec::new(),
            cutouts: Vec::new(),
            next_id: 1,
        }
    }

    /// Assigns an embedded texture slot to the full-bleed unfolded base card spread.
    pub fn set_base_texture(&mut self, slot: impl Into<String>) {
        self.base_texture_slot = Some(slot.into());
    }

    /// Inserts or replaces a normalized UV die-cut contour for `slot` (with no holes).
    pub fn set_contour(&mut self, slot: impl Into<String>, points_uv: Vec<Vec2>) {
        self.set_contour_with_holes(slot, points_uv, Vec::new());
    }

    /// Inserts or replaces a normalized UV die-cut outer contour and optional interior cutout holes.
    pub fn set_contour_with_holes(
        &mut self,
        slot: impl Into<String>,
        points_uv: Vec<Vec2>,
        holes_uv: Vec<Vec<Vec2>>,
    ) {
        let slot = slot.into();
        if let Some(existing) = self.contours.iter_mut().find(|c| c.slot == slot) {
            existing.points_uv = points_uv;
            existing.holes_uv = holes_uv;
        } else {
            self.contours.push(TextureContour {
                slot,
                points_uv,
                holes_uv,
            });
        }
    }

    /// Returns the normalized UV die-cut contour for `slot`, if present.
    pub fn contour_for(&self, slot: &str) -> Option<&[Vec2]> {
        self.contours
            .iter()
            .find(|c| c.slot == slot)
            .map(|c| c.points_uv.as_slice())
    }

    /// Returns any interior cutout hole loops stored for `slot`.
    pub fn holes_for(&self, slot: &str) -> &[Vec<Vec2>] {
        self.contours
            .iter()
            .find(|c| c.slot == slot)
            .map_or(&[], |c| c.holes_uv.as_slice())
    }

    /// Adds a window or hinged-door cutout on `cutout.slot`.
    pub fn add_cutout(&mut self, cutout: PanelCutout) {
        self.cutouts.push(cutout);
    }

    /// Removes the cutout at `index`, returning it if it existed.
    pub fn remove_cutout(&mut self, index: usize) -> Option<PanelCutout> {
        if index < self.cutouts.len() {
            Some(self.cutouts.remove(index))
        } else {
            None
        }
    }

    /// Replaces the cutout at `index`, returning `true` when updated.
    pub fn update_cutout(&mut self, index: usize, cutout: PanelCutout) -> bool {
        if let Some(existing) = self.cutouts.get_mut(index) {
            *existing = cutout;
            true
        } else {
            false
        }
    }

    /// Returns all window/door cutouts registered for `slot`.
    pub fn cutouts_for(&self, slot: &str) -> Vec<&PanelCutout> {
        self.cutouts.iter().filter(|c| c.slot == slot).collect()
    }

    /// Creates a starter demo card showcasing a 180° parallel box stage, a nested roof tent
    /// mounted on top of the box, a rear V-fold peak, and a front step tent.
    pub fn sample_stage_card() -> Self {
        let mut doc = Self::new("Bühnen-Beispielkarte (180°)", CardSpec::default());
        let stage_id = doc.add_mechanism(
            "Bühne (Box)",
            Rgb::new(76, 132, 200),
            MechanismKind::ParallelBox {
                y_min: 35.0,
                y_max: 115.0,
                depth: 38.0,
                height: 46.0,
            },
        );
        doc.add_mechanism(
            "Giebel (V-Fold)",
            Rgb::new(224, 122, 95),
            MechanismKind::VFold {
                y_origin: 120.0,
                alpha_deg: 38.0,
                beta_deg: 58.0,
                length: 58.0,
            },
        );
        doc.add_mechanism(
            "Vorderstufe (Tent)",
            Rgb::new(129, 178, 154),
            MechanismKind::ParallelTent {
                y_min: 18.0,
                y_max: 62.0,
                base_offset: 18.0,
                panel_len: 30.0,
            },
        );
        doc.add_child_mechanism(
            "Dach auf Bühne",
            Rgb::new(242, 204, 143),
            Some(stage_id),
            MechanismKind::ParallelTent {
                y_min: 50.0,
                y_max: 100.0,
                base_offset: 16.0,
                panel_len: 26.0,
            },
        );
        doc
    }

    pub fn add_mechanism(
        &mut self,
        name: impl Into<String>,
        color: Rgb,
        kind: MechanismKind,
    ) -> MechanismId {
        self.add_child_mechanism(name, color, None, kind)
    }

    pub fn add_child_mechanism(
        &mut self,
        name: impl Into<String>,
        color: Rgb,
        parent: Option<MechanismId>,
        kind: MechanismKind,
    ) -> MechanismId {
        let id = MechanismId(self.next_id);
        self.next_id += 1;
        self.mechanisms.push(Mechanism {
            id,
            name: name.into(),
            color,
            parent,
            texture_slot: None,
            kind,
        });
        id
    }

    pub fn set_mechanism_texture(&mut self, id: MechanismId, slot: impl Into<String>) {
        if let Some(m) = self.mechanisms.iter_mut().find(|m| m.id == id) {
            m.texture_slot = Some(slot.into());
        }
    }

    pub fn set_texture(&mut self, slot: impl Into<String>, png_base64: String) {
        let slot_str = slot.into();
        if let Some(existing) = self.textures.iter_mut().find(|t| t.slot == slot_str) {
            existing.png_base64 = png_base64;
        } else {
            self.textures.push(EmbeddedTexture {
                slot: slot_str,
                png_base64,
            });
        }
    }

    pub fn has_texture(&self, slot: &str) -> bool {
        self.textures.iter().any(|t| t.slot == slot)
    }

    pub fn remove_mechanism(&mut self, id: MechanismId) -> Option<Mechanism> {
        let idx = self.mechanisms.iter().position(|m| m.id == id)?;
        let removed = self.mechanisms.remove(idx);
        // Detach any children referencing the removed mechanism
        for m in &mut self.mechanisms {
            if m.parent == Some(id) {
                m.parent = None;
            }
        }
        Some(removed)
    }

    /// Computes the cumulative Z offset (mm) for a mechanism mounted on one or more
    /// parent `ParallelBox` decks, including paper caliper compensation.
    pub fn parent_z_offset(&self, id: MechanismId) -> f64 {
        let mut z = 0.0;
        let mut cur = self.mechanisms.iter().find(|m| m.id == id).and_then(|m| m.parent);
        let mut guard = 0usize;
        while let Some(pid) = cur {
            if guard > self.mechanisms.len() {
                break;
            }
            guard += 1;
            let Some(parent_m) = self.mechanisms.iter().find(|m| m.id == pid) else {
                break;
            };
            if let MechanismKind::ParallelBox { height, .. } = parent_m.kind {
                z += height + self.card.paper_thickness_mm;
            }
            cur = parent_m.parent;
        }
        z
    }

    /// Evaluates the 3D panels of a single mechanism in world coordinates (including parent offset).
    pub fn evaluate_mechanism_3d(&self, m: &Mechanism, open_angle_rad: f64) -> Vec<Panel3D> {
        let z_off = self.parent_z_offset(m.id);
        let mut panels = m.evaluate_3d(open_angle_rad);
        if z_off.abs() > 1e-9 {
            for p in &mut panels {
                for v in &mut p.vertices {
                    v.z += z_off;
                }
            }
        }
        panels
    }

    /// Evaluates the full 3D scene (left base page + right base page + all mechanisms)
    /// at card opening angle `open_angle_rad`.
    pub fn evaluate_scene_3d(&self, open_angle_rad: f64) -> Vec<Panel3D> {
        let w = self.card.page_width_mm;
        let h = self.card.page_height_mm;
        let paper_color = Rgb::new(244, 240, 232);
        let base_slot = self.base_texture_slot.clone();
        let left_uvs = if base_slot.is_some() {
            vec![
                Vec2::new(0.5, 1.0),
                Vec2::new(0.5, 0.0),
                Vec2::new(0.0, 0.0),
                Vec2::new(0.0, 1.0),
            ]
        } else {
            Vec::new()
        };
        let right_uvs = if base_slot.is_some() {
            vec![
                Vec2::new(0.5, 1.0),
                Vec2::new(1.0, 1.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.5, 0.0),
            ]
        } else {
            Vec::new()
        };
        let mut panels = vec![
            Panel3D {
                vertices: vec![
                    base_page_point(false, 0.0, 0.0, open_angle_rad),
                    base_page_point(false, 0.0, h, open_angle_rad),
                    base_page_point(false, w, h, open_angle_rad),
                    base_page_point(false, w, 0.0, open_angle_rad),
                ],
                color: paper_color,
                label: "Linke Seite".to_string(),
                is_base_page: true,
                mechanism_id: None,
                texture_slot: base_slot.clone(),
                uvs: left_uvs,
            },
            Panel3D {
                vertices: vec![
                    base_page_point(true, 0.0, 0.0, open_angle_rad),
                    base_page_point(true, w, 0.0, open_angle_rad),
                    base_page_point(true, w, h, open_angle_rad),
                    base_page_point(true, 0.0, h, open_angle_rad),
                ],
                color: paper_color,
                label: "Rechte Seite".to_string(),
                is_base_page: true,
                mechanism_id: None,
                texture_slot: base_slot,
                uvs: right_uvs,
            },
        ];

        for m in &self.mechanisms {
            panels.extend(self.evaluate_mechanism_3d(m, open_angle_rad));
        }
        panels
    }

    /// Returns `(left_wall_id, right_wall_id)` if `m` is a `FloatingPlane` framed by matching
    /// left and right `SideWall` panels (a 1-DOF accordion tunnel book).
    ///
    /// In a tunnel book, each layer folds forward along its center vertical crease and lifts off
    /// the base card as the card closes, so layers MUST glue to the inner faces of the side walls
    /// rather than to the base card itself.
    pub fn tunnel_sidewalls_for(&self, m: &Mechanism) -> Option<(MechanismId, MechanismId)> {
        let MechanismKind::FloatingPlane {
            y_origin, width, ..
        } = m.kind
        else {
            return None;
        };
        let half_w = width * 0.5;
        let matches_wall = |other: &Mechanism, want_right: bool| -> bool {
            if let MechanismKind::SideWall {
                is_right,
                x_offset,
                y_min,
                y_max,
                ..
            } = other.kind
            {
                is_right == want_right
                    && (x_offset - half_w).abs() < 2.0
                    && y_origin >= y_min - 1.0
                    && y_origin <= y_max + 1.0
            } else {
                false
            }
        };
        let left = self.mechanisms.iter().find(|o| matches_wall(o, false))?.id;
        let right = self.mechanisms.iter().find(|o| matches_wall(o, true))?.id;
        Some((left, right))
    }

    /// Returns the glue-target quads for `m` on the base card spread.
    ///
    /// Returns an empty list for `FloatingPlane` layers inside a `SideWall` tunnel, because
    /// those layers attach to the side walls instead of the base card.
    pub fn glue_targets_on_spread_for(&self, m: &Mechanism) -> Vec<GlueTarget2D> {
        if self.tunnel_sidewalls_for(m).is_some() {
            return Vec::new();
        }
        m.glue_targets_on_spread(self.card.glue_tab_width_mm)
    }

    /// Generates the flat 2D cut-and-fold pattern piece for `m`, embedding glue-target
    /// footprints of any child mechanisms mounted directly onto `m`'s top deck (or onto
    /// tunnel `SideWall` inner faces) and applying any alpha-extracted die-cut silhouette
    /// contours stored on the document.
    pub fn cut_piece_2d_with_targets(&self, m: &Mechanism) -> CutPiece2D {
        let tab_w = self.card.glue_tab_width_mm;
        let mut piece = m.cut_piece_2d(tab_w);
        match m.kind {
            MechanismKind::ParallelBox {
                y_max,
                depth,
                height,
                ..
            } => {
                // Center fold line M_top on the ParallelBox cut piece sits at x = tab_w + height + depth.
                // Strip Y runs top-down from BACK (y_max -> 0) to FRONT (y_min -> h), matching TopPosY.
                let center_x = tab_w + height + depth;
                for child in &self.mechanisms {
                    if child.parent == Some(m.id) {
                        for mut gt in child.glue_targets_on_spread(tab_w) {
                            for pt in &mut gt.quad {
                                pt.x += center_x;
                                pt.y = y_max - pt.y;
                            }
                            piece.embedded_targets.push(gt);
                        }
                    }
                }
            }
            MechanismKind::GableHouse {
                y_min,
                y_max,
                width,
                wall_height,
                roof_height,
                ..
            } => {
                if let Some(ref prefix) = m.texture_slot {
                    let half_w = width * 0.5;
                    let house_len = (y_max - y_min).max(1.0);
                    let gy0 = house_len + 10.0;
                    let total_h = wall_height + roof_height;
                    let y_eave = gy0 + roof_height;
                    let eave_v = roof_height / total_h.max(1.0);

                    for (idx, suffix) in ["front", "back"].iter().enumerate() {
                        let slot = format!("{prefix}_{suffix}");
                        let Some(contour) = self.contour_for(&slot) else {
                            continue;
                        };
                        if contour.len() < 4 {
                            continue;
                        }
                        let gx = (idx as f64) * (width + 2.0 * tab_w + 12.0) + tab_w;
                        let p_left_eave = Vec2::new(gx, y_eave);
                        let p_right_eave = Vec2::new(gx + width, y_eave);
                        let p_peak = Vec2::new(gx + half_w, gy0);

                        // Remove the 2 generic straight diagonal roof-slope cut segments
                        piece.segments.retain(|seg| {
                            if seg.kind != LineKind::Cut {
                                return true;
                            }
                            let is_right_slope = (seg.a.dist(p_right_eave) < 1e-4 && seg.b.dist(p_peak) < 1e-4)
                                || (seg.b.dist(p_right_eave) < 1e-4 && seg.a.dist(p_peak) < 1e-4);
                            let is_left_slope = (seg.a.dist(p_peak) < 1e-4 && seg.b.dist(p_left_eave) < 1e-4)
                                || (seg.b.dist(p_peak) < 1e-4 && seg.a.dist(p_left_eave) < 1e-4);
                            !(is_right_slope || is_left_slope)
                        });

                        // Extract upper silhouette arc (clockwise from left eave over roof & chimney to right eave)
                        let arc = extract_upper_arc_mm(contour, gx, gy0, width, total_h, eave_v);
                        if arc.len() >= 2 {
                            let mut prev = p_left_eave;
                            for pt in arc {
                                if prev.dist(pt) > 0.2 {
                                    piece.segments.push(Segment2D {
                                        a: prev,
                                        b: pt,
                                        kind: LineKind::Cut,
                                    });
                                    prev = pt;
                                }
                            }
                            if prev.dist(p_right_eave) > 0.2 {
                                piece.segments.push(Segment2D {
                                    a: prev,
                                    b: p_right_eave,
                                    kind: LineKind::Cut,
                                });
                            }
                        }
                    }
                }
            }
            MechanismKind::FloatingPlane { width, height, .. } => {
                let outer_opt = m
                    .texture_slot
                    .as_ref()
                    .and_then(|slot| self.contour_for(slot))
                    .filter(|c| c.len() >= 4);
                let holes = m
                    .texture_slot
                    .as_ref()
                    .map_or(&[][..], |slot| self.holes_for(slot));

                if let Some(contour) = outer_opt {
                    // Replace upper silhouette cut segments (y < height - 1e-3) with exact die-cut contour
                    piece.segments.retain(|seg| {
                        seg.kind != LineKind::Cut
                            || (seg.a.y >= height - 1e-3 && seg.b.y >= height - 1e-3)
                    });
                    let n = contour.len();
                    for i in 0..n {
                        let a = contour[i];
                        let b = contour[(i + 1) % n];
                        let pa = Vec2::new(a.x * width, a.y * height);
                        let pb = Vec2::new(b.x * width, b.y * height);
                        if pa.y < height - 0.5 || pb.y < height - 0.5 {
                            piece.segments.push(Segment2D {
                                a: pa,
                                b: pb,
                                kind: LineKind::Cut,
                            });
                        }
                    }
                }

                // Clip center vertical valley fold so it never crosses empty sky or open cutout holes
                if outer_opt.is_some() || !holes.is_empty() {
                    let half_w = width * 0.5;
                    piece.segments.retain(|seg| {
                        !(seg.kind == LineKind::Valley
                            && (seg.a.x - half_w).abs() < 1e-3
                            && (seg.b.x - half_w).abs() < 1e-3)
                    });
                    let mut spans = if let Some(contour) = outer_opt {
                        vertical_polygon_intervals(0.5, contour, height)
                    } else {
                        vec![(0.0, height)]
                    };
                    for hole in holes {
                        let hole_spans = vertical_polygon_intervals(0.5, hole, height);
                        spans = subtract_intervals(spans, &hole_spans);
                    }
                    for (y0, y1) in spans {
                        let cy0 = y0.clamp(0.0, height);
                        let cy1 = y1.clamp(0.0, height);
                        if cy1 - cy0 >= 0.5 {
                            piece.segments.push(Segment2D {
                                a: Vec2::new(half_w, cy0),
                                b: Vec2::new(half_w, cy1),
                                kind: LineKind::Valley,
                            });
                        }
                    }
                }

                // If framed by matching SideWalls (accordion tunnel book), replace bottom
                // base-card glue flaps with left/right vertical side glue tabs matching the
                // true 3D attachment lines on Tunnelwand L and R.
                if self.tunnel_sidewalls_for(m).is_some() {
                    piece.segments.retain(|seg| seg.a.y <= height + 1e-3 && seg.b.y <= height + 1e-3);
                    for seg in &mut piece.segments {
                        if seg.kind == LineKind::Valley
                            && (seg.a.y - height).abs() < 1e-3
                            && (seg.b.y - height).abs() < 1e-3
                        {
                            seg.kind = LineKind::Cut;
                        }
                        seg.a.x += tab_w;
                        seg.b.x += tab_w;
                    }
                    piece.annotations.retain(|(pos, _)| pos.y <= height + 1e-3);
                    for (pos, _) in &mut piece.annotations {
                        pos.x += tab_w;
                    }
                    piece.glue_tab_fills.clear();
                    piece.width = width + 2.0 * tab_w;
                    piece.height = height;
                    piece.texture_rect = Some((tab_w, 0.0, width, height));

                    let tab_fill = Rgb::new(240, 232, 214);
                    let bridge_fill = Rgb::new(222, 216, 200);
                    let bridge_h = 14.0_f64.min(height * 0.25).max(8.0);

                    for is_right in [false, true] {
                        let (y_top, y_bot, bridge_x_inner) = if let Some(contour) = outer_opt {
                            let edge_ys: Vec<f64> = contour
                                .iter()
                                .filter(|p| if is_right { p.x >= 0.965 } else { p.x <= 0.035 })
                                .map(|p| (p.y * height).clamp(0.0, height))
                                .collect();
                            let (mut emin, mut emax) = (f64::INFINITY, f64::NEG_INFINITY);
                            for &ey in &edge_ys {
                                emin = emin.min(ey);
                                emax = emax.max(ey);
                            }
                            if !edge_ys.is_empty() && emax - emin >= 12.0 {
                                (emin, emax, None)
                            } else {
                                let y0 = (height - bridge_h).max(0.0);
                                let inner_u = contour
                                    .iter()
                                    .filter(|p| p.y * height >= y0 - 4.0)
                                    .map(|p| p.x)
                                    .fold(if is_right { 0.0_f64 } else { 1.0_f64 }, |acc, ux| {
                                        if is_right { acc.max(ux) } else { acc.min(ux) }
                                    });
                                let inner_x = (inner_u * width).clamp(0.0, width);
                                (y0, height, Some(inner_x))
                            }
                        } else {
                            (0.0, height, None)
                        };

                        let fold_x = if is_right { tab_w + width } else { tab_w };
                        let outer_x = if is_right { tab_w + width + tab_w } else { 0.0 };

                        // Optional slim connector bridge for freestanding cutout layers (02/03/04)
                        if let Some(ix) = bridge_x_inner {
                            let ax = tab_w + ix;
                            let gap = (fold_x - ax).abs();
                            if gap > 0.5 {
                                let bx0 = ax.min(fold_x);
                                let bx1 = ax.max(fold_x);
                                piece.glue_tab_fills.push((
                                    [
                                        Vec2::new(bx0, y_top),
                                        Vec2::new(bx1, y_top),
                                        Vec2::new(bx1, y_bot),
                                        Vec2::new(bx0, y_bot),
                                    ],
                                    bridge_fill,
                                ));
                                piece.segments.push(Segment2D {
                                    a: Vec2::new(bx0, y_top),
                                    b: Vec2::new(bx1, y_top),
                                    kind: LineKind::Cut,
                                });
                                piece.segments.push(Segment2D {
                                    a: Vec2::new(bx0, y_bot),
                                    b: Vec2::new(bx1, y_bot),
                                    kind: LineKind::Cut,
                                });
                            }
                        } else {
                            // Trim any vertical outer cut segment that coincides with the new fold hinge
                            piece.segments.retain(|seg| {
                                !(seg.kind == LineKind::Cut
                                    && (seg.a.x - fold_x).abs() < 1.0
                                    && (seg.b.x - fold_x).abs() < 1.0
                                    && seg.a.y.min(seg.b.y) >= y_top - 1.0
                                    && seg.a.y.max(seg.b.y) <= y_bot + 1.0)
                            });
                        }

                        // Vertical Mountain fold hinge + outward side glue tab (glues to SideWall inner face)
                        let tx0 = fold_x.min(outer_x);
                        let tx1 = fold_x.max(outer_x);
                        piece.glue_tab_fills.push((
                            [
                                Vec2::new(tx0, y_top),
                                Vec2::new(tx1, y_top),
                                Vec2::new(tx1, y_bot),
                                Vec2::new(tx0, y_bot),
                            ],
                            tab_fill,
                        ));
                        piece.segments.push(Segment2D {
                            a: Vec2::new(fold_x, y_top),
                            b: Vec2::new(fold_x, y_bot),
                            kind: LineKind::Mountain,
                        });
                        piece.segments.push(Segment2D {
                            a: Vec2::new(fold_x, y_top),
                            b: Vec2::new(outer_x, y_top),
                            kind: LineKind::Cut,
                        });
                        piece.segments.push(Segment2D {
                            a: Vec2::new(outer_x, y_top),
                            b: Vec2::new(outer_x, y_bot),
                            kind: LineKind::Cut,
                        });
                        piece.segments.push(Segment2D {
                            a: Vec2::new(outer_x, y_bot),
                            b: Vec2::new(fold_x, y_bot),
                            kind: LineKind::Cut,
                        });
                        let tag = if is_right { "R" } else { "L" };
                        piece.annotations.push((
                            Vec2::new(f64::midpoint(fold_x, outer_x), f64::midpoint(y_top, y_bot)),
                            format!("{}{tag}", m.id.0),
                        ));
                    }
                }
            }
            MechanismKind::SideWall {
                is_right,
                x_offset,
                y_min,
                y_max,
                height,
            } => {
                let wall_len = (y_max - y_min).max(1.0);
                if let Some(ref slot) = m.texture_slot
                    && let Some(contour) = self.contour_for(slot)
                    && contour.len() >= 4
                {
                    piece.segments.retain(|seg| {
                        seg.kind != LineKind::Cut
                            || (seg.a.y >= height - 1e-3 && seg.b.y >= height - 1e-3)
                    });
                    let count = contour.len();
                    for i in 0..count {
                        let pt_a = contour[i];
                        let pt_b = contour[(i + 1) % count];
                        let pa = Vec2::new(pt_a.x * wall_len, pt_a.y * height);
                        let pb = Vec2::new(pt_b.x * wall_len, pt_b.y * height);
                        if pa.y < height - 0.5 || pb.y < height - 0.5 {
                            piece.segments.push(Segment2D {
                                a: pa,
                                b: pb,
                                kind: LineKind::Cut,
                            });
                        }
                    }
                }

                // Embed vertical glue-target strips for every tunnel FloatingPlane layer attached
                // to this SideWall (coordinates match printed exterior & horizontally mirrored
                // Duplex inner face: Left wall has back at x=0, Right wall has front at x=0).
                let strip_w = tab_w.min(6.5);
                let tag = if is_right { "R" } else { "L" };
                for other in &self.mechanisms {
                    if let MechanismKind::FloatingPlane {
                        y_origin,
                        width,
                        height: layer_h,
                        ..
                    } = other.kind
                        && (x_offset - width * 0.5).abs() < 2.0
                        && y_origin >= y_min - 1.0
                        && y_origin <= y_max + 1.0
                    {
                        let x_line = if is_right {
                            (y_origin - y_min).clamp(0.0, wall_len)
                        } else {
                            (y_max - y_origin).clamp(0.0, wall_len)
                        };
                        let (x0, x1) = if x_line + strip_w <= wall_len + 1e-3 {
                            (x_line, (x_line + strip_w).min(wall_len))
                        } else {
                            ((x_line - strip_w).max(0.0), x_line)
                        };
                        let th = layer_h.clamp(1.0, height);
                        let y0 = (height - th).max(0.0);
                        piece.embedded_targets.push(GlueTarget2D {
                            id: other.id,
                            label: format!("{}{tag}", other.id.0),
                            color: other.color,
                            quad: [
                                Vec2::new(x0, y0),
                                Vec2::new(x1, y0),
                                Vec2::new(x1, height),
                                Vec2::new(x0, height),
                            ],
                        });
                    }
                }
            }
            _ => {}
        }

        // Emit any registered window / hinged-door cutouts and alpha-extracted interior holes
        let mut cutout_segs = Vec::new();
        for tp in &piece.extra_textures {
            for cut in self.cutouts_for(&tp.slot) {
                append_cutout_segments(&mut cutout_segs, cut, tp);
            }
            for hole in self.holes_for(&tp.slot) {
                append_hole_segments(&mut cutout_segs, hole, tp);
            }
        }
        if let Some(ref slot) = piece.texture_slot
            && let Some((tx, ty, tw, th)) = piece.texture_rect
        {
            let tp = TexturePlacement2D {
                slot: slot.clone(),
                x: tx,
                y: ty,
                w: tw,
                h: th,
                rot_quarters: 0,
            };
            for cut in self.cutouts_for(slot) {
                append_cutout_segments(&mut cutout_segs, cut, &tp);
            }
            for hole in self.holes_for(slot) {
                append_hole_segments(&mut cutout_segs, hole, &tp);
            }
        }
        piece.segments.extend(cutout_segs);
        piece
    }

    /// Sweeps opening angles from 10° to 180° (in 10° steps) and detects pairs of mechanisms
    /// whose 3D panels properly cross each other.
    pub fn check_collisions(&self) -> Vec<CollisionFinding> {
        let mut findings = Vec::new();
        let n = self.mechanisms.len();
        if n < 2 {
            return findings;
        }
        for i in 0..n {
            for j in (i + 1)..n {
                let a = &self.mechanisms[i];
                let b = &self.mechanisms[j];
                // Skip direct parent-child pair (grazing hinge contact is expected)
                if a.parent == Some(b.id) || b.parent == Some(a.id) {
                    continue;
                }
                let mut hit_angle: Option<f64> = None;
                for deg in (10..=180).step_by(10) {
                    let theta = f64::from(deg).to_radians();
                    let pa = self.evaluate_mechanism_3d(a, theta);
                    let pb = self.evaluate_mechanism_3d(b, theta);
                    if panels_collide(&pa, &pb) {
                        hit_angle = Some(f64::from(deg));
                        break;
                    }
                }
                if let Some(angle_deg) = hit_angle {
                    findings.push(CollisionFinding {
                        a: a.id,
                        b: b.id,
                        angle_deg,
                        message: format!(
                            "Kollision zwischen \"{}\" und \"{}\" ab ca. {angle_deg:.0}°.",
                            a.name, b.name
                        ),
                    });
                }
            }
        }
        findings
    }

    /// Validates flat-foldability (`theta = 0`), overhang outside closed card edges,
    /// and mechanism parameter bounds.
    pub fn validate(&self) -> Vec<ValidationIssue> {
        let mut issues = Vec::new();
        let w = self.card.page_width_mm;
        let h = self.card.page_height_mm;
        let eps = 0.05;

        for m in &self.mechanisms {
            let pz = self.parent_z_offset(m.id);
            // Validate parent relationship (must exist, be ParallelBox, no self-reference or cycles)
            if let Some(pid) = m.parent {
                if pid == m.id {
                    issues.push(ValidationIssue {
                        mechanism_id: m.id,
                        severity: Severity::Error,
                        message: format!("{}: darf nicht sich selbst als Elternelement haben.", m.name),
                    });
                } else {
                    match self.mechanisms.iter().find(|p| p.id == pid) {
                        None => issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!("{}: referenziertes Elternelement #{} existiert nicht.", m.name, pid.0),
                        }),
                        Some(parent) => {
                            if let MechanismKind::ParallelBox {
                                y_min: py_min,
                                y_max: py_max,
                                depth: p_depth,
                                ..
                            } = parent.kind
                            {
                                // Ensure child footprint sits on the parent's top deck
                                let (cy_min, cy_max, c_half_x) = match m.kind {
                                    MechanismKind::ParallelBox { y_min, y_max, depth, .. } => (y_min, y_max, depth),
                                    MechanismKind::ParallelTent { y_min, y_max, base_offset, .. } => (y_min, y_max, base_offset),
                                    MechanismKind::FloatingPlane { y_origin, width, .. }
                                    | MechanismKind::TunnelFrame { y_origin, width, .. } => (y_origin, y_origin, width * 0.5),
                                    MechanismKind::SideWall { y_min, y_max, x_offset, .. } => (y_min, y_max, x_offset),
                                    MechanismKind::VFold { y_origin, alpha_deg, length, .. } => {
                                        let (sa, ca) = alpha_deg.to_radians().sin_cos();
                                        (y_origin, y_origin + length * ca.max(0.0), length * sa.abs())
                                    }
                                    MechanismKind::AsymmetricVFold { y_origin, alpha_l_deg, alpha_r_deg, length, .. } => {
                                        let (sal, cal) = alpha_l_deg.to_radians().sin_cos();
                                        let (sar, car) = alpha_r_deg.to_radians().sin_cos();
                                        (y_origin, y_origin + length * cal.max(car).max(0.0), length * sal.abs().max(sar.abs()))
                                    }
                                    MechanismKind::GableHouse { y_min, y_max, width, .. } => (y_min, y_max, width * 0.5),
                                };
                                if cy_min < py_min - eps || cy_max > py_max + eps || c_half_x > p_depth + eps {
                                    issues.push(ValidationIssue {
                                        mechanism_id: m.id,
                                        severity: Severity::Warning,
                                        message: format!(
                                            "{}: ragt über das Oberdeck von '{}' hinaus.",
                                            m.name, parent.name
                                        ),
                                    });
                                }
                            } else {
                                issues.push(ValidationIssue {
                                    mechanism_id: m.id,
                                    severity: Severity::Error,
                                    message: format!(
                                        "{}: Elternelement '{}' muss eine Parallel-Box sein.",
                                        m.name, parent.name
                                    ),
                                });
                            }
                            // Detect cycles
                            let mut seen = vec![m.id];
                            let mut cur = Some(pid);
                            while let Some(cid) = cur {
                                if seen.contains(&cid) {
                                    issues.push(ValidationIssue {
                                        mechanism_id: m.id,
                                        severity: Severity::Error,
                                        message: format!("{}: Zyklus in Eltern-Kind-Kette erkannt.", m.name),
                                    });
                                    break;
                                }
                                seen.push(cid);
                                cur = self.mechanisms.iter().find(|p| p.id == cid).and_then(|p| p.parent);
                            }
                        }
                    }
                }
            }

            match m.kind {
                MechanismKind::ParallelBox {
                    y_min,
                    y_max,
                    depth,
                    height,
                } => {
                    if !y_min.is_finite()
                        || !y_max.is_finite()
                        || !depth.is_finite()
                        || !height.is_finite()
                        || y_max <= y_min
                        || depth <= 0.0
                        || height <= 0.0
                    {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!("{}: y_max > y_min sowie Tiefe/Höhe > 0 erforderlich.", m.name),
                        });
                    }
                    if pz + depth + height > w + eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!(
                                "{}: Überstand im zugeklappten Zustand ({:.1} mm > Kartenbreite {:.1} mm).",
                                m.name,
                                pz + depth + height,
                                w
                            ),
                        });
                    }
                    if y_min < -eps || y_max > h + eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!("{}: ragt über obere/untere Kartenkante hinaus.", m.name),
                        });
                    }
                }
                MechanismKind::ParallelTent {
                    y_min,
                    y_max,
                    base_offset,
                    panel_len,
                } => {
                    if !y_min.is_finite()
                        || !y_max.is_finite()
                        || !base_offset.is_finite()
                        || !panel_len.is_finite()
                        || y_max <= y_min
                        || base_offset <= 0.0
                        || panel_len <= 0.0
                    {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!("{}: y_max > y_min sowie base_offset/panel_len > 0 erforderlich.", m.name),
                        });
                    }
                    if panel_len + eps < base_offset {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!(
                                "{}: panel_len ({:.1} mm) < base_offset ({:.1} mm) – reißt bei 180°.",
                                m.name, panel_len, base_offset
                            ),
                        });
                    }
                    if pz + base_offset + panel_len > w + eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!(
                                "{}: Überstand zugeklappt ({:.1} mm > {:.1} mm).",
                                m.name,
                                pz + base_offset + panel_len,
                                w
                            ),
                        });
                    }
                    if y_min < -eps || y_max > h + eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!("{}: ragt über obere/untere Kartenkante hinaus.", m.name),
                        });
                    }
                }
                MechanismKind::VFold {
                    y_origin,
                    alpha_deg,
                    beta_deg,
                    length,
                } => {
                    if !y_origin.is_finite()
                        || !alpha_deg.is_finite()
                        || !beta_deg.is_finite()
                        || !length.is_finite()
                        || length <= 0.0
                        || alpha_deg <= 0.0
                        || alpha_deg >= 90.0
                        || beta_deg <= 0.0
                        || beta_deg >= 90.0
                    {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!(
                                "{}: V-Fold braucht length > 0 und Winkel in (0°, 90°).",
                                m.name
                            ),
                        });
                    } else if beta_deg < alpha_deg - eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!(
                                "{}: beta ({:.1}°) < alpha ({:.1}°) – V-Fold kann nicht auf 180° öffnen.",
                                m.name, beta_deg, alpha_deg
                            ),
                        });
                    }
                    // When closed flat (theta = 0), center fold aligns with Y-Z plane: check overhang
                    let closed = solve_symmetric_vfold(
                        y_origin,
                        alpha_deg.to_radians(),
                        beta_deg.to_radians(),
                        length,
                        0.0,
                    );
                    if pz + closed.center_fold_end.z > w + eps
                        || closed.center_fold_end.y > h + eps
                        || closed.center_fold_end.y < -eps
                        || closed.left_glue_end.y > h + eps
                        || closed.left_glue_end.y < -eps
                    {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!(
                                "{}: ragt im zugeklappten Zustand über den Kartenrand hinaus.",
                                m.name
                            ),
                        });
                    }
                }
                MechanismKind::AsymmetricVFold {
                    y_origin,
                    alpha_l_deg,
                    alpha_r_deg,
                    beta_l_deg,
                    beta_r_deg,
                    length,
                } => {
                    if !y_origin.is_finite()
                        || !alpha_l_deg.is_finite()
                        || !alpha_r_deg.is_finite()
                        || !beta_l_deg.is_finite()
                        || !beta_r_deg.is_finite()
                        || !length.is_finite()
                        || length <= 0.0
                        || alpha_l_deg <= 0.0
                        || alpha_l_deg >= 90.0
                        || alpha_r_deg <= 0.0
                        || alpha_r_deg >= 90.0
                        || beta_l_deg <= 0.0
                        || beta_l_deg >= 90.0
                        || beta_r_deg <= 0.0
                        || beta_r_deg >= 90.0
                    {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!(
                                "{}: Asymm. V-Fold braucht length > 0 und Winkel in (0°, 90°).",
                                m.name
                            ),
                        });
                    }
                    let check_open = solve_asymmetric_vfold(
                        y_origin,
                        alpha_l_deg.to_radians(),
                        alpha_r_deg.to_radians(),
                        beta_l_deg.to_radians(),
                        beta_r_deg.to_radians(),
                        length,
                        std::f64::consts::PI,
                    );
                    if !check_open.valid {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!(
                                "{}: Winkelkombination öffnet nicht sauber auf 180°.",
                                m.name
                            ),
                        });
                    }
                    let check_closed = solve_asymmetric_vfold(
                        y_origin,
                        alpha_l_deg.to_radians(),
                        alpha_r_deg.to_radians(),
                        beta_l_deg.to_radians(),
                        beta_r_deg.to_radians(),
                        length,
                        0.0,
                    );
                    if !check_closed.valid {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!(
                                "{}: nicht flach faltbar bei 0° (Kawasaki-Bedingung α_L+β_L = α_R+β_R verletzt).",
                                m.name
                            ),
                        });
                    }
                    if pz + check_closed.center_fold_end.z > w + eps
                        || check_closed.center_fold_end.y > h + eps
                        || check_closed.center_fold_end.y < -eps
                        || check_closed.left_glue_end.y > h + eps
                        || check_closed.right_glue_end.y > h + eps
                    {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!(
                                "{}: ragt im zugeklappten Zustand über den Kartenrand hinaus.",
                                m.name
                            ),
                        });
                    }
                }
                MechanismKind::FloatingPlane {
                    y_origin,
                    width,
                    height,
                    ..
                }
                | MechanismKind::TunnelFrame {
                    y_origin,
                    width,
                    height,
                    ..
                } => {
                    let half_w = width * 0.5;
                    if !y_origin.is_finite()
                        || !width.is_finite()
                        || !height.is_finite()
                        || width <= 1.0
                        || height <= 1.0
                    {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!("{}: Breite und Höhe müssen > 1 mm sein.", m.name),
                        });
                    }
                    // When closed flat (theta = 0), panel extends to z = half_w + height and y = y_origin + half_w
                    let closed_reach = pz + half_w + height;
                    if closed_reach > w + eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!(
                                "{}: Überstand zugeklappt ({closed_reach:.1} mm > Kartenbreite {w:.1} mm).",
                                m.name
                            ),
                        });
                    }
                    if y_origin < -eps || y_origin + half_w > h + eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!("{}: ragt zugeklappt über obere/untere Kartenkante hinaus.", m.name),
                        });
                    }
                }
                MechanismKind::SideWall {
                    x_offset,
                    y_min,
                    y_max,
                    height,
                    ..
                } => {
                    if !x_offset.is_finite()
                        || !y_min.is_finite()
                        || !y_max.is_finite()
                        || !height.is_finite()
                        || y_max <= y_min
                        || height <= 1.0
                        || x_offset < 0.0
                    {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!("{}: y_max > y_min, x_offset >= 0 und height > 1 mm erforderlich.", m.name),
                        });
                    }
                    if pz + x_offset + height > w + eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!(
                                "{}: Überstand zugeklappt ({:.1} mm > Kartenbreite {:.1} mm).",
                                m.name,
                                pz + x_offset + height,
                                w
                            ),
                        });
                    }
                    if y_min < -eps || y_max > h + eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!("{}: ragt über obere/untere Kartenkante hinaus.", m.name),
                        });
                    }
                }
                MechanismKind::GableHouse {
                    y_min,
                    y_max,
                    width,
                    wall_height,
                    roof_height,
                    eaves_overhang,
                } => {
                    let half_w = width * 0.5;
                    let ov = eaves_overhang.max(0.0);
                    let l_roof = half_w.hypot(roof_height);
                    if !y_min.is_finite()
                        || !y_max.is_finite()
                        || !width.is_finite()
                        || !wall_height.is_finite()
                        || !roof_height.is_finite()
                        || !eaves_overhang.is_finite()
                        || y_max <= y_min
                        || width <= 2.0
                        || wall_height <= 1.0
                        || roof_height <= 1.0
                        || eaves_overhang < 0.0
                    {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Error,
                            message: format!("{}: ungültige Hausabmessungen.", m.name),
                        });
                    }
                    let closed_reach = pz + half_w + wall_height + l_roof + ov;
                    if closed_reach > w + eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!(
                                "{}: Überstand zugeklappt ({closed_reach:.1} mm > Kartenbreite {w:.1} mm).",
                                m.name
                            ),
                        });
                    }
                    if y_min - ov < -eps || y_max + half_w.max(ov) > h + eps {
                        issues.push(ValidationIssue {
                            mechanism_id: m.id,
                            severity: Severity::Warning,
                            message: format!("{}: ragt zugeklappt über obere/untere Kartenkante hinaus.", m.name),
                        });
                    }
                }
            }
        }
        issues
    }
}

fn panel_triangles(p: &Panel3D) -> Vec<[Vec3; 3]> {
    let mut tris = Vec::new();
    if p.vertices.len() >= 3 {
        for i in 1..(p.vertices.len() - 1) {
            tris.push([p.vertices[0], p.vertices[i], p.vertices[i + 1]]);
        }
    }
    tris
}

fn panels_collide(a: &[Panel3D], b: &[Panel3D]) -> bool {
    for pa in a {
        let ta = panel_triangles(pa);
        for pb in b {
            let tb = panel_triangles(pb);
            for &tri_a in &ta {
                for &tri_b in &tb {
                    if triangles_intersect(tri_a, tri_b, 0.1) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Sutherland-Hodgman clip of a 2D UV polygon against the vertical line `u = split_u`.
fn clip_poly_u(poly: &[(f64, f64)], split_u: f64, keep_left: bool) -> Vec<(f64, f64)> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    let inside = |u: f64| if keep_left { u <= split_u + 1e-9 } else { u >= split_u - 1e-9 };
    let mut out = Vec::new();
    for i in 0..n {
        let cur = poly[i];
        let prev = poly[(i + n - 1) % n];
        let cur_in = inside(cur.0);
        let prev_in = inside(prev.0);
        if cur_in != prev_in && (cur.0 - prev.0).abs() > 1e-12 {
            let t = (split_u - prev.0) / (cur.0 - prev.0);
            out.push((split_u, prev.1 + t * (cur.1 - prev.1)));
        }
        if cur_in {
            out.push(cur);
        }
    }
    // Remove duplicate consecutive vertices
    let mut dedup: Vec<(f64, f64)> = Vec::with_capacity(out.len());
    for pt in out {
        if dedup
            .last()
            .is_none_or(|last| (last.0 - pt.0).abs() > 1e-6 || (last.1 - pt.1).abs() > 1e-6)
        {
            dedup.push(pt);
        }
    }
    if dedup.len() >= 2
        && (dedup[0].0 - dedup[dedup.len() - 1].0).abs() <= 1e-6
        && (dedup[0].1 - dedup[dedup.len() - 1].1).abs() <= 1e-6
    {
        dedup.pop();
    }
    dedup
}

/// Ear-clipping triangulation for a simple 2D polygon (works for concave silhouettes).
fn triangulate_uv(poly: &[(f64, f64)]) -> Vec<[(f64, f64); 3]> {
    let mut rem: Vec<(f64, f64)> = poly.to_vec();
    if rem.len() < 3 {
        return Vec::new();
    }
    // Ensure counter-clockwise winding
    let area2: f64 = (0..rem.len())
        .map(|i| {
            let a = rem[i];
            let b = rem[(i + 1) % rem.len()];
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    if area2 < 0.0 {
        rem.reverse();
    }
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let in_tri = |p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)| -> bool {
        cross(a, b, p) >= -1e-9 && cross(b, c, p) >= -1e-9 && cross(c, a, p) >= -1e-9
    };

    let mut tris = Vec::new();
    let mut guard = 0usize;
    while rem.len() > 3 && guard < 200 {
        guard += 1;
        let len = rem.len();
        let mut clipped = false;
        for i in 0..len {
            let a = rem[(i + len - 1) % len];
            let b = rem[i];
            let c = rem[(i + 1) % len];
            if cross(a, b, c) <= 1e-9 {
                continue;
            }
            let any_inside = (0..len).any(|k| {
                k != (i + len - 1) % len
                    && k != i
                    && k != (i + 1) % len
                    && in_tri(rem[k], a, b, c)
            });
            if !any_inside {
                tris.push([a, b, c]);
                rem.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if rem.len() == 3 {
        tris.push([rem[0], rem[1], rem[2]]);
    }
    tris
}

/// Extracts the upper roof/chimney silhouette arc from a closed UV contour loop,
/// walking from the left eave (`u ~ 0, v ~ eave_v`) over the top to the right eave (`u ~ 1, v ~ eave_v`),
/// mapped into millimeters inside `(gx, gy0, width, total_h)`.
fn extract_upper_arc_mm(
    contour: &[Vec2],
    gx: f64,
    gy0: f64,
    width: f64,
    total_h: f64,
    eave_v: f64,
) -> Vec<Vec2> {
    let n = contour.len();
    if n < 3 {
        return Vec::new();
    }
    let left_target = Vec2::new(0.0, eave_v);
    let right_target = Vec2::new(1.0, eave_v);

    let mut idx_left = 0usize;
    let mut best_l = f64::INFINITY;
    let mut idx_right = 0usize;
    let mut best_r = f64::INFINITY;

    for (i, &p) in contour.iter().enumerate() {
        let dl = p.dist(left_target) + if p.x > 0.55 { 10.0 } else { 0.0 };
        if dl < best_l {
            best_l = dl;
            idx_left = i;
        }
        let dr = p.dist(right_target) + if p.x < 0.45 { 10.0 } else { 0.0 };
        if dr < best_r {
            best_r = dr;
            idx_right = i;
        }
    }

    if idx_left == idx_right {
        return Vec::new();
    }

    // Collect both candidate arcs (forward and backward) and pick the one reaching higher (smaller v).
    let mut fwd = Vec::new();
    let mut cur = idx_left;
    loop {
        fwd.push(contour[cur]);
        if cur == idx_right || fwd.len() > n {
            break;
        }
        cur = (cur + 1) % n;
    }

    let mut bwd = Vec::new();
    cur = idx_left;
    loop {
        bwd.push(contour[cur]);
        if cur == idx_right || bwd.len() > n {
            break;
        }
        cur = (cur + n - 1) % n;
    }

    let fwd_min_v = fwd.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let bwd_min_v = bwd.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let chosen = if fwd_min_v <= bwd_min_v { fwd } else { bwd };

    chosen
        .into_iter()
        .map(|p| Vec2::new(gx + p.x * width, gy0 + p.y * total_h))
        .collect()
}

/// Maps a normalized UV point `(u, v)` into local mm coordinates inside a `TexturePlacement2D`
/// (accounting for `rot_quarters` clockwise quarter-turns).
pub fn uv_to_placement_mm(u: f64, v: f64, tp: &TexturePlacement2D) -> Vec2 {
    let (rx, ry) = match tp.rot_quarters % 4 {
        1 => (1.0 - v, u),
        2 => (1.0 - u, 1.0 - v),
        3 => (v, 1.0 - u),
        _ => (u, v),
    };
    Vec2::new(tp.x + rx * tp.w, tp.y + ry * tp.h)
}

/// Inverse of [`uv_to_placement_mm`]: maps local mm coordinates inside a `TexturePlacement2D`
/// back into normalized `[0..=1]` top-down UV coordinates (accounting for `rot_quarters`).
pub fn placement_mm_to_uv(pos: Vec2, tp: &TexturePlacement2D) -> Vec2 {
    let rx = (pos.x - tp.x) / tp.w.max(1e-9);
    let ry = (pos.y - tp.y) / tp.h.max(1e-9);
    let (u, v) = match tp.rot_quarters % 4 {
        1 => (ry, 1.0 - rx),
        2 => (1.0 - rx, 1.0 - ry),
        3 => (1.0 - ry, rx),
        _ => (rx, ry),
    };
    Vec2::new(u.clamp(0.0, 1.0), v.clamp(0.0, 1.0))
}

/// Emits cut (and optional left-hinge Mountain fold) segments for an interior window or door cutout.
fn append_cutout_segments(
    out: &mut Vec<Segment2D>,
    cut: &PanelCutout,
    tp: &TexturePlacement2D,
) {
    let left_kind = if cut.hinged_left {
        LineKind::Mountain
    } else {
        LineKind::Cut
    };
    let u_mid = f64::midpoint(cut.u0, cut.u1);
    let half_du = (cut.u1 - cut.u0).abs() * 0.5;
    let arch_h = if cut.arched {
        half_du.min((cut.v1 - cut.v0).abs() * 0.45)
    } else {
        0.0
    };
    let v_spring = cut.v0 + arch_h;

    let south_west = uv_to_placement_mm(cut.u0, cut.v1, tp);
    let south_east = uv_to_placement_mm(cut.u1, cut.v1, tp);
    let north_west = uv_to_placement_mm(cut.u0, v_spring, tp);
    let north_east = uv_to_placement_mm(cut.u1, v_spring, tp);

    // Bottom, right, and left edges
    out.push(Segment2D { a: south_west, b: south_east, kind: LineKind::Cut });
    out.push(Segment2D { a: south_east, b: north_east, kind: LineKind::Cut });
    out.push(Segment2D { a: north_west, b: south_west, kind: left_kind });

    // Top edge: straight or 8-segment semicircular arch
    if cut.arched && arch_h > 1e-4 {
        let steps = 8usize;
        let mut prev = north_east;
        for step in 1..=steps {
            let ang = (step as f64) * std::f64::consts::PI / (steps as f64);
            let u = u_mid + half_du * ang.cos();
            let v = v_spring - arch_h * ang.sin();
            let cur = uv_to_placement_mm(u, v, tp);
            out.push(Segment2D { a: prev, b: cur, kind: LineKind::Cut });
            prev = cur;
        }
    } else {
        out.push(Segment2D { a: north_east, b: north_west, kind: LineKind::Cut });
    }
}

/// Computes clamped `(inset_x, win_bot, win_top_z, arch_ry)` in mm for a [`MechanismKind::TunnelFrame`].
fn tunnel_frame_metrics(
    width: f64,
    height: f64,
    window_inset_x: f64,
    window_bottom: f64,
    window_top: f64,
    arched: bool,
) -> (f64, f64, f64, f64) {
    let safe_w = width.max(6.0);
    let safe_h = height.max(8.0);
    let half_w = safe_w * 0.5;
    let inset_x = window_inset_x.clamp(2.0, (half_w - 2.0).max(2.0));
    let win_bot = window_bottom.clamp(0.0, (safe_h - 6.0).max(0.0));
    let win_top_z = (safe_h - window_top.max(2.0)).clamp((win_bot + 4.0).min(safe_h - 2.0), safe_h - 2.0);
    let win_h = (win_top_z - win_bot).max(1.0);
    let arch_ry = if arched {
        (half_w - inset_x).max(0.0).min((win_h - 1.0).max(0.0))
    } else {
        0.0
    };
    (inset_x, win_bot, win_top_z, arch_ry)
}

/// Emits a closed interior `LineKind::Cut` contour loop from normalized top-down UV coordinates.
fn append_hole_segments(
    out: &mut Vec<Segment2D>,
    hole_uv: &[Vec2],
    tp: &TexturePlacement2D,
) {
    let n = hole_uv.len();
    if n < 3 {
        return;
    }
    for i in 0..n {
        let a = uv_to_placement_mm(hole_uv[i].x, hole_uv[i].y, tp);
        let b = uv_to_placement_mm(hole_uv[(i + 1) % n].x, hole_uv[(i + 1) % n].y, tp);
        out.push(Segment2D {
            a,
            b,
            kind: LineKind::Cut,
        });
    }
}

/// Computes the vertical `y` intervals (in mm) where the vertical line `u = u_line` lies inside
/// a closed UV polygon using the half-open even-odd crossing rule.
fn vertical_polygon_intervals(u_line: f64, poly_uv: &[Vec2], height_mm: f64) -> Vec<(f64, f64)> {
    let n = poly_uv.len();
    if n < 3 {
        return Vec::new();
    }
    let mut ys = Vec::new();
    for i in 0..n {
        let a = poly_uv[i];
        let b = poly_uv[(i + 1) % n];
        let crosses = (a.x <= u_line && u_line < b.x) || (b.x <= u_line && u_line < a.x);
        if crosses {
            let t = (u_line - a.x) / (b.x - a.x);
            ys.push((a.y + t * (b.y - a.y)) * height_mm);
        }
    }
    ys.sort_by(f64::total_cmp);
    let mut spans = Vec::new();
    let mut idx = 0;
    while idx + 1 < ys.len() {
        let y0 = ys[idx];
        let y1 = ys[idx + 1];
        if y1 > y0 + 1e-4 {
            spans.push((y0, y1));
        }
        idx += 2;
    }
    spans
}

/// Subtracts sorted disjoint intervals `cuts` from `base`.
fn subtract_intervals(mut base: Vec<(f64, f64)>, cuts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    for &(c0, c1) in cuts {
        let mut next = Vec::with_capacity(base.len());
        for (b0, b1) in base {
            if c1 <= b0 || c0 >= b1 {
                next.push((b0, b1));
            } else {
                if c0 > b0 {
                    next.push((b0, c0));
                }
                if c1 < b1 {
                    next.push((c1, b1));
                }
            }
        }
        base = next;
    }
    base
}

/// Undo/Redo command engine mirroring FoldCraft's engine-first architecture.
#[derive(Debug, Clone)]
pub enum Command {
    AddMechanism {
        name: String,
        color: Rgb,
        kind: MechanismKind,
    },
    AddChildMechanism {
        name: String,
        color: Rgb,
        parent: Option<MechanismId>,
        kind: MechanismKind,
    },
    RemoveMechanism {
        id: MechanismId,
    },
    AddCutout {
        cutout: PanelCutout,
    },
    UpdateCutout {
        index: usize,
        cutout: PanelCutout,
    },
    RemoveCutout {
        index: usize,
    },
}

#[derive(Debug)]
pub struct CommandEngine {
    pub doc: Document,
    undo_stack: Vec<Document>,
    redo_stack: Vec<Document>,
}

impl CommandEngine {
    pub fn new(doc: Document) -> Self {
        Self {
            doc,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn execute(&mut self, cmd: Command) {
        self.undo_stack.push(self.doc.clone());
        self.redo_stack.clear();
        match cmd {
            Command::AddMechanism { name, color, kind } => {
                self.doc.add_mechanism(name, color, kind);
            }
            Command::AddChildMechanism {
                name,
                color,
                parent,
                kind,
            } => {
                self.doc.add_child_mechanism(name, color, parent, kind);
            }
            Command::RemoveMechanism { id } => {
                self.doc.remove_mechanism(id);
            }
            Command::AddCutout { cutout } => {
                self.doc.add_cutout(cutout);
            }
            Command::UpdateCutout { index, cutout } => {
                self.doc.update_cutout(index, cutout);
            }
            Command::RemoveCutout { index } => {
                self.doc.remove_cutout(index);
            }
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.doc, prev);
        self.redo_stack.push(current);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.doc, next);
        self.undo_stack.push(current);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_stage_card_is_valid_with_no_errors() {
        let doc = Document::sample_stage_card();
        let issues = doc.validate();
        assert!(
            issues.is_empty(),
            "unexpected validation issues: {issues:?}"
        );
    }

    #[test]
    fn overhang_and_bad_vfold_are_detected() {
        let mut doc = Document::new("Test", CardSpec::default());
        doc.add_mechanism(
            "Zu breit",
            Rgb::new(200, 50, 50),
            MechanismKind::ParallelBox {
                y_min: 10.0,
                y_max: 50.0,
                depth: 100.0,
                height: 80.0,
            },
        );
        doc.add_mechanism(
            "Klemmt",
            Rgb::new(200, 50, 50),
            MechanismKind::VFold {
                y_origin: 60.0,
                alpha_deg: 50.0,
                beta_deg: 30.0,
                length: 40.0,
            },
        );
        let issues = doc.validate();
        assert!(issues.iter().any(|i| i.severity == Severity::Warning));
        assert!(issues.iter().any(|i| i.severity == Severity::Error));
    }

    #[test]
    fn command_engine_undo_redo() {
        let mut engine = CommandEngine::new(Document::sample_stage_card());
        let initial = engine.doc.mechanisms.len();
        engine.execute(Command::AddMechanism {
            name: "Extra".to_string(),
            color: Rgb::new(100, 100, 100),
            kind: MechanismKind::ParallelBox {
                y_min: 10.0,
                y_max: 30.0,
                depth: 20.0,
                height: 20.0,
            },
        });
        assert_eq!(engine.doc.mechanisms.len(), initial + 1);
        assert!(engine.undo());
        assert_eq!(engine.doc.mechanisms.len(), initial);
        assert!(engine.redo());
        assert_eq!(engine.doc.mechanisms.len(), initial + 1);
    }

    #[test]
    fn nested_child_inherits_parent_height() {
        let doc = Document::sample_stage_card();
        let roof = doc
            .mechanisms
            .iter()
            .find(|m| m.parent.is_some())
            .expect("sample card should include a nested child");
        let z_off = doc.parent_z_offset(roof.id);
        assert!(
            (z_off - (46.0 + doc.card.paper_thickness_mm)).abs() < 1e-6,
            "unexpected parent z offset: {z_off}"
        );
    }

    #[test]
    fn collision_sweep_detects_overlapping_boxes() {
        let mut doc = Document::new("Collision", CardSpec::default());
        doc.add_mechanism(
            "Box A",
            Rgb::new(76, 132, 200),
            MechanismKind::ParallelBox {
                y_min: 30.0,
                y_max: 90.0,
                depth: 30.0,
                height: 40.0,
            },
        );
        doc.add_mechanism(
            "Box B",
            Rgb::new(224, 122, 95),
            MechanismKind::ParallelBox {
                y_min: 40.0,
                y_max: 80.0,
                depth: 20.0,
                height: 55.0,
            },
        );
        let hits = doc.check_collisions();
        assert!(!hits.is_empty(), "overlapping boxes should collide");
    }

    #[test]
    fn embedded_child_targets_sit_on_parent_deck() {
        let doc = Document::sample_stage_card();
        let stage = &doc.mechanisms[0];
        let piece = doc.cut_piece_2d_with_targets(stage);
        assert_eq!(
            piece.embedded_targets.len(),
            2,
            "nested roof tent should place left and right glue targets on stage cut piece"
        );
        for gt in &piece.embedded_targets {
            for pt in &gt.quad {
                assert!(pt.x >= 0.0 && pt.x <= piece.width);
                assert!(pt.y >= 0.0 && pt.y <= piece.height);
            }
        }
    }

    #[test]
    fn all_silhouettes_clip_and_triangulate_cleanly() {
        for kind in SilhouetteKind::ALL {
            let poly = kind.polygon_uv();
            let left = clip_poly_u(&poly, 0.5, true);
            let right = clip_poly_u(&poly, 0.5, false);
            assert!(left.len() >= 3, "{kind:?} left half degenerate");
            assert!(right.len() >= 3, "{kind:?} right half degenerate");
            assert!(!triangulate_uv(&left).is_empty(), "{kind:?} left tris empty");
            assert!(!triangulate_uv(&right).is_empty(), "{kind:?} right tris empty");
        }
    }

    #[test]
    fn floating_plane_folds_rigidly_and_connects_to_side_walls() {
        let mut doc = Document::new("House", CardSpec::default());
        doc.add_mechanism(
            "Front",
            Rgb::new(200, 180, 150),
            MechanismKind::FloatingPlane {
                y_origin: 42.0,
                width: 104.0,
                height: 88.0,
                depth: 28.0,
                silhouette: SilhouetteKind::Rect,
            },
        );
        doc.add_mechanism(
            "Left",
            Rgb::new(200, 180, 150),
            MechanismKind::SideWall {
                is_right: false,
                x_offset: 52.0,
                y_min: 42.0,
                y_max: 120.0,
                height: 88.0,
            },
        );

        doc.add_mechanism(
            "Right",
            Rgb::new(200, 180, 150),
            MechanismKind::SideWall {
                is_right: true,
                x_offset: 52.0,
                y_min: 42.0,
                y_max: 120.0,
                height: 88.0,
            },
        );

        for deg in (0..=180).step_by(15) {
            let theta = f64::from(deg).to_radians();
            let front_panels = doc.evaluate_mechanism_3d(&doc.mechanisms[0], theta);
            let left_panels = doc.evaluate_mechanism_3d(&doc.mechanisms[1], theta);
            let sw_front_bot = left_panels[0].vertices[0];
            let has_matching_corner = front_panels
                .iter()
                .flat_map(|p| p.vertices.iter())
                .any(|v| v.dist(sw_front_bot) < 1e-6);
            assert!(has_matching_corner, "Front and SideWall detached at {deg}°");
        }

        // Tunnel layer must attach to SideWalls (no base-card glue target), with side glue tabs
        // on the FloatingPlane and matching embedded target strips on both SideWalls.
        assert!(doc.tunnel_sidewalls_for(&doc.mechanisms[0]).is_some());
        assert_eq!(doc.glue_targets_on_spread_for(&doc.mechanisms[0]).len(), 0);
        assert_eq!(doc.glue_targets_on_spread_for(&doc.mechanisms[1]).len(), 1);
        assert_eq!(doc.glue_targets_on_spread_for(&doc.mechanisms[2]).len(), 1);

        let front_piece = doc.cut_piece_2d_with_targets(&doc.mechanisms[0]);
        assert!((front_piece.width - (104.0 + 16.0)).abs() < 1e-3);
        assert!((front_piece.height - 88.0).abs() < 1e-3);
        let tab_labels: Vec<&str> = front_piece
            .annotations
            .iter()
            .map(|(_, t)| t.as_str())
            .collect();
        assert!(tab_labels.contains(&"1L") && tab_labels.contains(&"1R"));

        let left_piece = doc.cut_piece_2d_with_targets(&doc.mechanisms[1]);
        let right_piece = doc.cut_piece_2d_with_targets(&doc.mechanisms[2]);
        assert_eq!(left_piece.embedded_targets.len(), 1);
        assert_eq!(left_piece.embedded_targets[0].label, "1L");
        assert_eq!(right_piece.embedded_targets.len(), 1);
        assert_eq!(right_piece.embedded_targets[0].label, "1R");
    }

    #[test]
    fn gable_house_preserves_roof_slope_and_folds_flat() {
        let mut doc = Document::new("GableTest", CardSpec::default());
        let width = 70.0_f64;
        let wall_height = 42.0_f64;
        let roof_height = 34.0_f64;
        let eaves_overhang = 5.0_f64;
        doc.add_mechanism(
            "Haus",
            Rgb::new(220, 200, 175),
            MechanismKind::GableHouse {
                y_min: 48.0,
                y_max: 122.0,
                width,
                wall_height,
                roof_height,
                eaves_overhang,
            },
        );

        let issues = doc.validate();
        assert!(
            issues.is_empty(),
            "default GableHouse should validate cleanly: {issues:?}"
        );

        let expected_slope = (width * 0.5).hypot(roof_height) + eaves_overhang;
        for deg in (0..=180).step_by(15) {
            let theta = f64::from(deg).to_radians();
            let panels = doc.evaluate_mechanism_3d(&doc.mechanisms[0], theta);
            assert_eq!(panels.len(), 8, "GableHouse should produce 8 panels");

            // Roof L is panel index 6: [front_eave_ov, back_eave_ov, back_ridge_ov, front_ridge_ov]
            let roof_l = &panels[6];
            let slope_len = roof_l.vertices[0].dist(roof_l.vertices[3]);
            assert!(
                (slope_len - expected_slope).abs() < 1e-6,
                "roof slope length changed at {deg}°: got {slope_len}, expected {expected_slope}"
            );

            if deg == 0 {
                for p in &panels {
                    for v in &p.vertices {
                        assert!(
                            v.x.abs() < 1e-9,
                            "vertex not flat at 0° in {}: x={}",
                            p.label,
                            v.x
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn gable_house_applies_custom_die_cut_contour() {
        let mut doc = Document::new("ContourTest", CardSpec::default());
        let id = doc.add_mechanism(
            "Haus",
            Rgb::new(220, 200, 175),
            MechanismKind::GableHouse {
                y_min: 50.0,
                y_max: 110.0,
                width: 66.0,
                wall_height: 36.0,
                roof_height: 38.0,
                eaves_overhang: 3.5,
            },
        );
        doc.set_mechanism_texture(id, "house");
        // Synthetic contour with a chimney peak at (0.68, 0.0)
        doc.set_contour(
            "house_front",
            vec![
                Vec2::new(0.0, 0.99),
                Vec2::new(0.0, 0.50),
                Vec2::new(0.50, 0.05),
                Vec2::new(0.62, 0.14),
                Vec2::new(0.62, 0.00),
                Vec2::new(0.72, 0.00),
                Vec2::new(0.72, 0.22),
                Vec2::new(1.0, 0.50),
                Vec2::new(1.0, 0.99),
            ],
        );
        let piece = doc.cut_piece_2d_with_targets(&doc.mechanisms[0]);
        let cut_count = piece
            .segments
            .iter()
            .filter(|s| s.kind == LineKind::Cut)
            .count();
        assert!(
            cut_count > 22,
            "expected custom die-cut contour segments to replace straight roof slopes (cut_count={cut_count})"
        );
    }

    #[test]
    fn placement_mm_to_uv_inverts_all_rotations() {
        for rot in 0..4u8 {
            let tp = TexturePlacement2D {
                slot: "panel".to_string(),
                x: 12.5,
                y: 28.0,
                w: 42.0,
                h: 64.0,
                rot_quarters: rot,
            };
            for (u, v) in [(0.15, 0.25), (0.72, 0.81), (0.5, 0.12)] {
                let mm = uv_to_placement_mm(u, v, &tp);
                let inv = placement_mm_to_uv(mm, &tp);
                assert!(
                    (inv.x - u).abs() < 1e-9 && (inv.y - v).abs() < 1e-9,
                    "rot={rot}: expected ({u}, {v}), got ({}, {})",
                    inv.x,
                    inv.y
                );
            }
        }
    }

    #[test]
    fn cutout_commands_support_undo_and_redo() {
        let mut engine = CommandEngine::new(Document::sample_stage_card());
        let cut = PanelCutout {
            slot: "slice_1".to_string(),
            u0: 0.2,
            v0: 0.3,
            u1: 0.45,
            v1: 0.7,
            arched: true,
            hinged_left: true,
            label: "Tür 1".to_string(),
        };
        engine.execute(Command::AddCutout { cutout: cut.clone() });
        assert_eq!(engine.doc.cutouts.len(), 1);
        assert_eq!(engine.doc.cutouts[0].label, "Tür 1");

        let mut updated = cut.clone();
        updated.arched = false;
        updated.label = "Fenster 1".to_string();
        engine.execute(Command::UpdateCutout {
            index: 0,
            cutout: updated,
        });
        assert!(!engine.doc.cutouts[0].arched);
        assert_eq!(engine.doc.cutouts[0].label, "Fenster 1");

        engine.execute(Command::RemoveCutout { index: 0 });
        assert_eq!(engine.doc.cutouts, []);

        assert!(engine.undo());
        assert_eq!(engine.doc.cutouts.len(), 1);
        assert_eq!(engine.doc.cutouts[0].label, "Fenster 1");

        assert!(engine.undo());
        assert_eq!(engine.doc.cutouts[0].label, "Tür 1");
        assert!(engine.doc.cutouts[0].arched);

        assert!(engine.undo());
        assert_eq!(engine.doc.cutouts, []);

        assert!(engine.redo());
        assert_eq!(engine.doc.cutouts.len(), 1);
    }

    #[test]
    fn vfold_glue_tabs_and_targets_point_outward() {
        let m = Mechanism {
            id: MechanismId(1),
            parent: None,
            color: Rgb::new(200, 120, 80),
            name: "V".to_string(),
            kind: MechanismKind::VFold {
                y_origin: 40.0,
                alpha_deg: 35.0,
                beta_deg: 55.0,
                length: 50.0,
            },
            texture_slot: None,
        };
        let targets = m.glue_targets_on_spread(8.0);
        assert_eq!(targets.len(), 2);
        // Left glue target outer vertices must sit on the -X side of the spine
        assert!(targets[0].quad[2].x < 0.0 && targets[0].quad[3].x < 0.0);
        // Right glue target outer vertices must sit on the +X side of the spine
        assert!(targets[1].quad[2].x > 0.0 && targets[1].quad[3].x > 0.0);

        let piece = m.cut_piece_2d(8.0);
        assert_eq!(piece.glue_tab_fills.len(), 2);
        let l_center = (piece.glue_tab_fills[0].0[1] + piece.glue_tab_fills[0].0[2]) * 0.5;
        let r_center = (piece.glue_tab_fills[1].0[1] + piece.glue_tab_fills[1].0[2]) * 0.5;
        // Left tab must be strictly left of apex, right tab strictly right of apex
        let apex = piece.glue_tab_fills[0].0[0];
        assert!(l_center.x < apex.x, "left tab must point outward");
        assert!(r_center.x > apex.x, "right tab must point outward");
    }

    #[test]
    fn fold_directions_and_gable_house_orientation_match_3d() {
        let box_m = Mechanism {
            id: MechanismId(1),
            parent: None,
            color: Rgb::new(80, 120, 200),
            name: "Box".to_string(),
            kind: MechanismKind::ParallelBox {
                y_min: 50.0,
                y_max: 110.0,
                depth: 25.0,
                height: 30.0,
            },
            texture_slot: None,
        };
        let bp = box_m.cut_piece_2d(8.0);
        let x3 = 8.0 + 30.0 + 25.0;
        let center_fold = bp
            .segments
            .iter()
            .find(|s| (s.a.x - x3).abs() < 1e-6 && (s.b.x - x3).abs() < 1e-6)
            .expect("box center fold");
        assert_eq!(center_fold.kind, LineKind::Valley);

        let mut doc = Document::new("House", CardSpec::default());
        let hid = doc.add_mechanism(
            "Haus",
            Rgb::new(200, 160, 120),
            MechanismKind::GableHouse {
                y_min: 60.0,
                y_max: 120.0,
                width: 60.0,
                wall_height: 30.0,
                roof_height: 25.0,
                eaves_overhang: 3.0,
            },
        );
        doc.set_mechanism_texture(hid, "h");
        let panels = doc.mechanisms[0].evaluate_3d(std::f64::consts::PI);
        let wand_l = panels.iter().find(|p| p.label.ends_with("Wand L")).expect("Wand L");
        // Front edge (index 0) matches OrthoView::LeftNegX u=1.0; back edge (index 1) u=0.0
        assert!((wand_l.uvs[0].x - 1.0).abs() < 1e-9);
        assert!(wand_l.uvs[1].x.abs() < 1e-9);

        let hp = doc.mechanisms[0].cut_piece_2d(8.0);
        let rl = hp.annotations.iter().find(|(_, t)| t == "RL").expect("RL");
        let fl = hp.annotations.iter().find(|(_, t)| t == "FL").expect("FL");
        assert!(rl.0.y < fl.0.y, "RL (BACK) must sit above FL (FRONT) on rotated strip");
        assert!(hp.annotations.iter().any(|(_, t)| t == "FRONT (TAL)"));
        assert!(hp.annotations.iter().any(|(_, t)| t == "RÜCK (BERG)"));
        assert!(hp.annotations.iter().any(|(_, t)| t == "INNENRAUM (TAL)"));
    }

    #[test]
    fn validate_catches_nesting_reach_and_kawasaki_errors() {
        let mut doc = Document::new("Check", CardSpec::default());
        let bid = doc.add_mechanism(
            "Sockel",
            Rgb::new(80, 120, 200),
            MechanismKind::ParallelBox {
                y_min: 60.0,
                y_max: 110.0,
                depth: 25.0,
                height: 60.0,
            },
        );
        doc.add_child_mechanism(
            "Zu hoch",
            Rgb::new(200, 100, 80),
            Some(bid),
            MechanismKind::ParallelBox {
                y_min: 65.0,
                y_max: 105.0,
                depth: 45.0,
                height: 60.0,
            },
        );
        doc.add_mechanism(
            "Schräger Keil",
            Rgb::new(200, 160, 80),
            MechanismKind::AsymmetricVFold {
                y_origin: 30.0,
                alpha_l_deg: 30.0,
                alpha_r_deg: 45.0,
                beta_l_deg: 52.0,
                beta_r_deg: 62.0,
                length: 40.0,
            },
        );
        doc.add_mechanism(
            "Hohe Kulisse",
            Rgb::new(100, 160, 120),
            MechanismKind::FloatingPlane {
                y_origin: 185.0,
                width: 80.0,
                height: 120.0,
                depth: 5.0,
                silhouette: SilhouetteKind::Rect,
            },
        );
        let issues = doc.validate();
        assert!(issues.iter().any(|i| i.message.contains("Kawasaki")));
        assert!(issues.iter().any(|i| i.message.contains("ragt über das Oberdeck")));
        assert!(issues.iter().any(|i| i.message.contains("165.2 mm > Kartenbreite")));
        assert!(issues.iter().any(|i| i.message.contains("Hohe Kulisse") && i.message.contains("Überstand zugeklappt")));
    }

    #[test]
    fn tunnel_frame_folds_flat_and_splits_center_fold() {
        let mut doc = Document::new("TunnelTest", CardSpec::default());
        doc.add_mechanism(
            "Torbogen",
            Rgb::new(190, 165, 130),
            MechanismKind::TunnelFrame {
                y_origin: 65.0,
                width: 90.0,
                height: 70.0,
                window_inset_x: 16.0,
                window_bottom: 10.0,
                window_top: 10.0,
                arched: true,
            },
        );
        let issues = doc.validate();
        assert!(issues.is_empty(), "TunnelFrame should validate cleanly: {issues:?}");

        let p0 = doc.evaluate_mechanism_3d(&doc.mechanisms[0], 0.0);
        assert!(p0.len() >= 10, "arched frame should emit pillars, sill, and arch segments");
        let max_y_closed = p0
            .iter()
            .flat_map(|p| &p.vertices)
            .map(|v| v.y)
            .fold(0.0_f64, f64::max);
        assert!(
            max_y_closed <= 65.0 + 45.0 + 1e-4,
            "closed frame must stay within y_origin + half_w (got {max_y_closed})"
        );

        let piece = doc.cut_piece_2d_with_targets(&doc.mechanisms[0]);
        // Center valley fold at x = 45 must NOT cross the open arch window (y = 10..60)
        let center_valleys: Vec<_> = piece
            .segments
            .iter()
            .filter(|s| {
                s.kind == LineKind::Valley
                    && (s.a.x - 45.0).abs() < 1e-4
                    && (s.b.x - 45.0).abs() < 1e-4
            })
            .collect();
        assert_eq!(center_valleys.len(), 2, "center fold must be split into lintel + sill");
        for seg in center_valleys {
            let y_lo = seg.a.y.min(seg.b.y);
            let y_hi = seg.a.y.max(seg.b.y);
            assert!(
                y_hi <= 10.1 || y_lo >= 59.9,
                "center fold must not cross viewing window: {y_lo}..{y_hi}"
            );
        }
    }

    #[test]
    fn contour_holes_emit_cut_segments() {
        let mut doc = Document::new("HoleTest", CardSpec::default());
        doc.add_mechanism(
            "Ebene 1",
            Rgb::new(180, 180, 180),
            MechanismKind::FloatingPlane {
                y_origin: 60.0,
                width: 80.0,
                height: 60.0,
                depth: 10.0,
                silhouette: SilhouetteKind::Rect,
            },
        );
        doc.mechanisms[0].texture_slot = Some("layer_1".to_string());
        doc.set_contour_with_holes(
            "layer_1",
            vec![
                Vec2::new(0.05, 0.05),
                Vec2::new(0.95, 0.05),
                Vec2::new(0.95, 0.95),
                Vec2::new(0.05, 0.95),
            ],
            vec![vec![
                Vec2::new(0.3, 0.3),
                Vec2::new(0.3, 0.7),
                Vec2::new(0.7, 0.7),
                Vec2::new(0.7, 0.3),
            ]],
        );
        let piece = doc.cut_piece_2d_with_targets(&doc.mechanisms[0]);
        let hole_cuts = piece
            .segments
            .iter()
            .filter(|s| {
                s.kind == LineKind::Cut
                    && s.a.x >= 23.0 && s.a.x <= 57.0
                    && s.b.x >= 23.0 && s.b.x <= 57.0
                    && s.a.y >= 17.0 && s.a.y <= 43.0
                    && s.b.y >= 17.0 && s.b.y <= 43.0
            })
            .count();
        assert_eq!(hole_cuts, 4, "expected 4 closed interior hole cut segments");

        // Center vertical valley fold at x = 40.0 must be clipped to contour [0.05..0.95] -> [3..57]
        // and split around the hole [0.3..0.7] -> [18..42]
        let mut center_folds: Vec<(f64, f64)> = piece
            .segments
            .iter()
            .filter(|s| {
                s.kind == LineKind::Valley
                    && (s.a.x - 40.0).abs() < 1e-3
                    && (s.b.x - 40.0).abs() < 1e-3
            })
            .map(|s| (s.a.y.min(s.b.y), s.a.y.max(s.b.y)))
            .collect();
        center_folds.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(center_folds.len(), 2, "expected 2 clipped valley fold spans: {center_folds:?}");
        assert!((center_folds[0].0 - 3.0).abs() < 0.1 && (center_folds[0].1 - 18.0).abs() < 0.1);
        assert!((center_folds[1].0 - 42.0).abs() < 0.1 && (center_folds[1].1 - 57.0).abs() < 0.1);
    }
}
