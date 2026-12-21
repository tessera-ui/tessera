//! Pager container for swipeable pages.
//!
//! ## Usage
//!
//! Show onboarding steps or media carousels that snap between pages.
use std::time::Duration;

use tessera_foundation::{
    modifier::ModifierExt as _,
    pointer_gestures::{
        DragAxis, DragGestureConfig, ScrollGestureConfig, detect_drag_gestures,
        detect_scroll_gestures,
    },
    scroll_physics::ScrollVelocityTracker,
};
use tessera_ui::{
    AxisConstraint, ComputedData, Constraint, Dp, FocusProperties, KeyboardInput,
    KeyboardInputModifierNode, LayoutResult, MeasurementError, Modifier, Px, PxPosition,
    RenderSlotWith, ScrollDeltaUnit, ScrollEventSource, State, key, launch_once,
    layout::{MeasureScope, PlacementResult, PlacementScope},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    remember,
    scroll::normalize_platform_scroll_delta,
    tessera,
    time::Instant,
    winit,
};

use crate::{
    alignment::CrossAxisAlignment,
    animation::{Animatable, Delay, run_frames},
    layout_flex::{cross_axis_child_constraint, px_mul},
};

const DEFAULT_SNAP_THRESHOLD: f32 = 0.5;
const DEFAULT_SCROLL_SMOOTHING: f32 = 0.12;
const SNAP_IDLE_TIME: Duration = Duration::from_millis(120);
const PAGER_FLING_VELOCITY_DP_PER_SEC: f64 = 350.0;
const PAGER_SNAP_BASE_OMEGA: f32 = 22.0;

/// Describes how a pager page is sized along the scroll axis.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum PagerPageSize {
    /// Page size fills the available main-axis space.
    #[default]
    Fill,
    /// Page size is a fixed density-independent value.
    Fixed(Dp),
}

/// Configuration arguments shared by pager variants.
#[derive(Clone, PartialEq)]
struct PagerConfig {
    /// Modifier chain applied to the pager subtree.
    pub modifier: Modifier,
    /// Total number of pages available in the pager.
    pub page_count: usize,
    /// Initial page index when the pager is first created.
    pub initial_page: usize,
    /// Size of each page along the scroll axis.
    pub page_size: PagerPageSize,
    /// Spacing between pages.
    pub page_spacing: Dp,
    /// Symmetric padding applied before the first and after the last page.
    pub content_padding: Dp,
    /// Number of extra pages kept alive on either side of the visible pages.
    pub beyond_viewport_page_count: usize,
    /// Alignment for pages along the cross axis.
    pub cross_axis_alignment: CrossAxisAlignment,
    /// Whether user scrolling is enabled.
    pub user_scroll_enabled: bool,
    /// Fraction of a page that must be crossed to snap to the next page.
    pub snap_threshold: f32,
    /// Smoothing factor for snapping animations.
    pub scroll_smoothing: f32,
    /// Optional page-rendering slot.
    pub page_content: Option<RenderSlotWith<usize>>,
    /// Optional external pager controller.
    ///
    /// When this is `None`, the pager creates and owns an internal controller.
    pub controller: Option<State<PagerController>>,
}

fn normalize_pager_scroll_delta(
    delta_x: f32,
    delta_y: f32,
    unit: Option<ScrollDeltaUnit>,
    source: Option<ScrollEventSource>,
) -> (f32, f32) {
    match (source, unit) {
        (Some(source), Some(unit)) => {
            normalize_platform_scroll_delta(delta_x, delta_y, unit, source)
        }
        _ => (delta_x, delta_y),
    }
}

impl Default for PagerConfig {
    fn default() -> Self {
        Self {
            modifier: Modifier::new().fill_max_size(),
            page_count: 0,
            initial_page: 0,
            page_size: PagerPageSize::default(),
            page_spacing: Dp(0.0),
            content_padding: Dp(0.0),
            beyond_viewport_page_count: 0,
            cross_axis_alignment: CrossAxisAlignment::Center,
            user_scroll_enabled: true,
            snap_threshold: DEFAULT_SNAP_THRESHOLD,
            scroll_smoothing: DEFAULT_SCROLL_SMOOTHING,
            page_content: None,
            controller: None,
        }
    }
}

struct PagerParams {
    modifier: Option<Modifier>,
    page_count: usize,
    initial_page: usize,
    page_size: PagerPageSize,
    page_spacing: Dp,
    content_padding: Dp,
    beyond_viewport_page_count: usize,
    cross_axis_alignment: CrossAxisAlignment,
    user_scroll_enabled: bool,
    snap_threshold: Option<f32>,
    scroll_smoothing: Option<f32>,
    page_content: Option<RenderSlotWith<usize>>,
    controller: Option<State<PagerController>>,
}

fn pager_config_from_params(params: PagerParams) -> PagerConfig {
    let defaults = PagerConfig::default();
    PagerConfig {
        modifier: params.modifier.unwrap_or(defaults.modifier),
        page_count: params.page_count,
        initial_page: params.initial_page,
        page_size: params.page_size,
        page_spacing: params.page_spacing,
        content_padding: params.content_padding,
        beyond_viewport_page_count: params.beyond_viewport_page_count,
        cross_axis_alignment: params.cross_axis_alignment,
        user_scroll_enabled: params.user_scroll_enabled,
        snap_threshold: params.snap_threshold.unwrap_or(defaults.snap_threshold),
        scroll_smoothing: params.scroll_smoothing.unwrap_or(defaults.scroll_smoothing),
        page_content: params.page_content,
        controller: params.controller,
    }
}

fn pager_snap_omega(scroll_smoothing: f32) -> f32 {
    let smoothing = scroll_smoothing.clamp(0.0, 0.99);
    (PAGER_SNAP_BASE_OMEGA * (1.0 - smoothing) / (1.0 - DEFAULT_SCROLL_SMOOTHING)).clamp(6.0, 60.0)
}

fn resting_pager_spring(offset: f32, scroll_smoothing: f32) -> Animatable {
    Animatable::spring(offset, pager_snap_omega(scroll_smoothing), 1.0)
}

/// Controller for pager components.
#[derive(Clone, PartialEq)]
pub struct PagerController {
    current_page: usize,
    current_page_offset_fraction: f32,
    page_count: usize,
    page_size: Px,
    page_spacing: Px,
    scroll_offset: f32,
    target_offset: f32,
    motion: Animatable,
    snap_target_locked: bool,
    last_frame: Option<Instant>,
    snap_delay: Option<Delay>,
    is_dragging: bool,
    initialized: bool,
}

impl PagerController {
    /// Creates a new controller with the requested initial page.
    pub fn new(initial_page: usize) -> Self {
        Self {
            current_page: initial_page,
            current_page_offset_fraction: 0.0,
            page_count: 0,
            page_size: Px::ZERO,
            page_spacing: Px::ZERO,
            scroll_offset: 0.0,
            target_offset: 0.0,
            motion: resting_pager_spring(0.0, DEFAULT_SCROLL_SMOOTHING),
            snap_target_locked: false,
            last_frame: None,
            snap_delay: None,
            is_dragging: false,
            initialized: false,
        }
    }

    /// Returns the currently selected page.
    pub fn current_page(&self) -> usize {
        self.current_page
    }

    /// Returns the current page offset fraction in the range -0.5..0.5.
    pub fn current_page_offset_fraction(&self) -> f32 {
        self.current_page_offset_fraction
    }

    /// Jumps immediately to the requested page.
    pub fn jump_to_page(&mut self, page: usize) {
        let page = self.clamp_page(page);
        self.current_page = page;
        let offset = self.offset_for_page(page);
        self.scroll_offset = offset;
        self.target_offset = offset;
        self.motion = resting_pager_spring(offset, DEFAULT_SCROLL_SMOOTHING);
        self.snap_target_locked = true;
        self.snap_delay = None;
        self.last_frame = None;
        self.update_current_page_from_offset();
    }

    /// Scrolls toward the requested page using snap smoothing.
    pub fn scroll_to_page(&mut self, page: usize) {
        let page = self.clamp_page(page);
        let target = self.offset_for_page(page);
        self.target_offset = target;
        let velocity = self.motion.velocity();
        self.motion = resting_pager_spring(self.scroll_offset, DEFAULT_SCROLL_SMOOTHING)
            .with_velocity(velocity);
        self.motion.set_target(target);
        self.snap_target_locked = true;
        self.snap_delay = None;
    }

    fn set_page_count(&mut self, page_count: usize) {
        self.page_count = page_count;
        if page_count == 0 {
            self.current_page = 0;
            self.scroll_offset = 0.0;
            self.target_offset = 0.0;
            self.motion = resting_pager_spring(0.0, DEFAULT_SCROLL_SMOOTHING);
            self.snap_target_locked = false;
            self.current_page_offset_fraction = 0.0;
            return;
        }
        if self.current_page >= page_count {
            self.current_page = page_count - 1;
        }
    }

    fn update_layout(&mut self, page_size: Px, page_spacing: Px, page_count: usize) {
        let size_changed = page_size != self.page_size || page_spacing != self.page_spacing;
        self.page_size = page_size;
        self.page_spacing = page_spacing;
        self.page_count = page_count;
        self.current_page = self.clamp_page(self.current_page);

        if page_count == 0 {
            self.scroll_offset = 0.0;
            self.target_offset = 0.0;
            self.motion = resting_pager_spring(0.0, DEFAULT_SCROLL_SMOOTHING);
            self.snap_target_locked = false;
            self.current_page_offset_fraction = 0.0;
            return;
        }

        if !self.initialized && page_size > Px::ZERO {
            let offset = self.offset_for_page(self.current_page);
            self.scroll_offset = offset;
            self.target_offset = offset;
            self.motion = resting_pager_spring(offset, DEFAULT_SCROLL_SMOOTHING);
            self.initialized = true;
        } else if size_changed && page_size > Px::ZERO {
            let offset = self.offset_for_page(self.current_page);
            self.scroll_offset = offset;
            self.target_offset = offset;
            self.motion = resting_pager_spring(offset, DEFAULT_SCROLL_SMOOTHING);
        }

        self.scroll_offset = self.clamp_offset(self.scroll_offset);
        self.target_offset = self.clamp_offset(self.target_offset);
        self.update_current_page_from_offset();
    }

    fn tick(&mut self, now: Instant, snap_threshold: f32, scroll_smoothing: f32) -> bool {
        if self.page_count == 0 || self.page_distance() <= f32::EPSILON {
            self.last_frame = None;
            return false;
        }

        let snap_threshold = snap_threshold.clamp(0.0, 1.0);
        let scroll_smoothing = scroll_smoothing.clamp(0.0, 1.0);
        let idle = self
            .snap_delay
            .as_mut()
            .is_none_or(|delay| delay.elapsed(now));
        if idle && self.snap_delay.is_some() {
            self.snap_delay = None;
            self.snap_target_locked = false;
        }

        if idle && !self.is_dragging && !self.snap_target_locked {
            let target_page = self.snap_target_page(snap_threshold);
            let target = self.offset_for_page(target_page);
            self.target_offset = target;
            let velocity = self.motion.velocity();
            self.motion =
                resting_pager_spring(self.scroll_offset, scroll_smoothing).with_velocity(velocity);
            self.motion.set_target(target);
            self.snap_target_locked = true;
        }

        if !self.is_dragging {
            self.update_scroll_offset(now, scroll_smoothing);
            self.scroll_offset = self.clamp_offset(self.scroll_offset);
            self.update_current_page_from_offset();
        }
        let pending = self.has_pending_animation_frame();
        if !pending {
            self.last_frame = None;
        }
        pending
    }

    fn has_pending_animation_frame(&self) -> bool {
        if self.page_count == 0 || self.page_distance() <= f32::EPSILON {
            return false;
        }

        if self.is_dragging {
            return false;
        }

        if (self.target_offset - self.scroll_offset).abs() > 0.25 || !self.motion.is_idle() {
            return true;
        }

        self.snap_delay.is_some()
    }

    fn apply_drag_delta(&mut self, delta: f32) -> f32 {
        if self.page_distance() <= f32::EPSILON || self.page_count == 0 {
            return 0.0;
        }
        let previous = self.scroll_offset;
        self.scroll_offset = self.clamp_offset(self.scroll_offset + delta);
        self.target_offset = self.scroll_offset;
        self.motion = resting_pager_spring(self.scroll_offset, DEFAULT_SCROLL_SMOOTHING);
        self.snap_target_locked = false;
        self.snap_delay = None;
        self.update_current_page_from_offset();
        self.scroll_offset - previous
    }

    fn apply_wheel_delta(&mut self, delta: f32, at: Option<Instant>) -> bool {
        if self.page_distance() <= f32::EPSILON || self.page_count == 0 {
            return false;
        }
        let previous = self.scroll_offset;
        self.scroll_offset = self.clamp_offset(self.scroll_offset + delta);
        let moved = (self.scroll_offset - previous).abs() > f32::EPSILON;
        if moved {
            self.target_offset = self.scroll_offset;
            self.motion = resting_pager_spring(self.scroll_offset, DEFAULT_SCROLL_SMOOTHING);
            self.snap_target_locked = false;
            self.snap_delay = Some(Delay::new(at, SNAP_IDLE_TIME));
            self.update_current_page_from_offset();
        }
        moved
    }

    fn start_drag(&mut self) {
        self.is_dragging = true;
        self.snap_delay = None;
        self.snap_target_locked = false;
        self.last_frame = None;
        self.motion = resting_pager_spring(self.scroll_offset, DEFAULT_SCROLL_SMOOTHING);
    }

    fn end_drag(&mut self, velocity_px_per_sec: f32, snap_threshold: f32, scroll_smoothing: f32) {
        self.is_dragging = false;
        self.snap_delay = None;
        self.last_frame = None;
        let distance = self.page_distance();
        if distance <= f32::EPSILON || self.page_count == 0 {
            return;
        }
        let max_idx = self.page_count.saturating_sub(1);
        let page_float = (-self.scroll_offset / distance).clamp(0.0, max_idx as f32);
        let low_page = page_float.floor() as usize;
        let high_page = page_float.ceil() as usize;
        let fling_threshold = Dp(PAGER_FLING_VELOCITY_DP_PER_SEC).to_pixels_f32();
        let velocity = if velocity_px_per_sec.is_finite() {
            velocity_px_per_sec
        } else {
            0.0
        };
        let target_page = if velocity <= -fling_threshold {
            if high_page > low_page {
                high_page
            } else {
                (low_page + 1).min(max_idx)
            }
        } else if velocity >= fling_threshold {
            if high_page > low_page {
                low_page
            } else {
                low_page.saturating_sub(1)
            }
        } else {
            self.snap_target_page(snap_threshold.clamp(0.0, 1.0))
        };
        let target = self.offset_for_page(target_page);
        self.target_offset = target;
        self.snap_target_locked = true;
        if scroll_smoothing <= 0.001 {
            self.scroll_offset = target;
            self.motion = resting_pager_spring(target, scroll_smoothing);
        } else {
            self.motion =
                resting_pager_spring(self.scroll_offset, scroll_smoothing).with_velocity(velocity);
            self.motion.set_target(target);
        }
        self.update_current_page_from_offset();
    }

    fn is_dragging(&self) -> bool {
        self.is_dragging
    }

    fn scroll_offset_px(&self) -> Px {
        Px::saturating_from_f32(self.scroll_offset)
    }

    fn clamp_page(&self, page: usize) -> usize {
        if self.page_count == 0 {
            0
        } else {
            page.min(self.page_count.saturating_sub(1))
        }
    }

    fn page_distance(&self) -> f32 {
        (self.page_size + self.page_spacing).to_f32()
    }

    fn offset_for_page(&self, page: usize) -> f32 {
        -self.page_distance() * page as f32
    }

    fn clamp_offset(&self, offset: f32) -> f32 {
        if self.page_count <= 1 || self.page_distance() <= f32::EPSILON {
            return 0.0;
        }
        let max_offset = 0.0;
        let min_offset = -self.page_distance() * self.page_count.saturating_sub(1) as f32;
        offset.clamp(min_offset, max_offset)
    }

    fn snap_target_page(&self, threshold: f32) -> usize {
        let distance = self.page_distance();
        if distance <= f32::EPSILON || self.page_count == 0 {
            return 0;
        }
        let page_float = -self.scroll_offset / distance;
        let base_page = page_float.floor();
        let fraction = page_float - base_page;
        let target = if fraction >= threshold {
            base_page + 1.0
        } else {
            base_page
        };
        let max_page = self.page_count.saturating_sub(1) as f32;
        if target.is_finite() {
            target.clamp(0.0, max_page) as usize
        } else {
            0
        }
    }

    fn update_current_page_from_offset(&mut self) {
        let distance = self.page_distance();
        if distance <= f32::EPSILON || self.page_count == 0 {
            self.current_page = 0;
            self.current_page_offset_fraction = 0.0;
            return;
        }

        let page_float = -self.scroll_offset / distance;
        let mut nearest = page_float.round();
        if !nearest.is_finite() {
            nearest = 0.0;
        }
        let max_page = self.page_count.saturating_sub(1) as f32;
        let current_page = nearest.clamp(0.0, max_page) as usize;
        let snapped_offset = -distance * current_page as f32;
        let offset_fraction = ((self.scroll_offset - snapped_offset) / distance).clamp(-0.5, 0.5);
        self.current_page = current_page;
        self.current_page_offset_fraction = offset_fraction;
    }

    fn update_scroll_offset(&mut self, now: Instant, smoothing: f32) {
        let delta_time = if let Some(last_frame) = self.last_frame {
            now.saturating_duration_since(last_frame).as_secs_f32()
        } else {
            1.0 / 60.0
        };
        self.last_frame = Some(now);

        if smoothing <= 0.001 {
            self.scroll_offset = self.target_offset;
            self.motion = resting_pager_spring(self.target_offset, smoothing);
            return;
        }

        if (self.motion.target() - self.target_offset).abs() > f32::EPSILON {
            let velocity = self.motion.velocity();
            self.motion =
                resting_pager_spring(self.scroll_offset, smoothing).with_velocity(velocity);
            self.motion.set_target(self.target_offset);
        }

        let next_offset = self.motion.tick(delta_time);
        self.scroll_offset = self.clamp_offset(next_offset);
        if (self.target_offset - self.scroll_offset).abs() < 0.25
            && self.motion.velocity().abs() < 2.0
        {
            self.scroll_offset = self.target_offset;
            self.motion = resting_pager_spring(self.target_offset, smoothing);
        }
    }
}

impl Default for PagerController {
    fn default() -> Self {
        Self::new(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PagerAxis {
    Horizontal,
    Vertical,
}

impl PagerAxis {
    fn cross(self, size: ComputedData) -> Px {
        match self {
            Self::Horizontal => size.height,
            Self::Vertical => size.width,
        }
    }

    fn pack_size(self, main: Px, cross: Px) -> ComputedData {
        match self {
            Self::Horizontal => ComputedData {
                width: main,
                height: cross,
            },
            Self::Vertical => ComputedData {
                width: cross,
                height: main,
            },
        }
    }

    fn position(self, main: Px, cross: Px) -> PxPosition {
        match self {
            Self::Horizontal => PxPosition::new(main, cross),
            Self::Vertical => PxPosition::new(cross, main),
        }
    }

    fn drag_delta(self, delta_x: f32, delta_y: f32) -> f32 {
        match self {
            Self::Horizontal => delta_x,
            Self::Vertical => delta_y,
        }
    }

    fn wheel_delta(self, delta_x: f32, delta_y: f32) -> (f32, bool) {
        match self {
            Self::Horizontal => {
                if delta_x.abs() >= 0.01 {
                    (delta_x, true)
                } else {
                    (delta_y, false)
                }
            }
            Self::Vertical => (delta_y, false),
        }
    }
}

#[derive(Clone)]
struct PagerLayout {
    axis: PagerAxis,
    cross_axis_alignment: CrossAxisAlignment,
    page_size: PagerPageSize,
    page_spacing: Px,
    content_padding: Px,
    page_count: usize,
    visible_pages: Vec<usize>,
    scroll_offset: Px,
    controller: State<PagerController>,
}

impl PartialEq for PagerLayout {
    fn eq(&self, other: &Self) -> bool {
        tessera_ui::LayoutPolicy::placement_eq(self, other)
    }
}

impl tessera_ui::LayoutPolicy for PagerLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        if self.page_count == 0 {
            return Ok(result.with_size(ComputedData::min_from_constraint(
                input.parent_constraint().as_ref(),
            )));
        }

        if children.len() != self.visible_pages.len() {
            return Err(MeasurementError::MeasureFnFailed(
                "Pager measured child count mismatch".into(),
            ));
        }

        let parent = input.parent_constraint();
        let main_dimension = match self.axis {
            PagerAxis::Horizontal => parent.width(),
            PagerAxis::Vertical => parent.height(),
        };
        let cross_dimension = match self.axis {
            PagerAxis::Horizontal => parent.height(),
            PagerAxis::Vertical => parent.width(),
        };

        let page_main =
            resolve_page_main_size(self.page_size, main_dimension, self.content_padding);
        let page_spacing = self.page_spacing;
        let padding = self.content_padding;
        let container_main = main_dimension.clamp(page_main + padding + padding);

        let cross_constraint =
            cross_dimension_for_alignment(cross_dimension, self.cross_axis_alignment);
        let child_constraint = match self.axis {
            PagerAxis::Horizontal => {
                Constraint::new(AxisConstraint::exact(page_main), cross_constraint)
            }
            PagerAxis::Vertical => {
                Constraint::new(cross_constraint, AxisConstraint::exact(page_main))
            }
        };

        let mut max_cross = Px::ZERO;
        let mut measured_children = Vec::with_capacity(children.len());
        for &child in &children {
            let measurement = child.measure(input, &child_constraint)?;
            max_cross = max_cross.max(self.axis.cross(measurement.size()));
            measured_children.push((child, measurement.size()));
        }
        let container_cross = cross_dimension.clamp(max_cross);

        let should_update_layout = self.controller.with(|controller| {
            let mut next = controller.clone();
            next.update_layout(page_main, page_spacing, self.page_count);
            next != *controller
        });
        if should_update_layout {
            self.controller.with_mut(|controller| {
                controller.update_layout(page_main, page_spacing, self.page_count);
            });
        }

        let scroll_offset = self.controller.with(|c| c.scroll_offset_px());
        let page_step = page_main + page_spacing;

        for (&child, &page_index) in children.iter().zip(self.visible_pages.iter()) {
            let measured = measured_children
                .iter()
                .find_map(|(measured_child, size)| (*measured_child == child).then_some(*size))
                .unwrap_or(ComputedData::ZERO);
            let cross_offset = compute_cross_offset(
                container_cross,
                self.axis.cross(measured),
                self.cross_axis_alignment,
            );
            let page_offset = padding + px_mul(page_step, page_index) + scroll_offset;
            let position = self.axis.position(page_offset, cross_offset);
            result.place_child(child, position);
        }

        Ok(result.with_size(self.axis.pack_size(container_main, container_cross)))
    }

    fn measure_eq(&self, other: &Self) -> bool {
        self.axis == other.axis
            && self.cross_axis_alignment == other.cross_axis_alignment
            && self.page_size == other.page_size
            && self.page_spacing == other.page_spacing
            && self.content_padding == other.content_padding
            && self.page_count == other.page_count
            && self.visible_pages == other.visible_pages
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other) && self.scroll_offset == other.scroll_offset
    }

    fn place(
        &self,
        input: &PlacementScope<'_>,
        _inner: &PlacementResult,
    ) -> Option<PlacementResult> {
        let mut result = LayoutResult::default();
        if self.page_count == 0 {
            return Some(result.into_placement_result());
        }

        let children = input.children();
        if children.len() != self.visible_pages.len() {
            return None;
        }

        let container_cross = self.axis.cross(input.size());
        let page_step = self
            .controller
            .with(|controller| controller.page_size + controller.page_spacing);
        let padding = self.content_padding;

        for (&child, &page_index) in children.iter().zip(self.visible_pages.iter()) {
            let measured = child.size();
            let cross_offset = compute_cross_offset(
                container_cross,
                self.axis.cross(measured),
                self.cross_axis_alignment,
            );
            let page_offset = padding + px_mul(page_step, page_index) + self.scroll_offset;
            let position = self.axis.position(page_offset, cross_offset);
            result.place_child(child, position);
        }

        Some(result.into_placement_result())
    }
}

impl tessera_ui::DrawModifierNode for PagerLayout {
    fn draw(
        &self,
        ctx: &mut tessera_ui::DrawModifierContext<'_, '_>,
        content: &mut dyn tessera_ui::DrawModifierContent,
    ) {
        let input = &mut *ctx.render_input;
        input.metadata_mut().set_clips_children(true);
        content.draw(input);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ZeroLayout;

impl tessera_ui::LayoutPolicy for ZeroLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        Ok(LayoutResult::new(ComputedData::min_from_constraint(
            input.parent_constraint().as_ref(),
        )))
    }
}

fn compute_visible_pages(current_page: usize, page_count: usize, beyond: usize) -> Vec<usize> {
    if page_count == 0 {
        return Vec::new();
    }
    let extra = beyond.saturating_add(1);
    let start = current_page.saturating_sub(extra);
    let end = (current_page + extra + 1).min(page_count);
    (start..end).collect()
}

fn resolve_page_main_size(
    page_size: PagerPageSize,
    main_dimension: AxisConstraint,
    padding: Px,
) -> Px {
    match page_size {
        PagerPageSize::Fill => {
            let max = main_dimension
                .resolve_max()
                .expect("Pager page size Fill requires a bounded main-axis constraint");
            (max - padding - padding).max(Px::ZERO)
        }
        PagerPageSize::Fixed(dp) => dp.into(),
    }
}

fn cross_dimension_for_alignment(
    cross_dimension: AxisConstraint,
    alignment: CrossAxisAlignment,
) -> AxisConstraint {
    match alignment {
        // Deviation from `cross_axis_child_constraint`: a page must fill the
        // cross axis even when the parent offers a loose interval, so `Stretch`
        // normalizes to the exact maximum instead of inheriting the interval.
        CrossAxisAlignment::Stretch => match cross_dimension.resolve_max() {
            Some(max) => AxisConstraint::exact(max),
            None => cross_dimension,
        },
        _ => cross_axis_child_constraint(cross_dimension, alignment),
    }
}

fn compute_cross_offset(container: Px, child: Px, alignment: CrossAxisAlignment) -> Px {
    match alignment {
        CrossAxisAlignment::Start | CrossAxisAlignment::Stretch => Px::ZERO,
        CrossAxisAlignment::Center => (container - child).max(Px::ZERO) / 2,
        CrossAxisAlignment::End => (container - child).max(Px::ZERO),
    }
}

struct PagerKeyboardModifierNode {
    controller: State<PagerController>,
    axis: PagerAxis,
    user_scroll_enabled: bool,
}

impl KeyboardInputModifierNode for PagerKeyboardModifierNode {
    fn on_keyboard_input(&self, mut input: KeyboardInput<'_>) {
        if !self.user_scroll_enabled
            || input.key_modifiers.control_key()
            || input.key_modifiers.alt_key()
            || input.key_modifiers.super_key()
        {
            return;
        }

        let mut handled = false;
        for event in input.keyboard_events.iter() {
            if event.state != winit::event::ElementState::Pressed {
                continue;
            }

            let Some(command) = pager_keyboard_command(self.axis, &event.logical_key) else {
                continue;
            };

            handled = run_pager_keyboard_command(self.controller, command);
            if handled {
                break;
            }
        }

        if handled {
            input.block_keyboard();
        }
    }
}

async fn pager_pointer_detector(
    mut scope: tessera_ui::PointerInputScope,
    controller: State<PagerController>,
    axis: PagerAxis,
    enabled: bool,
    snap_threshold: f32,
    scroll_smoothing: f32,
) {
    if !enabled {
        return;
    }
    let velocity_tracker = std::cell::RefCell::new(None::<ScrollVelocityTracker>);
    detect_drag_gestures(
        &mut scope,
        DragGestureConfig {
            axis: Some(match axis {
                PagerAxis::Horizontal => DragAxis::Horizontal,
                PagerAxis::Vertical => DragAxis::Vertical,
            }),
            ..Default::default()
        },
        |down| {
            *velocity_tracker.borrow_mut() = Some(ScrollVelocityTracker::new(
                down.change.timestamp,
                Duration::from_millis(90),
                Duration::from_millis(45),
            ));
            controller.with_mut(PagerController::start_drag);
        },
        |event, change, delta| {
            let main_delta = axis.drag_delta(delta.x, delta.y);
            let consumed =
                controller.with_mut(|controller| controller.apply_drag_delta(main_delta));
            let window_vec = match axis {
                PagerAxis::Horizontal => event
                    .local_to_window
                    .map_vector(PxPosition::from_f32_xy(consumed, 0.0)),
                PagerAxis::Vertical => event
                    .local_to_window
                    .map_vector(PxPosition::from_f32_xy(0.0, consumed)),
            };
            if let Some(tracker) = velocity_tracker.borrow_mut().as_mut() {
                tracker.push_delta(change.timestamp, window_vec.x, window_vec.y);
            }
        },
        |event, change| {
            let velocity = velocity_tracker
                .borrow_mut()
                .take()
                .and_then(|mut tracker| tracker.resolve(change.timestamp))
                .map(|v| {
                    let local = event
                        .local_to_window
                        .inverse_vector(PxPosition::from_f32_xy(v.x, v.y));
                    axis.drag_delta(local.x, local.y)
                })
                .unwrap_or(0.0);
            controller.with_mut(|controller| {
                controller.end_drag(velocity, snap_threshold, scroll_smoothing);
            });
        },
        || {
            *velocity_tracker.borrow_mut() = None;
            if controller.is_alive() && controller.with(PagerController::is_dragging) {
                controller.with_mut(|controller| {
                    controller.end_drag(0.0, snap_threshold, scroll_smoothing);
                });
            }
        },
    )
    .await;
}

fn apply_pager_input_modifiers(
    base: Modifier,
    controller: State<PagerController>,
    axis: PagerAxis,
    user_scroll_enabled: bool,
    snap_threshold: f32,
    scroll_smoothing: f32,
) -> Modifier {
    base.push_keyboard_input(PagerKeyboardModifierNode {
        controller,
        axis,
        user_scroll_enabled,
    })
    .pointer_input(
        (
            controller,
            axis,
            user_scroll_enabled,
            snap_threshold.to_bits(),
            scroll_smoothing.to_bits(),
        ),
        move |scope| {
            pager_pointer_detector(
                scope,
                controller,
                axis,
                user_scroll_enabled,
                snap_threshold,
                scroll_smoothing,
            )
        },
    )
    .pointer_input(
        (controller, axis, user_scroll_enabled),
        move |mut scope| async move {
            if !user_scroll_enabled {
                return;
            }
            detect_scroll_gestures(
                &mut scope,
                ScrollGestureConfig::default(),
                |event, change, scroll| {
                    if !event.is_pointer_inside() || scroll.source != ScrollEventSource::Wheel {
                        return;
                    }
                    let (dx, dy) = normalize_pager_scroll_delta(
                        scroll.delta_x,
                        scroll.delta_y,
                        Some(scroll.unit),
                        Some(scroll.source),
                    );
                    let (delta, used_x) = axis.wheel_delta(dx, dy);
                    if delta.abs() >= 0.01 {
                        let moved = controller.with_mut(|controller| {
                            controller.apply_wheel_delta(delta, Some(change.timestamp))
                        });
                        if moved {
                            if used_x {
                                scroll.delta_x = 0.0;
                            } else {
                                scroll.delta_y = 0.0;
                            }
                        }
                    }
                },
            )
            .await;
        },
    )
}

/// # horizontal_pager
///
/// Renders a horizontally swipeable pager that snaps between full-width pages.
///
/// ## Usage
///
/// Build onboarding flows, image carousels, or horizontally paged dashboards.
///
/// ## Parameters
///
/// - `args` — configures paging, spacing, and layout behavior through the
///   component's builder parameters.
/// - `page_content` — closure that renders each page by index.
///
/// ## Examples
///
/// ```
/// use tessera_components::pager::horizontal_pager;
/// use tessera_components::md3::text::text;
/// use tessera_ui::tessera;
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
///
/// #[tessera]
/// fn demo() {
///     material_theme()
///         .theme(|| MaterialTheme::default())
///         .child(move || {
///             horizontal_pager()
///                 .page_count(4)
///                 .initial_page(2)
///                 .page_content(|page| {
///                     text(format!("Page {page}"));
///                 });
///         });
/// }
///
/// ```
#[tessera]
pub fn horizontal_pager(
    modifier: Option<Modifier>,
    page_count: Option<usize>,
    initial_page: Option<usize>,
    page_size: Option<PagerPageSize>,
    page_spacing: Option<Dp>,
    content_padding: Option<Dp>,
    beyond_viewport_page_count: Option<usize>,
    cross_axis_alignment: Option<CrossAxisAlignment>,
    user_scroll_enabled: Option<bool>,
    snap_threshold: Option<f32>,
    scroll_smoothing: Option<f32>,
    page_content: Option<RenderSlotWith<usize>>,
    controller: Option<State<PagerController>>,
) {
    let page_count = page_count.unwrap_or(PagerConfig::default().page_count);
    let initial_page = initial_page.unwrap_or(PagerConfig::default().initial_page);
    let page_size = page_size.unwrap_or(PagerConfig::default().page_size);
    let page_spacing = page_spacing.unwrap_or(PagerConfig::default().page_spacing);
    let content_padding = content_padding.unwrap_or(PagerConfig::default().content_padding);
    let beyond_viewport_page_count =
        beyond_viewport_page_count.unwrap_or(PagerConfig::default().beyond_viewport_page_count);
    let cross_axis_alignment =
        cross_axis_alignment.unwrap_or(PagerConfig::default().cross_axis_alignment);
    let user_scroll_enabled =
        user_scroll_enabled.unwrap_or(PagerConfig::default().user_scroll_enabled);
    let pager_args = pager_config_from_params(PagerParams {
        modifier,
        page_count,
        initial_page,
        page_size,
        page_spacing,
        content_padding,
        beyond_viewport_page_count,
        cross_axis_alignment,
        user_scroll_enabled,
        snap_threshold,
        scroll_smoothing,
        page_content,
        controller,
    });
    let controller = match pager_args.controller {
        Some(value) => value,
        None => remember(|| PagerController::new(pager_args.initial_page)),
    };
    if controller.with(PagerController::has_pending_animation_frame) {
        let snap_threshold = pager_args.snap_threshold;
        let scroll_smoothing = pager_args.scroll_smoothing;
        launch_once(run_frames(controller, move |current, now| {
            current.tick(now, snap_threshold, scroll_smoothing)
        }));
    }
    pager_render(pager_args, controller, PagerAxis::Horizontal);
}

/// # vertical_pager
///
/// Renders a vertically swipeable pager that snaps between full-height pages.
///
/// ## Usage
///
/// Build vertically paged dashboards, step-by-step forms, or stacked galleries.
///
/// ## Parameters
///
/// - `args` — configures paging, spacing, and layout behavior through the
///   component's builder parameters.
/// - `page_content` — closure that renders each page by index.
///
/// ## Examples
///
/// ```
/// use tessera_components::pager::vertical_pager;
/// use tessera_components::md3::text::text;
/// use tessera_ui::tessera;
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
///
/// #[tessera]
/// fn demo() {
///     material_theme()
///         .theme(|| MaterialTheme::default())
///         .child(move || {
///             vertical_pager().page_count(2).page_content(|page| {
///                 text(format!("Page {page}"));
///             });
///         });
/// }
///
/// ```
#[tessera]
pub fn vertical_pager(
    modifier: Option<Modifier>,
    page_count: Option<usize>,
    initial_page: Option<usize>,
    page_size: Option<PagerPageSize>,
    page_spacing: Option<Dp>,
    content_padding: Option<Dp>,
    beyond_viewport_page_count: Option<usize>,
    cross_axis_alignment: Option<CrossAxisAlignment>,
    user_scroll_enabled: Option<bool>,
    snap_threshold: Option<f32>,
    scroll_smoothing: Option<f32>,
    page_content: Option<RenderSlotWith<usize>>,
    controller: Option<State<PagerController>>,
) {
    let page_count = page_count.unwrap_or(PagerConfig::default().page_count);
    let initial_page = initial_page.unwrap_or(PagerConfig::default().initial_page);
    let page_size = page_size.unwrap_or(PagerConfig::default().page_size);
    let page_spacing = page_spacing.unwrap_or(PagerConfig::default().page_spacing);
    let content_padding = content_padding.unwrap_or(PagerConfig::default().content_padding);
    let beyond_viewport_page_count =
        beyond_viewport_page_count.unwrap_or(PagerConfig::default().beyond_viewport_page_count);
    let cross_axis_alignment =
        cross_axis_alignment.unwrap_or(PagerConfig::default().cross_axis_alignment);
    let user_scroll_enabled =
        user_scroll_enabled.unwrap_or(PagerConfig::default().user_scroll_enabled);
    let pager_args = pager_config_from_params(PagerParams {
        modifier,
        page_count,
        initial_page,
        page_size,
        page_spacing,
        content_padding,
        beyond_viewport_page_count,
        cross_axis_alignment,
        user_scroll_enabled,
        snap_threshold,
        scroll_smoothing,
        page_content,
        controller,
    });
    let controller = match pager_args.controller {
        Some(value) => value,
        None => remember(|| PagerController::new(pager_args.initial_page)),
    };
    if controller.with(PagerController::has_pending_animation_frame) {
        let snap_threshold = pager_args.snap_threshold;
        let scroll_smoothing = pager_args.scroll_smoothing;
        launch_once(run_frames(controller, move |current, now| {
            current.tick(now, snap_threshold, scroll_smoothing)
        }));
    }
    pager_render(pager_args, controller, PagerAxis::Vertical);
}

#[tessera]
fn pager_render(args: PagerConfig, controller: State<PagerController>, axis: PagerAxis) {
    let page_content = args.page_content;
    let should_set_page_count = controller.with(|current| {
        let mut next = current.clone();
        next.set_page_count(args.page_count);
        next != *current
    });
    if should_set_page_count {
        controller.with_mut(|current| current.set_page_count(args.page_count));
    }

    let current_page = controller.with(|current| current.current_page());
    let visible_pages = compute_visible_pages(
        current_page,
        args.page_count,
        args.beyond_viewport_page_count,
    );

    if visible_pages.is_empty() {
        tessera_ui::layout::layout(ZeroLayout).modifier(args.modifier.clone());
        return;
    }

    let modifier = apply_pager_input_modifiers(
        args.modifier.clone().focusable().focus_properties(
            FocusProperties::new()
                .can_focus(args.user_scroll_enabled && args.page_count > 1)
                .can_request_focus(args.user_scroll_enabled && args.page_count > 1),
        ),
        controller,
        axis,
        args.user_scroll_enabled,
        args.snap_threshold,
        args.scroll_smoothing,
    );

    let policy = PagerLayout {
        axis,
        cross_axis_alignment: args.cross_axis_alignment,
        page_size: args.page_size,
        page_spacing: Px::from(args.page_spacing).max(Px::ZERO),
        content_padding: Px::from(args.content_padding).max(Px::ZERO),
        page_count: args.page_count,
        visible_pages: visible_pages.clone(),
        scroll_offset: controller.with(|current| current.scroll_offset_px()),
        controller,
    };
    tessera_ui::layout::layout(policy.clone())
        .modifier(modifier)
        .draw(policy)
        .child(move || {
            for page_index in visible_pages.iter().copied() {
                key(page_index, || {
                    if let Some(page_content) = page_content {
                        page_content.render(page_index);
                    } else {
                        tessera_ui::layout::layout(ZeroLayout);
                    }
                });
            }
        });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PagerKeyboardCommand {
    Previous,
    Next,
    First,
    Last,
}

fn pager_keyboard_command(
    axis: PagerAxis,
    logical_key: &winit::keyboard::Key,
) -> Option<PagerKeyboardCommand> {
    use winit::keyboard::{Key, NamedKey};

    match logical_key {
        Key::Named(NamedKey::Home) => Some(PagerKeyboardCommand::First),
        Key::Named(NamedKey::End) => Some(PagerKeyboardCommand::Last),
        Key::Named(NamedKey::PageUp) => Some(PagerKeyboardCommand::Previous),
        Key::Named(NamedKey::PageDown) => Some(PagerKeyboardCommand::Next),
        Key::Named(NamedKey::ArrowLeft) if axis == PagerAxis::Horizontal => {
            Some(PagerKeyboardCommand::Previous)
        }
        Key::Named(NamedKey::ArrowRight) if axis == PagerAxis::Horizontal => {
            Some(PagerKeyboardCommand::Next)
        }
        Key::Named(NamedKey::ArrowUp) if axis == PagerAxis::Vertical => {
            Some(PagerKeyboardCommand::Previous)
        }
        Key::Named(NamedKey::ArrowDown) if axis == PagerAxis::Vertical => {
            Some(PagerKeyboardCommand::Next)
        }
        _ => None,
    }
}

fn run_pager_keyboard_command(
    controller: State<PagerController>,
    command: PagerKeyboardCommand,
) -> bool {
    controller.with_mut(|controller| {
        if controller.page_count <= 1 {
            return false;
        }

        let target = match command {
            PagerKeyboardCommand::Previous => {
                if controller.current_page == 0 {
                    return false;
                }
                controller.current_page - 1
            }
            PagerKeyboardCommand::Next => {
                if controller.current_page + 1 >= controller.page_count {
                    return false;
                }
                controller.current_page + 1
            }
            PagerKeyboardCommand::First => {
                if controller.current_page == 0 {
                    return false;
                }
                0
            }
            PagerKeyboardCommand::Last => {
                let last_page = controller.page_count - 1;
                if controller.current_page == last_page {
                    return false;
                }
                last_page
            }
        };

        controller.scroll_to_page(target);
        true
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
    use tessera_ui::{Dp, Modifier, Px, PxPosition, State, remember, tessera, testing::UiTest};

    use crate::{
        boxed::boxed,
        column::column,
        md3::{
            modifier::ModifierExt as _, scrollable::ScrollableController, text::text,
            theme::material_theme,
        },
        spacer::spacer,
    };

    use super::{PagerController, horizontal_pager};

    #[derive(Clone, Copy, Default)]
    struct PagerHandles {
        pager: Option<State<PagerController>>,
        outer_scroll: Option<State<ScrollableController>>,
    }

    #[tessera]
    fn pager_page_card(page: usize) {
        boxed()
            .modifier(Modifier::new().fill_max_size().semantics(SemanticsArgs {
                test_tag: Some(format!("pager_page_{page}")),
                ..Default::default()
            }))
            .children(move || {
                text(format!("Page {page}"));
            });
    }

    #[tessera]
    fn nested_pager_fixture(probe: tessera_ui::testing::TestProbe<PagerHandles>) {
        let pager = remember(|| PagerController::new(0));
        let outer_scroll = remember(ScrollableController::new);
        probe.with_mut(|handles| {
            handles.pager = Some(pager);
            handles.outer_scroll = Some(outer_scroll);
        });
        material_theme().child(move || {
            column()
                .modifier(
                    Modifier::new()
                        .fill_max_size()
                        .vertical_scroll(outer_scroll),
                )
                .children(move || {
                    horizontal_pager()
                        .modifier(Modifier::new().size(Dp(300.0), Dp(200.0)))
                        .controller(pager)
                        .page_count(4)
                        .page_content(|page| {
                            pager_page_card(page);
                        });
                    spacer().modifier(Modifier::new().size(Dp(300.0), Dp(600.0)));
                });
        });
    }

    #[test]
    fn horizontal_pager_tracks_touch_1_to_1_and_allows_outer_vertical_scroll() {
        let probe = tessera_ui::testing::TestProbe::default();
        let mut session = UiTest::new()
            .viewport(300, 400)
            .scale_factor(1.0)
            .content(|| nested_pager_fixture(probe.clone()));
        session.frames(2);
        let handles = probe.get();
        let pager = handles.pager.expect("pager controller");
        let outer = handles.outer_scroll.expect("outer scroll controller");

        session.touch_start(1, PxPosition::from_f32_xy(200.0, 100.0));
        session.frames(1);
        session.touch_move(1, PxPosition::from_f32_xy(180.0, 100.0));
        session.frames(1);
        session.touch_move(1, PxPosition::from_f32_xy(140.0, 100.0));
        let snapshot = session.frames(1);
        let page0_x = snapshot.node("pager_page_0").bounds().x;
        assert!(
            page0_x <= Px(-40) && page0_x >= Px(-65),
            "touch drag must move 1:1 without 2x double-application: page0_x={page0_x:?}"
        );
        session.frames(6);
        session.touch_end(1);
        let next_snapshot = session.frames(2);
        assert!(
            next_snapshot.node("pager_page_0").bounds().x > page0_x,
            "pager must begin snapping immediately upon touch release without a 120ms stall"
        );
        session.frames(30);
        assert_eq!(pager.with(PagerController::current_page), 0);

        session.touch_start(2, PxPosition::from_f32_xy(150.0, 150.0));
        session.frames(1);
        session.touch_move(2, PxPosition::from_f32_xy(150.0, 50.0));
        session.frames(2);
        session.touch_end(2);
        session.frames(2);
        assert!(
            outer.with(|s| s.child_position().y) < -50.0,
            "vertical touch swipe over horizontal_pager must scroll enclosing vertical container"
        );
    }

    #[test]
    fn fast_short_flick_advances_pager_via_release_velocity() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        tessera_ui::dp::set_scale_factor(1.0);
        let mut controller = PagerController::new(0);
        controller.update_layout(Px(300), Px::ZERO, 3);
        controller.start_drag();
        controller.apply_drag_delta(-60.0);
        controller.end_drag(-900.0, 0.5, 0.12);

        let origin = crate::animation::test_instant(0);
        controller.tick(origin + Duration::from_millis(16), 0.5, 0.12);
        assert!(
            controller.scroll_offset < -65.0,
            "spring snap must inherit release velocity on frame 1: {}",
            controller.scroll_offset
        );
        for frame in 2..=60 {
            controller.tick(origin + Duration::from_millis(frame * 16), 0.5, 0.12);
        }
        assert_eq!(controller.current_page(), 1);
        assert_eq!(controller.scroll_offset_px(), Px(-300));
    }
}
