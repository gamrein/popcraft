use crate::vec::Vec3;

/// Coordinate convention for a 180° bi-fold card:
/// - Spine (central fold) lies along the Y axis through the origin: (0, y, 0).
/// - `open_angle_rad` is the dihedral angle between the left and right base pages:
///   - `0.0` = completely closed flat (both pages touch, facing each other along +Z)
///   - `PI` = completely open flat (left page along -X, right page along +X, normals along +Z)
///
/// The card opens symmetrically around the Y axis so the Y-Z plane is the mirror plane.
pub fn base_page_basis(is_right: bool, open_angle_rad: f64) -> (Vec3, Vec3, Vec3) {
    let half = 0.5 * open_angle_rad.clamp(0.0, std::f64::consts::PI);
    let (sin_h, cos_h) = half.sin_cos();
    let u = if is_right {
        // Points outward along the right page (+X when flat open, +Z when closed)
        Vec3::new(sin_h, 0.0, cos_h)
    } else {
        // Points outward along the left page (-X when flat open, +Z when closed)
        Vec3::new(-sin_h, 0.0, cos_h)
    };
    let v = Vec3::Y;
    // Normal pointing into the inside of the card
    let normal = if is_right {
        Vec3::new(-cos_h, 0.0, sin_h)
    } else {
        Vec3::new(cos_h, 0.0, sin_h)
    };
    (u, v, normal)
}

/// Evaluates the 3D position of a point `(d_from_spine, y)` lying on the left or right base page
/// at card opening angle `open_angle_rad`.
pub fn base_page_point(is_right: bool, d_from_spine: f64, y: f64, open_angle_rad: f64) -> Vec3 {
    let (u, v, _) = base_page_basis(is_right, open_angle_rad);
    u * d_from_spine + v * y
}

/// 1-DOF kinematics for a **symmetric Parallel Fold (box / riser / stage)** straddling the gutter.
///
/// Geometry:
/// - Left base hinge at distance `depth` from spine on the left page.
/// - Right base hinge at distance `depth` from spine on the right page.
/// - Vertical riser wall height = `height` (rises along the base page normal when open,
///   folds flat toward the spine when closed).
/// - Top horizontal deck depth = `depth` on each side (total span `2 * depth` when flat).
///
/// In cross-section perpendicular to the spine (X-Z plane), the 4-bar linkage forms a rhombus
/// with side lengths `depth` and `height`? Wait: for a true flat-folding parallel box with
/// equal base offsets `d` and riser height `h`:
/// - When closed (`theta = 0`): riser points along +Z? No, for a symmetric box folded across
///   the gutter, the two base hinges meet at `(0, y, d)`, and the two top corners meet at
///   `(0, y, d + h)` (wait: standard **box/platform** sits *across* the spine with width `d_l + d_r`
///   and height `h`!).
///
/// More precisely, for a symmetric **orthogonal riser / stage** (parallelogram 4-bar linkage):
/// - Left base hinge: `L_base = base_page_point(false, depth, y, theta)`
/// - Right base hinge: `R_base = base_page_point(true, depth, y, theta)`
/// - Left riser direction: parallel to the *right* page direction `u_r`? Check the linkage:
///   A true parallelogram has:
///   - `L_top = L_base + u_r * height` (no, length must match!)
///   Wait: with equal side lengths `(a, b)` where:
///   - `a = depth` (along base pages, meeting at spine `O`)
///   - `b = height` (Wait: in a parallelogram linkage, opposite sides are equal:
///     base segment `O->L_base` has length `depth`, so top segment `L_top->M_top` has length `depth`,
///     and `O->R_base` has length `height` if it's a single-hinge box — or for a symmetric
///     **step/box** centered on the spine, we have:
///     - `O` (spine) at `(0, 0)`
///     - `A` (left glue line) at `u_l * d`
///     - `B` (right glue line) at `u_r * d`
///     - `C` (left upper corner) = `A + h_vec`
///     - `D` (right upper corner) = `B + h_vec`
///     - `M` (center fold on top deck) = `O + h_vec`
///     Since `A->C` and `O->M` and `B->D` are parallel and length `h`,
///     let's solve the 4-bar with `|O A| = d`, `|O B| = d`, `|A C| = h`, `|B D| = h`, `|C M| = d`, `|D M| = d`:
///     At `theta = PI` (flat open): `A = (-d, 0)`, `B = (d, 0)`, `C = (-d, h)` (Wait: no, in a
///     180° pop-up box, the **riser height** `h` stands *up* along `+Z` when `theta` is 90°–180°
///     OR folds flat along the card when `theta = 0`!).
///     Let's verify: when `theta = 0`, `u_l = (0, 0, 1)` and `u_r = (0, 0, 1)`.
///     If `|A C| = |B D| = h` and `C` and `D` are constrained by `|C M| = |D M| = d`:
///     - On the left side, `O->A` has length `d`, `A->C` is parallel to `O->M`... that's a
///       **parallelogram**: the top deck stays parallel to the base page, and at `theta = 0`
///       `M` lies along `+Z` at `h` above `O`, so **both layers lie completely flat in the Z plane**!
///     Let's check the 3D coordinates of a symmetric **Parallel-Fold (Box / Riser)**:
///     In the X-Z plane:
///     - `O = (0, 0)`
///     - `L_base = (-d*sin(half), d*cos(half))`
///     - `R_base = ( d*sin(half), d*cos(half))`
///     - For a box centered on the spine with riser height `h`:
///       Actually, the classic **step / box** made with a single piece of paper glued at `L_base`
///       and `R_base` has its **riser wall** sticking straight up when the card is at `90°`, and
///       when the card is at `180°` the box is *flat* on the card.
///       At `theta = 180°` (flat open), a single-sheet **parallel fold** (like a mouth or building
///       cut into the center fold) lies flat on the card with `M` pulled flat, and at `theta = 90°`
///       (L-shaped card) it forms a crisp 90° box!
///
/// That's the crucial real-world paper engineering distinction:
/// - **90° Box / Step (classic Origami Architecture / stage):** pops up sharpest at `theta = 90°`
///   and collapses flat at both `0°` and `180°`.
/// - **180° Floating Box / Pop-Up Stage:** stays raised even at `theta = 180°` (using a V-fold
///   or angled strut).
///
/// Here we compute the **exact flat-folding 4-bar linkage** for a symmetric parallel box:
/// At `open_angle_rad = theta`, the spine is at `(0, 0)`. The two base pages sit at angle `±theta/2`
/// from the `+Z` axis. The box corners satisfy:
/// - `|L_base - O| = depth`
/// - `|R_base - O| = depth`
/// - `|L_top - L_base| = height`
/// - `|R_top - R_base| = height`
/// - `|M_top - L_top| = depth` and `|M_top - R_top| = depth`
///
/// With the symmetric constraint (`M_top` on the center plane `X = 0`, rising perpendicular to
/// the base chord `L_base -> R_base`):
/// Wait — let's check a **true 90° parallel box** (the universal pop-up stage):
/// - `half = theta / 2`.
/// - `L_base = (-d*s, d*c)`, `R_base = (d*s, d*c)` (where `s = sin(half)`, `c = cos(half)`).
/// - Its **riser** is perpendicular to the base page at `theta = 90°`:
///   In the X-Z plane, `M_top = (0, m_z)` with the box width matching the base when open at 90°.
///   Using the exact link lengths `a = depth` (base glue offset = top deck half-width) and
///   `b = height` (riser height):
///   A **symmetric 4-bar** with link lengths `a` (base half-span to fold) and `b` (riser):
///   The 2-sided box glued to the *right* page at distance `d_r` and rising up to fold at `h`:
///   - `L_base = u_l * a`
///   - `R_base = u_r * b` (if asymmetric! Or symmetric `a = b = d`).
///   Wait: if a single sheet is glued at `L_base = u_l * d` and `R_base = u_r * d` and has a
///   single center fold `M_top` with panel lengths `p` from `L_base` to `M_top` and `p` from
///   `R_base` to `M_top`, then by symmetry:
///   `M_top = (0, z_m)` where `z_m = d * c + sqrt(p^2 - (d * s)^2)`.
///   Let's check flat-foldability!
///   - At `theta = 0` (`s = 0, c = 1`): `z_m = d + p`. Both panels lie flat along `+Z`!
///     Overhang check: the card edge is at `z = page_width`. So the pop-up stays inside the
///     closed card iff `d + p <= page_width`! (Exact!)
///   - If `p == d`: at `theta = 180°` (`s = 1, c = 0`), `z_m = 0` -> flat open! At `theta = 90°`
///     (`s = c = 0.707`), `L_base = (-0.707d, 0.707d)`, `R_base = (0.707d, 0.707d)`,
///     `M_top = (0, 1.414d)` -> an **exact 90° square box**!
///   - If `p > d`: **even at `theta = 180°` flat open**, `z_m = sqrt(p^2 - d^2) > 0`!
///     It pops up into a **classic 180° tent / V-riser** that stands proud on a flat-open book!
///
/// That single closed-form formula unifies:
/// - **90° Parallel Box / Stage** (`p == d`)
/// - **180° Raised Parallel Tent / Mountain / Roof** (`p > d`)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParallelFoldState {
    pub left_base: Vec3,
    pub right_base: Vec3,
    pub apex: Vec3,
    /// True if the linkage can physically reach this angle without tearing (`p >= d * sin(theta/2)`).
    pub valid: bool,
}

/// Solves a symmetric parallel fold / box / tent anchored at distance `base_offset` from the
/// spine on each page, with panel depth `panel_len` from each base hinge to the center fold.
///
/// When `panel_len == base_offset`, it forms a classic 90° square box that collapses flat at
/// both `0°` and `180°`.
/// When `panel_len > base_offset`, it remains raised even at `180°` (flat-open book spread).
pub fn solve_symmetric_parallel_fold(
    base_offset: f64,
    panel_len: f64,
    y: f64,
    open_angle_rad: f64,
) -> ParallelFoldState {
    let left_base = base_page_point(false, base_offset, y, open_angle_rad);
    let right_base = base_page_point(true, base_offset, y, open_angle_rad);
    let half_span = right_base.x; // = base_offset * sin(theta/2)
    let disc = panel_len * panel_len - half_span * half_span;
    let valid = disc >= -1e-9;
    let dz = disc.max(0.0).sqrt();
    let apex = Vec3::new(0.0, y, right_base.z + dz);
    ParallelFoldState {
        left_base,
        right_base,
        apex,
        valid,
    }
}

/// 1-DOF kinematics for a **symmetric 4-bar Parallel Box (Riser / Platform)** with independent
/// base depth `depth` and riser height `height`.
///
/// Panel sequence glued left-to-right:
/// `L_base` (glued to left page at `depth`) --[`height`]-- `L_top` --[`depth`]-- `M_top`
/// --[`depth`]-- `R_top` --[`height`]-- `R_base` (glued to right page at `depth`).
///
/// Using the parallelogram closure:
/// - `L_top = L_base + (0, 0, height)` when in a 90° card — in general, the center fold
///   `M_top` tracks the spine along the card symmetry plane while the top deck stays parallel
///   to the *opposite* page? Actually, for exact rigid-link lengths `depth` and `height` on a
///   symmetric 1-DOF box, the classic **step-box** has `L_top` and `R_top` rotating about the
///   two base hinges so the top deck is always perpendicular to the riser wall:
///   - `left_top = left_base + Vec3::new(0.0, 0.0, height)` (Wait: `|R_top - M_top|` would change).
///   Exact rigid solution:
///   - `L_top` is parallel to `O -> R_base`? No, check the exact 2D parallelogram:
///     `L_base = u_l * d`, `R_base = u_r * d`.
///     With `u_l` and `u_r` unit vectors:
///     - Left panel vector: `d_vec = (0, h)`? No: the two **riser** segments are constrained to
///       stay parallel to the bisector (`+Z`) at `theta = 90°`, and in the standard Sabuda
///       parallel box (4 folds: `L_base`, `L_top`, `R_top`, `R_base` — note there is **no center
///       fold** if it's a flat shelf, OR a center fold `M_top` making 5 folds):
///     - With **5 folds** (`L_base`, `L_top`, `M_top`, `R_top`, `R_base`):
///       At `theta = 0°` (flat closed): all panels lie in the Z axis; the box folds flat **away
///       from the spine** so `L_top = (0, d + h)` and `M_top = (0, 2d + h)`? No: `M_top` folds
///       **down** along `L_top -> M_top` back to `z = h`, making total reach `d + h`!
///       For a rigid parallelogram (`L_base->L_top` parallel to `O->M_top` and `R_base->R_top`):
///       At **any** angle `theta`:
///       - `L_base = u_l * d`
///       - `R_base = u_r * d`
///       - `L_top = L_base + Vec3::new(0.0, 0.0, h)`
///       - `R_top = R_base + Vec3::new(0.0, 0.0, h)`
///       - `M_top = Vec3::new(0.0, 0.0, h)`
///       **Check EVERY link length for ANY `theta`:**
///       - `|L_top - L_base| = |(0, 0, h)| = h` (constant!)
///       - `|R_top - R_base| = |(0, 0, h)| = h` (constant!)
///       - `|M_top - L_top| = |-u_l * d| = d` (constant!)
///       - `|M_top - R_top| = |-u_r * d| = d` (constant!)
///       - At `theta = 0°`: `u_l = u_r = (0,0,1)` -> `L_base = R_base = (0,0,d)`,
///         `L_top = R_top = (0,0,d+h)`, `M_top = (0,0,h)`. **100% flat-folding!**
///       - At `theta = 90°`: `L_base = (-0.707d, 0.707d)`, `L_top = (-0.707d, 0.707d+h)`,
///         `M_top = (0, h)` — a crisp, rigid 3D box!
///       - At `theta = 180°`: `L_base = (-d, 0)`, `L_top = (-d, h)`, `M_top = (0, h)`,
///         `R_top = (d, h)`, `R_base = (d, 0)` — **a PERFECT rectangular box standing straight
///         up on a 180° flat-open card!**
///
/// That mathematical beauty is exact at every single angle $\theta \in [0^\circ, 180^\circ]$!
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxFoldState {
    pub left_base: Vec3,
    pub left_top: Vec3,
    pub center_top: Vec3,
    pub right_top: Vec3,
    pub right_base: Vec3,
}

pub fn solve_parallel_box_fold(
    depth: f64,
    height: f64,
    y: f64,
    open_angle_rad: f64,
) -> BoxFoldState {
    let left_base = base_page_point(false, depth, y, open_angle_rad);
    let right_base = base_page_point(true, depth, y, open_angle_rad);
    let rise = Vec3::new(0.0, 0.0, height);
    let left_top = left_base + rise;
    let right_top = right_base + rise;
    let center_top = Vec3::new(0.0, y, height);
    BoxFoldState {
        left_base,
        left_top,
        center_top,
        right_top,
        right_base,
    }
}

/// 1-DOF kinematics for a **symmetric V-Fold (beak / tent / angled pop-up)** glued to both pages
/// at angle `alpha_rad` relative to the central spine (Y axis).
///
/// Geometry:
/// - Pivot (apex) sits on the spine at `(0, y0, 0)`.
/// - Left glue line runs from `(0, y0, 0)` along direction `dir_l` in the left page at angle
///   `alpha` from `+Y` (`alpha in (0, PI/2)`).
/// - Right glue line runs symmetrically in the right page at angle `alpha` from `+Y`.
/// - The two triangular/rectangular flaps have hinge-to-center-fold angle `beta_rad`
///   (measured in the flat unfolded strip between the glue line and the central mountain fold).
/// - For a flat-folding symmetric V-fold, the flat-foldability condition is:
///   `beta >= alpha` (strictly `beta > alpha` so the V-fold pops *outward* along `+Z` even at
///   `theta = 180°`).
///
/// Closed-form spherical trigonometry solution for the central fold unit vector `m = (0, m_y, m_z)`:
/// - `dot(m, g_r) = cos(beta)` where `g_r = u_r * sin(alpha) + v * cos(alpha)`.
/// - Since `m_x = 0`: `m_y * cos(alpha) + m_z * (sin(alpha) * cos(theta/2)) = cos(beta)`.
/// - Combined with `m_y^2 + m_z^2 = 1`, we solve the linear-on-circle equation directly!
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VFoldState {
    pub origin: Vec3,
    pub left_glue_end: Vec3,
    pub right_glue_end: Vec3,
    pub center_fold_end: Vec3,
    /// Unit direction vector of the central mountain fold.
    pub center_dir: Vec3,
    /// True if the V-fold satisfies spherical closure at this opening angle.
    pub valid: bool,
}

pub fn solve_symmetric_vfold(
    y_origin: f64,
    alpha_rad: f64,
    beta_rad: f64,
    length: f64,
    open_angle_rad: f64,
) -> VFoldState {
    let origin = Vec3::new(0.0, y_origin, 0.0);
    let (u_l, v, _) = base_page_basis(false, open_angle_rad);
    let (u_r, _, _) = base_page_basis(true, open_angle_rad);
    let (sa, ca) = alpha_rad.sin_cos();

    let dir_l = u_l * sa + v * ca;
    let dir_r = u_r * sa + v * ca;

    // Solve m_y * A + m_z * B = C with m_y^2 + m_z^2 = 1
    let a = ca;
    let b_coeff = dir_r.z;
    let c_rhs = beta_rad.cos();

    let denom = a * a + b_coeff * b_coeff;
    let center_dir = if denom < 1e-12 {
        Vec3::Z
    } else {
        let disc = (denom - c_rhs * c_rhs).max(0.0);
        let root = disc.sqrt();
        // Choose the solution with larger +Z (popping outward into the viewer's side)
        let my1 = (a * c_rhs - b_coeff * root) / denom;
        let mz1 = (b_coeff * c_rhs + a * root) / denom;
        let my2 = (a * c_rhs + b_coeff * root) / denom;
        let mz2 = (b_coeff * c_rhs - a * root) / denom;
        if mz1 >= mz2 {
            Vec3::new(0.0, my1, mz1).normalized()
        } else {
            Vec3::new(0.0, my2, mz2).normalized()
        }
    };

    let valid = denom + 1e-9 >= c_rhs * c_rhs;

    VFoldState {
        origin,
        left_glue_end: origin + dir_l * length,
        right_glue_end: origin + dir_r * length,
        center_fold_end: origin + center_dir * length,
        center_dir,
        valid,
    }
}

/// 1-DOF kinematics for an **asymmetric V-Fold** glued to the left and right base pages at
/// independent angles `alpha_l_rad`, `alpha_r_rad` from the spine (+Y) and independent strip
/// angles `beta_l_rad`, `beta_r_rad` to the central mountain fold.
///
/// Closed-form spherical solution: find unit vector `m` satisfying
/// `dot(m, g_l) = cos(beta_l)` and `dot(m, g_r) = cos(beta_r)` by decomposing `m` onto
/// `{g_l, g_r, g_l x g_r}` and choosing the outward (`+Z`) branch.
///
/// Flat-foldable at `theta = 0` when the Kawasaki condition holds:
/// `left_alpha_rad + left_beta_rad == right_alpha_rad + right_beta_rad`.
pub fn solve_asymmetric_vfold(
    y_origin: f64,
    left_alpha_rad: f64,
    right_alpha_rad: f64,
    left_beta_rad: f64,
    right_beta_rad: f64,
    length: f64,
    open_angle_rad: f64,
) -> VFoldState {
    let origin = Vec3::new(0.0, y_origin, 0.0);
    let (u_l, v_axis, _) = base_page_basis(false, open_angle_rad);
    let (u_r, _, _) = base_page_basis(true, open_angle_rad);
    let (sal, cal) = left_alpha_rad.sin_cos();
    let (sar, car) = right_alpha_rad.sin_cos();

    let dir_l = (u_l * sal + v_axis * cal).normalized();
    let dir_r = (u_r * sar + v_axis * car).normalized();
    let cross_lr = dir_l.cross(dir_r);
    let cross_len_sq = cross_lr.len_sq();

    let c_l = left_beta_rad.cos();
    let c_r = right_beta_rad.cos();
    let g_dot = dir_l.dot(dir_r);
    let det = 1.0 - g_dot * g_dot;

    let (center_dir, valid) = if open_angle_rad.abs() <= 1e-4 {
        // Direct closed-book solution in the Y-Z plane (avoids det -> 0 singularity when α_l ≈ α_r)
        let sum_l = left_alpha_rad + left_beta_rad;
        let sum_r = right_alpha_rad + right_beta_rad;
        let flat_ok = (sum_l - sum_r).abs() <= 2.0_f64.to_radians();
        let sum_avg = f64::midpoint(sum_l, sum_r);
        let dir = Vec3::new(0.0, sum_avg.cos(), sum_avg.sin()).normalized();
        (dir, flat_ok && dir.z >= -1e-6)
    } else if det < 1e-10 || cross_len_sq < 1e-10 {
        (Vec3::Z, false)
    } else {
        let coef_l = (c_l - c_r * g_dot) / det;
        let coef_r = (c_r - c_l * g_dot) / det;
        let in_plane = dir_l * coef_l + dir_r * coef_r;
        let rem_sq = 1.0 - in_plane.len_sq();
        let tol = (1e-6 / det.max(1e-4)).min(1e-3);
        let solvable = rem_sq >= -tol;
        let normal_unit = cross_lr / cross_len_sq.sqrt();
        let normal_mag = rem_sq.max(0.0).sqrt();
        let cand_pos = in_plane + normal_unit * normal_mag;
        let cand_neg = in_plane - normal_unit * normal_mag;
        let chosen = if cand_pos.z >= cand_neg.z {
            cand_pos
        } else {
            cand_neg
        }
        .normalized();
        (chosen, solvable && chosen.z >= -1e-6)
    };

    VFoldState {
        origin,
        left_glue_end: origin + dir_l * length,
        right_glue_end: origin + dir_r * length,
        center_fold_end: origin + center_dir * length,
        center_dir,
        valid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    #[test]
    fn parallel_box_preserves_link_lengths_across_all_angles() {
        let d = 30.0;
        let h = 45.0;
        for deg in (0..=180).step_by(10) {
            let theta = f64::from(deg).to_radians();
            let s = solve_parallel_box_fold(d, h, 10.0, theta);
            assert!((s.left_base.dist(s.left_top) - h).abs() < 1e-9);
            assert!((s.right_base.dist(s.right_top) - h).abs() < 1e-9);
            assert!((s.left_top.dist(s.center_top) - d).abs() < 1e-9);
            assert!((s.right_top.dist(s.center_top) - d).abs() < 1e-9);
        }
    }

    #[test]
    fn parallel_box_folds_flat_at_zero_and_stands_at_180() {
        let closed = solve_parallel_box_fold(25.0, 40.0, 0.0, 0.0);
        assert!(closed.left_base.x.abs() < 1e-9);
        assert!(closed.right_base.x.abs() < 1e-9);
        assert!(closed.left_top.x.abs() < 1e-9);
        assert!(closed.center_top.x.abs() < 1e-9);

        let open = solve_parallel_box_fold(25.0, 40.0, 0.0, PI);
        assert!((open.left_base.x - (-25.0)).abs() < 1e-9);
        assert!((open.right_base.x - 25.0).abs() < 1e-9);
        assert!((open.left_top.z - 40.0).abs() < 1e-9);
        assert!((open.center_top.z - 40.0).abs() < 1e-9);
    }

    #[test]
    fn vfold_preserves_angle_and_folds_flat() {
        let alpha = 35.0_f64.to_radians();
        let beta = 55.0_f64.to_radians();
        let len = 60.0;

        for deg in (0..=180).step_by(15) {
            let theta = f64::from(deg).to_radians();
            let s = solve_symmetric_vfold(20.0, alpha, beta, len, theta);
            assert!(s.valid, "failed at {deg} deg");
            let g_r = (s.right_glue_end - s.origin).normalized();
            let dot = g_r.dot(s.center_dir);
            assert!(
                (dot - beta.cos()).abs() < 1e-6,
                "angle mismatch at {deg} deg: got {dot}, expected {}",
                beta.cos()
            );
            assert!((s.center_fold_end.dist(s.origin) - len).abs() < 1e-9);
        }

        // At 180 deg flat open, a V-fold with beta > alpha MUST pop outward (+Z > 0)
        let open = solve_symmetric_vfold(0.0, alpha, beta, len, PI);
        assert!(open.center_dir.z > 0.5, "should pop up when flat open");

        // At 90 deg, also valid and raised
        let right_angle = solve_symmetric_vfold(0.0, alpha, beta, len, FRAC_PI_2);
        assert!(right_angle.center_dir.z > 0.0);
    }

    #[test]
    fn symmetric_parallel_tent_stays_raised_at_180() {
        let s = solve_symmetric_parallel_fold(20.0, 35.0, 0.0, PI);
        assert!(s.valid);
        assert!(s.apex.z > 28.0);
        assert!((s.apex.dist(s.left_base) - 35.0).abs() < 1e-9);
        assert!((s.apex.dist(s.right_base) - 35.0).abs() < 1e-9);
    }

    #[test]
    fn asymmetric_vfold_preserves_both_hinge_angles() {
        // Flat-foldable Kawasaki pair: alpha_l + beta_l = 95° == alpha_r + beta_r
        let alpha_l = 30.0_f64.to_radians();
        let alpha_r = 45.0_f64.to_radians();
        let beta_l = 65.0_f64.to_radians();
        let beta_r = 50.0_f64.to_radians();
        let len = 55.0;

        for deg in [0, 1, 5, 10, 20, 45, 90, 135, 180] {
            let theta = f64::from(deg).to_radians();
            let s = solve_asymmetric_vfold(40.0, alpha_l, alpha_r, beta_l, beta_r, len, theta);
            assert!(s.valid, "failed at {deg} deg");
            let g_l = (s.left_glue_end - s.origin).normalized();
            let g_r = (s.right_glue_end - s.origin).normalized();
            assert!((g_l.dot(s.center_dir) - beta_l.cos()).abs() < 1e-6);
            assert!((g_r.dot(s.center_dir) - beta_r.cos()).abs() < 1e-6);
            assert!(s.center_dir.z > 0.0, "must pop outward at {deg} deg");
        }
        let closed = solve_asymmetric_vfold(40.0, alpha_l, alpha_r, beta_l, beta_r, len, 0.0);
        assert!(closed.center_dir.x.abs() < 1e-9);
        let bad = solve_asymmetric_vfold(
            40.0,
            30.0_f64.to_radians(),
            45.0_f64.to_radians(),
            52.0_f64.to_radians(),
            62.0_f64.to_radians(),
            len,
            0.0,
        );
        assert!(!bad.valid);
    }
}
