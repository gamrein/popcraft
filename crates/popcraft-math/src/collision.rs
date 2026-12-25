use crate::vec::Vec3;

/// Tests whether segment `p0 -> p1` properly intersects triangle `(v0, v1, v2)` strictly
/// inside both the segment and triangle (ignoring shared edges/hinges within dimensionless `eps_bary`).
pub fn segment_intersects_triangle(
    p0: Vec3,
    p1: Vec3,
    v0: Vec3,
    v1: Vec3,
    v2: Vec3,
    eps_bary: f64,
) -> bool {
    let dir = p1 - p0;
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    let scale = (dir.len() * e1.cross(e2).len()).max(1.0);
    if det.abs() < 1e-9 * scale {
        return false;
    }
    let inv_det = 1.0 / det;
    let tvec = p0 - v0;
    let bary_u = inv_det * tvec.dot(pvec);
    if bary_u < eps_bary || bary_u > 1.0 - eps_bary {
        return false;
    }
    let qvec = tvec.cross(e1);
    let bary_v = inv_det * dir.dot(qvec);
    if bary_v < eps_bary || bary_u + bary_v > 1.0 - eps_bary {
        return false;
    }
    let hit_t = inv_det * e2.dot(qvec);
    hit_t > eps_bary && hit_t < 1.0 - eps_bary
}

/// Tests whether two 3D triangles properly cross each other (ignoring grazing contacts and
/// coplanar touches within millimeter tolerance `eps_mm`).
pub fn triangles_intersect(a: [Vec3; 3], b: [Vec3; 3], eps_mm: f64) -> bool {
    // Fast AABB reject in world millimeters
    let a_min_x = a[0].x.min(a[1].x).min(a[2].x);
    let a_max_x = a[0].x.max(a[1].x).max(a[2].x);
    let b_min_x = b[0].x.min(b[1].x).min(b[2].x);
    let b_max_x = b[0].x.max(b[1].x).max(b[2].x);
    if a_max_x < b_min_x + eps_mm || b_max_x < a_min_x + eps_mm {
        return false;
    }
    let a_min_y = a[0].y.min(a[1].y).min(a[2].y);
    let a_max_y = a[0].y.max(a[1].y).max(a[2].y);
    let b_min_y = b[0].y.min(b[1].y).min(b[2].y);
    let b_max_y = b[0].y.max(b[1].y).max(b[2].y);
    if a_max_y < b_min_y + eps_mm || b_max_y < a_min_y + eps_mm {
        return false;
    }
    let a_min_z = a[0].z.min(a[1].z).min(a[2].z);
    let a_max_z = a[0].z.max(a[1].z).max(a[2].z);
    let b_min_z = b[0].z.min(b[1].z).min(b[2].z);
    let b_max_z = b[0].z.max(b[1].z).max(b[2].z);
    if a_max_z < b_min_z + eps_mm || b_max_z < a_min_z + eps_mm {
        return false;
    }

    // Use a small dimensionless interior tolerance so large triangles stay sensitive
    // near their borders instead of losing ~51% of their area when eps_mm = 0.1.
    let eps_bary = 1e-4;
    let edges_a = [(a[0], a[1]), (a[1], a[2]), (a[2], a[0])];
    let edges_b = [(b[0], b[1]), (b[1], b[2]), (b[2], b[0])];

    edges_a
        .iter()
        .any(|&(p0, p1)| segment_intersects_triangle(p0, p1, b[0], b[1], b[2], eps_bary))
        || edges_b
            .iter()
            .any(|&(p0, p1)| segment_intersects_triangle(p0, p1, a[0], a[1], a[2], eps_bary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_triangles_are_detected() {
        let a = [
            Vec3::new(-10.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(0.0, 20.0, 0.0),
        ];
        let b = [
            Vec3::new(0.0, 5.0, -10.0),
            Vec3::new(0.0, 5.0, 10.0),
            Vec3::new(0.0, 15.0, 0.0),
        ];
        assert!(triangles_intersect(a, b, 1e-4));
    }

    #[test]
    fn separated_triangles_do_not_collide() {
        let a = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(5.0, 10.0, 0.0),
        ];
        let b = [
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(10.0, 0.0, 5.0),
            Vec3::new(5.0, 10.0, 5.0),
        ];
        assert!(!triangles_intersect(a, b, 1e-4));
    }

    #[test]
    fn near_edge_penetration_is_detected_with_mm_tolerance() {
        let wall = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(100.0, 0.0, 0.0),
            Vec3::new(0.0, 100.0, 0.0),
        ];
        // Pierces at bary_u = 0.05, bary_v = 0.05 (5 mm inside the 100 mm triangle)
        let piercer = [
            Vec3::new(5.0, 5.0, -5.0),
            Vec3::new(5.0, 5.0, 5.0),
            Vec3::new(15.0, 5.0, 5.0),
        ];
        assert!(triangles_intersect(wall, piercer, 0.1));
    }
}
