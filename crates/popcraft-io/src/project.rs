use popcraft_core::{
    CardSpec, Document, EmbeddedTexture, Mechanism, MechanismId, MechanismKind, PanelCutout, Rgb,
    SilhouetteKind, TextureContour,
};
use popcraft_math::Vec2;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

/// Serializes a `Document` into the human-readable, self-contained `.popcraft` text format.
pub fn serialize_project(doc: &Document) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "POPCRAFT_V1");
    let _ = writeln!(s, "title={}", escape_field(&doc.title));
    let _ = writeln!(
        s,
        "card={:.4},{:.4},{:.4},{:.4}",
        doc.card.page_width_mm,
        doc.card.page_height_mm,
        doc.card.paper_thickness_mm,
        doc.card.glue_tab_width_mm
    );
    for m in &doc.mechanisms {
        let parent_str = m.parent.map_or_else(|| "none".to_string(), |p| p.0.to_string());
        let color_str = format!("{},{},{}", m.color.r, m.color.g, m.color.b);
        let name_esc = escape_field(&m.name);
        match m.kind {
            MechanismKind::ParallelBox {
                y_min,
                y_max,
                depth,
                height,
            } => {
                let _ = writeln!(
                    s,
                    "mech={}|{}|{}|{}|box|{y_min:.4},{y_max:.4},{depth:.4},{height:.4}",
                    m.id.0, parent_str, color_str, name_esc
                );
            }
            MechanismKind::ParallelTent {
                y_min,
                y_max,
                base_offset,
                panel_len,
            } => {
                let _ = writeln!(
                    s,
                    "mech={}|{}|{}|{}|tent|{y_min:.4},{y_max:.4},{base_offset:.4},{panel_len:.4}",
                    m.id.0, parent_str, color_str, name_esc
                );
            }
            MechanismKind::VFold {
                y_origin,
                alpha_deg,
                beta_deg,
                length,
            } => {
                let _ = writeln!(
                    s,
                    "mech={}|{}|{}|{}|vfold|{y_origin:.4},{alpha_deg:.4},{beta_deg:.4},{length:.4}",
                    m.id.0, parent_str, color_str, name_esc
                );
            }
            MechanismKind::AsymmetricVFold {
                y_origin,
                alpha_l_deg,
                alpha_r_deg,
                beta_l_deg,
                beta_r_deg,
                length,
            } => {
                let _ = writeln!(
                    s,
                    "mech={}|{}|{}|{}|asym_vfold|{y_origin:.4},{alpha_l_deg:.4},{alpha_r_deg:.4},{beta_l_deg:.4},{beta_r_deg:.4},{length:.4}",
                    m.id.0, parent_str, color_str, name_esc
                );
            }
            MechanismKind::FloatingPlane {
                y_origin,
                width,
                height,
                depth,
                silhouette,
            } => {
                let _ = writeln!(
                    s,
                    "mech={}|{}|{}|{}|floating|{y_origin:.4},{width:.4},{height:.4},{depth:.4},{}",
                    m.id.0,
                    parent_str,
                    color_str,
                    name_esc,
                    silhouette.key()
                );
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
                let arch_flag = u8::from(arched);
                let _ = writeln!(
                    s,
                    "mech={}|{}|{}|{}|tunnel|{y_origin:.4},{width:.4},{height:.4},{window_inset_x:.4},{window_bottom:.4},{window_top:.4},{arch_flag}",
                    m.id.0, parent_str, color_str, name_esc
                );
            }
            MechanismKind::SideWall {
                is_right,
                x_offset,
                y_min,
                y_max,
                height,
            } => {
                let side = u8::from(is_right);
                let _ = writeln!(
                    s,
                    "mech={}|{}|{}|{}|sidewall|{side},{x_offset:.4},{y_min:.4},{y_max:.4},{height:.4}",
                    m.id.0, parent_str, color_str, name_esc
                );
            }
            MechanismKind::GableHouse {
                y_min,
                y_max,
                width,
                wall_height,
                roof_height,
                eaves_overhang,
            } => {
                let _ = writeln!(
                    s,
                    "mech={}|{}|{}|{}|gable_house|{y_min:.4},{y_max:.4},{width:.4},{wall_height:.4},{roof_height:.4},{eaves_overhang:.4}",
                    m.id.0, parent_str, color_str, name_esc
                );
            }
        }
        if let Some(ref slot) = m.texture_slot {
            let _ = writeln!(s, "mtex={}|{}", m.id.0, escape_field(slot));
        }
    }
    for t in &doc.textures {
        let _ = writeln!(s, "tex={}|{}", escape_field(&t.slot), t.png_base64);
    }
    if let Some(ref bslot) = doc.base_texture_slot {
        let _ = writeln!(s, "btex={}", escape_field(bslot));
    }
    for c in &doc.contours {
        let pts: Vec<String> = c
            .points_uv
            .iter()
            .map(|p| format!("{:.5},{:.5}", p.x, p.y))
            .collect();
        let _ = writeln!(s, "contour={}|{}", escape_field(&c.slot), pts.join(";"));
        for hole in &c.holes_uv {
            let hpts: Vec<String> = hole
                .iter()
                .map(|p| format!("{:.5},{:.5}", p.x, p.y))
                .collect();
            let _ = writeln!(s, "hole={}|{}", escape_field(&c.slot), hpts.join(";"));
        }
    }
    for cut in &doc.cutouts {
        let _ = writeln!(
            s,
            "cutout={}|{:.5},{:.5},{:.5},{:.5},{},{}|{}",
            escape_field(&cut.slot),
            cut.u0,
            cut.v0,
            cut.u1,
            cut.v1,
            u8::from(cut.arched),
            u8::from(cut.hinged_left),
            escape_field(&cut.label)
        );
    }
    s
}

/// Deserializes a `.popcraft` project string back into a `Document`.
pub fn deserialize_project(input: &str) -> Result<Document, String> {
    let mut lines = input.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let header = lines.next().ok_or("Leere Projektdatei")?;
    if header != "POPCRAFT_V1" {
        return Err(format!("Unbekanntes Projektformat: {header}"));
    }

    let mut title = "PopCraft Karte".to_string();
    let mut card = CardSpec::default();
    let mut mechanisms = Vec::new();
    let mut textures = Vec::new();
    let mut base_texture_slot = None;
    let mut contours = Vec::new();
    let mut cutouts = Vec::new();
    let mut max_id = 0u32;

    for line in lines {
        if let Some(val) = line.strip_prefix("title=") {
            title = unescape_field(val);
        } else if let Some(val) = line.strip_prefix("card=") {
            let nums = parse_f64_list(val, 4)?;
            card = CardSpec {
                page_width_mm: nums[0],
                page_height_mm: nums[1],
                paper_thickness_mm: nums[2],
                glue_tab_width_mm: nums[3],
            };
        } else if let Some(val) = line.strip_prefix("mech=") {
            let parts: Vec<&str> = val.split('|').collect();
            if parts.len() != 6 {
                return Err(format!("Ungültige Mechanismus-Zeile: {line}"));
            }
            let id_num: u32 = parts[0]
                .parse()
                .map_err(|_| format!("Ungültige ID: {}", parts[0]))?;
            max_id = max_id.max(id_num);
            let parent = if parts[1] == "none" {
                None
            } else {
                let pid: u32 = parts[1]
                    .parse()
                    .map_err(|_| format!("Ungültige Parent-ID: {}", parts[1]))?;
                Some(MechanismId(pid))
            };
            let rgb_parts: Vec<u8> = parts[2]
                .split(',')
                .map(|c| c.parse::<u8>().map_err(|_| format!("Ungültige Farbe: {c}")))
                .collect::<Result<Vec<_>, _>>()?;
            if rgb_parts.len() != 3 {
                return Err(format!("Ungültiges RGB-Tripel: {}", parts[2]));
            }
            let name = unescape_field(parts[3]);
            let kind = match parts[4] {
                "box" => {
                    let nums = parse_f64_list(parts[5], 4)?;
                    MechanismKind::ParallelBox {
                        y_min: nums[0],
                        y_max: nums[1],
                        depth: nums[2],
                        height: nums[3],
                    }
                }
                "tent" => {
                    let nums = parse_f64_list(parts[5], 4)?;
                    MechanismKind::ParallelTent {
                        y_min: nums[0],
                        y_max: nums[1],
                        base_offset: nums[2],
                        panel_len: nums[3],
                    }
                }
                "vfold" => {
                    let nums = parse_f64_list(parts[5], 4)?;
                    MechanismKind::VFold {
                        y_origin: nums[0],
                        alpha_deg: nums[1],
                        beta_deg: nums[2],
                        length: nums[3],
                    }
                }
                "asym_vfold" => {
                    let nums = parse_f64_list(parts[5], 6)?;
                    MechanismKind::AsymmetricVFold {
                        y_origin: nums[0],
                        alpha_l_deg: nums[1],
                        alpha_r_deg: nums[2],
                        beta_l_deg: nums[3],
                        beta_r_deg: nums[4],
                        length: nums[5],
                    }
                }
                "floating" => {
                    let fields: Vec<&str> = parts[5].split(',').collect();
                    if fields.len() != 5 {
                        return Err(format!("Ungültige floating-Parameter: {}", parts[5]));
                    }
                    let nums = parse_f64_list(&fields[..4].join(","), 4)?;
                    MechanismKind::FloatingPlane {
                        y_origin: nums[0],
                        width: nums[1],
                        height: nums[2],
                        depth: nums[3],
                        silhouette: SilhouetteKind::from_key(fields[4]),
                    }
                }
                "tunnel" => {
                    let nums = parse_f64_list(parts[5], 7)?;
                    MechanismKind::TunnelFrame {
                        y_origin: nums[0],
                        width: nums[1],
                        height: nums[2],
                        window_inset_x: nums[3],
                        window_bottom: nums[4],
                        window_top: nums[5],
                        arched: nums[6] >= 0.5,
                    }
                }
                "sidewall" => {
                    let nums = parse_f64_list(parts[5], 5)?;
                    MechanismKind::SideWall {
                        is_right: nums[0] >= 0.5,
                        x_offset: nums[1],
                        y_min: nums[2],
                        y_max: nums[3],
                        height: nums[4],
                    }
                }
                "gable_house" => {
                    let nums = parse_f64_list(parts[5], 6)?;
                    MechanismKind::GableHouse {
                        y_min: nums[0],
                        y_max: nums[1],
                        width: nums[2],
                        wall_height: nums[3],
                        roof_height: nums[4],
                        eaves_overhang: nums[5],
                    }
                }
                other => return Err(format!("Unbekannter Mechanismus-Typ: {other}")),
            };
            mechanisms.push(Mechanism {
                id: MechanismId(id_num),
                name,
                color: Rgb::new(rgb_parts[0], rgb_parts[1], rgb_parts[2]),
                parent,
                texture_slot: None,
                kind,
            });
        } else if let Some(val) = line.strip_prefix("mtex=") {
            if let Some((id_str, slot)) = val.split_once('|')
                && let Ok(id_num) = id_str.parse::<u32>()
                && let Some(m) = mechanisms.iter_mut().find(|m| m.id.0 == id_num)
            {
                m.texture_slot = Some(unescape_field(slot));
            }
        } else if let Some(val) = line.strip_prefix("tex=")
            && let Some((slot, b64)) = val.split_once('|')
        {
            textures.push(EmbeddedTexture {
                slot: unescape_field(slot),
                png_base64: b64.to_string(),
            });
        } else if let Some(val) = line.strip_prefix("btex=") {
            base_texture_slot = Some(unescape_field(val));
        } else if let Some(val) = line.strip_prefix("contour=")
            && let Some((slot, pts_str)) = val.split_once('|')
        {
            let mut points_uv = Vec::new();
            for pair in pts_str.split(';').filter(|p| !p.is_empty()) {
                if let Some((us, vs)) = pair.split_once(',')
                    && let (Ok(u), Ok(v)) = (us.parse::<f64>(), vs.parse::<f64>())
                {
                    points_uv.push(Vec2::new(u, v));
                }
            }
            if points_uv.len() >= 3 {
                contours.push(TextureContour {
                    slot: unescape_field(slot),
                    points_uv,
                    holes_uv: Vec::new(),
                });
            }
        } else if let Some(val) = line.strip_prefix("hole=")
            && let Some((slot, pts_str)) = val.split_once('|')
        {
            let slot_name = unescape_field(slot);
            let mut hole_uv = Vec::new();
            for pair in pts_str.split(';').filter(|p| !p.is_empty()) {
                if let Some((us, vs)) = pair.split_once(',')
                    && let (Ok(u), Ok(v)) = (us.parse::<f64>(), vs.parse::<f64>())
                {
                    hole_uv.push(Vec2::new(u, v));
                }
            }
            if hole_uv.len() >= 3 {
                if let Some(existing) = contours.iter_mut().find(|c| c.slot == slot_name) {
                    existing.holes_uv.push(hole_uv);
                } else {
                    contours.push(TextureContour {
                        slot: slot_name,
                        points_uv: Vec::new(),
                        holes_uv: vec![hole_uv],
                    });
                }
            }
        } else if let Some(val) = line.strip_prefix("cutout=") {
            let parts: Vec<&str> = val.split('|').collect();
            if parts.len() == 3
                && let Ok(nums) = parse_f64_list(parts[1], 6)
            {
                cutouts.push(PanelCutout {
                    slot: unescape_field(parts[0]),
                    u0: nums[0],
                    v0: nums[1],
                    u1: nums[2],
                    v1: nums[3],
                    arched: nums[4] >= 0.5,
                    hinged_left: nums[5] >= 0.5,
                    label: unescape_field(parts[2]),
                });
            }
        }
    }

    Ok(Document {
        title,
        card,
        mechanisms,
        textures,
        base_texture_slot,
        contours,
        cutouts,
        next_id: max_id + 1,
    })
}

pub fn write_project(doc: &Document, path: &Path) -> io::Result<()> {
    fs::write(path, serialize_project(doc))
}

pub fn read_project(path: &Path) -> io::Result<Document> {
    let text = fs::read_to_string(path)?;
    deserialize_project(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn parse_f64_list(s: &str, expected: usize) -> Result<Vec<f64>, String> {
    let vals: Vec<f64> = s
        .split(',')
        .map(|p| p.parse::<f64>().map_err(|_| format!("Ungültige Zahl: {p}")))
        .collect::<Result<Vec<_>, _>>()?;
    if vals.len() != expected {
        return Err(format!("Erwartet {expected} Werte, erhalten {}", vals.len()));
    }
    Ok(vals)
}

fn escape_field(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('|', "\\p")
        .replace('\n', "\\n")
}

fn unescape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('p') => out.push('|'),
                Some('n') => out.push('\n'),
                Some('\\') | None => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_roundtrip_preserves_nesting_and_params() {
        let mut doc = Document::sample_stage_card();
        doc.set_base_texture("garden_base");
        doc.set_contour_with_holes(
            "house_front",
            vec![
                Vec2::new(0.0, 1.0),
                Vec2::new(0.5, 0.0),
                Vec2::new(1.0, 1.0),
            ],
            vec![vec![
                Vec2::new(0.4, 0.5),
                Vec2::new(0.4, 0.8),
                Vec2::new(0.6, 0.8),
                Vec2::new(0.6, 0.5),
            ]],
        );
        doc.add_mechanism(
            "Bogenrahmen",
            Rgb::new(190, 170, 140),
            MechanismKind::TunnelFrame {
                y_origin: 70.0,
                width: 88.0,
                height: 66.0,
                window_inset_x: 16.0,
                window_bottom: 10.0,
                window_top: 10.0,
                arched: true,
            },
        );
        doc.add_cutout(PanelCutout {
            slot: "house_front".to_string(),
            u0: 0.4,
            v0: 0.6,
            u1: 0.6,
            v1: 0.9,
            arched: true,
            hinged_left: true,
            label: "Tür".to_string(),
        });
        let text = serialize_project(&doc);
        let loaded = deserialize_project(&text).expect("roundtrip parse should succeed");
        assert_eq!(loaded.title, doc.title);
        assert_eq!(loaded.mechanisms.len(), doc.mechanisms.len());
        assert_eq!(loaded.mechanisms[3].parent, doc.mechanisms[3].parent);
        assert!(matches!(
            loaded.mechanisms.last().map(|m| &m.kind),
            Some(MechanismKind::TunnelFrame { arched: true, .. })
        ));
        assert_eq!(loaded.base_texture_slot.as_deref(), Some("garden_base"));
        assert_eq!(loaded.contours.len(), 1);
        assert_eq!(loaded.contours[0].points_uv.len(), 3);
        assert_eq!(loaded.contours[0].holes_uv.len(), 1);
        assert_eq!(loaded.contours[0].holes_uv[0].len(), 4);
        assert_eq!(loaded.cutouts.len(), 1);
        assert!(loaded.cutouts[0].arched && loaded.cutouts[0].hinged_left);
        assert_eq!(loaded.next_id, doc.next_id);
    }
}
