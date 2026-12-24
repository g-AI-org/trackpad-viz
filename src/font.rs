//! Atkinson Hyperlegible Next & Mono glyph rasterizer and GPU atlas packer.
//!
//! Uses pure-Rust `ab_glyph` with bundled SIL OFL 1.1 Atkinson Hyperlegible TTFs
//! so text is legible, crisp, and self-contained with zero system font dependencies.

use std::collections::HashMap;

use ab_glyph::{point, Font, FontRef, GlyphId, ScaleFont};

pub const ATLAS_W: usize = 1024;
pub const ATLAS_H: usize = 1024;

static REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/AtkinsonHyperlegibleNext-Regular.ttf");
static SEMIBOLD_TTF: &[u8] = include_bytes!("../assets/fonts/AtkinsonHyperlegibleNext-SemiBold.ttf");
static MONO_TTF: &[u8] = include_bytes!("../assets/fonts/AtkinsonHyperlegibleMono-Regular.ttf");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Regular,
    SemiBold,
    Mono,
}

#[derive(Debug, Clone, Copy)]
pub struct CachedGlyph {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub x_off: f32,
    pub y_off: f32,
    pub w: f32,
    pub h: f32,
    pub advance: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct PositionedGlyph {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct LineMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub line_height: f32,
}

pub struct FontAtlas {
    regular: FontRef<'static>,
    semibold: FontRef<'static>,
    mono: FontRef<'static>,
    pixels: Vec<u8>,
    cache: HashMap<(Face, u16, char), CachedGlyph>,
    cursor_x: usize,
    cursor_y: usize,
    row_h: usize,
    dirty: bool,
}

impl FontAtlas {
    pub fn new() -> Self {
        let regular = FontRef::try_from_slice(REGULAR_TTF).expect("valid Atkinson Regular TTF");
        let semibold = FontRef::try_from_slice(SEMIBOLD_TTF).expect("valid Atkinson SemiBold TTF");
        let mono = FontRef::try_from_slice(MONO_TTF).expect("valid Atkinson Mono TTF");

        let mut pixels = vec![0u8; ATLAS_W * ATLAS_H];
        for y in 0..4 {
            for x in 0..4 {
                pixels[y * ATLAS_W + x] = 255;
            }
        }

        let mut atlas = Self {
            regular,
            semibold,
            mono,
            pixels,
            cache: HashMap::with_capacity(512),
            cursor_x: 6,
            cursor_y: 1,
            row_h: 4,
            dirty: true,
        };
        for &(face, px) in &[
            (Face::Regular, 12u16),
            (Face::SemiBold, 12u16),
            (Face::SemiBold, 13u16),
            (Face::SemiBold, 17u16),
            (Face::Mono, 11u16),
        ] {
            for ch in ' '..='~' {
                atlas.ensure_glyph(face, px, ch);
            }
            for ch in ['×', '·', '—', '–', '°', '±', '•'] {
                atlas.ensure_glyph(face, px, ch);
            }
        }
        atlas
    }

    fn font(&self, face: Face) -> &FontRef<'static> {
        match face {
            Face::Regular => &self.regular,
            Face::SemiBold => &self.semibold,
            Face::Mono => &self.mono,
        }
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn take_dirty(&mut self) -> bool {
        let d = self.dirty;
        self.dirty = false;
        d
    }

    pub fn metrics(&self, face: Face, px: u16) -> LineMetrics {
        let sf = self.font(face).as_scaled(px as f32);
        let ascent = sf.ascent();
        let descent = sf.descent();
        let line_height = (ascent - descent + sf.line_gap()).max(px as f32 * 1.2);
        LineMetrics {
            ascent,
            descent,
            line_height,
        }
    }

    pub fn ensure_glyph(&mut self, face: Face, px: u16, ch: char) -> CachedGlyph {
        if let Some(&entry) = self.cache.get(&(face, px, ch)) {
            return entry;
        }
        let font = self.font(face).clone();
        let sf = font.as_scaled(px as f32);
        let glyph_id = font.glyph_id(ch);
        let advance = sf.h_advance(glyph_id);
        let glyph = glyph_id.with_scale_and_position(px as f32, point(0.0, 0.0));

        let entry = if let Some(outlined) = font.outline_glyph(glyph) {
            let bb = outlined.px_bounds();
            let gw = (bb.width().ceil() as usize).max(1);
            let gh = (bb.height().ceil() as usize).max(1);

            if self.cursor_x + gw + 2 > ATLAS_W {
                self.cursor_x = 1;
                self.cursor_y += self.row_h + 2;
                self.row_h = 0;
            }
            if self.cursor_y + gh + 2 <= ATLAS_H {
                let ox = self.cursor_x;
                let oy = self.cursor_y;
                outlined.draw(|rx, ry, cov| {
                    let px_x = ox + rx as usize;
                    let px_y = oy + ry as usize;
                    if px_x < ATLAS_W && px_y < ATLAS_H {
                        let a = (cov.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                        self.pixels[px_y * ATLAS_W + px_x] = a;
                    }
                });
                self.cursor_x += gw + 2;
                self.row_h = self.row_h.max(gh);
                self.dirty = true;

                CachedGlyph {
                    u0: ox as f32 / ATLAS_W as f32,
                    v0: oy as f32 / ATLAS_H as f32,
                    u1: (ox + gw) as f32 / ATLAS_W as f32,
                    v1: (oy + gh) as f32 / ATLAS_H as f32,
                    x_off: bb.min.x,
                    y_off: bb.min.y,
                    w: gw as f32,
                    h: gh as f32,
                    advance,
                }
            } else {
                CachedGlyph {
                    u0: 0.0,
                    v0: 0.0,
                    u1: 0.0,
                    v1: 0.0,
                    x_off: 0.0,
                    y_off: 0.0,
                    w: 0.0,
                    h: 0.0,
                    advance,
                }
            }
        } else {
            CachedGlyph {
                u0: 0.0,
                v0: 0.0,
                u1: 0.0,
                v1: 0.0,
                x_off: 0.0,
                y_off: 0.0,
                w: 0.0,
                h: 0.0,
                advance,
            }
        };

        self.cache.insert((face, px, ch), entry);
        entry
    }

    pub fn measure(&self, face: Face, px: u16, text: &str) -> f32 {
        let font = self.font(face);
        let sf = font.as_scaled(px as f32);
        let mut width = 0.0f32;
        let mut prev: Option<GlyphId> = None;
        for ch in text.chars() {
            let id = font.glyph_id(ch);
            if let Some(p) = prev {
                width += sf.kern(p, id);
            }
            width += sf.h_advance(id);
            prev = Some(id);
        }
        width
    }

    pub fn wrap_lines(&self, face: Face, px: u16, text: &str, max_width: f32) -> Vec<String> {
        let mut out = Vec::new();
        for paragraph in text.split('\n') {
            if paragraph.is_empty() {
                out.push(String::new());
                continue;
            }
            let mut line = String::new();
            for word in paragraph.split_whitespace() {
                let candidate = if line.is_empty() {
                    word.to_string()
                } else {
                    format!("{line} {word}")
                };
                if !line.is_empty() && self.measure(face, px, &candidate) > max_width {
                    out.push(line);
                    line = word.to_string();
                } else {
                    line = candidate;
                }
            }
            if !line.is_empty() {
                out.push(line);
            }
        }
        out
    }

    /// Lays out glyphs in logical coordinates while rasterizing at `px * scale` for Retina crispness.
    #[allow(clippy::too_many_arguments)]
    pub fn layout_line_scaled(
        &mut self,
        face: Face,
        px: u16,
        scale: f32,
        x: f32,
        baseline_y: f32,
        text: &str,
        out: &mut Vec<PositionedGlyph>,
    ) -> f32 {
        let s = scale.clamp(1.0, 3.0);
        let phys_px = ((px as f32 * s).round() as u16).max(8);
        let inv_s = 1.0 / s;

        let font = self.font(face).clone();
        let sf = font.as_scaled(phys_px as f32);
        let mut pen_x = (x * s).round();
        let base_y = (baseline_y * s).round();
        let start_x = pen_x;
        let mut prev: Option<GlyphId> = None;

        for ch in text.chars() {
            let id = font.glyph_id(ch);
            if let Some(p) = prev {
                pen_x += sf.kern(p, id);
            }
            let g = self.ensure_glyph(face, phys_px, ch);
            if g.w > 0.0 && g.h > 0.0 {
                let gx = (pen_x + g.x_off).round();
                let gy = (base_y + g.y_off).round();
                out.push(PositionedGlyph {
                    x0: gx * inv_s,
                    y0: gy * inv_s,
                    x1: (gx + g.w) * inv_s,
                    y1: (gy + g.h) * inv_s,
                    u0: g.u0,
                    v0: g.v0,
                    u1: g.u1,
                    v1: g.v1,
                });
            }
            pen_x += g.advance;
            prev = Some(id);
        }
        (pen_x - start_x) * inv_s
    }
}

impl Default for FontAtlas {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atkinson_atlas_loads_and_rasterizes_all_three_faces() {
        let mut atlas = FontAtlas::new();
        for face in [Face::Regular, Face::SemiBold, Face::Mono] {
            let w = atlas.measure(face, 13, "Atkinson Hyperlegible 0123");
            assert!(w > 80.0, "expected positive text width for {face:?}, got {w}");
            let mut quads = Vec::new();
            atlas.layout_line_scaled(face, 13, 2.0, 10.0, 24.0, "Il1 O0 ?", &mut quads);
            assert!(quads.len() >= 6);
        }
        let non_zero = atlas.pixels().iter().filter(|&&b| b > 0).count();
        assert!(non_zero > 5000, "expected rasterized glyph pixels, got {non_zero}");
    }

    #[test]
    fn word_wrapping_respects_max_width() {
        let atlas = FontAtlas::new();
        let lines = atlas.wrap_lines(
            Face::Regular,
            13,
            "Atkinson Hyperlegible keeps easily confused letters distinct at every size.",
            180.0,
        );
        assert!(lines.len() >= 2, "expected wrapped lines, got {lines:?}");
        for l in &lines {
            assert!(atlas.measure(Face::Regular, 13, l) <= 185.0);
        }
    }
}
