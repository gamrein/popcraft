//! Alpha-mask silhouette extraction using Marching Squares and closed Douglas-Peucker simplification.
//!
//! Converts an RGBA8 [`TextureImage`] into a clean, normalized `[0..=1] x [0..=1]` UV die-cut
//! contour suitable for 2D Schnittbogen, plotter SVG, and 1:1 print PDF export.

use popcraft_math::Vec2;

use crate::texture::TextureImage;

/// Extracted outer die-cut contour plus optional interior cutout holes (all in normalized top-down UV).
#[derive(Debug, Clone, PartialEq)]
pub struct AlphaContourSet {
    pub outer: Vec<Vec2>,
    pub holes: Vec<Vec<Vec2>>,
}

/// Removes isolated tiny opaque islands ("speckles") smaller than `min_area_px` (always keeping
/// the largest connected component) and zeros out faint translucent pixels below `alpha_threshold`.
///
/// Prevents stray dust pixels in AI-generated/cutout PNGs from creating floating dots or edge bleed.
pub fn clean_alpha_speckles(
    img: &TextureImage,
    alpha_threshold: u8,
    min_area_px: usize,
) -> TextureImage {
    let w = img.width as usize;
    let h = img.height as usize;
    if w == 0 || h == 0 {
        return img.clone();
    }
    let total = w * h;
    let mut visited = vec![false; total];
    let mut keep = vec![false; total];
    let mut comp = Vec::new();
    let mut stack = Vec::new();
    let mut largest_comp: Vec<usize> = Vec::new();

    for start in 0..total {
        if visited[start] || img.rgba[start * 4 + 3] < alpha_threshold {
            continue;
        }
        visited[start] = true;
        comp.clear();
        stack.push(start);
        while let Some(idx) = stack.pop() {
            comp.push(idx);
            let x = idx % w;
            let y = idx / w;
            if x > 0 && !visited[idx - 1] && img.rgba[(idx - 1) * 4 + 3] >= alpha_threshold {
                visited[idx - 1] = true;
                stack.push(idx - 1);
            }
            if x + 1 < w && !visited[idx + 1] && img.rgba[(idx + 1) * 4 + 3] >= alpha_threshold {
                visited[idx + 1] = true;
                stack.push(idx + 1);
            }
            if y > 0 && !visited[idx - w] && img.rgba[(idx - w) * 4 + 3] >= alpha_threshold {
                visited[idx - w] = true;
                stack.push(idx - w);
            }
            if y + 1 < h && !visited[idx + w] && img.rgba[(idx + w) * 4 + 3] >= alpha_threshold {
                visited[idx + w] = true;
                stack.push(idx + w);
            }
        }
        if comp.len() >= min_area_px {
            for &idx in &comp {
                keep[idx] = true;
            }
        }
        if comp.len() > largest_comp.len() {
            largest_comp.clone_from(&comp);
        }
    }

    // Always keep at least the largest opaque component even on very small icons/tests.
    for idx in largest_comp {
        keep[idx] = true;
    }

    let mut out = img.rgba.clone();
    for (idx, &is_kept) in keep.iter().enumerate() {
        if !is_kept {
            let p = idx * 4;
            out[p] = 0;
            out[p + 1] = 0;
            out[p + 2] = 0;
            out[p + 3] = 0;
        }
    }
    TextureImage::new(img.width, img.height, out).unwrap_or_else(|| img.clone())
}

/// Extends floating die-cut artwork downward to the bottom fold line (`y = height - 1`) using
/// a soft, shadow-tinted ground base sampled directly from the artwork's lower edge so cut pieces
/// stay securely attached to their `L`/`R` glue tabs. Returns `true` if a bridge was added.
pub fn add_ground_bridge(img: &TextureImage, alpha_threshold: u8) -> (TextureImage, bool) {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 4 || h < 8 {
        return (img.clone(), false);
    }

    // Find lowest opaque pixel per column and overall vertical span
    let mut col_bottom = vec![None::<usize>; w];
    let mut max_y = 0usize;
    let mut min_x = w;
    let mut max_x = 0usize;
    for y in 0..h {
        for x in 0..w {
            if img.rgba[(y * w + x) * 4 + 3] >= alpha_threshold {
                col_bottom[x] = Some(y);
                max_y = max_y.max(y);
                min_x = min_x.min(x);
                max_x = max_x.max(x);
            }
        }
    }
    if min_x >= max_x {
        return (img.clone(), false);
    }
    // Check whether BOTH halves already touch near the bottom edge (with a tiny margin).
    let touch_y = h.saturating_sub(4);
    let mid = w / 2;
    let left_touches = col_bottom[..mid].iter().any(|b| b.is_some_and(|y| y >= touch_y));
    let right_touches = col_bottom[mid..].iter().any(|b| b.is_some_and(|y| y >= touch_y));
    if left_touches && right_touches {
        return (img.clone(), false);
    }

    // Sample average RGB color along the bottom contour band of the artwork (slightly darkened for depth)
    let sample_top = max_y.saturating_sub((h / 12).max(6));
    let mut sum = [0u64; 3];
    let mut count = 0u64;
    for y in sample_top..=max_y {
        for x in min_x..=max_x {
            let p = (y * w + x) * 4;
            if img.rgba[p + 3] >= alpha_threshold {
                sum[0] += u64::from(img.rgba[p]);
                sum[1] += u64::from(img.rgba[p + 1]);
                sum[2] += u64::from(img.rgba[p + 2]);
                count += 1;
            }
        }
    }
    let bridge_rgb = if count > 0 {
        [
            ((sum[0] as f64 / count as f64) * 0.86).clamp(0.0, 255.0) as u8,
            ((sum[1] as f64 / count as f64) * 0.86).clamp(0.0, 255.0) as u8,
            ((sum[2] as f64 / count as f64) * 0.86).clamp(0.0, 255.0) as u8,
        ]
    } else {
        [108, 122, 92]
    };

    // Determine bridge X range: keep it inside the artwork footprint and ensure it spans smoothly
    // beneath any column that exists, extending slightly across the center fold only if needed.
    let pad = (w / 40).max(2);
    let mut bx0 = min_x.saturating_add(pad);
    let mut bx1 = max_x.saturating_sub(pad);
    if bx0 >= bx1 {
        bx0 = min_x;
        bx1 = max_x;
    }

    let mut out = img.rgba.clone();
    // Fill vertically down from each column's lowest opaque pixel (or from bridge top line when
    // bridging a small gap under a concave underside like a river arch).
    let base_fill_top = max_y.saturating_sub((h / 20).max(4));
    for (x, &cb) in col_bottom.iter().enumerate().take(bx1 + 1).skip(bx0) {
        let top_y = cb.unwrap_or(base_fill_top);
        if top_y >= h {
            continue;
        }
        // Use a subtle vertical gradient darker at the fold crease
        let span = (h - 1).saturating_sub(top_y).max(1) as f64;
        for y in top_y..h {
            let p = (y * w + x) * 4;
            if out[p + 3] < alpha_threshold {
                let t = (y - top_y) as f64 / span;
                let shade = 1.0 - 0.14 * t;
                out[p] = (f64::from(bridge_rgb[0]) * shade).clamp(0.0, 255.0) as u8;
                out[p + 1] = (f64::from(bridge_rgb[1]) * shade).clamp(0.0, 255.0) as u8;
                out[p + 2] = (f64::from(bridge_rgb[2]) * shade).clamp(0.0, 255.0) as u8;
                out[p + 3] = 255;
            }
        }
    }

    (
        TextureImage::new(img.width, img.height, out).unwrap_or_else(|| img.clone()),
        true,
    )
}

/// Expands an RGBA8 alpha silhouette by `offset_px` pixels using a circular disk kernel,
/// filling the added border with crisp opaque white (`#FFFFFF`) so delicate cutouts become
/// sturdy sticker-style craft pieces. Original opaque artwork is preserved on top.
pub fn offset_alpha_mask(
    img: &TextureImage,
    offset_px: f64,
    alpha_threshold: u8,
) -> TextureImage {
    let r = offset_px.round().clamp(0.0, 32.0) as i32;
    if r <= 0 || img.width == 0 || img.height == 0 {
        return img.clone();
    }
    let w = img.width as usize;
    let h = img.height as usize;
    let mut solid = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            if img.rgba[(y * w + x) * 4 + 3] >= alpha_threshold {
                solid[y * w + x] = true;
            }
        }
    }

    // Precompute circular disk offsets (dx, dy) within radius r.
    let r2 = r * r;
    let mut disk: Vec<(i32, i32)> = Vec::new();
    for dy in -r..=r {
        for dx in -r..=r {
            if dx * dx + dy * dy <= r2 {
                disk.push((dx, dy));
            }
        }
    }

    let mut dilated = vec![false; w * h];
    let wi = i32::try_from(w).unwrap_or(0);
    let hi = i32::try_from(h).unwrap_or(0);
    for y in 0..hi {
        for x in 0..wi {
            if !solid[(y as usize) * w + (x as usize)] {
                continue;
            }
            for &(dx, dy) in &disk {
                let nx = x + dx;
                let ny = y + dy;
                if nx >= 0 && nx < wi && ny >= 0 && ny < hi {
                    dilated[(ny as usize) * w + (nx as usize)] = true;
                }
            }
        }
    }

    let mut out = img.rgba.clone();
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let p = idx * 4;
            if out[p + 3] < alpha_threshold && dilated[idx] {
                out[p] = 255;
                out[p + 1] = 255;
                out[p + 2] = 255;
                out[p + 3] = 255;
            }
        }
    }
    TextureImage::new(img.width, img.height, out).unwrap_or_else(|| img.clone())
}

/// Extracts the largest closed outer silhouette loop from `img`'s alpha channel (`alpha >= alpha_threshold`).
///
/// Returns normalized UV coordinates `(u, v)` in `[0.0, 1.0]` (top-down), simplified with
/// Douglas-Peucker tolerance `simplify_px` (in pixels). Returns an empty vector if no opaque pixels exist.
pub fn extract_alpha_contour(
    img: &TextureImage,
    alpha_threshold: u8,
    simplify_px: f64,
) -> Vec<Vec2> {
    extract_alpha_contours_with_holes(img, alpha_threshold, simplify_px).outer
}

/// Extracts the largest outer silhouette loop **and** all significant interior cutout holes
/// (e.g. arches, windows, tunnel openings) from `img`'s alpha channel.
pub fn extract_alpha_contours_with_holes(
    img: &TextureImage,
    alpha_threshold: u8,
    simplify_px: f64,
) -> AlphaContourSet {
    if img.width < 2 || img.height < 2 {
        return AlphaContourSet {
            outer: Vec::new(),
            holes: Vec::new(),
        };
    }

    // Pad mask by 1 transparent pixel on all sides so contours touching the border close cleanly.
    let pw = (img.width as usize) + 2;
    let ph = (img.height as usize) + 2;
    let mut mask = vec![false; pw * ph];
    for y in 0..(img.height as usize) {
        for x in 0..(img.width as usize) {
            let a = img.rgba[(y * (img.width as usize) + x) * 4 + 3];
            if a >= alpha_threshold {
                mask[(y + 1) * pw + (x + 1)] = true;
            }
        }
    }

    // Collect directed Marching Squares boundary segments in padded grid coordinates.
    // Standard orientation keeps opaque pixels on the right of each directed segment:
    //   - outer silhouettes in top-down coords have positive signed area (CW)
    //   - interior cutout holes in top-down coords have negative signed area (CCW)
    let mut segs: Vec<((i32, i32), (i32, i32))> = Vec::new();
    for y in 0..(ph - 1) {
        for x in 0..(pw - 1) {
            let tl = u8::from(mask[y * pw + x]);
            let tr = u8::from(mask[y * pw + x + 1]);
            let br = u8::from(mask[(y + 1) * pw + x + 1]);
            let bl = u8::from(mask[(y + 1) * pw + x]);
            let code = (tl << 3) | (tr << 2) | (br << 1) | bl;
            if code == 0 || code == 15 {
                continue;
            }
            let xi = i32::try_from(x).unwrap_or(0);
            let yi = i32::try_from(y).unwrap_or(0);
            let top = (2 * xi + 1, 2 * yi);
            let right = (2 * xi + 2, 2 * yi + 1);
            let bottom = (2 * xi + 1, 2 * yi + 2);
            let left = (2 * xi, 2 * yi + 1);

            match code {
                1 => segs.push((left, bottom)),
                2 => segs.push((bottom, right)),
                3 => segs.push((left, right)),
                4 => segs.push((right, top)),
                5 => {
                    segs.push((left, top));
                    segs.push((right, bottom));
                }
                6 => segs.push((bottom, top)),
                7 => segs.push((left, top)),
                8 => segs.push((top, left)),
                9 => segs.push((top, bottom)),
                10 => {
                    segs.push((top, right));
                    segs.push((bottom, left));
                }
                11 => segs.push((top, right)),
                12 => segs.push((right, left)),
                13 => segs.push((right, bottom)),
                14 => segs.push((bottom, left)),
                _ => {}
            }
        }
    }

    if segs.is_empty() {
        return AlphaContourSet {
            outer: Vec::new(),
            holes: Vec::new(),
        };
    }

    // Stitch directed segments into closed loops deterministically using a sorted BTreeMap.
    let segs_len = segs.len();
    let mut next_map: std::collections::BTreeMap<(i32, i32), Vec<(i32, i32)>> =
        std::collections::BTreeMap::new();
    for (a, b) in segs {
        next_map.entry(a).or_default().push(b);
    }

    let mut loops: Vec<Vec<(f64, f64)>> = Vec::new();
    let keys: Vec<(i32, i32)> = next_map.keys().copied().collect();
    let max_steps = segs_len.saturating_add(1);
    for start in keys {
        while let Some(first_next) = next_map.get_mut(&start).and_then(Vec::pop) {
            let mut ring = Vec::new();
            ring.push(to_pixel_coords(start));
            let mut cur = first_next;
            let mut guard = 0usize;
            while cur != start && guard < max_steps {
                guard += 1;
                ring.push(to_pixel_coords(cur));
                if let Some(nxt) = next_map.get_mut(&cur).and_then(Vec::pop) {
                    cur = nxt;
                } else {
                    break;
                }
            }
            if ring.len() >= 3 {
                loops.push(ring);
            }
        }
    }

    let mut outer_loop: Option<(f64, Vec<(f64, f64)>)> = None;
    let mut hole_candidates: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
    for lp in loops {
        let sa = polygon_signed_area(&lp);
        if sa >= 0.0 {
            if outer_loop.as_ref().is_none_or(|(best_a, _)| sa > *best_a) {
                outer_loop = Some((sa, lp));
            }
        } else {
            hole_candidates.push((sa.abs(), lp));
        }
    }

    let Some((outer_area, best_outer)) = outer_loop else {
        return AlphaContourSet {
            outer: Vec::new(),
            holes: Vec::new(),
        };
    };

    let w_f = f64::from(img.width);
    let h_f = f64::from(img.height);
    let eps = simplify_px.max(0.5);
    let outer_uv = to_uv_loop(&simplify_closed_dp(&best_outer, eps), w_f, h_f, true);

    let min_hole_area = (outer_area * 0.012).max(16.0);
    hole_candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut holes = Vec::new();
    for (area, hloop) in hole_candidates {
        if area < min_hole_area {
            continue;
        }
        let sample_pt = hloop[0];
        if !point_in_polygon(sample_pt, &best_outer) {
            continue;
        }
        let uv_h = to_uv_loop(&simplify_closed_dp(&hloop, eps), w_f, h_f, false);
        if uv_h.len() >= 3 {
            holes.push(uv_h);
        }
    }

    AlphaContourSet {
        outer: outer_uv,
        holes,
    }
}

fn to_uv_loop(pts: &[(f64, f64)], w_f: f64, h_f: f64, want_cw: bool) -> Vec<Vec2> {
    let mut uv_loop: Vec<Vec2> = pts
        .iter()
        .map(|&(px, py)| Vec2::new((px / w_f).clamp(0.0, 1.0), (py / h_f).clamp(0.0, 1.0)))
        .collect();
    let signed_area: f64 = (0..uv_loop.len())
        .map(|i| {
            let a = uv_loop[i];
            let b = uv_loop[(i + 1) % uv_loop.len()];
            a.x * b.y - b.x * a.y
        })
        .sum();
    if (want_cw && signed_area < 0.0) || (!want_cw && signed_area > 0.0) {
        uv_loop.reverse();
    }
    uv_loop
}

fn point_in_polygon(pt: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let intersects = ((yi > pt.1) != (yj > pt.1))
            && (pt.0 < (xj - xi) * (pt.1 - yi) / (yj - yi + 1e-18) + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn polygon_signed_area(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let sum: f64 = (0..n)
        .map(|i| {
            let (x0, y0) = pts[i];
            let (x1, y1) = pts[(i + 1) % n];
            x0 * y1 - x1 * y0
        })
        .sum();
    sum * 0.5
}

fn to_pixel_coords(p: (i32, i32)) -> (f64, f64) {
    // Convert 2x padded grid coordinates back to unpadded pixel coordinates
    (f64::from(p.0) * 0.5 - 0.5, f64::from(p.1) * 0.5 - 0.5)
}

/// Closed-loop Douglas-Peucker simplification: splits at 2-pass approximate diameter endpoints
/// starting from the leftmost vertex so simplification is deterministic and ring-rotation invariant.
fn simplify_closed_dp(pts: &[(f64, f64)], eps: f64) -> Vec<(f64, f64)> {
    let n = pts.len();
    if n <= 4 {
        return pts.to_vec();
    }

    let farthest_from = |origin: (f64, f64)| -> usize {
        let mut best_idx = 0usize;
        let mut best_d2 = -1.0_f64;
        for (i, &(x, y)) in pts.iter().enumerate() {
            let d2 = (x - origin.0).powi(2) + (y - origin.1).powi(2);
            if d2 > best_d2 {
                best_d2 = d2;
                best_idx = i;
            }
        }
        best_idx
    };

    // Pass 0: pick extreme-X (tie-break Y) vertex as canonical seed
    let mut seed_idx = 0usize;
    for (i, &(x, y)) in pts.iter().enumerate().skip(1) {
        let (sx, sy) = pts[seed_idx];
        if x < sx || ((x - sx).abs() < 1e-12 && y < sy) {
            seed_idx = i;
        }
    }
    // Pass 1 & 2: approximate diameter pair (a, b)
    let a = farthest_from(pts[seed_idx]);
    let b = farthest_from(pts[a]);
    let (idx_a, idx_b) = match a.cmp(&b) {
        std::cmp::Ordering::Less => (a, b),
        std::cmp::Ordering::Greater => (b, a),
        std::cmp::Ordering::Equal => (0, n / 2),
    };

    let chain_a = dp_open(&pts[idx_a..=idx_b], eps);
    let mut second_slice = Vec::with_capacity((n - idx_b) + idx_a + 1);
    second_slice.extend_from_slice(&pts[idx_b..]);
    second_slice.extend_from_slice(&pts[..=idx_a]);
    let chain_b = dp_open(&second_slice, eps);

    let mut out = Vec::with_capacity(chain_a.len() + chain_b.len());
    out.extend_from_slice(&chain_a);
    if chain_b.len() > 2 {
        out.extend_from_slice(&chain_b[1..(chain_b.len() - 1)]);
    }
    out
}

fn dp_open(pts: &[(f64, f64)], eps: f64) -> Vec<(f64, f64)> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let a = pts[0];
    let b = pts[pts.len() - 1];
    let mut max_dist = -1.0_f64;
    let mut max_idx = 0usize;
    for (i, &p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let d = point_segment_dist(p, a, b);
        if d > max_dist {
            max_dist = d;
            max_idx = i;
        }
    }
    if max_dist > eps {
        let left = dp_open(&pts[..=max_idx], eps);
        let right = dp_open(&pts[max_idx..], eps);
        let mut out = Vec::with_capacity(left.len() + right.len() - 1);
        out.extend_from_slice(&left[..left.len() - 1]);
        out.extend_from_slice(&right);
        out
    } else {
        vec![a, b]
    }
}

fn point_segment_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-12 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    let proj_x = a.0 + t * dx;
    let proj_y = a.1 + t * dy;
    (p.0 - proj_x).hypot(p.1 - proj_y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marching_squares_traces_and_simplifies_house_with_chimney() {
        let w = 64u32;
        let h = 64u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let in_wall = (12..52).contains(&x) && (30..60).contains(&y);
                let in_roof = (10..30).contains(&y)
                    && (x.cast_signed() - 32).abs() <= (y.cast_signed() - 10);
                let in_chimney = (40..46).contains(&x) && (6..24).contains(&y);
                if in_wall || in_roof || in_chimney {
                    let idx = ((y * w + x) * 4) as usize;
                    rgba[idx] = 200;
                    rgba[idx + 1] = 60;
                    rgba[idx + 2] = 50;
                    rgba[idx + 3] = 255;
                }
            }
        }
        let img = TextureImage::new(w, h, rgba).expect("valid synthetic image");
        let contour = extract_alpha_contour(&img, 128, 1.5);
        assert!(
            contour.len() >= 6 && contour.len() <= 32,
            "expected simplified house+chimney contour, got {} verts",
            contour.len()
        );
        // Chimney top sits around v = 6/64 = 0.094, which must be captured!
        let min_v = contour.iter().map(|p| p.y).fold(1.0_f64, f64::min);
        assert!(
            min_v < 0.13,
            "contour should capture chimney peak (min_v={min_v})"
        );
    }

    #[test]
    fn marching_squares_extracts_outer_and_inner_hole() {
        let w = 64u32;
        let h = 64u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let in_outer = (8..56).contains(&x) && (8..56).contains(&y);
                let in_hole = (20..44).contains(&x) && (20..44).contains(&y);
                if in_outer && !in_hole {
                    let idx = ((y * w + x) * 4) as usize;
                    rgba[idx] = 80;
                    rgba[idx + 1] = 140;
                    rgba[idx + 2] = 90;
                    rgba[idx + 3] = 255;
                }
            }
        }
        let img = TextureImage::new(w, h, rgba).expect("frame image");
        let set = extract_alpha_contours_with_holes(&img, 128, 1.0);
        assert!(
            set.outer.len() >= 4,
            "expected outer frame contour, got {} verts",
            set.outer.len()
        );
        assert_eq!(
            set.holes.len(),
            1,
            "expected exactly 1 interior hole cutout, got {}",
            set.holes.len()
        );
        let hole_min_u = set.holes[0].iter().map(|p| p.x).fold(1.0_f64, f64::min);
        let hole_max_u = set.holes[0].iter().map(|p| p.x).fold(0.0_f64, f64::max);
        assert!(
            hole_min_u > 0.25 && hole_max_u < 0.75,
            "hole bounds out of range: {hole_min_u}..{hole_max_u}"
        );
    }

    #[test]
    fn offset_alpha_mask_expands_silhouette_with_white_border() {
        let w = 32u32;
        let h = 32u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 12..20 {
            for x in 12..20 {
                let idx = ((y * w + x) * 4) as usize;
                rgba[idx] = 220;
                rgba[idx + 1] = 40;
                rgba[idx + 2] = 40;
                rgba[idx + 3] = 255;
            }
        }
        let img = TextureImage::new(w, h, rgba).expect("square image");
        let bordered = offset_alpha_mask(&img, 3.0, 128);
        // Pixel at (10, 16) was transparent, 2 px away from edge -> now opaque white!
        let bp = bordered.get_pixel(10, 16);
        assert_eq!(bp, [255, 255, 255, 255]);
        // Center pixel keeps original red artwork
        let cp = bordered.get_pixel(16, 16);
        assert_eq!(cp, [220, 40, 40, 255]);
        // Distant corner stays transparent
        assert_eq!(bordered.get_pixel(2, 2)[3], 0);
    }

    #[test]
    fn clean_alpha_speckles_removes_isolated_dust() {
        let w = 32u32;
        let h = 32u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        // Main body: 14x14 = 196 px
        for y in 6..20 {
            for x in 6..20 {
                let idx = ((y * w + x) * 4) as usize;
                rgba[idx..idx + 4].copy_from_slice(&[90, 140, 80, 255]);
            }
        }
        // Stray 2x2 dust speckle = 4 px
        for y in 26..28 {
            for x in 26..28 {
                let idx = ((y * w + x) * 4) as usize;
                rgba[idx..idx + 4].copy_from_slice(&[120, 120, 120, 255]);
            }
        }
        let img = TextureImage::new(w, h, rgba).expect("speckled");
        let cleaned = clean_alpha_speckles(&img, 24, 30);
        assert_eq!(cleaned.get_pixel(12, 12)[3], 255, "main body preserved");
        assert_eq!(cleaned.get_pixel(26, 26)[3], 0, "tiny dust speckle removed");
    }

    #[test]
    fn add_ground_bridge_anchors_floating_layer_to_bottom() {
        let w = 40u32;
        let h = 40u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        // Floating meadow patch in y = 12..24 (leaves 16 px gap at bottom)
        for y in 12..24 {
            for x in 8..32 {
                let idx = ((y * w + x) * 4) as usize;
                rgba[idx..idx + 4].copy_from_slice(&[84, 132, 74, 255]);
            }
        }
        let img = TextureImage::new(w, h, rgba).expect("floating");
        let (bridged, added) = add_ground_bridge(&img, 24);
        assert!(added, "expected bridge to be added");
        assert_eq!(bridged.get_pixel(14, 39)[3], 255, "left half anchored at bottom");
        assert_eq!(bridged.get_pixel(26, 39)[3], 255, "right half anchored at bottom");
        assert_eq!(bridged.get_pixel(2, 2)[3], 0, "upper sky remains transparent");
    }
}
