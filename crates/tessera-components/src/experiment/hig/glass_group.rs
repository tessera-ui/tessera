//! Fused liquid glass behind a row of controls.
//!
//! ## Usage
//!
//! Group toolbar buttons or segmented actions whose glass shapes blend together when close.

use std::{any::TypeId, cell::RefCell, rc::Rc};

use tessera_ui::{
    AxisConstraint, Color, ComputedData, Constraint, Dp, LayoutResult, MeasurementError, Modifier,
    ParentDataMap, ParentDataModifierNode, Px, PxPosition, RenderSlot,
    layout::{MeasureScope, layout},
    provide_context, remember, tessera, use_context,
};

use crate::pipelines::liquid_glass::{LiquidGlassCommand, LiquidGlassElement};

use super::{
    glass::{GlassAppearance, GlassMaterial, color_to_srgba},
    theme::HigTheme,
};

#[cfg(test)]
#[path = "glass_group_tests.rs"]
mod tests;

/// Marker context provided to direct children of a [`glass_group`] so nested `glass()` controls
/// participate in the shared fused SDF instead of emitting separate glass commands.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct GlassGroupContext;

/// Per-child configuration supplied by a `glass()` control inside a [`glass_group`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GlassGroupChildConfig {
    pub tint: Option<Color>,
    pub corner_radius: Option<Dp>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GlassGroupChildData(pub GlassGroupChildConfig);

impl ParentDataModifierNode for GlassGroupChildData {
    fn apply_parent_data(&self, data: &mut ParentDataMap) {
        data.insert(TypeId::of::<GlassGroupChildConfig>(), Box::new(self.0));
    }

    fn equivalent(&self, other: &dyn ParentDataModifierNode) -> bool {
        (other as &dyn std::any::Any)
            .downcast_ref::<Self>()
            .is_some_and(|other| self == other)
    }
}

/// # glass_group
///
/// Lays out its children in a row and renders one liquid glass shape behind each child, fusing
/// shapes that are closer than `spacing`.
///
/// ## Usage
///
/// Group toolbar buttons whose glass should merge as they approach one another.
///
/// ## Parameters
///
/// - `material` — Regular or Clear glass; defaults to [`GlassMaterial::Regular`].
/// - `appearance` — light or dark treatment; defaults to an enclosing [`HigTheme`] or light.
/// - `tint` — optional translucent surface tint blended into the fused glass face.
/// - `spacing` — distance below which neighbouring shapes fuse; defaults to `20.0` dp.
/// - `gap` — space between children; defaults to zero.
/// - `corner_radius` — element corner radius; defaults to a capsule.
/// - `modifier` — modifier chain applied to the group.
/// - `child` — the controls; each direct child gets its own glass shape.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::hig::{glass_group::glass_group, text::text};
/// use tessera_ui::{Dp, tessera};
///
/// #[tessera]
/// fn navigation_controls() {
///     glass_group().spacing(Dp(16.0)).gap(Dp(8.0)).child(|| {
///         text("Back");
///         text("Forward");
///     });
/// }
/// ```
#[tessera]
pub fn glass_group(
    material: Option<GlassMaterial>,
    appearance: Option<GlassAppearance>,
    tint: Option<Color>,
    spacing: Option<Dp>,
    gap: Option<Dp>,
    corner_radius: Option<Dp>,
    modifier: Option<Modifier>,
    child: Option<RenderSlot>,
) {
    let appearance = match appearance {
        Some(appearance) => appearance,
        None => match use_context::<HigTheme>() {
            Some(theme) => GlassAppearance::from(theme.get().appearance),
            None => GlassAppearance::Light,
        },
    };
    let cache = remember(|| Rc::new(RefCell::new(Vec::new()))).get();
    let policy = GlassGroupLayout {
        material: material.unwrap_or_default(),
        appearance,
        tint,
        spacing: spacing.unwrap_or(Dp(20.0)),
        gap: gap.unwrap_or(Dp(0.0)),
        corner_radius,
        rects: cache,
    };
    layout(policy.clone())
        .modifier(modifier.unwrap_or_default())
        .draw(policy)
        .child(move || {
            provide_context(GlassGroupContext, move || {
                if let Some(child) = child.as_ref() {
                    child.render();
                }
            });
        });
}

#[derive(Clone, Copy)]
struct MeasuredElement {
    rect: [f32; 4],
    config: Option<GlassGroupChildConfig>,
}

/// Child rectangles and optional per-child glass configs written during measurement.
type ChildRects = Rc<RefCell<Vec<MeasuredElement>>>;

#[derive(Clone)]
struct GlassGroupLayout {
    material: GlassMaterial,
    appearance: GlassAppearance,
    tint: Option<Color>,
    spacing: Dp,
    gap: Dp,
    corner_radius: Option<Dp>,
    rects: ChildRects,
}

impl PartialEq for GlassGroupLayout {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.rects, &other.rects)
            && self.material == other.material
            && self.appearance == other.appearance
            && self.tint == other.tint
            && self.spacing == other.spacing
            && self.gap == other.gap
            && self.corner_radius == other.corner_radius
    }
}

impl tessera_ui::LayoutPolicy for GlassGroupLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.rects, &other.rects) && self.gap == other.gap
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
    }

    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *input.parent_constraint().as_ref();
        let child_constraint = Constraint::new(
            AxisConstraint::new(Px(0), parent.width.resolve_max()),
            AxisConstraint::new(Px(0), parent.height.resolve_max()),
        );
        let gap = self.gap.to_pixels_f32();
        let children = input.children();
        let mut sizes = Vec::with_capacity(children.len());
        let mut configs = Vec::with_capacity(children.len());
        for &child in &children {
            sizes.push(child.measure(input, &child_constraint)?.size());
            configs.push(child.parent_data::<GlassGroupChildConfig>(input));
        }
        let height = sizes.iter().map(|size| size.height).max().unwrap_or(Px(0));
        let mut result = LayoutResult::default();
        let mut rects = Vec::with_capacity(children.len());
        let mut x = 0.0;
        for ((child, size), config) in children.into_iter().zip(sizes).zip(configs) {
            let y = (height - size.height).to_f32() * 0.5;
            result.place_child(child, PxPosition::from_f32_xy(x, y));
            rects.push(MeasuredElement {
                rect: [x, y, size.width.to_f32(), size.height.to_f32()],
                config,
            });
            x += size.width.to_f32() + gap;
        }
        let width = Px((x - gap).max(0.0).ceil() as i32);
        *self.rects.borrow_mut() = rects;
        Ok(result.with_size(ComputedData {
            width: parent.width.clamp(width),
            height: parent.height.clamp(height),
        }))
    }
}

#[cfg(test)]
thread_local! {
    static TEST_GLASS_COMMANDS: RefCell<Vec<LiquidGlassCommand>> = const { RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(super) fn record_glass_command(command: &LiquidGlassCommand) {
    TEST_GLASS_COMMANDS.with(|commands| commands.borrow_mut().push(command.clone()));
}

impl GlassGroupLayout {
    fn build_command(&self, scale: f32) -> LiquidGlassCommand {
        let measured = self.rects.borrow();
        let has_child_tint = measured
            .iter()
            .any(|entry| entry.config.and_then(|config| config.tint).is_some());
        let material = if has_child_tint {
            self.material.optics(self.appearance)
        } else {
            self.material.with_tint(self.appearance, self.tint)
        };
        let elements = measured
            .iter()
            .map(|entry| {
                let [x, y, width, height] = entry.rect;
                let (width, height) = (width / scale, height / scale);
                let tint = if has_child_tint {
                    entry
                        .config
                        .and_then(|config| config.tint)
                        .or(self.tint)
                        .map(color_to_srgba)
                        .unwrap_or([0.0; 4])
                } else {
                    [0.0; 4]
                };
                LiquidGlassElement {
                    x: x / scale,
                    y: y / scale,
                    width,
                    height,
                    radius: entry
                        .config
                        .and_then(|config| config.corner_radius)
                        .or(self.corner_radius)
                        .map_or(width.min(height) * 0.5, |radius| radius.0 as f32),
                    tint,
                }
            })
            .collect();
        LiquidGlassCommand {
            material,
            elements,
            smoothness: self.spacing.0 as f32,
            pixels_per_point: scale,
            opacity: 1.0,
            dark: self.appearance == GlassAppearance::Dark,
        }
    }
}

impl tessera_ui::DrawModifierNode for GlassGroupLayout {
    fn draw(
        &self,
        ctx: &mut tessera_ui::DrawModifierContext<'_, '_>,
        content: &mut dyn tessera_ui::DrawModifierContent,
    ) {
        let command = self.build_command(Dp(1.0).to_pixels_f32());
        #[cfg(test)]
        record_glass_command(&command);
        ctx.render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(command);
        content.draw(ctx.render_input);
    }
}
