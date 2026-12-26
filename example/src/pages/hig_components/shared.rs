//! Shared SF-Symbol-inspired vector icons, gradient backdrops, badges, and chips for the HIG 27 showcase.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    experiment::hig::{
        text::text,
        theme::{ContentColor, HigIdiom, HigTheme, TextStyle},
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
pub(crate) enum HigSymbol {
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
}

impl HigSymbol {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 65] = [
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

/// Returns the opaque `24×24` SVG body using `currentColor` for `symbol`.
///
/// Every path avoids `<clipPath>`, `<mask>`, `<filter>`, `stroke-dasharray`, gradients, and text
/// so `usvg`/`lyon` tessellates every glyph cleanly into GPU MSAA4 vector geometry.
fn symbol_svg_body(symbol: HigSymbol) -> &'static str {
    match symbol {
        // sparkles.rectangle.stack.fill
        HigSymbol::SparklesStack => {
            r##"<rect x="6.4" y="2.2" width="11.2" height="1.7" rx="0.85" fill="currentColor"/>
<rect x="4.0" y="5.1" width="16.0" height="1.8" rx="0.9" fill="currentColor"/>
<path fill="currentColor" fill-rule="evenodd" d="M4.8 8.3 H19.2 A3.2 3.2 0 0 1 22.4 11.5 V18.3 A3.2 3.2 0 0 1 19.2 21.5 H4.8 A3.2 3.2 0 0 1 1.6 18.3 V11.5 A3.2 3.2 0 0 1 4.8 8.3 Z M10.2 10.7 Q10.9 14.0 14.2 14.9 Q10.9 15.8 10.2 19.1 Q9.5 15.8 6.2 14.9 Q9.5 14.0 10.2 10.7 Z M16.6 10.2 Q17.0 11.9 18.7 12.4 Q17.0 12.9 16.6 14.6 Q16.2 12.9 14.5 12.4 Q16.2 11.9 16.6 10.2 Z"/>"##
        }
        // gearshape.fill
        HigSymbol::Gear => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M19.46 10.55 L22.51 10.62 A10.6 10.6 0 0 1 22.51 13.38 L19.46 13.45 A7.6 7.6 0 0 1 18.30 16.25 L20.41 18.45 A10.6 10.6 0 0 1 18.45 20.41 L16.25 18.30 A7.6 7.6 0 0 1 13.45 19.46 L13.38 22.51 A10.6 10.6 0 0 1 10.62 22.51 L10.55 19.46 A7.6 7.6 0 0 1 7.75 18.30 L5.55 20.41 A10.6 10.6 0 0 1 3.59 18.45 L5.70 16.25 A7.6 7.6 0 0 1 4.54 13.45 L1.49 13.38 A10.6 10.6 0 0 1 1.49 10.62 L4.54 10.55 A7.6 7.6 0 0 1 5.70 7.75 L3.59 5.55 A10.6 10.6 0 0 1 5.55 3.59 L7.75 5.70 A7.6 7.6 0 0 1 10.55 4.54 L10.62 1.49 A10.6 10.6 0 0 1 13.38 1.49 L13.45 4.54 A7.6 7.6 0 0 1 16.25 5.70 L18.45 3.59 A10.6 10.6 0 0 1 20.41 5.55 L18.30 7.75 A7.6 7.6 0 0 1 19.46 10.55 Z M12.0 8.45 A3.55 3.55 0 1 0 12.0 15.55 A3.55 3.55 0 1 0 12.0 8.45 Z"/>"##
        }
        // slider.horizontal.below.square.filled.and.square
        HigSymbol::SliderGrid => {
            r##"<rect x="1.8" y="1.8" width="9.2" height="9.2" rx="2.1" fill="currentColor"/>
<rect x="13.9" y="2.7" width="7.4" height="7.4" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.8"/>
<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" d="M2.0 18.2 H5.4 M11.0 18.2 H22.0"/>
<circle cx="8.2" cy="18.2" r="2.5" fill="none" stroke="currentColor" stroke-width="2.0"/>"##
        }
        // magnifyingglass.circle.fill
        HigSymbol::SearchCircleFill => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M12.0 1.4 A10.6 10.6 0 1 0 12.0 22.6 A10.6 10.6 0 1 0 12.0 1.4 Z M14.91 13.57 L17.35 16.01 A0.95 0.95 0 0 1 16.01 17.35 L13.57 14.91 A5.05 5.05 0 1 1 14.91 13.57 Z M10.7 7.3 A3.4 3.4 0 1 0 10.7 14.1 A3.4 3.4 0 1 0 10.7 7.3 Z"/>"##
        }
        // sparkle.magnifyingglass
        HigSymbol::SparkleMagnifyingGlass => {
            r##"<circle cx="10.4" cy="10.4" r="7.2" fill="none" stroke="currentColor" stroke-width="2.0"/>
<path fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" d="M15.6 15.6 L21.0 21.0"/>
<path fill="currentColor" d="M10.4 6.2 Q11.0 9.6 14.4 10.4 Q11.0 11.2 10.4 14.6 Q9.8 11.2 6.4 10.4 Q9.8 9.6 10.4 6.2 Z"/>"##
        }
        // magnifyingglass
        HigSymbol::MagnifyingGlass => {
            r##"<circle cx="10.2" cy="10.2" r="6.7" fill="none" stroke="currentColor" stroke-width="2.2"/>
<path fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" d="M15.1 15.1 L20.8 20.8"/>"##
        }
        // xmark.circle.fill
        HigSymbol::XmarkCircleFill => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M12.0 1.6 A10.4 10.4 0 1 0 12.0 22.4 A10.4 10.4 0 1 0 12.0 1.6 Z M8.3 6.9 L12.0 10.6 L15.7 6.9 L17.1 8.3 L13.4 12.0 L17.1 15.7 L15.7 17.1 L12.0 13.4 L8.3 17.1 L6.9 15.7 L10.6 12.0 L6.9 8.3 Z"/>"##
        }
        // sidebar.squares.left
        HigSymbol::SidebarSquares => {
            r##"<rect x="1.8" y="3.8" width="20.4" height="16.4" rx="2.9" fill="none" stroke="currentColor" stroke-width="1.9"/>
<path fill="none" stroke="currentColor" stroke-width="1.8" d="M9.4 4.4 V19.6"/>
<rect x="4.1" y="6.2" width="3.1" height="2.8" rx="0.7" fill="currentColor"/>
<rect x="4.1" y="10.6" width="3.1" height="2.8" rx="0.7" fill="currentColor"/>
<rect x="4.1" y="15.0" width="3.1" height="2.8" rx="0.7" fill="currentColor"/>"##
        }
        // square.grid.2x2.fill
        HigSymbol::SquareGrid => {
            r##"<rect x="2.0" y="2.0" width="8.7" height="8.7" rx="2.3" fill="currentColor"/>
<rect x="13.3" y="2.0" width="8.7" height="8.7" rx="2.3" fill="currentColor"/>
<rect x="2.0" y="13.3" width="8.7" height="8.7" rx="2.3" fill="currentColor"/>
<rect x="13.3" y="13.3" width="8.7" height="8.7" rx="2.3" fill="currentColor"/>"##
        }
        // gauge.with.dots.needle.67percent
        HigSymbol::GaugeDotsNeedle => {
            r##"<circle cx="4.2" cy="17.8" r="1.45" fill="currentColor"/>
<circle cx="2.9" cy="13.1" r="1.45" fill="currentColor"/>
<circle cx="4.4" cy="8.4" r="1.45" fill="currentColor"/>
<circle cx="7.8" cy="4.9" r="1.45" fill="currentColor"/>
<circle cx="12.0" cy="3.6" r="1.45" fill="currentColor"/>
<circle cx="16.2" cy="4.9" r="1.45" fill="currentColor"/>
<circle cx="19.6" cy="8.4" r="1.45" fill="currentColor"/>
<circle cx="21.1" cy="13.1" r="1.45" fill="currentColor"/>
<circle cx="19.8" cy="17.8" r="1.45" fill="currentColor"/>
<path fill="currentColor" d="M10.2 13.7 L17.3 9.0 A0.9 0.9 0 0 1 18.4 10.3 L13.4 16.2 A2.5 2.5 0 1 1 10.2 13.7 Z"/>"##
        }
        // gauge.with.needle.fill
        HigSymbol::GaugeNeedleFill => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M12.0 1.4 A10.6 10.6 0 1 0 12.0 22.6 A10.6 10.6 0 1 0 12.0 1.4 Z M13.4 11.1 A2.4 2.4 0 1 1 10.4 14.3 L7.6 8.3 A0.75 0.75 0 0 1 8.8 7.5 Z"/>"##
        }
        // rectangle.portrait.on.rectangle.portrait.angled.fill
        HigSymbol::StackedSheets => {
            r##"<rect x="9.0" y="3.2" width="12.6" height="18.2" rx="2.6" fill="currentColor"/>
<path fill="currentColor" d="M7.2 4.35 V20.95 L6.9 21.04 Q5.45 21.45 5.02 19.95 L1.48 7.6 Q1.05 6.1 2.55 5.68 Z"/>"##
        }
        // waveform.badge.magnifyingglass
        HigSymbol::WaveformSearch => {
            r##"<path fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" d="M2.2 10.0 V14.0 M5.6 6.2 V17.8 M9.0 3.0 V20.2 M12.4 7.0 V13.8 M15.8 4.4 V10.0 M19.2 7.8 V10.6"/>
<circle cx="16.4" cy="16.1" r="3.9" fill="none" stroke="currentColor" stroke-width="1.9"/>
<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" d="M19.3 19.0 L22.1 21.8"/>"##
        }
        // circle.hexagongrid.fill
        HigSymbol::HexagonGrid => {
            r##"<circle cx="12.0" cy="12.0" r="2.75" fill="currentColor"/>
<circle cx="18.8" cy="12.0" r="2.75" fill="currentColor"/>
<circle cx="5.2" cy="12.0" r="2.75" fill="currentColor"/>
<circle cx="15.4" cy="6.1" r="2.75" fill="currentColor"/>
<circle cx="8.6" cy="6.1" r="2.75" fill="currentColor"/>
<circle cx="15.4" cy="17.9" r="2.75" fill="currentColor"/>
<circle cx="8.6" cy="17.9" r="2.75" fill="currentColor"/>"##
        }
        // square.3.layers.3d.top.filled
        HigSymbol::Layers3D => {
            r##"<path fill="currentColor" d="M11.2 2.4 Q12.0 2.0 12.8 2.4 L21.4 6.7 Q22.2 7.1 21.4 7.6 L12.8 11.9 Q12.0 12.3 11.2 11.9 L2.6 7.6 Q1.8 7.1 2.6 6.7 Z"/>
<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" d="M2.6 12.2 L12.0 16.9 L21.4 12.2 M2.6 16.6 L12.0 21.3 L21.4 16.6"/>"##
        }
        // sun.max.trianglebadge.exclamationmark.fill
        HigSymbol::SunBadge => {
            r##"<circle cx="10.4" cy="10.6" r="4.0" fill="currentColor"/>
<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" d="M10.4 2.0 V4.2 M4.3 4.5 L5.9 6.1 M1.8 10.6 H4.0 M4.3 16.7 L5.9 15.1 M10.4 17.0 V19.0 M16.5 4.5 L14.9 6.1"/>
<path fill="currentColor" fill-rule="evenodd" d="M17.4 10.5 Q18.2 9.2 19.0 10.5 L23.0 18.8 Q23.6 20.1 22.1 20.1 H14.3 Q12.8 20.1 13.4 18.8 Z M17.5 13.1 H18.9 V16.4 H17.5 Z M17.3 17.9 A0.9 0.9 0 1 0 19.1 17.9 A0.9 0.9 0 1 0 17.3 17.9 Z"/>"##
        }
        // play.fill
        HigSymbol::Play => {
            r##"<path fill="currentColor" d="M6.4 4.0 Q6.4 2.3 7.9 3.2 L20.2 10.4 Q21.7 11.3 20.2 12.2 L7.9 19.4 Q6.4 20.3 6.4 18.6 Z"/>"##
        }
        // pause.fill
        HigSymbol::Pause => {
            r##"<rect x="5.2" y="3.0" width="5.2" height="18.0" rx="1.6" fill="currentColor"/>
<rect x="13.6" y="3.0" width="5.2" height="18.0" rx="1.6" fill="currentColor"/>"##
        }
        // speaker.wave.2.fill
        HigSymbol::SpeakerWave => {
            r##"<path fill="currentColor" d="M2.2 8.7 H6.4 L11.6 4.1 Q12.8 3.1 12.8 4.7 V19.3 Q12.8 20.9 11.6 19.9 L6.4 15.3 H2.2 A1.2 1.2 0 0 1 1.0 14.1 V9.9 A1.2 1.2 0 0 1 2.2 8.7 Z"/>
<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" d="M16.2 8.5 A5.2 5.2 0 0 1 16.2 15.5 M19.2 5.6 A9.3 9.3 0 0 1 19.2 18.4"/>"##
        }
        // airplayaudio
        HigSymbol::AirPlay => {
            r##"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" d="M8.7 16.2 A4.3 4.3 0 1 1 15.3 16.2 M6.2 18.3 A7.6 7.6 0 1 1 17.8 18.3 M3.7 20.2 A10.9 10.9 0 1 1 20.3 20.2"/>
<path fill="currentColor" d="M12.0 13.7 L17.3 21.0 Q17.8 21.8 16.8 21.8 H7.2 Q6.2 21.8 6.7 21.0 Z"/>"##
        }
        // bookmark
        HigSymbol::Bookmark => {
            r##"<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" d="M7.6 2.2 H16.4 A2.2 2.2 0 0 1 18.6 4.4 V21.4 L12.0 16.2 L5.4 21.4 V4.4 A2.2 2.2 0 0 1 7.6 2.2 Z"/>"##
        }
        // sun.min
        HigSymbol::SunMin => {
            r##"<circle cx="12.0" cy="12.0" r="3.4" fill="none" stroke="currentColor" stroke-width="1.9"/>
<path fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" d="M12.0 3.8 V5.6 M12.0 18.4 V20.2 M3.8 12.0 H5.6 M18.4 12.0 H20.2 M6.2 6.2 L7.5 7.5 M16.5 16.5 L17.8 17.8 M17.8 6.2 L16.5 7.5 M7.5 16.5 L6.2 17.8"/>"##
        }
        // sun.max.fill
        HigSymbol::SunMax => {
            r##"<circle cx="12.0" cy="12.0" r="4.8" fill="currentColor"/>
<path fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" d="M12.0 1.8 V4.2 M12.0 19.8 V22.2 M1.8 12.0 H4.2 M19.8 12.0 H22.2 M4.8 4.8 L6.5 6.5 M17.5 17.5 L19.2 19.2 M19.2 4.8 L17.5 6.5 M6.5 17.5 L4.8 19.2"/>"##
        }
        // pencil.tip
        HigSymbol::PencilTip => {
            r##"<path fill="currentColor" d="M12.0 2.0 Q12.8 3.8 15.6 9.0 H8.4 Q11.2 3.8 12.0 2.0 Z"/>
<path fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" d="M7.6 10.7 H16.4 M8.1 10.7 L4.8 21.6 M15.9 10.7 L19.2 21.6"/>"##
        }
        // lasso
        HigSymbol::Lasso => {
            r##"<ellipse cx="12.0" cy="9.2" rx="9.4" ry="5.4" transform="rotate(-12 12 9.2)" fill="none" stroke="currentColor" stroke-width="2.0"/>
<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" d="M16.2 13.7 C15.2 16.0 16.0 18.8 18.0 19.0 C19.8 19.2 20.6 17.3 19.2 16.1 C17.7 14.9 15.2 16.5 14.2 19.2 C13.5 20.9 12.3 21.8 10.6 21.6"/>"##
        }
        // paintbrush.pointed.fill
        HigSymbol::Paintbrush => {
            r##"<path fill="currentColor" d="M19.8 2.2 C21.2 1.8 22.3 3.0 21.6 4.4 L14.1 13.8 C13.3 12.2 11.9 10.8 10.3 10.0 Z"/>
<path fill="currentColor" d="M9.0 11.6 C10.8 12.0 12.1 13.3 12.4 15.1 C12.8 17.6 11.0 20.2 8.2 20.8 C5.5 21.4 3.4 20.6 2.0 20.8 C3.6 18.7 4.2 16.2 5.2 14.1 C6.0 12.4 7.4 11.3 9.0 11.6 Z"/>"##
        }
        // paintbrush.fill
        HigSymbol::PaintbrushFill => {
            r##"<path fill="currentColor" d="M20.2 1.8 C21.8 1.4 22.8 2.8 21.8 4.4 L14.4 13.6 C13.5 11.8 12.1 10.4 10.4 9.6 Z"/>
<path fill="currentColor" d="M8.8 11.2 C11.1 11.5 12.6 13.0 12.8 15.2 C13.1 18.2 10.8 21.2 7.4 21.6 C4.7 21.9 2.9 20.6 1.8 19.6 C3.4 18.4 4.1 16.5 4.8 14.3 C5.4 12.2 6.8 10.9 8.8 11.2 Z"/>"##
        }
        // square.and.arrow.up
        HigSymbol::ShareUp => {
            r##"<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" d="M8.6 9.0 H6.8 A2.4 2.4 0 0 0 4.4 11.4 V19.2 A2.4 2.4 0 0 0 6.8 21.6 H17.2 A2.4 2.4 0 0 0 19.6 19.2 V11.4 A2.4 2.4 0 0 0 17.2 9.0 H15.4 M12.0 15.0 V2.4 M7.6 6.8 L12.0 2.4 L16.4 6.8"/>"##
        }
        // ellipsis
        HigSymbol::Ellipsis => {
            r##"<circle cx="4.8" cy="12.0" r="2.25" fill="currentColor"/>
<circle cx="12.0" cy="12.0" r="2.25" fill="currentColor"/>
<circle cx="19.2" cy="12.0" r="2.25" fill="currentColor"/>"##
        }
        // airplane
        HigSymbol::Airplane => {
            r##"<path fill="currentColor" d="M22.2 12.0 C22.2 13.0 21.1 13.6 19.6 13.6 H14.8 L9.8 21.5 H7.2 L10.3 13.6 H5.4 L3.5 16.4 H1.8 L2.9 12.0 L1.8 7.6 H3.5 L5.4 10.4 H10.3 L7.2 2.5 H9.8 L14.8 10.4 H19.6 C21.1 10.4 22.2 11.0 22.2 12.0 Z"/>"##
        }
        // wifi
        HigSymbol::Wifi => {
            r##"<path fill="none" stroke="currentColor" stroke-width="2.15" stroke-linecap="round" d="M2.2 9.0 A13.8 13.8 0 0 1 21.8 9.0 M5.5 12.7 A9.2 9.2 0 0 1 18.5 12.7 M8.8 16.3 A4.8 4.8 0 0 1 15.2 16.3"/>
<circle cx="12.0" cy="19.6" r="1.75" fill="currentColor"/>"##
        }
        // network
        HigSymbol::Network => {
            r##"<circle cx="12.0" cy="12.0" r="9.8" fill="none" stroke="currentColor" stroke-width="1.8"/>
<ellipse cx="12.0" cy="12.0" rx="4.7" ry="9.8" fill="none" stroke="currentColor" stroke-width="1.7"/>
<path fill="none" stroke="currentColor" stroke-width="1.7" d="M12.0 2.2 V21.8 M3.3 7.8 Q12.0 10.4 20.7 7.8 M3.3 16.2 Q12.0 13.6 20.7 16.2"/>"##
        }
        // arrow.clockwise
        HigSymbol::Clockwise => {
            r##"<path fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" d="M18.9 8.2 A7.8 7.8 0 1 0 19.6 14.2 M18.9 3.6 V8.6 H13.9"/>"##
        }
        // hand.tap.fill
        HigSymbol::HandTap => {
            r##"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" d="M5.4 8.2 A4.7 4.7 0 1 1 13.8 8.2"/>
<path fill="currentColor" d="M8.0 6.8 A1.6 1.6 0 0 1 11.2 6.8 V12.4 H12.4 A1.4 1.4 0 0 1 13.8 13.8 V13.1 A1.4 1.4 0 0 1 16.6 13.1 V14.2 H17.2 A1.4 1.4 0 0 1 18.6 15.6 V18.1 C18.6 20.9 16.4 22.6 13.2 22.6 H10.8 C8.5 22.6 7.0 21.4 5.9 19.3 L3.9 15.4 A1.5 1.5 0 0 1 6.2 13.6 L8.0 15.3 Z"/>"##
        }
        // textformat.size (small A on LEFT, big A on RIGHT)
        HigSymbol::TextSize => {
            r##"<path fill="none" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round" d="M2.2 19.6 L5.6 10.6 L9.0 19.6 M3.4 16.6 H7.8"/>
<path fill="none" stroke="currentColor" stroke-width="2.15" stroke-linecap="round" stroke-linejoin="round" d="M10.8 19.6 L16.2 4.4 L21.6 19.6 M12.6 14.6 H19.8"/>"##
        }
        // filemenu.and.selection
        HigSymbol::MenuSelection => {
            r##"<rect x="1.8" y="4.4" width="20.4" height="15.2" rx="2.8" fill="none" stroke="currentColor" stroke-width="1.9"/>
<rect x="4.2" y="6.7" width="15.6" height="2.1" rx="1.0" fill="currentColor"/>
<rect x="4.2" y="10.6" width="15.6" height="3.4" rx="1.2" fill="currentColor"/>
<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" d="M5.2 16.8 H15.8"/>"##
        }
        // checkmark.circle.fill
        HigSymbol::CheckCircle => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M12.0 1.6 A10.4 10.4 0 1 0 12.0 22.4 A10.4 10.4 0 1 0 12.0 1.6 Z M7.0 12.6 L8.5 11.1 L10.7 13.3 L15.9 8.1 L17.4 9.6 L10.7 16.3 Z"/>"##
        }
        // chevron.backward
        HigSymbol::ChevronLeft => {
            r##"<path fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" d="M15.8 4.4 L8.2 12.0 L15.8 19.6"/>"##
        }
        // chevron.forward
        HigSymbol::ChevronRight => {
            r##"<path fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" d="M8.2 4.4 L15.8 12.0 L8.2 19.6"/>"##
        }
        // arrow.up.arrow.down.circle
        HigSymbol::SortArrows => {
            r##"<circle cx="12.0" cy="12.0" r="9.8" fill="none" stroke="currentColor" stroke-width="1.85"/>
<path fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" d="M8.8 16.2 V7.8 M6.4 10.2 L8.8 7.8 L11.2 10.2 M15.2 7.8 V16.2 M12.8 13.8 L15.2 16.2 L17.6 13.8"/>"##
        }
        // clock
        HigSymbol::Clock => {
            r##"<circle cx="12.0" cy="12.0" r="9.8" fill="none" stroke="currentColor" stroke-width="1.9"/>
<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" d="M12.0 6.4 V12.4 L16.2 14.8"/>"##
        }
        // trash
        HigSymbol::Trash => {
            r##"<path fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" d="M3.4 6.2 H20.6 M8.6 6.2 V4.2 A1.4 1.4 0 0 1 10.0 2.8 H14.0 A1.4 1.4 0 0 1 15.4 4.2 V6.2 M5.8 6.2 L6.8 19.6 A2.0 2.0 0 0 0 8.8 21.4 H15.2 A2.0 2.0 0 0 0 17.2 19.6 L18.2 6.2 M10.2 10.2 V17.4 M13.8 10.2 V17.4"/>"##
        }
        // bold
        HigSymbol::Bold => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M5.4 2.8 H13.4 C16.9 2.8 19.0 4.6 19.0 7.5 C19.0 9.4 17.9 10.8 16.3 11.4 C18.4 12.0 19.8 13.6 19.8 16.0 C19.8 19.3 17.4 21.2 13.6 21.2 H5.4 Z M9.4 6.0 V10.0 H12.6 C14.1 10.0 15.0 9.2 15.0 8.0 C15.0 6.7 14.1 6.0 12.6 6.0 Z M9.4 13.2 V18.0 H13.0 C14.8 18.0 15.8 17.1 15.8 15.6 C15.8 14.1 14.8 13.2 13.0 13.2 Z"/>"##
        }
        // italic
        HigSymbol::Italic => {
            r##"<path fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" d="M10.8 3.6 H18.2 M5.8 20.4 H13.2 M14.5 3.6 L9.5 20.4"/>"##
        }
        // sparkles
        HigSymbol::Sparkles => {
            r##"<path fill="currentColor" d="M9.6 2.2 Q10.9 8.7 17.2 10.0 Q10.9 11.3 9.6 17.8 Q8.3 11.3 2.0 10.0 Q8.3 8.7 9.6 2.2 Z"/>
<path fill="currentColor" d="M18.6 1.8 Q19.2 4.6 22.0 5.2 Q19.2 5.8 18.6 8.6 Q18.0 5.8 15.2 5.2 Q18.0 4.6 18.6 1.8 Z"/>
<path fill="currentColor" d="M17.2 14.0 Q17.8 16.9 20.6 17.5 Q17.8 18.1 17.2 21.0 Q16.6 18.1 13.8 17.5 Q16.6 16.9 17.2 14.0 Z"/>"##
        }
        // checkmark.seal.fill
        HigSymbol::VerifiedSeal => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M12.0 1.4 Q14.2 1.4 15.2 3.2 Q17.3 2.6 18.7 4.2 Q20.8 4.8 20.8 7.0 Q22.6 8.0 22.0 10.2 Q23.2 12.0 22.0 13.8 Q22.6 16.0 20.8 17.0 Q20.8 19.2 18.7 19.8 Q17.3 21.4 15.2 20.8 Q14.2 22.6 12.0 22.6 Q9.8 22.6 8.8 20.8 Q6.7 21.4 5.3 19.8 Q3.2 19.2 3.2 17.0 Q1.4 16.0 2.0 13.8 Q0.8 12.0 2.0 10.2 Q1.4 8.0 3.2 7.0 Q3.2 4.8 5.3 4.2 Q6.7 2.6 8.8 3.2 Q9.8 1.4 12.0 1.4 Z M7.0 12.6 L8.5 11.1 L10.7 13.3 L15.9 8.1 L17.4 9.6 L10.7 16.3 Z"/>"##
        }
        // rectangle.on.rectangle.circle.fill
        HigSymbol::GlassOverlap => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M12.0 1.4 A10.6 10.6 0 1 0 12.0 22.6 A10.6 10.6 0 1 0 12.0 1.4 Z M6.9 6.6 H13.5 A1.3 1.3 0 0 1 14.8 7.9 V9.2 H9.6 A1.6 1.6 0 0 0 8.0 10.8 V14.6 H6.9 A1.3 1.3 0 0 1 5.6 13.3 V7.9 A1.3 1.3 0 0 1 6.9 6.6 Z M10.6 10.6 H17.2 A1.3 1.3 0 0 1 18.5 11.9 V16.8 A1.3 1.3 0 0 1 17.2 18.1 H10.6 A1.3 1.3 0 0 1 9.3 16.8 V11.9 A1.3 1.3 0 0 1 10.6 10.6 Z"/>"##
        }
        // capsule.lefthalf.filled
        HigSymbol::CapsuleHalf => {
            r##"<path fill="currentColor" d="M12.0 6.2 H7.3 A5.8 5.8 0 0 0 7.3 17.8 H12.0 Z"/>
<rect x="1.5" y="6.2" width="21.0" height="11.6" rx="5.8" fill="none" stroke="currentColor" stroke-width="2.0"/>"##
        }
        // capsule.fill
        HigSymbol::CapsuleFill => {
            r##"<rect x="1.5" y="6.2" width="21.0" height="11.6" rx="5.8" fill="currentColor"/>"##
        }
        // arrow.up.left
        HigSymbol::ArrowUpLeft => {
            r##"<path fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" d="M18.4 18.4 L6.0 6.0 M15.6 6.0 H6.0 V15.6"/>"##
        }
        // character.cursor.ibeam
        HigSymbol::CursorIBeam => {
            r##"<path fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" d="M2.2 18.8 L7.0 5.6 L11.8 18.8 M3.9 14.4 H10.1 M14.8 3.6 Q17.6 3.6 17.6 5.6 V18.4 Q17.6 20.4 14.8 20.4 M20.4 3.6 Q17.6 3.6 17.6 5.6 M20.4 20.4 Q17.6 20.4 17.6 18.4"/>"##
        }
        // doc.text.fill (dog-eared folded corner + 3 line cutouts)
        HigSymbol::DocText => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M6.4 1.8 H13.4 V6.4 A1.8 1.8 0 0 0 15.2 8.2 H19.8 V19.8 A2.4 2.4 0 0 1 17.4 22.2 H6.4 A2.4 2.4 0 0 1 4.0 19.8 V4.2 A2.4 2.4 0 0 1 6.4 1.8 Z M7.5 11.4 H16.3 V13.0 H7.5 Z M7.5 14.6 H16.3 V16.2 H7.5 Z M7.5 17.8 H13.2 V19.4 H7.5 Z"/>
<path fill="currentColor" d="M14.9 2.0 L19.6 6.7 H15.5 A0.6 0.6 0 0 1 14.9 6.1 Z"/>"##
        }
        // tablecells
        HigSymbol::TableCells => {
            r##"<rect x="1.8" y="3.8" width="20.4" height="16.4" rx="2.9" fill="none" stroke="currentColor" stroke-width="1.9"/>
<path fill="none" stroke="currentColor" stroke-width="1.7" d="M2.2 9.4 H21.8 M2.2 14.6 H21.8 M8.6 4.2 V19.8 M15.4 4.2 V19.8"/>"##
        }
        // tablecells.fill
        HigSymbol::TableCellsFill => {
            r##"<rect x="1.8" y="3.8" width="5.8" height="4.4" rx="1.2" fill="currentColor"/>
<rect x="9.1" y="3.8" width="5.8" height="4.4" rx="0.9" fill="currentColor"/>
<rect x="16.4" y="3.8" width="5.8" height="4.4" rx="1.2" fill="currentColor"/>
<rect x="1.8" y="9.8" width="5.8" height="4.4" rx="0.9" fill="currentColor"/>
<rect x="9.1" y="9.8" width="5.8" height="4.4" rx="0.9" fill="currentColor"/>
<rect x="16.4" y="9.8" width="5.8" height="4.4" rx="0.9" fill="currentColor"/>
<rect x="1.8" y="15.8" width="5.8" height="4.4" rx="1.2" fill="currentColor"/>
<rect x="9.1" y="15.8" width="5.8" height="4.4" rx="0.9" fill="currentColor"/>
<rect x="16.4" y="15.8" width="5.8" height="4.4" rx="1.2" fill="currentColor"/>"##
        }
        // list.bullet.indent
        HigSymbol::ListIndent => {
            r##"<circle cx="3.6" cy="5.0" r="1.5" fill="currentColor"/>
<circle cx="7.4" cy="9.8" r="1.4" fill="currentColor"/>
<circle cx="7.4" cy="14.4" r="1.4" fill="currentColor"/>
<circle cx="3.6" cy="19.2" r="1.5" fill="currentColor"/>
<path fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" d="M7.6 5.0 H21.6 M11.4 9.8 H21.6 M11.4 14.4 H21.6 M7.6 19.2 H21.6"/>"##
        }
        // folder.fill
        HigSymbol::Folder => {
            r##"<path fill="currentColor" d="M4.2 3.8 H9.4 Q10.4 3.8 11.1 4.6 L12.4 6.2 H19.8 A2.6 2.6 0 0 1 22.4 8.8 V17.6 A2.6 2.6 0 0 1 19.8 20.2 H4.2 A2.6 2.6 0 0 1 1.6 17.6 V6.4 A2.6 2.6 0 0 1 4.2 3.8 Z"/>"##
        }
        // function (italic f(x))
        HigSymbol::FunctionFx => {
            r##"<path fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" d="M9.2 4.6 C8.1 2.8 6.4 3.2 5.8 5.8 L3.6 17.8 C3.1 20.4 2.0 20.8 1.3 19.6 M2.6 10.6 H8.2"/>
<path fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" d="M12.6 6.2 Q9.8 12.2 12.6 18.2 M19.8 6.2 Q22.6 12.2 19.8 18.2"/>
<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" d="M14.0 9.6 L18.4 16.4 M18.6 9.6 L13.8 16.4"/>"##
        }
        // chart.bar.doc.horizontal.fill (dog-eared document + 3 varying bars)
        HigSymbol::ChartDoc => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M6.4 1.8 H13.4 V6.4 A1.8 1.8 0 0 0 15.2 8.2 H19.8 V19.8 A2.4 2.4 0 0 1 17.4 22.2 H6.4 A2.4 2.4 0 0 1 4.0 19.8 V4.2 A2.4 2.4 0 0 1 6.4 1.8 Z M7.5 11.2 H16.2 V13.0 H7.5 Z M7.5 14.5 H13.8 V16.3 H7.5 Z M7.5 17.8 H11.4 V19.6 H7.5 Z"/>
<path fill="currentColor" d="M14.9 2.0 L19.6 6.7 H15.5 A0.6 0.6 0 0 1 14.9 6.1 Z"/>"##
        }
        // tray (inbox tray outline with closed top edge and front center dip)
        HigSymbol::Tray => {
            r##"<path fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" d="M5.6 5.2 H18.4 L21.8 13.2 V18.0 A2.2 2.2 0 0 1 19.6 20.2 H4.4 A2.2 2.2 0 0 1 2.2 18.0 V13.2 Z M2.4 13.2 H7.8 L9.1 15.8 H14.9 L16.2 13.2 H21.6"/>"##
        }
        // waveform.path.ecg.rectangle
        HigSymbol::WaveformEcg => {
            r##"<rect x="1.8" y="3.8" width="20.4" height="16.4" rx="3.0" fill="none" stroke="currentColor" stroke-width="1.65"/>
<path fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" d="M2.4 12.6 H6.8 L8.5 9.0 L11.4 16.4 L14.2 6.8 L16.3 14.2 L17.6 12.6 H21.6"/>"##
        }
        // macwindow.on.rectangle
        HigSymbol::WindowOnRect => {
            r##"<path fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" d="M6.4 15.6 H4.0 A2.2 2.2 0 0 1 1.8 13.4 V5.0 A2.2 2.2 0 0 1 4.0 2.8 H15.8 A2.2 2.2 0 0 1 18.0 5.0 V8.6 M2.0 7.0 H17.8"/>
<circle cx="4.5" cy="4.9" r="0.85" fill="currentColor"/>
<circle cx="6.9" cy="4.9" r="0.85" fill="currentColor"/>
<circle cx="9.3" cy="4.9" r="0.85" fill="currentColor"/>
<rect x="7.8" y="10.2" width="14.4" height="11.0" rx="2.4" fill="none" stroke="currentColor" stroke-width="1.85"/>"##
        }
        // rectangle.bottomhalf.inset.filled
        HigSymbol::BottomSheetInset => {
            r##"<rect x="1.8" y="3.8" width="20.4" height="16.4" rx="3.0" fill="none" stroke="currentColor" stroke-width="1.9"/>
<rect x="4.0" y="12.2" width="16.0" height="5.8" rx="1.6" fill="currentColor"/>"##
        }
        // exclamationmark.bubble.fill
        HigSymbol::ExclamationBubble => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M6.0 2.4 H18.0 A4.0 4.0 0 0 1 22.0 6.4 V14.2 A4.0 4.0 0 0 1 18.0 18.2 H9.8 L5.6 22.0 V18.2 H6.0 A4.0 4.0 0 0 1 2.0 14.2 V6.4 A4.0 4.0 0 0 1 6.0 2.4 Z M10.9 5.6 H13.1 L12.7 11.8 H11.3 Z M10.8 14.3 A1.2 1.2 0 1 0 13.2 14.3 A1.2 1.2 0 1 0 10.8 14.3 Z"/>"##
        }
        // trash.circle.fill
        HigSymbol::TrashCircle => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M12.0 1.2 A10.8 10.8 0 1 0 12.0 22.8 A10.8 10.8 0 1 0 12.0 1.2 Z M9.9 5.2 H14.1 A1.0 1.0 0 0 1 15.1 6.2 V7.0 H17.4 A0.7 0.7 0 0 1 17.4 8.4 H6.6 A0.7 0.7 0 0 1 6.6 7.0 H8.9 V6.2 A1.0 1.0 0 0 1 9.9 5.2 Z M10.2 6.4 V7.0 H13.8 V6.4 Z M7.5 9.6 H16.5 L15.7 17.6 A1.5 1.5 0 0 1 14.2 18.9 H9.8 A1.5 1.5 0 0 1 8.3 17.6 Z M9.6 11.0 L10.0 17.1 H11.1 L10.8 11.0 Z M13.2 11.0 L12.9 17.1 H14.0 L14.4 11.0 Z"/>"##
        }
        // exclamationmark.triangle.fill
        HigSymbol::WarningTriangle => {
            r##"<path fill="currentColor" fill-rule="evenodd" d="M10.5 3.1 Q12.0 0.7 13.5 3.1 L22.2 18.2 Q23.5 20.6 20.7 20.6 H3.3 Q0.5 20.6 1.8 18.2 Z M10.9 8.2 H13.1 L12.7 14.1 H11.3 Z M10.8 16.9 A1.2 1.2 0 1 0 13.2 16.9 A1.2 1.2 0 1 0 10.8 16.9 Z"/>"##
        }
    }
}

/// Builds and caches an opaque `24×24` SVG document tinted with `rgb24` (sRGB `#rrggbb`).
pub(crate) fn cached_symbol_svg(symbol: HigSymbol, rgb24: u32) -> Arc<[u8]> {
    static CACHE: OnceLock<Mutex<HashMap<(HigSymbol, u32), Arc<[u8]>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = match cache.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard
        .entry((symbol, rgb24))
        .or_insert_with(|| {
            let hex = format!("#{:06x}", rgb24 & 0x00FF_FFFF);
            let body = symbol_svg_body(symbol).replace("currentColor", &hex);
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">{body}</svg>"#
            );
            Arc::from(svg.into_bytes())
        })
        .clone()
}

/// Renders an anti-aliased SF-Symbols-inspired SVG vector icon at `size`.
#[tessera]
pub(crate) fn hig_symbol(
    symbol: HigSymbol,
    size: Dp,
    color: Option<Color>,
    modifier: Option<Modifier>,
) {
    let resolved_color = match color {
        Some(explicit) => explicit,
        None => match use_context::<ContentColor>() {
            Some(inherited) => inherited.get().0,
            None => {
                let theme = match use_context::<HigTheme>() {
                    Some(theme) => theme.get(),
                    None => HigTheme::default(),
                };
                let idiom = match use_context::<HigIdiom>() {
                    Some(idiom) => idiom.get(),
                    None => HigIdiom::default(),
                };
                theme.primary_label_color(idiom)
            }
        },
    };
    let [r, g, b, _] = color_to_srgba8(resolved_color);
    let rgb24 = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
    let alpha = resolved_color.a.clamp(0.0, 1.0);
    let painter: Painter = remember_with_key((symbol, rgb24), || {
        Painter::from(cached_symbol_svg(symbol, rgb24))
    })
    .get();
    let mut icon_mod = modifier
        .unwrap_or_default()
        .size(size, size)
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
pub(crate) fn colored_badge(symbol: HigSymbol, badge_color: Color) {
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
            hig_symbol(symbol, Dp(16.0)).color(Color::WHITE);
        });
}

/// Renders a settings row label pairing a colored icon badge with its title.
#[tessera]
pub(crate) fn settings_badge_label(
    #[prop(into)] title: String,
    symbol: HigSymbol,
    badge_color: Color,
) {
    let theme = match use_context::<HigTheme>() {
        Some(theme) => theme.get(),
        None => HigTheme::default(),
    };
    let idiom = match use_context::<HigIdiom>() {
        Some(idiom) => idiom.get(),
        None => HigIdiom::default(),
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
            colored_badge(symbol, badge_color);
            spacer().modifier(Modifier::new().width(Dp(12.0)));
            text(title.clone())
                .style(style)
                .color(color)
                .single_line(true);
        });
}

/// Renders an icon-and-title header matching SwiftUI `GroupBox` labels, wrapping cleanly on narrow widths.
#[tessera]
pub(crate) fn group_header(#[prop(into)] title: String, symbol: HigSymbol) {
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            hig_symbol(symbol, Dp(20.0));
            spacer().modifier(Modifier::new().width(Dp(8.0)));
            text(title.clone()).modifier(Modifier::new().weight(1.0));
        });
}

/// Renders a tinted capsule chip with an optional leading symbol.
#[tessera]
pub(crate) fn status_pill(#[prop(into)] label: String, tint: Color, symbol: Option<HigSymbol>) {
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .background_with_shape(tint.with_alpha(0.14), Shape::CAPSULE)
                .padding_symmetric(Dp(10.0), Dp(4.0)),
        )
        .children(move || {
            if let Some(sym) = symbol {
                hig_symbol(sym, Dp(13.0)).color(tint);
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
    const C0: f32 = 1.528_664_95;
    const C1: f32 = -0.528_664_947;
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
    const SAMPLES: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
    let hw = width as f32 * 0.5;
    let hh = height as f32 * 0.5;
    let r = radius_px.min(hw).min(hh);
    let fx = px as f32;
    let fy = py as f32;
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

/// Generates and caches a smooth `3×3` mesh gradient image with anti-aliased rounded corners.
pub(crate) fn rounded_mesh_gradient_image(
    width_dp: f32,
    height_dp: f32,
    radius_dp: f32,
    colors: [[Color; 3]; 3],
) -> ImageData {
    static CACHE: OnceLock<Mutex<HashMap<(u32, u32, u32, [[u32; 3]; 3]), ImageData>>> =
        OnceLock::new();
    let (width, height, eff_scale) = capped_pixel_size(width_dp, height_dp, 1280.0);
    let radius_px = (radius_dp * eff_scale).max(0.0);
    let radius_key = (radius_px * 10.0).round() as u32;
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
    guard
        .entry((width, height, radius_key, key_colors))
        .or_insert_with(|| {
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
            ImageData::from_rgba(pixels, width, height)
        })
        .clone()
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
    static CACHE: OnceLock<Mutex<HashMap<(u32, u32, u32, Vec<u32>, [i32; 4]), ImageData>>> =
        OnceLock::new();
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
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = match cache.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard
        .entry((width, height, radius_key, stop_key, coords_key))
        .or_insert_with(|| {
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
            ImageData::from_rgba(pixels, width, height)
        })
        .clone()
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
