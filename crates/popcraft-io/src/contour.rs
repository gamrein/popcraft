//! Alpha-mask silhouette extraction using Marching Squares and closed Douglas-Peucker simplification.
//!
//! Converts an RGBA8 [`TextureImage`] into a clean, normalized `[0..=1] x [0..=1]` UV die-cut
//! contour suitable for 2D Schnittbogen, plotter SVG, and 1:1 print PDF export.

use popcraft_math::Vec2;

use crate::texture::TextureImage;

/// Extracts the largest closed outer silhouette loop from `img`'s alpha channel (`alpha >= alpha_threshold`).
///
/// Returns normalized UV coordinates `(u, v)` in `[0.0, 1.0]` (top-down), simplified with
/// Douglas-Peucker tolerance `simplify_px` (in pixels). Returns an empty vector if no opaque pixels exist.
pub fn extract_alpha_contour(
    img: &TextureImage,
    alpha_threshold: u8,
    simplify_px: f64,
) -> Vec<Vec2> {
    if img.width < 2 || img.height < 2 {
        return Vec::new();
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
    // Grid cell (x, y) has corners:
    //   TL = (x, y), TR = (x+1, y), BR = (x+1, y+1), BL = (x, y+1).
    // Edge midpoints (in 2x integer coordinates to allow exact hashless stitching):
    //   Top    = (2*x + 1, 2*y)
    //   Right  = (2*x + 2, 2*y + 1)
    //   Bottom = (2*x + 1, 2*y + 2)
    //   Left   = (2*x,     2*y + 1)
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

            // Standard CW/CCW consistent orientation around opaque region (opaque on right of edge)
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
        return Vec::new();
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

    // Select the loop with largest absolute enclosed area (outer silhouette).
    let Some(best_loop) = loops
        .into_iter()
        .max_by(|a, b| {
            polygon_area_abs(a)
                .partial_cmp(&polygon_area_abs(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    else {
        return Vec::new();
    };

    let simplified = simplify_closed_dp(&best_loop, simplify_px.max(0.5));
    let w_f = f64::from(img.width);
    let h_f = f64::from(img.height);
    let mut uv_loop: Vec<Vec2> = simplified
        .into_iter()
        .map(|(px, py)| Vec2::new((px / w_f).clamp(0.0, 1.0), (py / h_f).clamp(0.0, 1.0)))
        .collect();

    // Ensure consistent clockwise winding in top-down UV coordinates (positive signed area)
    let signed_area: f64 = (0..uv_loop.len())
        .map(|i| {
            let a = uv_loop[i];
            let b = uv_loop[(i + 1) % uv_loop.len()];
            a.x * b.y - b.x * a.y
        })
        .sum();
    if signed_area < 0.0 {
        uv_loop.reverse();
    }
    uv_loop
}

fn to_pixel_coords(p: (i32, i32)) -> (f64, f64) {
    // Convert 2x padded grid coordinates back to unpadded pixel coordinates
    (f64::from(p.0) * 0.5 - 0.5, f64::from(p.1) * 0.5 - 0.5)
}

fn polygon_area_abs(pts: &[(f64, f64)]) -> f64 {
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
    sum.abs() * 0.5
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
}
