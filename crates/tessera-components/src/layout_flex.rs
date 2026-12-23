//! Shared pure layout math for row and column.

use smallvec::SmallVec;
use tessera_ui::{AxisConstraint, Px, layout::LayoutChild};

const MAX_POOLED_CHILDREN_BUFS: usize = 8;
const MAX_POOLED_CHILDREN_CAP: usize = 1024;

thread_local! {
    static LAYOUT_CHILDREN_POOL: std::cell::RefCell<Vec<Vec<LayoutChild>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) struct PooledLayoutChildren(Vec<LayoutChild>);

impl PooledLayoutChildren {
    pub(crate) fn from_iter(iter: impl ExactSizeIterator<Item = LayoutChild>) -> Self {
        let len = iter.len();
        if len == 0 {
            return Self(Vec::new());
        }
        let mut buf = LAYOUT_CHILDREN_POOL
            .try_with(|pool| pool.borrow_mut().pop())
            .ok()
            .flatten()
            .unwrap_or_default();
        buf.clear();
        if buf.capacity() < len {
            buf.reserve(len);
        }
        buf.extend(iter);
        Self(buf)
    }
}

impl std::ops::Deref for PooledLayoutChildren {
    type Target = [LayoutChild];

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'a> IntoIterator for &'a PooledLayoutChildren {
    type Item = &'a LayoutChild;
    type IntoIter = std::slice::Iter<'a, LayoutChild>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl Drop for PooledLayoutChildren {
    fn drop(&mut self) {
        let mut buf = std::mem::take(&mut self.0);
        if buf.capacity() > 0 && buf.capacity() <= MAX_POOLED_CHILDREN_CAP {
            buf.clear();
            let _ = LAYOUT_CHILDREN_POOL.try_with(|pool| {
                let mut pool = pool.borrow_mut();
                if pool.len() < MAX_POOLED_CHILDREN_BUFS {
                    pool.push(buf);
                }
            });
        }
    }
}

use crate::alignment::{CrossAxisAlignment, MainAxisAlignment};

pub(crate) fn cross_axis_child_constraint(
    container_cross: AxisConstraint,
    alignment: CrossAxisAlignment,
) -> AxisConstraint {
    match alignment {
        CrossAxisAlignment::Stretch => container_cross,
        _ => container_cross.without_min(),
    }
}
pub(crate) fn classify_children(
    child_weights: &[f32],
) -> (SmallVec<[usize; 8]>, SmallVec<[usize; 8]>, f32) {
    let mut weighted_indices = SmallVec::new();
    let mut unweighted_indices = SmallVec::new();
    let mut total_weight = 0.0;
    for (i, &weight) in child_weights.iter().enumerate() {
        if weight > 0.0 {
            weighted_indices.push(i);
            total_weight += weight;
        } else {
            unweighted_indices.push(i);
        }
    }
    (weighted_indices, unweighted_indices, total_weight)
}

pub(crate) fn main_axis_offsets(
    container: Px,
    children_total: Px,
    alignment: MainAxisAlignment,
    child_count: usize,
) -> (f32, f32) {
    let available_space = (container.0 - children_total.0).max(0) as f32;
    alignment_offsets(available_space, child_count, alignment)
}

pub(crate) fn cross_axis_offset(
    child_cross: Px,
    container_cross: Px,
    alignment: CrossAxisAlignment,
) -> f32 {
    match alignment {
        CrossAxisAlignment::Start | CrossAxisAlignment::Stretch => 0.0,
        CrossAxisAlignment::Center => (container_cross.0 - child_cross.0).max(0) as f32 / 2.0,
        CrossAxisAlignment::End => (container_cross.0 - child_cross.0).max(0) as f32,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod drawing_tests;

pub(crate) fn px_mul(px: Px, times: usize) -> Px {
    if times == 0 {
        return Px::ZERO;
    }
    px_from_i64(px.0 as i64 * times as i64)
}

pub(crate) fn px_from_i64(value: i64) -> Px {
    if value > i64::from(i32::MAX) {
        Px(i32::MAX)
    } else if value < i64::from(i32::MIN) {
        Px(i32::MIN)
    } else {
        Px(value as i32)
    }
}

pub(crate) fn alignment_offsets(
    available_space: f32,
    count: usize,
    alignment: MainAxisAlignment,
) -> (f32, f32) {
    match alignment {
        MainAxisAlignment::Start => (0.0, 0.0),
        MainAxisAlignment::Center => (available_space / 2.0, 0.0),
        MainAxisAlignment::End => (available_space, 0.0),
        MainAxisAlignment::SpaceEvenly => {
            if count > 0 {
                let s = available_space / (count as f32 + 1.0);
                (s, s)
            } else {
                (0.0, 0.0)
            }
        }
        MainAxisAlignment::SpaceBetween => {
            if count > 1 {
                (0.0, available_space / (count as f32 - 1.0))
            } else if count == 1 {
                (available_space / 2.0, 0.0)
            } else {
                (0.0, 0.0)
            }
        }
        MainAxisAlignment::SpaceAround => {
            if count > 0 {
                let s = available_space / (count as f32);
                (s / 2.0, s)
            } else {
                (0.0, 0.0)
            }
        }
    }
}
