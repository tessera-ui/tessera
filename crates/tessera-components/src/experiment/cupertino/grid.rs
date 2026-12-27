//! Grids that arrange views in rows and columns.
//!
//! ## Usage
//!
//! Show photos, app icons, or settings tiles in fixed, flexible, and adaptive columns.

use tessera_ui::{
    AxisConstraint, ComputedData, Constraint, Dp, LayoutPolicy, LayoutResult, MeasurementError,
    Modifier, Px, PxPosition, RenderSlot,
    layout::{MeasureScope, layout},
    tessera,
};

#[cfg(test)]
#[path = "grid_tests.rs"]
mod tests;

/// How one column specification of a [`grid`] is sized.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridItem {
    /// A single column of this exact width.
    Fixed(Dp),
    /// A single column sharing space left after fixed columns, clamped to `min..=max`.
    Flexible {
        /// Smallest width of the column.
        min: Dp,
        /// Largest width of the column.
        max: Dp,
    },
    /// Expands into as many columns at least `min` wide as fit in this track's share of space.
    Adaptive {
        /// Smallest width of each expanded column.
        min: Dp,
    },
}

impl GridItem {
    /// Creates a flexible column without width limits.
    pub fn flexible() -> Self {
        Self::Flexible {
            min: Dp::ZERO,
            max: Dp(f64::INFINITY),
        }
    }
}

#[derive(Clone, PartialEq)]
struct GridLayout {
    columns: Vec<GridItem>,
    spacing: Dp,
}

impl GridLayout {
    fn widths(&self, available: Px) -> Vec<Px> {
        if self.columns.is_empty() {
            return Vec::new();
        }
        let spacing = Px::from(self.spacing).max(Px::ZERO);
        let outer_gaps = spacing * (self.columns.len().saturating_sub(1) as i32);
        let mut resolved: Vec<Option<Px>> = self
            .columns
            .iter()
            .map(|column| match column {
                GridItem::Fixed(width) => Some(Px::from(*width).max(Px::ZERO)),
                GridItem::Flexible { .. } | GridItem::Adaptive { .. } => None,
            })
            .collect();
        let fixed_total: Px = resolved
            .iter()
            .flatten()
            .fold(Px::ZERO, |sum, width| sum + *width);
        let mut pool = (available - fixed_total - outer_gaps).0.max(0);

        loop {
            let unlocked = resolved.iter().filter(|entry| entry.is_none()).count();
            if unlocked == 0 {
                break;
            }
            let share = pool / unlocked as i32;
            let mut clamped_any = false;
            for (index, column) in self.columns.iter().enumerate() {
                if resolved[index].is_some() {
                    continue;
                }
                if let GridItem::Flexible { min, max } = column {
                    let min_px = Px::from(*min).0.max(0);
                    let max_px = if max.0.is_finite() {
                        Px::from(*max).0.max(min_px)
                    } else {
                        i32::MAX
                    };
                    if share < min_px {
                        resolved[index] = Some(Px(min_px));
                        pool = (pool - min_px).max(0);
                        clamped_any = true;
                    } else if share > max_px {
                        resolved[index] = Some(Px(max_px));
                        pool = (pool - max_px).max(0);
                        clamped_any = true;
                    }
                }
            }
            if !clamped_any {
                for slot in &mut resolved {
                    if slot.is_none() {
                        *slot = Some(Px(share));
                    }
                }
                break;
            }
        }

        let mut tracks = Vec::with_capacity(self.columns.len());
        for (column, budget) in self.columns.iter().zip(resolved) {
            let budget = budget.unwrap_or(Px::ZERO);
            match column {
                GridItem::Fixed(_) | GridItem::Flexible { .. } => {
                    tracks.push(budget);
                }
                GridItem::Adaptive { min } => {
                    let min_px = Px::from(*min).max(Px(1));
                    let count = ((budget + spacing).0 / (min_px + spacing).0).max(1);
                    let width = Px(((budget.0 - spacing.0 * (count - 1)) / count).max(0));
                    tracks.extend(std::iter::repeat_n(width, count as usize));
                }
            }
        }
        tracks
    }
}

impl LayoutPolicy for GridLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self.columns == other.columns && self.spacing == other.spacing
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        if self.columns.is_empty() {
            return Ok(LayoutResult::new(ComputedData {
                width: parent.width.clamp(Px::ZERO),
                height: parent.height.clamp(Px::ZERO),
            }));
        }

        let spacing = Px::from(self.spacing).max(Px::ZERO);
        let available = parent
            .width
            .resolve_max()
            .unwrap_or_else(|| Px::from(Dp(100.0 * self.columns.len() as f64)));
        let widths = self.widths(available);
        if widths.is_empty() {
            return Ok(LayoutResult::new(ComputedData {
                width: parent.width.clamp(Px::ZERO),
                height: parent.height.clamp(Px::ZERO),
            }));
        }

        let count = widths.len();
        let children = scope.children();
        let mut sizes = Vec::with_capacity(children.len());
        for (index, child) in children.iter().enumerate() {
            let width = widths[index % count];
            let size = child
                .measure(
                    scope,
                    &Constraint::new(
                        AxisConstraint::new(Px::ZERO, Some(width)),
                        AxisConstraint::new(Px::ZERO, None),
                    ),
                )?
                .size();
            sizes.push(size);
        }

        let row_heights: Vec<Px> = sizes
            .chunks(count)
            .map(|row| row.iter().map(|size| size.height).fold(Px::ZERO, Px::max))
            .collect();
        let width = widths.iter().fold(Px::ZERO, |sum, width| sum + *width)
            + spacing * (count.saturating_sub(1) as i32);
        let height = row_heights
            .iter()
            .fold(Px::ZERO, |sum, height| sum + *height)
            + spacing * (row_heights.len().saturating_sub(1) as i32);
        let mut result = LayoutResult::new(ComputedData {
            width: parent.width.clamp(width),
            height: parent.height.clamp(height),
        });

        let mut y = Px::ZERO;
        for (row, height) in row_heights.iter().enumerate() {
            let mut x = Px::ZERO;
            for (column, col_width) in widths.iter().copied().enumerate() {
                let index = row * count + column;
                let Some(child) = children.get(index) else {
                    break;
                };
                let size = sizes[index];
                let dx = Px((col_width - size.width).0.max(0) / 2);
                let dy = Px((*height - size.height).0.max(0) / 2);
                result.place_child(*child, PxPosition::new(x + dx, y + dy));
                x += col_width + spacing;
            }
            y += *height + spacing;
        }
        Ok(result)
    }
}

/// # grid
///
/// Arranges views in rows across fixed, flexible, and adaptive column specifications.
///
/// ## Usage
///
/// Show photos, icons, or tiles in a multi-column grid that adapts to available width.
///
/// ## Parameters
///
/// - `columns` — how columns are sized; [`GridItem::Adaptive`] tracks expand to fit as many
///   columns as their share of remaining width allows.
/// - `spacing` — space between rows and columns; defaults to `8 dp`.
/// - `modifier` — size and placement.
/// - `content` — child views, placed row by row and centered within each cell.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     grid::{GridItem, grid},
///     text::text,
/// };
/// use tessera_ui::Dp;
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
///
/// grid(vec![GridItem::Adaptive { min: Dp(80.0) }]).content(|| {
///     for name in ["Photos", "Music", "Books", "News"] {
///         text(name);
///     }
/// });
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn grid(
    columns: Vec<GridItem>,
    spacing: Option<Dp>,
    modifier: Option<Modifier>,
    content: Option<RenderSlot>,
) {
    layout(GridLayout {
        columns,
        spacing: spacing.unwrap_or(Dp(8.0)),
    })
    .modifier(modifier.unwrap_or_default())
    .child(move || {
        if let Some(content) = content {
            content.render();
        }
    });
}
