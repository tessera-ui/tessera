use std::{
    num::NonZeroUsize,
    sync::{
        Arc, Weak,
        atomic::{AtomicU32, Ordering},
    },
};

use fontique::{
    Blob, Charmap, CharmapIndex, FallbackKey, FamilyId, FontInfoOverride, Language, Script,
    ScriptExt as _, UnicodeRangeSet,
};
use icu_segmenter::GraphemeClusterSegmenter;
use lru::LruCache;
use parking_lot::{ArcRwLockWriteGuard, Mutex, RawRwLock, RwLock};
use parley::{
    Alignment, AlignmentOptions, Brush, FontContext, FontFamily, FontVariation, FontVariations,
    FontWeight, GenericFamily, Layout, LayoutContext, Line, LineHeight, OverflowWrap,
    PositionedLayoutItem, RangedBuilder, StyleProperty, setting::Tag,
};
use smallvec::SmallVec;
use tessera_ui::{
    Color, Dp, PxPosition,
    render::{DrawContext, DrawablePipeline, FrameContext},
    wgpu,
};

use super::{
    atlas::{ClipBounds, GlyphAtlas, PreparedTextArea, TextBatchRenderer, TextBrush},
    command::{TextCommand, TextConstraint},
    editor::{TextAlign, TextScroll},
};

pub(crate) struct TextEngine {
    pub(crate) font_cx: FontContext,
    pub(crate) layout_cx: LayoutContext<TextBrush>,
    pub(crate) default_locale: Option<Language>,
    fallback_families: Vec<FamilyId>,
    #[cfg(target_family = "wasm")]
    startup_family: Option<FamilyId>,
}

impl TextEngine {
    fn new() -> Self {
        let locale_str = sys_locale::get_locale();
        let default_locale = locale_str
            .as_deref()
            .and_then(|raw| Language::parse(raw).ok());
        #[cfg_attr(
            not(any(target_os = "android", target_vendor = "apple", target_family = "wasm")),
            allow(unused_mut)
        )]
        let mut font_cx = FontContext::new();
        #[cfg(target_family = "wasm")]
        let startup_family = {
            let data = Blob::from(include_bytes!("../../../assets/Roboto-Regular.ttf").to_vec());
            let registered = font_cx.collection.register_fonts(data, None);
            let family_id = registered.first().map(|(id, _)| *id);
            if let Some(family_id) = family_id {
                for generic in [
                    GenericFamily::SansSerif,
                    GenericFamily::SystemUi,
                    GenericFamily::Serif,
                    GenericFamily::Monospace,
                ] {
                    font_cx
                        .collection
                        .set_generic_families(generic, std::iter::once(family_id));
                }
                register_fallback_family(
                    &mut font_cx.collection,
                    family_id,
                    default_locale.as_ref(),
                    None,
                );
            }
            family_id
        };
        #[cfg(target_os = "android")]
        super::android::configure_font_context(
            &mut font_cx,
            locale_str.as_deref().unwrap_or("en-US"),
        );
        #[cfg(target_vendor = "apple")]
        super::apple::configure_font_context(
            &mut font_cx,
            locale_str.as_deref().unwrap_or("en-US"),
        );
        Self {
            font_cx,
            layout_cx: LayoutContext::new(),
            default_locale,
            fallback_families: Vec::new(),
            #[cfg(target_family = "wasm")]
            startup_family,
        }
    }
}

#[path = "perceptual.rs"]
pub(crate) mod perceptual;

struct TextResources {
    engine: Arc<RwLock<TextEngine>>,
    font_revision: AtomicU32,
    short_layouts: Mutex<LruCache<TextLayoutKey, Weak<ShapedText>>>,
}

const SHORT_LAYOUT_CAPACITY: NonZeroUsize = match NonZeroUsize::new(1024) {
    Some(value) => value,
    None => panic!("short layout capacity must be non-zero"),
};
const SHORT_TEXT_BYTES: usize = 64;

#[derive(PartialEq, Eq, Hash)]
struct TextLayoutKey {
    text: Arc<str>,
    metrics: [u32; 3],
    weight: u16,
    optical_size: Option<u32>,
    point_size: Option<u32>,
    native_grid: Option<u32>,
    bullet_mask: Option<(char, Option<u32>)>,
    family: Option<&'static str>,
    bounds: [Option<u32>; 2],
    single_line: bool,
}

impl TextLayoutKey {
    fn new(text: &Arc<str>, format: TextFormat, constraint: &TextConstraint) -> Self {
        let TextFormat {
            font_size,
            line_height,
            font,
            native_grid,
            bullet_mask,
        } = format;
        Self {
            text: Arc::clone(text),
            metrics: [font_size, line_height, font.tracking_px].map(f32::to_bits),
            weight: font.weight,
            optical_size: font.optical_size.map(f32::to_bits),
            point_size: font.point_size.map(f32::to_bits),
            native_grid: native_grid.map(f32::to_bits),
            bullet_mask: bullet_mask.map(|m| (m.bullet, m.tracking_px.map(f32::to_bits))),
            family: font.family,
            bounds: [constraint.max_width, constraint.max_height]
                .map(|bound| bound.map(f32::to_bits)),
            single_line: constraint.single_line,
        }
    }
}

impl TextResources {
    fn cached_layout(&self, key: Option<&TextLayoutKey>) -> Option<Arc<ShapedText>> {
        key.and_then(|key| self.short_layouts.lock().get(key).and_then(Weak::upgrade))
    }

    fn create_layout(
        &self,
        key: Option<TextLayoutKey>,
        create: impl FnOnce(&mut TextEngine, u32) -> Arc<ShapedText>,
    ) -> Arc<ShapedText> {
        let mut engine = self.engine.write();
        let revision = self.font_revision.load(Ordering::Relaxed);
        let layout = create(&mut engine, revision);
        if let Some(key) = key {
            self.short_layouts.lock().put(key, Arc::downgrade(&layout));
        }
        layout
    }
}

#[cfg(not(target_family = "wasm"))]
static PRELOADED_ENGINE: std::sync::Mutex<Option<std::thread::JoinHandle<TextEngine>>> =
    std::sync::Mutex::new(None);

pub(crate) fn preload_system_fonts() {
    #[cfg(not(target_family = "wasm"))]
    {
        if let Ok(mut preloaded) = PRELOADED_ENGINE.lock()
            && preloaded.is_none()
        {
            *preloaded = std::thread::Builder::new()
                .name("tessera-fonts".into())
                .spawn(TextEngine::new)
                .ok();
        }
    }
}

impl Default for TextResources {
    fn default() -> Self {
        #[cfg(not(target_family = "wasm"))]
        let preloaded = PRELOADED_ENGINE
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
            .and_then(|handle| handle.join().ok());
        #[cfg(target_family = "wasm")]
        let preloaded = None;
        Self {
            engine: Arc::new(RwLock::new(preloaded.unwrap_or_else(TextEngine::new))),
            font_revision: AtomicU32::new(1),
            short_layouts: Mutex::new(LruCache::sparse(SHORT_LAYOUT_CAPACITY)),
        }
    }
}

pub(crate) fn shaping_engine() -> ArcRwLockWriteGuard<RawRwLock, TextEngine> {
    tessera_ui::runtime_resource::<TextResources>()
        .engine
        .write_arc()
}

pub(crate) fn current_font_revision() -> u32 {
    tessera_ui::runtime_resource::<TextResources>()
        .font_revision
        .load(Ordering::Relaxed)
}

fn append_fallback_preserving_system(
    collection: &mut fontique::Collection,
    key: FallbackKey,
    family_id: FamilyId,
    tail_family: Option<FamilyId>,
) {
    let mut families: Vec<FamilyId> = collection.fallback_families(key).collect();
    if families.contains(&family_id) {
        return;
    }
    if let Some(pos) = tail_family.and_then(|tail| families.iter().position(|&id| id == tail)) {
        families.insert(pos, family_id);
        collection.set_fallbacks(key, families.into_iter());
    } else {
        collection.append_fallbacks(key, std::iter::once(family_id));
    }
}

fn register_fallback_family(
    collection: &mut fontique::Collection,
    family_id: FamilyId,
    default_locale: Option<&Language>,
    tail_family: Option<FamilyId>,
) {
    const META_SCRIPTS: [Script; 3] = [
        Script::from_bytes(*b"Zyyy"),
        Script::from_bytes(*b"Zinh"),
        Script::from_bytes(*b"Zzzz"),
    ];
    const HANI_LOCALES: [&str; 6] = ["zh-HK", "zh-TW", "zh-MO", "zh-SG", "ja", "ko"];

    for script in Script::all_samples()
        .iter()
        .map(|&(script, _)| script)
        .chain(META_SCRIPTS)
    {
        append_fallback_preserving_system(
            collection,
            FallbackKey::new(script, None),
            family_id,
            tail_family,
        );
        if let Some(locale) = default_locale {
            let localized = FallbackKey::new(script, Some(locale));
            if localized.is_tracked() && !localized.is_default() {
                append_fallback_preserving_system(collection, localized, family_id, tail_family);
            }
        }
    }
    let hani = Script::from_bytes(*b"Hani");
    for tag in HANI_LOCALES {
        if let Ok(locale) = Language::parse(tag) {
            append_fallback_preserving_system(
                collection,
                FallbackKey::new(hani, Some(&locale)),
                family_id,
                tail_family,
            );
        }
    }
}

fn register_font_into_engine(
    engine: &mut TextEngine,
    family_name: &str,
    bytes: Arc<Vec<u8>>,
    fallback: &[(u32, u32)],
    coverage: &[(u32, u32)],
) -> bool {
    let unicode_range = (!coverage.is_empty() && coverage != [(0, 0x10ffff)]).then(|| {
        UnicodeRangeSet::new(
            coverage
                .iter()
                .filter(|&&(start, end)| start <= end)
                .map(|&(start, end)| start..=end),
        )
    });
    let info_override =
        (!family_name.is_empty() || unicode_range.is_some()).then_some(FontInfoOverride {
            family_name: (!family_name.is_empty()).then_some(family_name),
            unicode_range: unicode_range.as_ref(),
            ..Default::default()
        });
    let registered = engine
        .font_cx
        .collection
        .register_fonts(Blob::new(bytes), info_override);
    if registered.is_empty() {
        return false;
    }
    #[cfg(target_family = "wasm")]
    if family_name == "Roboto Variable" {
        for &(family_id, _) in &registered {
            for generic in [GenericFamily::SansSerif, GenericFamily::SystemUi] {
                let mut families: Vec<FamilyId> = engine
                    .font_cx
                    .collection
                    .generic_families(generic)
                    .collect();
                if !families.contains(&family_id) {
                    let insert_at = engine
                        .startup_family
                        .and_then(|startup| families.iter().position(|&id| id == startup))
                        .unwrap_or(families.len());
                    families.insert(insert_at, family_id);
                    engine
                        .font_cx
                        .collection
                        .set_generic_families(generic, families.into_iter());
                }
            }
        }
    }
    if !fallback.is_empty() {
        #[cfg(target_family = "wasm")]
        let tail_family = engine.startup_family;
        #[cfg(not(target_family = "wasm"))]
        let tail_family = None;
        for &(family_id, _) in &registered {
            if !engine.fallback_families.contains(&family_id) {
                engine.fallback_families.push(family_id);
                register_fallback_family(
                    &mut engine.font_cx.collection,
                    family_id,
                    engine.default_locale.as_ref(),
                    tail_family,
                );
            }
        }
    }
    true
}

/// Registers font bytes into the active runtime session's font context,
/// including optional script fallback registration and CSS `unicode-range`
/// coverage constraints.
pub(crate) fn register_font_source(
    family_name: &str,
    bytes: Arc<Vec<u8>>,
    fallback: &[(u32, u32)],
    coverage: &[(u32, u32)],
) -> bool {
    let resources = tessera_ui::runtime_resource::<TextResources>();
    let mut engine = resources.engine.write();
    if !register_font_into_engine(&mut engine, family_name, bytes, fallback, coverage) {
        return false;
    }
    let revision = resources.font_revision.load(Ordering::Relaxed);
    resources.font_revision.store(
        revision.checked_add(1).unwrap_or(revision),
        Ordering::Relaxed,
    );
    resources.short_layouts.lock().clear();
    true
}

pub(crate) fn is_family_installed(family_name: &str) -> bool {
    let resources = tessera_ui::runtime_resource::<TextResources>();
    let mut engine = resources.engine.write();
    engine.font_cx.collection.family_id(family_name).is_some()
}

pub(crate) fn uncovered_chars(family_name: Option<&str>, text: &str) -> SmallVec<[char; 16]> {
    if text.is_empty() {
        return SmallVec::new();
    }
    let Some(family_name) = family_name else {
        return text.chars().filter(|ch| !ch.is_control()).collect();
    };
    let faces: SmallVec<[(Blob<u8>, CharmapIndex); 4]> = {
        let resources = tessera_ui::runtime_resource::<TextResources>();
        let mut guard = resources.engine.write();
        let engine = &mut *guard;
        let Some(family) = engine.font_cx.collection.family_by_name(family_name) else {
            drop(guard);
            return text.chars().filter(|ch| !ch.is_control()).collect();
        };
        family
            .fonts()
            .iter()
            .filter(|font| font.unicode_range().is_none())
            .filter_map(|font| {
                let blob = font.load(Some(&mut engine.font_cx.source_cache))?;
                Some((blob, font.charmap_index()))
            })
            .collect()
    };
    if faces.is_empty() {
        return text.chars().filter(|ch| !ch.is_control()).collect();
    }
    let charmaps: SmallVec<[Charmap<'_>; 4]> = faces
        .iter()
        .filter_map(|(blob, index)| index.charmap(blob.data()))
        .collect();
    let mut uncovered = SmallVec::new();
    for ch in text.chars() {
        if ch.is_control() || uncovered.contains(&ch) {
            continue;
        }
        let covered = charmaps
            .iter()
            .any(|charmap| charmap.map(ch as u32).is_some_and(|gid| gid != 0));
        if !covered {
            uncovered.push(ch);
        }
    }
    uncovered
}

fn linear_to_srgb_channel(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

pub(crate) fn color_to_srgb_rgba(color: Color) -> [u8; 4] {
    [
        (linear_to_srgb_channel(color.r) * 255.0 + 0.5) as u8,
        (linear_to_srgb_channel(color.g) * 255.0 + 0.5) as u8,
        (linear_to_srgb_channel(color.b) * 255.0 + 0.5) as u8,
        (color.a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TextFont {
    weight: u16,
    optical_size: Option<f32>,
    point_size: Option<f32>,
    tracking_px: f32,
    family: Option<&'static str>,
}

/// Per-character layout masking applied to password bullet spans.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BulletMask {
    pub(crate) bullet: char,
    pub(crate) tracking_px: Option<f32>,
}

/// Resolved pixel typography parameters used for shaping and caching.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextFormat {
    font_size: f32,
    line_height: f32,
    font: TextFont,
    native_grid: Option<f32>,
    bullet_mask: Option<BulletMask>,
}

impl TextFormat {
    pub(crate) fn new(
        font_size: Dp,
        line_height: Dp,
        weight: u16,
        letter_spacing: Dp,
        family: Option<&'static str>,
    ) -> Self {
        Self {
            font_size: font_size.to_pixels_f32(),
            line_height: line_height.to_pixels_f32(),
            native_grid: None,
            bullet_mask: None,
            font: TextFont {
                weight: weight.clamp(1, 1000),
                optical_size: None,
                point_size: None,
                tracking_px: letter_spacing.to_pixels_f32(),
                family,
            },
        }
    }

    pub(crate) fn with_line_height_px(mut self, line_height: f32) -> Self {
        self.line_height = line_height;
        self
    }

    pub(crate) fn line_height(&self) -> f32 {
        self.line_height
    }

    pub(crate) fn family(&self) -> Option<&'static str> {
        self.font.family
    }

    pub(crate) fn with_optical_size(mut self, points: Option<f32>) -> Self {
        self.font.optical_size = points.filter(|points| points.is_finite() && *points > 0.0);
        self
    }

    pub(crate) fn with_point_size(mut self, points: Option<f32>) -> Self {
        self.font.point_size = points.filter(|points| points.is_finite() && *points > 0.0);
        self
    }

    pub(crate) fn with_native_rasterization(mut self, enabled: bool) -> Self {
        self.native_grid = enabled.then(|| Dp(1.0).to_pixels_f32());
        self
    }

    pub(crate) fn with_bullet_mask(mut self, mask: Option<BulletMask>) -> Self {
        self.bullet_mask = mask;
        self
    }
}

fn family_for_name(name: Option<&str>) -> FontFamily<'_> {
    match name {
        Some(family)
            if family.eq_ignore_ascii_case("monospace")
                || family.eq_ignore_ascii_case("ui-monospace") =>
        {
            FontFamily::from(GenericFamily::Monospace)
        }
        Some(family)
            if family.eq_ignore_ascii_case("serif") || family.eq_ignore_ascii_case("ui-serif") =>
        {
            FontFamily::from(GenericFamily::Serif)
        }
        Some(family)
            if family.eq_ignore_ascii_case("system-ui")
                || family.eq_ignore_ascii_case("ui-sans-serif") =>
        {
            FontFamily::from(GenericFamily::SystemUi)
        }
        Some(family) if family.eq_ignore_ascii_case("sans-serif") => {
            FontFamily::from(GenericFamily::SansSerif)
        }
        Some(family) => FontFamily::named(family),
        None => FontFamily::from(GenericFamily::SansSerif),
    }
}

fn builder_scale_and_font_size(format: TextFormat) -> (f32, f32) {
    match format.font.point_size {
        Some(point_size) if point_size > 0.0 && format.font_size > 0.0 => {
            (format.font_size / point_size, point_size)
        }
        _ => (1.0, format.font_size),
    }
}

fn push_format_defaults(
    builder: &mut RangedBuilder<'_, TextBrush>,
    format: TextFormat,
    scale: f32,
    logical_font_size: f32,
    default_brush: TextBrush,
    default_locale: Option<Language>,
) {
    builder.push_default(StyleProperty::FontFamily(family_for_name(
        format.font.family,
    )));
    builder.push_default(StyleProperty::FontSize(logical_font_size));
    builder.push_default(StyleProperty::FontWeight(FontWeight::new(f32::from(
        format.font.weight,
    ))));
    if let Some(optical_size) = format.font.optical_size {
        let variations = [FontVariation::new(Tag::new(b"opsz"), optical_size)];
        builder.push_default(StyleProperty::FontVariations(FontVariations::from(
            &variations,
        )));
    }
    builder.push_default(StyleProperty::LineHeight(LineHeight::Absolute(
        format.line_height / scale,
    )));
    builder.push_default(StyleProperty::LetterSpacing(
        format.font.tracking_px / scale,
    ));
    builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
    builder.push_default(StyleProperty::Brush(default_brush));
    if let Some(locale) = default_locale {
        builder.push_default(StyleProperty::Locale(Some(locale)));
    }
}

fn push_bullet_mask_spans(
    builder: &mut RangedBuilder<'_, TextBrush>,
    text: &str,
    mask: BulletMask,
    scale: f32,
) {
    let mut span_start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if ch == mask.bullet {
            if span_start.is_none() {
                span_start = Some(idx);
            }
        } else if let Some(start) = span_start.take() {
            builder.push(StyleProperty::Brush(TextBrush::hidden()), start..idx);
            if let Some(tracking_px) = mask.tracking_px {
                builder.push(
                    StyleProperty::LetterSpacing(tracking_px / scale),
                    start..idx,
                );
            }
        }
    }
    if let Some(start) = span_start {
        let end = text.len();
        builder.push(StyleProperty::Brush(TextBrush::hidden()), start..end);
        if let Some(tracking_px) = mask.tracking_px {
            builder.push(
                StyleProperty::LetterSpacing(tracking_px / scale),
                start..end,
            );
        }
    }
}

pub(crate) fn shape_parley_layout(
    engine: &mut TextEngine,
    text: &str,
    format: TextFormat,
    break_width: Option<f32>,
    alignment: Alignment,
    default_brush: TextBrush,
    align_when_unbounded: bool,
) -> Layout<TextBrush> {
    let default_locale = engine.default_locale;
    let (scale, logical_font_size) = builder_scale_and_font_size(format);
    let mut builder = engine
        .layout_cx
        .ranged_builder(&mut engine.font_cx, text, scale, false);
    push_format_defaults(
        &mut builder,
        format,
        scale,
        logical_font_size,
        default_brush,
        default_locale,
    );
    if let Some(mask) = format.bullet_mask {
        push_bullet_mask_spans(&mut builder, text, mask, scale);
    }
    let mut layout = builder.build(text);
    if break_width.is_some() || align_when_unbounded {
        layout.set_alignment(alignment, AlignmentOptions::default());
    }
    layout.break_all_lines(break_width);
    layout
}

fn ellipsize_single_line(
    engine: &mut TextEngine,
    text: &str,
    format: TextFormat,
    max_width: f32,
    brush: TextBrush,
) -> Layout<TextBrush> {
    let full = shape_parley_layout(engine, text, format, None, Alignment::Start, brush, false);
    let full_width = measure_layout(&full, format, TextAlign::Start, None).size[0] as f32;
    if full_width <= max_width + 0.01 {
        return full;
    }
    let ellipsis = "…";
    let ellipsis_layout = shape_parley_layout(
        engine,
        ellipsis,
        format,
        None,
        Alignment::Start,
        brush,
        false,
    );
    if ellipsis_layout.full_width() >= max_width {
        return ellipsis_layout;
    }
    let boundaries: Vec<usize> = GraphemeClusterSegmenter::new()
        .segment_str(text)
        .filter(|&b| b > 0 && b <= text.len())
        .collect();
    let mut low = 0usize;
    let mut high = boundaries.len();
    let mut best = 0usize;
    while low <= high {
        let mid = (low + high) / 2;
        let end = if mid == 0 { 0 } else { boundaries[mid - 1] };
        let candidate = format!("{}{ellipsis}", &text[..end]);
        let lay = shape_parley_layout(
            engine,
            &candidate,
            format,
            None,
            Alignment::Start,
            brush,
            false,
        );
        let w = measure_layout(&lay, format, TextAlign::Start, None).size[0] as f32;
        if w <= max_width + 0.01 {
            best = end;
            low = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            high = mid - 1;
        }
    }
    let truncated = format!("{}{ellipsis}", &text[..best]);
    shape_parley_layout(
        engine,
        &truncated,
        format,
        None,
        Alignment::Start,
        brush,
        false,
    )
}

/// Renders shaped text using the in-tree `wgpu` glyph atlas pipeline.
pub struct TextPipeline {
    atlas: GlyphAtlas,
    msaa: wgpu::MultisampleState,
    renderers: Vec<TextBatchRenderer>,
    next_renderer: usize,
}

impl TextPipeline {
    /// Creates a text pipeline for the target format and sample count.
    pub fn new(
        gpu: &wgpu::Device,
        _queue: &wgpu::Queue,
        config: &wgpu::SurfaceConfiguration,
        sample_count: u32,
    ) -> Self {
        let msaa = wgpu::MultisampleState {
            count: sample_count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        };
        let atlas = GlyphAtlas::new(
            gpu,
            config.format,
            msaa,
            tessera_ui::render::ui_stencil_state(),
        );
        let mut pipeline = Self {
            atlas,
            msaa,
            renderers: Vec::new(),
            next_renderer: 0,
        };
        let _ = pipeline.msaa;
        pipeline.push_renderer(gpu);
        pipeline
    }

    fn push_renderer(&mut self, device: &wgpu::Device) {
        self.renderers
            .push(TextBatchRenderer::new(device, &self.atlas));
    }
}

impl DrawablePipeline<TextCommand> for TextPipeline {
    fn begin_frame(&mut self, _context: &FrameContext<'_>) {
        self.next_renderer = 0;
        self.atlas.trim();
    }

    fn draw(&mut self, context: &mut DrawContext<TextCommand>) {
        if context.commands.is_empty() {
            return;
        }
        let areas = context.commands.iter().map(|(command, geometry)| {
            let origin = geometry.local_to_window.map_point(command.offset);
            command
                .data
                .prepared_area(origin, geometry.local_to_window.scale())
        });

        if self.next_renderer == self.renderers.len() {
            self.push_renderer(context.device);
        }
        let renderer = &mut self.renderers[self.next_renderer];
        self.next_renderer += 1;
        renderer.update_viewport(
            context.queue,
            context.target_size.width.positive(),
            context.target_size.height.positive(),
        );
        renderer.prepare(context.device, context.queue, &mut self.atlas, areas);
        renderer.render(&self.atlas, context.render_pass);
    }
}

/// Measurements of the visible glyph layout.
#[derive(Debug, Clone, PartialEq, Copy)]
#[allow(dead_code)]
pub struct TextMeasureInfo {
    /// The computed size of the text area.
    pub size: [u32; 2],
    /// Baseline offset of the first visible line.
    pub first_baseline: f32,
    /// Baseline offset of the last visible line.
    pub last_baseline: f32,
    /// Number of visible layout lines.
    pub line_count: u32,
}

fn line_baseline<B: Brush>(line: &Line<'_, B>, grid: Option<f32>) -> f32 {
    let metrics = line.metrics();
    let Some(grid) = grid.filter(|&grid| grid > 0.0) else {
        return metrics.baseline;
    };
    let mut ascent = 0.0_f32;
    let mut descent = 0.0_f32;
    let mut has_runs = false;
    for item in line.items() {
        if let PositionedLayoutItem::GlyphRun(glyph_run) = item {
            let font_metrics = glyph_run.run().font_metrics();
            ascent = ascent.max(font_metrics.ascent);
            descent = descent.max(font_metrics.descent);
            has_runs = true;
        }
    }
    if !has_runs {
        return metrics.baseline;
    }
    let leading = metrics.line_height / grid - ((ascent + descent) / grid).ceil();
    metrics.block_min_coord + ((ascent / grid).round() + leading * 0.5) * grid
}

fn measure_layout(
    layout: &Layout<TextBrush>,
    format: TextFormat,
    alignment: TextAlign,
    max_width: Option<f32>,
) -> TextMeasureInfo {
    let mut width = 0.0_f32;
    let mut first_baseline = 0.0_f32;
    let mut last_baseline = 0.0_f32;
    let mut line_count = 0u32;
    let trailing_spacing = format.font.tracking_px.max(0.0);

    for line in layout.lines() {
        let metrics = line.metrics();
        let baseline = line_baseline(&line, format.native_grid);
        let mut line_w = metrics.advance;
        if trailing_spacing > 0.0 && line.items().next().is_some() {
            line_w = (line_w - trailing_spacing).max(0.0);
        }
        width = width.max(line_w);
        if line_count == 0 {
            first_baseline = baseline;
        }
        last_baseline = baseline;
        line_count += 1;
    }
    if matches!(alignment, TextAlign::Center | TextAlign::End)
        && let Some(bound) = max_width
    {
        width = bound;
    }
    let height = if line_count == 0 {
        0.0
    } else {
        line_count as f32 * format.line_height
    };
    TextMeasureInfo {
        size: [width.ceil() as u32, height.ceil() as u32],
        first_baseline,
        last_baseline,
        line_count,
    }
}

struct ShapedText {
    layout: Arc<Layout<TextBrush>>,
    measure: TextMeasureInfo,
    font_revision: u32,
    scroll: TextScroll,
    alignment: TextAlign,
    max_width: Option<f32>,
}

impl std::fmt::Debug for ShapedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShapedText")
            .field("measure", &self.measure)
            .field("font_revision", &self.font_revision)
            .field("scroll", &self.scroll)
            .field("alignment", &self.alignment)
            .finish_non_exhaustive()
    }
}

/// Text data for rendering, including layout and style metadata.
#[derive(Debug, Clone)]
pub struct TextData {
    layout: Arc<ShapedText>,
    base_color: Color,
    current_color: Color,
    text: Arc<str>,
    format: TextFormat,
    is_custom_layout: bool,
    span_opacity: f32,
}

impl PartialEq for TextData {
    fn eq(&self, other: &Self) -> bool {
        if self.base_color != other.base_color
            || self.current_color != other.current_color
            || self.is_custom_layout != other.is_custom_layout
            || self.span_opacity != other.span_opacity
            || self.format != other.format
            || self.text != other.text
        {
            return false;
        }
        if Arc::ptr_eq(&self.layout, &other.layout) {
            return true;
        }
        self.layout.font_revision == other.layout.font_revision
            && self.layout.measure == other.layout.measure
            && self.layout.scroll == other.layout.scroll
            && self.layout.alignment == other.layout.alignment
            && self.layout.max_width == other.layout.max_width
            && (!self.is_custom_layout || Arc::ptr_eq(&self.layout.layout, &other.layout.layout))
    }
}

impl TextData {
    pub(crate) fn shape(
        text: String,
        color: Color,
        format: impl Into<TextFormat>,
        constraint: TextConstraint,
    ) -> Self {
        let format = format.into();
        crate::fonts::prepare(&text, format.family());
        Self::shape_prepared(text.into(), color, format, constraint)
    }

    pub(crate) fn shape_prepared(
        text: Arc<str>,
        color: Color,
        format: TextFormat,
        constraint: TextConstraint,
    ) -> Self {
        let resources = tessera_ui::runtime_resource::<TextResources>();
        let key = (text.len() <= SHORT_TEXT_BYTES)
            .then(|| TextLayoutKey::new(&text, format, &constraint));
        let layout = resources.cached_layout(key.as_ref()).unwrap_or_else(|| {
            resources.create_layout(key, |engine, revision| {
                Self::build_layout(engine, revision, &text, format, &constraint)
            })
        });
        Self {
            layout,
            base_color: color,
            current_color: color,
            text,
            format,
            is_custom_layout: false,
            span_opacity: 1.0,
        }
    }

    /// Shapes a rich-text paragraph with per-run colors and metadata.
    #[allow(dead_code)]
    #[allow(clippy::type_complexity)]
    pub(crate) fn shape_rich(
        runs: &[(String, Option<Color>, usize)],
        format: TextFormat,
        constraint: &TextConstraint,
    ) -> (Self, Vec<(usize, f32, f32, f32, f32, f32)>) {
        let full_text: String = runs.iter().map(|(s, _, _)| s.as_str()).collect();
        crate::fonts::prepare(&full_text, format.family());
        let mut engine = shaping_engine();
        let revision = current_font_revision();
        let default_locale = engine.default_locale;
        let (scale, logical_font_size) = builder_scale_and_font_size(format);
        let engine = &mut *engine;
        let mut builder =
            engine
                .layout_cx
                .ranged_builder(&mut engine.font_cx, &full_text, scale, false);
        push_format_defaults(
            &mut builder,
            format,
            scale,
            logical_font_size,
            TextBrush::default(),
            default_locale,
        );
        let mut offset = 0usize;
        for (segment, color_opt, metadata) in runs {
            let end = offset + segment.len();
            if end > offset {
                let brush = match color_opt {
                    Some(color) => TextBrush::new(color_to_srgb_rgba(*color), *metadata),
                    None => TextBrush::default_with_metadata(*metadata),
                };
                builder.push(StyleProperty::Brush(brush), offset..end);
            }
            offset = end;
        }
        let mut layout = builder.build(&full_text);
        layout.break_all_lines(constraint.max_width);
        let mut boxes = Vec::new();
        for line in layout.lines() {
            let m = line.metrics();
            let baseline = line_baseline(&line, format.native_grid);
            let line_top = m.block_min_coord;
            let line_h = (m.block_max_coord - m.block_min_coord).max(m.line_height);
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(gr) = item else {
                    continue;
                };
                let metadata = gr.style().brush.metadata;
                if metadata == 0 {
                    continue;
                }
                let advance = gr.advance();
                if advance > 0.0 {
                    boxes.push((
                        metadata,
                        gr.offset(),
                        line_top,
                        advance,
                        line_h.max(format.line_height),
                        baseline,
                    ));
                }
            }
        }
        let measure = measure_layout(&layout, format, TextAlign::Start, constraint.max_width);
        let data = Self {
            layout: Arc::new(ShapedText {
                layout: Arc::new(layout),
                measure,
                font_revision: revision,
                scroll: TextScroll::default(),
                alignment: TextAlign::Start,
                max_width: constraint.max_width,
            }),
            base_color: Color::WHITE,
            current_color: Color::WHITE,
            text: full_text.into(),
            format,
            is_custom_layout: true,
            span_opacity: 1.0,
        };
        (data, boxes)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_parley_layout(
        layout: Arc<Layout<TextBrush>>,
        color: Color,
        text: &str,
        format: TextFormat,
        scroll: TextScroll,
        alignment: TextAlign,
        max_width: Option<f32>,
        font_revision: u32,
    ) -> Self {
        let measure = measure_layout(&layout, format, alignment, max_width);
        Self {
            layout: Arc::new(ShapedText {
                layout,
                measure,
                font_revision,
                scroll,
                alignment,
                max_width,
            }),
            base_color: color,
            current_color: color,
            text: Arc::from(text),
            format,
            is_custom_layout: true,
            span_opacity: 1.0,
        }
    }

    pub(crate) fn matches_text(&self, text: &str, format: TextFormat) -> bool {
        self.text.as_ref() == text
            && self.format == format
            && self.layout.font_revision == current_font_revision()
    }

    pub(crate) fn relayout(&mut self, constraint: &TextConstraint) {
        let resources = tessera_ui::runtime_resource::<TextResources>();
        let key = (self.text.len() <= SHORT_TEXT_BYTES)
            .then(|| TextLayoutKey::new(&self.text, self.format, constraint));
        self.layout = resources.cached_layout(key.as_ref()).unwrap_or_else(|| {
            resources.create_layout(key, |engine, revision| {
                Self::build_layout(engine, revision, &self.text, self.format, constraint)
            })
        });
    }

    fn build_layout(
        engine: &mut TextEngine,
        font_revision: u32,
        text: &str,
        format: TextFormat,
        constraint: &TextConstraint,
    ) -> Arc<ShapedText> {
        let sanitized = (constraint.single_line && text.contains(['\r', '\n']))
            .then(|| text.replace(['\r', '\n'], " "));
        let source = sanitized.as_deref().unwrap_or(text);
        let default_brush = TextBrush::default();
        let layout = if constraint.single_line {
            match constraint.max_width {
                Some(max_width) => {
                    ellipsize_single_line(engine, source, format, max_width, default_brush)
                }
                None => shape_parley_layout(
                    engine,
                    source,
                    format,
                    None,
                    Alignment::Start,
                    default_brush,
                    false,
                ),
            }
        } else {
            shape_parley_layout(
                engine,
                source,
                format,
                constraint.max_width,
                Alignment::Start,
                default_brush,
                false,
            )
        };
        let measure = measure_layout(&layout, format, TextAlign::Start, constraint.max_width);
        Arc::new(ShapedText {
            layout: Arc::new(layout),
            measure,
            font_revision,
            scroll: TextScroll::default(),
            alignment: TextAlign::Start,
            max_width: constraint.max_width,
        })
    }

    pub(crate) fn prepared_area<'a>(
        &'a self,
        start_pos: PxPosition,
        scale: f32,
    ) -> PreparedTextArea<'a> {
        let [width, height] = self.layout.measure.size;
        let bounds = ClipBounds {
            left: start_pos.x.floor() as i32,
            top: start_pos.y.floor() as i32,
            right: (start_pos.x + width as f32 * scale).ceil() as i32,
            bottom: (start_pos.y + height as f32 * scale).ceil() as i32,
        };
        PreparedTextArea {
            layout: &self.layout.layout,
            left: start_pos.x - self.layout.scroll.horizontal * scale,
            top: start_pos.y - self.layout.scroll.vertical * scale,
            scale,
            bounds,
            default_color: color_to_srgb_rgba(self.current_color),
            span_opacity: self.span_opacity,
        }
    }

    pub(crate) fn set_scroll(&mut self, scroll: TextScroll) {
        if self.layout.scroll == scroll {
            return;
        }
        let next = ShapedText {
            layout: Arc::clone(&self.layout.layout),
            measure: self.layout.measure,
            font_revision: self.layout.font_revision,
            scroll,
            alignment: self.layout.alignment,
            max_width: self.layout.max_width,
        };
        self.layout = Arc::new(next);
    }

    pub(crate) fn set_color(&mut self, color: Color) {
        self.base_color = color;
        self.current_color = color;
    }

    pub(crate) fn measure_info(&self) -> TextMeasureInfo {
        self.layout.measure
    }

    pub(crate) fn single_glyph_advance_dp(ch: char, format: impl Into<TextFormat>) -> Option<f64> {
        let data = Self::shape(
            ch.to_string(),
            Color::BLACK,
            format,
            TextConstraint::default(),
        );
        for line in data.layout.layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let adv = run.advance();
                if adv.is_finite() && adv > 0.0 {
                    return Some(Dp::from_pixels_f32(adv).0);
                }
            }
        }
        None
    }

    pub(crate) fn is_monospace_format(mut format: TextFormat) -> bool {
        format.font.tracking_px = 0.0;
        format.bullet_mask = None;
        let (Some(adv_i), Some(adv_w)) = (
            Self::single_glyph_advance_dp('i', format),
            Self::single_glyph_advance_dp('W', format),
        ) else {
            return false;
        };
        adv_i > 0.0 && (adv_w - adv_i).abs() <= (adv_w * 0.02).max(0.05)
    }

    pub(crate) fn masked_bullet_centers_px(&self) -> (Vec<(f32, f32)>, bool) {
        if self.text.is_empty() {
            return (Vec::new(), false);
        }
        let mut centers = Vec::new();
        let mut has_visible_glyphs = false;
        for line in self.layout.layout.lines() {
            let m = line.metrics();
            let line_h = (m.block_max_coord - m.block_min_coord).max(m.line_height);
            let center_y = m.block_min_coord + line_h * 0.5 - self.layout.scroll.vertical;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                if glyph_run.style().brush.hidden {
                    let mut cell_x = glyph_run.offset();
                    for glyph in glyph_run.glyphs() {
                        let cell = glyph.advance;
                        centers.push((
                            cell_x + cell * 0.5 - self.layout.scroll.horizontal,
                            center_y,
                        ));
                        cell_x += cell;
                    }
                } else if glyph_run.glyphs().next().is_some() {
                    has_visible_glyphs = true;
                }
            }
        }
        (centers, has_visible_glyphs)
    }

    pub(crate) fn apply_opacity(&mut self, opacity: f32) {
        let opacity = opacity.clamp(0.0, 1.0);
        let target_alpha = (self.base_color.a * opacity).clamp(0.0, 1.0);
        let target_color = self.base_color.with_alpha(target_alpha);
        if (target_color.a - self.current_color.a).abs() <= f32::EPSILON
            && (target_color.r - self.current_color.r).abs() <= f32::EPSILON
            && (target_color.g - self.current_color.g).abs() <= f32::EPSILON
            && (target_color.b - self.current_color.b).abs() <= f32::EPSILON
            && (self.span_opacity - opacity).abs() <= f32::EPSILON
        {
            return;
        }
        self.current_color = target_color;
        self.span_opacity = opacity;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use parley::PositionedLayoutItem;
    use tessera_ui::{Color, Dp};

    use super::{TextConstraint, TextData, TextFormat, TextScroll, shaping_engine};

    fn body_large_format() -> TextFormat {
        TextFormat::new(Dp(16.0), Dp(24.0), 400, Dp(0.5), None)
    }

    fn body_medium_format() -> TextFormat {
        TextFormat::new(Dp(14.0), Dp(20.0), 400, Dp(0.25), None)
    }

    #[test]
    fn optical_size_and_point_size_have_independent_retained_layouts() {
        let session = tessera_ui::RuntimeSession::new();
        let _session = session.enter();
        let format = TextFormat::new(Dp(16.0), Dp(24.0), 400, Dp(0.0), None);
        let shape = |format| {
            TextData::shape_prepared(
                "Independent sizing".into(),
                Color::BLACK,
                format,
                TextConstraint::default(),
            )
        };
        let original = shape(format);
        let native = shape(format.with_native_rasterization(true));
        assert!(!Arc::ptr_eq(&original.layout, &native.layout));
        assert!(Arc::ptr_eq(
            &native.layout,
            &shape(format.with_native_rasterization(true)).layout
        ));
        assert!(native.format.native_grid.is_some());
        assert!(original.format.native_grid.is_none());
        let optical = shape(format.with_optical_size(Some(17.0)));
        let tracked = shape(format.with_point_size(Some(13.0)));
        let combined = shape(
            format
                .with_optical_size(Some(17.0))
                .with_point_size(Some(13.0)),
        );
        assert!(!Arc::ptr_eq(&original.layout, &optical.layout));
        assert!(!Arc::ptr_eq(&original.layout, &tracked.layout));
        assert!(!Arc::ptr_eq(&optical.layout, &combined.layout));
        assert!(!Arc::ptr_eq(&tracked.layout, &combined.layout));
        assert!(Arc::ptr_eq(&original.layout, &shape(format).layout));
        assert!(Arc::ptr_eq(
            &combined.layout,
            &shape(
                format
                    .with_optical_size(Some(17.0))
                    .with_point_size(Some(13.0))
            )
            .layout
        ));
    }

    #[test]
    fn independent_short_text_layouts_measure_consistently_across_constraints() {
        let session = tessera_ui::RuntimeSession::new();
        let _session = session.enter();
        let style = body_large_format();
        let shape = |color, max_width| {
            TextData::shape(
                "Shared label".into(),
                color,
                style,
                TextConstraint {
                    max_width,
                    ..Default::default()
                },
            )
        };
        let original = shape(Color::BLACK, None);
        let other_color = shape(Color::WHITE, None);
        assert_eq!(original.measure_info(), other_color.measure_info());
        let origin = tessera_ui::PxPosition::ZERO;
        assert_ne!(
            original.prepared_area(origin, 1.0).default_color,
            other_color.prepared_area(origin, 1.0).default_color
        );

        let mut resized = original.clone();
        let narrow = TextConstraint {
            max_width: Some(10.0),
            ..Default::default()
        };
        resized.relayout(&narrow);
        let narrower = shape(Color::BLACK, Some(10.0));
        assert_eq!(resized.measure_info(), narrower.measure_info());
    }

    #[test]
    fn retained_text_copies_isolate_scroll_and_opacity() {
        let session = tessera_ui::RuntimeSession::new();
        let _session = session.enter();
        let original = TextData::shape(
            "Shared shaped glyphs".into(),
            Color::BLACK,
            body_large_format(),
            TextConstraint::default(),
        );
        let origin = tessera_ui::PxPosition::from_f32_xy(20.0, 30.0);
        let mut faded = original.clone();
        let mut scrolled = original.clone();
        scrolled.set_scroll(TextScroll {
            horizontal: 13.5,
            vertical: 0.0,
        });
        assert_eq!(scrolled.prepared_area(origin, 1.0).left, 6.5);
        assert_eq!(original.prepared_area(origin, 1.0).left, 20.0);
        faded.apply_opacity(0.5);
        assert_eq!(faded.prepared_area(origin, 1.0).default_color[3], 128);
        assert_eq!(original.prepared_area(origin, 1.0).default_color[3], 255);
        assert_eq!(scrolled.prepared_area(origin, 1.0).default_color[3], 255);
    }

    #[test]
    fn horizontal_buffer_scroll_moves_glyph_origin_without_moving_clip_bounds() {
        let session = tessera_ui::RuntimeSession::new();
        let _session = session.enter();
        let before = TextData::shape(
            "Scrollable editor text".into(),
            Color::BLACK,
            body_large_format(),
            TextConstraint {
                max_width: Some(60.0),
                max_height: Some(24.0),
                ..Default::default()
            },
        );
        let mut after = before.clone();
        after.set_scroll(TextScroll {
            horizontal: 13.5,
            vertical: 0.0,
        });
        let origin = tessera_ui::PxPosition::from_f32_xy(80.25, 50.5);
        let original_area = before.prepared_area(origin, 1.5);
        let scrolled_area = after.prepared_area(origin, 1.5);
        assert_eq!(scrolled_area.left, 60.0);
        assert_eq!(scrolled_area.top, 50.5);
        assert_eq!(scrolled_area.bounds, original_area.bounds);
        assert_ne!(before, after);
    }

    #[test]
    fn wrapping_keeps_words_intact_relays_out_like_fresh_shaping_and_breaks_long_words() {
        let session = tessera_ui::RuntimeSession::new();
        let _session = session.enter();
        let style = body_medium_format();
        let alpha = TextData::shape(
            "alpha ".to_string(),
            Color::BLACK,
            style,
            TextConstraint::default(),
        );
        let beta = TextData::shape(
            "beta".to_string(),
            Color::BLACK,
            style,
            TextConstraint::default(),
        );
        let width = alpha.measure_info().size[0] as f32 + beta.measure_info().size[0] as f32 / 2.0;
        let narrow = TextConstraint {
            max_width: Some(width),
            ..Default::default()
        };
        let phrase = TextData::shape("alpha beta".into(), Color::BLACK, style, narrow.clone());
        assert_eq!(phrase.measure_info().line_count, 2);
        let unconstrained = TextData::shape(
            "alpha beta".to_string(),
            Color::BLACK,
            style,
            TextConstraint::default(),
        );
        let mut relaid = unconstrained.clone();
        relaid.relayout(&narrow);
        assert_eq!(relaid.measure_info(), phrase.measure_info());
        relaid.relayout(&TextConstraint::default());
        assert_eq!(relaid.measure_info(), unconstrained.measure_info());
        let long = TextData::shape(
            "supercalifragilisticexpialidocious".to_string(),
            Color::BLACK,
            style,
            TextConstraint {
                max_width: Some(width),
                max_height: None,
                ..Default::default()
            },
        );
        assert!(long.measure_info().line_count > 1);
    }

    #[test]
    fn measured_width_excludes_trailing_positive_letter_spacing() {
        let session = tessera_ui::RuntimeSession::new();
        let _session = session.enter();
        let untracked = TextFormat::new(Dp(11.0), Dp(16.0), 500, Dp(0.0), None);
        let tracked = TextFormat::new(Dp(11.0), Dp(16.0), 500, Dp(4.0), None);

        let single_untracked = TextData::shape(
            "1".into(),
            Color::BLACK,
            untracked,
            TextConstraint::default(),
        );
        let single_tracked =
            TextData::shape("1".into(), Color::BLACK, tracked, TextConstraint::default());
        assert_eq!(
            single_tracked.measure_info().size[0],
            single_untracked.measure_info().size[0],
        );

        let pair_untracked = TextData::shape(
            "11".into(),
            Color::BLACK,
            untracked,
            TextConstraint::default(),
        );
        let pair_tracked = TextData::shape(
            "11".into(),
            Color::BLACK,
            tracked,
            TextConstraint::default(),
        );
        assert!(pair_tracked.measure_info().size[0] >= pair_untracked.measure_info().size[0] + 3);
    }

    #[test]
    fn register_font_bytes_honors_family_name_override() {
        let session = tessera_ui::RuntimeSession::new();
        let _session = session.enter();
        let font_bytes = include_bytes!("../../../assets/Roboto-Regular.ttf");
        assert!(crate::fonts::register_font_bytes(
            Some("Tessera Alias Sans"),
            font_bytes
        ));
        assert!(crate::fonts::register_font_bytes(None, font_bytes));
        assert!(
            shaping_engine()
                .font_cx
                .collection
                .family_id("Tessera Alias Sans")
                .is_some()
        );
        assert!(
            shaping_engine()
                .font_cx
                .collection
                .family_id("Roboto")
                .is_some()
        );
        let format = TextFormat::new(
            Dp(16.0),
            Dp(24.0),
            400,
            Dp::ZERO,
            Some("Tessera Alias Sans"),
        );
        let shaped = TextData::shape(
            "Hello".into(),
            Color::BLACK,
            format,
            TextConstraint::default(),
        );
        let mut matched_font = false;
        for line in shaped.layout.layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(run) = item {
                    let data = run.run().font().data.data();
                    if data == font_bytes.as_slice() {
                        matched_font = true;
                    }
                }
            }
        }
        assert!(
            matched_font,
            "shaped run must resolve to the font registered under the overridden family name"
        );
        assert!(crate::fonts::register_font_bytes(
            Some("Tessera Alias Sans"),
            font_bytes
        ));
        let reshaped = TextData::shape(
            "Hello".into(),
            Color::BLACK,
            format,
            TextConstraint::default(),
        );
        assert_eq!(shaped.measure_info(), reshaped.measure_info());
        assert_ne!(shaped, reshaped);
    }

    fn empty_text_engine() -> super::TextEngine {
        super::TextEngine {
            font_cx: parley::FontContext {
                collection: fontique::Collection::new(fontique::CollectionOptions {
                    shared: false,
                    system_fonts: false,
                }),
                source_cache: fontique::SourceCache::default(),
            },
            layout_cx: parley::LayoutContext::new(),
            default_locale: fontique::Language::parse("zh-CN").ok(),
            fallback_families: Vec::new(),
            #[cfg(target_family = "wasm")]
            startup_family: None,
        }
    }

    #[test]
    fn subset_fallback_faces_respect_unicode_range_and_resolve_mixed_runs() {
        let mut engine = empty_text_engine();
        let font_data = include_bytes!("../../../assets/Roboto-Regular.ttf");
        let primary_bytes = Arc::new(font_data.to_vec());
        let subset_a_bytes = Arc::new(font_data.to_vec());
        let subset_b_bytes = Arc::new(font_data.to_vec());

        assert!(super::register_font_into_engine(
            &mut engine,
            "Latin Only",
            Arc::clone(&primary_bytes),
            &[],
            &[(u32::from('A'), u32::from('A'))],
        ));
        let latin_id = engine
            .font_cx
            .collection
            .family_id("Latin Only")
            .expect("primary family registered");
        engine
            .font_cx
            .collection
            .set_generic_families(parley::GenericFamily::SansSerif, std::iter::once(latin_id));

        assert!(super::register_font_into_engine(
            &mut engine,
            "Web Subset Fallback",
            Arc::clone(&subset_a_bytes),
            &[(u32::from('A'), u32::from('A'))],
            &[(u32::from('A'), u32::from('A'))],
        ));
        assert!(super::register_font_into_engine(
            &mut engine,
            "Web Subset Fallback",
            Arc::clone(&subset_b_bytes),
            &[(u32::from('B'), u32::from('B'))],
            &[(u32::from('B'), u32::from('B'))],
        ));

        let mut query = engine
            .font_cx
            .collection
            .query(&mut engine.font_cx.source_cache);
        query.set_families([fontique::QueryFamily::Named("Web Subset Fallback")]);
        let mut subset_ranges = Vec::new();
        query.matches_with(|font| {
            subset_ranges.push((
                font.blob.data().as_ptr(),
                font.in_unicode_range('A'),
                font.in_unicode_range('B'),
                font.in_unicode_range('C'),
            ));
            fontique::QueryStatus::Continue
        });
        assert_eq!(subset_ranges.len(), 2);
        assert!(subset_ranges.contains(&(subset_a_bytes.as_ptr(), true, false, false)));
        assert!(subset_ranges.contains(&(subset_b_bytes.as_ptr(), false, true, false)));
        drop(query);

        for family in [None, Some("Latin Only")] {
            let format = TextFormat::new(Dp(16.0), Dp(24.0), 400, Dp::ZERO, family);
            let layout = super::shape_parley_layout(
                &mut engine,
                "AB",
                format,
                None,
                parley::Alignment::Start,
                super::TextBrush::default(),
                false,
            );
            let mut resolved = Vec::new();
            for line in layout.lines() {
                for item in line.items() {
                    if let PositionedLayoutItem::GlyphRun(run) = item {
                        let ptr = run.run().font().data.data().as_ptr();
                        let range = run.run().text_range();
                        let non_zero = run.positioned_glyphs().all(|glyph| glyph.id != 0);
                        resolved.push((range, ptr, non_zero));
                    }
                }
            }
            assert_eq!(resolved.len(), 2, "family={family:?}");
            assert_eq!(resolved[0], (0..1, primary_bytes.as_ptr(), true));
            assert_eq!(resolved[1], (1..2, subset_b_bytes.as_ptr(), true));
        }
    }

    #[test]
    fn fallback_family_registers_hani_and_common_scripts() {
        let mut engine = empty_text_engine();
        let bytes = Arc::new(include_bytes!("../../../assets/Roboto-Regular.ttf").to_vec());
        assert!(super::register_font_into_engine(
            &mut engine,
            "Noto Sans SC Variable",
            bytes,
            &[(0x4E00, 0x9FFF)],
            &[(0x4E00, 0x9FFF)],
        ));
        let fallback_id = engine
            .font_cx
            .collection
            .family_id("Noto Sans SC Variable")
            .expect("fallback family registered");
        let hani = fontique::Script::from_bytes(*b"Hani");
        assert!(
            engine
                .font_cx
                .collection
                .fallback_families(fontique::FallbackKey::new(hani, None))
                .any(|id| id == fallback_id)
        );
        for tag in ["zh-CN", "zh-TW", "zh-HK", "ja", "ko"] {
            let locale = fontique::Language::parse(tag).expect("valid locale tag");
            assert!(
                engine
                    .font_cx
                    .collection
                    .fallback_families(fontique::FallbackKey::new(hani, Some(&locale)))
                    .any(|id| id == fallback_id),
                "missing Hani fallback for {tag}"
            );
        }
        let common = fontique::Script::from_bytes(*b"Zyyy");
        assert!(
            engine
                .font_cx
                .collection
                .fallback_families(fontique::FallbackKey::new(common, None))
                .any(|id| id == fallback_id)
        );
    }

    #[test]
    fn fallback_family_inserts_before_tail_family() {
        let mut engine = empty_text_engine();
        let bytes = Arc::new(include_bytes!("../../../assets/Roboto-Regular.ttf").to_vec());
        let blob = fontique::Blob::new(bytes);
        let startup = engine.font_cx.collection.register_fonts(blob.clone(), None)[0].0;
        let dynamic = engine.font_cx.collection.register_fonts(
            blob,
            Some(fontique::FontInfoOverride {
                family_name: Some("Dynamic Fallback"),
                ..Default::default()
            }),
        )[0]
        .0;
        super::register_fallback_family(
            &mut engine.font_cx.collection,
            startup,
            engine.default_locale.as_ref(),
            None,
        );
        super::register_fallback_family(
            &mut engine.font_cx.collection,
            dynamic,
            engine.default_locale.as_ref(),
            Some(startup),
        );
        let hani = fontique::Script::from_bytes(*b"Hani");
        let list: Vec<_> = engine
            .font_cx
            .collection
            .fallback_families(fontique::FallbackKey::new(hani, None))
            .collect();
        assert_eq!(list, vec![dynamic, startup]);
    }
}
