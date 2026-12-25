//! Pure-Rust universal 3D model loader for PopCraft.
//!
//! Supports:
//! - Wavefront `.obj` + `.mtl` (single or multi-material with `usemtl` & `map_Kd` PNG/BMP/PPM)
//! - Binary glTF 2.0 `.glb` (JSON + BIN chunks with embedded PNG/BMP textures)
//! - `.zip` archives containing `.obj`+`.mtl`+textures or `.glb` (loaded 100% in memory)

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use popcraft_math::{Vec2, Vec3};

use crate::deflate::{is_zip, unzip_all_files};
use crate::error::IoError;
use crate::image_codec::decode_image_bytes;
use crate::popup_baker::{TexturedModel, TexturedTri};
use crate::texture::TextureImage;

/// Loads any supported 3D model file (`.obj`, `.glb`, or `.zip` archive) into a [`TexturedModel`].
pub fn load_textured_model(path: &Path) -> Result<TexturedModel, IoError> {
    let bytes = fs::read(path)?;
    if is_zip(&bytes) {
        return load_from_zip_bytes(&bytes);
    }
    if bytes.len() >= 12 && &bytes[..4] == b"glTF" {
        return load_from_glb_bytes(&bytes);
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map_or_default(str::to_ascii_lowercase);
    if ext == "glb" {
        return load_from_glb_bytes(&bytes);
    }
    let obj_text = String::from_utf8(bytes).map_err(|_| IoError::Parse {
        format: "OBJ",
        line: None,
        message: "OBJ file is not valid UTF-8".to_string(),
    })?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    parse_obj_with_resolver(&obj_text, |rel| {
        let candidate = base_dir.join(rel);
        fs::read(&candidate).ok().or_else(|| {
            let fname = Path::new(rel).file_name()?;
            fs::read(base_dir.join(fname)).ok()
        })
    })
}

/// Loads a `.zip` archive containing either a `.glb` or an `.obj` + `.mtl` + textures in memory.
pub fn load_from_zip_bytes(zip_bytes: &[u8]) -> Result<TexturedModel, IoError> {
    let entries = unzip_all_files(zip_bytes)?;
    if let Some((_, glb_bytes)) = entries.iter().find(|(name, _)| {
        Path::new(name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("glb"))
    }) {
        return load_from_glb_bytes(glb_bytes);
    }

    let (obj_name, obj_bytes) = entries
        .iter()
        .find(|(name, _)| {
            Path::new(name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("obj"))
                && !name.to_ascii_lowercase().contains("__macosx")
        })
        .ok_or_else(|| IoError::Parse {
            format: "ZIP",
            line: None,
            message: "ZIP archive contains neither .obj nor .glb".to_string(),
        })?;

    let obj_dir = obj_name
        .rsplit_once('/')
        .map_or("", |(dir, _)| dir);
    let obj_text = String::from_utf8(obj_bytes.clone()).map_err(|_| IoError::Parse {
        format: "OBJ",
        line: None,
        message: "OBJ inside ZIP is not valid UTF-8".to_string(),
    })?;

    parse_obj_with_resolver(&obj_text, |rel| {
        let norm_rel = rel.replace('\\', "/");
        let joined = if obj_dir.is_empty() {
            norm_rel.clone()
        } else {
            format!("{obj_dir}/{norm_rel}")
        };
        let joined_lower = joined.to_ascii_lowercase();
        let rel_lower = norm_rel.to_ascii_lowercase();
        let base_lower = norm_rel
            .rsplit('/')
            .next()
            .unwrap_or(&norm_rel)
            .to_ascii_lowercase();

        // 1. Exact relative path match
        if let Some((_, b)) = entries
            .iter()
            .find(|(n, _)| n.to_ascii_lowercase() == joined_lower)
        {
            return Some(b.clone());
        }
        // 2. Suffix match
        if let Some((_, b)) = entries
            .iter()
            .find(|(n, _)| n.to_ascii_lowercase().ends_with(&rel_lower))
        {
            return Some(b.clone());
        }
        // 3. Filename basename match
        entries
            .iter()
            .find(|(n, _)| {
                n.rsplit('/')
                    .next()
                    .unwrap_or(n)
                    .to_ascii_lowercase()
                    == base_lower
            })
            .map(|(_, b)| b.clone())
    })
}

fn parse_obj_with_resolver<F>(obj_text: &str, mut resolve_file: F) -> Result<TexturedModel, IoError>
where
    F: FnMut(&str) -> Option<Vec<u8>>,
{
    let mut positions = Vec::new();
    let mut texcoords = Vec::new();
    let mut mtl_files = Vec::new();
    let mut raw_tris: Vec<([Vec3; 3], [Vec2; 3], Option<String>)> = Vec::new();
    let mut active_mtl: Option<String> = None;

    for raw_line in obj_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };
        match keyword {
            "mtllib" => {
                if let Some(name) = line.strip_prefix("mtllib").map(str::trim)
                    && !name.is_empty()
                {
                    mtl_files.push(name.to_string());
                }
            }
            "usemtl" => {
                if let Some(name) = line.strip_prefix("usemtl").map(str::trim)
                    && !name.is_empty()
                {
                    active_mtl = Some(name.to_string());
                }
            }
            "v" => {
                let x = parse_next_f64(&mut parts)?;
                let y = parse_next_f64(&mut parts)?;
                let z = parse_next_f64(&mut parts)?;
                positions.push(Vec3::new(x, y, z));
            }
            "vt" => {
                let u = parse_next_f64(&mut parts)?;
                let v = parse_next_f64(&mut parts).unwrap_or(0.0);
                texcoords.push(Vec2::new(u, v));
            }
            "f" => {
                let mut face_items = Vec::new();
                for tok in parts {
                    let mut segs = tok.split('/');
                    let vi_raw: isize = segs
                        .next()
                        .ok_or_else(|| IoError::Parse {
                            format: "OBJ",
                            line: None,
                            message: format!("missing vertex index in '{tok}'"),
                        })?
                        .parse()
                        .map_err(|_| IoError::Parse {
                            format: "OBJ",
                            line: None,
                            message: format!("invalid vertex index in '{tok}'"),
                        })?;
                    let vi = resolve_index(vi_raw, positions.len())?;
                    let ti = segs
                        .next()
                        .filter(|s| !s.is_empty())
                        .and_then(|s| s.parse::<isize>().ok())
                        .and_then(|raw| resolve_index(raw, texcoords.len()).ok());
                    face_items.push((vi, ti));
                }
                for i in 1..face_items.len().saturating_sub(1) {
                    let (v0, t0) = face_items[0];
                    let (v1, t1) = face_items[i];
                    let (v2, t2) = face_items[i + 1];
                    raw_tris.push((
                        [positions[v0], positions[v1], positions[v2]],
                        [
                            t0.map_or(Vec2::ZERO, |idx| texcoords[idx]),
                            t1.map_or(Vec2::ZERO, |idx| texcoords[idx]),
                            t2.map_or(Vec2::ZERO, |idx| texcoords[idx]),
                        ],
                        active_mtl.clone(),
                    ));
                }
            }
            _ => {}
        }
    }

    if positions.is_empty() || raw_tris.is_empty() {
        return Err(IoError::Parse {
            format: "OBJ",
            line: None,
            message: "OBJ contains no geometry".to_string(),
        });
    }

    // Parse all referenced MTL files into material -> (map_Kd path, Kd color)
    let mut mtl_textures: HashMap<String, usize> = HashMap::new();
    let mut loaded_textures: Vec<TextureImage> = Vec::new();
    let mut loaded_tex_names: Vec<String> = Vec::new();

    for mtl_name in &mtl_files {
        if let Some(mtl_bytes) = resolve_file(mtl_name)
            && let Ok(mtl_text) = String::from_utf8(mtl_bytes)
        {
            let mut cur_mat: Option<String> = None;
            let mut cur_kd: [u8; 3] = [212, 198, 178];
            let mut cur_has_map = false;

            let flush_solid = |mat: &Option<String>,
                               kd: [u8; 3],
                               has_map: bool,
                               mtl_textures: &mut HashMap<String, usize>,
                               loaded_textures: &mut Vec<TextureImage>,
                               loaded_tex_names: &mut Vec<String>| {
                if !has_map
                    && let Some(mname) = mat
                    && !mtl_textures.contains_key(mname)
                {
                    let idx = loaded_textures.len();
                    loaded_textures.push(solid_texture(kd));
                    loaded_tex_names.push(String::new());
                    mtl_textures.insert(mname.clone(), idx);
                }
            };

            for raw in mtl_text.lines() {
                let line = raw.trim();
                let lower = line.to_ascii_lowercase();
                if let Some(name) = lower
                    .starts_with("newmtl")
                    .then(|| line[6..].trim())
                    .filter(|s| !s.is_empty())
                {
                    flush_solid(
                        &cur_mat,
                        cur_kd,
                        cur_has_map,
                        &mut mtl_textures,
                        &mut loaded_textures,
                        &mut loaded_tex_names,
                    );
                    cur_mat = Some(name.to_ascii_lowercase());
                    cur_kd = [212, 198, 178];
                    cur_has_map = false;
                } else if lower.starts_with("kd ") {
                    let rest = &line[3..];
                    let mut p = rest.split_whitespace();
                    if let (Ok(r), Ok(g), Ok(b)) = (
                        parse_next_f64(&mut p),
                        parse_next_f64(&mut p),
                        parse_next_f64(&mut p),
                    ) {
                        cur_kd = [
                            (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                            (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                            (b.clamp(0.0, 1.0) * 255.0).round() as u8,
                        ];
                    }
                } else if lower.starts_with("map_kd ") || lower.starts_with("map_kd\t") {
                    let tex_ref = extract_mtl_tex_path(&line[6..]);
                    if !tex_ref.is_empty()
                        && let Some(img_bytes) = resolve_file(tex_ref)
                        && let Ok(img) = decode_image_bytes(&img_bytes)
                    {
                        let idx = loaded_textures.len();
                        loaded_textures.push(img);
                        loaded_tex_names.push(tex_ref.to_string());
                        if let Some(ref mname) = cur_mat {
                            mtl_textures.insert(mname.clone(), idx);
                        }
                        cur_has_map = true;
                    }
                }
            }
            flush_solid(
                &cur_mat,
                cur_kd,
                cur_has_map,
                &mut mtl_textures,
                &mut loaded_textures,
                &mut loaded_tex_names,
            );
        }
    }

    if loaded_textures.is_empty() {
        loaded_textures.push(solid_texture([216, 204, 184]));
        loaded_tex_names.push(String::new());
    }
    let fallback_idx = pick_best_albedo_index(&loaded_textures, &loaded_tex_names);

    let tris: Vec<TexturedTri> = raw_tris
        .into_iter()
        .map(|(verts, uvs, mat)| {
            let tex_idx = mat
                .as_ref()
                .and_then(|m| mtl_textures.get(&m.to_ascii_lowercase()).copied())
                .unwrap_or(fallback_idx);
            let final_idx = if is_likely_normal_map(&loaded_textures[tex_idx])
                && !is_likely_normal_map(&loaded_textures[fallback_idx])
            {
                fallback_idx
            } else {
                tex_idx
            };
            TexturedTri {
                verts,
                uvs,
                tex_idx: final_idx,
            }
        })
        .collect();

    let primary = loaded_textures.remove(0);
    let mut model = TexturedModel {
        tris,
        texture: primary,
        extra_textures: loaded_textures,
        min: Vec3::ZERO,
        max: Vec3::ZERO,
    };
    model.recompute_bounds();
    Ok(model)
}

/// Pure-Rust binary glTF 2.0 (`.glb`) loader supporting embedded PNG/BMP textures and multi-primitive meshes.
pub fn load_from_glb_bytes(bytes: &[u8]) -> Result<TexturedModel, IoError> {
    if bytes.len() < 20 || &bytes[..4] != b"glTF" {
        return Err(glb_err("invalid GLB magic header"));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return Err(glb_err(&format!("unsupported GLB version {version}")));
    }

    let mut pos = 12usize;
    let mut json_slice: Option<&str> = None;
    let mut bin_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let chunk_len = u32::from_le_bytes([
            bytes[pos],
            bytes[pos + 1],
            bytes[pos + 2],
            bytes[pos + 3],
        ]) as usize;
        let chunk_type = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(chunk_len).min(bytes.len());
        if chunk_type == b"JSON" {
            json_slice = std::str::from_utf8(&bytes[data_start..data_end]).ok();
        } else if chunk_type == b"BIN\0" {
            bin_slice = Some(&bytes[data_start..data_end]);
        }
        pos = data_end;
    }

    let json_text = json_slice.ok_or_else(|| glb_err("missing JSON chunk"))?;
    let bin = bin_slice.ok_or_else(|| glb_err("missing BIN chunk"))?;
    let root = parse_json(json_text).map_err(|m| glb_err(&m))?;

    // Parse bufferViews
    let buffer_views = root.get_array("bufferViews").unwrap_or(&[]);
    let accessors = root.get_array("accessors").unwrap_or(&[]);
    let images_json = root.get_array("images").unwrap_or(&[]);
    let textures_json = root.get_array("textures").unwrap_or(&[]);
    let materials_json = root.get_array("materials").unwrap_or(&[]);
    let meshes_json = root.get_array("meshes").unwrap_or(&[]);

    // Decode embedded images and keep their glTF names for smart albedo selection
    let mut decoded_images: Vec<TextureImage> = Vec::new();
    let mut image_names: Vec<String> = Vec::new();
    for img_val in images_json {
        let img_name = img_val.get_str("name").unwrap_or("").to_string();
        if let Some(bv_idx) = img_val.get_usize("bufferView")
            && let Some(bv) = buffer_views.get(bv_idx)
        {
            let off = bv.get_usize("byteOffset").unwrap_or(0);
            let len = bv.get_usize("byteLength").unwrap_or(0);
            if let Some(slice) = bin.get(off..off.saturating_add(len))
                && let Ok(img) = decode_image_bytes(slice)
            {
                decoded_images.push(img);
                image_names.push(img_name);
                continue;
            }
        }
        decoded_images.push(solid_texture([212, 198, 178]));
        image_names.push(img_name);
    }
    if decoded_images.is_empty() {
        decoded_images.push(solid_texture([212, 198, 178]));
        image_names.push(String::new());
    }
    let fallback_albedo = pick_best_albedo_index(&decoded_images, &image_names);

    let texture_source = |tex_obj: &JsonVal| -> Option<usize> {
        tex_obj
            .get_usize("index")
            .and_then(|tex_i| textures_json.get(tex_i))
            .and_then(|t| {
                t.get_usize("source").or_else(|| {
                    t.get_obj("extensions")
                        .and_then(|ext| ext.get_obj("KHR_texture_basisu"))
                        .and_then(|b| b.get_usize("source"))
                })
            })
            .filter(|&src| src < decoded_images.len())
    };

    let material_to_img = |mat_idx: usize| -> usize {
        let picked = materials_json.get(mat_idx).and_then(|m| {
            m.get_obj("pbrMetallicRoughness")
                .and_then(|pbr| pbr.get_obj("baseColorTexture"))
                .and_then(texture_source)
                .or_else(|| {
                    m.get_obj("extensions")
                        .and_then(|ext| ext.get_obj("KHR_materials_pbrSpecularGlossiness"))
                        .and_then(|sg| sg.get_obj("diffuseTexture"))
                        .and_then(texture_source)
                })
        });
        let idx = picked.unwrap_or(fallback_albedo);
        if is_likely_normal_map(&decoded_images[idx])
            && !is_likely_normal_map(&decoded_images[fallback_albedo])
        {
            fallback_albedo
        } else {
            idx
        }
    };

    let mut tris = Vec::new();
    for mesh in meshes_json {
        for prim in mesh.get_array("primitives").unwrap_or(&[]) {
            let Some(attrs) = prim.get_obj("attributes") else {
                continue;
            };
            let Some(pos_acc_idx) = attrs.get_usize("POSITION") else {
                continue;
            };
            let positions = read_vec3_accessor(bin, buffer_views, accessors, pos_acc_idx)?;
            let uvs = attrs
                .get_usize("TEXCOORD_0")
                .and_then(|idx| read_vec2_accessor(bin, buffer_views, accessors, idx).ok())
                .unwrap_or_else(|| vec![Vec2::ZERO; positions.len()]);

            let indices: Vec<usize> = if let Some(idx_acc) = prim.get_usize("indices") {
                read_indices_accessor(bin, buffer_views, accessors, idx_acc)?
            } else {
                (0..positions.len()).collect()
            };

            let tex_idx = prim
                .get_usize("material")
                .map_or(fallback_albedo, material_to_img);

            for tri_i in indices.as_chunks::<3>().0 {
                let (i0, i1, i2) = (tri_i[0], tri_i[1], tri_i[2]);
                if i0 < positions.len() && i1 < positions.len() && i2 < positions.len() {
                    // glTF V is top-down (0 = top); our TextureImage::sample_uv expects OBJ bottom-up V
                    let uv0 = uvs.get(i0).copied().unwrap_or(Vec2::ZERO);
                    let uv1 = uvs.get(i1).copied().unwrap_or(Vec2::ZERO);
                    let uv2 = uvs.get(i2).copied().unwrap_or(Vec2::ZERO);
                    tris.push(TexturedTri {
                        verts: [positions[i0], positions[i1], positions[i2]],
                        uvs: [
                            Vec2::new(uv0.x, 1.0 - uv0.y),
                            Vec2::new(uv1.x, 1.0 - uv1.y),
                            Vec2::new(uv2.x, 1.0 - uv2.y),
                        ],
                        tex_idx,
                    });
                }
            }
        }
    }

    if tris.is_empty() {
        return Err(glb_err("GLB contains no triangle primitives"));
    }

    let primary = decoded_images.remove(0);
    let mut model = TexturedModel {
        tris,
        texture: primary,
        extra_textures: decoded_images,
        min: Vec3::ZERO,
        max: Vec3::ZERO,
    };
    model.recompute_bounds();
    Ok(model)
}

fn read_vec3_accessor(
    bin: &[u8],
    bvs: &[JsonVal],
    accs: &[JsonVal],
    acc_idx: usize,
) -> Result<Vec<Vec3>, IoError> {
    let acc = accs.get(acc_idx).ok_or_else(|| glb_err("invalid POSITION accessor"))?;
    let bv_idx = acc.get_usize("bufferView").ok_or_else(|| glb_err("missing POSITION bufferView"))?;
    let bv = bvs.get(bv_idx).ok_or_else(|| glb_err("invalid POSITION bufferView"))?;
    let count = acc.get_usize("count").unwrap_or(0);
    let base = bv.get_usize("byteOffset").unwrap_or(0) + acc.get_usize("byteOffset").unwrap_or(0);
    let stride = bv.get_usize("byteStride").unwrap_or(12).max(12);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = base + i * stride;
        let sl = bin.get(off..off + 12).ok_or_else(|| glb_err("truncated POSITION buffer"))?;
        let x = f64::from(f32::from_le_bytes([sl[0], sl[1], sl[2], sl[3]]));
        let y = f64::from(f32::from_le_bytes([sl[4], sl[5], sl[6], sl[7]]));
        let z = f64::from(f32::from_le_bytes([sl[8], sl[9], sl[10], sl[11]]));
        out.push(Vec3::new(x, y, z));
    }
    Ok(out)
}

fn read_vec2_accessor(
    bin: &[u8],
    bvs: &[JsonVal],
    accs: &[JsonVal],
    acc_idx: usize,
) -> Result<Vec<Vec2>, IoError> {
    let acc = accs.get(acc_idx).ok_or_else(|| glb_err("invalid TEXCOORD accessor"))?;
    let bv_idx = acc.get_usize("bufferView").ok_or_else(|| glb_err("missing TEXCOORD bufferView"))?;
    let bv = bvs.get(bv_idx).ok_or_else(|| glb_err("invalid TEXCOORD bufferView"))?;
    let count = acc.get_usize("count").unwrap_or(0);
    let base = bv.get_usize("byteOffset").unwrap_or(0) + acc.get_usize("byteOffset").unwrap_or(0);
    let stride = bv.get_usize("byteStride").unwrap_or(8).max(8);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = base + i * stride;
        let sl = bin.get(off..off + 8).ok_or_else(|| glb_err("truncated TEXCOORD buffer"))?;
        let u = f64::from(f32::from_le_bytes([sl[0], sl[1], sl[2], sl[3]]));
        let v = f64::from(f32::from_le_bytes([sl[4], sl[5], sl[6], sl[7]]));
        out.push(Vec2::new(u, v));
    }
    Ok(out)
}

fn read_indices_accessor(
    bin: &[u8],
    bvs: &[JsonVal],
    accs: &[JsonVal],
    acc_idx: usize,
) -> Result<Vec<usize>, IoError> {
    let acc = accs.get(acc_idx).ok_or_else(|| glb_err("invalid indices accessor"))?;
    let bv_idx = acc.get_usize("bufferView").ok_or_else(|| glb_err("missing indices bufferView"))?;
    let bv = bvs.get(bv_idx).ok_or_else(|| glb_err("invalid indices bufferView"))?;
    let count = acc.get_usize("count").unwrap_or(0);
    let comp_type = acc.get_usize("componentType").unwrap_or(5123);
    let base = bv.get_usize("byteOffset").unwrap_or(0) + acc.get_usize("byteOffset").unwrap_or(0);
    let mut out = Vec::with_capacity(count);
    match comp_type {
        5121 => {
            for i in 0..count {
                let b = *bin.get(base + i).ok_or_else(|| glb_err("truncated u8 indices"))?;
                out.push(usize::from(b));
            }
        }
        5123 => {
            for i in 0..count {
                let off = base + i * 2;
                let sl = bin.get(off..off + 2).ok_or_else(|| glb_err("truncated u16 indices"))?;
                out.push(usize::from(u16::from_le_bytes([sl[0], sl[1]])));
            }
        }
        5125 => {
            for i in 0..count {
                let off = base + i * 4;
                let sl = bin.get(off..off + 4).ok_or_else(|| glb_err("truncated u32 indices"))?;
                out.push(u32::from_le_bytes([sl[0], sl[1], sl[2], sl[3]]) as usize);
            }
        }
        other => return Err(glb_err(&format!("unsupported index componentType {other}"))),
    }
    Ok(out)
}

fn solid_texture(rgb: [u8; 3]) -> TextureImage {
    let mut rgba = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    TextureImage {
        width: 4,
        height: 4,
        rgba,
    }
}

fn glb_err(message: &str) -> IoError {
    IoError::Parse {
        format: "GLB",
        line: None,
        message: message.to_string(),
    }
}

fn parse_next_f64<'a>(parts: &mut impl Iterator<Item = &'a str>) -> Result<f64, IoError> {
    parts
        .next()
        .ok_or_else(|| IoError::Parse {
            format: "OBJ",
            line: None,
            message: "missing float component".to_string(),
        })?
        .parse::<f64>()
        .map_err(|_| IoError::Parse {
            format: "OBJ",
            line: None,
            message: "invalid float value".to_string(),
        })
}

fn resolve_index(raw: isize, len: usize) -> Result<usize, IoError> {
    let idx = match raw.cmp(&0) {
        std::cmp::Ordering::Greater => raw - 1,
        std::cmp::Ordering::Less => len.cast_signed() + raw,
        std::cmp::Ordering::Equal => -1,
    };
    if idx < 0 || idx >= len.cast_signed() {
        return Err(IoError::Parse {
            format: "OBJ",
            line: None,
            message: format!("index {raw} out of bounds (len={len})"),
        });
    }
    Ok(idx.cast_unsigned())
}

fn extract_mtl_tex_path(rest: &str) -> &str {
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        return "";
    }
    let bytes = trimmed.as_bytes();
    let mut cursor = 0usize;
    let next_tok = |pos: &mut usize| -> Option<(usize, &'static str, &str)> {
        while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
        if *pos >= bytes.len() {
            return None;
        }
        let start = *pos;
        while *pos < bytes.len() && !bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
        Some((start, "", &trimmed[start..*pos]))
    };

    while let Some((start, _, tok)) = next_tok(&mut cursor) {
        match tok {
            "-blendu" | "-blendv" | "-cc" | "-clamp" | "-imfchan" | "-texres" | "-bm" => {
                let _ = next_tok(&mut cursor);
            }
            "-mm" => {
                let _ = next_tok(&mut cursor);
                let _ = next_tok(&mut cursor);
            }
            "-o" | "-s" | "-t" => {
                for _ in 0..3 {
                    let saved = cursor;
                    if let Some((_, _, ntok)) = next_tok(&mut cursor) {
                        if ntok.parse::<f64>().is_err() {
                            cursor = saved;
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }
            _ => {
                let tail = trimmed[start..].trim();
                if let Some(inner) = tail.strip_prefix('"')
                    && let Some(end_q) = inner.find('"')
                {
                    return inner[..end_q].trim();
                }
                return tail;
            }
        }
    }
    ""
}

fn is_data_map_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|tok| !tok.is_empty())
        .any(|tok| {
            matches!(
                tok,
                "normal"
                    | "normals"
                    | "norm"
                    | "nrm"
                    | "bump"
                    | "rough"
                    | "roughness"
                    | "metal"
                    | "metallic"
                    | "metalness"
                    | "orm"
                    | "mr"
                    | "ao"
                    | "ambient"
                    | "occlusion"
                    | "height"
                    | "displace"
                    | "displacement"
                    | "specular"
                    | "spec"
                    | "gloss"
                    | "glossiness"
                    | "emissive"
            )
        })
}

fn is_albedo_map_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|tok| !tok.is_empty())
        .any(|tok| {
            matches!(
                tok,
                "albedo" | "basecolor" | "diffuse" | "color" | "col" | "kd"
            )
        })
        || lower.contains("base_color")
}

fn is_solid_like(img: &TextureImage) -> bool {
    if img.width <= 4 && img.height <= 4 {
        return true;
    }
    let sx = (img.width / 8).max(1);
    let sy = (img.height / 8).max(1);
    let first = img.get_pixel(0, 0);
    let mut diffs = 0u32;
    let mut y = 0u32;
    while y < img.height {
        let mut x = 0u32;
        while x < img.width {
            let p = img.get_pixel(x, y);
            if p[0].abs_diff(first[0]) > 4
                || p[1].abs_diff(first[1]) > 4
                || p[2].abs_diff(first[2]) > 4
            {
                diffs += 1;
            }
            x += sx;
        }
        y += sy;
    }
    diffs == 0
}

/// Detects tangent-space normal maps whose opaque pixels cluster tightly around neutral `(128,128,255)`
/// without falsely rejecting blue albedos such as sky, water, or slate roofs.
fn is_likely_normal_map(img: &TextureImage) -> bool {
    if img.width == 0 || img.height == 0 {
        return false;
    }
    let step_x = (img.width / 16).max(1);
    let step_y = (img.height / 16).max(1);
    let mut total = 0u64;
    let mut neutral_normal = 0u64;
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;

    let mut y = 0u32;
    while y < img.height {
        let mut x = 0u32;
        while x < img.width {
            let p = img.get_pixel(x, y);
            if p[3] >= 128 {
                total += 1;
                sum_r += u64::from(p[0]);
                sum_g += u64::from(p[1]);
                sum_b += u64::from(p[2]);
                if p[2] >= 180
                    && p[2] > p[0].saturating_add(24)
                    && p[2] > p[1].saturating_add(24)
                    && p[0].abs_diff(128) <= 64
                    && p[1].abs_diff(128) <= 64
                {
                    neutral_normal += 1;
                }
            }
            x += step_x;
        }
        y += step_y;
    }
    if total == 0 {
        return false;
    }
    let avg_r = sum_r as f64 / total as f64;
    let avg_g = sum_g as f64 / total as f64;
    let avg_b = sum_b as f64 / total as f64;
    let frac = neutral_normal as f64 / total as f64;
    frac >= 0.70 && avg_b >= 200.0 && (avg_r - 128.0).abs() <= 30.0 && (avg_g - 128.0).abs() <= 30.0
}

fn pick_best_albedo_index(images: &[TextureImage], names: &[String]) -> usize {
    let mut best_idx = 0usize;
    let mut best_score = i32::MIN;
    for (idx, img) in images.iter().enumerate() {
        let name = names.get(idx).map_or("", String::as_str);
        let mut score = 0i32;
        if is_albedo_map_name(name) {
            score += 40;
        }
        if is_data_map_name(name) {
            score -= 60;
        }
        if is_likely_normal_map(img) {
            score -= 100;
        }
        if !is_solid_like(img) {
            score += 20;
        }
        if img.width >= 64 && img.height >= 64 {
            score += 10;
        }
        if score > best_score {
            best_score = score;
            best_idx = idx;
        }
    }
    best_idx
}

// ---------------------------------------------------------------------------
// Minimal zero-dependency JSON parser for glTF 2.0 headers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum JsonVal {
    Other,
    Str(String),
    Num(f64),
    Arr(Vec<JsonVal>),
    Obj(HashMap<String, JsonVal>),
}

impl JsonVal {
    fn get_obj(&self, key: &str) -> Option<&Self> {
        if let Self::Obj(map) = self {
            map.get(key)
        } else {
            None
        }
    }

    fn get_str(&self, key: &str) -> Option<&str> {
        if let Some(Self::Str(s)) = self.get_obj(key) {
            Some(s.as_str())
        } else {
            None
        }
    }

    fn get_array(&self, key: &str) -> Option<&[Self]> {
        if let Some(Self::Arr(arr)) = self.get_obj(key) {
            Some(arr.as_slice())
        } else {
            None
        }
    }

    fn get_usize(&self, key: &str) -> Option<usize> {
        if let Some(Self::Num(n)) = self.get_obj(key)
            && *n >= 0.0
        {
            Some(*n as usize)
        } else {
            None
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

fn parse_json(text: &str) -> Result<JsonVal, String> {
    let mut p = JsonParser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    p.parse_val()
}

impl JsonParser<'_> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn parse_val(&mut self) -> Result<JsonVal, String> {
        match self.peek() {
            Some(b'{') => self.parse_obj(),
            Some(b'[') => self.parse_arr(),
            Some(b'"') => self.parse_str().map(JsonVal::Str),
            Some(b't') if self.bytes.get(self.pos..self.pos + 4) == Some(b"true") => {
                self.pos += 4;
                Ok(JsonVal::Other)
            }
            Some(b'n') if self.bytes.get(self.pos..self.pos + 4) == Some(b"null") => {
                self.pos += 4;
                Ok(JsonVal::Other)
            }
            Some(b'f') if self.bytes.get(self.pos..self.pos + 5) == Some(b"false") => {
                self.pos += 5;
                Ok(JsonVal::Other)
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => self.parse_num(),
            other => Err(format!("unexpected JSON token {other:?} at {}", self.pos)),
        }
    }

    fn parse_obj(&mut self) -> Result<JsonVal, String> {
        self.pos += 1; // '{'
        let mut map = HashMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonVal::Obj(map));
        }
        loop {
            let key = self.parse_str()?;
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at {}", self.pos));
            }
            self.pos += 1;
            let val = self.parse_val()?;
            map.insert(key, val);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                other => return Err(format!("expected ',' or '}}' got {other:?}")),
            }
        }
        Ok(JsonVal::Obj(map))
    }

    fn parse_arr(&mut self) -> Result<JsonVal, String> {
        self.pos += 1; // '['
        let mut arr = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonVal::Arr(arr));
        }
        loop {
            arr.push(self.parse_val()?);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                other => return Err(format!("expected ',' or ']' got {other:?}")),
            }
        }
        Ok(JsonVal::Arr(arr))
    }

    fn parse_str(&mut self) -> Result<String, String> {
        self.skip_ws();
        if self.bytes.get(self.pos) != Some(&b'"') {
            return Err(format!("expected '\"' at {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' && self.pos < self.bytes.len() {
                let esc = self.bytes[self.pos];
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    other => out.push(char::from(other)),
                }
            } else {
                out.push(char::from(b));
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_num(&mut self) -> Result<JsonVal, String> {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.bytes.len()
            && matches!(
                self.bytes[self.pos],
                b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
            )
        {
            self.pos += 1;
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| "bad utf8 num")?;
        s.parse::<f64>()
            .map(JsonVal::Num)
            .map_err(|_| format!("invalid JSON number '{s}'"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_map_is_detected_and_never_picked_over_albedo() {
        let mut nrm = vec![0u8; 8 * 8 * 4];
        for px in nrm.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[128, 130, 252, 255]);
        }
        let normal_img = TextureImage::new(8, 8, nrm).expect("normal");
        assert!(is_likely_normal_map(&normal_img));

        let mut alb = vec![0u8; 8 * 8 * 4];
        for (i, px) in alb.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = (i * 3) as u8;
            px.copy_from_slice(&[150u8.saturating_add(v % 40), 98, 65, 255]);
        }
        let albedo_img = TextureImage::new(8, 8, alb).expect("albedo");
        assert!(!is_likely_normal_map(&albedo_img));

        let chosen = pick_best_albedo_index(
            &[normal_img, albedo_img],
            &["house_normal.png".to_string(), "house_albedo.png".to_string()],
        );
        assert_eq!(chosen, 1);
    }

    #[test]
    fn mtl_flag_stripping_handles_scale_and_quotes() {
        assert_eq!(
            extract_mtl_tex_path("-s 1 1 1 -o 0 0 0 fairytale_albedo.png"),
            "fairytale_albedo.png"
        );
        assert_eq!(
            extract_mtl_tex_path("-bm 0.5 \"my house color.png\""),
            "my house color.png"
        );
        assert_eq!(extract_mtl_tex_path("plain_tex.png"), "plain_tex.png");
        assert_eq!(extract_mtl_tex_path("-o 0.5 0.5 0.5 0.5.png"), "0.5.png");
    }

    #[test]
    fn data_map_name_uses_word_boundaries_and_keeps_blue_albedo() {
        assert!(!is_data_map_name("cacao_roof.png"));
        assert!(!is_data_map_name("aspect_wall.png"));
        assert!(!is_data_map_name("enorm_castle.png"));
        assert!(is_data_map_name("castle_normal.png"));
        assert!(is_data_map_name("roof_ao.png"));
        assert!(is_data_map_name("stone-roughness.png"));

        // Slate-blue / sky albedo (R and G well below 128) must NOT be rejected as a normal map
        let slate = [65u8, 92, 185, 255].repeat(8 * 8);
        let slate_img = TextureImage::new(8, 8, slate).expect("slate");
        assert!(!is_likely_normal_map(&slate_img));
    }
}
