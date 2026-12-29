//! Virtualized list components for displaying long scrolling feeds.
//!
//! ## Usage
//!
//! Use `lazy_column` or `lazy_row` to efficiently display large datasets.
use std::{
    collections::BTreeMap,
    hash::Hash,
    ops::{Deref, Range},
    rc::Rc,
    sync::Arc,
};

use tessera_ui::{
    AxisConstraint, CallbackWith, Constraint, Dp, FocusDirection, FocusScopeNode, LayoutResult,
    MeasurementError, Modifier, Px, PxPosition, RenderSlotWith, State, key,
    layout::{MeasureScope, PlacementResult, PlacementScope, Stack, layout},
    modifier::FocusModifierExt as _,
    remember, remember_with_key, tessera,
};

use crate::{
    alignment::CrossAxisAlignment,
    layout_flex::px_mul,
    lazy_shared::{
        FenwickTree, LazyAxis, LazyItemsSlot, MeasuredMain, ZeroLayout, clamp_reported_main,
        default_auto_estimated_main_px, hash_key, resolve_explicit_estimated_px,
        should_update_auto_estimate,
    },
    md3::scrollable::{LazyScrollWindow, ScrollBarBehavior, ScrollableController, scrollable},
};

const DEFAULT_VIEWPORT_ITEMS: usize = 8;

/// Persistent state for lazy list components.
///
/// Retain it with [`retain`] or [`retain_with_key`] to keep scroll position
/// and item sizes across remounts.
///
/// [`retain`]: tessera_ui::retain
/// [`retain_with_key`]: tessera_ui::retain_with_key
///
/// # Examples
///
/// ```
/// use tessera_components::md3::{lazy_list::{LazyListController, lazy_column}, text::text};
/// use tessera_ui::{retain_with_key, tessera};
///
/// #[tessera]
/// fn scrollable_page(page_id: String) {
///     // Persists across navigation.
///     let controller = retain_with_key(page_id.clone(), LazyListController::new);
///     lazy_column().controller(controller).items(100, |i| {
///         text(format!("Item {i}"));
///     });
/// }
/// ```
pub struct LazyListController {
    scroll: ScrollableController,
    cache: LazyListCache,
    pending_position: Option<PxPosition>,
    pending_item: Option<ItemScrollRequest>,
    viewport: Option<State<ScrollableController>>,
    geometry: Option<ListScrollGeometry>,
    composed: BTreeMap<usize, u64>,
    focused_item: Option<usize>,
    retains_composition: bool,
    window_signal: Option<State<u64>>,
}

struct ListAttachment {
    controller: State<LazyListController>,
    viewport: State<ScrollableController>,
}

impl Drop for ListAttachment {
    fn drop(&mut self) {
        if self.controller.is_alive()
            && self
                .controller
                .with(|controller| controller.viewport == Some(self.viewport))
        {
            self.controller.with_mut(|controller| {
                controller.composed.clear();
                controller.focused_item = None;
                controller.retains_composition = false;
                controller.viewport = None;
                controller.geometry = None;
                controller.window_signal = None;
            });
            if self.viewport.is_alive() {
                self.viewport
                    .with_mut(|viewport| viewport.set_lazy_window(None));
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ItemScrollRequest {
    index: usize,
    offset: Dp,
    position: Option<PxPosition>,
}

#[derive(Clone, Copy, PartialEq)]
struct ListScrollGeometry {
    axis: LazyAxis,
    estimated_main: Px,
    spacing: Px,
    padding: Px,
}

impl Default for LazyListController {
    fn default() -> Self {
        Self::new()
    }
}

impl LazyListController {
    /// Creates an unscrolled controller.
    pub fn new() -> Self {
        Self {
            scroll: ScrollableController::new(),
            cache: LazyListCache::default(),
            pending_position: None,
            pending_item: None,
            viewport: None,
            geometry: None,
            composed: BTreeMap::new(),
            focused_item: None,
            retains_composition: false,
            window_signal: None,
        }
    }

    fn notify_window_changed(&self) {
        if let Some(signal) = self.window_signal.filter(State::is_alive) {
            signal.with_mut(|v| *v = v.wrapping_add(1));
        }
    }

    /// Returns a reference to the underlying scroll controller.
    pub fn scroll_controller(&self) -> &ScrollableController {
        &self.scroll
    }

    /// Returns a mutable reference to the underlying scroll controller.
    pub fn scroll_controller_mut(&mut self) -> &mut ScrollableController {
        self.notify_window_changed();
        &mut self.scroll
    }

    /// Scrolls to content offsets from the start of each axis, in logical
    /// pixels.
    ///
    /// The request is applied once when the list next builds. Subsequent wheel
    /// and drag input continues from that position.
    pub fn scroll_to(&mut self, x: Dp, y: Dp) {
        let position = PxPosition::new(-Dp(x.0.max(0.0)).to_px(), -Dp(y.0.max(0.0)).to_px());
        self.scroll.set_scroll_position(position);
        let had_pending_item = self.pending_item.take().is_some();
        if let Some(viewport) = self.viewport.filter(State::is_alive) {
            viewport.with_mut(|viewport| viewport.set_scroll_position(position));
            self.pending_position = None;
            if had_pending_item {
                self.notify_window_changed();
            }
        } else {
            self.pending_position = Some(position);
            self.notify_window_changed();
        }
    }

    /// Reveals an item at an offset from the viewport start.
    ///
    /// Unmeasured items before it use the estimate. Out-of-range requests are
    /// ignored.
    ///
    /// # Panics
    ///
    /// Panics if `offset` is not finite.
    pub fn scroll_to_item(&mut self, index: usize, offset: Dp) {
        assert!(offset.0.is_finite(), "item offset must be finite");
        let mut request = ItemScrollRequest {
            index,
            offset,
            position: None,
        };
        if let Some(geometry) = self.geometry {
            if index >= self.cache.total_items {
                return;
            }
            let main = (self
                .cache
                .offset_for(index, geometry.estimated_main, geometry.spacing)
                + geometry.padding
                - Px::from(offset))
            .max(Px::ZERO);
            let position = geometry.axis.scroll_position(main);
            self.scroll.set_scroll_position(position);
            if let Some(viewport) = self.viewport.filter(State::is_alive) {
                viewport.with_mut(|viewport| viewport.set_scroll_position(position));
            }
            request.position = Some(position);
        }
        self.pending_position = None;
        self.pending_item = Some(request);
        self.notify_window_changed();
    }
}

fn restore_scroll_position(
    controller: State<LazyListController>,
    viewport: State<ScrollableController>,
) {
    let density = tessera_ui::dp::scale_factor();
    if controller.with_untracked(|controller| controller.cache.density != density) {
        controller.with_mut(|controller| {
            let ratio = controller.scroll.update_density(density);
            if let Some(position) = &mut controller.pending_position {
                position.x = (f64::from(position.x) * ratio) as f32;
                position.y = (f64::from(position.y) * ratio) as f32;
            }
            if let Some(position) = controller
                .pending_item
                .as_mut()
                .and_then(|request| request.position.as_mut())
            {
                position.x = (f64::from(position.x) * ratio) as f32;
                position.y = (f64::from(position.y) * ratio) as f32;
            }
        });
    }
    if viewport.with_untracked(|viewport| viewport.density_differs(density)) {
        viewport.with_mut(|viewport| {
            viewport.update_density(density);
        });
    }
    let (request, saved) = controller.with_untracked(|controller| {
        (
            controller.pending_position,
            controller.scroll.child_position(),
        )
    });
    if request.is_some() {
        controller.with_mut(|controller| controller.pending_position = None);
    }
    let restore =
        saved != PxPosition::ZERO && !viewport.with_untracked(|viewport| viewport.is_positioned());
    if let Some(position) = request.or_else(|| restore.then_some(saved)) {
        viewport.with_mut(|viewport| viewport.set_scroll_position(position));
    }
}

/// Accumulated lazy-list item declarations carried by the builder.
#[derive(Clone, Default, PartialEq)]
pub struct LazyListContent {
    slots: Vec<LazySlot>,
}

impl LazyListContent {
    fn push(&mut self, slot: LazySlot) {
        self.slots.push(slot);
    }
}

/// # lazy_column
///
/// A vertically scrolling list that only renders items visible in the viewport.
/// Remeasurement keeps the first visible item anchored.
///
/// ## Usage
///
/// Display a long, vertical list of items without incurring the performance
/// cost of rendering every item at once.
///
/// ## Parameters
///
/// - `modifier` — optional modifier for the scroll container.
/// - `cross_axis_alignment` — how items align along the cross axis.
/// - `item_spacing` — gap between successive items.
/// - `overscan` — number of extra items instantiated before and after the
///   viewport.
/// - `estimated_item_size` — estimated main-axis size used before real
///   measurements exist.
/// - `content_padding` — symmetric padding around the lazy list content.
/// - `max_viewport_main` — optional maximum viewport length, also limiting
///   initial item construction before the viewport is measured.
/// - `scroll_smoothing` — fraction of the remaining distance kept per 60Hz
///   frame while animating a scroll step; defaults to the scrollable default.
/// - `scrollbar_behavior` — scrollbar visibility; visible by default.
/// - `controller` — optional external controller for scroll position and cache.
/// - `viewport_controller` — optional shared controller for the actual scroll
///   viewport.
/// - `keep_composed_items` — retain visited item state until this list
///   unmounts; hidden items are unplaced, except the active focused item kept
///   for reveal.
/// - item declarations are appended through builder methods like `item`,
///   `items`, and `sticky_header`.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::{lazy_list::lazy_column, text::text};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn demo() {
///     lazy_column().items(1000, |i| {
///         let text_content = format!("Item #{i}");
///         text(text_content);
///     });
/// }
/// ```
#[tessera]
pub fn lazy_column(
    modifier: Option<Modifier>,
    cross_axis_alignment: Option<CrossAxisAlignment>,
    item_spacing: Option<Dp>,
    overscan: Option<usize>,
    estimated_item_size: Option<Dp>,
    content_padding: Option<Dp>,
    max_viewport_main: Option<Px>,
    scroll_smoothing: Option<f32>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    controller: Option<State<LazyListController>>,
    viewport_controller: Option<State<ScrollableController>>,
    keep_composed_items: Option<bool>,
    #[prop(skip_setter)] content: Option<LazyListContent>,
) {
    let content = content.unwrap_or_default();
    let controller = match controller {
        Some(value) => value,
        None => remember(LazyListController::new),
    };
    let scroll_controller = if let Some(controller) = viewport_controller {
        controller
    } else {
        remember(ScrollableController::default)
    };
    let args = LazyListSlotsArgs {
        modifier: modifier.unwrap_or_default(),
        cross_axis_alignment: cross_axis_alignment.unwrap_or_default(),
        item_spacing: item_spacing.unwrap_or(Dp(0.0)),
        overscan: overscan.unwrap_or(0),
        estimated_item_size,
        content_padding: content_padding.unwrap_or(Dp(0.0)),
        max_viewport_main,
        scroll_smoothing: scroll_smoothing
            .unwrap_or(crate::md3::scrollable::DEFAULT_SCROLL_SMOOTHING),
        scrollbar_behavior: scrollbar_behavior.unwrap_or_default(),
        controller,
        scroll_controller,
        keep_composed_items: keep_composed_items.unwrap_or(false),
        slots: content.slots,
    };
    let parameters = remember(|| args.clone());
    if parameters.with(|parameters| parameters != &args) {
        parameters.set(args);
    }
    lazy_column_slots(parameters);
}

#[derive(Clone, PartialEq)]
struct LazyListSlotsArgs {
    modifier: Modifier,
    cross_axis_alignment: CrossAxisAlignment,
    item_spacing: Dp,
    overscan: usize,
    estimated_item_size: Option<Dp>,
    content_padding: Dp,
    max_viewport_main: Option<Px>,
    scroll_smoothing: f32,
    scrollbar_behavior: ScrollBarBehavior,
    controller: State<LazyListController>,
    scroll_controller: State<ScrollableController>,
    keep_composed_items: bool,
    slots: Vec<LazySlot>,
}

#[tessera]
fn lazy_column_slots(parameters: State<LazyListSlotsArgs>) {
    let args = parameters.get();
    // The viewport controller is recreated whenever the list is remounted,
    // while the list controller retains the last scroll position. Restore
    // that position once, before the viewport has been positioned;
    // comparing every frame would overwrite a newer wheel or drag offset
    // with the previous frame's value.
    let scroll_controller = args.scroll_controller;

    scrollable()
        .modifier(args.modifier)
        .vertical(true)
        .horizontal(false)
        .apply_child_offset(false)
        .scroll_smoothing(args.scroll_smoothing)
        .scrollbar_behavior(args.scrollbar_behavior)
        .controller(scroll_controller)
        .child(move || {
            let args = parameters.get();
            let scroll_controller = args.scroll_controller;
            let item_spacing = Px::from(args.item_spacing).max(Px::ZERO);
            let estimated_item_main = resolve_explicit_estimated_px(args.estimated_item_size);
            let padding_main = Px::from(args.content_padding).max(Px::ZERO);
            let padding_cross = Px::from(args.content_padding).max(Px::ZERO);
            lazy_list_view()
                .axis(LazyAxis::Vertical)
                .cross_axis_alignment(args.cross_axis_alignment)
                .item_spacing(item_spacing)
                .estimated_item_main_optional(estimated_item_main)
                .overscan(args.overscan)
                .padding_main(padding_main)
                .padding_cross(padding_cross)
                .slots(SharedSlots(Rc::from(args.slots.clone())))
                .controller(args.controller)
                .scroll_controller(scroll_controller)
                .keep_composed_items(args.keep_composed_items)
                .max_viewport_main_optional(args.max_viewport_main);
        });
}

/// # lazy_row
///
/// A horizontally scrolling list that only renders items visible in the
/// viewport.
///
/// ## Usage
///
/// Display a long, horizontal list of items, such as a gallery or a set of
/// chips.
///
/// ## Parameters
///
/// - `modifier` — optional modifier for the scroll container.
/// - `cross_axis_alignment` — how items align along the cross axis.
/// - `item_spacing` — gap between successive items.
/// - `overscan` — number of extra items instantiated before and after the
///   viewport.
/// - `estimated_item_size` — estimated main-axis size used before real
///   measurements exist.
/// - `content_padding` — symmetric padding around the lazy list content.
/// - `max_viewport_main` — optional maximum viewport length, also limiting
///   initial item construction before the viewport is measured.
/// - `scroll_smoothing` — fraction of the remaining distance kept per 60Hz
///   frame while animating a scroll step; defaults to the scrollable default.
/// - `scrollbar_behavior` — scrollbar visibility; visible by default.
/// - `controller` — optional external controller for scroll position and cache.
/// - `viewport_controller` — optional shared controller for the actual scroll
///   viewport.
/// - `keep_composed_items` — retain visited item state until this list
///   unmounts; hidden items are unplaced, except the active focused item kept
///   for reveal.
/// - item declarations are appended through builder methods like `item`,
///   `items`, and `sticky_header`.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::{lazy_list::lazy_row, text::text};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn demo() {
///     lazy_row().items(100, |i| {
///         let text_content = format!("Item {i}");
///         text(text_content);
///     });
/// }
/// ```
#[tessera]
pub fn lazy_row(
    modifier: Option<Modifier>,
    cross_axis_alignment: Option<CrossAxisAlignment>,
    item_spacing: Option<Dp>,
    overscan: Option<usize>,
    estimated_item_size: Option<Dp>,
    content_padding: Option<Dp>,
    max_viewport_main: Option<Px>,
    scroll_smoothing: Option<f32>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    controller: Option<State<LazyListController>>,
    viewport_controller: Option<State<ScrollableController>>,
    keep_composed_items: Option<bool>,
    #[prop(skip_setter)] content: Option<LazyListContent>,
) {
    let content = content.unwrap_or_default();
    let controller = match controller {
        Some(value) => value,
        None => remember(LazyListController::new),
    };
    let scroll_controller = if let Some(controller) = viewport_controller {
        controller
    } else {
        remember(ScrollableController::default)
    };
    let args = LazyListSlotsArgs {
        modifier: modifier.unwrap_or_default(),
        cross_axis_alignment: cross_axis_alignment.unwrap_or_default(),
        item_spacing: item_spacing.unwrap_or(Dp(0.0)),
        overscan: overscan.unwrap_or(0),
        estimated_item_size,
        content_padding: content_padding.unwrap_or(Dp(0.0)),
        max_viewport_main,
        scroll_smoothing: scroll_smoothing
            .unwrap_or(crate::md3::scrollable::DEFAULT_SCROLL_SMOOTHING),
        scrollbar_behavior: scrollbar_behavior.unwrap_or_default(),
        controller,
        scroll_controller,
        keep_composed_items: keep_composed_items.unwrap_or(false),
        slots: content.slots,
    };
    let parameters = remember(|| args.clone());
    if parameters.with(|parameters| parameters != &args) {
        parameters.set(args);
    }
    lazy_row_slots(parameters);
}

macro_rules! impl_lazy_list_builder {
    ($builder:ident) => {
        impl $builder {
            /// Append indexed items with stable keys and a shared render slot.
            pub fn items_with_key_shared<K, KF>(
                &self,
                count: usize,
                key_provider: KF,
                builder: impl Into<RenderSlotWith<usize>> + 'static,
            ) -> Self
            where
                K: Hash,
                KF: Fn(usize) -> K + 'static,
            {
                self.append_content(move |content| {
                    let slot = {
                        let builder = builder.into();
                        LazySlot::Items(LazyItemsSlot {
                            count,
                            builder,
                            key_provider: Some(CallbackWith::new(move |index| {
                                hash_key(key_provider(index))
                            })),
                        })
                    };
                    content
                        .get_or_insert_with(LazyListContent::default)
                        .push(slot);
                })
            }

            /// Append a sticky header item.
            pub fn sticky_header<F, Output>(&self, builder: F) -> Self
            where
                F: Fn() -> Output + 'static,
            {
                self.append_content(move |content| {
                    let slot = LazySlot::sticky(
                        RenderSlotWith::new(move |_| {
                            builder();
                        }),
                        None,
                    );
                    content
                        .get_or_insert_with(LazyListContent::default)
                        .push(slot);
                })
            }

            /// Append a sticky header item with a stable key.
            pub fn sticky_header_with_key<K, F, Output>(&self, key: K, builder: F) -> Self
            where
                K: Hash,
                F: Fn() -> Output + 'static,
            {
                let key = hash_key(key);
                self.append_content(move |content| {
                    let slot = LazySlot::sticky(
                        RenderSlotWith::new(move |_| {
                            builder();
                        }),
                        Some(key),
                    );
                    content
                        .get_or_insert_with(LazyListContent::default)
                        .push(slot);
                })
            }

            /// Append a sticky header with a stable key and a shared render slot.
            pub fn sticky_header_with_key_shared<K>(
                &self,
                key: K,
                builder: impl Into<RenderSlotWith<usize>> + 'static,
            ) -> Self
            where
                K: Hash,
            {
                let key_hash = Some(hash_key(key));
                self.append_content(move |content| {
                    let slot = {
                        let builder = builder.into();
                        LazySlot::Sticky(LazyStickySlot { builder, key_hash })
                    };
                    content
                        .get_or_insert_with(LazyListContent::default)
                        .push(slot);
                })
            }
        }
    };
}

impl_lazy_list_builder!(LazyColumnBuilder);
impl_lazy_list_builder!(LazyRowBuilder);
crate::lazy_shared::impl_lazy_builder!(LazyColumnBuilder, LazyListContent);
crate::lazy_shared::impl_lazy_builder!(LazyRowBuilder, LazyListContent);

#[tessera]
fn lazy_row_slots(parameters: State<LazyListSlotsArgs>) {
    let args = parameters.get();
    // The viewport controller is recreated whenever the list is remounted,
    // while the list controller retains the last scroll position. Restore
    // that position once, before the viewport has been positioned;
    // comparing every frame would overwrite a newer wheel or drag offset
    // with the previous frame's value.
    let scroll_controller = args.scroll_controller;

    scrollable()
        .modifier(args.modifier)
        .vertical(false)
        .horizontal(true)
        .apply_child_offset(false)
        .scroll_smoothing(args.scroll_smoothing)
        .scrollbar_behavior(args.scrollbar_behavior)
        .controller(scroll_controller)
        .child(move || {
            let args = parameters.get();
            let scroll_controller = args.scroll_controller;
            let item_spacing = Px::from(args.item_spacing).max(Px::ZERO);
            let estimated_item_main = resolve_explicit_estimated_px(args.estimated_item_size);
            let padding_main = Px::from(args.content_padding).max(Px::ZERO);
            let padding_cross = Px::from(args.content_padding).max(Px::ZERO);
            lazy_list_view()
                .axis(LazyAxis::Horizontal)
                .cross_axis_alignment(args.cross_axis_alignment)
                .item_spacing(item_spacing)
                .estimated_item_main_optional(estimated_item_main)
                .overscan(args.overscan)
                .padding_main(padding_main)
                .padding_cross(padding_cross)
                .slots(SharedSlots(Rc::from(args.slots.clone())))
                .controller(args.controller)
                .scroll_controller(scroll_controller)
                .keep_composed_items(args.keep_composed_items)
                .max_viewport_main_optional(args.max_viewport_main);
        });
}

#[tessera]
fn lazy_list_view(
    axis: Option<LazyAxis>,
    cross_axis_alignment: Option<CrossAxisAlignment>,
    item_spacing: Option<Px>,
    estimated_item_main: Option<Px>,
    overscan: Option<usize>,
    max_viewport_main: Option<Px>,
    padding_main: Option<Px>,
    padding_cross: Option<Px>,
    controller: Option<State<LazyListController>>,
    slots: Option<SharedSlots>,
    scroll_controller: Option<State<ScrollableController>>,
    keep_composed_items: Option<bool>,
) {
    let keep_composed_items = keep_composed_items.unwrap_or(false);
    let axis = axis.unwrap_or_default();
    let cross_axis_alignment = cross_axis_alignment.unwrap_or_default();
    let item_spacing = item_spacing.unwrap_or(Px::ZERO);
    let explicit_estimated_main = estimated_item_main.filter(|px| *px > Px::ZERO);
    let overscan = overscan.unwrap_or(0);
    let padding_main = padding_main.unwrap_or(Px::ZERO);
    let padding_cross = padding_cross.unwrap_or(Px::ZERO);
    let slots = slots.unwrap_or_default();
    let controller = controller.expect("lazy_list_view requires controller");
    let scroll_controller = scroll_controller.expect("lazy_list_view requires scroll_controller");
    let _attachment = remember_with_key((controller, scroll_controller), || ListAttachment {
        controller,
        viewport: scroll_controller,
    });
    let window_signal = remember(|| 0_u64);
    let _ = window_signal.get();
    restore_scroll_position(controller, scroll_controller);
    let current_pos = scroll_controller.with_untracked(|sc| sc.child_position());
    let should_sync_position =
        controller.with_untracked(|c| c.scroll.child_position() != current_pos);
    if should_sync_position {
        controller.with_mut(|c| c.scroll.set_scroll_position(current_pos));
    }
    let cached_window = remember(|| Option::<CachedVisibleWindow>::None);
    let total_count = slots.iter().map(LazySlot::item_count).sum();

    let scale = tessera_ui::dp::scale_factor();
    let (count_changed, cache_config_changed, clear_composed) = controller.with_untracked(|c| {
        (
            c.cache.total_items != total_count,
            c.cache.total_items != total_count
                || c.cache.explicit_estimated_main != explicit_estimated_main
                || c.cache.density != scale
                || c.cache.estimated_main <= Px::ZERO,
            !keep_composed_items && (!c.composed.is_empty() || c.focused_item.is_some()),
        )
    });
    let retained_keys = if count_changed {
        let plan = LazySlotPlan::new(slots.0.to_vec());
        controller
            .with_untracked(|c| c.cache.measured_key_entries())
            .into_iter()
            .filter_map(|(index, key_hash)| {
                if index >= total_count {
                    return None;
                }
                let next_key = plan.key_hash(index)?;
                (next_key == key_hash).then_some((index, key_hash))
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    if cache_config_changed || clear_composed {
        controller.with_mut(|c| {
            if cache_config_changed {
                if count_changed {
                    c.cache.configure_estimated(
                        total_count,
                        explicit_estimated_main,
                        Some(&retained_keys),
                    );
                } else {
                    c.cache
                        .configure_estimated(total_count, explicit_estimated_main, None);
                }
            }
            if clear_composed {
                c.composed.clear();
                c.focused_item = None;
            }
        });
    }
    let estimated_item_main = controller.with_untracked(|c| c.cache.effective_estimated_main());
    let geometry = ListScrollGeometry {
        axis,
        estimated_main: estimated_item_main,
        spacing: item_spacing,
        padding: padding_main,
    };
    let (meta_changed, request) = controller.with_untracked(|c| {
        (
            c.viewport != Some(scroll_controller)
                || c.geometry != Some(geometry)
                || c.retains_composition != keep_composed_items
                || c.window_signal != Some(window_signal),
            c.pending_item,
        )
    });
    if meta_changed {
        controller.with_mut(|c| {
            c.viewport = Some(scroll_controller);
            c.geometry = Some(geometry);
            c.retains_composition = keep_composed_items;
            c.window_signal = Some(window_signal);
        });
    }
    if let Some(mut request) = request {
        if request.index >= total_count {
            controller.with_mut(|controller| controller.pending_item = None);
        } else {
            let main = controller.with_untracked(|controller| {
                controller
                    .cache
                    .offset_for(request.index, estimated_item_main, item_spacing)
            }) + padding_main
                - Px::from(request.offset);
            let desired = axis.scroll_position(main.max(Px::ZERO));
            if let Some(previous) = request.position {
                let delta = desired - previous;
                if delta != PxPosition::ZERO {
                    scroll_controller.with_mut(|scroll| scroll.translate_scroll_position(delta));
                }
            } else {
                scroll_controller.with_mut(|scroll| scroll.set_scroll_position(desired));
            }
            request.position = Some(desired);
            controller.with_mut(|controller| controller.pending_item = Some(request));
        }
    }
    let (scroll_pos, visible_size, child_size) = scroll_controller
        .with_untracked(|s| (s.child_position(), s.visible_size(), s.child_size()));
    let scroll_offset = axis.scroll_offset(scroll_pos);
    let viewport_span =
        resolve_viewport_span(axis.main(&visible_size), estimated_item_main, item_spacing);
    let viewport_span = max_viewport_main
        .map(|limit| viewport_span.min(limit.max(Px::ZERO)))
        .unwrap_or(viewport_span);
    let viewport_span = (viewport_span - (padding_main * 2)).max(Px::ZERO);
    let total_main =
        controller.with_untracked(|c| c.cache.total_main_size(estimated_item_main, item_spacing));
    let total_main_with_padding = total_main + padding_main + padding_main;
    let visible_cross = axis.cross(&visible_size);
    // Only the main axis affects lazy-list scroll extents. Cross-axis size is
    // finalized during measurement (with real child sizes), so keep the
    // existing cross value here to avoid view/measure override oscillation.
    let current_child_cross = axis.cross(&child_size);
    let estimated_cross = if current_child_cross > Px::ZERO {
        current_child_cross
    } else {
        visible_cross
    };
    let scroll_child_size = axis.pack_size(total_main_with_padding, estimated_cross);
    if child_size != scroll_child_size {
        scroll_controller.with_mut(|c| c.override_child_size(scroll_child_size));
    }

    let (cache_version, pending_index, focused_index) = controller.with_untracked(|c| {
        (
            c.cache.version,
            c.pending_item.map(|request| request.index),
            c.focused_item,
        )
    });
    let fast_reused = if !keep_composed_items && pending_index.is_none() && focused_index.is_none()
    {
        cached_window.with(|cached| {
            cached
                .as_ref()
                .filter(|window| {
                    window.cache_version == cache_version
                        && window.viewport_span == viewport_span
                        && window.overscan == overscan
                        && window.estimated_item_main == estimated_item_main
                        && window.item_spacing == item_spacing
                        && scroll_offset >= window.valid_scroll_min
                        && scroll_offset < window.valid_scroll_max
                        && window.slots == slots
                })
                .map(|window| {
                    (
                        window.range.clone(),
                        window.children.clone(),
                        window.visible_item_indices.clone(),
                        window.composed_item_indices.clone(),
                        window.sticky_indices.clone(),
                    )
                })
        })
    } else {
        None
    };

    let (visible_range, valid_scroll_bounds, reused) = if let Some((
        range,
        children,
        visible_item_indices,
        composed_item_indices,
        sticky_indices,
    )) = fast_reused
    {
        (
            range,
            (Px::ZERO, Px::ZERO),
            Some((
                children,
                visible_item_indices,
                composed_item_indices,
                sticky_indices,
            )),
        )
    } else {
        let (visible_range, bounds) = controller.with_untracked(|c| {
            compute_visible_range_with_bounds(
                &c.cache,
                total_count,
                scroll_offset,
                viewport_span,
                overscan,
                estimated_item_main,
                item_spacing,
            )
        });
        let reused = if !keep_composed_items && pending_index.is_none() && focused_index.is_none() {
            cached_window.with(|cached| {
                cached
                    .as_ref()
                    .filter(|window| window.range == visible_range && window.slots == slots)
                    .map(|window| {
                        (
                            window.children.clone(),
                            window.visible_item_indices.clone(),
                            window.composed_item_indices.clone(),
                            window.sticky_indices.clone(),
                        )
                    })
            })
        } else {
            None
        };
        (visible_range, bounds, reused)
    };

    let (children, visible_item_indices, composed_item_indices, sticky_indices) =
        if let Some(reused) = reused {
            reused
        } else {
            let plan = LazySlotPlan::new(slots.0.to_vec());
            let mut visible_children =
                compute_visible_children_for_range(&plan, visible_range.clone());

            let invalid_focus = controller.with_untracked(|controller| {
                controller.focused_item.is_some_and(|index| {
                    plan.visible_child(index).is_none_or(|child| {
                        controller.composed.get(&index) != Some(&child.key_hash)
                    })
                })
            });
            if invalid_focus {
                controller.with_mut(|controller| controller.focused_item = None);
            }
            for index in controller
                .with_untracked(|controller| {
                    [
                        controller.pending_item.map(|request| request.index),
                        controller.focused_item,
                    ]
                })
                .into_iter()
                .flatten()
            {
                if !visible_children
                    .children
                    .iter()
                    .any(|child| child.item_index == index)
                    && let Some(child) = plan.visible_child(index)
                {
                    visible_children.children.push(child);
                }
            }
            visible_children
                .children
                .sort_unstable_by_key(|child| child.item_index);
            if visible_children.children.is_empty() {
                if controller.with_untracked(|controller| {
                    !controller.composed.is_empty() || controller.focused_item.is_some()
                }) {
                    controller.with_mut(|controller| {
                        controller.composed.clear();
                        controller.focused_item = None;
                    });
                }
                if cached_window.with(|cached| cached.is_some()) {
                    cached_window.set(None);
                }
                tessera_ui::layout::layout(ZeroLayout);
                return;
            }

            let visible_indices: Vec<usize> = visible_children
                .children
                .iter()
                .map(|visible| visible.item_index)
                .collect();
            let visible_item_indices = SharedIndices(Rc::from(visible_indices));
            let sticky_indices = SharedIndices(Rc::from(plan.sticky_indices()));

            let mut children = if keep_composed_items {
                let mut history =
                    controller.with_untracked(|controller| controller.composed.clone());
                history.retain(|index, key| {
                    plan.visible_child(*index)
                        .is_some_and(|child| child.key_hash == *key)
                });
                for child in &visible_children.children {
                    history.insert(child.item_index, child.key_hash);
                }
                if controller.with_untracked(|controller| controller.composed != history) {
                    controller.with_mut(|controller| controller.composed = history.clone());
                }
                history
                    .keys()
                    .filter_map(|index| plan.visible_child(*index))
                    .collect::<Vec<_>>()
            } else {
                visible_children.children
            };
            // Sticky items overlap scrolling content and must own the upper paint and
            // hit-test order.
            let composed_item_indices = if !sticky_indices.is_empty() {
                children
                    .sort_by_key(|child| sticky_indices.binary_search(&child.item_index).is_ok());
                SharedIndices(Rc::from(
                    children
                        .iter()
                        .map(|child| child.item_index)
                        .collect::<Vec<_>>(),
                ))
            } else if keep_composed_items {
                SharedIndices(Rc::from(
                    children
                        .iter()
                        .map(|child| child.item_index)
                        .collect::<Vec<_>>(),
                ))
            } else {
                visible_item_indices.clone()
            };
            let children = VisibleChildren(Rc::from(children));
            if !keep_composed_items && pending_index.is_none() && focused_index.is_none() {
                cached_window.set(Some(CachedVisibleWindow {
                    range: visible_range.clone(),
                    slots,
                    valid_scroll_min: valid_scroll_bounds.0,
                    valid_scroll_max: valid_scroll_bounds.1,
                    viewport_span,
                    overscan,
                    estimated_item_main,
                    item_spacing,
                    cache_version,
                    children: children.clone(),
                    visible_item_indices: visible_item_indices.clone(),
                    composed_item_indices: composed_item_indices.clone(),
                    sticky_indices: sticky_indices.clone(),
                }));
            }
            (
                children,
                visible_item_indices,
                composed_item_indices,
                sticky_indices,
            )
        };
    let composed_item_keys = SharedKeys(Rc::from(
        children
            .0
            .iter()
            .map(|child| child.key_hash)
            .collect::<Vec<_>>(),
    ));

    let next_focus = LazyListFocusArgs {
        axis,
        controller,
        scroll_controller,
        total_count,
        total_main,
        viewport_span,
        visible_range,
        estimated_item_main,
        item_spacing,
    };
    let focus_args = remember(|| next_focus.clone());
    if focus_args.with(|args| args != &next_focus) {
        focus_args.set(next_focus);
    }
    let next_lazy_window = if !keep_composed_items
        && pending_index.is_none()
        && focused_index.is_none()
        && let Some((vmin, vmax)) = cached_window.with_untracked(|cached| {
            cached
                .as_ref()
                .map(|w| (w.valid_scroll_min, w.valid_scroll_max))
        }) {
        LazyScrollWindow {
            signal: window_signal,
            vertical: axis == LazyAxis::Vertical,
            valid_min: vmin,
            valid_max: vmax,
        }
    } else {
        LazyScrollWindow {
            signal: window_signal,
            vertical: axis == LazyAxis::Vertical,
            valid_min: Px::MAX,
            valid_max: Px(i32::MIN),
        }
    };
    if scroll_controller.with_untracked(|sc| sc.lazy_window_differs(next_lazy_window)) {
        scroll_controller.with_mut(|sc| sc.set_lazy_window(Some(next_lazy_window)));
    }
    let viewport_limit = viewport_span + padding_main + padding_main;
    lazy_list_layout_node(
        LazyListLayout {
            axis,
            cross_axis_alignment,
            item_spacing,
            estimated_item_main,
            max_viewport_main,
            padding_main,
            padding_cross,
            viewport_limit,
            cache_version: controller.with_untracked(|c| c.cache.version),
            visible_item_indices,
            composed_item_indices,
            composed_item_keys,
            sticky_indices,
            controller,
            scroll_controller,
        },
        focus_args,
        children,
        controller,
        keep_composed_items,
    );
}

#[derive(Clone, PartialEq)]
struct LazyScrollOffsetLayout {
    axis: LazyAxis,
    scroll_controller: State<ScrollableController>,
    apply_scroll_offset: bool,
}

impl tessera_ui::LayoutPolicy for LazyScrollOffsetLayout {
    fn measure(
        &self,
        input: &mut MeasureScope<'_>,
    ) -> Result<tessera_ui::LayoutResult, tessera_ui::MeasurementError> {
        let mut result = tessera_ui::LayoutResult::default();
        let children = input.children();
        let Some(&child) = children.first() else {
            return Ok(result);
        };
        let parent_constraint = input.parent_constraint();
        let constraint = Constraint::new(parent_constraint.width(), parent_constraint.height());
        let child_size = child.measure(input, &constraint)?.size();
        let position = if self.apply_scroll_offset {
            let scroll_offset = input.placement(|| {
                self.axis.scroll_offset(
                    self.scroll_controller
                        .with(|controller| controller.child_position()),
                )
            });
            self.axis.position(-scroll_offset, Px::ZERO)
        } else {
            PxPosition::ZERO
        };
        result.place_child(child, position);
        Ok(result.with_size(child_size))
    }

    fn measure_eq(&self, other: &Self) -> bool {
        self.axis == other.axis
            && self.scroll_controller == other.scroll_controller
            && self.apply_scroll_offset == other.apply_scroll_offset
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
    }

    fn place(
        &self,
        input: &PlacementScope<'_>,
        _inner: &PlacementResult,
    ) -> Option<PlacementResult> {
        let mut result = LayoutResult::with_capacity(tessera_ui::ComputedData::ZERO, 1);
        let Some(child) = input.children_iter().next() else {
            return Some(result.into_placement_result());
        };
        let position = if self.apply_scroll_offset {
            let scroll_offset = self.axis.scroll_offset(
                self.scroll_controller
                    .with(|controller| controller.child_position()),
            );
            self.axis.position(-scroll_offset, Px::ZERO)
        } else {
            PxPosition::ZERO
        };
        result.place_child(child, position);
        Some(result.into_placement_result())
    }
}

#[tessera]
fn lazy_list_layout_node(
    policy: LazyListLayout,
    focus_args: State<LazyListFocusArgs>,
    children: VisibleChildren,
    controller: State<LazyListController>,
    keep_composed_items: bool,
) {
    let focus_modifier = Modifier::new().focus_beyond_bounds_handler(move |direction| {
        lazy_list_focus_beyond_bounds(focus_args, direction)
    });
    let offset_policy = LazyScrollOffsetLayout {
        axis: policy.axis,
        scroll_controller: policy.scroll_controller,
        apply_scroll_offset: policy.sticky_indices.is_empty(),
    };
    tessera_ui::layout::layout(offset_policy)
        .modifier(focus_modifier)
        .child(move || {
            let policy = policy.clone();
            let children = children.clone();
            tessera_ui::layout::layout(policy).child(move || {
                lazy_list_items(children.clone(), controller, keep_composed_items);
            });
        });
}

#[derive(Clone)]
struct SharedIndices(Rc<[usize]>);

impl PartialEq for SharedIndices {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl Deref for SharedIndices {
    type Target = [usize];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone)]
struct SharedKeys(Rc<[u64]>);

impl PartialEq for SharedKeys {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl Deref for SharedKeys {
    type Target = [u64];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone)]
struct VisibleChildren(Rc<[VisibleChild]>);

impl PartialEq for VisibleChildren {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

#[derive(Clone, Default)]
struct SharedSlots(Rc<[LazySlot]>);

impl PartialEq for SharedSlots {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl Deref for SharedSlots {
    type Target = [LazySlot];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

struct CachedVisibleWindow {
    range: Range<usize>,
    slots: SharedSlots,
    valid_scroll_min: Px,
    valid_scroll_max: Px,
    viewport_span: Px,
    overscan: usize,
    estimated_item_main: Px,
    item_spacing: Px,
    cache_version: u64,
    children: VisibleChildren,
    visible_item_indices: SharedIndices,
    composed_item_indices: SharedIndices,
    sticky_indices: SharedIndices,
}

#[tessera]
fn lazy_list_items(
    children: VisibleChildren,
    controller: State<LazyListController>,
    keep_composed_items: bool,
) {
    if keep_composed_items {
        for child in children.0.iter() {
            let child = child.clone();
            key(child.key_hash, || {
                retained_lazy_item(
                    child.item_index,
                    child.local_index,
                    child.builder,
                    controller,
                    true,
                );
            });
        }
    } else {
        for child in children.0.iter() {
            let local_index = child.local_index;
            let builder = child.builder;
            key(child.key_hash, || {
                lazy_item_slot(local_index, builder);
            });
        }
    }
}

#[tessera]
fn lazy_item_slot(local_index: usize, builder: RenderSlotWith<usize>) {
    layout(Stack).child(move || {
        builder.render(local_index);
    });
}

#[derive(Clone, PartialEq)]
struct LazyListLayout {
    axis: LazyAxis,
    cross_axis_alignment: CrossAxisAlignment,
    item_spacing: Px,
    estimated_item_main: Px,
    max_viewport_main: Option<Px>,
    padding_main: Px,
    padding_cross: Px,
    viewport_limit: Px,
    cache_version: u64,
    visible_item_indices: SharedIndices,
    composed_item_indices: SharedIndices,
    composed_item_keys: SharedKeys,
    sticky_indices: SharedIndices,
    controller: State<LazyListController>,
    scroll_controller: State<ScrollableController>,
}

impl tessera_ui::LayoutPolicy for LazyListLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        if children.len() != self.composed_item_indices.len() {
            return Err(MeasurementError::MeasureFnFailed(
                "Lazy list measured child count mismatch".into(),
            ));
        }

        let mut measured_children: Vec<_> = self
            .composed_item_indices
            .iter()
            .copied()
            .zip(self.composed_item_keys.iter().copied())
            .zip(children.iter().copied())
            .filter(|((index, _), _)| self.visible_item_indices.binary_search(index).is_ok())
            .map(|((index, key_hash), child)| (index, key_hash, child))
            .collect();
        measured_children.sort_unstable_by_key(|(item_index, _, _)| *item_index);

        let mut child_constraint = self.axis.child_constraint(
            self.axis.cross_constraint(input.parent_constraint()),
            self.cross_axis_alignment,
        );
        apply_cross_padding(&mut child_constraint, self.axis, self.padding_cross);
        let mut measured_entries = Vec::with_capacity(self.visible_item_indices.len());
        let mut inner_cross = Px::ZERO;
        for (item_index, key_hash, child) in &measured_children {
            let child_size = child.measure(input, &child_constraint)?;
            let child_size = child_size.size();
            let measured_main = self.axis.main(&child_size);
            inner_cross = inner_cross.max(self.axis.cross(&child_size));
            measured_entries.push((*item_index, *key_hash, *child, child_size, measured_main));
        }

        let cross_limit = match self.axis {
            LazyAxis::Vertical => child_constraint.width.resolve_max(),
            LazyAxis::Horizontal => child_constraint.height.resolve_max(),
        };
        // Collapsed viewports can wrap text into misleading main-axis sizes.
        let has_cache_updates = cross_limit.is_none_or(|size| size > Px::ZERO)
            && self.controller.with_untracked(|c| {
                measured_entries
                    .iter()
                    .any(|(item_index, key_hash, _, _, measured_main)| {
                        c.cache.measurement(*item_index) != Some(*measured_main)
                            || c.cache.measured_key(*item_index) != Some(*key_hash)
                    })
            });
        if has_cache_updates {
            let scroll_offset = self.axis.scroll_offset(
                self.scroll_controller
                    .with(|controller| controller.child_position()),
            );
            let anchor_delta = self.controller.with_mut(|c| {
                let prev_estimated = c.cache.effective_estimated_main();
                let mut anchor_index =
                    c.pending_item
                        .map(|request| request.index)
                        .unwrap_or_else(|| {
                            c.cache.index_for_offset(
                                (scroll_offset - self.padding_main).max(Px::ZERO),
                                prev_estimated,
                                self.item_spacing,
                            )
                        });
                let first_start =
                    c.cache
                        .offset_for(anchor_index, prev_estimated, self.item_spacing)
                        + self.padding_main;
                let next_start =
                    c.cache
                        .offset_for(anchor_index + 1, prev_estimated, self.item_spacing)
                        + self.padding_main;
                // A mostly hidden large item must not displace the next visible
                // item start once either item has real measured geometry.
                if c.pending_item.is_none()
                    && first_start < scroll_offset
                    && anchor_index + 1 < c.cache.total_items
                    && next_start < scroll_offset + self.viewport_limit
                    && (c.cache.measurement(anchor_index).is_some()
                        || c.cache.measurement(anchor_index + 1).is_some())
                {
                    anchor_index += 1;
                }
                let anchor_offset = (c.pending_item.is_some()
                    || anchor_index > 0
                    || c.cache.measurement(anchor_index).is_some())
                .then(|| {
                    c.cache
                        .offset_for(anchor_index, prev_estimated, self.item_spacing)
                });
                let prev_version = c.cache.version;
                for (item_index, key_hash, _, _, measured_main) in &measured_entries {
                    c.cache.record_measurement(
                        *item_index,
                        *key_hash,
                        *measured_main,
                        prev_estimated,
                    );
                }
                c.cache.refresh_auto_estimate();
                let next_estimated = c.cache.effective_estimated_main();
                if let Some(geometry) = &mut c.geometry {
                    geometry.estimated_main = next_estimated;
                }
                if c.cache.version != prev_version {
                    c.notify_window_changed();
                }
                anchor_offset.map_or(Px::ZERO, |previous| {
                    c.cache
                        .offset_for(anchor_index, next_estimated, self.item_spacing)
                        - previous
                })
            });
            if anchor_delta != Px::ZERO {
                self.scroll_controller.with_mut(|controller| {
                    controller.translate_scroll_position(self.axis.scroll_position(anchor_delta));
                });
            }
        }

        if self.controller.with_untracked(|controller| {
            controller.pending_item.is_some_and(|request| {
                measured_entries
                    .iter()
                    .any(|(index, _, _, _, _)| *index == request.index)
            })
        }) {
            self.controller.with_mut(|controller| {
                controller.pending_item = None;
                controller.notify_window_changed();
            });
        }
        let scroll_offset = if self.sticky_indices.is_empty() {
            Px::ZERO
        } else {
            input.placement(|| {
                self.axis.scroll_offset(
                    self.scroll_controller
                        .with(|controller| controller.child_position()),
                )
            })
        };

        let (item_offsets, total_main, resolved_estimated) = self.controller.with_untracked(|c| {
            let resolved_estimated = c.cache.effective_estimated_main();
            let item_offsets = measured_entries
                .iter()
                .map(|(item_index, _, _, _, _)| {
                    c.cache
                        .offset_for(*item_index, resolved_estimated, self.item_spacing)
                })
                .collect::<Vec<_>>();
            let total_main = c
                .cache
                .total_main_size(resolved_estimated, self.item_spacing);
            (item_offsets, total_main, resolved_estimated)
        });
        let mut placements = Vec::with_capacity(measured_entries.len());
        for ((item_index, _, child_id, child_size, _), offset_main) in
            measured_entries.into_iter().zip(item_offsets)
        {
            placements.push((item_index, child_id, offset_main, child_size));
        }

        let total_main_with_padding = total_main + self.padding_main + self.padding_main;
        let cross_with_padding = inner_cross + self.padding_cross + self.padding_cross;
        let size = self
            .axis
            .pack_size(total_main_with_padding, cross_with_padding);
        let needs_scroll_child_size_update = if self.sticky_indices.is_empty() {
            self.scroll_controller
                .with_untracked(|c| c.child_size() != size)
        } else {
            input.placement(|| self.scroll_controller.with(|c| c.child_size() != size))
        };
        if needs_scroll_child_size_update {
            self.scroll_controller
                .with_mut(|c| c.override_child_size(size));
        }

        let reported_main = clamp_reported_main(
            total_main_with_padding,
            self.viewport_limit,
            self.axis.constraint_max(input.parent_constraint()),
            self.max_viewport_main,
        );

        for placement in &placements {
            let cross_offset = compute_cross_offset(
                inner_cross,
                self.axis.cross(&placement.3),
                self.cross_axis_alignment,
            );
            let mut main_offset = placement.2 + self.padding_main - scroll_offset;
            if self.is_sticky(placement.0) {
                let sticky_start = self.padding_main;
                main_offset = main_offset.max(sticky_start);
                if let Some(next_index) = self.next_sticky_after(placement.0) {
                    let next_offset = self.controller.with(|c| {
                        c.cache
                            .offset_for(next_index, resolved_estimated, self.item_spacing)
                    });
                    let max_offset = next_offset + self.padding_main
                        - self.axis.main(&placement.3)
                        - scroll_offset;
                    main_offset = main_offset.min(max_offset);
                }
            }
            let position = self
                .axis
                .position(main_offset, self.padding_cross + cross_offset);
            result.place_child(placement.1, position);
        }

        Ok(result.with_size(self.axis.pack_size(reported_main, cross_with_padding)))
    }

    fn measure_eq(&self, other: &Self) -> bool {
        self.axis == other.axis
            && self.cross_axis_alignment == other.cross_axis_alignment
            && self.item_spacing == other.item_spacing
            && self.estimated_item_main == other.estimated_item_main
            && self.max_viewport_main == other.max_viewport_main
            && self.padding_main == other.padding_main
            && self.padding_cross == other.padding_cross
            && self.viewport_limit == other.viewport_limit
            && self.cache_version == other.cache_version
            && self.visible_item_indices == other.visible_item_indices
            && self.composed_item_indices == other.composed_item_indices
            && self.composed_item_keys == other.composed_item_keys
            && self.sticky_indices == other.sticky_indices
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
    }

    fn place(
        &self,
        input: &PlacementScope<'_>,
        _inner: &PlacementResult,
    ) -> Option<PlacementResult> {
        let child_count = input.child_count();
        if child_count != self.composed_item_indices.len() {
            return None;
        }
        let mut result = LayoutResult::with_capacity(
            tessera_ui::ComputedData::ZERO,
            self.visible_item_indices.len(),
        );

        let scroll_offset = if self.sticky_indices.is_empty() {
            Px::ZERO
        } else {
            self.axis.scroll_offset(
                self.scroll_controller
                    .with(|controller| controller.child_position()),
            )
        };
        if self.sticky_indices.is_empty()
            && self.composed_item_indices.len() == self.visible_item_indices.len()
        {
            let inner_cross = if matches!(self.cross_axis_alignment, CrossAxisAlignment::Start) {
                Px::ZERO
            } else {
                let mut max_cross = Px::ZERO;
                for child in input.children_iter() {
                    max_cross = max_cross.max(self.axis.cross(&child.size()));
                }
                max_cross
            };
            self.controller.with(|c| {
                let resolved_estimated = c.cache.effective_estimated_main();
                let mut prev_index: Option<usize> = None;
                let mut running_offset = Px::ZERO;
                for (&item_index, child) in
                    self.composed_item_indices.iter().zip(input.children_iter())
                {
                    let offset_main = match prev_index {
                        Some(prev) if item_index == prev + 1 => {
                            let prev_main = c.cache.measurement(prev).unwrap_or(resolved_estimated);
                            running_offset + prev_main + self.item_spacing
                        }
                        _ => c
                            .cache
                            .offset_for(item_index, resolved_estimated, self.item_spacing),
                    };
                    prev_index = Some(item_index);
                    running_offset = offset_main;
                    let cross_offset =
                        if matches!(self.cross_axis_alignment, CrossAxisAlignment::Start) {
                            Px::ZERO
                        } else {
                            compute_cross_offset(
                                inner_cross,
                                self.axis.cross(&child.size()),
                                self.cross_axis_alignment,
                            )
                        };
                    let main_offset = offset_main + self.padding_main - scroll_offset;
                    let position = self
                        .axis
                        .position(main_offset, self.padding_cross + cross_offset);
                    result.place_child(child, position);
                }
            });
            return Some(result.into_placement_result());
        }
        let children = input.children();

        let mut placements = Vec::with_capacity(self.visible_item_indices.len());
        let mut inner_cross = Px::ZERO;
        self.controller.with(|c| {
            let resolved_estimated = c.cache.effective_estimated_main();
            for (&item_index, &child) in self.composed_item_indices.iter().zip(children.iter()) {
                if self
                    .visible_item_indices
                    .binary_search(&item_index)
                    .is_err()
                {
                    continue;
                }
                let child_size = child.size();
                let measured_cross = self.axis.cross(&child_size);
                inner_cross = inner_cross.max(measured_cross);
                let offset_main =
                    c.cache
                        .offset_for(item_index, resolved_estimated, self.item_spacing);
                placements.push((item_index, child, offset_main, child_size));
            }
        });

        placements.sort_unstable_by_key(|placement| placement.0);
        self.controller.with(|c| {
            let resolved_estimated = c.cache.effective_estimated_main();
            for placement in &placements {
                let cross_offset = compute_cross_offset(
                    inner_cross,
                    self.axis.cross(&placement.3),
                    self.cross_axis_alignment,
                );
                let mut main_offset = placement.2 + self.padding_main - scroll_offset;
                if self.is_sticky(placement.0) {
                    let sticky_start = self.padding_main;
                    main_offset = main_offset.max(sticky_start);
                    if let Some(next_index) = self.next_sticky_after(placement.0) {
                        let next_offset =
                            c.cache
                                .offset_for(next_index, resolved_estimated, self.item_spacing);
                        let max_offset = next_offset + self.padding_main
                            - self.axis.main(&placement.3)
                            - scroll_offset;
                        main_offset = main_offset.min(max_offset);
                    }
                }
                let position = self
                    .axis
                    .position(main_offset, self.padding_cross + cross_offset);
                result.place_child(placement.1, position);
            }
        });

        Some(result.into_placement_result())
    }
}

impl LazyListLayout {
    fn is_sticky(&self, index: usize) -> bool {
        self.sticky_indices.binary_search(&index).is_ok()
    }

    fn next_sticky_after(&self, index: usize) -> Option<usize> {
        match self.sticky_indices.binary_search(&index) {
            Ok(pos) => self.sticky_indices.get(pos + 1).copied(),
            Err(pos) => self.sticky_indices.get(pos).copied(),
        }
    }
}

fn resolve_viewport_span(current: Px, estimated: Px, spacing: Px) -> Px {
    if current > Px::ZERO {
        current
    } else {
        let per_item = estimated + spacing;
        px_mul(per_item, DEFAULT_VIEWPORT_ITEMS.max(1))
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_visible_range_with_bounds(
    cache: &LazyListCache,
    total_count: usize,
    scroll_offset: Px,
    viewport_span: Px,
    overscan: usize,
    estimated_main: Px,
    spacing: Px,
) -> (Range<usize>, (Px, Px)) {
    if total_count == 0 {
        return (0..0, (Px(i32::MIN), Px::MAX));
    }

    let raw_start = cache.index_for_offset(scroll_offset, estimated_main, spacing);
    let end_target = scroll_offset + viewport_span;
    let raw_end = cache.index_for_offset(end_target, estimated_main, spacing);

    let start_min = if raw_start == 0 {
        Px(i32::MIN)
    } else {
        cache.offset_for(raw_start, estimated_main, spacing)
    };
    let start_max = if raw_start + 1 >= total_count {
        Px::MAX
    } else {
        cache.offset_for(raw_start + 1, estimated_main, spacing)
    };
    let end_min = if raw_end == 0 {
        Px(i32::MIN)
    } else {
        cache
            .offset_for(raw_end, estimated_main, spacing)
            .saturating_sub(viewport_span)
    };
    let end_max = if raw_end + 1 >= total_count {
        Px::MAX
    } else {
        cache
            .offset_for(raw_end + 1, estimated_main, spacing)
            .saturating_sub(viewport_span)
    };
    let valid_min = start_min.max(end_min);
    let valid_max = start_max.min(end_max);

    let mut start_index = raw_start.saturating_sub(overscan);
    let mut end_index = (raw_end + 1 + overscan).min(total_count);
    if start_index >= end_index {
        end_index = (start_index + 1).min(total_count);
        start_index = start_index.saturating_sub(1);
    }

    (start_index..end_index, (valid_min, valid_max))
}

fn compute_visible_children_for_range(
    plan: &LazySlotPlan,
    visible_range: Range<usize>,
) -> VisibleChildrenPlan {
    if visible_range.is_empty() {
        return VisibleChildrenPlan::empty();
    }
    let start_index = visible_range.start;
    let mut result = plan.visible_children(visible_range.clone());
    if let Some(sticky_index) = plan.last_sticky_before(start_index) {
        let existing = result
            .iter()
            .position(|child| child.item_index == sticky_index);
        let sticky_child = existing
            .map(|pos| result.remove(pos))
            .or_else(|| plan.visible_child(sticky_index));
        if let Some(child) = sticky_child {
            result.push(child);
        }
    }
    VisibleChildrenPlan { children: result }
}

fn compute_cross_offset(final_cross: Px, child_cross: Px, alignment: CrossAxisAlignment) -> Px {
    match alignment {
        CrossAxisAlignment::Start | CrossAxisAlignment::Stretch => Px::ZERO,
        CrossAxisAlignment::Center => (final_cross - child_cross).max(Px::ZERO) / 2,
        CrossAxisAlignment::End => (final_cross - child_cross).max(Px::ZERO),
    }
}

#[tessera]
fn retained_lazy_item(
    index: usize,
    local_index: usize,
    builder: RenderSlotWith<usize>,
    controller: State<LazyListController>,
    retain_focus: bool,
) {
    let scope = remember(FocusScopeNode::new).get();
    let binding = remember(|| (index, local_index, builder, controller, retain_focus));
    let binding_changed = binding.with(|binding| {
        binding.0 != index
            || binding.1 != local_index
            || binding.2 != builder
            || binding.3 != controller
            || binding.4 != retain_focus
    });
    if binding_changed {
        if retain_focus
            && scope.has_focus()
            && controller.with(|controller| controller.focused_item != Some(index))
        {
            controller.with_mut(|controller| {
                controller.focused_item = Some(index);
                controller.notify_window_changed();
            });
        }
        binding.set((index, local_index, builder, controller, retain_focus));
    }
    let modifier = Modifier::new().focus_scope(Some(scope));
    let modifier = if retain_focus {
        modifier.on_focus_changed(move |focus: tessera_ui::FocusState| {
            if !binding.is_alive() {
                return;
            }
            let (index, _, _, controller, _) = binding.get();
            if !controller.is_alive()
                || !controller.with(|controller| controller.retains_composition)
            {
                return;
            }
            let previous = controller.with(|controller| controller.focused_item);
            let next = if focus.has_focus() {
                Some(index)
            } else if previous == Some(index) {
                None
            } else {
                previous
            };
            if previous != next {
                controller.with_mut(|controller| {
                    controller.focused_item = next;
                    controller.notify_window_changed();
                });
            }
        })
    } else {
        modifier
    };
    layout(Stack).modifier(modifier).child(move || {
        let (_, local_index, builder, _, _) = binding.get();
        builder.render(local_index);
    });
}

#[derive(Clone)]
struct VisibleChildrenPlan {
    children: Vec<VisibleChild>,
}

impl VisibleChildrenPlan {
    fn empty() -> Self {
        Self {
            children: Vec::new(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct LazyListFocusArgs {
    axis: LazyAxis,
    controller: State<LazyListController>,
    scroll_controller: State<ScrollableController>,
    total_count: usize,
    total_main: Px,
    viewport_span: Px,
    visible_range: Range<usize>,
    estimated_item_main: Px,
    item_spacing: Px,
}

fn lazy_list_focus_beyond_bounds(
    args: State<LazyListFocusArgs>,
    direction: FocusDirection,
) -> bool {
    if !args.is_alive() {
        return false;
    }
    let args = args.get();
    let max_scroll = (args.total_main - args.viewport_span).max(Px::ZERO);
    let Some(forward) = args.axis.focus_forward(direction) else {
        return false;
    };
    if args.total_count == 0 || args.viewport_span <= Px::ZERO {
        return false;
    }

    let target_index = if forward {
        if args.visible_range.end >= args.total_count {
            return false;
        }
        args.visible_range.end
    } else {
        let Some(index) = args.visible_range.start.checked_sub(1) else {
            return false;
        };
        index
    };

    let (target_offset, target_main) = args.controller.with(|c| {
        (
            c.cache
                .offset_for(target_index, args.estimated_item_main, args.item_spacing),
            c.cache
                .measurement(target_index)
                .unwrap_or(args.estimated_item_main),
        )
    });

    let desired_scroll = if forward {
        (target_offset + target_main - args.viewport_span).max(Px::ZERO)
    } else {
        target_offset
    }
    .min(max_scroll);

    let current_scroll = args
        .axis
        .scroll_offset(args.scroll_controller.with(|c| c.child_position()));
    if desired_scroll == current_scroll {
        return false;
    }

    let position = args.axis.scroll_position(desired_scroll);
    args.scroll_controller
        .with_mut(|c| c.set_scroll_position(position));
    args.controller
        .with_mut(|c| c.scroll.set_scroll_position(position));
    true
}

#[derive(Clone, PartialEq)]
enum LazySlot {
    Items(LazyItemsSlot),
    Sticky(LazyStickySlot),
}

impl LazySlot {
    fn item_count(&self) -> usize {
        match self {
            Self::Items(slot) => slot.count,
            Self::Sticky(_) => 1,
        }
    }

    fn items(
        count: usize,
        builder: RenderSlotWith<usize>,
        key_provider: Option<CallbackWith<usize, u64>>,
    ) -> Self {
        Self::Items(LazyItemsSlot {
            count,
            builder,
            key_provider,
        })
    }

    fn sticky(builder: RenderSlotWith<usize>, key_hash: Option<u64>) -> Self {
        Self::Sticky(LazyStickySlot { builder, key_hash })
    }

    fn len(&self) -> usize {
        match self {
            Self::Items(slot) => slot.count,
            Self::Sticky(_) => 1,
        }
    }
}

#[derive(Clone, PartialEq)]
struct LazyStickySlot {
    builder: RenderSlotWith<usize>,
    key_hash: Option<u64>,
}

#[derive(Clone, PartialEq)]
struct LazySlotPlan {
    entries: Vec<LazySlotEntry>,
    sticky_indices: Vec<usize>,
}

impl LazySlotPlan {
    fn new(slots: Vec<LazySlot>) -> Self {
        let mut entries = Vec::with_capacity(slots.len());
        let mut cursor = 0;
        let mut sticky_indices = Vec::new();
        for slot in slots {
            let len = slot.len();
            if len == 0 {
                continue;
            }
            if matches!(slot, LazySlot::Sticky(_)) {
                sticky_indices.push(cursor);
            }
            entries.push(LazySlotEntry {
                start: cursor,
                len,
                slot,
            });
            cursor += len;
        }
        Self {
            entries,
            sticky_indices,
        }
    }

    fn sticky_indices(&self) -> &[usize] {
        &self.sticky_indices
    }

    fn key_hash(&self, index: usize) -> Option<u64> {
        match self.resolve(index)? {
            ResolvedSlot::Items(slot, local_index) => Some(match &slot.key_provider {
                Some(provider) => provider.call(local_index),
                None => hash_key(index),
            }),
            ResolvedSlot::Sticky(slot) => Some(slot.key_hash.unwrap_or_else(|| hash_key(index))),
        }
    }

    fn last_sticky_before(&self, index: usize) -> Option<usize> {
        if self.sticky_indices.is_empty() {
            return None;
        }
        match self.sticky_indices.binary_search(&index) {
            Ok(pos) => self.sticky_indices.get(pos).copied(),
            Err(0) => None,
            Err(pos) => self.sticky_indices.get(pos.saturating_sub(1)).copied(),
        }
    }

    fn build_visible_child(index: usize, resolved: ResolvedSlot<'_>) -> VisibleChild {
        let key_hash = match resolved {
            ResolvedSlot::Items(slot, local_index) => {
                if let Some(provider) = &slot.key_provider {
                    provider.call(local_index)
                } else {
                    hash_key(index)
                }
            }
            ResolvedSlot::Sticky(slot) => slot.key_hash.unwrap_or_else(|| hash_key(index)),
        };
        let (builder, local_index) = match resolved {
            ResolvedSlot::Items(slot, local_index) => (slot.builder, local_index),
            ResolvedSlot::Sticky(slot) => (slot.builder, 0),
        };
        VisibleChild {
            item_index: index,
            local_index,
            builder,
            key_hash,
        }
    }

    fn visible_child(&self, index: usize) -> Option<VisibleChild> {
        let resolved = self.resolve(index)?;
        Some(Self::build_visible_child(index, resolved))
    }

    fn visible_children(&self, range: Range<usize>) -> Vec<VisibleChild> {
        if range.is_empty() || self.entries.is_empty() {
            return Vec::new();
        }
        let mut result = Vec::with_capacity(range.len());
        let mut entry_index = self
            .entries
            .partition_point(|entry| entry.start <= range.start)
            .saturating_sub(1);
        for index in range {
            while let Some(entry) = self.entries.get(entry_index)
                && index >= entry.start + entry.len
            {
                entry_index += 1;
            }
            let Some(entry) = self.entries.get(entry_index) else {
                break;
            };
            if index < entry.start {
                continue;
            }
            let local_index = index - entry.start;
            let resolved = match &entry.slot {
                LazySlot::Items(slot) => ResolvedSlot::Items(slot, local_index),
                LazySlot::Sticky(slot) => ResolvedSlot::Sticky(slot),
            };
            result.push(Self::build_visible_child(index, resolved));
        }
        result
    }

    fn resolve(&self, index: usize) -> Option<ResolvedSlot<'_>> {
        let pos = self.entries.partition_point(|entry| entry.start <= index);
        let entry = self.entries.get(pos.checked_sub(1)?)?;
        let local_index = index - entry.start;
        if local_index < entry.len {
            Some(match &entry.slot {
                LazySlot::Items(slot) => ResolvedSlot::Items(slot, local_index),
                LazySlot::Sticky(slot) => ResolvedSlot::Sticky(slot),
            })
        } else {
            None
        }
    }
}

enum ResolvedSlot<'a> {
    Items(&'a LazyItemsSlot, usize),
    Sticky(&'a LazyStickySlot),
}

#[derive(Clone, PartialEq)]
struct LazySlotEntry {
    start: usize,
    len: usize,
    slot: LazySlot,
}

#[derive(Clone, PartialEq)]
struct VisibleChild {
    item_index: usize,
    local_index: usize,
    builder: RenderSlotWith<usize>,
    key_hash: u64,
}

#[derive(PartialEq, Default)]
struct LazyListCache {
    total_items: usize,
    explicit_estimated_main: Option<Px>,
    estimated_main: Px,
    has_auto_measurement: bool,
    density: f64,
    measured_main: Vec<Option<MeasuredMain>>,
    measured_keys: Vec<Option<u64>>,
    fenwick: FenwickTree,
    version: u64,
}

impl LazyListCache {
    #[cfg(test)]
    fn configure(&mut self, count: usize, estimated: Px) {
        self.configure_with_retained(count, estimated, None);
    }

    #[cfg(test)]
    fn configure_with_retained(
        &mut self,
        count: usize,
        estimated: Px,
        retained: Option<&[(usize, u64)]>,
    ) {
        self.configure_estimated(count, Some(estimated), retained);
    }

    fn effective_estimated_main(&self) -> Px {
        if let Some(explicit) = self.explicit_estimated_main {
            explicit
        } else if self.estimated_main > Px::ZERO {
            self.estimated_main
        } else {
            default_auto_estimated_main_px()
        }
    }

    /// Reconfigures the cache for a new item count. When `retained` is given,
    /// measurements whose stable key still occupies the same index are kept;
    /// everything else falls back to the estimate. This avoids discarding the
    /// whole layout cache when callers append or remove rows.
    fn configure_estimated(
        &mut self,
        count: usize,
        explicit_estimated: Option<Px>,
        retained: Option<&[(usize, u64)]>,
    ) {
        let density = tessera_ui::dp::scale_factor();
        let density_changed = self.density != density;
        let count_changed = self.total_items != count;
        let explicit_changed = self.explicit_estimated_main != explicit_estimated;
        if count_changed {
            let old_main = std::mem::take(&mut self.measured_main);
            let old_keys = std::mem::take(&mut self.measured_keys);
            let mut measured_main = vec![None; count];
            let mut measured_keys = vec![None; count];
            if let Some(retained) = retained {
                for &(index, key_hash) in retained {
                    if index < count
                        && old_keys.get(index).copied().flatten() == Some(key_hash)
                        && let Some(actual) = old_main.get(index).copied().flatten()
                    {
                        measured_main[index] = Some(actual);
                        measured_keys[index] = Some(key_hash);
                    }
                }
            }
            self.total_items = count;
            self.measured_main = measured_main;
            self.measured_keys = measured_keys;
        }
        if count_changed || density_changed {
            self.density = density;
            self.fenwick.resize(count);
            for (index, actual) in self.measured_main.iter_mut().enumerate() {
                if let Some(actual) = actual {
                    if density_changed {
                        actual.rebase(density);
                    }
                    self.fenwick.set_measurement(index, None, actual.pixels());
                }
            }
        }
        self.explicit_estimated_main = explicit_estimated;
        let next_estimated = if let Some(explicit) = explicit_estimated {
            explicit
        } else if let Some(mean) = self.fenwick.running_mean_px() {
            self.has_auto_measurement = true;
            if density_changed
                || explicit_changed
                || self.estimated_main <= Px::ZERO
                || should_update_auto_estimate(self.estimated_main, mean, true)
            {
                mean
            } else {
                self.estimated_main
            }
        } else {
            self.has_auto_measurement = false;
            default_auto_estimated_main_px()
        };
        if count_changed
            || density_changed
            || explicit_changed
            || self.estimated_main != next_estimated
        {
            self.estimated_main = next_estimated;
            self.version = self.version.wrapping_add(1);
        }
    }

    fn measurement(&self, index: usize) -> Option<Px> {
        self.measured_main
            .get(index)
            .copied()
            .flatten()
            .map(MeasuredMain::pixels)
    }

    fn measured_key(&self, index: usize) -> Option<u64> {
        self.measured_keys.get(index).copied().flatten()
    }

    fn measured_key_entries(&self) -> Vec<(usize, u64)> {
        self.measured_keys
            .iter()
            .enumerate()
            .filter_map(|(index, key)| key.map(|key| (index, key)))
            .collect()
    }

    fn record_measurement(&mut self, index: usize, key_hash: u64, actual: Px, _estimated: Px) {
        if index >= self.total_items {
            return;
        }
        let previous = self.measurement(index);
        if previous == Some(actual) && self.measured_key(index) == Some(key_hash) {
            return;
        }

        self.measured_main[index] = Some(MeasuredMain::new(actual, self.density));
        self.measured_keys[index] = Some(key_hash);
        self.fenwick.set_measurement(index, previous, actual);
        self.version = self.version.wrapping_add(1);
    }

    fn refresh_auto_estimate(&mut self) -> bool {
        if self.explicit_estimated_main.is_some() {
            return false;
        }
        let Some(mean) = self.fenwick.running_mean_px() else {
            return false;
        };
        if should_update_auto_estimate(self.estimated_main, mean, self.has_auto_measurement) {
            self.has_auto_measurement = true;
            if self.estimated_main != mean {
                self.estimated_main = mean;
                self.version = self.version.wrapping_add(1);
                return true;
            }
        }
        false
    }

    fn offset_for(&self, index: usize, estimated: Px, spacing: Px) -> Px {
        self.fenwick
            .prefix_main_offset(index, self.total_items, estimated, spacing)
    }

    fn total_main_size(&self, estimated: Px, spacing: Px) -> Px {
        self.fenwick
            .total_main_size(self.total_items, estimated, spacing)
    }

    fn index_for_offset(&self, offset: Px, estimated: Px, spacing: Px) -> usize {
        if self.total_items == 0 {
            return 0;
        }

        let mut low = 0usize;
        let mut high = self.total_items;
        while low < high {
            let mid = (low + high) / 2;
            if self.offset_for(mid, estimated, spacing) <= offset {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low.saturating_sub(1)
            .min(self.total_items.saturating_sub(1))
    }
}

fn apply_cross_padding(constraint: &mut Constraint, axis: LazyAxis, padding: Px) {
    let total_padding = padding + padding;
    match axis {
        LazyAxis::Vertical => {
            constraint.width = shrink_axis_max(constraint.width, total_padding);
        }
        LazyAxis::Horizontal => {
            constraint.height = shrink_axis_max(constraint.height, total_padding);
        }
    }
}

fn shrink_axis_max(axis: AxisConstraint, amount: Px) -> AxisConstraint {
    let min = axis.min;
    let max = axis.max.map(|m| saturating_sub_px(m, amount));
    if max == Some(min) {
        AxisConstraint::exact(saturating_sub_px(min, amount))
    } else {
        AxisConstraint::new(min, max)
    }
}

fn saturating_sub_px(lhs: Px, rhs: Px) -> Px {
    Px(lhs.0.saturating_sub(rhs.0))
}

#[cfg(test)]
mod tests {

    use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
    use tessera_ui::{
        AxisConstraint, ComputedData, Dp, LayoutResult, MeasurementError, Modifier,
        NoopDrawModifier, Px, PxPosition, RenderSlotWith, State, layout::MeasureScope, remember,
        remember_with_key, tessera,
    };

    use crate::{
        alignment::CrossAxisAlignment,
        md3::{
            text::text,
            theme::{MaterialTheme, material_theme},
        },
    };

    use super::{LazyListCache, LazyListController, lazy_column, lazy_row};

    #[tessera]
    fn capped_list_fixture(horizontal: bool) {
        material_theme().child(move || {
            if horizontal {
                lazy_row()
                    .modifier(Modifier::new().size(Dp(360.0), Dp(40.0)))
                    .max_viewport_main(Px(360))
                    .estimated_item_size(Dp(336.0))
                    .items(20, |index| {
                        fixed_test_box()
                            .tag(format!("capped_{index}"))
                            .width(336)
                            .height(40);
                    });
            } else {
                lazy_column()
                    .modifier(Modifier::new().size(Dp(40.0), Dp(360.0)))
                    .max_viewport_main(Px(360))
                    .estimated_item_size(Dp(336.0))
                    .items(20, |index| {
                        fixed_test_box()
                            .tag(format!("capped_{index}"))
                            .width(40)
                            .height(336);
                    });
            }
        });
    }

    #[test]
    fn viewport_cap_limits_initial_item_construction_on_both_axes() {
        crate::test_utils::run_isolated_test(
            "md3::lazy_list::tests::viewport_cap_limits_initial_item_construction_on_both_axes",
            || {
                for horizontal in [false, true] {
                    let mut session = tessera_ui::testing::UiTest::new()
                        .content(move || capped_list_fixture(horizontal))
                        .viewport(360, 360);
                    let snapshot = session.frame();
                    snapshot.node("capped_0").exists();
                    snapshot.node("capped_1").exists();
                    assert_eq!(
                        session
                            .work()
                            .count("fixed_test_box", tessera_ui::testing::WorkPhase::Build),
                        2,
                        "the first layout must only construct the two intersecting items"
                    );
                }
            },
        );
    }

    #[derive(Clone, Copy, Default)]
    struct FixtureHandles {
        estimate: Option<State<Dp>>,
        collapsed_width: Option<State<Dp>>,
        collapsed_list: Option<State<LazyListController>>,
        programmatic_list: Option<State<LazyListController>>,
        responsive_cross: Option<State<Dp>>,
        responsive_main: Option<State<Dp>>,
        list_generation: Option<State<u64>>,
        replaced_list: Option<State<LazyListController>>,
        growing_count: Option<State<usize>>,
        growing_list: Option<State<LazyListController>>,
    }

    #[tessera]
    fn programmatic_list_fixture(
        horizontal: bool,
        observed: tessera_ui::testing::TestProbe<FixtureHandles>,
    ) {
        let controller = remember(LazyListController::new);
        observed.with_mut(|handles| handles.programmatic_list = Some(controller));
        let items = RenderSlotWith::new(|index| {
            fixed_test_box()
                .tag(format!("programmatic_{index}"))
                .width(20)
                .height(20);
        });
        material_theme().child(move || {
            if horizontal {
                lazy_row()
                    .modifier(Modifier::new().size(Dp(100.0), Dp(40.0)))
                    .controller(controller)
                    .estimated_item_size(Dp(20.0))
                    .items_with_key_shared(100, |index| index, items);
            } else {
                lazy_column()
                    .modifier(Modifier::new().size(Dp(40.0), Dp(100.0)))
                    .controller(controller)
                    .estimated_item_size(Dp(20.0))
                    .items_with_key_shared(100, |index| index, items);
            }
        });
    }

    fn check_programmatic_position(horizontal: bool) {
        tessera_ui::dp::set_scale_factor(1.0);
        let observed = tessera_ui::testing::TestProbe::default();
        let mut session = tessera_ui::testing::UiTest::new()
            .content(|| programmatic_list_fixture(horizontal, observed.clone()))
            .viewport(120, 120);
        session.frame();
        let controller = observed.get().programmatic_list.expect("controller");
        controller.with_mut(|controller| {
            controller.scroll_to(
                if horizontal { Dp(80.0) } else { Dp::ZERO },
                if horizontal { Dp::ZERO } else { Dp(80.0) },
            )
        });
        session.frames(1);
        let snapshot = session.frames(1);
        snapshot.node("programmatic_4").position(0, 0);
        controller.with_mut(|controller| controller.scroll_to(Dp::ZERO, Dp::ZERO));
        session.frames(1);
        let snapshot = session.frames(1);
        snapshot.node("programmatic_0").position(0, 0);
    }

    #[test]
    fn lazy_column_applies_programmatic_positions_after_mounting() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        check_programmatic_position(false);
    }

    #[test]
    fn lazy_row_applies_programmatic_positions_after_mounting() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        check_programmatic_position(true);
    }

    #[tessera]
    fn replaceable_list_fixture(
        horizontal: bool,
        observed: tessera_ui::testing::TestProbe<FixtureHandles>,
    ) {
        let generation = remember(|| 0_u64);
        observed.with_mut(|handles| handles.list_generation = Some(generation));
        let controller = remember_with_key(generation.get(), LazyListController::new);
        observed.with_mut(|handles| handles.replaced_list = Some(controller));
        let items = RenderSlotWith::new(|index| {
            fixed_test_box()
                .tag(format!("replacement_{index}"))
                .width(20)
                .height(20);
        });
        material_theme().child(move || {
            if horizontal {
                lazy_row()
                    .modifier(Modifier::new().size(Dp(100.0), Dp(40.0)))
                    .controller(controller)
                    .estimated_item_size(Dp(20.0))
                    .items_with_key_shared(100, |index| index, items);
            } else {
                lazy_column()
                    .modifier(Modifier::new().size(Dp(40.0), Dp(100.0)))
                    .controller(controller)
                    .estimated_item_size(Dp(20.0))
                    .items_with_key_shared(100, |index| index, items);
            }
        });
    }

    #[test]
    fn replacing_lazy_list_controllers_refreshes_retained_layout_and_scroll_ownership() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        crate::test_utils::run_isolated_test(
            "md3::lazy_list::tests::replacing_lazy_list_controllers_refreshes_retained_layout_and_scroll_ownership",
            || {
                tessera_ui::dp::set_scale_factor(1.0);
                for horizontal in [false, true] {
                    let observed = tessera_ui::testing::TestProbe::default();
                    let mut session = tessera_ui::testing::UiTest::new()
                        .content(|| replaceable_list_fixture(horizontal, observed.clone()))
                        .viewport(120, 120);
                    session.frame();
                    for generation in 1..=4 {
                        let previous = observed.get().replaced_list.unwrap();
                        observed.get().list_generation.unwrap().set(generation);
                        let snapshot = session.frames(2);
                        assert!(
                            !previous.is_alive(),
                            "the old keyed controller was actually released"
                        );
                        let current = observed.get().replaced_list.unwrap();
                        assert!(current.is_alive());
                        assert!(
                            current != previous,
                            "the controller identity must change with its key"
                        );
                        snapshot.node("replacement_0").position(0, 0);
                        current.with_mut(|controller| {
                            controller.scroll_to(
                                if horizontal { Dp(80.0) } else { Dp::ZERO },
                                if horizontal { Dp::ZERO } else { Dp(80.0) },
                            )
                        });
                        let snapshot = session.frames(2);
                        snapshot.node("replacement_4").position(0, 0);
                        current.with_mut(|controller| controller.scroll_to(Dp::ZERO, Dp::ZERO));
                        let snapshot = session.frames(2);
                        snapshot.node("replacement_0").position(0, 0);
                    }
                }
            },
        );
    }

    #[derive(Clone, PartialEq)]
    struct ResponsiveItemLayout(bool, bool);

    impl tessera_ui::LayoutPolicy for ResponsiveItemLayout {
        fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
            let cross = if self.0 {
                input.parent_constraint().height().resolve_max()
            } else {
                input.parent_constraint().width().resolve_max()
            }
            .expect("bounded cross axis");
            let main = if cross < Dp(200.0).to_px() {
                Dp(80.0).to_px()
            } else {
                Dp(40.0).to_px()
            };
            let main = if self.1 { main * 10 } else { main };
            Ok(LayoutResult::new(if self.0 {
                ComputedData {
                    width: main,
                    height: cross,
                }
            } else {
                ComputedData {
                    width: cross,
                    height: main,
                }
            }))
        }
    }

    #[tessera]
    fn responsive_anchor_fixture(
        horizontal: bool,
        tall: bool,
        observed: tessera_ui::testing::TestProbe<FixtureHandles>,
    ) {
        let cross = remember(|| Dp(300.0));
        let main = remember(|| Dp(120.0));
        let controller = remember(LazyListController::new);
        observed.with_mut(|handles| handles.responsive_cross = Some(cross));
        observed.with_mut(|handles| handles.responsive_main = Some(main));
        observed.with_mut(|handles| handles.programmatic_list = Some(controller));
        let items = RenderSlotWith::new(move |index| {
            tessera_ui::layout::layout(ResponsiveItemLayout(horizontal, tall)).modifier(
                Modifier::new().semantics(SemanticsArgs {
                    test_tag: Some(format!("responsive_{index}")),
                    ..Default::default()
                }),
            );
        });
        material_theme().child(move || {
            crate::boxed::boxed().children(move || {
                if horizontal {
                    lazy_row()
                        .modifier(Modifier::new().size(main.get(), cross.get()))
                        .scrollbar_behavior(crate::md3::scrollable::ScrollBarBehavior::Hidden)
                        .controller(controller)
                        .overscan(2)
                        .estimated_item_size(Dp(40.0))
                        .items_with_key_shared(20, |index| index, items);
                } else {
                    lazy_column()
                        .modifier(Modifier::new().size(cross.get(), main.get()))
                        .scrollbar_behavior(crate::md3::scrollable::ScrollBarBehavior::Hidden)
                        .controller(controller)
                        .overscan(2)
                        .estimated_item_size(Dp(40.0))
                        .items_with_key_shared(20, |index| index, items);
                }
            });
        });
    }

    #[test]
    fn responsive_measurements_preserve_the_first_visible_item_start_on_both_axes() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        crate::test_utils::run_isolated_test(
            "md3::lazy_list::tests::responsive_measurements_preserve_the_first_visible_item_start_on_both_axes",
            || {
                for density in [1.0, 1.25, 1.5, 2.0] {
                    tessera_ui::dp::set_scale_factor(density);
                    for (horizontal, tall) in
                        [(false, false), (true, false), (false, true), (true, true)]
                    {
                        let observed = tessera_ui::testing::TestProbe::default();
                        let mut session = tessera_ui::testing::UiTest::new()
                            .content(|| {
                                responsive_anchor_fixture(horizontal, tall, observed.clone())
                            })
                            .viewport(800, 800);
                        session.frame();
                        let controller = observed.get().programmatic_list.expect("list controller");
                        let offset = if tall { Dp(60.0) } else { Dp(180.0) };
                        controller.with_mut(|controller| {
                            controller.scroll_to(
                                if horizontal { offset } else { Dp::ZERO },
                                if horizontal { Dp::ZERO } else { offset },
                            );
                        });
                        let cross = observed.get().responsive_cross.expect("cross-axis state");
                        let main_span = observed.get().responsive_main.expect("main-axis state");
                        for (width, span) in [
                            (300.0, 120.0),
                            (150.0, 60.0),
                            (300.0, 120.0),
                            (150.0, 60.0),
                            (300.0, 120.0),
                        ] {
                            cross.set(Dp(width));
                            main_span.set(Dp(span));
                            let main = Dp(if width < 200.0 { 80.0 } else { 40.0 }).to_px().0
                                * if tall { 10 } else { 1 };
                            let position = Dp(if tall { -60.0 } else { 20.0 }).to_px().0;
                            let cross_size = Dp(width).to_px().0;
                            for _ in 0..4 {
                                session
                                    .frames(1)
                                    .node(if tall { "responsive_0" } else { "responsive_5" })
                                    .position(
                                        if horizontal { position } else { 0 },
                                        if horizontal { 0 } else { position },
                                    )
                                    .size(
                                        if horizontal { main } else { cross_size },
                                        if horizontal { cross_size } else { main },
                                    );
                            }
                        }
                    }
                }
            },
        );
    }

    #[tessera]
    fn collapsed_viewport_fixture(observed: tessera_ui::testing::TestProbe<FixtureHandles>) {
        let width = remember(|| Dp(300.0));
        let controller = remember(LazyListController::new);
        observed.with_mut(|handles| handles.collapsed_width = Some(width));
        observed.with_mut(|handles| handles.collapsed_list = Some(controller));
        material_theme().child(move || {
            lazy_column()
                .modifier(Modifier::new().width(width.get()).height(Dp(240.0)))
                .controller(controller)
                .estimated_item_size(Dp(60.0))
                .items(3, |_| {
                    text("A responsive list retains measured geometry while its viewport is temporarily collapsed.");
                });
        });
    }

    #[tessera]
    fn density_scroll_fixture(
        horizontal: bool,
        observed: tessera_ui::testing::TestProbe<FixtureHandles>,
    ) {
        let controller = remember(LazyListController::new);
        observed.with_mut(|handles| handles.programmatic_list = Some(controller));
        let items = RenderSlotWith::new(|index| {
            fixed_test_box()
                .tag(format!("density_{index}"))
                .width(Dp(20.0).to_px().0)
                .height(Dp(40.0).to_px().0);
        });
        material_theme().child(move || {
            crate::boxed::boxed().children(move || {
                if horizontal {
                    lazy_row()
                        .modifier(Modifier::new().size(Dp(100.0), Dp(100.0)))
                        .controller(controller)
                        .content_padding(Dp(4.0))
                        .item_spacing(Dp(4.0))
                        .scrollbar_behavior(crate::md3::scrollable::ScrollBarBehavior::Hidden)
                        .estimated_item_size(Dp(20.0))
                        .items_with_key_shared(100, |index| index, items);
                } else {
                    lazy_column()
                        .modifier(Modifier::new().size(Dp(100.0), Dp(100.0)))
                        .controller(controller)
                        .content_padding(Dp(4.0))
                        .item_spacing(Dp(4.0))
                        .scrollbar_behavior(crate::md3::scrollable::ScrollBarBehavior::Hidden)
                        .estimated_item_size(Dp(40.0))
                        .items_with_key_shared(100, |index| index, items);
                }
            });
        });
    }

    #[test]
    fn density_changes_preserve_scrolled_items_and_new_programmatic_requests() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        crate::test_utils::run_isolated_test(
            "md3::lazy_list::tests::density_changes_preserve_scrolled_items_and_new_programmatic_requests",
            || {
                for horizontal in [false, true] {
                    tessera_ui::dp::set_scale_factor(1.0);
                    let observed = tessera_ui::testing::TestProbe::default();
                    let mut session = tessera_ui::testing::UiTest::new()
                        .content(|| density_scroll_fixture(horizontal, observed.clone()))
                        .viewport(400, 400);
                    session.frame();
                    session.frames(3);
                    let controller = observed.get().programmatic_list.expect("controller");
                    let offset = if horizontal { Dp(104.0) } else { Dp(204.0) };
                    controller.with_mut(|controller| {
                        controller.scroll_to(
                            if horizontal { offset } else { Dp::ZERO },
                            if horizontal { Dp::ZERO } else { offset },
                        )
                    });
                    for density in [1.0, 1.25, 1.5, 2.0, 1.0] {
                        tessera_ui::dp::set_scale_factor(density);
                        if density == 1.5 {
                            controller.with_mut(|controller| {
                                controller.scroll_to(
                                    if horizontal { offset } else { Dp::ZERO },
                                    if horizontal { Dp::ZERO } else { offset },
                                )
                            });
                        }
                        for _ in 0..4 {
                            session
                                .frames(1)
                                .node("density_5")
                                .position(
                                    Dp(if horizontal { 20.0 } else { 4.0 }).to_px().0,
                                    Dp(if horizontal { 4.0 } else { 20.0 }).to_px().0,
                                )
                                .size(Dp(20.0).to_px().0, Dp(40.0).to_px().0);
                        }
                    }
                }
            },
        );
    }

    #[test]
    fn collapsed_cross_axis_preserves_usable_measurements() {
        let observed = tessera_ui::testing::TestProbe::default();
        let mut session = tessera_ui::testing::UiTest::new()
            .content(|| collapsed_viewport_fixture(observed.clone()))
            .viewport(300, 240);
        session.frame();
        session.frames(7);
        let controller = observed.get().collapsed_list.expect("list controller");
        let before = controller.with(|state| state.cache.measured_main.clone());
        assert!(before.iter().all(Option::is_some));
        let width = observed.get().collapsed_width.expect("viewport width");
        width.set(Dp(0.0));
        session.frames(4);
        assert_eq!(
            controller.with(|state| state.cache.measured_main.clone()),
            before
        );
        width.set(Dp(300.0));
        session.frames(4);
        assert_eq!(
            controller.with(|state| state.cache.measured_main.clone()),
            before
        );
    }

    #[test]
    fn estimate_changes_rebase_measured_and_unmeasured_offsets() {
        let mut cache = LazyListCache::default();
        cache.configure(5, Px(100));
        for (index, size) in [(0, 40), (1, 60), (3, 80)] {
            cache.record_measurement(index, index as u64, Px(size), Px(100));
        }
        assert_eq!(cache.total_main_size(Px(100), Px(8)), Px(412));
        cache.configure(5, Px(20));
        assert_eq!(cache.total_main_size(Px(20), Px(8)), Px(252));
        assert_eq!(cache.offset_for(2, Px(20), Px(8)), Px(116));
        assert_eq!(cache.offset_for(4, Px(20), Px(8)), Px(232));
        assert_eq!(cache.index_for_offset(Px(115), Px(20), Px(8)), 1);
        assert_eq!(cache.index_for_offset(Px(116), Px(20), Px(8)), 2);
        cache.record_measurement(1, 1, Px(75), Px(20));
        cache.configure(5, Px(100));
        assert_eq!(cache.total_main_size(Px(100), Px(8)), Px(427));
        cache.configure(0, Px(20));
        assert_eq!(cache.total_main_size(Px(20), Px(8)), Px::ZERO);
        cache.configure(3, Px(100));
        assert_eq!(cache.total_main_size(Px(100), Px(8)), Px(316));
    }

    #[tessera]
    fn growing_list_fixture(observed: tessera_ui::testing::TestProbe<FixtureHandles>) {
        let count = remember(|| 20_usize);
        let controller = remember(LazyListController::new);
        observed.with_mut(|handles| handles.growing_count = Some(count));
        observed.with_mut(|handles| handles.growing_list = Some(controller));
        let items = RenderSlotWith::new(|index| {
            fixed_test_box()
                .tag(format!("growing_{index}"))
                .width(40)
                .height(if index % 2 == 0 { 60 } else { 20 });
        });
        material_theme().child(move || {
            lazy_column()
                .modifier(Modifier::new().size(Dp(100.0), Dp(160.0)))
                .controller(controller)
                .estimated_item_size(Dp(20.0))
                .scrollbar_behavior(crate::md3::scrollable::ScrollBarBehavior::Hidden)
                .items_with_key_shared(count.get(), |index| index, items);
        });
    }

    #[test]
    fn growing_count_preserves_measured_prefix_and_scroll_position() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        crate::test_utils::run_isolated_test(
            "md3::lazy_list::tests::growing_count_preserves_measured_prefix_and_scroll_position",
            || {
                tessera_ui::dp::set_scale_factor(1.0);
                let observed = tessera_ui::testing::TestProbe::default();
                let mut session = tessera_ui::testing::UiTest::new()
                    .content(|| growing_list_fixture(observed.clone()))
                    .viewport(200, 200);
                session.frame();
                session.frames(4);
                let controller = observed.get().growing_list.expect("list controller");
                controller.with_mut(|controller| controller.scroll_to(Dp::ZERO, Dp(120.0)));
                session.frames(4);
                let before = controller.with(|state| state.cache.measured_main.clone());
                assert!(before.iter().flatten().count() > 0);
                let position =
                    controller.with(|state| state.scroll_controller().child_position().y);
                let count = observed.get().growing_count.expect("count state");
                count.set(24);
                session.frames(2);
                let after = controller.with(|state| state.cache.measured_main.clone());
                assert_eq!(after.len(), 24);
                assert_eq!(&after[..before.len()], &before[..]);
                assert_eq!(
                    controller.with(|state| state.scroll_controller().child_position().y),
                    position
                );
            },
        );
    }

    #[test]
    fn count_changes_preserve_measurements_for_matching_keys() {
        let mut cache = LazyListCache::default();
        cache.configure(4, Px(100));
        for (index, key, size) in [(0, 10, 40), (2, 12, 80)] {
            cache.record_measurement(index, key, Px(size), Px(100));
        }
        cache.configure_with_retained(6, Px(100), Some(&[(0, 10), (2, 12)]));
        assert_eq!(cache.measurement(0), Some(Px(40)));
        assert_eq!(cache.measurement(2), Some(Px(80)));
        assert_eq!(cache.measurement(1), None);
        assert_eq!(cache.measurement(5), None);
        assert_eq!(cache.measured_key(2), Some(12));
        assert_eq!(cache.total_main_size(Px(100), Px(8)), Px(560));
        cache.configure_with_retained(2, Px(100), Some(&[(0, 10)]));
        assert_eq!(cache.measurement(0), Some(Px(40)));
        assert_eq!(cache.measurement(2), None);
        assert_eq!(cache.total_main_size(Px(100), Px(8)), Px(148));
        cache.configure_with_retained(3, Px(100), Some(&[(0, 10)]));
        assert_eq!(cache.measurement(0), Some(Px(40)));
        assert_eq!(cache.measurement(1), None);
        assert_eq!(cache.total_main_size(Px(100), Px(8)), Px(256));
        cache.configure_with_retained(4, Px(100), Some(&[(0, 99)]));
        assert_eq!(
            cache.measurement(0),
            None,
            "a different key drops the height"
        );
        assert_eq!(cache.total_main_size(Px(100), Px(8)), Px(424));
    }

    #[test]
    fn unvisited_measurements_rebase_density_without_round_trip_drift() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        crate::test_utils::run_isolated_test(
            "md3::lazy_list::tests::unvisited_measurements_rebase_density_without_round_trip_drift",
            || {
                tessera_ui::dp::set_scale_factor(1.0);
                let mut cache = LazyListCache::default();
                cache.configure(3, Px(20));
                cache.record_measurement(0, 0, Px(33), Px(20));
                cache.record_measurement(2, 2, Px(55), Px(20));
                for (density, estimated, spacing, offset, total) in [
                    (1.25, 25, 5, 46, 144),
                    (1.5, 30, 6, 55, 173),
                    (2.0, 40, 8, 74, 232),
                    (1.0, 20, 4, 37, 116),
                ] {
                    tessera_ui::dp::set_scale_factor(density);
                    cache.configure(3, Px(estimated));
                    assert_eq!(cache.offset_for(1, Px(estimated), Px(spacing)), Px(offset));
                    assert_eq!(cache.total_main_size(Px(estimated), Px(spacing)), Px(total));
                }
            },
        );
    }

    #[tessera]
    fn changing_estimate_fixture(observed: tessera_ui::testing::TestProbe<FixtureHandles>) {
        let estimate = remember(|| Dp(100.0));
        observed.with_mut(|handles| handles.estimate = Some(estimate));
        material_theme().child(move || {
            lazy_column()
                .modifier(Modifier::new().fill_max_size())
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .estimated_item_size(estimate.get())
                .item_spacing(Dp(8.0))
                .overscan(10)
                .items(4, |index| {
                    fixed_test_box()
                        .tag(format!("estimate_{index}"))
                        .width(20)
                        .height(40);
                });
        });
    }

    #[test]
    fn changing_estimates_and_density_keep_items_separated() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        crate::test_utils::run_isolated_test(
            "md3::lazy_list::tests::changing_estimates_and_density_keep_items_separated",
            || {
                tessera_ui::dp::set_scale_factor(1.0);
                let observed = tessera_ui::testing::TestProbe::default();
                let mut session = tessera_ui::testing::UiTest::new()
                    .content(|| changing_estimate_fixture(observed.clone()))
                    .viewport(200, 240);
                session.frame();
                let estimate = observed.get().estimate.expect("estimate state");
                for (density, value) in [(1.0, 20.0), (1.5, 140.0), (1.0, 60.0)] {
                    tessera_ui::dp::set_scale_factor(density);
                    estimate.set(Dp(value));
                    let snapshot = session.frames(1);
                    for index in 0..4 {
                        snapshot
                            .node(&format!("estimate_{index}"))
                            .position(0, index * (40 + (8.0 * density) as i32));
                    }
                }
                tessera_ui::dp::set_scale_factor(1.0);
            },
        );
    }

    #[derive(Clone, PartialEq)]
    struct FixedTestLayout {
        width: i32,
        height: i32,
    }

    #[derive(Clone, PartialEq)]
    struct PreferredConstraintTestLayout {
        preferred_width: i32,
        preferred_height: i32,
    }

    impl tessera_ui::LayoutPolicy for FixedTestLayout {
        fn measure(&self, _input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
            Ok(LayoutResult::new(ComputedData {
                width: Px::new(self.width),
                height: Px::new(self.height),
            }))
        }
    }

    impl tessera_ui::LayoutPolicy for PreferredConstraintTestLayout {
        fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
            let preferred_width = Px::new(self.preferred_width);
            let preferred_height = Px::new(self.preferred_height);
            let width = AxisConstraint::exact(preferred_width)
                .intersect(input.parent_constraint().width())
                .clamp(preferred_width);
            let height = AxisConstraint::exact(preferred_height)
                .intersect(input.parent_constraint().height())
                .clamp(preferred_height);
            Ok(LayoutResult::new(ComputedData { width, height }))
        }
    }

    #[tessera]
    fn fixed_test_box(tag: Option<String>, width: Option<i32>, height: Option<i32>) {
        let tag = tag.unwrap_or_default();
        let width = width.unwrap_or(0);
        let height = height.unwrap_or(0);

        tessera_ui::layout::layout(FixedTestLayout { width, height })
            .draw(NoopDrawModifier)
            .modifier(Modifier::new().semantics(SemanticsArgs {
                test_tag: Some(tag),
                ..Default::default()
            }));
    }

    #[tessera]
    fn preferred_constraint_test_box(tag: Option<String>, width: Option<i32>, height: Option<i32>) {
        let tag = tag.unwrap_or_default();
        let width = width.unwrap_or(0);
        let height = height.unwrap_or(0);

        tessera_ui::layout::layout(PreferredConstraintTestLayout {
            preferred_width: width,
            preferred_height: height,
        })
        .draw(NoopDrawModifier)
        .modifier(Modifier::new().semantics(SemanticsArgs {
            test_tag: Some(tag),
            ..Default::default()
        }));
    }

    #[tessera]
    fn lazy_column_layout_case() {
        lazy_column()
            .modifier(Modifier::new().constrain(
                Some(AxisConstraint::exact(Px::new(60))),
                Some(AxisConstraint::exact(Px::new(50))),
            ))
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .item_spacing(Px::new(3).into())
            .estimated_item_size(Px::new(10).into())
            .content_padding(Px::new(4).into())
            .item(|| {
                fixed_test_box()
                    .tag("lazy_column_first".to_string())
                    .width(20)
                    .height(10);
            })
            .item(|| {
                fixed_test_box()
                    .tag("lazy_column_second".to_string())
                    .width(18)
                    .height(12);
            })
            .item(|| {
                fixed_test_box()
                    .tag("lazy_column_third".to_string())
                    .width(16)
                    .height(8);
            });
    }

    #[tessera]
    fn lazy_row_layout_case() {
        lazy_row()
            .modifier(Modifier::new().constrain(
                Some(AxisConstraint::exact(Px::new(70))),
                Some(AxisConstraint::exact(Px::new(30))),
            ))
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .item_spacing(Px::new(3).into())
            .estimated_item_size(Px::new(10).into())
            .content_padding(Px::new(4).into())
            .item(|| {
                fixed_test_box()
                    .tag("lazy_row_first".to_string())
                    .width(20)
                    .height(10);
            })
            .item(|| {
                fixed_test_box()
                    .tag("lazy_row_second".to_string())
                    .width(15)
                    .height(12);
            })
            .item(|| {
                fixed_test_box()
                    .tag("lazy_row_third".to_string())
                    .width(18)
                    .height(8);
            });
    }

    #[tessera]
    fn lazy_column_scrolled_layout_case() {
        let controller = remember(LazyListController::new);
        let target_position = PxPosition::new(Px::ZERO, Px::new(-5));
        if controller.with(|c| c.scroll_controller().child_position()) != target_position {
            controller.with_mut(|c| {
                c.scroll_controller_mut()
                    .set_scroll_position(target_position);
            });
        }

        lazy_column()
            .modifier(Modifier::new().constrain(
                Some(AxisConstraint::exact(Px::new(60))),
                Some(AxisConstraint::exact(Px::new(39))),
            ))
            .controller(controller)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .item_spacing(Px::new(3).into())
            .estimated_item_size(Px::new(10).into())
            .content_padding(Px::new(4).into())
            .item(|| {
                fixed_test_box()
                    .tag("lazy_column_scrolled_first".to_string())
                    .width(20)
                    .height(10);
            })
            .item(|| {
                fixed_test_box()
                    .tag("lazy_column_scrolled_second".to_string())
                    .width(18)
                    .height(12);
            })
            .item(|| {
                fixed_test_box()
                    .tag("lazy_column_scrolled_third".to_string())
                    .width(16)
                    .height(8);
            });
    }

    #[tessera]
    fn lazy_column_sticky_layout_case() {
        let controller = remember(LazyListController::new);
        let target_position = PxPosition::new(Px::ZERO, Px::new(-6));
        if controller.with(|c| c.scroll_controller().child_position()) != target_position {
            controller.with_mut(|c| {
                c.scroll_controller_mut()
                    .set_scroll_position(target_position);
            });
        }

        lazy_column()
            .modifier(Modifier::new().constrain(
                Some(AxisConstraint::exact(Px::new(60))),
                Some(AxisConstraint::exact(Px::new(38))),
            ))
            .controller(controller)
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .item_spacing(Px::new(3).into())
            .estimated_item_size(Px::new(10).into())
            .content_padding(Px::new(4).into())
            .sticky_header(|| {
                fixed_test_box()
                    .tag("lazy_column_sticky_header".to_string())
                    .width(20)
                    .height(10);
            })
            .item(|| {
                fixed_test_box()
                    .tag("lazy_column_sticky_body".to_string())
                    .width(18)
                    .height(12);
            })
            .item(|| {
                fixed_test_box()
                    .tag("lazy_column_sticky_tail".to_string())
                    .width(16)
                    .height(8);
            });
    }

    #[tessera]
    fn lazy_column_non_stretch_cross_axis_case() {
        lazy_column()
            .modifier(Modifier::new().constrain(
                Some(AxisConstraint::exact(Px::new(60))),
                Some(AxisConstraint::exact(Px::new(50))),
            ))
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .estimated_item_size(Px::new(10).into())
            .content_padding(Px::new(4).into())
            .item(|| {
                preferred_constraint_test_box()
                    .tag("lazy_column_non_stretch".to_string())
                    .width(20)
                    .height(10);
            });
    }

    #[tessera]
    fn lazy_column_stable_visible_items_case() {
        let controller = remember(LazyListController::new);
        tessera_ui::launch_once(async move {
            // Frames are pumped every 16.67ms, starting after the launching frame.
            #[allow(clippy::for_unbounded_range)]
            for frame in 1.. {
                tessera_ui::with_frame_time(|_| ()).await;
                let offset = if frame == 1 { 2 } else { 4 };
                let position = PxPosition::new(Px::ZERO, Px::new(-offset));
                controller.with_mut(|c| {
                    c.scroll_controller_mut().set_scroll_position(position);
                });
            }
        });

        material_theme()
            .theme(MaterialTheme::default)
            .child(move || {
                let item_width =
                    controller.with(|c| 20 - c.scroll_controller().child_position().y as i32);
                lazy_column()
                    .modifier(Modifier::new().constrain(
                        Some(AxisConstraint::exact(Px::new(60))),
                        Some(AxisConstraint::exact(Px::new(50))),
                    ))
                    .controller(controller)
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .estimated_item_size(Px::new(20).into())
                    .items(10, move |index| {
                        fixed_test_box()
                            .tag(format!("stable_visible_item_{index}"))
                            .width(item_width)
                            .height(20);
                    });
            });
    }

    #[test]
    fn lazy_column_positions_items_with_padding_and_spacing() {
        let layout = tessera_ui::testing::UiTest::new()
            .viewport(80, 60)
            .content(|| {
                material_theme().child(|| {
                    lazy_column_layout_case();
                })
            })
            .frame();
        layout.node("lazy_column_first").rect(4, 4, 20, 10);
        layout.node("lazy_column_second").rect(4, 17, 18, 12);
        layout.node("lazy_column_third").rect(4, 32, 16, 8);
    }

    #[test]
    fn lazy_row_positions_items_with_padding_and_spacing() {
        let layout = tessera_ui::testing::UiTest::new()
            .viewport(90, 40)
            .content(|| {
                material_theme().child(|| {
                    lazy_row_layout_case();
                })
            })
            .frame();
        layout.node("lazy_row_first").rect(4, 4, 20, 10);
        layout.node("lazy_row_second").rect(27, 4, 15, 12);
        layout.node("lazy_row_third").rect(45, 4, 18, 8);
    }

    #[test]
    fn lazy_column_scroll_offset_repositions_visible_items() {
        let layout = tessera_ui::testing::UiTest::new()
            .viewport(80, 60)
            .content(|| {
                material_theme().child(|| {
                    lazy_column_scrolled_layout_case();
                })
            })
            .frame();
        layout
            .node("lazy_column_scrolled_first")
            .rect(4, -1, 20, 10);
        layout
            .node("lazy_column_scrolled_second")
            .rect(4, 12, 18, 12);
        layout.node("lazy_column_scrolled_third").rect(4, 27, 16, 8);
    }

    #[test]
    fn lazy_column_sticky_header_stays_pinned_to_padding() {
        let layout = tessera_ui::testing::UiTest::new()
            .viewport(80, 50)
            .content(|| {
                material_theme().child(|| {
                    lazy_column_sticky_layout_case();
                })
            })
            .frame();
        layout.node("lazy_column_sticky_header").rect(4, 4, 20, 10);
        layout.node("lazy_column_sticky_body").rect(4, 11, 18, 12);
        layout.node("lazy_column_sticky_tail").rect(4, 26, 16, 8);
    }

    #[test]
    fn lazy_column_non_stretch_cross_axis_does_not_force_exact_parent_width() {
        tessera_ui::testing::UiTest::new()
            .viewport(80, 60)
            .content(|| {
                material_theme().child(|| {
                    lazy_column_non_stretch_cross_axis_case();
                })
            })
            .frame()
            .node("lazy_column_non_stretch")
            .rect(4, 4, 20, 10);
    }

    #[test]
    fn lazy_column_reflects_updates_to_visible_item_content() {
        let mut session = tessera_ui::testing::UiTest::new()
            .content(lazy_column_stable_visible_items_case)
            .viewport(80, 60);

        session.frame().node("stable_visible_item_0").width(20);
        session.frames(1).node("stable_visible_item_0").width(22);
        session.frames(1).node("stable_visible_item_0").width(24);
    }

    #[tessera]
    fn auto_estimated_large_feed_fixture(
        observed: tessera_ui::testing::TestProbe<Option<State<LazyListController>>>,
    ) {
        let controller = remember(LazyListController::new);
        observed.set(Some(controller));
        let items = RenderSlotWith::new(|index| {
            let height = if index >= 90 { 120 } else { 70 };
            fixed_test_box()
                .tag(format!("auto_feed_{index}"))
                .width(120)
                .height(height);
        });
        material_theme().child(move || {
            lazy_column()
                .modifier(Modifier::new().size(Dp(200.0), Dp(420.0)))
                .controller(controller)
                .scrollbar_behavior(crate::md3::scrollable::ScrollBarBehavior::Hidden)
                .items_with_key_shared(300, |index| index, items);
        });
    }

    #[test]
    fn omitted_estimated_item_size_learns_running_mean_and_anchors_fast_scrolls() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        crate::test_utils::run_isolated_test(
            "md3::lazy_list::tests::omitted_estimated_item_size_learns_running_mean_and_anchors_fast_scrolls",
            || {
                tessera_ui::dp::set_scale_factor(1.0);
                let observed = tessera_ui::testing::TestProbe::default();
                let mut session = tessera_ui::testing::UiTest::new()
                    .content(|| auto_estimated_large_feed_fixture(observed.clone()))
                    .viewport(240, 480);
                session.frame();
                let initial_builds = session
                    .work()
                    .count("fixed_test_box", tessera_ui::testing::WorkPhase::Build);
                assert!(
                    initial_builds <= 16,
                    "omitting estimated_item_size must not compose hundreds of 1px items: {initial_builds}"
                );
                let controller = observed.get().expect("list controller");
                let (effective_est, total_main) = controller.with(|state| {
                    let est = state.cache.effective_estimated_main();
                    (est, state.cache.total_main_size(est, Px::ZERO))
                });
                assert_eq!(effective_est, Px(70));
                assert_eq!(total_main, Px(21_000));

                // Fast scroll deep into unmeasured taller cards (index 100, offset 7000px).
                controller.with_mut(|state| state.scroll_to(Dp::ZERO, Dp(7000.0)));
                let snapshot = session.frames(2);
                // Item 100 was the top visible anchor at y=0 before auto-estimate rebased
                // unmeasured items 9..99 upward; anchor compensation keeps item 100 pinned at y=0.
                snapshot.node("auto_feed_100").position(0, 0);
                let updated_est = controller.with(|state| state.cache.effective_estimated_main());
                assert!(
                    updated_est > Px(70),
                    "running mean must adapt upward after encountering 120px cards: {updated_est:?}"
                );
            },
        );
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[path = "lazy_list_retention_tests.rs"]
mod retention_tests;
