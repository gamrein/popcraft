use crate::vec::{Vec2, Vec3};

/// 2D axis-aligned bounding box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BBox2 {
    pub min: Vec2,
    pub max: Vec2,
}

impl BBox2 {
    pub const fn new(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    pub fn from_points(pts: &[Vec2]) -> Option<Self> {
        let first = *pts.first()?;
        let mut b = Self::new(first, first);
        for &p in &pts[1..] {
            b.expand(p);
        }
        Some(b)
    }

    pub fn expand(&mut self, p: Vec2) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
    }

    pub fn width(self) -> f64 {
        (self.max.x - self.min.x).max(0.0)
    }

    pub fn height(self) -> f64 {
        (self.max.y - self.min.y).max(0.0)
    }

    pub fn center(self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    pub fn contains_box(self, inner: Self, eps: f64) -> bool {
        inner.min.x >= self.min.x - eps
            && inner.max.x <= self.max.x + eps
            && inner.min.y >= self.min.y - eps
            && inner.max.y <= self.max.y + eps
    }

    pub fn overlaps(self, other: Self, eps: f64) -> bool {
        self.min.x < other.max.x - eps
            && self.max.x > other.min.x + eps
            && self.min.y < other.max.y - eps
            && self.max.y > other.min.y + eps
    }
}

/// 3D axis-aligned bounding box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BBox3 {
    pub min: Vec3,
    pub max: Vec3,
}

impl BBox3 {
    pub const fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    pub fn from_points(pts: &[Vec3]) -> Option<Self> {
        let first = *pts.first()?;
        let mut b = Self::new(first, first);
        for &p in &pts[1..] {
            b.expand(p);
        }
        Some(b)
    }

    pub fn expand(&mut self, p: Vec3) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.min.z = self.min.z.min(p.z);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
        self.max.z = self.max.z.max(p.z);
    }

    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}
