use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
};

use tessera_ui::{
    AxisConstraint, CallbackWith, ComputedData, Constraint, Dp, FocusDirection, ParentConstraint,
    Px, PxPosition, RenderSlotWith,
};

use crate::{
    alignment::CrossAxisAlignment,
    layout_flex::{cross_axis_child_constraint, px_from_i64},
};

pub(crate) const DEFAULT_AUTO_ESTIMATED_MAIN_DP: Dp = Dp(48.0);

pub(crate) fn ensure_positive_px(px: Px) -> Px {
    if px <= Px::ZERO { Px(1) } else { px }
}

pub(crate) fn default_auto_estimated_main_px() -> Px {
    ensure_positive_px(Px::from(DEFAULT_AUTO_ESTIMATED_MAIN_DP))
}

pub(crate) fn resolve_explicit_estimated_px(estimated: Option<Dp>) -> Option<Px> {
    estimated
        .filter(|dp| dp.0.is_finite() && *dp > Dp::ZERO)
        .map(|dp| ensure_positive_px(Px::from(dp)))
}

pub(crate) fn running_mean_px(sum: i64, count: usize) -> Option<Px> {
    if count == 0 {
        return None;
    }
    let count_i64 = count as i64;
    let clamped_sum = sum.max(0);
    let rounded = (clamped_sum + count_i64 / 2) / count_i64;
    Some(Px(rounded.clamp(1, i64::from(i32::MAX)) as i32))
}

pub(crate) fn should_update_auto_estimate(
    current: Px,
    candidate: Px,
    has_measurement: bool,
) -> bool {
    if !has_measurement {
        return true;
    }
    let threshold = (current.0 / 32).max(2);
    (candidate.0 - current.0).abs() >= threshold
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LazyAxis {
    #[default]
    Vertical,
    Horizontal,
}

impl LazyAxis {
    pub(crate) fn main(self, size: &ComputedData) -> Px {
        match self {
            Self::Vertical => size.height,
            Self::Horizontal => size.width,
        }
    }

    pub(crate) fn cross(self, size: &ComputedData) -> Px {
        match self {
            Self::Vertical => size.width,
            Self::Horizontal => size.height,
        }
    }

    pub(crate) fn pack_size(self, main: Px, cross: Px) -> ComputedData {
        match self {
            Self::Vertical => ComputedData {
                width: cross,
                height: main,
            },
            Self::Horizontal => ComputedData {
                width: main,
                height: cross,
            },
        }
    }

    pub(crate) fn position(self, main: Px, cross: Px) -> PxPosition {
        match self {
            Self::Vertical => PxPosition::new(cross, main),
            Self::Horizontal => PxPosition::new(main, cross),
        }
    }

    pub(crate) fn scroll_position(self, offset: Px) -> PxPosition {
        self.position(-offset, Px::ZERO)
    }

    pub(crate) fn scroll_offset(self, position: PxPosition) -> Px {
        let main = match self {
            Self::Vertical => position.y,
            Self::Horizontal => position.x,
        };
        Px((-main).max(0.0) as i32)
    }

    pub(crate) fn focus_forward(self, direction: FocusDirection) -> Option<bool> {
        match (self, direction) {
            (_, FocusDirection::Next | FocusDirection::Enter) => Some(true),
            (_, FocusDirection::Previous | FocusDirection::Exit) => Some(false),
            (Self::Vertical, FocusDirection::Down) => Some(true),
            (Self::Vertical, FocusDirection::Up) => Some(false),
            (Self::Horizontal, FocusDirection::Right) => Some(true),
            (Self::Horizontal, FocusDirection::Left) => Some(false),
            _ => None,
        }
    }

    pub(crate) fn child_constraint(
        self,
        cross: AxisConstraint,
        alignment: CrossAxisAlignment,
    ) -> Constraint {
        let cross = cross_axis_child_constraint(cross, alignment);
        match self {
            Self::Vertical => Constraint::new(cross, AxisConstraint::NONE),
            Self::Horizontal => Constraint::new(AxisConstraint::NONE, cross),
        }
    }

    pub(crate) fn cross_constraint(self, parent: ParentConstraint<'_>) -> AxisConstraint {
        match self {
            Self::Vertical => parent.width(),
            Self::Horizontal => parent.height(),
        }
    }

    pub(crate) fn constraint_max(self, parent: ParentConstraint<'_>) -> Option<Px> {
        match self {
            Self::Vertical => parent.height().resolve_max(),
            Self::Horizontal => parent.width().resolve_max(),
        }
    }
}

pub(crate) fn hash_key(key: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, PartialEq)]
pub(crate) struct LazyItemsSlot {
    pub(crate) count: usize,
    pub(crate) builder: RenderSlotWith<usize>,
    pub(crate) key_provider: Option<CallbackWith<usize, u64>>,
}

impl LazyItemsSlot {
    pub(crate) fn items(
        count: usize,
        builder: RenderSlotWith<usize>,
        key_provider: Option<CallbackWith<usize, u64>>,
    ) -> Self {
        Self {
            count,
            builder,
            key_provider,
        }
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct LazyItemsPlan {
    entries: Vec<(usize, LazyItemsSlot)>,
    total_count: usize,
}

impl LazyItemsPlan {
    pub(crate) fn new(slots: Vec<LazyItemsSlot>) -> Self {
        let mut total_count = 0;
        let entries = slots
            .into_iter()
            .filter(|slot| slot.count > 0)
            .map(|slot| {
                let start = total_count;
                total_count += slot.count;
                (start, slot)
            })
            .collect();
        Self {
            entries,
            total_count,
        }
    }

    pub(crate) fn total_count(&self) -> usize {
        self.total_count
    }

    pub(crate) fn resolve(&self, index: usize) -> Option<(&LazyItemsSlot, usize)> {
        let pos = self.entries.partition_point(|(start, _)| *start <= index);
        let (start, slot) = self.entries.get(pos.checked_sub(1)?)?;
        let offset = index - *start;
        (offset < slot.count).then_some((slot, offset))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MeasuredMain {
    pixels: Px,
    logical: f64,
}

impl MeasuredMain {
    pub(crate) fn new(pixels: Px, density: f64) -> Self {
        Self {
            pixels,
            logical: f64::from(pixels.0) / density,
        }
    }

    pub(crate) fn pixels(self) -> Px {
        self.pixels
    }

    pub(crate) fn rebase(&mut self, density: f64) {
        self.pixels = Px((self.logical * density) as i32);
    }
}

pub(crate) fn clamp_reported_main(
    total_main: Px,
    viewport_span: Px,
    constraint_max: Option<Px>,
    fallback_limit: Option<Px>,
) -> Px {
    let limit = match (constraint_max, fallback_limit) {
        (Some(constraint_max), Some(fallback_limit)) => constraint_max.min(fallback_limit),
        (Some(constraint_max), None) => constraint_max,
        (None, Some(fallback_limit)) => fallback_limit,
        (None, None) => viewport_span,
    };
    total_main.min(limit.max(Px::ZERO))
}

macro_rules! impl_lazy_builder {
    ($builder:ident, $content:ident) => {
        impl $builder {
            /// Append a single lazy item.
            pub fn item<F, Output>(&self, builder: F) -> Self
            where
                F: Fn() -> Output + 'static,
            {
                self.items(1, move |_| builder())
            }

            /// Append a single lazy item with a stable key.
            pub fn item_with_key<K, F, Output>(&self, key: K, builder: F) -> Self
            where
                K: Hash,
                F: Fn() -> Output + 'static,
            {
                let key = hash_key(key);
                self.append_content(move |content| {
                    content
                        .get_or_insert_with($content::default)
                        .push(LazySlot::items(
                            1,
                            RenderSlotWith::new(move |_| builder()),
                            Some(CallbackWith::new(move |_| key)),
                        ));
                })
            }

            /// Append a batch of indexed lazy items.
            pub fn items<F, Output>(&self, count: usize, builder: F) -> Self
            where
                F: Fn(usize) -> Output + 'static,
            {
                self.append_content(move |content| {
                    content
                        .get_or_insert_with($content::default)
                        .push(LazySlot::items(count, RenderSlotWith::new(builder), None));
                })
            }

            /// Append indexed lazy items with stable keys.
            pub fn items_with_key<K, KF, F, Output>(
                &self,
                count: usize,
                key_provider: KF,
                builder: F,
            ) -> Self
            where
                K: Hash,
                KF: Fn(usize) -> K + 'static,
                F: Fn(usize) -> Output + 'static,
            {
                self.append_content(move |content| {
                    content
                        .get_or_insert_with($content::default)
                        .push(LazySlot::items(
                            count,
                            RenderSlotWith::new(builder),
                            Some(CallbackWith::new(move |index| {
                                hash_key(key_provider(index))
                            })),
                        ));
                })
            }

            /// Append lazy items from an iterator, exposing index and element.
            pub fn items_from_iter<I, T, F, Output>(&self, iter: I, builder: F) -> Self
            where
                I: IntoIterator<Item = T>,
                T: 'static,
                F: Fn(usize, &T) -> Output + 'static,
            {
                let items: Vec<T> = iter.into_iter().collect();
                self.append_content(move |content| {
                    if !items.is_empty() {
                        content
                            .get_or_insert_with($content::default)
                            .push(LazySlot::items(
                                items.len(),
                                RenderSlotWith::new(move |index| builder(index, &items[index])),
                                None,
                            ));
                    }
                })
            }

            /// Append lazy items from an iterator with stable keys.
            pub fn items_from_iter_with_key<I, T, K, KF, F, Output>(
                &self,
                iter: I,
                key_provider: KF,
                builder: F,
            ) -> Self
            where
                I: IntoIterator<Item = T>,
                T: 'static,
                K: Hash,
                KF: Fn(usize, &T) -> K + 'static,
                F: Fn(usize, &T) -> Output + 'static,
            {
                let items: Arc<Vec<T>> = Arc::new(iter.into_iter().collect());
                self.append_content(move |content| {
                    if !items.is_empty() {
                        let keys = items.clone();
                        content
                            .get_or_insert_with($content::default)
                            .push(LazySlot::items(
                                items.len(),
                                RenderSlotWith::new(move |index| builder(index, &items[index])),
                                Some(CallbackWith::new(move |index| {
                                    hash_key(key_provider(index, &keys[index]))
                                })),
                            ));
                    }
                })
            }

            /// Append lazy items from an iterator when only the element is used.
            pub fn items_from_iter_values<I, T, F, Output>(&self, iter: I, builder: F) -> Self
            where
                I: IntoIterator<Item = T>,
                T: 'static,
                F: Fn(&T) -> Output + 'static,
            {
                self.items_from_iter(iter, move |_, item| builder(item))
            }
        }
    };
}

pub(crate) use impl_lazy_builder;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct ZeroLayout;

impl tessera_ui::LayoutPolicy for ZeroLayout {
    fn measure(
        &self,
        _input: &mut tessera_ui::layout::MeasureScope<'_>,
    ) -> Result<tessera_ui::LayoutResult, tessera_ui::MeasurementError> {
        Ok(tessera_ui::LayoutResult::new(
            tessera_ui::ComputedData::ZERO,
        ))
    }
}

#[derive(Default, Clone, PartialEq)]
pub(crate) struct FenwickTree {
    sums: Vec<i64>,
    counts: Vec<usize>,
    total_sum: i64,
    total_count: usize,
}

impl FenwickTree {
    pub(crate) fn resize(&mut self, len: usize) {
        self.sums.clear();
        self.sums.resize(len + 1, 0);
        self.counts.clear();
        self.counts.resize(len + 1, 0);
        self.total_sum = 0;
        self.total_count = 0;
    }

    pub(crate) fn set_measurement(&mut self, index: usize, previous: Option<Px>, actual: Px) {
        let prev_px = previous.map_or(0_i64, |px| i64::from(px.0));
        let next_px = i64::from(actual.0);
        let delta_sum = next_px - prev_px;
        let was_measured = previous.is_some();
        self.total_sum = self.total_sum.saturating_add(delta_sum);
        if !was_measured {
            self.total_count += 1;
        }
        if self.sums.is_empty() {
            return;
        }
        let mut i = index + 1;
        while i < self.sums.len() {
            self.sums[i] = self.sums[i].saturating_add(delta_sum);
            if !was_measured {
                self.counts[i] += 1;
            }
            i += i & (!i + 1);
        }
    }

    pub(crate) fn prefix(&self, count: usize) -> (i64, usize) {
        if self.sums.is_empty() || count == 0 {
            return (0, 0);
        }
        let max_len = self.sums.len().saturating_sub(1);
        if count >= max_len {
            return (self.total_sum, self.total_count);
        }
        let mut idx = count;
        let mut sum = 0_i64;
        let mut measured = 0_usize;
        while idx > 0 {
            sum = sum.saturating_add(self.sums[idx]);
            measured += self.counts[idx];
            idx &= idx - 1;
        }
        (sum, measured)
    }

    pub(crate) fn running_mean_px(&self) -> Option<Px> {
        running_mean_px(self.total_sum, self.total_count)
    }

    pub(crate) fn prefix_main_offset(
        &self,
        index: usize,
        total_len: usize,
        estimated: Px,
        spacing: Px,
    ) -> Px {
        if total_len == 0 {
            return Px::ZERO;
        }
        let clamped = index.min(total_len);
        let (measured_sum, measured_count) = self.prefix(clamped);
        let unmeasured = clamped.saturating_sub(measured_count) as i64;
        let spacing_contrib = i64::from(spacing.0).saturating_mul(clamped as i64);
        let estimated_contrib = i64::from(estimated.0).saturating_mul(unmeasured);
        px_from_i64(
            spacing_contrib
                .saturating_add(measured_sum)
                .saturating_add(estimated_contrib),
        )
    }

    pub(crate) fn total_main_size(&self, total_len: usize, estimated: Px, spacing: Px) -> Px {
        if total_len == 0 {
            return Px::ZERO;
        }
        let unmeasured = total_len.saturating_sub(self.total_count) as i64;
        let spacing_contrib =
            i64::from(spacing.0).saturating_mul(total_len.saturating_sub(1) as i64);
        let estimated_contrib = i64::from(estimated.0).saturating_mul(unmeasured);
        px_from_i64(
            spacing_contrib
                .saturating_add(self.total_sum)
                .saturating_add(estimated_contrib),
        )
    }
}
