//! Shared SF-Symbol-inspired vector icons, gradient backdrops, badges, and chips for the Cupertino 27 showcase.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    experiment::cupertino::{
        text::text,
        theme::{ContentColor, CupertinoIdiom, CupertinoTheme, TextStyle},
    },
    image::{ImageData, image},
    modifier::ModifierExt as _,
    painter::Painter,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};
use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{Color, Dp, Modifier, remember_with_key, tessera, use_context};

/// SF-Symbols-inspired vector glyphs rendered through Tessera's SVG vector pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CupertinoSymbol {
    SparklesStack,
    Gear,
    SliderGrid,
    SearchCircleFill,
    SparkleMagnifyingGlass,
    MagnifyingGlass,
    XmarkCircleFill,
    SidebarSquares,
    SquareGrid,
    GaugeDotsNeedle,
    GaugeNeedleFill,
    StackedSheets,
    WaveformSearch,
    HexagonGrid,
    Layers3D,
    SunBadge,
    Play,
    Pause,
    SpeakerWave,
    AirPlay,
    Bookmark,
    SunMin,
    SunMax,
    PencilTip,
    Lasso,
    Paintbrush,
    PaintbrushFill,
    ShareUp,
    Ellipsis,
    Airplane,
    Wifi,
    Network,
    Clockwise,
    HandTap,
    TextSize,
    MenuSelection,
    CheckCircle,
    ChevronLeft,
    ChevronRight,
    SortArrows,
    Clock,
    Trash,
    Bold,
    Italic,
    Sparkles,
    VerifiedSeal,
    GlassOverlap,
    CapsuleHalf,
    CapsuleFill,
    ArrowUpLeft,
    CursorIBeam,
    DocText,
    TableCells,
    TableCellsFill,
    ListIndent,
    Folder,
    FunctionFx,
    ChartDoc,
    Tray,
    WaveformEcg,
    WindowOnRect,
    BottomSheetInset,
    ExclamationBubble,
    TrashCircle,
    WarningTriangle,
    Globe,
}

impl CupertinoSymbol {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 66] = [
        Self::SparklesStack,
        Self::Gear,
        Self::SliderGrid,
        Self::SearchCircleFill,
        Self::SparkleMagnifyingGlass,
        Self::MagnifyingGlass,
        Self::XmarkCircleFill,
        Self::SidebarSquares,
        Self::SquareGrid,
        Self::GaugeDotsNeedle,
        Self::GaugeNeedleFill,
        Self::StackedSheets,
        Self::WaveformSearch,
        Self::HexagonGrid,
        Self::Layers3D,
        Self::SunBadge,
        Self::Play,
        Self::Pause,
        Self::SpeakerWave,
        Self::AirPlay,
        Self::Bookmark,
        Self::SunMin,
        Self::SunMax,
        Self::PencilTip,
        Self::Lasso,
        Self::Paintbrush,
        Self::PaintbrushFill,
        Self::ShareUp,
        Self::Ellipsis,
        Self::Airplane,
        Self::Wifi,
        Self::Network,
        Self::Clockwise,
        Self::HandTap,
        Self::TextSize,
        Self::MenuSelection,
        Self::CheckCircle,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::SortArrows,
        Self::Clock,
        Self::Trash,
        Self::Bold,
        Self::Italic,
        Self::Sparkles,
        Self::VerifiedSeal,
        Self::GlassOverlap,
        Self::CapsuleHalf,
        Self::CapsuleFill,
        Self::ArrowUpLeft,
        Self::CursorIBeam,
        Self::DocText,
        Self::TableCells,
        Self::TableCellsFill,
        Self::ListIndent,
        Self::Folder,
        Self::FunctionFx,
        Self::ChartDoc,
        Self::Tray,
        Self::WaveformEcg,
        Self::WindowOnRect,
        Self::BottomSheetInset,
        Self::ExclamationBubble,
        Self::TrashCircle,
        Self::WarningTriangle,
        Self::Globe,
    ];
}

fn linear_to_srgb(channel: f32) -> f32 {
    let clamped = channel.clamp(0.0, 1.0);
    if clamped <= 0.003_130_8 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_to_linear(channel: f32) -> f32 {
    let clamped = channel.clamp(0.0, 1.0);
    if clamped <= 0.04045 {
        clamped / 12.92
    } else {
        ((clamped + 0.055) / 1.055).powf(2.4)
    }
}

fn color_to_srgba8(color: Color) -> [u8; 4] {
    [
        (linear_to_srgb(color.r) * 255.0).round() as u8,
        (linear_to_srgb(color.g) * 255.0).round() as u8,
        (linear_to_srgb(color.b) * 255.0).round() as u8,
        (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn color_to_srgb_f32(color: Color) -> [f32; 4] {
    [
        linear_to_srgb(color.r),
        linear_to_srgb(color.g),
        linear_to_srgb(color.b),
        color.a.clamp(0.0, 1.0),
    ]
}

/// Blends a foreground color with opacity `alpha` over an opaque background color in sRGB space
/// to match SwiftUI `.opacity(alpha)` compositing.
pub(crate) fn blend_over(fg: Color, alpha: f32, bg: Color) -> Color {
    let a = (alpha * fg.a).clamp(0.0, 1.0);
    let inv = 1.0 - a;
    Color::new(
        srgb_to_linear(linear_to_srgb(fg.r) * a + linear_to_srgb(bg.r) * inv),
        srgb_to_linear(linear_to_srgb(fg.g) * a + linear_to_srgb(bg.g) * inv),
        srgb_to_linear(linear_to_srgb(fg.b) * a + linear_to_srgb(bg.b) * inv),
        1.0,
    )
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Returns `(vb_w, vb_h, svg_body)` using `currentColor` for `symbol`.
///
/// Each glyph uses an intrinsic optical viewBox normalized around the `24.0` baseline so
/// non-square symbols preserve their exact proportions when `cupertino_symbol` scales by `size / 24.0`.
/// Every path avoids `<clipPath>`, `<mask>`, `<filter>`, `stroke-dasharray`, gradients, and text
/// so `usvg`/`lyon` tessellates every glyph cleanly into GPU MSAA4 vector geometry.
pub(crate) fn symbol_svg_spec(symbol: CupertinoSymbol) -> (f32, f32, &'static str) {
    match symbol {
        // sparkles.rectangle.stack.fill — sb 23.0x24.0 @24, tab 23.7x23.7 @24.8
        CupertinoSymbol::SparklesStack => (
            23.2,
            23.6,
            r##"<rect x="5.0" y="0.0" width="13.2" height="1.9" rx="0.95" fill="currentColor"/>
<rect x="2.6" y="3.0" width="18.0" height="1.9" rx="0.95" fill="currentColor"/>
<path fill="currentColor" fill-rule="evenodd" d="M3.8 5.9 H19.4 A3.8 3.8 0 0 1 23.2 9.7 V19.8 A3.8 3.8 0 0 1 19.4 23.6 H3.8 A3.8 3.8 0 0 1 0.0 19.8 V9.7 A3.8 3.8 0 0 1 3.8 5.9 Z M11.6 8.3 Q12.6 12.8 17.0 13.9 Q12.6 15.0 11.6 19.5 Q10.6 15.0 6.2 13.9 Q10.6 12.8 11.6 8.3 Z M7.0 15.6 Q7.4 17.4 9.2 17.9 Q7.4 18.4 7.0 20.2 Q6.6 18.4 4.8 17.9 Q6.6 17.4 7.0 15.6 Z"/>"##,
        ),
        // gearshape.fill — sb 22.5x22.5 @24, tab 24.0x23.0 @24.8 (flat-tipped 8 teeth)
        CupertinoSymbol::Gear => (
            23.1,
            22.6,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M19.71 9.13 L22.83 8.89 L22.83 13.71 L19.71 13.47 L18.88 15.41 L21.27 17.40 L17.79 20.81 L15.75 18.48 L13.76 19.28 L14.01 22.34 L9.09 22.34 L9.34 19.28 L7.35 18.48 L5.31 20.81 L1.83 17.40 L4.22 15.41 L3.39 13.47 L0.27 13.71 L0.27 8.89 L3.39 9.13 L4.22 7.19 L1.83 5.20 L5.31 1.79 L7.35 4.12 L9.34 3.32 L9.09 0.26 L14.01 0.26 L13.76 3.32 L15.75 4.12 L17.79 1.79 L21.27 5.20 L18.88 7.19 Z M11.55 7.55 A3.75 3.75 0 1 0 11.55 15.05 A3.75 3.75 0 1 0 11.55 7.55 Z"/>"##,
        ),
        // slider.horizontal.below.square.filled.and.square — sb 26.5x21.5 @24, tab 28.3x21.3 @24.8
        CupertinoSymbol::SliderGrid => (
            27.0,
            21.1,
            r##"<rect x="0.0" y="0.0" width="12.4" height="12.6" rx="2.5" fill="currentColor"/>
<rect x="15.2" y="1.0" width="10.8" height="10.6" rx="1.7" fill="none" stroke="currentColor" stroke-width="2.0"/>
<path fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" d="M0.95 19.2 H3.5 M9.3 19.2 H26.05"/>
<rect x="3.5" y="17.6" width="5.8" height="3.1" rx="1.55" fill="none" stroke="currentColor" stroke-width="1.6"/>"##,
        ),
        // magnifyingglass.circle.fill — sb 22.0x22.0 @24, tab 23.0x22.3 @24.8
        CupertinoSymbol::SearchCircleFill => (
            22.3,
            22.1,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M11.15 0.0 A11.15 11.05 0 1 0 11.15 22.1 A11.15 11.05 0 1 0 11.15 0.0 Z M14.3 12.8 L17.0 15.5 A1.08 1.08 0 0 1 15.5 17.0 L12.8 14.3 A5.3 5.3 0 1 1 14.3 12.8 Z M9.8 6.2 A3.6 3.6 0 1 0 9.8 13.4 A3.6 3.6 0 1 0 9.8 6.2 Z"/>"##,
        ),
        // sparkle.magnifyingglass — 16.5x17.0 @20
        CupertinoSymbol::SparkleMagnifyingGlass => (
            19.8,
            20.4,
            r##"<circle cx="8.6" cy="8.6" r="6.9" fill="none" stroke="currentColor" stroke-width="2.8"/>
<path fill="none" stroke="currentColor" stroke-width="3.0" stroke-linecap="round" d="M13.5 13.7 L18.3 18.9"/>
<path fill="currentColor" d="M8.6 4.2 Q9.5 7.6 13.0 8.6 Q9.5 9.6 8.6 13.0 Q7.7 9.6 4.2 8.6 Q7.7 7.6 8.6 4.2 Z"/>"##,
        ),
        // magnifyingglass — toolbar.search 16.5x16.5 @16.5
        CupertinoSymbol::MagnifyingGlass => (
            24.0,
            24.0,
            r##"<circle cx="10.0" cy="10.0" r="8.5" fill="none" stroke="currentColor" stroke-width="3.0"/>
<path fill="none" stroke="currentColor" stroke-width="3.2" stroke-linecap="round" d="M16.1 16.1 L22.4 22.4"/>"##,
        ),
        // xmark.circle.fill — toolbar.xmark 17.5x17.5 @17.5
        CupertinoSymbol::XmarkCircleFill => (
            24.0,
            24.0,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M12.0 0.2 A11.8 11.8 0 1 0 12.0 23.8 A11.8 11.8 0 1 0 12.0 0.2 Z M7.9 6.3 L12.0 10.4 L16.1 6.3 L17.7 7.9 L13.6 12.0 L17.7 16.1 L16.1 17.7 L12.0 13.6 L7.9 17.7 L6.3 16.1 L10.4 12.0 L6.3 7.9 Z"/>"##,
        ),
        // sidebar.squares.left — sb 25.5x19.5 @24
        CupertinoSymbol::SidebarSquares => (
            25.5,
            19.5,
            r##"<rect x="1.0" y="1.0" width="23.5" height="17.5" rx="3.4" fill="none" stroke="currentColor" stroke-width="1.9"/>
<path fill="none" stroke="currentColor" stroke-width="1.8" d="M9.1 1.4 V18.1"/>
<rect x="3.5" y="4.3" width="3.5" height="2.8" rx="0.7" fill="currentColor"/>
<rect x="3.5" y="8.4" width="3.5" height="2.8" rx="0.7" fill="currentColor"/>
<rect x="3.5" y="12.5" width="3.5" height="2.8" rx="0.7" fill="currentColor"/>"##,
        ),
        // square.grid.2x2.fill — tab 21.0x21.0 @24.8
        CupertinoSymbol::SquareGrid => (
            20.3,
            20.3,
            r##"<rect x="0.0" y="0.0" width="9.1" height="9.1" rx="2.4" fill="currentColor"/>
<rect x="11.2" y="0.0" width="9.1" height="9.1" rx="2.4" fill="currentColor"/>
<rect x="0.0" y="11.2" width="9.1" height="9.1" rx="2.4" fill="currentColor"/>
<rect x="11.2" y="11.2" width="9.1" height="9.1" rx="2.4" fill="currentColor"/>"##,
        ),
        // gauge.with.dots.needle.67percent — sb 22.0x22.0 @24
        CupertinoSymbol::GaugeDotsNeedle => (
            22.0,
            22.0,
            r##"<circle cx="11.0" cy="11.0" r="10.0" fill="none" stroke="currentColor" stroke-width="1.9"/>
<circle cx="5.9" cy="15.1" r="1.0" fill="currentColor"/>
<circle cx="4.5" cy="11.0" r="1.0" fill="currentColor"/>
<circle cx="6.2" cy="6.6" r="1.0" fill="currentColor"/>
<circle cx="11.0" cy="4.6" r="1.0" fill="currentColor"/>
<circle cx="15.8" cy="6.6" r="1.0" fill="currentColor"/>
<circle cx="17.5" cy="11.0" r="1.0" fill="currentColor"/>
<circle cx="16.1" cy="15.1" r="1.0" fill="currentColor"/>
<path fill="currentColor" d="M9.6 10.6 L14.6 5.9 A0.75 0.75 0 0 1 15.6 7.0 L12.0 12.6 A2.1 2.1 0 1 1 9.6 10.6 Z"/>"##,
        ),
        // gauge.with.needle.fill — 17.5x17.5 @20
        CupertinoSymbol::GaugeNeedleFill => (
            21.2,
            21.2,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M10.6 0.3 A10.3 10.3 0 1 0 10.6 20.9 A10.3 10.3 0 1 0 10.6 0.3 Z M12.0 9.6 A2.3 2.3 0 1 1 9.0 12.7 L6.2 6.8 A0.75 0.75 0 0 1 7.4 6.0 Z"/>"##,
        ),
        // rectangle.portrait.on.rectangle.portrait.angled.fill — sb 23.0x27.5 @24
        CupertinoSymbol::StackedSheets => (
            23.0,
            27.5,
            r##"<path fill="currentColor" d="M8.6 0.2 Q10.6 -0.3 11.2 1.7 L12.0 4.3 H7.7 A3.1 3.1 0 0 0 4.6 7.4 V23.1 L4.1 23.2 Q2.2 23.7 1.6 21.7 L0.1 4.2 Q-0.3 2.2 1.7 1.7 Z"/>
<rect x="6.2" y="5.5" width="16.8" height="22.0" rx="3.1" fill="currentColor"/>"##,
        ),
        // waveform.badge.magnifyingglass — 35.5x31.5 @34
        CupertinoSymbol::WaveformSearch => (
            25.1,
            22.2,
            r##"<path fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" d="M1.2 9.4 V12.8 M4.8 5.2 V17.2 M8.4 1.0 V20.9 M12.0 5.5 V15.2 M15.6 3.5 V9.5 M19.2 7.2 V10.0"/>
<circle cx="17.8" cy="15.7" r="3.7" fill="none" stroke="currentColor" stroke-width="2.0"/>
<path fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" d="M20.6 18.4 L23.9 21.1"/>"##,
        ),
        // circle.hexagongrid.fill — 18.5x17.5 @20
        CupertinoSymbol::HexagonGrid => (
            22.2,
            21.0,
            r##"<circle cx="11.1" cy="10.5" r="3.4" fill="currentColor"/>
<circle cx="18.7" cy="10.5" r="3.4" fill="currentColor"/>
<circle cx="3.5" cy="10.5" r="3.4" fill="currentColor"/>
<circle cx="14.9" cy="3.6" r="3.4" fill="currentColor"/>
<circle cx="7.3" cy="3.6" r="3.4" fill="currentColor"/>
<circle cx="14.9" cy="17.4" r="3.4" fill="currentColor"/>
<circle cx="7.3" cy="17.4" r="3.4" fill="currentColor"/>"##,
        ),
        // square.3.layers.3d.top.filled — 17.5x18.5 @20
        CupertinoSymbol::Layers3D => (
            21.0,
            22.8,
            r##"<path fill="currentColor" d="M9.3 0.2 Q10.5 -0.4 11.7 0.2 L20.4 5.1 Q21.2 5.6 20.4 6.1 L11.7 11.5 Q10.5 12.1 9.3 11.5 L0.6 6.1 Q-0.2 5.6 0.6 5.1 Z"/>
<path fill="none" stroke="currentColor" stroke-width="3.0" stroke-linecap="round" stroke-linejoin="round" d="M1.6 11.2 L10.5 16.3 L19.4 11.2 M1.6 16.0 L10.5 21.1 L19.4 16.0"/>"##,
        ),
        // sun.max.trianglebadge.exclamationmark.fill — 19.0x17.5 @20
        CupertinoSymbol::SunBadge => (
            22.8,
            21.6,
            r##"<path fill="currentColor" d="M12.30 15.60 A4.95 4.95 0 1 1 15.69 8.95 L12.30 15.60 Z"/>
<path fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" d="M11.1 1.2 V3.6 M1.2 10.8 H3.6 M19.4 10.8 H21.6 M4.1 3.8 L5.7 5.4 M18.1 3.8 L16.5 5.4 M4.1 17.8 L5.7 16.2"/>
<path fill="currentColor" fill-rule="evenodd" d="M15.6 11.4 Q16.5 9.8 17.4 11.4 L22.0 19.9 Q22.8 21.4 21.1 21.4 H11.9 Q10.2 21.4 11.0 19.9 Z M15.75 13.7 H17.25 V17.2 H15.75 Z M15.6 18.8 A0.9 0.9 0 1 0 17.4 18.8 A0.9 0.9 0 1 0 15.6 18.8 Z"/>"##,
        ),
        // play.fill
        CupertinoSymbol::Play => (
            20.0,
            22.0,
            r##"<path fill="currentColor" d="M1.8 2.4 Q1.8 0.4 3.6 1.4 L18.2 9.9 Q20.0 11.0 18.2 12.1 L3.6 20.6 Q1.8 21.6 1.8 19.6 Z"/>"##,
        ),
        // pause.fill — 10.0x13.0 @17
        CupertinoSymbol::Pause => (
            14.2,
            18.4,
            r##"<rect x="0.0" y="0.0" width="5.8" height="18.4" rx="1.6" fill="currentColor"/>
<rect x="8.4" y="0.0" width="5.8" height="18.4" rx="1.6" fill="currentColor"/>"##,
        ),
        // speaker.wave.2.fill — 16.5x13.0 @17
        CupertinoSymbol::SpeakerWave => (
            23.3,
            18.4,
            r##"<path fill="currentColor" d="M1.4 5.0 H6.0 L11.4 0.3 Q12.6 -0.6 12.6 1.2 V17.2 Q12.6 19.0 11.4 18.1 L6.0 13.4 H1.4 A1.4 1.4 0 0 1 0.0 12.0 V6.4 A1.4 1.4 0 0 1 1.4 5.0 Z"/>
<path fill="none" stroke="currentColor" stroke-width="2.05" stroke-linecap="round" d="M16.4 5.2 A6.8 6.8 0 0 1 16.4 13.2 M20.7 2.4 A11.6 11.6 0 0 1 20.7 16.0"/>"##,
        ),
        // airplayaudio — 15.5x15.0 @20
        CupertinoSymbol::AirPlay => (
            18.6,
            18.0,
            r##"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" d="M7.11 12.00 A3.4 3.4 0 1 1 11.49 12.00 M5.51 13.92 A5.9 5.9 0 1 1 13.09 13.92 M3.90 15.83 A8.4 8.4 0 1 1 14.70 15.83"/>
<path fill="currentColor" d="M9.3 9.4 L14.1 17.2 Q14.6 18.0 13.6 18.0 H5.0 Q4.0 18.0 4.5 17.2 Z"/>"##,
        ),
        // bookmark — 11.5x18.0 @17
        CupertinoSymbol::Bookmark => (
            16.2,
            25.4,
            r##"<path fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" d="M4.2 1.2 H12.0 A3.0 3.0 0 0 1 15.0 4.2 V24.0 L8.1 18.2 L1.2 24.0 V4.2 A3.0 3.0 0 0 1 4.2 1.2 Z"/>"##,
        ),
        // sun.min — 16.5x16.5 @17 (center ring + 8 circular dots)
        CupertinoSymbol::SunMin => (
            23.3,
            23.3,
            r##"<circle cx="11.65" cy="11.65" r="4.8" fill="none" stroke="currentColor" stroke-width="1.95"/>
<circle cx="11.65" cy="1.6" r="1.45" fill="currentColor"/>
<circle cx="11.65" cy="21.7" r="1.45" fill="currentColor"/>
<circle cx="1.6" cy="11.65" r="1.45" fill="currentColor"/>
<circle cx="21.7" cy="11.65" r="1.45" fill="currentColor"/>
<circle cx="4.55" cy="4.55" r="1.45" fill="currentColor"/>
<circle cx="18.75" cy="4.55" r="1.45" fill="currentColor"/>
<circle cx="4.55" cy="18.75" r="1.45" fill="currentColor"/>
<circle cx="18.75" cy="18.75" r="1.45" fill="currentColor"/>"##,
        ),
        // sun.max.fill — s1 18.0x18.0 @18, s2 badge 18.5x18.5 @18.5
        CupertinoSymbol::SunMax => (
            24.0,
            24.0,
            r##"<circle cx="12.0" cy="12.0" r="5.5" fill="currentColor"/>
<path fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" d="M12.0 1.2 V3.9 M12.0 20.1 V22.8 M1.2 12.0 H3.9 M20.1 12.0 H22.8 M4.4 4.4 L6.3 6.3 M17.7 17.7 L19.6 19.6 M19.6 4.4 L17.7 6.3 M6.3 17.7 L4.4 19.6"/>"##,
        ),
        // pencil.tip — 11.5x16.0 @21
        CupertinoSymbol::PencilTip => (
            13.2,
            18.4,
            r##"<path fill="currentColor" d="M6.6 0.0 Q7.5 2.4 9.7 7.8 H3.5 Q5.7 2.4 6.6 0.0 Z"/>
<path fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" d="M3.5 8.2 H9.7 M3.5 8.4 L1.2 17.2 M9.7 8.4 L12.0 17.2"/>"##,
        ),
        // lasso — 18.0x17.5 @21
        CupertinoSymbol::Lasso => (
            20.6,
            20.0,
            r##"<ellipse cx="10.3" cy="8.2" rx="9.1" ry="7.0" fill="none" stroke="currentColor" stroke-width="2.25"/>
<path fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" d="M12.5 15.0 C12.0 17.2 13.7 18.0 15.0 16.6 C16.3 15.1 15.2 12.4 13.1 12.8 C10.8 13.2 11.6 16.8 14.3 19.0"/>"##,
        ),
        // paintbrush.pointed.fill — 19.5x18.0 @21 (rotated +10deg clockwise to match Apple)
        CupertinoSymbol::Paintbrush => (
            22.3,
            20.6,
            r##"<path fill="currentColor" d="M19.0 0.2 C21.2 -0.3 22.6 1.3 21.8 3.3 L15.4 10.2 C14.3 11.0 13.1 10.8 12.1 9.6 L10.1 7.2 C9.6 6.6 9.9 5.8 10.8 5.1 Z"/>
<path fill="currentColor" d="M8.6 8.3 C9.5 7.7 11.0 8.6 12.3 10.2 C13.0 11.1 13.2 12.2 12.4 12.9 L10.3 14.7 C9.6 15.2 8.7 14.6 7.5 13.1 C6.5 11.8 6.2 10.5 6.9 9.7 Z"/>
<path fill="currentColor" d="M5.6 12.5 C8.0 12.7 9.7 14.4 9.7 16.7 C9.7 19.0 7.6 20.6 5.0 20.6 C2.7 20.6 1.0 19.0 0.0 16.5 C1.5 15.8 2.4 14.6 3.3 13.3 C4.1 12.4 4.7 12.4 5.6 12.5 Z"/>"##,
        ),
        // paintbrush.fill — 12.0x13.5 @13 (rotated +22deg clockwise to match Apple diagonal brush)
        CupertinoSymbol::PaintbrushFill => (
            22.2,
            25.0,
            r##"<path fill="currentColor" d="M9.4 0.5 Q11.0 -0.4 13.2 0.8 L18.2 4.4 Q19.6 5.6 18.4 7.4 L16.8 9.6 L18.8 8.8 Q20.4 8.3 21.6 9.6 Q22.6 11.0 21.3 13.0 L17.6 16.6 L8.0 8.6 Z"/>
<path fill="currentColor" d="M7.0 9.6 L16.8 17.6 L14.4 20.0 Q13.2 21.0 11.6 19.8 L4.4 13.8 Q3.2 12.8 4.4 11.2 Z"/>
<path fill="currentColor" fill-rule="evenodd" d="M4.4 14.8 L11.4 20.4 L7.6 24.4 Q5.6 25.8 3.0 24.2 L1.4 22.6 Q-0.5 20.6 1.2 18.2 Z M5.1 19.7 A1.35 1.35 0 1 0 5.1 22.4 A1.35 1.35 0 1 0 5.1 19.7 Z"/>"##,
        ),
        // square.and.arrow.up — 15.5x19.5 @21
        CupertinoSymbol::ShareUp => (
            17.7,
            22.3,
            r##"<path fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" d="M5.4 8.2 H3.8 A2.5 2.5 0 0 0 1.3 10.7 V18.7 A2.5 2.5 0 0 0 3.8 21.2 H13.9 A2.5 2.5 0 0 0 16.4 18.7 V10.7 A2.5 2.5 0 0 0 13.9 8.2 H12.3 M8.85 14.4 V1.4 M4.6 5.6 L8.85 1.4 L13.1 5.6"/>"##,
        ),
        // ellipsis — 16.0x3.5 @21
        CupertinoSymbol::Ellipsis => (
            19.2,
            4.2,
            r##"<circle cx="2.15" cy="2.1" r="2.15" fill="currentColor"/>
<circle cx="9.6" cy="2.1" r="2.15" fill="currentColor"/>
<circle cx="17.05" cy="2.1" r="2.15" fill="currentColor"/>"##,
        ),
        // airplane — badge 19.0x17.0 @18.5
        CupertinoSymbol::Airplane => (
            24.6,
            22.0,
            r##"<path fill="currentColor" d="M24.6 11.0 C24.6 12.35 23.2 12.95 21.3 12.95 H15.3 L9.0 22.0 H6.0 L9.6 12.95 H4.7 L2.5 16.4 H0.0 L1.5 11.0 L0.0 5.6 H2.5 L4.7 9.05 H9.6 L6.0 0.0 H9.0 L15.3 9.05 H21.3 C23.2 9.05 24.6 9.65 24.6 11.0 Z"/>"##,
        ),
        // wifi — badge 19.0x13.5 @18.5
        CupertinoSymbol::Wifi => (
            24.6,
            17.5,
            r##"<path fill="none" stroke="currentColor" stroke-width="3.5" stroke-linecap="round" d="M1.65 5.6 A15.2 15.2 0 0 1 22.95 5.6 M6.5 10.4 A8.4 8.4 0 0 1 18.1 10.4"/>
<circle cx="12.3" cy="14.9" r="2.95" fill="currentColor"/>"##,
        ),
        // network — badge 17.0x17.0 @18.5
        CupertinoSymbol::Network => (
            22.0,
            22.0,
            r##"<g transform="rotate(6 11 11)">
<circle cx="11.0" cy="11.0" r="9.85" fill="none" stroke="currentColor" stroke-width="2.35"/>
<ellipse cx="11.0" cy="11.0" rx="4.4" ry="9.85" fill="none" stroke="currentColor" stroke-width="2.1"/>
<path fill="none" stroke="currentColor" stroke-width="2.1" d="M11.0 1.15 V20.85 M1.5 8.4 Q11.0 9.4 20.5 8.4 M1.5 14.0 Q11.0 16.6 20.5 14.0"/>
</g>"##,
        ),
        // arrow.clockwise — s3 15.0x18.0 @18, s2 badge 11.5x14.0 @14
        CupertinoSymbol::Clockwise => (
            20.0,
            24.0,
            r##"<path fill="none" stroke="currentColor" stroke-width="2.48" stroke-linecap="round" stroke-linejoin="round" d="M13.4 5.6 A8.55 8.55 0 1 0 18.35 14.55 M9.1 1.2 L14.4 5.6 L9.1 10.1"/>"##,
        ),
        // hand.tap.fill — 17.0x19.5 @20
        CupertinoSymbol::HandTap => (
            20.4,
            23.4,
            r##"<g transform="rotate(-2 10.2 11.7)">
<path fill="none" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" d="M1.3 8.0 A5.0 5.0 0 1 1 10.8 4.4"/>
<path fill="currentColor" d="M4.3 5.8 A1.8 1.8 0 0 1 7.5 4.4 L10.7 10.8 L12.2 10.2 A1.6 1.6 0 0 1 14.4 10.9 L15.4 10.5 A1.6 1.6 0 0 1 17.6 11.2 L18.6 11.0 A1.55 1.55 0 0 1 20.0 12.6 V16.2 C20.0 20.1 17.4 23.2 13.3 23.2 H9.8 C7.3 23.2 5.7 21.8 4.3 19.2 L1.6 15.0 A1.6 1.6 0 0 1 4.2 13.2 L6.4 15.2 L4.3 5.8 Z"/>
</g>"##,
        ),
        // textformat.size — 20.5x12.5 @20 (filled small A + big A)
        CupertinoSymbol::TextSize => (
            24.6,
            15.0,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M3.6 4.4 H6.4 L10.2 15.0 H7.7 L6.9 12.5 H3.0 L2.2 15.0 H0.0 Z M5.0 7.1 L3.6 10.6 H6.3 Z"/>
<path fill="currentColor" fill-rule="evenodd" d="M15.7 0.0 H18.9 L24.6 15.0 H21.7 L20.4 11.3 H14.1 L12.8 15.0 H10.0 Z M17.3 3.2 L14.9 9.1 H19.6 Z"/>"##,
        ),
        // filemenu.and.selection — 20.0x16.0 @20
        CupertinoSymbol::MenuSelection => (
            24.0,
            19.2,
            r##"<rect x="1.2" y="1.2" width="21.6" height="16.8" rx="3.1" fill="none" stroke="currentColor" stroke-width="2.4"/>
<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" d="M4.6 5.2 H14.8 M4.6 14.0 H16.6"/>
<path fill="currentColor" fill-rule="evenodd" d="M4.2 7.6 H19.8 A2.0 2.0 0 0 1 19.8 11.6 H4.2 A2.0 2.0 0 0 1 4.2 7.6 Z M4.9 9.0 H12.4 A0.65 0.65 0 0 1 12.4 10.3 H4.9 A0.65 0.65 0 0 1 4.9 9.0 Z"/>"##,
        ),
        // checkmark.circle.fill — 17.5x17.5 @20
        CupertinoSymbol::CheckCircle => (
            21.2,
            21.2,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M10.6 0.3 A10.3 10.3 0 1 0 10.6 20.9 A10.3 10.3 0 1 0 10.6 0.3 Z M5.6 11.2 L7.1 9.7 L9.3 11.9 L14.5 6.7 L16.0 8.2 L9.3 14.9 Z"/>"##,
        ),
        // chevron.backward — 8.5x14.5 @15
        CupertinoSymbol::ChevronLeft => (
            13.6,
            23.2,
            r##"<path fill="none" stroke="currentColor" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round" d="M11.9 1.6 L1.7 11.6 L11.9 21.6"/>"##,
        ),
        // chevron.forward — 8.5x14.5 @15
        CupertinoSymbol::ChevronRight => (
            13.6,
            23.2,
            r##"<path fill="none" stroke="currentColor" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round" d="M1.7 1.6 L11.9 11.6 L1.7 21.6"/>"##,
        ),
        // arrow.up.arrow.down.circle — 17.0x17.0 @17
        CupertinoSymbol::SortArrows => (
            24.0,
            24.0,
            r##"<circle cx="12.0" cy="12.0" r="10.8" fill="none" stroke="currentColor" stroke-width="2.2"/>
<path fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" d="M8.5 16.9 V7.1 M5.6 10.0 L8.5 7.1 L11.4 10.0 M15.5 7.1 V16.9 M12.6 14.0 L15.5 16.9 L18.4 14.0"/>"##,
        ),
        // clock
        CupertinoSymbol::Clock => (
            24.0,
            24.0,
            r##"<circle cx="12.0" cy="12.0" r="10.6" fill="none" stroke="currentColor" stroke-width="2.1"/>
<path fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" d="M12.0 5.6 V12.4 L16.6 15.0"/>"##,
        ),
        // trash
        CupertinoSymbol::Trash => (
            22.0,
            24.0,
            r##"<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" d="M2.0 5.2 H20.0 M7.4 5.2 V3.1 A1.5 1.5 0 0 1 8.9 1.6 H13.1 A1.5 1.5 0 0 1 14.6 3.1 V5.2 M4.5 5.2 L5.6 20.6 A2.1 2.1 0 0 0 7.7 22.5 H14.3 A2.1 2.1 0 0 0 16.4 20.6 L17.5 5.2 M9.2 9.6 V17.8 M12.8 9.6 V17.8"/>"##,
        ),
        // bold — 10.0x12.0 @15
        CupertinoSymbol::Bold => (
            16.0,
            19.2,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M0.4 0.3 H9.2 C12.8 0.3 15.0 2.2 15.0 5.2 C15.0 7.2 13.8 8.7 12.1 9.3 C14.3 9.9 15.7 11.6 15.7 14.0 C15.7 17.2 13.2 18.9 9.4 18.9 H0.4 Z M4.6 3.5 V7.8 H8.2 C9.8 7.8 10.8 7.0 10.8 5.65 C10.8 4.3 9.8 3.5 8.2 3.5 Z M4.6 11.0 V15.7 H8.6 C10.6 15.7 11.6 14.8 11.6 13.35 C11.6 11.9 10.6 11.0 8.6 11.0 Z"/>"##,
        ),
        // italic — 9.0x12.0 @15
        CupertinoSymbol::Italic => (
            14.4,
            19.2,
            r##"<path fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" d="M5.4 1.8 H12.8 M1.6 17.4 H9.0 M9.1 1.8 L5.3 17.4"/>"##,
        ),
        // sparkles — 10.5x12.5 @13 (big star bottom-right, medium top-left, tiny top-center)
        CupertinoSymbol::Sparkles => (
            20.5,
            24.2,
            r##"<path fill="currentColor" d="M11.9 6.8 H12.5 Q13.5 14.0 20.4 15.2 V15.8 Q13.5 17.0 12.5 24.2 H11.9 Q10.9 17.0 4.0 15.8 V15.2 Q10.9 14.0 11.9 6.8 Z"/>
<path fill="currentColor" d="M4.35 3.3 H4.85 Q5.5 7.1 9.2 7.85 V8.35 Q5.5 9.1 4.85 12.9 H4.35 Q3.7 9.1 0.0 8.35 V7.85 Q3.7 7.1 4.35 3.3 Z"/>
<path fill="currentColor" d="M9.35 0.0 H9.85 Q10.3 2.3 12.7 2.75 V3.25 Q10.3 3.7 9.85 6.0 H9.35 Q8.9 3.7 6.5 3.25 V2.75 Q8.9 2.3 9.35 0.0 Z"/>"##,
        ),
        // checkmark.seal.fill — 12.5x12.5 @13
        CupertinoSymbol::VerifiedSeal => (
            23.1,
            23.1,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M11.55 0.3 Q13.9 0.3 15.0 2.3 Q17.3 1.7 18.8 3.5 Q21.1 4.1 21.1 6.5 Q23.1 7.6 22.4 9.9 Q23.5 11.55 22.4 13.2 Q23.1 15.5 21.1 16.6 Q21.1 19.0 18.8 19.6 Q17.3 21.4 15.0 20.8 Q13.9 22.8 11.55 22.8 Q9.2 22.8 8.1 20.8 Q5.8 21.4 4.3 19.6 Q2.0 19.0 2.0 16.6 Q0.0 15.5 0.7 13.2 Q-0.4 11.55 0.7 9.9 Q0.0 7.6 2.0 6.5 Q2.0 4.1 4.3 3.5 Q5.8 1.7 8.1 2.3 Q9.2 0.3 11.55 0.3 Z M6.5 12.1 L8.0 10.6 L10.2 12.8 L15.4 7.6 L16.9 9.1 L10.2 15.8 Z"/>"##,
        ),
        // rectangle.on.rectangle.circle.fill — 20.0x20.0 @26
        CupertinoSymbol::GlassOverlap => (
            18.5,
            18.5,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M9.25 0.0 A9.25 9.25 0 1 0 9.25 18.5 A9.25 9.25 0 1 0 9.25 0.0 Z M5.5 5.1 H10.1 A1.0 1.0 0 0 1 11.1 6.1 V7.3 H7.7 A1.35 1.35 0 0 0 6.35 8.65 V11.0 H5.5 A1.0 1.0 0 0 1 4.5 10.0 V6.1 A1.0 1.0 0 0 1 5.5 5.1 Z M8.5 8.4 H13.1 A1.0 1.0 0 0 1 14.1 9.4 V12.5 A1.0 1.0 0 0 1 13.1 13.5 H8.5 A1.0 1.0 0 0 1 7.5 12.5 V9.4 A1.0 1.0 0 0 1 8.5 8.4 Z"/>"##,
        ),
        // capsule.lefthalf.filled — 25.5x19.0 @26
        CupertinoSymbol::CapsuleHalf => (
            23.5,
            17.5,
            r##"<path fill="currentColor" d="M11.75 1.1 H8.75 A7.65 7.65 0 0 0 8.75 16.4 H11.75 Z"/>
<rect x="1.1" y="1.1" width="21.3" height="15.3" rx="7.65" fill="none" stroke="currentColor" stroke-width="2.1"/>"##,
        ),
        // capsule.fill — 27.3x20.3 @27
        CupertinoSymbol::CapsuleFill => (
            24.3,
            18.0,
            r##"<rect x="0.2" y="0.2" width="23.9" height="17.6" rx="8.8" fill="currentColor"/>"##,
        ),
        // arrow.up.left — 8.5x8.5 @14
        CupertinoSymbol::ArrowUpLeft => (
            14.6,
            14.6,
            r##"<path fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" d="M13.2 13.2 L1.4 1.4 M10.6 1.4 H1.4 V10.6"/>"##,
        ),
        // character.cursor.ibeam — 18.0x18.0 @20
        CupertinoSymbol::CursorIBeam => (
            21.6,
            21.6,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M4.8 3.2 H7.6 L12.4 18.0 H9.8 L8.7 14.5 H3.4 L2.3 18.0 H0.0 Z M6.1 6.4 L4.1 12.2 H8.1 Z"/>
<path fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" d="M13.4 1.2 Q16.9 1.2 16.9 3.6 V18.0 Q16.9 20.4 13.4 20.4 M20.4 1.2 Q16.9 1.2 16.9 3.6 M20.4 20.4 Q16.9 20.4 16.9 18.0"/>"##,
        ),
        // doc.text.fill — 14.5x18.5 @20 (dog-eared page + 2 crisp lines)
        CupertinoSymbol::DocText => (
            17.4,
            22.2,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M2.6 0.0 H8.6 V6.8 A1.8 1.8 0 0 0 10.4 8.6 H17.4 V19.6 A2.6 2.6 0 0 1 14.8 22.2 H2.6 A2.6 2.6 0 0 1 0.0 19.6 V2.6 A2.6 2.6 0 0 1 2.6 0.0 Z M4.2 13.2 H13.2 V14.5 H4.2 Z M4.2 16.8 H13.2 V18.1 H4.2 Z"/>
<path fill="currentColor" d="M10.1 0.2 L17.2 7.2 H10.9 A0.8 0.8 0 0 1 10.1 6.4 Z"/>"##,
        ),
        // tablecells — 20.0x16.0 @20 (2 cols x 3 rows)
        CupertinoSymbol::TableCells => (
            24.0,
            19.2,
            r##"<rect x="1.25" y="1.25" width="21.5" height="16.7" rx="3.0" fill="none" stroke="currentColor" stroke-width="2.5"/>
<path fill="none" stroke="currentColor" stroke-width="2.3" d="M1.6 6.8 H22.4 M1.6 12.4 H22.4 M12.0 1.6 V17.6"/>"##,
        ),
        // tablecells.fill — 25.3x19.7 @25 (2 cols x 3 rows)
        CupertinoSymbol::TableCellsFill => (
            24.3,
            18.9,
            r##"<rect x="0.2" y="0.2" width="11.2" height="5.3" rx="1.6" fill="currentColor"/>
<rect x="12.9" y="0.2" width="11.2" height="5.3" rx="1.6" fill="currentColor"/>
<rect x="0.2" y="6.8" width="11.2" height="5.3" rx="1.1" fill="currentColor"/>
<rect x="12.9" y="6.8" width="11.2" height="5.3" rx="1.1" fill="currentColor"/>
<rect x="0.2" y="13.4" width="11.2" height="5.3" rx="1.6" fill="currentColor"/>
<rect x="12.9" y="13.4" width="11.2" height="5.3" rx="1.6" fill="currentColor"/>"##,
        ),
        // list.bullet.indent — 22.0x13.0 @20 (3 staircase indented rows)
        CupertinoSymbol::ListIndent => (
            26.4,
            15.6,
            r##"<circle cx="2.0" cy="2.0" r="1.95" fill="currentColor"/>
<path fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" d="M6.4 2.0 H25.1"/>
<circle cx="4.8" cy="7.8" r="1.95" fill="currentColor"/>
<path fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" d="M9.2 7.8 H25.1"/>
<circle cx="7.6" cy="13.6" r="1.95" fill="currentColor"/>
<path fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" d="M12.0 13.6 H25.1"/>"##,
        ),
        // folder.fill — 21.0x16.0 @20 (tab strip + clean cutout groove)
        CupertinoSymbol::Folder => (
            25.2,
            19.2,
            r##"<path fill="currentColor" d="M2.6 0.0 H7.7 Q8.9 0.0 9.8 1.0 L11.5 2.8 H22.6 A2.6 2.6 0 0 1 25.2 5.4 V5.6 H0.0 V2.6 A2.6 2.6 0 0 1 2.6 0.0 Z"/>
<rect x="0.0" y="6.8" width="25.2" height="12.4" rx="2.6" fill="currentColor"/>"##,
        ),
        // function — 28.0x16.0 @20 (wide slanted italic f(x))
        CupertinoSymbol::FunctionFx => (
            33.6,
            19.2,
            r##"<path fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" d="M11.4 1.6 C9.6 0.6 7.6 1.2 6.6 4.0 L3.6 15.8 C2.9 18.0 1.6 18.4 0.6 17.4 M2.8 6.8 H9.4"/>
<path fill="none" stroke="currentColor" stroke-width="2.05" stroke-linecap="round" d="M14.6 1.6 Q10.8 9.6 14.6 17.6 M30.0 1.6 Q33.6 9.6 30.0 17.6"/>
<path fill="none" stroke="currentColor" stroke-width="2.15" stroke-linecap="round" d="M18.4 4.8 L26.2 14.8 M26.2 4.8 L18.4 14.8"/>"##,
        ),
        // chart.bar.doc.horizontal.fill — 14.5x18.5 @20
        CupertinoSymbol::ChartDoc => (
            17.4,
            22.2,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M3.0 0.3 H14.4 A2.7 2.7 0 0 1 17.1 3.0 V19.2 A2.7 2.7 0 0 1 14.4 21.9 H3.0 A2.7 2.7 0 0 1 0.3 19.2 V3.0 A2.7 2.7 0 0 1 3.0 0.3 Z M3.6 3.9 H10.2 V6.1 H3.6 Z M3.6 8.0 H13.6 V10.2 H3.6 Z M3.6 12.1 H10.4 V14.3 H3.6 Z M3.6 16.2 H8.6 V18.4 H3.6 Z"/>"##,
        ),
        // tray — 20.0x15.0 @20
        CupertinoSymbol::Tray => (
            24.0,
            18.0,
            r##"<path fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round" d="M4.2 1.2 H19.8 L22.8 9.0 V14.4 A2.4 2.4 0 0 1 20.4 16.8 H3.6 A2.4 2.4 0 0 1 1.2 14.4 V9.0 Z M1.4 8.9 H8.0 L8.8 11.7 H15.2 L16.0 8.9 H22.6"/>"##,
        ),
        // waveform.path.ecg.rectangle — 46.0x35.5 @46
        CupertinoSymbol::WaveformEcg => (
            24.0,
            18.5,
            r##"<rect x="0.9" y="0.9" width="22.2" height="16.7" rx="3.1" fill="none" stroke="currentColor" stroke-width="1.6"/>
<path fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" d="M1.4 9.6 H4.4 L6.4 5.2 L8.8 13.7 L10.6 9.6 H13.0 L15.2 5.2 L17.6 13.7 L19.4 9.6 H22.6"/>"##,
        ),
        // macwindow.on.rectangle — 21.5x17.5 @20
        CupertinoSymbol::WindowOnRect => (
            25.8,
            21.0,
            r##"<path fill="none" stroke="currentColor" stroke-width="2.35" stroke-linecap="round" stroke-linejoin="round" d="M5.2 14.2 H3.5 A2.3 2.3 0 0 1 1.2 11.9 V3.5 A2.3 2.3 0 0 1 3.5 1.2 H16.5 A2.3 2.3 0 0 1 18.8 3.5 V5.2"/>
<rect x="6.5" y="6.4" width="18.1" height="13.4" rx="2.6" fill="none" stroke="currentColor" stroke-width="2.35"/>
<circle cx="10.1" cy="10.0" r="1.2" fill="currentColor"/>
<circle cx="13.4" cy="10.0" r="1.2" fill="currentColor"/>
<circle cx="16.7" cy="10.0" r="1.2" fill="currentColor"/>"##,
        ),
        // rectangle.bottomhalf.inset.filled — 20.0x16.0 @20
        CupertinoSymbol::BottomSheetInset => (
            24.0,
            19.2,
            r##"<rect x="1.2" y="1.2" width="21.6" height="16.8" rx="3.1" fill="none" stroke="currentColor" stroke-width="2.2"/>
<rect x="3.5" y="10.1" width="17.0" height="5.8" rx="1.6" fill="currentColor"/>"##,
        ),
        // exclamationmark.bubble.fill — 19.0x18.0 @20
        CupertinoSymbol::ExclamationBubble => (
            22.8,
            21.6,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M4.2 0.3 H18.6 A3.9 3.9 0 0 1 22.5 4.2 V13.1 A3.9 3.9 0 0 1 18.6 17.0 H10.6 L6.2 21.3 V17.0 H4.2 A3.9 3.9 0 0 1 0.3 13.1 V4.2 A3.9 3.9 0 0 1 4.2 0.3 Z M10.2 3.8 H12.6 L12.2 10.2 H10.6 Z M10.1 13.1 A1.3 1.3 0 1 0 12.7 13.1 A1.3 1.3 0 1 0 10.1 13.1 Z"/>"##,
        ),
        // trash.circle.fill — 44.0x44.0 @44 (full r=12.0 circle + wider lid/bin + 3 slim vertical slots)
        CupertinoSymbol::TrashCircle => (
            24.0,
            24.0,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M12.0 0.0 A12.0 12.0 0 1 0 12.0 24.0 A12.0 12.0 0 1 0 12.0 0.0 Z M9.6 4.8 H14.4 A1.0 1.0 0 0 1 15.4 5.8 V6.8 H18.2 A0.72 0.72 0 0 1 18.2 8.2 H5.8 A0.72 0.72 0 0 1 5.8 6.8 H8.6 V5.8 A1.0 1.0 0 0 1 9.6 4.8 Z M10.0 6.1 V6.8 H14.0 V6.1 Z M7.0 9.4 H17.0 L16.2 18.5 A1.55 1.55 0 0 1 14.65 19.9 H9.35 A1.55 1.55 0 0 1 7.8 18.5 Z M8.9 10.8 L9.3 18.1 H10.35 L10.0 10.8 Z M11.48 10.8 V18.1 H12.52 V10.8 Z M14.0 10.8 L13.65 18.1 H14.7 L15.1 10.8 Z"/>"##,
        ),
        // exclamationmark.triangle.fill — 12.0x11.0 @14
        CupertinoSymbol::WarningTriangle => (
            20.6,
            18.9,
            r##"<path fill="currentColor" fill-rule="evenodd" d="M8.7 1.3 Q10.3 -0.9 11.9 1.3 L20.1 16.3 Q21.5 18.9 18.5 18.9 H2.1 Q-0.9 18.9 0.5 16.3 Z M9.1 6.6 H11.5 L11.1 12.6 H9.5 Z M9.0 15.3 A1.3 1.3 0 1 0 11.6 15.3 A1.3 1.3 0 1 0 9.0 15.3 Z"/>"##,
        ),
        // globe — 20.0x20.0 @20
        CupertinoSymbol::Globe => (
            22.0,
            22.0,
            r##"<circle cx="11.0" cy="11.0" r="9.8" fill="none" stroke="currentColor" stroke-width="1.9"/>
<ellipse cx="11.0" cy="11.0" rx="4.3" ry="9.8" fill="none" stroke="currentColor" stroke-width="1.7"/>
<path fill="none" stroke="currentColor" stroke-width="1.7" d="M1.4 8.2 H20.6 M1.4 13.8 H20.6"/>"##,
        ),
    }
}

/// Builds and caches an opaque SVG document tinted with `rgb24` (sRGB `#rrggbb`).
pub(crate) fn cached_symbol_svg(symbol: CupertinoSymbol, rgb24: u32) -> Arc<[u8]> {
    type SymbolSvgCache = HashMap<(CupertinoSymbol, u32), Arc<[u8]>>;
    static CACHE: OnceLock<Mutex<SymbolSvgCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = match cache.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard
        .entry((symbol, rgb24))
        .or_insert_with(|| {
            let hex = format!("#{:06x}", rgb24 & 0x00FF_FFFF);
            let (vb_w, vb_h, raw_body) = symbol_svg_spec(symbol);
            let body = raw_body.replace("currentColor", &hex);
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{vb_w}" height="{vb_h}" viewBox="0 0 {vb_w} {vb_h}">{body}</svg>"#
            );
            Arc::from(svg.into_bytes())
        })
        .clone()
}

/// Renders an anti-aliased SF-Symbols-inspired SVG vector icon at optical baseline `size`.
#[tessera]
pub(crate) fn cupertino_symbol(
    symbol: CupertinoSymbol,
    size: Dp,
    color: Option<Color>,
    modifier: Option<Modifier>,
) {
    let resolved_color = match color {
        Some(explicit) => explicit,
        None => match use_context::<ContentColor>() {
            Some(inherited) => inherited.get().0,
            None => {
                let theme = match use_context::<CupertinoTheme>() {
                    Some(theme) => theme.get(),
                    None => CupertinoTheme::default(),
                };
                let idiom = match use_context::<CupertinoIdiom>() {
                    Some(idiom) => idiom.get(),
                    None => CupertinoIdiom::default(),
                };
                theme.primary_label_color(idiom)
            }
        },
    };
    let [r, g, b, _] = color_to_srgba8(resolved_color);
    let rgb24 = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
    let alpha = resolved_color.a.clamp(0.0, 1.0);
    let (vb_w, vb_h, _) = symbol_svg_spec(symbol);
    let width = Dp(size.0 * f64::from(vb_w) / 24.0);
    let height = Dp(size.0 * f64::from(vb_h) / 24.0);
    let painter: Painter = remember_with_key((symbol, rgb24), || {
        Painter::from(cached_symbol_svg(symbol, rgb24))
    })
    .get();
    let mut icon_mod = modifier
        .unwrap_or_default()
        .size(width, height)
        .clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        });
    if alpha < 0.999 {
        icon_mod = icon_mod.alpha(alpha);
    }
    image().painter(painter).modifier(icon_mod);
}

/// Renders a `26×26 dp` rounded-square settings badge holding a white symbol.
#[tessera]
pub(crate) fn colored_badge(symbol: CupertinoSymbol, badge_color: Color, icon_size: Option<Dp>) {
    let resolved_size = icon_size.unwrap_or(Dp(18.5));
    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .size(Dp(26.0), Dp(26.0))
                .background_with_shape(badge_color, Shape::continuous_rounded_rectangle(Dp(6.0)))
                .clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }),
        )
        .children(move || {
            cupertino_symbol(symbol, resolved_size).color(Color::WHITE);
        });
}

/// Renders a settings row label pairing a colored icon badge with its title.
#[tessera]
pub(crate) fn settings_badge_label(
    #[prop(into)] title: String,
    symbol: CupertinoSymbol,
    badge_color: Color,
    icon_size: Option<Dp>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let style = if idiom.is_touch() {
        TextStyle::body()
    } else {
        TextStyle::default()
    };
    let color = theme.primary_label_color(idiom);
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            let badge = colored_badge(symbol, badge_color);
            if let Some(size) = icon_size {
                badge.icon_size(size);
            }
            spacer().modifier(Modifier::new().width(Dp(12.0)));
            text(title.clone())
                .style(style)
                .color(color)
                .single_line(true);
        });
}

/// Renders an icon-and-title header matching SwiftUI `GroupBox` labels, wrapping cleanly on narrow widths.
#[tessera]
pub(crate) fn group_header(#[prop(into)] title: String, symbol: CupertinoSymbol) {
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            cupertino_symbol(symbol, Dp(20.0));
            spacer().modifier(Modifier::new().width(Dp(8.0)));
            text(title.clone()).modifier(Modifier::new().weight(1.0));
        });
}

/// Renders a tinted capsule chip with an optional leading symbol.
#[tessera]
pub(crate) fn status_pill(
    #[prop(into)] label: String,
    tint: Color,
    symbol: Option<CupertinoSymbol>,
) {
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .background_with_shape(tint.with_alpha(0.14), Shape::CAPSULE)
                .padding_symmetric(Dp(10.0), Dp(4.0)),
        )
        .children(move || {
            if let Some(sym) = symbol {
                cupertino_symbol(sym, Dp(13.0)).color(tint);
                spacer().modifier(Modifier::new().width(Dp(5.0)));
            }
            text(label.clone())
                .style(TextStyle::caption1().with_weight(600))
                .color(tint)
                .single_line(true);
        });
}

fn lerp4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

fn sample_mesh_1d(a: [f32; 4], b: [f32; 4], c: [f32; 4], t: f32) -> [f32; 4] {
    if t <= 0.5 {
        lerp4(a, b, smoothstep(0.0, 0.5, t))
    } else {
        lerp4(b, c, smoothstep(0.5, 1.0, t))
    }
}

fn capped_pixel_size(width_dp: f32, height_dp: f32, max_dim: f32) -> (u32, u32, f32) {
    let scale = Dp(1.0).to_pixels_f32().max(1.0);
    let raw_w = (width_dp * scale).max(16.0);
    let raw_h = (height_dp * scale).max(16.0);
    let fit = (max_dim / raw_w.max(raw_h)).min(1.0);
    let w = (raw_w * fit).round().max(16.0) as u32;
    let h = (raw_h * fit).round().max(16.0) as u32;
    (w, h, scale * fit)
}

fn apple_continuous_rect_sdf(px: f32, py: f32, hw: f32, hh: f32, radius: f32) -> f32 {
    const C0: f32 = 1.528_665;
    const C1: f32 = -0.528_664_95;
    let ax = px.abs();
    let ay = py.abs();
    let r = radius.clamp(0.0, hw.min(hh).max(0.0));
    if r <= 0.0 {
        return (ax - hw).max(ay - hh);
    }
    let len = r * C0;
    let weight = |h: f32| {
        if len == r {
            0.0
        } else {
            ((len - h) / (len - r)).clamp(0.0, 1.0)
        }
    };
    let wx = weight(hw);
    let wy = weight(hh);
    let extent = len + (r - len) * wx.max(wy);
    let qex = ax - hw + extent;
    let qey = ay - hh + extent;
    let ux = ((ax - hw + len) / len).max(0.0);
    let uy = ((ay - hh + len) / len).max(0.0);
    let norm = ux.hypot(uy);
    let hi = ux.max(uy);
    let lo = ux.min(uy);
    let t = if hi == 0.0 {
        0.0
    } else {
        (lo / hi).clamp(0.0, 1.0)
    };
    let poly = (((-0.926_054 * t + 3.156_01) * t - 3.641_22) * t + 1.268_03) * t + 0.268_531;
    let denom = 1.0 - t * t * norm.clamp(0.0, 1.0) * poly;
    let continuous = norm + 1.0 - 1.0 / denom;
    let circle = (ux * C0 + C1).max(0.0).hypot((uy * C0 + C1).max(0.0)) * 0.654_166 + 0.345_834;
    let fx = continuous + (circle - continuous) * wx;
    let fy = continuous + (circle - continuous) * wy;
    let s = if uy > ux { 1.0 } else { -1.0 };
    let w = (0.5 - s + s * t).clamp(0.0, 1.0);
    let f = fx + (fy - fx) * w - 1.0;
    qex.max(qey).min(0.0) + len * f
}

fn rounded_rect_coverage(px: u32, py: u32, width: u32, height: u32, radius_px: f32) -> f32 {
    if radius_px <= 0.0 {
        return 1.0;
    }
    let hw = width as f32 * 0.5;
    let hh = height as f32 * 0.5;
    let r = radius_px.min(hw).min(hh);
    let corner_extent = (r * 1.528_665).ceil() + 1.0;
    let fx = px as f32;
    let fy = py as f32;
    if (fx >= corner_extent && fx <= width as f32 - 1.0 - corner_extent)
        || (fy >= corner_extent && fy <= height as f32 - 1.0 - corner_extent)
    {
        return 1.0;
    }
    let center_d = apple_continuous_rect_sdf(fx + 0.5 - hw, fy + 0.5 - hh, hw, hh, r);
    if center_d <= -0.8 {
        return 1.0;
    }
    if center_d >= 0.8 {
        return 0.0;
    }
    const SAMPLES: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
    let mut sum = 0.0f32;
    for sy in SAMPLES {
        for sx in SAMPLES {
            let d = apple_continuous_rect_sdf(fx + sx - hw, fy + sy - hh, hw, hh, r);
            if d <= 0.0 {
                sum += 1.0;
            }
        }
    }
    sum * (1.0 / 16.0)
}

fn render_mesh_pixels(width: u32, height: u32, colors: [[Color; 3]; 3], radius_px: f32) -> Vec<u8> {
    let grid = colors.map(|row| row.map(color_to_srgb_f32));
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let wm = (width.saturating_sub(1)).max(1) as f32;
    let hm = (height.saturating_sub(1)).max(1) as f32;
    for py in 0..height {
        let v = py as f32 / hm;
        for px in 0..width {
            let cov = rounded_rect_coverage(px, py, width, height, radius_px);
            let u = px as f32 / wm;
            let r0 = sample_mesh_1d(grid[0][0], grid[0][1], grid[0][2], u);
            let r1 = sample_mesh_1d(grid[1][0], grid[1][1], grid[1][2], u);
            let r2 = sample_mesh_1d(grid[2][0], grid[2][1], grid[2][2], u);
            let c = sample_mesh_1d(r0, r1, r2, v);
            let idx = ((py * width + px) * 4) as usize;
            pixels[idx] = (c[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 1] = (c[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 2] = (c[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 3] = (c[3].clamp(0.0, 1.0) * cov * 255.0).round() as u8;
        }
    }
    pixels
}

fn render_linear_pixels(
    width: u32,
    height: u32,
    stops: &[Color],
    start: [f32; 2],
    end: [f32; 2],
    radius_px: f32,
) -> Vec<u8> {
    let srgb_stops: Vec<[f32; 4]> = stops.iter().copied().map(color_to_srgb_f32).collect();
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    let len_sq = (dx * dx + dy * dy).max(1e-6);
    let wm = (width.saturating_sub(1)).max(1) as f32;
    let hm = (height.saturating_sub(1)).max(1) as f32;
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for py in 0..height {
        let v = py as f32 / hm;
        for px in 0..width {
            let cov = rounded_rect_coverage(px, py, width, height, radius_px);
            let u = px as f32 / wm;
            let t = (((u - start[0]) * dx + (v - start[1]) * dy) / len_sq).clamp(0.0, 1.0);
            let c = match srgb_stops.as_slice() {
                [] => [0.0, 0.0, 0.0, 0.0],
                [single] => *single,
                many => {
                    let scaled = t * (many.len() - 1) as f32;
                    let idx = (scaled.floor() as usize).min(many.len() - 2);
                    let frac = scaled - idx as f32;
                    lerp4(many[idx], many[idx + 1], frac)
                }
            };
            let out = ((py * width + px) * 4) as usize;
            pixels[out] = (c[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[out + 1] = (c[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[out + 2] = (c[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[out + 3] = (c[3].clamp(0.0, 1.0) * cov * 255.0).round() as u8;
        }
    }
    pixels
}

/// Generates and caches a resolution-independent opaque `3×3` mesh gradient image for GPU clipping.
pub(crate) fn mesh_gradient_image(colors: [[Color; 3]; 3]) -> ImageData {
    static CACHE: OnceLock<Mutex<HashMap<[[u32; 3]; 3], ImageData>>> = OnceLock::new();
    let key_colors = colors.map(|row| {
        row.map(|color| {
            let [r, g, b, a] = color_to_srgba8(color);
            u32::from_be_bytes([r, g, b, a])
        })
    });
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = match cache.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(image) = guard.get(&key_colors) {
        return image.clone();
    }
    if guard.len() >= 64 {
        guard.clear();
    }
    let image = ImageData::from_rgba(render_mesh_pixels(128, 96, colors, 0.0), 128, 96);
    guard.insert(key_colors, image.clone());
    image
}

/// Generates and caches a resolution-independent opaque linear gradient image for GPU clipping.
pub(crate) fn linear_gradient_image(stops: &[Color], start: [f32; 2], end: [f32; 2]) -> ImageData {
    type LinearGradientCache = HashMap<(Vec<u32>, [i32; 4]), ImageData>;
    static CACHE: OnceLock<Mutex<LinearGradientCache>> = OnceLock::new();
    let stop_key: Vec<u32> = stops
        .iter()
        .map(|&color| {
            let [r, g, b, a] = color_to_srgba8(color);
            u32::from_be_bytes([r, g, b, a])
        })
        .collect();
    let coords_key = [
        (start[0] * 1000.0).round() as i32,
        (start[1] * 1000.0).round() as i32,
        (end[0] * 1000.0).round() as i32,
        (end[1] * 1000.0).round() as i32,
    ];
    let key = (stop_key, coords_key);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = match cache.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(image) = guard.get(&key) {
        return image.clone();
    }
    if guard.len() >= 64 {
        guard.clear();
    }
    let image = ImageData::from_rgba(
        render_linear_pixels(128, 96, stops, start, end, 0.0),
        128,
        96,
    );
    guard.insert(key, image.clone());
    image
}

/// Generates and caches a smooth `3×3` mesh gradient image with anti-aliased rounded corners.
#[allow(dead_code)]
pub(crate) fn rounded_mesh_gradient_image(
    width_dp: f32,
    height_dp: f32,
    radius_dp: f32,
    colors: [[Color; 3]; 3],
) -> ImageData {
    type RoundedMeshCache = HashMap<(u32, u32, u32, [[u32; 3]; 3]), ImageData>;
    static CACHE: OnceLock<Mutex<RoundedMeshCache>> = OnceLock::new();
    let (width, height, eff_scale) = capped_pixel_size(width_dp, height_dp, 1280.0);
    let radius_px = (radius_dp * eff_scale).max(0.0);
    let radius_key = (radius_px * 10.0).round() as u32;
    let key_colors = colors.map(|row| {
        row.map(|color| {
            let [r, g, b, a] = color_to_srgba8(color);
            u32::from_be_bytes([r, g, b, a])
        })
    });
    let key = (width, height, radius_key, key_colors);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = match cache.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(image) = guard.get(&key) {
        return image.clone();
    }
    if guard.len() >= 64 {
        guard.clear();
    }
    let image = ImageData::from_rgba(
        render_mesh_pixels(width, height, colors, radius_px),
        width,
        height,
    );
    guard.insert(key, image.clone());
    image
}

/// Generates and caches a multi-stop linear gradient image with anti-aliased rounded corners.
pub(crate) fn rounded_linear_gradient_image(
    width_dp: f32,
    height_dp: f32,
    radius_dp: f32,
    stops: &[Color],
    start: [f32; 2],
    end: [f32; 2],
) -> ImageData {
    type RoundedLinearCache = HashMap<(u32, u32, u32, Vec<u32>, [i32; 4]), ImageData>;
    static CACHE: OnceLock<Mutex<RoundedLinearCache>> = OnceLock::new();
    let (width, height, eff_scale) = capped_pixel_size(width_dp, height_dp, 1280.0);
    let radius_px = (radius_dp * eff_scale).max(0.0);
    let radius_key = (radius_px * 10.0).round() as u32;
    let stop_key: Vec<u32> = stops
        .iter()
        .map(|&color| {
            let [r, g, b, a] = color_to_srgba8(color);
            u32::from_be_bytes([r, g, b, a])
        })
        .collect();
    let coords_key = [
        (start[0] * 1000.0).round() as i32,
        (start[1] * 1000.0).round() as i32,
        (end[0] * 1000.0).round() as i32,
        (end[1] * 1000.0).round() as i32,
    ];
    let key = (width, height, radius_key, stop_key, coords_key);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = match cache.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(image) = guard.get(&key) {
        return image.clone();
    }
    if guard.len() >= 64 {
        guard.clear();
    }
    let image = ImageData::from_rgba(
        render_linear_pixels(width, height, stops, start, end, radius_px),
        width,
        height,
    );
    guard.insert(key, image.clone());
    image
}

/// Generates and caches a circular linear gradient avatar image with anti-aliased SDF edge alpha.
pub(crate) fn circular_linear_gradient_image(
    diameter_dp: f32,
    stops: &[Color],
    start: [f32; 2],
    end: [f32; 2],
) -> ImageData {
    rounded_linear_gradient_image(
        diameter_dp,
        diameter_dp,
        diameter_dp * 0.5,
        stops,
        start,
        end,
    )
}
