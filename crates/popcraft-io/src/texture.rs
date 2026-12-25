use popcraft_math::Vec2;

/// Uncompressed 8-bit RGBA image stored top-to-bottom, row-major (`4 * width * height` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl TextureImage {
    /// Creates a validated `TextureImage`, returning `None` if dimensions are zero or byte length mismatches.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if width == 0 || height == 0 || rgba.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }

    /// Reads the pixel at integer `(x, y)` clamped to image bounds.
    pub fn get_pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let cx = x.min(self.width.saturating_sub(1)) as usize;
        let cy = y.min(self.height.saturating_sub(1)) as usize;
        let idx = (cy * self.width as usize + cx) * 4;
        [
            self.rgba[idx],
            self.rgba[idx + 1],
            self.rgba[idx + 2],
            self.rgba[idx + 3],
        ]
    }

    /// Bilinearly samples the texture at Wavefront OBJ UV coordinates (`u` right, `v` up).
    pub fn sample_uv(&self, uv: Vec2) -> [u8; 4] {
        let u = uv.x.rem_euclid(1.0);
        let v = 1.0 - uv.y.rem_euclid(1.0);

        let fx = (u * f64::from(self.width) - 0.5).clamp(0.0, f64::from(self.width - 1));
        let fy = (v * f64::from(self.height) - 0.5).clamp(0.0, f64::from(self.height - 1));

        let x0 = fx.floor() as u32;
        let y0 = fy.floor() as u32;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);

        let tx = fx - f64::from(x0);
        let ty = fy - f64::from(y0);

        let p00 = self.get_pixel(x0, y0);
        let p10 = self.get_pixel(x1, y0);
        let p01 = self.get_pixel(x0, y1);
        let p11 = self.get_pixel(x1, y1);

        let mut out = [0u8; 4];
        for c in 0..4 {
            let top = f64::from(p00[c]) * (1.0 - tx) + f64::from(p10[c]) * tx;
            let bot = f64::from(p01[c]) * (1.0 - tx) + f64::from(p11[c]) * tx;
            out[c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
        }
        out
    }

    /// Expands opaque boundary pixels outward by `radius_px` pixels (bleed dilation) so
    /// cutting slightly outside the silhouette never leaves white paper edges.
    pub fn dilate_bleed(&mut self, radius_px: u32) {
        let w = self.width as usize;
        let h = self.height as usize;
        for _ in 0..radius_px {
            let src = self.rgba.clone();
            let mut changed = false;
            for y in 0..h {
                for x in 0..w {
                    let idx = (y * w + x) * 4;
                    if src[idx + 3] > 0 {
                        continue;
                    }
                    let mut sum = [0u32; 3];
                    let mut count = 0u32;
                    for dy in -1_isize..=1 {
                        for dx in -1_isize..=1 {
                            if dx == 0 && dy == 0 {
                                continue;
                            }
                            let nx = x.cast_signed() + dx;
                            let ny = y.cast_signed() + dy;
                            if nx >= 0 && nx < w.cast_signed() && ny >= 0 && ny < h.cast_signed() {
                                let nidx = (ny.cast_unsigned() * w + nx.cast_unsigned()) * 4;
                                if src[nidx + 3] > 0 {
                                    sum[0] += u32::from(src[nidx]);
                                    sum[1] += u32::from(src[nidx + 1]);
                                    sum[2] += u32::from(src[nidx + 2]);
                                    count += 1;
                                }
                            }
                        }
                    }
                    if let (Some(r), Some(g), Some(b)) = (
                        sum[0].checked_div(count),
                        sum[1].checked_div(count),
                        sum[2].checked_div(count),
                    ) {
                        self.rgba[idx] = r as u8;
                        self.rgba[idx + 1] = g as u8;
                        self.rgba[idx + 2] = b as u8;
                        self.rgba[idx + 3] = 255;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// Returns the flat RGB byte buffer (alpha composited onto white background) for PDF export.
    pub fn to_rgb_on_white(&self) -> Vec<u8> {
        let pixels = (self.width as usize) * (self.height as usize);
        let mut out = Vec::with_capacity(pixels * 3);
        for i in 0..pixels {
            let idx = i * 4;
            let a = f64::from(self.rgba[idx + 3]) / 255.0;
            out.push((f64::from(self.rgba[idx]) * a + 255.0 * (1.0 - a)).round() as u8);
            out.push((f64::from(self.rgba[idx + 1]) * a + 255.0 * (1.0 - a)).round() as u8);
            out.push((f64::from(self.rgba[idx + 2]) * a + 255.0 * (1.0 - a)).round() as u8);
        }
        out
    }

    /// Dilates edge colors outward by `bleed_px` pixels before compositing onto white,
    /// providing a clean ~2 mm print bleed outside die-cut silhouettes without changing 3D alpha.
    pub fn to_rgb_on_white_with_bleed(&self, bleed_px: u32) -> Vec<u8> {
        if bleed_px == 0 {
            return self.to_rgb_on_white();
        }
        let mut dilated = self.clone();
        dilated.dilate_bleed(bleed_px);
        dilated.to_rgb_on_white()
    }

    /// Composites the RGBA image over a solid RGB background color.
    pub fn composite_on_rgb(&self, bg: [u8; 3]) -> Self {
        let mut out = self.rgba.clone();
        for px in out.as_chunks_mut::<4>().0 {
            let a = f64::from(px[3]) / 255.0;
            px[0] = (f64::from(px[0]) * a + f64::from(bg[0]) * (1.0 - a)).round() as u8;
            px[1] = (f64::from(px[1]) * a + f64::from(bg[1]) * (1.0 - a)).round() as u8;
            px[2] = (f64::from(px[2]) * a + f64::from(bg[2]) * (1.0 - a)).round() as u8;
            px[3] = 255;
        }
        Self {
            width: self.width,
            height: self.height,
            rgba: out,
        }
    }

    /// Crops a vertical slice `[v_top..v_bottom]` (fractions in `0.0..=1.0`, top-down)
    /// into a new RGBA8 `TextureImage`.
    pub fn crop_y_fraction(&self, v_top: f64, v_bottom: f64) -> Self {
        self.crop_uv(0.0, v_top, 1.0, v_bottom)
    }

    /// Crops a sub-rectangle `[u0..u1] x [v0..v1]` (fractions in `0.0..=1.0`, top-down)
    /// into a new RGBA8 `TextureImage`.
    pub fn crop_uv(&self, u0: f64, v0: f64, u1: f64, v1: f64) -> Self {
        let x0 = ((u0.clamp(0.0, 0.99) * f64::from(self.width)).round() as u32)
            .min(self.width.saturating_sub(1));
        let x1 = ((u1.clamp(0.01, 1.0) * f64::from(self.width)).round() as u32)
            .clamp(x0 + 1, self.width);
        let y0 = ((v0.clamp(0.0, 0.99) * f64::from(self.height)).round() as u32)
            .min(self.height.saturating_sub(1));
        let y1 = ((v1.clamp(0.01, 1.0) * f64::from(self.height)).round() as u32)
            .clamp(y0 + 1, self.height);
        let new_w = x1 - x0;
        let new_h = y1 - y0;
        let mut rgba = Vec::with_capacity((new_w as usize) * (new_h as usize) * 4);
        for y in y0..y1 {
            let row_start = ((y * self.width + x0) as usize) * 4;
            let row_end = row_start + (new_w as usize) * 4;
            rgba.extend_from_slice(&self.rgba[row_start..row_end]);
        }
        Self {
            width: new_w,
            height: new_h,
            rgba,
        }
    }

    /// Crops tightly to the bounding box of opaque pixels (`alpha > 16`), with optional `pad_px`.
    pub fn crop_to_opaque_bbox(&self, pad_px: u32) -> Self {
        let mut min_x = self.width;
        let mut max_x = 0u32;
        let mut min_y = self.height;
        let mut max_y = 0u32;
        for y in 0..self.height {
            for x in 0..self.width {
                let a = self.rgba[((y * self.width + x) as usize) * 4 + 3];
                if a > 16 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        if min_x > max_x || min_y > max_y {
            return self.clone();
        }
        let x0 = min_x.saturating_sub(pad_px);
        let y0 = min_y.saturating_sub(pad_px);
        let x1 = (max_x + 1 + pad_px).min(self.width);
        let y1 = (max_y + 1 + pad_px).min(self.height);
        let new_w = (x1 - x0).max(1);
        let new_h = (y1 - y0).max(1);
        let mut rgba = Vec::with_capacity((new_w as usize) * (new_h as usize) * 4);
        for y in y0..y1 {
            let row_start = ((y * self.width + x0) as usize) * 4;
            let row_end = row_start + (new_w as usize) * 4;
            rgba.extend_from_slice(&self.rgba[row_start..row_end]);
        }
        Self {
            width: new_w,
            height: new_h,
            rgba,
        }
    }
}
