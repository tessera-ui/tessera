use std::{
    hash::{Hash, Hasher},
    io::Cursor,
};

use parley::FontData;
use rustc_hash::FxHasher;
use skrifa::{
    FontRef, GlyphId, MetadataProvider as _,
    bitmap::{BitmapData, BitmapStrikes, Origin},
    color::{Brush, ColorGlyphFormat, ColorPainter, ColorStop, CompositeMode, Extend},
    instance::{LocationRef, NormalizedCoord, Size},
    outline::{DrawSettings, HintingInstance, HintingOptions, OutlinePen},
    raw::{TableProvider as _, tables::cpal::ColorRecord, types::BoundingBox},
};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, Stroke,
    Transform,
};

/// Quantized subpixel offset bucket used for glyph atlas caching.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum SubpixelBin {
    Zero,
    One,
    Two,
    Three,
}

impl SubpixelBin {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(pos: f32) -> (i32, Self) {
        let trunc = pos as i32;
        let fract = pos - trunc as f32;

        if pos.is_sign_negative() {
            if fract > -0.125 {
                (trunc, Self::Zero)
            } else if fract > -0.375 {
                (trunc - 1, Self::Three)
            } else if fract > -0.625 {
                (trunc - 1, Self::Two)
            } else if fract > -0.875 {
                (trunc - 1, Self::One)
            } else {
                (trunc - 1, Self::Zero)
            }
        } else if fract < 0.125 {
            (trunc, Self::Zero)
        } else if fract < 0.375 {
            (trunc, Self::One)
        } else if fract < 0.625 {
            (trunc, Self::Two)
        } else if fract < 0.875 {
            (trunc, Self::Three)
        } else {
            (trunc + 1, Self::Zero)
        }
    }

    pub(crate) const fn as_float(self) -> f32 {
        match self {
            Self::Zero => 0.0,
            Self::One => 0.25,
            Self::Two => 0.5,
            Self::Three => 0.75,
        }
    }
}

/// Atlas texture format kind for a rasterized glyph.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u16)]
pub(crate) enum ContentType {
    /// Straight-alpha RGBA8 color glyph.
    Color = 0,
    /// Single-channel alpha mask glyph.
    Mask = 1,
}

/// Cache key identifying a rasterized glyph image in the atlas.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct GlyphCacheKey {
    pub(crate) font_id: u64,
    pub(crate) font_index: u32,
    pub(crate) glyph_id: u32,
    pub(crate) font_size_bits: u32,
    pub(crate) x_bin: SubpixelBin,
    pub(crate) y_bin: SubpixelBin,
    pub(crate) coords_hash: u64,
    pub(crate) skew_bits: u32,
    pub(crate) embolden: bool,
    pub(crate) fg_rgba: [u8; 4],
}

impl GlyphCacheKey {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        font_data: &FontData,
        glyph_id: u32,
        font_size: f32,
        x_bin: SubpixelBin,
        y_bin: SubpixelBin,
        coords_hash: u64,
        skew_deg: f32,
        embolden: bool,
        fg_rgba: [u8; 4],
    ) -> Self {
        let normalized_skew = if skew_deg.abs() <= 0.01 {
            0.0_f32
        } else {
            skew_deg
        };
        Self {
            font_id: font_data.data.id(),
            font_index: font_data.index,
            glyph_id,
            font_size_bits: font_size.to_bits(),
            x_bin,
            y_bin,
            coords_hash,
            skew_bits: normalized_skew.to_bits(),
            embolden,
            fg_rgba,
        }
    }
}

/// Rasterized glyph bitmap and placement relative to the baseline origin.
pub(crate) struct RasterizedGlyph {
    pub(crate) content_type: ContentType,
    pub(crate) left: i16,
    pub(crate) top: i16,
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) data: Vec<u8>,
}

/// Hashes normalized variation coordinates for compact cache keying.
pub(crate) fn hash_coords(coords: &[NormalizedCoord]) -> u64 {
    if coords.is_empty() {
        return 0;
    }
    let mut hasher = FxHasher::default();
    for coord in coords {
        coord.to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

struct PathPen(PathBuilder);

impl OutlinePen for PathPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, cy0, x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.cubic_to(cx0, cy0, cx1, cy1, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

fn outline_to_path(
    font: &FontRef<'_>,
    glyph_id: GlyphId,
    size: Size,
    location: LocationRef<'_>,
    hinting: Option<&HintingInstance>,
) -> Option<Path> {
    let outline = font.outline_glyphs().get(glyph_id)?;
    let mut pen = PathPen(PathBuilder::new());
    let settings = match hinting {
        Some(instance) => DrawSettings::hinted(instance, false),
        None => DrawSettings::unhinted(size, location),
    };
    outline.draw(settings, &mut pen).ok()?;
    pen.0.finish()
}

fn cpal_color(colors: &[ColorRecord], palette_index: u16, alpha: f32, fg: Color) -> Color {
    let (r, g, b, a) = if palette_index == 0xFFFF {
        (fg.red(), fg.green(), fg.blue(), fg.alpha() * alpha)
    } else if let Some(record) = colors.get(usize::from(palette_index)) {
        (
            f32::from(record.red) / 255.0,
            f32::from(record.green) / 255.0,
            f32::from(record.blue) / 255.0,
            (f32::from(record.alpha) / 255.0) * alpha,
        )
    } else {
        (0.0, 0.0, 0.0, 0.0)
    };
    Color::from_rgba(
        r.clamp(0.0, 1.0),
        g.clamp(0.0, 1.0),
        b.clamp(0.0, 1.0),
        a.clamp(0.0, 1.0),
    )
    .unwrap_or(Color::TRANSPARENT)
}

fn map_extend(extend: Extend) -> SpreadMode {
    match extend {
        Extend::Pad => SpreadMode::Pad,
        Extend::Repeat => SpreadMode::Repeat,
        Extend::Reflect => SpreadMode::Reflect,
        _ => SpreadMode::Pad,
    }
}

fn map_blend(mode: CompositeMode) -> BlendMode {
    match mode {
        CompositeMode::Clear => BlendMode::Clear,
        CompositeMode::Src => BlendMode::Source,
        CompositeMode::Dest => BlendMode::Destination,
        CompositeMode::SrcOver => BlendMode::SourceOver,
        CompositeMode::DestOver => BlendMode::DestinationOver,
        CompositeMode::SrcIn => BlendMode::SourceIn,
        CompositeMode::DestIn => BlendMode::DestinationIn,
        CompositeMode::SrcOut => BlendMode::SourceOut,
        CompositeMode::DestOut => BlendMode::DestinationOut,
        CompositeMode::SrcAtop => BlendMode::SourceAtop,
        CompositeMode::DestAtop => BlendMode::DestinationAtop,
        CompositeMode::Xor => BlendMode::Xor,
        CompositeMode::Plus => BlendMode::Plus,
        CompositeMode::Screen => BlendMode::Screen,
        CompositeMode::Overlay => BlendMode::Overlay,
        CompositeMode::Darken => BlendMode::Darken,
        CompositeMode::Lighten => BlendMode::Lighten,
        CompositeMode::ColorDodge => BlendMode::ColorDodge,
        CompositeMode::ColorBurn => BlendMode::ColorBurn,
        CompositeMode::HardLight => BlendMode::HardLight,
        CompositeMode::SoftLight => BlendMode::SoftLight,
        CompositeMode::Difference => BlendMode::Difference,
        CompositeMode::Exclusion => BlendMode::Exclusion,
        CompositeMode::Multiply => BlendMode::Multiply,
        CompositeMode::HslHue => BlendMode::Hue,
        CompositeMode::HslSaturation => BlendMode::Saturation,
        CompositeMode::HslColor => BlendMode::Color,
        CompositeMode::HslLuminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}

fn to_raw_stops(stops: &[ColorStop], colors: &[ColorRecord], fg: Color) -> Vec<(f32, Color)> {
    let mut out = Vec::with_capacity(stops.len());
    for stop in stops {
        out.push((
            stop.offset.clamp(0.0, 1.0),
            cpal_color(colors, stop.palette_index, stop.alpha, fg),
        ));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::from_rgba(
        a.red() + (b.red() - a.red()) * t,
        a.green() + (b.green() - a.green()) * t,
        a.blue() + (b.blue() - a.blue()) * t,
        a.alpha() + (b.alpha() - a.alpha()) * t,
    )
    .unwrap_or(a)
}

fn sample_stops(stops: &[(f32, Color)], t: f32) -> Color {
    let Some(&(first_pos, first_color)) = stops.first() else {
        return Color::TRANSPARENT;
    };
    if t <= first_pos {
        return first_color;
    }
    for pair in stops.windows(2) {
        let (p0, c0) = pair[0];
        let (p1, c1) = pair[1];
        if t <= p1 {
            let span = (p1 - p0).max(1e-6);
            return lerp_color(c0, c1, (t - p0) / span);
        }
    }
    stops.last().map_or(first_color, |&(_, color)| color)
}

fn unpremultiply_rgba(premul: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(premul.len());
    for px in premul.as_chunks::<4>().0 {
        let a = px[3];
        if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            out.extend_from_slice(px);
        } else {
            let au = u32::from(a);
            let half = au / 2;
            let r = ((u32::from(px[0]) * 255 + half) / au).min(255) as u8;
            let g = ((u32::from(px[1]) * 255 + half) / au).min(255) as u8;
            let b = ((u32::from(px[2]) * 255 + half) / au).min(255) as u8;
            out.extend_from_slice(&[r, g, b, a]);
        }
    }
    out
}

struct SkiaColorPainter<'a> {
    font: &'a FontRef<'a>,
    location: LocationRef<'a>,
    colors: Vec<ColorRecord>,
    fg: Color,
    layers: Vec<(Pixmap, BlendMode)>,
    transforms: Vec<Transform>,
    clips: Vec<Option<Mask>>,
    width: u32,
    height: u32,
}

impl<'a> SkiaColorPainter<'a> {
    fn new(
        font: &'a FontRef<'a>,
        location: LocationRef<'a>,
        base: Pixmap,
        base_transform: Transform,
        fg: Color,
    ) -> Self {
        let colors = font
            .cpal()
            .ok()
            .and_then(|cpal| cpal.color_records_array()?.ok())
            .map(|arr| arr.to_vec())
            .unwrap_or_default();
        let width = base.width();
        let height = base.height();
        Self {
            font,
            location,
            colors,
            fg,
            layers: vec![(base, BlendMode::SourceOver)],
            transforms: vec![base_transform],
            clips: vec![None],
            width,
            height,
        }
    }

    fn current_transform(&self) -> Transform {
        self.transforms.last().copied().unwrap_or_default()
    }

    fn current_mask(&self) -> Option<&Mask> {
        self.clips.last().and_then(Option::as_ref)
    }

    fn push_mask_from_path(&mut self, path: &Path, fill_rule: FillRule) {
        let mut mask = match self.current_mask().cloned() {
            Some(existing) => existing,
            None => {
                let Some(mut created) = Mask::new(self.width, self.height) else {
                    self.clips.push(None);
                    return;
                };
                created.data_mut().fill(255);
                created
            }
        };
        mask.intersect_path(path, fill_rule, true, self.current_transform());
        self.clips.push(Some(mask));
    }

    fn paint_for_brush(&self, brush: &Brush<'_>) -> Option<Paint<'static>> {
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => {
                paint.set_color(cpal_color(&self.colors, *palette_index, *alpha, self.fg));
            }
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => {
                let raw = to_raw_stops(color_stops, &self.colors, self.fg);
                if raw.len() == 1 {
                    paint.set_color(raw[0].1);
                } else if raw.len() > 1 {
                    let stops = raw
                        .into_iter()
                        .map(|(pos, color)| GradientStop::new(pos, color))
                        .collect();
                    paint.shader = LinearGradient::new(
                        Point::from_xy(p0.x, p0.y),
                        Point::from_xy(p1.x, p1.y),
                        stops,
                        map_extend(*extend),
                        Transform::identity(),
                    )?;
                } else {
                    return None;
                }
            }
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                let raw = to_raw_stops(color_stops, &self.colors, self.fg);
                if raw.len() == 1 {
                    paint.set_color(raw[0].1);
                } else if raw.len() > 1 {
                    let stops = raw
                        .into_iter()
                        .map(|(pos, color)| GradientStop::new(pos, color))
                        .collect();
                    let radius0 = r0.max(0.0);
                    let radius1 = r1.max(radius0 + 1e-3);
                    paint.shader = RadialGradient::new(
                        Point::from_xy(c0.x, c0.y),
                        radius0,
                        Point::from_xy(c1.x, c1.y),
                        radius1,
                        stops,
                        map_extend(*extend),
                        Transform::identity(),
                    )?;
                } else {
                    return None;
                }
            }
            Brush::SweepGradient { .. } => return None,
        }
        Some(paint)
    }

    fn fill_sweep(
        &mut self,
        center: skrifa::raw::types::Point<f32>,
        start_angle: f32,
        end_angle: f32,
        color_stops: &[ColorStop],
    ) {
        let stops = to_raw_stops(color_stops, &self.colors, self.fg);
        if stops.is_empty() {
            return;
        }
        let segments = 24usize;
        let span = (end_angle - start_angle).max(1e-3);
        let radius = 4096.0_f32;
        let transform = self.current_transform();
        let mask = self.clips.last().and_then(Option::as_ref);
        let Some((pixmap, _)) = self.layers.last_mut() else {
            return;
        };
        for index in 0..segments {
            let t0 = index as f32 / segments as f32;
            let t1 = (index + 1) as f32 / segments as f32;
            let a0 = (start_angle + span * t0).to_radians();
            let a1 = (start_angle + span * t1).to_radians();
            let mut pb = PathBuilder::new();
            pb.move_to(center.x, center.y);
            pb.line_to(center.x + radius * a0.cos(), center.y + radius * a0.sin());
            pb.line_to(center.x + radius * a1.cos(), center.y + radius * a1.sin());
            pb.close();
            if let Some(path) = pb.finish() {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                paint.set_color(sample_stops(&stops, (t0 + t1) * 0.5));
                pixmap.fill_path(&path, &paint, FillRule::Winding, transform, mask);
            }
        }
    }

    fn finish(mut self) -> Option<Pixmap> {
        while self.layers.len() > 1 {
            self.pop_layer();
        }
        self.layers.pop().map(|(pixmap, _)| pixmap)
    }
}

impl ColorPainter for SkiaColorPainter<'_> {
    fn push_transform(&mut self, t: skrifa::color::Transform) {
        let skia_t = Transform::from_row(t.xx, t.yx, t.xy, t.yy, t.dx, t.dy);
        let next = self.current_transform().pre_concat(skia_t);
        self.transforms.push(next);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        if let Some(path) =
            outline_to_path(self.font, glyph_id, Size::unscaled(), self.location, None)
        {
            self.push_mask_from_path(&path, FillRule::Winding);
        } else {
            self.clips.push(Mask::new(self.width, self.height));
        }
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        let mut pb = PathBuilder::new();
        if let Some(rect) = Rect::from_ltrb(
            clip_box.x_min,
            clip_box.y_min,
            clip_box.x_max,
            clip_box.y_max,
        ) {
            pb.push_rect(rect);
        }
        if let Some(path) = pb.finish() {
            self.push_mask_from_path(&path, FillRule::Winding);
        } else {
            self.clips.push(self.current_mask().cloned());
        }
    }

    fn pop_clip(&mut self) {
        if self.clips.len() > 1 {
            self.clips.pop();
        }
    }

    fn fill(&mut self, brush: Brush<'_>) {
        if let Brush::SweepGradient {
            c0,
            start_angle,
            end_angle,
            color_stops,
            ..
        } = brush
        {
            self.fill_sweep(c0, start_angle, end_angle, color_stops);
            return;
        }
        let Some(mut paint) = self.paint_for_brush(&brush) else {
            return;
        };
        let transform = self.current_transform();
        let Some(rect) = Rect::from_xywh(0.0, 0.0, self.width as f32, self.height as f32) else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.push_rect(rect);
        let Some(path) = pb.finish() else {
            return;
        };
        if matches!(
            paint.shader,
            Shader::LinearGradient(..) | Shader::RadialGradient(..)
        ) {
            paint.shader.transform(transform);
        }
        let mask = self.clips.last().and_then(Option::as_ref);
        if let Some((pixmap, _)) = self.layers.last_mut() {
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                mask,
            );
        }
    }

    fn fill_glyph(
        &mut self,
        glyph_id: GlyphId,
        brush_transform: Option<skrifa::color::Transform>,
        brush: Brush<'_>,
    ) {
        let Some(path) =
            outline_to_path(self.font, glyph_id, Size::unscaled(), self.location, None)
        else {
            return;
        };
        if let Brush::SweepGradient {
            c0,
            start_angle,
            end_angle,
            color_stops,
            ..
        } = brush
        {
            self.push_mask_from_path(&path, FillRule::Winding);
            if let Some(bt) = brush_transform {
                self.push_transform(bt);
                self.fill_sweep(c0, start_angle, end_angle, color_stops);
                self.pop_transform();
            } else {
                self.fill_sweep(c0, start_angle, end_angle, color_stops);
            }
            self.pop_clip();
            return;
        }
        let Some(mut paint) = self.paint_for_brush(&brush) else {
            return;
        };
        let transform = self.current_transform();
        if let Some(bt) = brush_transform {
            let brush_skia = Transform::from_row(bt.xx, bt.yx, bt.xy, bt.yy, bt.dx, bt.dy);
            paint.shader.transform(transform.pre_concat(brush_skia));
        } else {
            paint.shader.transform(transform);
        }
        let mask = self.clips.last().and_then(Option::as_ref);
        if let Some((pixmap, _)) = self.layers.last_mut() {
            pixmap.fill_path(&path, &paint, FillRule::Winding, transform, mask);
        }
    }

    fn push_layer(&mut self, composite_mode: CompositeMode) {
        if let Some(layer) = Pixmap::new(self.width, self.height) {
            self.layers.push((layer, map_blend(composite_mode)));
        }
    }

    fn pop_layer(&mut self) {
        if self.layers.len() <= 1 {
            return;
        }
        let Some((top, blend_mode)) = self.layers.pop() else {
            return;
        };
        if let Some((dst, _)) = self.layers.last_mut() {
            let paint = PixmapPaint {
                opacity: 1.0,
                blend_mode,
                quality: FilterQuality::Bilinear,
            };
            dst.draw_pixmap(0, 0, top.as_ref(), &paint, Transform::identity(), None);
        }
    }
}

fn decode_png_to_pixmap(data: &[u8]) -> Option<Pixmap> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let mut pixmap = Pixmap::new(info.width, info.height)?;
    let dst = pixmap.data_mut();
    match info.color_type {
        png::ColorType::Rgba => {
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(bytes.as_chunks::<4>().0)
            {
                let a = f32::from(s[3]) / 255.0;
                d[0] = (f32::from(s[0]) * a).round() as u8;
                d[1] = (f32::from(s[1]) * a).round() as u8;
                d[2] = (f32::from(s[2]) * a).round() as u8;
                d[3] = s[3];
            }
        }
        png::ColorType::Rgb => {
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(bytes.as_chunks::<3>().0)
            {
                d[0] = s[0];
                d[1] = s[1];
                d[2] = s[2];
                d[3] = 255;
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(bytes.as_chunks::<2>().0)
            {
                let a = f32::from(s[1]) / 255.0;
                let g = (f32::from(s[0]) * a).round() as u8;
                d[0] = g;
                d[1] = g;
                d[2] = g;
                d[3] = s[1];
            }
        }
        png::ColorType::Grayscale => {
            for (d, &g) in dst.as_chunks_mut::<4>().0.iter_mut().zip(bytes.iter()) {
                d[0] = g;
                d[1] = g;
                d[2] = g;
                d[3] = 255;
            }
        }
        _ => return None,
    }
    Some(pixmap)
}

fn rasterize_color_glyph(
    font: &FontRef<'_>,
    glyph_id: GlyphId,
    font_size: f32,
    location: LocationRef<'_>,
    offset: (f32, f32),
    fg: Color,
) -> Option<RasterizedGlyph> {
    if let Some(color_glyph) = font.color_glyphs().get(glyph_id) {
        let upem = f32::from(font.head().ok()?.units_per_em().max(1));
        let scale = font_size / upem;
        let size = Size::new(font_size);
        let bbox = color_glyph
            .bounding_box(location, size)
            .unwrap_or(BoundingBox {
                x_min: 0.0,
                y_min: -font_size * 0.25,
                x_max: font_size * 1.15,
                y_max: font_size * 0.95,
            });
        let pad = 2.0_f32;
        let left = (bbox.x_min + offset.0 - pad).floor() as i32;
        let top = (bbox.y_max - offset.1 + pad).ceil() as i32;
        let right = (bbox.x_max + offset.0 + pad).ceil() as i32;
        let bottom = (bbox.y_min - offset.1 - pad).floor() as i32;
        let width = (right - left).clamp(1, 512) as u32;
        let height = (top - bottom).clamp(1, 512) as u32;
        let base = Pixmap::new(width, height)?;
        let base_transform = Transform::from_row(
            scale,
            0.0,
            0.0,
            -scale,
            offset.0 - left as f32,
            top as f32 + offset.1,
        );
        let mut painter = SkiaColorPainter::new(font, location, base, base_transform, fg);
        if color_glyph.paint(location, &mut painter).is_ok() {
            let pixmap = painter.finish()?;
            let _ = matches!(
                color_glyph.format(),
                ColorGlyphFormat::ColrV0 | ColorGlyphFormat::ColrV1
            );
            return Some(RasterizedGlyph {
                content_type: ContentType::Color,
                left: left.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                top: top.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                width: width as u16,
                height: height as u16,
                data: unpremultiply_rgba(pixmap.data()),
            });
        }
    }

    let strikes = BitmapStrikes::new(font);
    if let Some(bitmap) = strikes.glyph_for_size(Size::new(font_size), glyph_id)
        && let BitmapData::Png(bytes) = bitmap.data
        && let Some(decoded) = decode_png_to_pixmap(bytes)
    {
        let ppem_x = bitmap.ppem_x.max(1.0);
        let ppem_y = bitmap.ppem_y.max(1.0);
        let scale_x = font_size / ppem_x;
        let scale_y = font_size / ppem_y;
        let target_w = ((decoded.width() as f32 * scale_x).ceil() as u32).clamp(1, 512);
        let target_h = ((decoded.height() as f32 * scale_y).ceil() as u32).clamp(1, 512);
        let pixmap = if (scale_x - 1.0).abs() > 0.01 || (scale_y - 1.0).abs() > 0.01 {
            let mut scaled = Pixmap::new(target_w, target_h)?;
            let sx = target_w as f32 / decoded.width() as f32;
            let sy = target_h as f32 / decoded.height() as f32;
            scaled.draw_pixmap(
                0,
                0,
                decoded.as_ref(),
                &PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..Default::default()
                },
                Transform::from_scale(sx, sy),
                None,
            );
            scaled
        } else {
            decoded
        };
        let font_scale = font
            .head()
            .ok()
            .map(|head| font_size / f32::from(head.units_per_em().max(1)))
            .unwrap_or(0.0);
        let left = (bitmap.bearing_x * font_scale + bitmap.inner_bearing_x * scale_x + offset.0)
            .round() as i32;
        let top = match bitmap.placement_origin {
            Origin::TopLeft => (bitmap.bearing_y * font_scale + bitmap.inner_bearing_y * scale_y
                - offset.1)
                .round() as i32,
            Origin::BottomLeft => (bitmap.bearing_y * font_scale
                + bitmap.inner_bearing_y * scale_y
                + pixmap.height() as f32
                - offset.1)
                .round() as i32,
        };
        return Some(RasterizedGlyph {
            content_type: ContentType::Color,
            left: left.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            top: top.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            width: pixmap.width() as u16,
            height: pixmap.height() as u16,
            data: unpremultiply_rgba(pixmap.data()),
        });
    }

    None
}

/// Creates a reusable TrueType/CFF hinting instance for `(font, size, coords)`.
pub(crate) fn create_hinting_instance(
    font_data: &FontData,
    font_size: f32,
    normalized_coords: &[NormalizedCoord],
) -> Option<HintingInstance> {
    if !font_size.is_finite() || font_size <= 0.0 {
        return None;
    }
    let font = FontRef::from_index(font_data.data.data(), font_data.index).ok()?;
    HintingInstance::new(
        &font.outline_glyphs(),
        Size::new(font_size),
        LocationRef::new(normalized_coords),
        HintingOptions::default(),
    )
    .ok()
}

/// Rasterizes a hinted glyph using a caller-cached [`HintingInstance`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterize_glyph_with_hinting(
    font_data: &FontData,
    glyph_id: u32,
    font_size: f32,
    normalized_coords: &[NormalizedCoord],
    offset: (f32, f32),
    skew_deg: f32,
    embolden: bool,
    fg_rgba: [u8; 4],
    hinting: Option<&HintingInstance>,
) -> Option<RasterizedGlyph> {
    rasterize_glyph_inner(
        font_data,
        glyph_id,
        font_size,
        normalized_coords,
        offset,
        skew_deg,
        embolden,
        fg_rgba,
        hinting,
    )
}

/// Rasterizes an unhinted glyph at subpixel coordinates for perceptual rendering.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterize_glyph_unhinted(
    font_data: &FontData,
    glyph_id: u32,
    font_size: f32,
    normalized_coords: &[NormalizedCoord],
    offset: (f32, f32),
    skew_deg: f32,
    embolden: bool,
    fg_rgba: [u8; 4],
) -> Option<RasterizedGlyph> {
    rasterize_glyph_inner(
        font_data,
        glyph_id,
        font_size,
        normalized_coords,
        offset,
        skew_deg,
        embolden,
        fg_rgba,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn rasterize_glyph_inner(
    font_data: &FontData,
    glyph_id: u32,
    font_size: f32,
    normalized_coords: &[NormalizedCoord],
    offset: (f32, f32),
    skew_deg: f32,
    embolden: bool,
    fg_rgba: [u8; 4],
    hinting: Option<&HintingInstance>,
) -> Option<RasterizedGlyph> {
    if !font_size.is_finite() || font_size <= 0.0 {
        return None;
    }
    let font = FontRef::from_index(font_data.data.data(), font_data.index).ok()?;
    let gid = GlyphId::new(glyph_id);
    let location = LocationRef::new(normalized_coords);
    let fg = Color::from_rgba8(fg_rgba[0], fg_rgba[1], fg_rgba[2], fg_rgba[3]);

    if let Some(color_glyph) = rasterize_color_glyph(&font, gid, font_size, location, offset, fg) {
        return Some(color_glyph);
    }

    let size = Size::new(font_size);
    let path = outline_to_path(&font, gid, size, location, hinting)
        .or_else(|| outline_to_path(&font, gid, size, location, None));
    #[cfg(target_vendor = "apple")]
    let path = match path {
        Some(path) => Some(path),
        None => match super::apple::outline_to_path(
            font_data,
            &font,
            gid,
            font_size,
            normalized_coords,
            hash_coords(normalized_coords),
        ) {
            super::apple::AppleOutline::Path(path) => Some(path),
            super::apple::AppleOutline::Empty => {
                return Some(RasterizedGlyph {
                    content_type: ContentType::Mask,
                    left: 0,
                    top: 0,
                    width: 0,
                    height: 0,
                    data: Vec::new(),
                });
            }
            super::apple::AppleOutline::NotHvgl => None,
        },
    };
    let path = path?;

    // Parley synthesis skew is negative for forward-leaning oblique/italic glyphs;
    // since skrifa outlines are Y-up and atlas pixels are Y-down, negate the tan.
    let skew_x = if skew_deg.abs() > 0.01 {
        skew_deg.to_radians().tan()
    } else {
        0.0
    };
    let embolden_pad = if embolden {
        (font_size * 0.04).max(0.5)
    } else {
        0.0
    };
    let base_transform = Transform::from_row(1.0, 0.0, skew_x, -1.0, offset.0, offset.1);
    let bounds = path.clone().transform(base_transform)?.bounds();
    let left = (bounds.x() - embolden_pad).floor() as i32;
    let top = -(bounds.y() - embolden_pad).floor() as i32;
    let right = (bounds.right() + embolden_pad).ceil() as i32;
    let bottom = (bounds.bottom() + embolden_pad).ceil() as i32;
    let width = (right - left).max(0) as u32;
    let height = (bottom + top).max(0) as u32;
    if width == 0 || height == 0 || width > 2048 || height > 2048 {
        return Some(RasterizedGlyph {
            content_type: ContentType::Mask,
            left: 0,
            top: 0,
            width: 0,
            height: 0,
            data: Vec::new(),
        });
    }

    let local_transform = Transform::from_row(
        1.0,
        0.0,
        skew_x,
        -1.0,
        offset.0 - left as f32,
        offset.1 + top as f32,
    );
    let mut mask = Mask::new(width, height)?;
    mask.fill_path(&path, FillRule::Winding, true, local_transform);
    if embolden {
        let mut stroke_mask = Mask::new(width, height)?;
        let stroke = Stroke {
            width: embolden_pad,
            ..Default::default()
        };
        if let Some(stroked) = path.stroke(&stroke, 1.0) {
            stroke_mask.fill_path(&stroked, FillRule::Winding, true, local_transform);
            for (dst, src) in mask.data_mut().iter_mut().zip(stroke_mask.data().iter()) {
                *dst = (*dst).max(*src);
            }
        }
    }

    Some(RasterizedGlyph {
        content_type: ContentType::Mask,
        left: left.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
        top: top.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
        width: width as u16,
        height: height as u16,
        data: mask.take(),
    })
}
