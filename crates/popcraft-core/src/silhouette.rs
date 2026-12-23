/// Decorative cutout silhouette applied to a `FloatingPlane` billboard (and exported
/// directly as cut lines in SVG/PDF).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SilhouetteKind {
    #[default]
    Rect,
    Gable,
    Arch,
    Pine,
    Crown,
}

impl SilhouetteKind {
    pub const ALL: [Self; 5] = [
        Self::Rect,
        Self::Gable,
        Self::Arch,
        Self::Pine,
        Self::Crown,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rect => "Rechteck",
            Self::Gable => "Haus / Giebel",
            Self::Arch => "Rundbogen / Tor",
            Self::Pine => "Tanne / Baum",
            Self::Crown => "Krone / Zinnen",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Rect => "rect",
            Self::Gable => "gable",
            Self::Arch => "arch",
            Self::Pine => "pine",
            Self::Crown => "crown",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s {
            "gable" => Self::Gable,
            "arch" => Self::Arch,
            "pine" => Self::Pine,
            "crown" => Self::Crown,
            _ => Self::Rect,
        }
    }

    /// Returns the normalized outer silhouette polygon `(u, v)` in `[0, 1] x [0, 1]`,
    /// where `u` runs left-to-right across the mechanism width and `v = 0` is the base hinge
    /// while `v = 1` is the top crest.
    pub fn polygon_uv(self) -> Vec<(f64, f64)> {
        match self {
            Self::Rect => vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
            Self::Gable => vec![
                (0.0, 0.0),
                (1.0, 0.0),
                (1.0, 0.58),
                (0.5, 1.0),
                (0.0, 0.58),
            ],
            Self::Arch => {
                let mut pts = vec![(0.0, 0.0), (1.0, 0.0), (1.0, 0.5)];
                let steps = 12usize;
                for i in 0..=steps {
                    let t = (i as f64) / (steps as f64);
                    let ang = t * std::f64::consts::PI;
                    pts.push((0.5 + 0.5 * ang.cos(), 0.5 + 0.5 * ang.sin()));
                }
                pts
            }
            Self::Pine => vec![
                (0.38, 0.0),
                (0.62, 0.0),
                (0.62, 0.16),
                (1.0, 0.16),
                (0.72, 0.44),
                (0.88, 0.44),
                (0.64, 0.72),
                (0.76, 0.72),
                (0.5, 1.0),
                (0.24, 0.72),
                (0.36, 0.72),
                (0.12, 0.44),
                (0.28, 0.44),
                (0.0, 0.16),
                (0.38, 0.16),
            ],
            Self::Crown => vec![
                (0.0, 0.0),
                (1.0, 0.0),
                (1.0, 1.0),
                (0.82, 1.0),
                (0.82, 0.68),
                (0.60, 0.68),
                (0.60, 1.0),
                (0.40, 1.0),
                (0.40, 0.68),
                (0.18, 0.68),
                (0.18, 1.0),
                (0.0, 1.0),
            ],
        }
    }
}
