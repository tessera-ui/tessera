//! Shared procedural SF-inspired symbols, gradient backdrops, badges, and chips for the HIG 27 showcase.

use std::{
    collections::HashMap,
    f32::consts::PI,
    sync::{Mutex, OnceLock},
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
    row::row,
    shape_def::Shape,
    spacer::spacer,
};
use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{Color, Dp, Modifier, tessera, use_context};

/// SF-Symbols-inspired vector glyphs rendered procedurally without system icon font dependencies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HigSymbol {
    SparklesStack,
    Gear,
    SliderGrid,
    SearchCircle,
    SidebarSquares,
    SquareGrid,
    GaugeNeedle,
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
    ArrowUpLeft,
    CursorIBeam,
    DocText,
    TableCells,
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

fn sd_circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> f32 {
    ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - r
}

fn sd_ring(x: f32, y: f32, cx: f32, cy: f32, r: f32, half_stroke: f32) -> f32 {
    sd_circle(x, y, cx, cy, r).abs() - half_stroke
}

fn sd_box(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let dx = (x - cx).abs() - hw + r;
    let dy = (y - cy).abs() - hh + r;
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    outside + inside - r
}

fn sd_box_stroke(
    x: f32,
    y: f32,
    cx: f32,
    cy: f32,
    hw: f32,
    hh: f32,
    r: f32,
    half_stroke: f32,
) -> f32 {
    sd_box(x, y, cx, cy, hw, hh, r).abs() - half_stroke
}

fn sd_segment(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32, half_stroke: f32) -> f32 {
    let pax = x - ax;
    let pay = y - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = (bax * bax + bay * bay).max(1e-6);
    let h = ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0);
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt() - half_stroke
}

fn sd_triangle(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    let e0x = bx - ax;
    let e0y = by - ay;
    let e1x = cx - bx;
    let e1y = cy - by;
    let e2x = ax - cx;
    let e2y = ay - cy;
    let v0x = x - ax;
    let v0y = y - ay;
    let v1x = x - bx;
    let v1y = y - by;
    let v2x = x - cx;
    let v2y = y - cy;

    let pq0 = ((v0x - e0x * ((v0x * e0x + v0y * e0y) / (e0x * e0x + e0y * e0y)).clamp(0.0, 1.0))
        .powi(2)
        + (v0y - e0y * ((v0x * e0x + v0y * e0y) / (e0x * e0x + e0y * e0y)).clamp(0.0, 1.0))
            .powi(2))
    .sqrt();
    let pq1 = ((v1x - e1x * ((v1x * e1x + v1y * e1y) / (e1x * e1x + e1y * e1y)).clamp(0.0, 1.0))
        .powi(2)
        + (v1y - e1y * ((v1x * e1x + v1y * e1y) / (e1x * e1x + e1y * e1y)).clamp(0.0, 1.0))
            .powi(2))
    .sqrt();
    let pq2 = ((v2x - e2x * ((v2x * e2x + v2y * e2y) / (e2x * e2x + e2y * e2y)).clamp(0.0, 1.0))
        .powi(2)
        + (v2y - e2y * ((v2x * e2x + v2y * e2y) / (e2x * e2x + e2y * e2y)).clamp(0.0, 1.0))
            .powi(2))
    .sqrt();

    let s = (e0x * e2y - e0y * e2x).signum();
    let c0 = s * (v0x * e0y - v0y * e0x);
    let c1 = s * (v1x * e1y - v1y * e1x);
    let c2 = s * (v2x * e2y - v2y * e2x);
    let d = pq0.min(pq1).min(pq2);
    if c0.min(c1).min(c2) >= 0.0 { -d } else { d }
}

fn sd_arc(
    x: f32,
    y: f32,
    cx: f32,
    cy: f32,
    r: f32,
    mid_angle: f32,
    half_sweep: f32,
    half_stroke: f32,
) -> f32 {
    let dx = x - cx;
    let dy = y - cy;
    let angle = dy.atan2(dx);
    let mut diff = angle - mid_angle;
    while diff > PI {
        diff -= 2.0 * PI;
    }
    while diff < -PI {
        diff += 2.0 * PI;
    }
    if diff.abs() <= half_sweep {
        (dx.hypot(dy) - r).abs() - half_stroke
    } else {
        let a0 = mid_angle - half_sweep;
        let a1 = mid_angle + half_sweep;
        let d0 = (dx - r * a0.cos()).hypot(dy - r * a0.sin());
        let d1 = (dx - r * a1.cos()).hypot(dy - r * a1.sin());
        d0.min(d1) - half_stroke
    }
}

fn sd_star4(x: f32, y: f32, cx: f32, cy: f32, radius: f32) -> f32 {
    let px = (x - cx).abs();
    let py = (y - cy).abs();
    let s1 = sd_segment(px, py, 0.0, 0.0, radius, 0.0, radius * 0.14);
    let s2 = sd_segment(px, py, 0.0, 0.0, 0.0, radius, radius * 0.14);
    let core = (px + py) - radius * 0.52;
    let taper = ((px.powf(0.55) + py.powf(0.55)).powf(1.0 / 0.55)) - radius * 0.96;
    taper.min(s1.min(s2).min(core * 0.5).max(taper - 0.05))
}

fn rotate(x: f32, y: f32, cx: f32, cy: f32, angle: f32) -> (f32, f32) {
    let dx = x - cx;
    let dy = y - cy;
    let (s, c) = angle.sin_cos();
    (cx + dx * c - dy * s, cy + dx * s + dy * c)
}

fn subtract(a: f32, b: f32) -> f32 {
    a.max(-b)
}

fn symbol_sdf(symbol: HigSymbol, x: f32, y: f32) -> f32 {
    let s = 0.040;
    match symbol {
        HigSymbol::SparklesStack => {
            let back = sd_box(x, y, 0.50, 0.18, 0.25, 0.046, 0.028);
            let card = sd_box(x, y, 0.50, 0.57, 0.32, 0.29, 0.09);
            let star = sd_star4(x, y, 0.47, 0.58, 0.185);
            let spark_sm = sd_star4(x, y, 0.68, 0.43, 0.088);
            back.min(subtract(card, star.min(spark_sm)))
        }
        HigSymbol::Gear => {
            let ring = sd_circle(x, y, 0.50, 0.50, 0.31);
            let mut d = ring;
            for i in 0..8 {
                let a = i as f32 * PI * 0.25;
                let (rx, ry) = rotate(x, y, 0.50, 0.50, a);
                d = d.min(sd_box(rx, ry, 0.50, 0.15, 0.082, 0.098, 0.026));
            }
            subtract(d, sd_circle(x, y, 0.50, 0.50, 0.135))
        }
        HigSymbol::SliderGrid => {
            let t1 = sd_segment(x, y, 0.16, 0.26, 0.84, 0.26, 0.042);
            let k1 = sd_circle(x, y, 0.36, 0.26, 0.105);
            let t2 = sd_segment(x, y, 0.16, 0.50, 0.84, 0.50, 0.042);
            let k2 = sd_circle(x, y, 0.66, 0.50, 0.105);
            let t3 = sd_segment(x, y, 0.16, 0.74, 0.84, 0.74, 0.042);
            let k3 = sd_circle(x, y, 0.44, 0.74, 0.105);
            t1.min(k1).min(t2).min(k2).min(t3).min(k3)
        }
        HigSymbol::SearchCircle => {
            let lens = sd_ring(x, y, 0.44, 0.44, 0.24, 0.052);
            let handle = sd_segment(x, y, 0.62, 0.62, 0.83, 0.83, 0.056);
            lens.min(handle)
        }
        HigSymbol::SidebarSquares => {
            let frame = sd_box_stroke(x, y, 0.50, 0.50, 0.38, 0.29, 0.08, 0.038);
            let div = sd_segment(x, y, 0.41, 0.22, 0.41, 0.78, 0.034);
            let r1 = sd_segment(x, y, 0.21, 0.38, 0.32, 0.38, 0.032);
            let r2 = sd_segment(x, y, 0.21, 0.50, 0.32, 0.50, 0.032);
            let r3 = sd_segment(x, y, 0.21, 0.62, 0.32, 0.62, 0.032);
            frame.min(div).min(r1).min(r2).min(r3)
        }
        HigSymbol::SquareGrid => {
            let q1 = sd_box(x, y, 0.30, 0.30, 0.16, 0.16, 0.055);
            let q2 = sd_box(x, y, 0.70, 0.30, 0.16, 0.16, 0.055);
            let q3 = sd_box(x, y, 0.30, 0.70, 0.16, 0.16, 0.055);
            let q4 = sd_box(x, y, 0.70, 0.70, 0.16, 0.16, 0.055);
            q1.min(q2).min(q3).min(q4)
        }
        HigSymbol::GaugeNeedle => {
            let dial = sd_circle(x, y, 0.50, 0.52, 0.37);
            let bottom_cut = sd_box(x, y, 0.50, 0.89, 0.44, 0.15, 0.0);
            let needle = sd_segment(x, y, 0.50, 0.56, 0.67, 0.30, 0.044);
            let hub = sd_circle(x, y, 0.50, 0.56, 0.082);
            let base_arc = sd_arc(x, y, 0.50, 0.52, 0.25, -PI * 0.5, PI * 0.68, 0.028);
            let _ = s;
            subtract(subtract(dial, bottom_cut), needle.min(hub).min(base_arc))
        }
        HigSymbol::StackedSheets => {
            let (rx, ry) = rotate(x, y, 0.56, 0.50, 0.19);
            let back = sd_box(rx, ry, 0.59, 0.50, 0.21, 0.30, 0.06);
            let front = sd_box(x, y, 0.39, 0.52, 0.21, 0.30, 0.06);
            front.min(back)
        }
        HigSymbol::WaveformSearch => {
            let b0 = sd_segment(x, y, 0.18, 0.42, 0.18, 0.58, 0.038);
            let b1 = sd_segment(x, y, 0.31, 0.24, 0.31, 0.72, 0.038);
            let b2 = sd_segment(x, y, 0.44, 0.16, 0.44, 0.78, 0.038);
            let b3 = sd_segment(x, y, 0.57, 0.30, 0.57, 0.60, 0.038);
            let lens = sd_ring(x, y, 0.69, 0.63, 0.12, 0.034);
            let handle = sd_segment(x, y, 0.78, 0.72, 0.87, 0.82, 0.038);
            b0.min(b1).min(b2).min(b3).min(lens).min(handle)
        }
        HigSymbol::HexagonGrid => {
            let mut d = 10.0f32;
            let pts = [
                (0.50, 0.50),
                (0.50, 0.25),
                (0.50, 0.75),
                (0.28, 0.37),
                (0.72, 0.37),
                (0.28, 0.63),
                (0.72, 0.63),
            ];
            for (px, py) in pts {
                d = d.min(sd_circle(x, y, px, py, 0.095));
            }
            d
        }
        HigSymbol::Layers3D => {
            let top = sd_triangle(x, y, 0.50, 0.16, 0.84, 0.35, 0.16, 0.35)
                .min(sd_triangle(x, y, 0.50, 0.54, 0.84, 0.35, 0.16, 0.35));
            let mid = sd_segment(x, y, 0.18, 0.52, 0.50, 0.70, 0.042)
                .min(sd_segment(x, y, 0.50, 0.70, 0.82, 0.52, 0.042));
            let bot = sd_segment(x, y, 0.18, 0.68, 0.50, 0.86, 0.042)
                .min(sd_segment(x, y, 0.50, 0.86, 0.82, 0.68, 0.042));
            top.min(mid).min(bot)
        }
        HigSymbol::SunBadge => {
            let sun = sd_circle(x, y, 0.44, 0.44, 0.155);
            let mut d = sun;
            for i in 0..8 {
                let a = i as f32 * PI * 0.25;
                if i == 1 {
                    continue;
                }
                d = d.min(sd_segment(
                    x,
                    y,
                    0.44 + 0.23 * a.cos(),
                    0.44 + 0.23 * a.sin(),
                    0.44 + 0.32 * a.cos(),
                    0.44 + 0.32 * a.sin(),
                    0.032,
                ));
            }
            let badge = sd_triangle(x, y, 0.70, 0.50, 0.88, 0.82, 0.52, 0.82);
            d.min(subtract(
                badge,
                sd_segment(x, y, 0.70, 0.61, 0.70, 0.71, 0.025)
                    .min(sd_circle(x, y, 0.70, 0.76, 0.025)),
            ))
        }
        HigSymbol::Play => sd_triangle(x, y, 0.26, 0.18, 0.82, 0.50, 0.26, 0.82) - 0.03,
        HigSymbol::Pause => sd_box(x, y, 0.33, 0.50, 0.105, 0.29, 0.04)
            .min(sd_box(x, y, 0.67, 0.50, 0.105, 0.29, 0.04)),
        HigSymbol::SpeakerWave => {
            let body = sd_box(x, y, 0.24, 0.50, 0.09, 0.13, 0.025);
            let cone = sd_triangle(x, y, 0.22, 0.50, 0.49, 0.22, 0.49, 0.78);
            let w1 = sd_arc(x, y, 0.48, 0.50, 0.19, 0.0, 0.75, 0.036);
            let w2 = sd_arc(x, y, 0.48, 0.50, 0.33, 0.0, 0.80, 0.036);
            body.min(cone).min(w1).min(w2)
        }
        HigSymbol::AirPlay => {
            let a1 = sd_arc(x, y, 0.50, 0.46, 0.16, -PI * 0.5, PI * 0.72, 0.038);
            let a2 = sd_arc(x, y, 0.50, 0.46, 0.30, -PI * 0.5, PI * 0.75, 0.038);
            let tri = sd_triangle(x, y, 0.50, 0.54, 0.72, 0.84, 0.28, 0.84) - 0.015;
            a1.min(a2).min(tri)
        }
        HigSymbol::Bookmark => {
            let top = sd_box_stroke(x, y, 0.50, 0.46, 0.22, 0.30, 0.045, 0.042);
            let cut = sd_triangle(x, y, 0.50, 0.62, 0.70, 0.80, 0.30, 0.80);
            let leg_l = sd_segment(x, y, 0.28, 0.81, 0.50, 0.62, 0.042);
            let leg_r = sd_segment(x, y, 0.72, 0.81, 0.50, 0.62, 0.042);
            subtract(top, cut).min(leg_l).min(leg_r)
        }
        HigSymbol::SunMin => {
            let mut d = sd_ring(x, y, 0.50, 0.50, 0.16, 0.044);
            for i in 0..8 {
                let a = i as f32 * PI * 0.25;
                d = d.min(sd_circle(
                    x,
                    y,
                    0.50 + 0.31 * a.cos(),
                    0.50 + 0.31 * a.sin(),
                    0.046,
                ));
            }
            d
        }
        HigSymbol::SunMax => {
            let mut d = sd_circle(x, y, 0.50, 0.50, 0.19);
            for i in 0..8 {
                let a = i as f32 * PI * 0.25;
                d = d.min(sd_segment(
                    x,
                    y,
                    0.50 + 0.29 * a.cos(),
                    0.50 + 0.29 * a.sin(),
                    0.50 + 0.41 * a.cos(),
                    0.50 + 0.41 * a.sin(),
                    0.044,
                ));
            }
            d
        }
        HigSymbol::PencilTip => {
            let l = sd_segment(x, y, 0.50, 0.15, 0.25, 0.72, 0.042);
            let r = sd_segment(x, y, 0.50, 0.15, 0.75, 0.72, 0.042);
            let tip = sd_segment(x, y, 0.38, 0.43, 0.62, 0.43, 0.036);
            let b1 = sd_segment(x, y, 0.25, 0.72, 0.25, 0.85, 0.042);
            let b2 = sd_segment(x, y, 0.75, 0.72, 0.75, 0.85, 0.042);
            l.min(r).min(tip).min(b1).min(b2)
        }
        HigSymbol::Lasso => {
            let loop_top = sd_ring(x, y, 0.50, 0.44, 0.26, 0.042);
            let knot = sd_circle(x, y, 0.52, 0.70, 0.068);
            let tail = sd_arc(x, y, 0.64, 0.80, 0.13, PI, PI * 0.45, 0.038);
            loop_top.min(knot).min(tail)
        }
        HigSymbol::Paintbrush => {
            let shaft = sd_segment(x, y, 0.43, 0.57, 0.82, 0.18, 0.064);
            let ferrule = sd_segment(x, y, 0.38, 0.62, 0.47, 0.53, 0.074);
            let tip = sd_circle(x, y, 0.29, 0.70, 0.105)
                .min(sd_triangle(x, y, 0.14, 0.84, 0.36, 0.76, 0.24, 0.62));
            shaft.min(ferrule).min(tip)
        }
        HigSymbol::ShareUp => {
            let box_d = subtract(
                sd_box_stroke(x, y, 0.50, 0.60, 0.28, 0.25, 0.065, 0.040),
                sd_box(x, y, 0.50, 0.34, 0.15, 0.09, 0.0),
            );
            let stem = sd_segment(x, y, 0.50, 0.16, 0.50, 0.62, 0.040);
            let left = sd_segment(x, y, 0.50, 0.16, 0.35, 0.32, 0.040);
            let right = sd_segment(x, y, 0.50, 0.16, 0.65, 0.32, 0.040);
            box_d.min(stem).min(left).min(right)
        }
        HigSymbol::Ellipsis => sd_circle(x, y, 0.24, 0.50, 0.080)
            .min(sd_circle(x, y, 0.50, 0.50, 0.080))
            .min(sd_circle(x, y, 0.76, 0.50, 0.080)),
        HigSymbol::Airplane => {
            let fuse = sd_segment(x, y, 0.18, 0.50, 0.82, 0.50, 0.062);
            let wings = sd_triangle(x, y, 0.62, 0.50, 0.36, 0.14, 0.44, 0.50)
                .min(sd_triangle(x, y, 0.62, 0.50, 0.36, 0.86, 0.44, 0.50));
            let tail = sd_triangle(x, y, 0.28, 0.50, 0.15, 0.30, 0.19, 0.50)
                .min(sd_triangle(x, y, 0.28, 0.50, 0.15, 0.70, 0.19, 0.50));
            fuse.min(wings).min(tail)
        }
        HigSymbol::Wifi => {
            let w1 = sd_arc(x, y, 0.50, 0.74, 0.52, -PI * 0.5, PI * 0.28, 0.052);
            let w2 = sd_arc(x, y, 0.50, 0.74, 0.34, -PI * 0.5, PI * 0.28, 0.052);
            let dot = sd_circle(x, y, 0.50, 0.71, 0.075);
            w1.min(w2).min(dot)
        }
        HigSymbol::Network => {
            let outer = sd_ring(x, y, 0.50, 0.50, 0.34, 0.040);
            let eq = sd_segment(x, y, 0.17, 0.50, 0.83, 0.50, 0.034);
            let top = sd_segment(x, y, 0.23, 0.34, 0.77, 0.34, 0.030);
            let bot = sd_segment(x, y, 0.23, 0.66, 0.77, 0.66, 0.030);
            let mx = (x - 0.50) / 0.52;
            let merid = sd_ring(mx + 0.50, y, 0.50, 0.50, 0.34, 0.036);
            outer.min(eq).min(top).min(bot).min(merid)
        }
        HigSymbol::Clockwise => {
            let arc = sd_arc(x, y, 0.50, 0.52, 0.30, 0.45, PI * 0.82, 0.044);
            let a1 = sd_segment(x, y, 0.65, 0.26, 0.51, 0.14, 0.044);
            let a2 = sd_segment(x, y, 0.65, 0.26, 0.52, 0.39, 0.044);
            arc.min(a1).min(a2)
        }
        HigSymbol::HandTap => {
            let ripple = sd_arc(x, y, 0.46, 0.28, 0.18, -PI * 0.5, PI * 0.68, 0.036);
            let finger = sd_segment(x, y, 0.46, 0.29, 0.46, 0.62, 0.072);
            let knuckle = sd_circle(x, y, 0.60, 0.56, 0.068);
            let knuckle2 = sd_circle(x, y, 0.72, 0.61, 0.064);
            let palm = sd_box(x, y, 0.56, 0.70, 0.20, 0.15, 0.10);
            let thumb = sd_segment(x, y, 0.39, 0.67, 0.26, 0.56, 0.058);
            ripple
                .min(finger)
                .min(knuckle)
                .min(knuckle2)
                .min(palm)
                .min(thumb)
        }
        HigSymbol::TextSize => {
            let l1 = sd_segment(x, y, 0.14, 0.74, 0.32, 0.26, 0.045);
            let l2 = sd_segment(x, y, 0.50, 0.74, 0.32, 0.26, 0.045);
            let bar1 = sd_segment(x, y, 0.21, 0.58, 0.43, 0.58, 0.038);
            let s1 = sd_segment(x, y, 0.58, 0.74, 0.71, 0.38, 0.040);
            let s2 = sd_segment(x, y, 0.84, 0.74, 0.71, 0.38, 0.040);
            let bar2 = sd_segment(x, y, 0.63, 0.61, 0.79, 0.61, 0.034);
            l1.min(l2).min(bar1).min(s1).min(s2).min(bar2)
        }
        HigSymbol::MenuSelection => {
            let outer = sd_box_stroke(x, y, 0.50, 0.50, 0.36, 0.28, 0.065, 0.040);
            let hl = sd_box(x, y, 0.50, 0.48, 0.26, 0.068, 0.02);
            let top = sd_segment(x, y, 0.26, 0.34, 0.72, 0.34, 0.030);
            let bot = sd_segment(x, y, 0.26, 0.64, 0.62, 0.64, 0.030);
            outer.min(hl).min(top).min(bot)
        }
        HigSymbol::CheckCircle => {
            let disc = sd_circle(x, y, 0.50, 0.50, 0.38);
            let c1 = sd_segment(x, y, 0.32, 0.52, 0.45, 0.65, 0.048);
            let c2 = sd_segment(x, y, 0.45, 0.65, 0.70, 0.36, 0.048);
            subtract(disc, c1.min(c2))
        }
        HigSymbol::ChevronLeft => sd_segment(x, y, 0.62, 0.20, 0.34, 0.50, 0.052)
            .min(sd_segment(x, y, 0.34, 0.50, 0.62, 0.80, 0.052)),
        HigSymbol::ChevronRight => sd_segment(x, y, 0.38, 0.20, 0.66, 0.50, 0.052)
            .min(sd_segment(x, y, 0.66, 0.50, 0.38, 0.80, 0.052)),
        HigSymbol::SortArrows => {
            let ring = sd_ring(x, y, 0.50, 0.50, 0.38, 0.040);
            let up = sd_segment(x, y, 0.39, 0.66, 0.39, 0.34, 0.036)
                .min(sd_segment(x, y, 0.39, 0.34, 0.30, 0.44, 0.036))
                .min(sd_segment(x, y, 0.39, 0.34, 0.48, 0.44, 0.036));
            let dn = sd_segment(x, y, 0.61, 0.34, 0.61, 0.66, 0.036)
                .min(sd_segment(x, y, 0.61, 0.66, 0.52, 0.56, 0.036))
                .min(sd_segment(x, y, 0.61, 0.66, 0.70, 0.56, 0.036));
            ring.min(up).min(dn)
        }
        HigSymbol::Clock => {
            let ring = sd_ring(x, y, 0.50, 0.50, 0.36, 0.042);
            let h1 = sd_segment(x, y, 0.50, 0.50, 0.50, 0.28, 0.042);
            let h2 = sd_segment(x, y, 0.50, 0.50, 0.66, 0.56, 0.042);
            ring.min(h1).min(h2)
        }
        HigSymbol::Trash => {
            let lid = sd_segment(x, y, 0.22, 0.28, 0.78, 0.28, 0.040);
            let knob = sd_segment(x, y, 0.42, 0.20, 0.58, 0.20, 0.036);
            let body = sd_box_stroke(x, y, 0.50, 0.58, 0.22, 0.26, 0.04, 0.038);
            let l1 = sd_segment(x, y, 0.42, 0.43, 0.42, 0.72, 0.030);
            let l2 = sd_segment(x, y, 0.58, 0.43, 0.58, 0.72, 0.030);
            lid.min(knob).min(body).min(l1).min(l2)
        }
        HigSymbol::Bold => {
            let stem = sd_segment(x, y, 0.32, 0.20, 0.32, 0.80, 0.068);
            let top = sd_box_stroke(x, y, 0.49, 0.35, 0.16, 0.15, 0.12, 0.060);
            let bot = sd_box_stroke(x, y, 0.52, 0.64, 0.19, 0.16, 0.13, 0.060);
            stem.min(top).min(bot)
        }
        HigSymbol::Italic => {
            let top = sd_segment(x, y, 0.46, 0.21, 0.72, 0.21, 0.046);
            let bot = sd_segment(x, y, 0.28, 0.79, 0.54, 0.79, 0.046);
            let diag = sd_segment(x, y, 0.59, 0.21, 0.41, 0.79, 0.050);
            top.min(bot).min(diag)
        }
        HigSymbol::Sparkles => sd_star4(x, y, 0.44, 0.52, 0.30)
            .min(sd_star4(x, y, 0.74, 0.26, 0.14))
            .min(sd_star4(x, y, 0.76, 0.72, 0.10)),
        HigSymbol::VerifiedSeal => {
            let mut d = sd_circle(x, y, 0.50, 0.50, 0.32);
            for i in 0..8 {
                let a = i as f32 * PI * 0.25;
                d = d.min(sd_circle(
                    x,
                    y,
                    0.50 + 0.25 * a.cos(),
                    0.50 + 0.25 * a.sin(),
                    0.135,
                ));
            }
            let c1 = sd_segment(x, y, 0.34, 0.52, 0.46, 0.64, 0.046);
            let c2 = sd_segment(x, y, 0.46, 0.64, 0.68, 0.38, 0.046);
            subtract(d, c1.min(c2))
        }
        HigSymbol::GlassOverlap => {
            let disc = sd_circle(x, y, 0.50, 0.50, 0.40);
            let r1 = sd_box(x, y, 0.42, 0.44, 0.15, 0.13, 0.03);
            let r2 = sd_box(x, y, 0.58, 0.56, 0.15, 0.13, 0.03);
            let cut = subtract(r1, r2 - 0.03).min(r2);
            subtract(disc, cut)
        }
        HigSymbol::CapsuleHalf => {
            let outer = sd_box_stroke(x, y, 0.50, 0.50, 0.38, 0.22, 0.21, 0.042);
            let half = sd_box(x, y, 0.50, 0.50, 0.37, 0.21, 0.20).max(x - 0.50);
            outer.min(half)
        }
        HigSymbol::ArrowUpLeft => sd_segment(x, y, 0.72, 0.72, 0.28, 0.28, 0.048)
            .min(sd_segment(x, y, 0.28, 0.28, 0.58, 0.28, 0.048))
            .min(sd_segment(x, y, 0.28, 0.28, 0.28, 0.58, 0.048)),
        HigSymbol::CursorIBeam => {
            // "A|" matching Apple SF Symbols character.cursor.ibeam
            let a1 = sd_segment(x, y, 0.18, 0.76, 0.36, 0.24, 0.044);
            let a2 = sd_segment(x, y, 0.54, 0.76, 0.36, 0.24, 0.044);
            let ab = sd_segment(x, y, 0.25, 0.57, 0.47, 0.57, 0.038);
            let top = sd_segment(x, y, 0.66, 0.20, 0.84, 0.20, 0.038);
            let mid = sd_segment(x, y, 0.75, 0.20, 0.75, 0.80, 0.040);
            let bot = sd_segment(x, y, 0.66, 0.80, 0.84, 0.80, 0.038);
            a1.min(a2).min(ab).min(top).min(mid).min(bot)
        }
        HigSymbol::DocText => {
            let doc = sd_box(x, y, 0.50, 0.50, 0.28, 0.36, 0.065);
            let l1 = sd_segment(x, y, 0.34, 0.36, 0.66, 0.36, 0.032);
            let l2 = sd_segment(x, y, 0.34, 0.50, 0.66, 0.50, 0.032);
            let l3 = sd_segment(x, y, 0.34, 0.64, 0.55, 0.64, 0.032);
            subtract(doc, l1.min(l2).min(l3))
        }
        HigSymbol::TableCells => {
            let outer = sd_box_stroke(x, y, 0.50, 0.50, 0.36, 0.28, 0.055, 0.038);
            let h1 = sd_segment(x, y, 0.14, 0.39, 0.86, 0.39, 0.030);
            let h2 = sd_segment(x, y, 0.14, 0.60, 0.86, 0.60, 0.030);
            let v1 = sd_segment(x, y, 0.40, 0.22, 0.40, 0.78, 0.030);
            let v2 = sd_segment(x, y, 0.64, 0.22, 0.64, 0.78, 0.030);
            outer.min(h1).min(h2).min(v1).min(v2)
        }
        HigSymbol::ListIndent => {
            let d1 = sd_circle(x, y, 0.20, 0.29, 0.046);
            let l1 = sd_segment(x, y, 0.34, 0.29, 0.84, 0.29, 0.038);
            let d2 = sd_circle(x, y, 0.36, 0.50, 0.046);
            let l2 = sd_segment(x, y, 0.49, 0.50, 0.84, 0.50, 0.038);
            let d3 = sd_circle(x, y, 0.36, 0.71, 0.046);
            let l3 = sd_segment(x, y, 0.49, 0.71, 0.84, 0.71, 0.038);
            let arrow = sd_segment(x, y, 0.18, 0.48, 0.18, 0.71, 0.030);
            d1.min(l1).min(d2).min(l2).min(d3).min(l3).min(arrow)
        }
        HigSymbol::Folder => {
            let body = sd_box(x, y, 0.50, 0.56, 0.36, 0.24, 0.065);
            let tab = sd_box(x, y, 0.32, 0.32, 0.17, 0.09, 0.045);
            body.min(tab)
        }
        HigSymbol::FunctionFx => {
            let f_stem = sd_segment(x, y, 0.28, 0.78, 0.38, 0.26, 0.044);
            let f_top = sd_segment(x, y, 0.38, 0.26, 0.46, 0.24, 0.040);
            let f_mid = sd_segment(x, y, 0.21, 0.48, 0.44, 0.48, 0.038);
            let p_l = sd_arc(x, y, 0.72, 0.55, 0.21, PI, 0.72, 0.034);
            let p_r = sd_arc(x, y, 0.64, 0.55, 0.21, 0.0, 0.72, 0.034);
            let x1 = sd_segment(x, y, 0.60, 0.46, 0.76, 0.64, 0.036);
            let x2 = sd_segment(x, y, 0.76, 0.46, 0.60, 0.64, 0.036);
            f_stem
                .min(f_top)
                .min(f_mid)
                .min(p_l)
                .min(p_r)
                .min(x1)
                .min(x2)
        }
        HigSymbol::ChartDoc => {
            let doc = sd_box(x, y, 0.50, 0.50, 0.29, 0.37, 0.065);
            let b1 = sd_segment(x, y, 0.34, 0.35, 0.66, 0.35, 0.040);
            let b2 = sd_segment(x, y, 0.34, 0.51, 0.57, 0.51, 0.040);
            let b3 = sd_segment(x, y, 0.34, 0.67, 0.49, 0.67, 0.040);
            subtract(doc, b1.min(b2).min(b3))
        }
        HigSymbol::Tray => {
            let outer = sd_box_stroke(x, y, 0.50, 0.52, 0.35, 0.25, 0.075, 0.044);
            let lip_l = sd_segment(x, y, 0.16, 0.54, 0.35, 0.54, 0.040);
            let lip_r = sd_segment(x, y, 0.65, 0.54, 0.84, 0.54, 0.040);
            let dip = sd_arc(x, y, 0.50, 0.54, 0.15, PI * 0.5, PI * 0.5, 0.040);
            outer.min(lip_l).min(lip_r).min(dip)
        }
        HigSymbol::WaveformEcg => {
            let frame = sd_box_stroke(x, y, 0.50, 0.50, 0.38, 0.29, 0.068, 0.042);
            let w0 = sd_segment(x, y, 0.16, 0.52, 0.30, 0.52, 0.038);
            let w1 = sd_segment(x, y, 0.30, 0.52, 0.38, 0.33, 0.038);
            let w2 = sd_segment(x, y, 0.38, 0.33, 0.49, 0.70, 0.038);
            let w3 = sd_segment(x, y, 0.49, 0.70, 0.60, 0.39, 0.038);
            let w4 = sd_segment(x, y, 0.60, 0.39, 0.68, 0.52, 0.038);
            let w5 = sd_segment(x, y, 0.68, 0.52, 0.84, 0.52, 0.038);
            frame.min(w0).min(w1).min(w2).min(w3).min(w4).min(w5)
        }
        HigSymbol::WindowOnRect => {
            let back = sd_box_stroke(x, y, 0.40, 0.43, 0.27, 0.22, 0.055, 0.038);
            let bar = sd_segment(x, y, 0.13, 0.30, 0.67, 0.30, 0.030);
            let front = sd_box(x, y, 0.62, 0.60, 0.24, 0.20, 0.055);
            let cut = sd_box(x, y, 0.62, 0.60, 0.24, 0.20, 0.055) - 0.03;
            subtract(back.min(bar), cut).min(front)
        }
        HigSymbol::BottomSheetInset => {
            let frame = sd_box_stroke(x, y, 0.50, 0.50, 0.36, 0.29, 0.07, 0.040);
            let sheet = sd_box(x, y, 0.50, 0.63, 0.25, 0.12, 0.035);
            frame.min(sheet)
        }
        HigSymbol::ExclamationBubble => {
            let body = sd_box(x, y, 0.50, 0.44, 0.34, 0.27, 0.10);
            let tail = sd_triangle(x, y, 0.30, 0.66, 0.26, 0.86, 0.48, 0.68);
            let stem = sd_segment(x, y, 0.50, 0.29, 0.50, 0.47, 0.048);
            let dot = sd_circle(x, y, 0.50, 0.58, 0.048);
            subtract(body.min(tail), stem.min(dot))
        }
        HigSymbol::TrashCircle => {
            let disc = sd_circle(x, y, 0.50, 0.50, 0.44);
            let lid = sd_segment(x, y, 0.32, 0.37, 0.68, 0.37, 0.032);
            let knob = sd_segment(x, y, 0.44, 0.31, 0.56, 0.31, 0.028);
            let bin = sd_box_stroke(x, y, 0.50, 0.56, 0.145, 0.165, 0.028, 0.028);
            let l1 = sd_segment(x, y, 0.445, 0.47, 0.445, 0.65, 0.022);
            let l2 = sd_segment(x, y, 0.555, 0.47, 0.555, 0.65, 0.022);
            subtract(disc, lid.min(knob).min(bin).min(l1).min(l2))
        }
        HigSymbol::WarningTriangle => {
            let tri = sd_triangle(x, y, 0.50, 0.16, 0.87, 0.80, 0.13, 0.80) - 0.045;
            let stem = sd_segment(x, y, 0.50, 0.38, 0.50, 0.58, 0.044);
            let dot = sd_circle(x, y, 0.50, 0.70, 0.046);
            subtract(tri, stem.min(dot))
        }
    }
}

fn rasterize_symbol(symbol: HigSymbol, size: u32, rgba8: [u8; 4]) -> ImageData {
    const SAMPLES: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let inv = 1.0 / size as f32;
    let aa = 0.65 * inv;
    let optical_pad = if size <= 32 {
        (0.30 * inv).min(0.009)
    } else {
        0.0
    };
    for py in 0..size {
        for px in 0..size {
            let mut sum = 0.0f32;
            for sy in SAMPLES {
                for sx in SAMPLES {
                    let u = (px as f32 + sx) * inv;
                    let v = (py as f32 + sy) * inv;
                    let d = symbol_sdf(symbol, u, v) - optical_pad;
                    sum += 1.0 - smoothstep(-aa, aa, d);
                }
            }
            let cov = (sum * (1.0 / 16.0)).clamp(0.0, 1.0);
            let alpha = ((cov * f32::from(rgba8[3])).round() as u32).min(255) as u8;
            let idx = ((py * size + px) * 4) as usize;
            pixels[idx] = rgba8[0];
            pixels[idx + 1] = rgba8[1];
            pixels[idx + 2] = rgba8[2];
            pixels[idx + 3] = alpha;
        }
    }
    ImageData::from_rgba(pixels, size, size)
}

fn cached_symbol(symbol: HigSymbol, px: u32, color: Color) -> ImageData {
    static CACHE: OnceLock<Mutex<HashMap<(HigSymbol, u32, [u8; 4]), ImageData>>> = OnceLock::new();
    let rgba8 = color_to_srgba8(color);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = match cache.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard
        .entry((symbol, px, rgba8))
        .or_insert_with(|| rasterize_symbol(symbol, px, rgba8))
        .clone()
}

/// Renders an anti-aliased procedural SF-Symbols-inspired icon at `size`.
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
    let px = (size.to_pixels_f32().round() as u32).clamp(16, 256);
    let data = cached_symbol(symbol, px, resolved_color);
    image().painter(data).modifier(
        modifier
            .unwrap_or_default()
            .size(size, size)
            .clear_and_set_semantics(SemanticsArgs {
                hidden: true,
                ..Default::default()
            }),
    );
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
            hig_symbol(symbol, Dp(15.0)).color(Color::WHITE);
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
            hig_symbol(symbol, Dp(18.0));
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
                hig_symbol(sym, Dp(12.0)).color(tint);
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
