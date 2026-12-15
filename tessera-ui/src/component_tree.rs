mod calls;
mod constraint;
mod node;
pub(crate) mod node_map;
mod pointer;
mod replay;
mod scene;

use std::{
    cell::{Cell, RefCell},
    collections::{BinaryHeap, VecDeque},
    num::NonZero,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use smallvec::SmallVec;
use tracing::{debug, warn};

use crate::{
    NodeId, PxRect,
    clipboard::{self, ClipboardInput, ClipboardResponse, QueuedClipboardAction},
    cursor::{CursorEventContent, MOUSE_POINTER_ID, PointerChange, PressKeyEventType},
    focus::{
        FocusDirection, FocusHandleId, FocusOwner, PendingFocusCallbackInvocation, bind_focus_owner,
    },
    keyboard_state::QueuedInput,
    layout::{LayoutPolicyHandle, RenderInput},
    modifier::{
        DrawModifierContent, DrawModifierContext, Modifier, ModifierChanges, OrderedModifierAction,
        PointerInputModifierNode,
    },
    px::{PxPosition, PxSize},
    render_graph::RenderGraph,
    runtime::{
        LayoutDirtyNodes, RuntimePhase, StructureReconcileResult, TesseraRuntime,
        push_current_component_instance_key, push_current_node_with_instance_logic_id, push_phase,
    },
    time::Instant,
};

pub use constraint::{AxisConstraint, Constraint, ParentConstraint};
pub use node::{
    ComputedData, GloballyPositionedHandler, ImeInput, ImeRequest, ImeSession, KeyboardInput,
    MeasurementError, PointerEventPass, PointerInput, PointerInputHandlerFn,
};

pub(crate) use calls::{CallId, EmittedNode, SnapshotUpdate};
pub(crate) use node::{
    ComponentNode, ComponentNodeMetaData, ComponentNodeMetaDatas, ComponentNodeTree, NodeRole,
    WindowDragRequest, WindowRequests, direct_layout_children, measure_node, sibling_index,
};
pub(crate) use scene::RetainedScene;

#[cfg(feature = "profiling")]
use crate::profiler::{NodeMeta, Phase as ProfilerPhase, ScopeGuard as ProfilerScopeGuard};

#[derive(Clone, Default)]
pub(crate) struct ContainerSnapshotData {
    children: node::CachedLayoutChildren,
    pub placements: Vec<(u64, PxPosition)>,
    pub base_placements: Vec<(u64, PxPosition)>,
}

#[derive(Clone)]
pub(crate) struct LayoutSnapshotEntry {
    pub constraint_key: Constraint,
    pub consumed_insets: crate::Insets,
    pub size: ComputedData,
    pub container: Option<Box<ContainerSnapshotData>>,
    pub intrinsic_dependencies: bool,
    pub draw_layout: NodeDrawLayout,
}

impl LayoutSnapshotEntry {
    #[inline]
    pub(crate) fn child_entries(&self) -> &[(u64, crate::layout::ChildMeasure)] {
        self.container
            .as_deref()
            .map_or(&[], |c| c.children.entries())
    }

    #[inline]
    pub(crate) fn placements(&self) -> &[(u64, PxPosition)] {
        self.container
            .as_deref()
            .map_or(&[], |c| c.placements.as_slice())
    }

    #[inline]
    pub(crate) fn base_placements(&self) -> &[(u64, PxPosition)] {
        self.container
            .as_deref()
            .map_or(&[], |c| c.base_placements.as_slice())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DrawLayoutBounds {
    pub position: PxPosition,
    pub size: ComputedData,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) enum DrawLayoutLayers {
    #[default]
    Empty,
    One(Option<DrawLayoutBounds>),
    Two([Option<DrawLayoutBounds>; 2]),
    Wide(Arc<[Option<DrawLayoutBounds>]>),
}

impl DrawLayoutLayers {
    #[inline]
    pub(crate) fn as_slice(&self) -> &[Option<DrawLayoutBounds>] {
        match self {
            Self::Empty => &[],
            Self::One(layer) => std::slice::from_ref(layer),
            Self::Two(layers) => layers.as_slice(),
            Self::Wide(layers) => layers.as_ref(),
        }
    }

    #[inline]
    pub(crate) fn from_slice(layers: &[Option<DrawLayoutBounds>], previous: Option<&Self>) -> Self {
        match layers {
            [] => Self::Empty,
            [a] => Self::One(*a),
            [a, b] => Self::Two([*a, *b]),
            _ => {
                if let Some(Self::Wide(prev)) = previous
                    && prev.as_ref() == layers
                {
                    return Self::Wide(Arc::clone(prev));
                }
                Self::Wide(Arc::from(layers))
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct NodeDrawLayout {
    // Typical 1-2 modifier chains stay inline; wider chains share an immutable
    // Arc slice across cached frames.
    pub layers: DrawLayoutLayers,
    pub base_constraint: Constraint,
    pub base_size: ComputedData,
}

impl Default for NodeDrawLayout {
    fn default() -> Self {
        Self {
            layers: DrawLayoutLayers::Empty,
            base_constraint: Constraint::NONE,
            base_size: ComputedData::ZERO,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SnapshotUpdateResult {
    Unchanged,
    Updated,
    NonCacheable,
    FallbackInsert,
}

#[derive(Default)]
pub(crate) struct LayoutSnapshotMap {
    entries: HashMap<u64, Arc<LayoutSnapshotEntry>>,
    deferred: HashMap<u64, DeferredLayoutInvalidation>,
}

#[derive(Clone, Default)]
pub(crate) struct DeferredLayoutInvalidation {
    pub measure: bool,
    pub placement: bool,
    pub children: HashSet<u64>,
}

impl LayoutSnapshotMap {
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.deferred.clear();
    }

    pub(crate) fn remove(&mut self, instance_key: &u64) -> Option<Arc<LayoutSnapshotEntry>> {
        self.deferred.remove(instance_key);
        self.entries.remove(instance_key)
    }

    pub(crate) fn insert(&mut self, instance_key: u64, entry: LayoutSnapshotEntry) {
        self.deferred.remove(&instance_key);
        if let Some(existing) = self.entries.get_mut(&instance_key)
            && let Some(slot) = Arc::get_mut(existing)
        {
            *slot = entry;
            return;
        }
        self.entries.insert(instance_key, Arc::new(entry));
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn try_update_in_place(
        &mut self,
        instance_key: u64,
        constraint: Constraint,
        consumed_insets: crate::Insets,
        layout_children: &[NodeId],
        tree: &ComponentNodeTree,
        measured: &crate::layout::MeasuredChildren,
        size: ComputedData,
        placements: &mut Vec<(u64, PxPosition)>,
        base_placements: &mut Vec<(u64, PxPosition)>,
        intrinsic_dependencies: bool,
        draw_layout: &mut NodeDrawLayout,
    ) -> SnapshotUpdateResult {
        let Some(existing) = self.entries.get_mut(&instance_key) else {
            return SnapshotUpdateResult::FallbackInsert;
        };
        let is_leaf =
            layout_children.is_empty() && placements.is_empty() && base_placements.is_empty();
        if is_leaf && existing.container.is_none() {
            if existing.constraint_key == constraint
                && existing.consumed_insets == consumed_insets
                && existing.size == size
                && existing.intrinsic_dependencies == intrinsic_dependencies
                && existing.draw_layout == *draw_layout
            {
                if !self.deferred.is_empty() {
                    self.deferred.remove(&instance_key);
                }
                return SnapshotUpdateResult::Unchanged;
            }
            let Some(slot) = Arc::get_mut(existing) else {
                return SnapshotUpdateResult::FallbackInsert;
            };
            if !self.deferred.is_empty() {
                self.deferred.remove(&instance_key);
            }
            slot.constraint_key = constraint;
            slot.consumed_insets = consumed_insets;
            slot.size = size;
            slot.intrinsic_dependencies = intrinsic_dependencies;
            std::mem::swap(&mut slot.draw_layout, draw_layout);
            return SnapshotUpdateResult::Updated;
        }
        let same_scalar = existing.constraint_key == constraint
            && existing.consumed_insets == consumed_insets
            && existing.size == size
            && existing.intrinsic_dependencies == intrinsic_dependencies
            && existing.placements() == placements.as_slice()
            && existing.base_placements() == base_placements.as_slice()
            && existing.draw_layout == *draw_layout;
        if same_scalar {
            let children_match = match existing.container.as_deref() {
                Some(container) => {
                    container
                        .children
                        .matches_measured(layout_children, tree, measured)
                }
                None => layout_children.is_empty(),
            };
            if children_match {
                if !self.deferred.is_empty() {
                    self.deferred.remove(&instance_key);
                }
                return SnapshotUpdateResult::Unchanged;
            }
        }
        let Some(slot) = Arc::get_mut(existing) else {
            return SnapshotUpdateResult::FallbackInsert;
        };
        if is_leaf {
            slot.container = None;
        } else {
            let container = slot
                .container
                .get_or_insert_with(|| Box::new(ContainerSnapshotData::default()));
            match container
                .children
                .try_update_in_place(layout_children, tree, measured)
            {
                None => return SnapshotUpdateResult::NonCacheable,
                Some(false) => return SnapshotUpdateResult::FallbackInsert,
                Some(true) => {}
            }
            std::mem::swap(&mut container.placements, placements);
            if base_placements.is_empty() {
                container.base_placements.clear();
            } else {
                std::mem::swap(&mut container.base_placements, base_placements);
            }
        }
        if !self.deferred.is_empty() {
            self.deferred.remove(&instance_key);
        }
        slot.constraint_key = constraint;
        slot.consumed_insets = consumed_insets;
        slot.size = size;
        slot.intrinsic_dependencies = intrinsic_dependencies;
        std::mem::swap(&mut slot.draw_layout, draw_layout);
        SnapshotUpdateResult::Updated
    }

    pub(crate) fn get_cloned(&self, instance_key: &u64) -> Option<Arc<LayoutSnapshotEntry>> {
        self.entries.get(instance_key).cloned()
    }

    pub(crate) fn update_child_sizes(
        &mut self,
        instance_key: u64,
        updates: &[(usize, ComputedData)],
    ) {
        if let Some(existing) = self.entries.get_mut(&instance_key) {
            let slot = Arc::make_mut(existing);
            if let Some(container) = slot.container.as_deref_mut() {
                for &(index, size) in updates {
                    container.children.update_child_size(index, size);
                }
            }
        }
    }
}

pub(crate) fn nearest_replay_boundary_instance_key(
    node_id: NodeId,
    tree: &ComponentNodeTree,
) -> u64 {
    tree.get(node_id).map_or(0, |node| node.get().instance_key)
}

pub(crate) fn clear_layout_snapshots() {
    TesseraRuntime::with_mut(|runtime| {
        runtime.component_tree.clear_layout_snapshots();
    });
}

pub(crate) fn flush_pending_globally_positioned_callbacks() {
    let invocations = TesseraRuntime::with_mut(|runtime| {
        runtime
            .component_tree
            .take_pending_globally_positioned_invocations()
    });
    for (handler, rect) in invocations {
        handler.call(rect);
    }
    TesseraRuntime::with_mut(|runtime| runtime.component_tree.focus_owner_mut().finish_layout());
}

#[derive(Clone, Copy)]
pub(crate) struct LayoutContext<'a> {
    pub consumed_insets: &'a Cell<crate::Insets>,
    pub state_reader_instance_key: Option<u64>,
    pub session: Option<&'a crate::RuntimeSession>,
    snapshots: *mut LayoutSnapshotMap,
    dirty_paths: Option<&'a node_map::DenseNodeMap<DirtyLayoutPath>>,
    diagnostics: *mut LayoutDiagnosticsCollector,
    pub intrinsic: bool,
}

struct DirtyLayoutPath {
    measure: bool,
    placement: bool,
    children: SmallVec<[NodeId; 1]>,
}

#[cfg_attr(not(feature = "profiling"), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default)]
/// Work counts collected while laying out a frame in a headless UI test.
pub struct LayoutFrameDiagnostics {
    /// Nodes whose window geometry changed.
    pub geometry_nodes_updated: u64,
    /// Nodes visited while resolving window geometry.
    pub geometry_nodes_visited: u64,
    /// Child measurements checked for invalidation.
    pub measure_dirty_children_checked: u64,
    /// Nodes whose pointer state was updated.
    pub pointer_nodes_updated: u64,
    /// Nodes receiving pointer dispatch.
    pub pointer_nodes_dispatched: u64,
    /// Nodes considered during pointer hit testing.
    pub pointer_hit_test_candidates: u64,
    /// Nodes whose paint commands were recorded.
    pub paint_nodes_recorded: u64,
    /// Nodes whose retained scene drawing changed.
    pub scene_nodes_updated: u64,
    /// Accessibility nodes whose published data changed.
    pub accessibility_nodes_updated: u64,
    /// Nodes changed by component parameters.
    pub dirty_nodes_param: u64,
    /// Nodes changed by tree structure.
    pub dirty_nodes_structural: u64,
    /// Dirty nodes together with their affected ancestors.
    pub dirty_nodes_with_ancestors: u64,
    /// Time spent finding affected layout ancestors, in nanoseconds.
    pub dirty_expand_ns: u64,
    /// Calls made to the layout measurement entry point.
    pub measure_node_calls: u64,
    /// Measurements skipped because the subtree was unchanged.
    pub cache_hits_direct: u64,
    /// Measurements reused after checking descendant changes.
    pub cache_hits_boundary: u64,
    /// Measurements without a reusable prior result.
    pub cache_miss_no_entry: u64,
    /// Measurements invalidated by changed constraints.
    pub cache_miss_constraint: u64,
    /// Measurements invalidated by changed node inputs.
    pub cache_miss_dirty_self: u64,
    /// Measurements invalidated by child size dependencies.
    pub cache_miss_child_size: u64,
    /// Measured or repositioned results stored for reuse.
    pub cache_store_count: u64,
    /// Results discarded because their commands cannot be reused.
    pub cache_drop_non_cacheable_count: u64,
}

impl LayoutFrameDiagnostics {
    pub(crate) fn accumulate_pass(&mut self, pass: Self) {
        self.geometry_nodes_updated += pass.geometry_nodes_updated;
        self.geometry_nodes_visited += pass.geometry_nodes_visited;
        self.measure_dirty_children_checked += pass.measure_dirty_children_checked;
        self.pointer_nodes_updated += pass.pointer_nodes_updated;
        // Pointer selection is already deduplicated across the frame.
        self.pointer_nodes_dispatched = pass.pointer_nodes_dispatched;
        self.pointer_hit_test_candidates += pass.pointer_hit_test_candidates;
        self.paint_nodes_recorded += pass.paint_nodes_recorded;
        self.scene_nodes_updated += pass.scene_nodes_updated;
        self.accessibility_nodes_updated += pass.accessibility_nodes_updated;
        self.dirty_nodes_param += pass.dirty_nodes_param;
        self.dirty_nodes_structural += pass.dirty_nodes_structural;
        self.dirty_nodes_with_ancestors += pass.dirty_nodes_with_ancestors;
        self.dirty_expand_ns += pass.dirty_expand_ns;
        self.measure_node_calls += pass.measure_node_calls;
        self.cache_hits_direct += pass.cache_hits_direct;
        self.cache_hits_boundary += pass.cache_hits_boundary;
        self.cache_miss_no_entry += pass.cache_miss_no_entry;
        self.cache_miss_constraint += pass.cache_miss_constraint;
        self.cache_miss_dirty_self += pass.cache_miss_dirty_self;
        self.cache_miss_child_size += pass.cache_miss_child_size;
        self.cache_store_count += pass.cache_store_count;
        self.cache_drop_non_cacheable_count += pass.cache_drop_non_cacheable_count;
    }
}

#[derive(Default)]
pub(crate) struct LayoutDiagnosticsCollector {
    measure_dirty_children_checked: u64,
    measure_node_calls: u64,
    cache_hits_direct: u64,
    cache_hits_boundary: u64,
    cache_miss_no_entry: u64,
    cache_miss_constraint: u64,
    cache_miss_dirty_self: u64,
    cache_miss_child_size: u64,
    cache_store_count: u64,
    cache_drop_non_cacheable_count: u64,
}

impl LayoutDiagnosticsCollector {
    fn snapshot(
        &self,
        dirty_nodes_param: u64,
        dirty_nodes_structural: u64,
        dirty_nodes_with_ancestors: u64,
        dirty_expand_ns: u64,
    ) -> LayoutFrameDiagnostics {
        let cache_hits_direct = self.cache_hits_direct;
        let cache_hits_boundary = self.cache_hits_boundary;
        LayoutFrameDiagnostics {
            geometry_nodes_updated: 0,
            geometry_nodes_visited: 0,
            measure_dirty_children_checked: self.measure_dirty_children_checked,
            pointer_nodes_updated: 0,
            pointer_nodes_dispatched: 0,
            pointer_hit_test_candidates: 0,
            paint_nodes_recorded: 0,
            scene_nodes_updated: 0,
            accessibility_nodes_updated: 0,
            dirty_nodes_param,
            dirty_nodes_structural,
            dirty_nodes_with_ancestors,
            dirty_expand_ns,
            measure_node_calls: self.measure_node_calls,
            cache_hits_direct,
            cache_hits_boundary,
            cache_miss_no_entry: self.cache_miss_no_entry,
            cache_miss_constraint: self.cache_miss_constraint,
            cache_miss_dirty_self: self.cache_miss_dirty_self,
            cache_miss_child_size: self.cache_miss_child_size,
            cache_store_count: self.cache_store_count,
            cache_drop_non_cacheable_count: self.cache_drop_non_cacheable_count,
        }
    }
}

impl LayoutContext<'_> {
    pub(crate) fn with_consumed_insets<R>(
        &self,
        insets: crate::Insets,
        measure: impl FnOnce() -> R,
    ) -> R {
        struct Restore<'a>(&'a Cell<crate::Insets>, crate::Insets);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        let _restore = Restore(self.consumed_insets, self.consumed_insets.replace(insets));
        measure()
    }

    fn new<'a>(
        consumed_insets: &'a Cell<crate::Insets>,
        session: Option<&'a crate::RuntimeSession>,
        snapshots: &'a mut LayoutSnapshotMap,
        dirty_paths: &'a node_map::DenseNodeMap<DirtyLayoutPath>,
        diagnostics: &'a mut LayoutDiagnosticsCollector,
    ) -> LayoutContext<'a> {
        LayoutContext {
            consumed_insets,
            state_reader_instance_key: None,
            session,
            snapshots,
            dirty_paths: Some(dirty_paths),
            diagnostics,
            intrinsic: false,
        }
    }

    pub(crate) fn intrinsic_probe<'a>(
        consumed_insets: &'a Cell<crate::Insets>,
        snapshots: &'a mut LayoutSnapshotMap,
        diagnostics: &'a mut LayoutDiagnosticsCollector,
        parent: Option<&'a LayoutContext<'_>>,
    ) -> LayoutContext<'a> {
        LayoutContext {
            consumed_insets,
            state_reader_instance_key: crate::runtime::current_measured_node_instance_key(),
            session: parent.and_then(|parent| parent.session),
            snapshots,
            dirty_paths: None,
            diagnostics: parent.map_or(diagnostics, |parent| parent.diagnostics),
            intrinsic: true,
        }
    }

    #[inline]
    pub(crate) fn snapshot_ref(&self, instance_key: u64) -> Option<&LayoutSnapshotEntry> {
        // SAFETY: Layout snapshots are owned by the single-threaded compute
        // pass; caller must not mutate `self.snapshots` while holding this ref.
        unsafe {
            (*self.snapshots)
                .entries
                .get(&instance_key)
                .map(Arc::as_ref)
        }
    }

    #[inline]
    pub(crate) fn snapshot(&self, instance_key: u64) -> Option<Arc<LayoutSnapshotEntry>> {
        // SAFETY: Layout snapshots are owned by the single-threaded compute
        // pass. The pointer is created from a unique mutable borrow for the
        // duration of the pass and only accessed on the same thread.
        unsafe { (*self.snapshots).get_cloned(&instance_key) }
    }

    #[inline]
    pub(crate) fn update_snapshot_child_sizes(
        &self,
        instance_key: u64,
        updates: &[(usize, ComputedData)],
    ) {
        // SAFETY: See `snapshot`.
        unsafe { (*self.snapshots).update_child_sizes(instance_key, updates) }
    }

    #[inline]
    pub(crate) fn deferred_invalidation(
        &self,
        instance_key: u64,
    ) -> Option<DeferredLayoutInvalidation> {
        // SAFETY: See `snapshot`.
        unsafe {
            let deferred = &(*self.snapshots).deferred;
            if deferred.is_empty() {
                return None;
            }
            deferred.get(&instance_key).cloned()
        }
    }

    #[inline]
    pub(crate) fn acknowledge_deferred_invalidation(&self, instance_key: u64) {
        // SAFETY: See `snapshot`.
        unsafe {
            let deferred = &mut (*self.snapshots).deferred;
            if !deferred.is_empty() {
                deferred.remove(&instance_key);
            }
        }
    }

    #[inline]
    pub(crate) fn insert_snapshot(&self, instance_key: u64, entry: LayoutSnapshotEntry) {
        // SAFETY: See `snapshot`.
        unsafe {
            (*self.snapshots).insert(instance_key, entry);
        }
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn try_update_placement_snapshot_in_place(
        &self,
        instance_key: u64,
        constraint: Constraint,
        consumed_insets: crate::Insets,
        size: ComputedData,
        placements: &mut Vec<(u64, PxPosition)>,
        base_placements: &mut Vec<(u64, PxPosition)>,
        draw_layout: &mut NodeDrawLayout,
    ) -> bool {
        // SAFETY: See `snapshot`.
        unsafe {
            let Some(arc) = (*self.snapshots).entries.get_mut(&instance_key) else {
                return false;
            };
            let Some(entry) = Arc::get_mut(arc) else {
                return false;
            };
            entry.constraint_key = constraint;
            entry.consumed_insets = consumed_insets;
            entry.size = size;
            if !placements.is_empty() || !base_placements.is_empty() {
                let container = entry
                    .container
                    .get_or_insert_with(|| Box::new(ContainerSnapshotData::default()));
                std::mem::swap(&mut container.placements, placements);
                std::mem::swap(&mut container.base_placements, base_placements);
            } else if let Some(container) = entry.container.as_deref_mut() {
                container.placements.clear();
                container.base_placements.clear();
            }
            std::mem::swap(&mut entry.draw_layout, draw_layout);
            (*self.snapshots).deferred.remove(&instance_key);
            true
        }
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn try_update_snapshot_in_place(
        &self,
        instance_key: u64,
        constraint: Constraint,
        consumed_insets: crate::Insets,
        layout_children: &[NodeId],
        tree: &ComponentNodeTree,
        measured: &crate::layout::MeasuredChildren,
        size: ComputedData,
        placements: &mut Vec<(u64, PxPosition)>,
        base_placements: &mut Vec<(u64, PxPosition)>,
        intrinsic_dependencies: bool,
        draw_layout: &mut NodeDrawLayout,
    ) -> SnapshotUpdateResult {
        // SAFETY: See `snapshot`.
        unsafe {
            (*self.snapshots).try_update_in_place(
                instance_key,
                constraint,
                consumed_insets,
                layout_children,
                tree,
                measured,
                size,
                placements,
                base_placements,
                intrinsic_dependencies,
                draw_layout,
            )
        }
    }

    #[inline]
    pub(crate) fn remove_snapshot(&self, instance_key: u64) {
        // SAFETY: See `snapshot`.
        unsafe {
            (*self.snapshots).remove(&instance_key);
        }
    }

    #[inline]
    pub(crate) fn inc_measure_node_calls(&self) {
        // SAFETY: Layout diagnostics are owned by the single-threaded compute
        // pass. The pointer is created from a unique mutable borrow for
        // the duration of that pass and is only accessed on the same
        // thread during recursive layout measurement.
        unsafe {
            (*self.diagnostics).measure_node_calls += 1;
        }
    }

    pub(crate) fn inc_dirty_child_checked(&self) {
        // SAFETY: See `inc_measure_node_calls`.
        unsafe {
            (*self.diagnostics).measure_dirty_children_checked += 1;
        }
    }

    #[inline]
    pub(crate) fn inc_cache_hit_direct(&self) {
        unsafe {
            (*self.diagnostics).cache_hits_direct += 1;
        }
    }

    #[inline]
    pub(crate) fn inc_cache_hit_boundary(&self) {
        unsafe {
            (*self.diagnostics).cache_hits_boundary += 1;
        }
    }

    #[inline]
    pub(crate) fn inc_cache_miss_no_entry(&self) {
        unsafe {
            (*self.diagnostics).cache_miss_no_entry += 1;
        }
    }

    #[inline]
    pub(crate) fn inc_cache_miss_constraint(&self) {
        unsafe {
            (*self.diagnostics).cache_miss_constraint += 1;
        }
    }

    #[inline]
    pub(crate) fn inc_cache_miss_dirty_self(&self) {
        unsafe {
            (*self.diagnostics).cache_miss_dirty_self += 1;
        }
    }

    #[inline]
    pub(crate) fn inc_cache_miss_child_size(&self) {
        unsafe {
            (*self.diagnostics).cache_miss_child_size += 1;
        }
    }

    #[inline]
    pub(crate) fn inc_cache_store_count(&self) {
        unsafe {
            (*self.diagnostics).cache_store_count += 1;
        }
    }

    #[inline]
    pub(crate) fn inc_cache_drop_non_cacheable_count(&self) {
        unsafe {
            (*self.diagnostics).cache_drop_non_cacheable_count += 1;
        }
    }
}

pub(crate) struct ComputeParams {
    pub screen_size: PxSize,
    pub cursor_position: Option<PxPosition>,
    pub pointer_changes: Vec<PointerChange>,
    pub keyboard_events: Vec<QueuedInput>,
    pub ime_events: Vec<QueuedInput<crate::ime_state::ImeEvent>>,
    pub retry_focus_move: Option<FocusDirection>,
    pub retry_focus_reveal: bool,
    pub modifiers: winit::keyboard::ModifiersState,
    pub layout_dirty_nodes: LayoutDirtyNodes,
}

#[derive(Default)]
pub(crate) struct ComputeTimings {
    pub(crate) record: Duration,
    pub(crate) scene: Duration,
    pub(crate) input: Duration,
}

#[derive(Debug)]
pub(crate) enum ComputeMode {
    Full,
    #[cfg(any(test, feature = "testing"))]
    LayoutOnly,
}

struct GlobalPositionSnapshot {
    geometry: node::GeometryObservation,
    handlers: SmallVec<[GloballyPositionedHandler; 2]>,
}

enum QueuedFocusedInput {
    Keyboard(QueuedInput),
    Clipboard(QueuedClipboardAction),
    Ime(QueuedInput<crate::ime_state::ImeEvent>),
}

impl QueuedFocusedInput {
    fn sequence(&self) -> u64 {
        match self {
            Self::Keyboard(event) => event.sequence,
            Self::Clipboard(event) => event.sequence,
            Self::Ime(event) => event.sequence,
        }
    }
}

pub(super) struct BuildNodeQueue {
    stack: Vec<indextree::NodeId>,
    top: std::rc::Rc<std::cell::Cell<Option<indextree::NodeId>>>,
}

impl BuildNodeQueue {
    fn new() -> Self {
        Self {
            stack: Vec::new(),
            top: std::rc::Rc::new(std::cell::Cell::new(None)),
        }
    }

    #[inline]
    pub(super) fn top_cell(&self) -> std::rc::Rc<std::cell::Cell<Option<indextree::NodeId>>> {
        std::rc::Rc::clone(&self.top)
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    #[inline]
    pub(super) fn last(&self) -> Option<&indextree::NodeId> {
        self.stack.last()
    }

    #[inline]
    pub(super) fn push(&mut self, id: indextree::NodeId) {
        self.stack.push(id);
        self.top.set(Some(id));
    }

    #[inline]
    pub(super) fn pop(&mut self) -> Option<indextree::NodeId> {
        let popped = self.stack.pop();
        self.top.set(self.stack.last().copied());
        popped
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.stack.clear();
        self.top.set(None);
    }

    #[inline]
    pub(super) fn take_vec(&mut self) -> Vec<indextree::NodeId> {
        let taken = std::mem::take(&mut self.stack);
        self.top.set(None);
        taken
    }

    #[inline]
    pub(super) fn replace_vec(&mut self, next: Vec<indextree::NodeId>) -> Vec<indextree::NodeId> {
        let top = next.last().copied();
        let prev = std::mem::replace(&mut self.stack, next);
        self.top.set(top);
        prev
    }

    #[inline]
    pub(super) fn set_vec(&mut self, next: Vec<indextree::NodeId>) {
        self.top.set(next.last().copied());
        self.stack = next;
    }
}

pub struct ComponentTree {
    tree: indextree::Arena<ComponentNode>,
    metadatas: ComponentNodeMetaDatas,
    layout_snapshots: LayoutSnapshotMap,
    frame_scene: scene::FrameScene,
    pointer_index: pointer::PointerIndex,
    accessibility_index: crate::accessibility::AccessibilityIndex,
    #[cfg(feature = "profiling")]
    profiler_nodes_cache: HashMap<NodeId, NodeMeta>,
    #[cfg(feature = "profiling")]
    profiler_dirty_nodes: HashSet<NodeId>,
    scale_factor_bits: u64,
    node_queue: BuildNodeQueue,
    replay_range: Option<ReplayRange>,
    replay_insertions: ReplayInsertions,
    recycled_replace_result: ReplayReplaceResult,
    dirty_layout_paths: node_map::DenseNodeMap<DirtyLayoutPath>,
    recycled_dirty_path_vecs: Vec<SmallVec<[NodeId; 1]>>,
    relayout_roots: Vec<NodeId>,
    previous_replay_retained_count: usize,
    replay_ancestry: replay::ReplayAncestry,
    replay_changed_parents: HashSet<NodeId>,
    calls: calls::CallTable,
    node_ids_by_instance_key: HashMap<u64, indextree::NodeId>,
    changed_frame_nodes: node_map::DenseNodeSet,
    removed_frame_nodes: node_map::DenseNodeSet,
    previous_structure_change_counts: [usize; 2],
    removed_focus_owners: HashSet<u64>,
    active_pointer_paths: HashMap<u64, Vec<u64>>,
    active_pointers: HashMap<u64, ActivePointer>,
    pointer_work: (u64, HashSet<u64>),
    focus_owner: FocusOwner,
    pending_focused_input: VecDeque<QueuedFocusedInput>,
    last_global_rects: HashMap<u64, GlobalPositionSnapshot>,
    observer_viewport: Option<PxSize>,
    position_observer_nodes: HashSet<NodeId>,
    window_observer_nodes: HashSet<NodeId>,
    pending_position_observers: HashSet<NodeId>,
    observer_spaces: HashMap<NodeId, u64>,
    space_observers: HashMap<u64, HashSet<NodeId>>,
    pending_globally_positioned_invocations:
        Vec<(GloballyPositionedHandler, node::GeometryObservation)>,
    /// Nodes configured as popup roots; stale entries are pruned per frame.
    popups: HashSet<NodeId>,
    popup_sequence: u64,
    has_emitted_draw_nodes: bool,
    popup_layers: PopupLayers,
}

#[derive(Clone, Copy)]
struct ActivePointer {
    position: Option<PxPosition>,
    button: PressKeyEventType,
}

/// Popup roots of the current frame in stacking order.
#[derive(Default)]
struct PopupLayers {
    ordered: Vec<NodeId>,
    /// The topmost placed modal popup; content outside it is blocked.
    modal: Option<NodeId>,
    back: HashMap<NodeId, crate::system_back::DismissRegistration>,
    /// Open modal popups, outermost first, with the focus target to restore
    /// when each closes.
    modal_focus: Vec<(NodeId, Option<crate::focus::FocusHandleId>)>,
}

#[derive(Default)]
pub(crate) struct ReplayReplaceResult {
    pub removed_instance_keys: HashSet<u64>,
    pub removed_instance_logic_ids: HashSet<u64>,
    executed_calls: Vec<(u64, u64)>,
    insertions: ReplayInsertions,
}

impl ReplayReplaceResult {
    fn clear(&mut self) {
        self.clear_with_retained_limit(MAX_REPLAY_SCRATCH_CAPACITY);
    }

    fn clear_with_retained_limit(&mut self, retained_limit: usize) {
        clear_replay_set(&mut self.removed_instance_keys);
        clear_replay_set(&mut self.removed_instance_logic_ids);
        self.executed_calls.clear();
        self.insertions.clear_with_retained_limit(retained_limit);
    }

    #[cfg(test)]
    pub(crate) fn executed_keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.executed_calls.iter().map(|&(key, _)| key)
    }

    pub(crate) fn recomposed_logic_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.executed_calls.iter().map(|&(_, logic_id)| logic_id)
    }

    pub(crate) fn retained_count(&self) -> usize {
        self.insertions.retained.len()
    }

    pub(crate) fn inserted_count(&self) -> usize {
        self.insertions.rebuilt.len() + self.retained_count()
    }
}

// A large replacement should not keep large scratch buffers for later small replays.
const MAX_REPLAY_SCRATCH_CAPACITY: usize = 256;
const INLINE_REPLAY_INSERTIONS: usize = 8;

fn clear_replay_set(set: &mut HashSet<u64>) {
    clear_replay_set_with_limit(set, MAX_REPLAY_SCRATCH_CAPACITY);
}

fn clear_replay_set_with_limit(set: &mut HashSet<u64>, limit: usize) {
    if set.capacity() > limit {
        *set = HashSet::default();
    } else {
        set.clear();
    }
}

#[derive(Default)]
struct ReplayIdentities {
    keys: HashSet<u64>,
    logic_ids: HashSet<u64>,
}

impl ReplayIdentities {
    fn insert(&mut self, key: u64, logic_id: u64) {
        self.keys.insert(key);
        self.logic_ids.insert(logic_id);
    }
}

#[derive(Default)]
struct ReplayInsertions {
    rebuilt: SmallVec<[(u64, u64); INLINE_REPLAY_INSERTIONS]>,
    retained: SmallVec<[(u64, u64); INLINE_REPLAY_INSERTIONS]>,
}

impl ReplayInsertions {
    fn clear(&mut self) {
        self.clear_with_retained_limit(MAX_REPLAY_SCRATCH_CAPACITY);
    }

    fn clear_with_retained_limit(&mut self, retained_limit: usize) {
        if self.rebuilt.capacity() > MAX_REPLAY_SCRATCH_CAPACITY {
            self.rebuilt = SmallVec::new();
        } else {
            self.rebuilt.clear();
        }
        if self.retained.capacity() > retained_limit {
            self.retained = SmallVec::new();
        } else {
            self.retained.clear();
        }
    }
}

struct ReplayRange {
    parent: NodeId,
    next_sibling: Option<NodeId>,
}

pub(crate) struct ReplayReplaceContext {
    parent_id: indextree::NodeId,
    previous_queue: Option<Vec<indextree::NodeId>>,
}

pub(crate) struct PreviousBuildNode {
    pub(crate) modifier: Modifier,
    pub(crate) policy: Option<LayoutPolicyHandle>,
    pub(crate) draw: crate::layout::DrawModifierHandle,
    pub(crate) draw_reused: bool,
    fn_name: &'static str,
    children_scale: f32,
    same_parent: bool,
    defer_consumer_change: bool,
    popup_sequence: Option<u64>,
}

pub(crate) struct NodeInput<'a, P = crate::layout::Stack> {
    pub(crate) fn_name: &'static str,
    pub(crate) role: NodeRole,
    pub(crate) instance_logic_id: u64,
    pub(crate) instance_key: u64,
    pub(crate) policy: &'a P,
}

impl<P> NodeInput<'_, P>
where
    P: crate::modifier::LayoutPolicy + Clone + PartialEq,
{
    fn into_node(self) -> ComponentNode {
        let policy = LayoutPolicyHandle::from((*self.policy).clone());
        let layout_node = policy
            .as_policy()
            .isolate_measurement_state()
            .then(|| policy.as_policy().clone_box());
        let extras = layout_node.map(|layout_node| {
            Box::new(node::NodeExtras {
                layout_node: Some(layout_node),
                ..Default::default()
            })
        });
        ComponentNode {
            instance_logic_id: self.instance_logic_id,
            instance_key: self.instance_key,
            layout_policy_input: policy,
            extras,
            ..ComponentNode::new(self.fn_name, self.role)
        }
    }
}

fn has_frame_consumers(node: &ComponentNode) -> bool {
    node.role == NodeRole::Layout
        || node.has_interaction()
        || !node.modifier.is_empty()
        || node.layout_coordinate_space
        || node.children_scale != 1.0
}

impl Default for ComponentTree {
    fn default() -> Self {
        Self::new()
    }
}

impl ComponentTree {
    pub fn new() -> Self {
        let tree = indextree::Arena::new();
        let node_queue = BuildNodeQueue::new();
        let metadatas = ComponentNodeMetaDatas::new();
        Self {
            tree,
            node_queue,
            metadatas,
            layout_snapshots: LayoutSnapshotMap::default(),
            frame_scene: scene::FrameScene::default(),
            pointer_index: pointer::PointerIndex::default(),
            accessibility_index: crate::accessibility::AccessibilityIndex::default(),
            #[cfg(feature = "profiling")]
            profiler_nodes_cache: HashMap::default(),
            #[cfg(feature = "profiling")]
            profiler_dirty_nodes: HashSet::default(),
            scale_factor_bits: crate::dp::scale_factor().to_bits(),
            replay_range: None,
            replay_insertions: ReplayInsertions::default(),
            recycled_replace_result: ReplayReplaceResult::default(),
            dirty_layout_paths: node_map::DenseNodeMap::default(),
            recycled_dirty_path_vecs: Vec::new(),
            relayout_roots: Vec::new(),
            previous_replay_retained_count: 0,
            replay_ancestry: replay::ReplayAncestry::default(),
            replay_changed_parents: HashSet::default(),
            calls: calls::CallTable::default(),
            node_ids_by_instance_key: HashMap::default(),
            changed_frame_nodes: node_map::DenseNodeSet::default(),
            removed_frame_nodes: node_map::DenseNodeSet::default(),
            previous_structure_change_counts: [0; 2],
            removed_focus_owners: HashSet::default(),
            active_pointer_paths: HashMap::default(),
            active_pointers: HashMap::default(),
            pointer_work: (0, HashSet::default()),
            focus_owner: FocusOwner::new(),
            pending_focused_input: VecDeque::new(),
            last_global_rects: HashMap::default(),
            observer_viewport: None,
            position_observer_nodes: HashSet::default(),
            window_observer_nodes: HashSet::default(),
            pending_position_observers: HashSet::default(),
            observer_spaces: HashMap::default(),
            space_observers: HashMap::default(),
            pending_globally_positioned_invocations: Vec::new(),
            popups: HashSet::default(),
            popup_sequence: 0,
            has_emitted_draw_nodes: false,
            popup_layers: PopupLayers::default(),
        }
    }

    pub fn clear(&mut self) {
        crate::runtime::remove_layout_structure(
            &self.node_ids_by_instance_key.keys().copied().collect(),
        );
        self.removed_focus_owners
            .extend(self.node_ids_by_instance_key.keys().copied());
        self.removed_frame_nodes
            .extend(self.node_ids_by_instance_key.values().copied());
        self.changed_frame_nodes.clear();
        self.previous_structure_change_counts = [0; 2];
        #[cfg(feature = "profiling")]
        {
            self.profiler_nodes_cache.clear();
            self.profiler_dirty_nodes.clear();
        }
        self.has_emitted_draw_nodes = false;
        self.tree.clear();
        self.metadatas.clear();
        self.layout_snapshots.clear();
        self.frame_scene = scene::FrameScene::default();
        self.pointer_index = pointer::PointerIndex::default();
        self.stop_accessibility_updates();
        self.node_queue.clear();
        self.replay_range = None;
        self.replay_insertions.clear();
        self.recycled_replace_result = ReplayReplaceResult::default();
        self.previous_replay_retained_count = 0;
        self.replay_ancestry = replay::ReplayAncestry::default();
        self.replay_changed_parents.clear();
        self.calls.clear();
        self.node_ids_by_instance_key.clear();
        self.last_global_rects.clear();
        self.observer_viewport = None;
        self.position_observer_nodes.clear();
        self.window_observer_nodes.clear();
        self.pending_position_observers.clear();
        self.observer_spaces.clear();
        self.space_observers.clear();
        self.pending_globally_positioned_invocations.clear();
        self.popups.clear();
        self.popup_layers = PopupLayers::default();
    }

    pub fn reset(&mut self) {
        self.clear();
        self.active_pointer_paths.clear();
        self.active_pointers.clear();
        self.pointer_work.1.clear();
        self.focus_owner.reset();
        self.pending_focused_input.clear();
        clipboard::clear_requests();
    }

    pub(crate) fn suspend_window_input(&mut self) {
        // Retained gesture handlers must see cancellation before the window and
        // its queued input are discarded. A release could activate a control.
        if let Some(root) = self.tree.get_node_id_at(NonZero::new(1).unwrap()) {
            let now = Instant::now();
            let mut cancellations = self
                .active_pointers
                .iter()
                .map(|(&id, pointer)| {
                    PointerChange::new(
                        now,
                        id,
                        CursorEventContent::Cancelled(pointer.button),
                        crate::cursor::GestureState::Dragged,
                    )
                    .with_position(pointer.position)
                })
                .collect::<Vec<_>>();
            self.dispatch_pointer_input(root, &mut cancellations, &mut None, Default::default());
        }
        self.active_pointer_paths.clear();
        self.active_pointers.clear();
        self.pending_focused_input.clear();
        self.focus_owner.set_owner_focused(false);
        clipboard::clear_requests();
        self.stop_accessibility_updates();
    }

    pub(crate) fn begin_frame_diagnostics(&mut self) {
        self.pointer_work.1.clear();
    }

    pub(crate) fn refresh_scale_factor(&mut self) -> bool {
        let current = crate::dp::scale_factor().to_bits();
        let changed = self.scale_factor_bits != current;
        self.scale_factor_bits = current;
        changed
    }

    pub(crate) fn get(&self, node_id: indextree::NodeId) -> Option<&ComponentNode> {
        self.tree
            .get(node_id)
            .filter(|node| !node.is_removed())
            .map(|node| node.get())
    }

    pub(crate) fn get_mut(&mut self, node_id: indextree::NodeId) -> Option<&mut ComponentNode> {
        self.tree
            .get_mut(node_id)
            .filter(|node| !node.is_removed())
            .map(|node| node.get_mut())
    }

    pub(crate) fn find_node_id_by_instance_key(
        &self,
        instance_key: u64,
    ) -> Option<indextree::NodeId> {
        self.node_ids_by_instance_key.get(&instance_key).copied()
    }

    fn sync_accessibility(&mut self, root: NodeId, immediate: bool) -> usize {
        if !immediate && !self.accessibility_index.is_active() {
            return 0;
        }
        self.accessibility_index.invalidate_geometry_slice(
            self.metadatas.geometry_changed.as_slice(),
            root,
            &self.metadatas,
        );
        self.accessibility_index
            .invalidate_placement_order(&self.metadatas.placement_order_changed);
        self.accessibility_index
            .invalidate_changed_slice(self.metadatas.paint_changed.as_slice());
        if immediate {
            self.accessibility_index
                .update(&self.tree, &self.metadatas, root)
        } else {
            0
        }
    }

    pub(crate) fn accessibility_update(
        &mut self,
        label: Option<&str>,
        full: bool,
    ) -> Option<accesskit::TreeUpdate> {
        let root = self.tree.get_node_id_at(NonZero::new(1)?)?;
        self.accessibility_index.set_label(label, root);
        self.accessibility_index
            .update(&self.tree, &self.metadatas, root);
        self.accessibility_index.tree_update(
            &self.tree,
            self.focus_owner.active_component_node_id(),
            full,
        )
    }

    pub(crate) fn stop_accessibility_updates(&mut self) {
        self.accessibility_index = crate::accessibility::AccessibilityIndex::default();
    }

    pub(crate) fn take_removed_focus_owners(&mut self) -> HashSet<u64> {
        std::mem::take(&mut self.removed_focus_owners)
    }

    pub(crate) fn take_replay_replace_result(&mut self) -> ReplayReplaceResult {
        let mut result = std::mem::take(&mut self.recycled_replace_result);
        if self.replay_insertions.retained.capacity() < result.insertions.retained.capacity() {
            std::mem::swap(&mut self.replay_insertions, &mut result.insertions);
        }
        result
    }

    pub(crate) fn recycle_replay_replace_result(&mut self, mut result: ReplayReplaceResult) {
        let retained_count = result.insertions.retained.len();
        let live_nodes = self.node_ids_by_instance_key.len();
        // Retain large replay sets only when similar-sized replays recur.
        let recent_count = retained_count.min(std::mem::replace(
            &mut self.previous_replay_retained_count,
            retained_count,
        ));
        let retained_limit = recent_count
            .min(live_nodes)
            .max(MAX_REPLAY_SCRATCH_CAPACITY / 2)
            .saturating_mul(2);
        result.clear_with_retained_limit(retained_limit);
        self.recycled_replace_result = result;
    }

    pub(crate) fn finish_replace_subtree(
        &mut self,
        context: ReplayReplaceContext,
        result: &mut ReplayReplaceResult,
    ) {
        result.clear();
        let ReplayReplaceContext {
            parent_id,
            previous_queue,
        } = context;
        if let Some(previous_queue) = previous_queue {
            self.restore_build_queue(previous_queue);
        } else {
            self.node_queue.clear();
        }

        self.detach_replay_suffix(parent_id);
        self.replay_range = None;
        self.finish_replay_root();

        std::mem::swap(&mut self.replay_insertions, &mut result.insertions);
        let ReplayReplaceResult {
            removed_instance_keys,
            removed_instance_logic_ids,
            executed_calls,
            insertions,
        } = result;
        if !self.calls.removed_keys.is_empty() {
            removed_instance_keys.reserve(self.calls.removed_keys.len());
            removed_instance_keys.extend(self.calls.removed_keys.drain(..));
        }
        if !self.calls.removed_logic_ids.is_empty() {
            removed_instance_logic_ids.reserve(self.calls.removed_logic_ids.len());
            removed_instance_logic_ids.extend(self.calls.removed_logic_ids.drain(..));
        }
        executed_calls.append(&mut self.calls.executed);
        if !self.replay_ancestry.detached_roots.is_empty() {
            let rebuilt = &insertions.rebuilt;
            let retained = &insertions.retained;
            let rebuilt_index = (rebuilt.len() > INLINE_REPLAY_INSERTIONS).then(|| {
                let mut identities = ReplayIdentities::default();
                for &(key, logic_id) in rebuilt {
                    identities.insert(key, logic_id);
                }
                identities
            });
            let retained_index = (retained.len() > INLINE_REPLAY_INSERTIONS).then(|| {
                let mut identities = ReplayIdentities::default();
                for &(key, logic_id) in retained {
                    identities.insert(key, logic_id);
                }
                identities
            });

            let mut detached_node_ids = SmallVec::<[_; 8]>::new();
            for &root in self.replay_ancestry.detached_roots.keys() {
                detached_node_ids.extend(root.descendants(&self.tree));
            }
            for &old_id in &detached_node_ids {
                let old = &self.tree[old_id];
                let instance_key = old.get().instance_key;
                let instance_logic_id = old.get().instance_logic_id;
                let previous = self.metadatas.remove(&old_id);
                // A live call that now emits no node keeps its identity and state.
                let call_survives =
                    self.calls.live_logic_id(instance_key) == Some(instance_logic_id);
                let logic_id_survives = call_survives
                    || retained_index.as_ref().map_or_else(
                        || retained.iter().any(|&(_, id)| id == instance_logic_id),
                        |index| index.logic_ids.contains(&instance_logic_id),
                    )
                    || rebuilt_index.as_ref().map_or_else(
                        || rebuilt.iter().any(|&(_, id)| id == instance_logic_id),
                        |index| index.logic_ids.contains(&instance_logic_id),
                    );
                let key_survives = call_survives
                    || retained_index.as_ref().map_or_else(
                        || retained.iter().any(|&(key, _)| key == instance_key),
                        |index| index.keys.contains(&instance_key),
                    )
                    || rebuilt_index.as_ref().map_or_else(
                        || rebuilt.iter().any(|&(key, _)| key == instance_key),
                        |index| index.keys.contains(&instance_key),
                    );
                if !logic_id_survives {
                    removed_instance_logic_ids.insert(instance_logic_id);
                }
                if !key_survives {
                    removed_instance_keys.insert(instance_key);
                } else if self.node_ids_by_instance_key.get(&instance_key) == Some(&old_id) {
                    self.node_ids_by_instance_key.remove(&instance_key);
                } else if instance_key != 0
                    && let Some(previous) = previous
                    && let Some(&new_id) = self.node_ids_by_instance_key.get(&instance_key)
                {
                    let new = &self.tree[new_id];
                    let input_geometry_changed =
                        !old.get().modifier.input_geometry_eq(&new.get().modifier);
                    let old_parent = old
                        .parent()
                        .or_else(|| self.replay_ancestry.detached_roots.get(&old_id).copied());
                    let parent_key = |id: NodeId| self.tree[id].get().instance_key;
                    let same_parent = old_parent.map(parent_key) == new.parent().map(parent_key);
                    let metadata = self.metadatas.entry_or_default(new_id);
                    metadata.computed_data = previous.computed_data;
                    metadata.draw_layout_layers = previous.draw_layout_layers;
                    metadata.draw_base_size = previous.draw_base_size;
                    metadata.rel_position = previous.rel_position;
                    metadata.placement_order = previous.placement_order;
                    metadata.base_abs_position = previous.base_abs_position;
                    metadata.input_transforms = previous.input_transforms;
                    metadata.abs_position = previous.abs_position;
                    metadata.prepared_layout = previous.prepared_layout;
                    metadata.clip_regions = previous.clip_regions;
                    metadata.geometry_initialized =
                        previous.geometry_initialized && !input_geometry_changed;
                    metadata.clips_children = previous.clips_children;
                    metadata.opacity = previous.opacity;
                    metadata.has_shape_clipping = previous.has_shape_clipping;
                    if same_parent && metadata.geometry_initialized {
                        self.metadatas.geometry_dirty.remove(&new_id);
                    }
                }
                self.remove_position_observer(old_id);
                self.removed_frame_nodes.insert(old_id);
                self.changed_frame_nodes.remove(&old_id);
            }
            for &root in self.replay_ancestry.detached_roots.keys() {
                root.remove_subtree(&mut self.tree);
            }
        }
        if !removed_instance_keys.is_empty() {
            if !self.last_global_rects.is_empty() {
                if self.last_global_rects.len() <= removed_instance_keys.len() {
                    self.last_global_rects
                        .retain(|key, _| !removed_instance_keys.contains(key));
                } else {
                    for key in removed_instance_keys.iter() {
                        self.last_global_rects.remove(key);
                    }
                }
            }
            if !self.node_ids_by_instance_key.is_empty() {
                if self.node_ids_by_instance_key.len() <= removed_instance_keys.len() {
                    self.node_ids_by_instance_key
                        .retain(|key, _| !removed_instance_keys.contains(key));
                } else {
                    for key in removed_instance_keys.iter() {
                        self.node_ids_by_instance_key.remove(key);
                    }
                }
            }
            crate::runtime::collect_removed_focus_owners(
                removed_instance_keys,
                &mut self.removed_focus_owners,
            );
            crate::runtime::remove_layout_structure(removed_instance_keys);
        }
        self.replay_ancestry.clear_detached();

        if self.tree[parent_id].get().layout_children_dirty {
            self.replay_changed_parents.insert(parent_id);
        }
    }

    pub(crate) fn finish_replay_round(&mut self) {
        if !self.replay_changed_parents.is_empty() {
            let mut scheduled = std::mem::take(&mut self.replay_changed_parents);
            // Flattened layout children must be current before refreshing their parent.
            let mut pending: BinaryHeap<_> = scheduled
                .iter()
                .map(|&id| (id.ancestors(&self.tree).count(), id))
                .collect();
            while let Some((depth, id)) = pending.pop() {
                #[cfg(feature = "profiling")]
                let previous_len = self.tree[id].get().subtree_len;
                let changed = self.refresh_changed_layout_children(id);
                let node = &self.tree[id];
                let propagate = changed && node.get().role == NodeRole::Group;
                #[cfg(feature = "profiling")]
                let propagate = propagate || previous_len != node.get().subtree_len;
                if propagate
                    && let Some(parent) = node.parent()
                    && scheduled.insert(parent)
                {
                    pending.push((depth - 1, parent));
                }
            }
            scheduled.clear();
            self.replay_changed_parents = scheduled;
        }
        self.finish_replay_ancestry();
    }

    pub(crate) fn build_parent_cell(&self) -> std::rc::Rc<std::cell::Cell<Option<NodeId>>> {
        self.node_queue.top_cell()
    }

    pub(crate) fn replace_build_parent(&mut self, parent: Option<NodeId>) -> Option<Vec<NodeId>> {
        if self.node_queue.last().copied() == parent {
            None
        } else {
            Some(self.node_queue.replace_vec(parent.into_iter().collect()))
        }
    }

    pub(crate) fn restore_build_queue(&mut self, queue: Vec<NodeId>) {
        self.node_queue.set_vec(queue);
    }

    pub(crate) fn current_build_node_id(&self) -> Option<NodeId> {
        self.node_queue.last().copied()
    }

    pub(crate) fn current_node(&self) -> Option<&ComponentNode> {
        self.node_queue
            .last()
            .and_then(|node_id| self.get(*node_id))
    }

    pub(crate) fn current_node_mut(&mut self) -> Option<&mut ComponentNode> {
        let node_id = self.node_queue.last()?;
        self.get_mut(*node_id)
    }

    pub(crate) fn add_node(&mut self, node_component: ComponentNode) -> indextree::NodeId {
        self.mark_replay_round_mutated();
        let instance_key = node_component.instance_key;
        let needs_geometry = node_component.role == NodeRole::Layout || self.node_queue.is_empty();
        let new_node_id = self.tree.new_node(node_component);
        if instance_key != 0 || self.node_queue.is_empty() {
            self.node_ids_by_instance_key
                .insert(instance_key, new_node_id);
        }
        if needs_geometry {
            self.metadatas.entry_or_default(new_node_id);
        }
        self.attach_build_node(new_node_id, false);
        new_node_id
    }

    pub(crate) fn rebuild_node<P>(
        &mut self,
        input: NodeInput<'_, P>,
    ) -> (NodeId, Option<PreviousBuildNode>)
    where
        P: crate::modifier::LayoutPolicy + Clone + PartialEq,
    {
        let reusable = self.claim_replay_candidate(input.instance_key, |old| {
            old.role == input.role && old.instance_logic_id == input.instance_logic_id
        });
        let Some(candidate) = reusable else {
            return (self.add_node(input.into_node()), None);
        };
        let id = candidate.id;

        self.preserve_replay_children(id);
        let same_parent = candidate.keeps_link || {
            let previous_parent = self.tree[id]
                .parent()
                .or_else(|| self.replay_ancestry.detached_roots.get(&id).copied());
            let new_parent = self.current_build_node_id();
            let parent_key = |id: NodeId| self.tree[id].get().instance_key;
            previous_parent.map(parent_key) == new_parent.map(parent_key)
        };
        self.remove_position_observer(id);
        let had_consumers = has_frame_consumers(self.tree[id].get());
        let old = self.tree[id].get_mut();
        // Attachment repopulates the remaining node-local state.
        let (interaction, previous_draw, popup_sequence) =
            if let Some(extras) = old.extras.as_deref_mut() {
                (
                    extras.interaction.take(),
                    std::mem::take(&mut extras.draw_node),
                    extras.popup.take().map(|popup| popup.sequence),
                )
            } else {
                (None, crate::layout::DrawModifierHandle::default(), None)
            };
        old.layout_coordinate_space = false;
        let previous_policy = if !old.layout_policy_input.matches(input.policy) {
            let prev = old.layout_policy_input.clone();
            old.layout_policy_input.update_if_changed(input.policy);
            let layout_node = old
                .layout_policy_input
                .as_policy()
                .isolate_measurement_state()
                .then(|| old.layout_policy_input.as_policy().clone_box());
            if let Some(layout_node) = layout_node {
                old.extras_mut().layout_node = Some(layout_node);
            } else if let Some(extras) = old.extras.as_deref_mut() {
                extras.layout_node = None;
            }
            Some(prev)
        } else {
            None
        };
        let mut previous = PreviousBuildNode {
            modifier: std::mem::take(&mut old.modifier),
            policy: previous_policy,
            draw: previous_draw,
            draw_reused: false,
            fn_name: std::mem::replace(&mut old.fn_name, input.fn_name),
            children_scale: std::mem::replace(&mut old.children_scale, 1.0),
            same_parent,
            defer_consumer_change: false,
            popup_sequence,
        };
        if popup_sequence.is_some()
            && let Some(parent) = self.tree[id].parent()
        {
            self.tree[parent].get_mut().layout_children_dirty = true;
        }
        let metadata = self.metadatas.get_mut(&id);
        let had_accessibility = metadata
            .as_ref()
            .is_some_and(|metadata| metadata.accessibility().is_some());
        previous.defer_consumer_change =
            candidate.keeps_link && !had_consumers && !had_accessibility;
        if let Some(metadata) = metadata {
            metadata.begin_accessibility_rebuild();
        }
        if previous.defer_consumer_change {
            self.enter_build_node(id, false, false);
        } else {
            self.attach_replayed_node(candidate, false);
        }

        drop(interaction);
        (id, Some(previous))
    }

    pub(crate) fn reconcile_build_node(
        &mut self,
        id: NodeId,
        previous: &PreviousBuildNode,
        changes: ModifierChanges,
    ) {
        self.mark_replay_round_mutated();
        let input_changed = changes.input_geometry;
        let (role, draw_changed, children_scale, fn_name, had_consumers) = {
            let node = self.tree[id].get_mut();
            if node
                .extras
                .as_deref()
                .is_some_and(node::NodeExtras::is_empty)
            {
                node.extras = None;
            }
            let draw_node_changed =
                !previous.draw_reused && (previous.draw.has_node() || node.has_draw_node());
            (
                node.role,
                changes.draw
                    || draw_node_changed
                    || !previous.same_parent
                    || previous.children_scale != node.children_scale,
                node.children_scale,
                node.fn_name,
                has_frame_consumers(node),
            )
        };
        if draw_changed && role == NodeRole::Layout {
            self.metadatas.mark_paint_dirty(id);
        }
        let mut metadata = self.metadatas.get_mut(&id);
        let has_accessibility = if let Some(metadata) = metadata.as_deref_mut() {
            metadata.finish_accessibility_rebuild();
            metadata.accessibility().is_some()
        } else {
            false
        };
        if previous.defer_consumer_change
            && (draw_changed
                || input_changed
                || changes.measure
                || changes.placement
                || changes.transform
                || changes.parent_data
                || had_consumers
                || has_accessibility
                || !previous.same_parent
                || previous.fn_name != fn_name
                || previous.children_scale != children_scale)
        {
            self.changed_frame_nodes.insert(id);
        }
        let Some(metadata) = metadata else {
            return;
        };
        metadata.geometry_initialized &= !input_changed;
        if input_changed || !previous.same_parent || previous.children_scale != children_scale {
            self.metadatas.mark_geometry_dirty(id);
        }
    }
    fn attach_replayed_node(&mut self, candidate: replay::ReplayCandidate, retained: bool) {
        self.mark_replay_round_mutated();
        let replay::ReplayCandidate { id, keeps_link } = candidate;
        if keeps_link {
            self.enter_build_node(id, retained, !retained);
            return;
        }
        self.mark_replay_links_mutated();
        self.replay_ancestry.detached_roots.remove(&id);
        if let Some(parent) = self.tree[id].parent() {
            self.tree[parent].get_mut().layout_children_dirty = true;
        }
        id.detach(&mut self.tree);
        self.attach_build_node(id, retained);
    }

    fn attach_build_node(&mut self, id: NodeId, retained: bool) {
        if let Some(&parent) = self.node_queue.last() {
            if !self.replay_ancestry.links_mutated {
                self.mark_replay_links_mutated();
            }
            self.tree[parent].get_mut().layout_children_dirty = true;
            let next = self.next_replay_child(parent).or_else(|| {
                self.replay_range
                    .as_ref()
                    .filter(|range| parent == range.parent)
                    .and_then(|range| range.next_sibling)
            });
            if let Some(sibling) = next {
                sibling.insert_before(id, &mut self.tree);
            } else {
                parent.append(id, &mut self.tree);
            }
        }
        self.enter_build_node(id, retained, true);
    }

    fn enter_build_node(&mut self, id: NodeId, retained: bool, consumer_changed: bool) {
        if self.replay_range.is_some() {
            let node = self.tree[id].get();
            if retained {
                self.replay_insertions
                    .retained
                    .push((node.instance_key, node.instance_logic_id));
            } else {
                self.replay_insertions
                    .rebuilt
                    .push((node.instance_key, node.instance_logic_id));
            }
        }
        if consumer_changed {
            self.changed_frame_nodes.insert(id);
        }
        self.node_queue.push(id);
    }

    pub(crate) fn pop_node(&mut self) {
        if let Some(node_id) = self.node_queue.pop() {
            self.detach_replay_suffix(node_id);
            self.refresh_changed_layout_children(node_id);
            let node = self.tree[node_id].get();
            let interaction = node.interaction();
            let position_observers = &interaction.globally_positioned_handlers;
            let observes_window = position_observers
                .iter()
                .any(|handler| !matches!(handler, GloballyPositionedHandler::Size(_)));
            if let Some(metadata) = self.metadatas.get_mut(&node_id) {
                metadata.observes_size = position_observers
                    .iter()
                    .any(|handler| matches!(handler, GloballyPositionedHandler::Size(_)));
                metadata.observes_geometry = interaction.observes_input_geometry()
                    || observes_window
                    || node.layout_coordinate_space
                    || node.modifier.has_input_geometry();
            }
            if !position_observers.is_empty() {
                self.position_observer_nodes.insert(node_id);
                self.pending_position_observers.insert(node_id);
                if observes_window {
                    self.window_observer_nodes.insert(node_id);
                }
            }
        }
    }

    fn refresh_changed_layout_children(&mut self, node_id: NodeId) -> bool {
        if !self.tree[node_id].get().layout_children_dirty {
            return false;
        }
        self.refresh_layout_children(node_id)
    }

    fn refresh_layout_children(&mut self, node_id: indextree::NodeId) -> bool {
        #[cfg(feature = "profiling")]
        let previous_subtree_len = self.tree[node_id].get().subtree_len;
        let mut children = SmallVec::<[NodeId; 4]>::new();
        let mut shared_children = None;
        #[cfg(feature = "profiling")]
        let mut subtree_len = 1_usize;
        let first_child = node_id.first_child(&self.tree);
        let mut next_child = first_child;
        let mut index = NonZero::<u32>::MIN;
        while let Some(child_id) = next_child {
            next_child = child_id.next_sibling(&self.tree);
            if self.tree[child_id]
                .get_mut()
                .sibling_index
                .replace(index)
                .is_some_and(|previous| previous != index)
            {
                self.metadatas.placement_order_dirty.insert(child_id);
                self.metadatas.mark_geometry_dirty(child_id);
            }
            index = index.saturating_add(1);
            let child = self.tree[child_id].get();
            #[cfg(feature = "profiling")]
            {
                subtree_len = subtree_len.saturating_add(child.subtree_len);
            }
            if child.has_popup() {
                continue;
            } else if child.role == NodeRole::Layout {
                children.push(child_id);
            } else {
                let descendants = direct_layout_children(child_id, &self.tree);
                if first_child == Some(child_id) && next_child.is_none() {
                    shared_children = Some(descendants);
                } else {
                    children.extend_from_slice(&descendants);
                }
            }
        }
        let child_ids = shared_children.as_deref().unwrap_or(children.as_slice());
        let node_ref = &self.tree[node_id];
        let node = node_ref.get();
        let changed = node.layout_children.as_deref() != Some(child_ids);
        if changed && (node.role == NodeRole::Layout || node_ref.parent().is_none()) {
            self.frame_scene.invalidate_structure(node_id);
            crate::runtime::record_layout_structure(
                node.instance_key,
                child_ids.iter().map(|id| self.tree[*id].get().instance_key),
            );
        }
        let node = self.tree[node_id].get_mut();
        node.layout_children_dirty = false;
        #[cfg(feature = "profiling")]
        {
            node.subtree_len = subtree_len;
        }
        if changed {
            node.layout_children =
                Some(shared_children.unwrap_or_else(|| node::LayoutChildren::new(&children)));
        }
        let propagate = changed && node.role == NodeRole::Group;
        #[cfg(feature = "profiling")]
        let propagate = propagate || previous_subtree_len != node.subtree_len;
        if propagate && let Some(parent) = self.tree[node_id].parent() {
            self.tree[parent].get_mut().layout_children_dirty = true;
        }
        changed
    }

    pub(crate) fn tree(&self) -> &indextree::Arena<ComponentNode> {
        &self.tree
    }

    #[cfg(any(
        test,
        feature = "testing",
        all(feature = "headless", not(target_family = "wasm")),
        feature = "debug-dirty-overlay"
    ))]
    pub(crate) fn metadatas(&self) -> &ComponentNodeMetaDatas {
        &self.metadatas
    }

    pub(crate) fn metadatas_mut(&mut self) -> &mut ComponentNodeMetaDatas {
        &mut self.metadatas
    }

    pub(crate) fn clear_layout_snapshots(&mut self) {
        self.layout_snapshots.clear();
    }

    fn remove_layout_snapshots(&mut self, keys: &HashSet<u64>) {
        if keys.is_empty() || self.layout_snapshots.entries.is_empty() {
            return;
        }
        if self.layout_snapshots.entries.len() <= keys.len() {
            self.layout_snapshots
                .entries
                .retain(|key, _| !keys.contains(key));
            if !self.layout_snapshots.deferred.is_empty() {
                self.layout_snapshots
                    .deferred
                    .retain(|key, _| !keys.contains(key));
            }
        } else {
            for key in keys {
                self.layout_snapshots.remove(key);
            }
        }
    }

    fn defer_unplaced_layout_paths(
        &mut self,
        keys: impl Iterator<Item = u64>,
        placement_only: bool,
    ) {
        if self.layout_snapshots.entries.is_empty()
            || self.metadatas.unplaced_layout_roots.is_empty()
        {
            return;
        }
        let mut visited = HashSet::default();
        for key in keys {
            let Some(&node_id) = self.node_ids_by_instance_key.get(&key) else {
                continue;
            };
            let mut child = None;
            for id in node_id.ancestors(&self.tree) {
                let node = &self.tree[id];
                if node.get().role != NodeRole::Layout && node.parent().is_some() {
                    continue;
                }
                if self
                    .metadatas
                    .get(&id)
                    .is_some_and(|metadata| metadata.abs_position.is_some())
                {
                    break;
                }
                let key = node.get().instance_key;
                if self.layout_snapshots.entries.contains_key(&key) {
                    let invalidation = self.layout_snapshots.deferred.entry(key).or_default();
                    if let Some(child) = child {
                        if !invalidation.measure {
                            invalidation.children.insert(child);
                        }
                    } else if placement_only {
                        invalidation.placement = true;
                    } else {
                        invalidation.measure = true;
                        invalidation.children.clear();
                    }
                }
                if !visited.insert(id) || node.get().has_popup() {
                    break;
                }
                child = Some(key);
            }
        }
    }

    pub(crate) fn focus_owner(&self) -> &FocusOwner {
        &self.focus_owner
    }

    pub(crate) fn focus_owner_mut(&mut self) -> &mut FocusOwner {
        &mut self.focus_owner
    }

    pub(crate) fn has_pending_focus_reveal(&self) -> bool {
        self.focus_owner.has_pending_reveal()
    }

    pub(crate) fn accessibility_dispatch_context(
        &mut self,
    ) -> (&ComponentNodeTree, &ComponentNodeMetaDatas, &mut FocusOwner) {
        (&self.tree, &self.metadatas, &mut self.focus_owner)
    }

    fn remove_position_observer(&mut self, node_id: NodeId) {
        if !self.position_observer_nodes.is_empty() {
            self.position_observer_nodes.remove(&node_id);
        }
        if !self.window_observer_nodes.is_empty() {
            self.window_observer_nodes.remove(&node_id);
        }
        if !self.pending_position_observers.is_empty() {
            self.pending_position_observers.remove(&node_id);
        }
        if !self.observer_spaces.is_empty() {
            self.forget_observer_space(node_id);
        }
    }

    fn forget_observer_space(&mut self, node_id: NodeId) {
        if let Some(space) = self.observer_spaces.remove(&node_id)
            && let Some(observers) = self.space_observers.get_mut(&space)
        {
            observers.remove(&node_id);
            if observers.is_empty() {
                self.space_observers.remove(&space);
            }
        }
    }

    fn sync_observer_space(&mut self, node_id: NodeId) {
        let space = self.tree.get(node_id).and_then(|node| {
            node.get()
                .interaction()
                .globally_positioned_handlers
                .iter()
                .any(|handler| matches!(handler, GloballyPositionedHandler::InSpace(_)))
                .then(|| {
                    node_id.ancestors(&self.tree).find_map(|id| {
                        let node = self.tree[id].get();
                        (node.role == NodeRole::Layout && node.layout_coordinate_space)
                            .then_some(node.instance_key)
                    })
                })
                .flatten()
        });
        if self.observer_spaces.get(&node_id).copied() == space {
            return;
        }
        self.forget_observer_space(node_id);
        if let Some(space) = space {
            self.observer_spaces.insert(node_id, space);
            self.space_observers
                .entry(space)
                .or_default()
                .insert(node_id);
        }
    }

    fn collect_globally_positioned_invocations(&mut self, viewport: PxSize) {
        if self.pending_position_observers.is_empty()
            && self.window_observer_nodes.is_empty()
            && self.space_observers.is_empty()
            && self.metadatas.size_changed.is_empty()
        {
            self.observer_viewport = Some(viewport);
            return;
        }
        let mut candidates = std::mem::take(&mut self.pending_position_observers);
        for &node_id in &candidates {
            self.sync_observer_space(node_id);
        }
        if self.observer_viewport != Some(viewport) {
            candidates.extend(
                self.window_observer_nodes
                    .iter()
                    .filter(|id| {
                        self.tree.get(**id).is_some_and(|node| {
                            node.get()
                                .interaction()
                                .globally_positioned_handlers
                                .iter()
                                .any(|handler| {
                                    matches!(handler, GloballyPositionedHandler::Visible(_))
                                })
                        })
                    })
                    .copied(),
            );
            self.observer_viewport = Some(viewport);
        }
        let changed = &self.metadatas.geometry_changed;
        // Counter-translated descendants can retain window geometry while
        // changing their position within a moving coordinate space.
        if self.space_observers.len() < changed.len() {
            for (space, observers) in &self.space_observers {
                if self
                    .node_ids_by_instance_key
                    .get(space)
                    .is_some_and(|id| changed.contains(id))
                {
                    candidates.extend(observers.iter().copied());
                }
            }
        } else {
            for &node_id in changed {
                if let Some(observers) = self
                    .tree
                    .get(node_id)
                    .and_then(|node| self.space_observers.get(&node.get().instance_key))
                {
                    candidates.extend(observers.iter().copied());
                }
            }
        }
        if self.window_observer_nodes.len() < changed.len() {
            candidates.extend(
                self.window_observer_nodes
                    .iter()
                    .filter(|id| changed.contains(id))
                    .copied(),
            );
        } else {
            candidates.extend(
                changed
                    .iter()
                    .filter(|id| self.window_observer_nodes.contains(id))
                    .copied(),
            );
        }
        candidates.extend(self.metadatas.size_changed.iter().copied());
        let observer_candidates = candidates.len();
        let mut invocations = Vec::new();
        for node_id in candidates {
            let Some(node_ref) = self.tree.get(node_id) else {
                continue;
            };
            let node = node_ref.get();
            if node.interaction().globally_positioned_handlers.is_empty() {
                continue;
            }
            let Some(metadata) = self.metadatas.get(&node_id) else {
                continue;
            };
            let Some(position) = metadata.abs_position else {
                if let Some(previous) = self.last_global_rects.remove(&node.instance_key) {
                    let mut geometry = previous.geometry;
                    geometry.visible = None;
                    for handler in &node.interaction().globally_positioned_handlers {
                        if matches!(handler, GloballyPositionedHandler::Visible(_))
                            && previous.geometry.visible.is_some()
                        {
                            invocations.push((*handler, geometry));
                        }
                    }
                }
                continue;
            };
            let size = metadata.computed_data.unwrap_or(ComputedData::ZERO);
            let rect = PxRect {
                x: position.x_px(),
                y: position.y_px(),
                width: size.width,
                height: size.height,
            };
            let transform = metadata.local_to_window().unwrap_or_else(|| {
                crate::LocalToWindow::new(1.0, position).expect("unit scale is a valid transform")
            });
            let precise = transform.map_rect(crate::FloatRect::from_position_size(
                PxPosition::ZERO,
                PxSize::new(size.width, size.height),
            ));
            let geometry = node::GeometryObservation {
                rounded: if transform.scale() == 1.0 {
                    rect
                } else {
                    precise.outward()
                },
                precise,
                visible: precise
                    .intersection(metadata.event_clip_bounds().unwrap_or(precise))
                    .and_then(|bounds| {
                        bounds.intersection(crate::FloatRect::from_position_size(
                            PxPosition::ZERO,
                            viewport,
                        ))
                    }),
                transform,
                coordinates: crate::LayoutCoordinates {
                    local_size: PxSize::new(size.width, size.height),
                    local_to_window: transform,
                },
                in_space: if node
                    .interaction()
                    .globally_positioned_handlers
                    .iter()
                    .any(|handler| matches!(handler, GloballyPositionedHandler::InSpace(_)))
                {
                    layout_rect_in_space(&self.tree, &self.metadatas, node_id).unwrap_or(precise)
                } else {
                    precise
                },
            };
            let previous = self.last_global_rects.get(&node.instance_key);
            for handler in &node.interaction().globally_positioned_handlers {
                if previous.is_none_or(|previous| {
                    handler.changed(previous.geometry, geometry)
                        || !previous.handlers.contains(handler)
                }) {
                    invocations.push((*handler, geometry));
                }
            }
            self.last_global_rects.insert(
                node.instance_key,
                GlobalPositionSnapshot {
                    geometry,
                    handlers: node
                        .interaction()
                        .globally_positioned_handlers
                        .iter()
                        .copied()
                        .collect(),
                },
            );
        }
        tracing::debug!(
            target: "tessera_ui::frame_cost",
            callbacks = invocations.len(),
            candidates = observer_candidates,
            size_changes = self.metadatas.size_changed.len(),
            "position_observer_work"
        );
        self.pending_globally_positioned_invocations
            .extend(invocations);
    }

    pub(crate) fn take_pending_globally_positioned_invocations(
        &mut self,
    ) -> Vec<(GloballyPositionedHandler, node::GeometryObservation)> {
        std::mem::take(&mut self.pending_globally_positioned_invocations)
    }

    pub(crate) fn take_pending_focus_callback_invocations(
        &mut self,
    ) -> Vec<PendingFocusCallbackInvocation> {
        let notifications = self.focus_owner.take_pending_notifications();
        let mut invocations = Vec::new();

        for notification in notifications {
            let Some(node_id) = self
                .focus_owner
                .component_node_id_of(notification.handle_id)
            else {
                continue;
            };
            let Some(node_ref) = self.tree.get(node_id) else {
                continue;
            };
            let node = node_ref.get();

            if notification.changed
                && let Some(handler) = &node.interaction().focus_changed_handler
            {
                invocations.push(PendingFocusCallbackInvocation::new(
                    *handler,
                    notification.state,
                    notification.direction,
                ));
            }
            if let Some(handler) = &node.interaction().focus_event_handler {
                invocations.push(PendingFocusCallbackInvocation::new(
                    *handler,
                    notification.state,
                    notification.direction,
                ));
            }
        }

        invocations
    }

    #[cfg(feature = "profiling")]
    pub fn profiler_nodes(&mut self) -> Vec<NodeMeta> {
        self.profiler_dirty_nodes
            .extend(std::mem::take(&mut self.metadatas.profiling_dirty));
        self.profiler_dirty_nodes
            .extend(self.metadatas.geometry_changed.iter().copied());
        for node_id in std::mem::take(&mut self.profiler_dirty_nodes) {
            let Some(node) = self.tree.get(node_id).filter(|node| !node.is_removed()) else {
                self.profiler_nodes_cache.remove(&node_id);
                continue;
            };
            let metadata = self.metadatas.get(&node_id);
            self.profiler_nodes_cache.insert(
                node_id,
                NodeMeta {
                    node_id: node_id.to_string(),
                    instance_key: node.get().instance_key,
                    parent: node.parent().map(|id| id.to_string()),
                    fn_name: Some(node.get().fn_name.to_owned()),
                    source: self.call_profile_source(node.get().instance_key),
                    callsite: self.call_profile_callsite(node.get().instance_key),
                    abs_pos: metadata
                        .and_then(|metadata| metadata.abs_position)
                        .map(|position| (position.x_px().0, position.y_px().0)),
                    size: metadata
                        .and_then(|metadata| metadata.computed_data)
                        .map(|size| (size.width.0, size.height.0)),
                    layout_cache_hit: metadata.map(|metadata| metadata.layout_cache_hit),
                },
            );
        }
        self.profiler_nodes_cache.values().cloned().collect()
    }

    fn dispatch_pointer_input(
        &mut self,
        root_node: indextree::NodeId,
        pointer_changes: &mut [PointerChange],
        cursor_position: &mut Option<PxPosition>,
        modifiers: winit::keyboard::ModifiersState,
    ) -> WindowRequests {
        let mut window_requests = WindowRequests::default();
        self.pointer_index.invalidate(
            &self.tree,
            &self.changed_frame_nodes,
            &self.removed_frame_nodes,
        );
        self.pointer_work.0 = self.pointer_index.update(&self.tree, &self.metadatas) as u64;
        let dirty = crate::runtime::take_pointer_dirty_nodes();
        if pointer_changes.is_empty()
            && cursor_position.is_none()
            && self.active_pointer_paths.is_empty()
            && self.active_pointers.is_empty()
            && dirty.is_empty()
            && self.pointer_index.has_no_hover_or_pending()
        {
            self.pointer_index.clear_idle_dispatch_cache();
            return window_requests;
        }
        self.pointer_index
            .begin_dispatch(self.popup_layers.modal, &self.popup_layers.ordered);
        if !self.active_pointer_paths.is_empty() {
            self.active_pointer_paths.retain(|_, path| {
                path.last().is_some_and(|key| {
                    self.node_ids_by_instance_key.get(key).is_some_and(|id| {
                        self.metadatas
                            .get(id)
                            .is_some_and(|metadata| metadata.abs_position.is_some())
                    })
                })
            });
            self.active_pointers
                .retain(|pointer, _| self.active_pointer_paths.contains_key(pointer));
        }
        let mut selected: HashSet<_> = dirty
            .into_iter()
            .filter_map(|key| self.node_ids_by_instance_key.get(&key).copied())
            .collect();
        for path in self.active_pointer_paths.values() {
            selected.extend(
                path.iter()
                    .filter_map(|key| self.node_ids_by_instance_key.get(key).copied()),
            );
        }
        for change in pointer_changes.iter() {
            selected.extend(
                self.pointer_index
                    .sample_targets(
                        &self.tree,
                        &self.metadatas,
                        change.resolved_position(*cursor_position),
                    )
                    .iter()
                    .copied(),
            );
            selected.extend(self.pointer_index.hit_path(
                &self.tree,
                &self.metadatas,
                change.resolved_position(*cursor_position),
            ));
        }
        let final_position = *cursor_position;
        let path = self
            .pointer_index
            .hit_path(&self.tree, &self.metadatas, final_position);
        window_requests.cursor_icon = path
            .into_iter()
            .rev()
            .find_map(|id| {
                let node = self.tree.get(id)?.get();
                let metadata = self.metadatas.get(&id)?;
                resolve_node_hover_cursor_icon(
                    node,
                    metadata.base_abs_position?,
                    metadata.computed_data?,
                    final_position?,
                    metadata
                        .local_to_window()
                        .map_or(1.0, |transform| transform.scale()),
                    metadata.input_transforms.as_deref(),
                )
            })
            .unwrap_or_default();
        let plan = self.pointer_index.plan(
            &self.tree,
            &self.metadatas,
            final_position,
            selected.into_iter(),
        );
        self.pointer_work
            .1
            .extend(plan.nodes.values().map(|node| node.context.instance_key));
        for node in plan.nodes.values() {
            crate::runtime::clear_phase_state_reads(
                node.context.instance_key,
                crate::runtime::ReadPhase::Pointer,
            );
        }
        let mut last_position = None;
        for change in pointer_changes {
            if matches!(&change.content, CursorEventContent::Pressed(_)) {
                self.focus_owner.observe_pointer_press(change.timestamp);
                if let Some(position) = change.resolved_position(final_position) {
                    self.dismiss_popups_outside(position);
                }
            }
            if matches!(change.content, CursorEventContent::Scroll(_))
                && change.scroll_discrete.is_none()
            {
                change.scroll_discrete = Some(change.is_discrete_scroll());
            }
            if matches!(
                &change.content,
                CursorEventContent::Scroll(scroll)
                    if scroll.delta_x.is_finite()
                        && scroll.delta_y.is_finite()
                        && (scroll.delta_x != 0.0 || scroll.delta_y != 0.0)
            ) {
                self.focus_owner.cancel_pending_reveal_for_scroll();
            }
            let mut position = change.resolved_position(final_position);
            last_position = Some(position);
            self.dispatch_pointer_sample(
                root_node,
                std::slice::from_mut(change),
                &mut position,
                modifiers,
                &plan,
                &mut window_requests,
            );
        }
        if last_position != Some(final_position)
            && !(plan.preorder.is_empty() && self.active_pointer_paths.is_empty())
        {
            self.dispatch_pointer_sample(
                root_node,
                &mut [],
                cursor_position,
                modifiers,
                &plan,
                &mut window_requests,
            );
        }
        window_requests
    }

    fn dispatch_pointer_sample(
        &mut self,
        _root_node: indextree::NodeId,
        pointer_changes: &mut [PointerChange],
        cursor_position: &mut Option<PxPosition>,
        modifiers: winit::keyboard::ModifiersState,
        plan: &PointerDispatchPlan,
        window_requests: &mut WindowRequests,
    ) {
        let node_ids_preorder = &plan.preorder;
        let node_ids_postorder = &plan.postorder;
        let live_consumption = Rc::new(RefCell::new(crate::cursor::PointerConsumption::default()));
        for change in pointer_changes.iter_mut() {
            change.live_consumption = Some(live_consumption.clone());
        }
        let pointer_change_paths = build_pointer_change_paths(
            &self.pointer_index,
            &self.tree,
            &self.metadatas,
            pointer_changes,
            *cursor_position,
            &mut self.active_pointer_paths,
        );
        for change in pointer_changes.iter() {
            let id = change.pointer_id;
            if !self.active_pointer_paths.contains_key(&id) {
                self.active_pointers.remove(&id);
            } else if let CursorEventContent::Pressed(button) = change.content {
                self.active_pointers.insert(
                    id,
                    ActivePointer {
                        position: change.resolved_position(*cursor_position),
                        button,
                    },
                );
            } else if let Some(pointer) = self.active_pointers.get_mut(&id) {
                pointer.position = change.resolved_position(*cursor_position);
            }
        }

        for node_id in node_ids_preorder.iter().copied() {
            let Some(node) = self.tree.get(node_id).map(|n| n.get()) else {
                continue;
            };
            let mut dispatch_ctx = PointerInputDispatchContext {
                tree: &self.tree,
                metadatas: &self.metadatas,
                cursor_position: &mut *cursor_position,
                pointer_changes: &mut *pointer_changes,
                pointer_change_paths: &pointer_change_paths,
                nodes: &plan.nodes,
                active_pointer_paths: &self.active_pointer_paths,
                active_pointers: &self.active_pointers,
                modifiers,
                modal: self.popup_layers.modal,
                popups: &self.popup_layers.ordered,
                window_requests: &mut *window_requests,
                focus_owner: &mut self.focus_owner,
            };
            dispatch_pointer_modifiers_for_node_pass(
                &mut dispatch_ctx,
                node_id,
                PointerEventPass::Initial,
            );
            let handlers = &node.interaction().pointer_preview_handlers;
            for handler in handlers {
                let mut dispatch_ctx = PointerInputDispatchContext {
                    tree: &self.tree,
                    metadatas: &self.metadatas,
                    cursor_position: &mut *cursor_position,
                    pointer_changes: &mut *pointer_changes,
                    pointer_change_paths: &pointer_change_paths,
                    nodes: &plan.nodes,
                    active_pointer_paths: &self.active_pointer_paths,
                    active_pointers: &self.active_pointers,
                    modifiers,
                    modal: self.popup_layers.modal,
                    popups: &self.popup_layers.ordered,
                    window_requests: &mut *window_requests,
                    focus_owner: &mut self.focus_owner,
                };
                run_pointer_handler_for_node(
                    &mut dispatch_ctx,
                    node_id,
                    PointerEventPass::Initial,
                    handler.as_ref(),
                );
            }
        }

        for node_id in node_ids_postorder.iter().copied() {
            let Some(node) = self.tree.get(node_id).map(|n| n.get()) else {
                continue;
            };
            let mut dispatch_ctx = PointerInputDispatchContext {
                tree: &self.tree,
                metadatas: &self.metadatas,
                cursor_position: &mut *cursor_position,
                pointer_changes: &mut *pointer_changes,
                pointer_change_paths: &pointer_change_paths,
                nodes: &plan.nodes,
                active_pointer_paths: &self.active_pointer_paths,
                active_pointers: &self.active_pointers,
                modifiers,
                modal: self.popup_layers.modal,
                popups: &self.popup_layers.ordered,
                window_requests: &mut *window_requests,
                focus_owner: &mut self.focus_owner,
            };
            dispatch_pointer_modifiers_for_node_pass(
                &mut dispatch_ctx,
                node_id,
                PointerEventPass::Main,
            );
            let handlers = &node.interaction().pointer_handlers;
            for handler in handlers {
                let mut dispatch_ctx = PointerInputDispatchContext {
                    tree: &self.tree,
                    metadatas: &self.metadatas,
                    cursor_position: &mut *cursor_position,
                    pointer_changes: &mut *pointer_changes,
                    pointer_change_paths: &pointer_change_paths,
                    nodes: &plan.nodes,
                    active_pointer_paths: &self.active_pointer_paths,
                    active_pointers: &self.active_pointers,
                    modifiers,
                    modal: self.popup_layers.modal,
                    popups: &self.popup_layers.ordered,
                    window_requests: &mut *window_requests,
                    focus_owner: &mut self.focus_owner,
                };
                run_pointer_handler_for_node(
                    &mut dispatch_ctx,
                    node_id,
                    PointerEventPass::Main,
                    handler.as_ref(),
                );
            }
        }

        for node_id in node_ids_preorder.iter().copied() {
            let Some(node) = self.tree.get(node_id).map(|n| n.get()) else {
                continue;
            };
            let mut dispatch_ctx = PointerInputDispatchContext {
                tree: &self.tree,
                metadatas: &self.metadatas,
                cursor_position: &mut *cursor_position,
                pointer_changes: &mut *pointer_changes,
                pointer_change_paths: &pointer_change_paths,
                nodes: &plan.nodes,
                active_pointer_paths: &self.active_pointer_paths,
                active_pointers: &self.active_pointers,
                modifiers,
                modal: self.popup_layers.modal,
                popups: &self.popup_layers.ordered,
                window_requests: &mut *window_requests,
                focus_owner: &mut self.focus_owner,
            };
            dispatch_pointer_modifiers_for_node_pass(
                &mut dispatch_ctx,
                node_id,
                PointerEventPass::Final,
            );
            let handlers = &node.interaction().pointer_final_handlers;
            for handler in handlers {
                let mut dispatch_ctx = PointerInputDispatchContext {
                    tree: &self.tree,
                    metadatas: &self.metadatas,
                    cursor_position: &mut *cursor_position,
                    pointer_changes: &mut *pointer_changes,
                    pointer_change_paths: &pointer_change_paths,
                    nodes: &plan.nodes,
                    active_pointer_paths: &self.active_pointer_paths,
                    active_pointers: &self.active_pointers,
                    modifiers,
                    modal: self.popup_layers.modal,
                    popups: &self.popup_layers.ordered,
                    window_requests: &mut *window_requests,
                    focus_owner: &mut self.focus_owner,
                };
                run_pointer_handler_for_node(
                    &mut dispatch_ctx,
                    node_id,
                    PointerEventPass::Final,
                    handler.as_ref(),
                );
            }
        }
    }

    fn dispatch_keyboard_event(
        &mut self,
        root_node: NodeId,
        queued: QueuedInput,
        window_requests: &mut WindowRequests,
    ) -> Option<FocusDirection> {
        let path = collect_focus_chain_node_ids(root_node, &self.tree, &self.focus_owner);
        let mut events = vec![queued.event];
        let mut context = KeyboardInputDispatchContext {
            tree: &self.tree,
            metadatas: &self.metadatas,
            keyboard_events: &mut events,
            modifiers: queued.modifiers,
            timestamp: queued.timestamp,
            ime_client: self.focus_owner.active_handle_id(),
            window_requests,
            focus_owner: &mut self.focus_owner,
        };
        for node_id in path.iter().copied() {
            let Some(node) = context.tree.get(node_id).map(|node| node.get()) else {
                continue;
            };
            for action in node.modifier.ordered_actions() {
                if let OrderedModifierAction::KeyboardPreviewInput(modifier) = action {
                    run_keyboard_input_for_node(&mut context, node_id, |input| {
                        modifier.on_keyboard_input(input)
                    });
                }
            }
            for handler in &node.interaction().keyboard_preview_handlers {
                run_keyboard_input_for_node(&mut context, node_id, handler.as_ref());
            }
        }
        for node_id in path.iter().rev().copied() {
            let Some(node) = context.tree.get(node_id).map(|node| node.get()) else {
                continue;
            };
            for action in node.modifier.ordered_actions() {
                if let OrderedModifierAction::KeyboardInput(modifier) = action {
                    run_keyboard_input_for_node(&mut context, node_id, |input| {
                        modifier.on_keyboard_input(input)
                    });
                }
            }
            for handler in &node.interaction().keyboard_handlers {
                run_keyboard_input_for_node(&mut context, node_id, handler.as_ref());
            }
        }
        let retry = dispatch_default_focus_keyboard_navigation(
            context.tree,
            context.keyboard_events,
            context.modifiers,
            context.focus_owner,
        );
        if events.iter().any(|event| {
            event.state == winit::event::ElementState::Pressed
                && event.physical_key
                    == winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Escape)
        }) {
            self.dismiss_popup_on_escape();
        }
        retry
    }

    fn dispatch_clipboard_action(&mut self, root_node: NodeId, request: QueuedClipboardAction) {
        let path = collect_focus_chain_node_ids(root_node, &self.tree, &self.focus_owner);
        let mut response = None;
        for node_id in path.into_iter().rev() {
            let Some(context) = resolve_node_input_context(&self.tree, &self.metadatas, node_id)
            else {
                continue;
            };
            let node = self.tree.get(node_id).expect("focused node").get();
            for action in node.modifier.ordered_actions() {
                if let OrderedModifierAction::ClipboardInput(modifier) = action {
                    let boundary = nearest_replay_boundary_instance_key(node_id, &self.tree);
                    let _node = push_current_node_with_instance_logic_id(
                        node_id,
                        context.instance_logic_id,
                        context.fn_name,
                    );
                    let _instance = push_current_component_instance_key(boundary);
                    let _phase = push_phase(RuntimePhase::Input);
                    let _focus = bind_focus_owner(&mut self.focus_owner);
                    modifier.on_clipboard_input(ClipboardInput {
                        action: &request.action,
                        response: &mut response,
                    });
                    if response.is_some() {
                        break;
                    }
                }
            }
            if response.is_some() {
                break;
            }
        }
        (request.reply)(response.unwrap_or(ClipboardResponse::Ignored));
    }

    fn dispatch_ime_input(
        &mut self,
        root_node: NodeId,
        events: &mut Vec<crate::ime_state::ImeEvent>,
        window_requests: &mut WindowRequests,
    ) {
        let path = collect_focus_chain_node_ids(root_node, &self.tree, &self.focus_owner);
        let client = self.focus_owner.active_handle_id();
        let mut pending = std::mem::take(events)
            .into_iter()
            .filter_map(|(source, event)| {
                source
                    .is_none_or(|source| Some(source) == client)
                    .then_some(event)
            })
            .collect();
        let mut context = ImeInputDispatchContext {
            tree: &self.tree,
            metadatas: &self.metadatas,
            ime_events: &mut pending,
            window_requests,
            focus_owner: &mut self.focus_owner,
            client,
        };
        for node_id in path.iter().copied() {
            let Some(node) = self.tree.get(node_id).map(|node| node.get()) else {
                continue;
            };
            for action in node.modifier.ordered_actions() {
                if let OrderedModifierAction::ImePreviewInput(modifier) = action {
                    context.run(node_id, |input| modifier.on_ime_input(input));
                }
            }
            for handler in &node.interaction().ime_preview_handlers {
                context.run(node_id, handler.as_ref());
            }
        }
        for node_id in path.iter().rev().copied() {
            let Some(node) = self.tree.get(node_id).map(|node| node.get()) else {
                continue;
            };
            for action in node.modifier.ordered_actions() {
                if let OrderedModifierAction::ImeInput(modifier) = action {
                    context.run(node_id, |input| modifier.on_ime_input(input));
                }
            }
            for handler in &node.interaction().ime_handlers {
                context.run(node_id, handler.as_ref());
            }
        }
    }

    fn queue_focused_input(
        &mut self,
        keyboard: Vec<QueuedInput>,
        ime: Vec<QueuedInput<crate::ime_state::ImeEvent>>,
    ) {
        self.pending_focused_input
            .extend(keyboard.into_iter().map(QueuedFocusedInput::Keyboard));
        self.pending_focused_input
            .extend(ime.into_iter().map(QueuedFocusedInput::Ime));
        self.pending_focused_input.extend(
            clipboard::take_requests()
                .into_iter()
                .map(QueuedFocusedInput::Clipboard),
        );
        self.pending_focused_input
            .make_contiguous()
            .sort_by_key(QueuedFocusedInput::sequence);
    }

    fn dispatch_pending_focused_input(
        &mut self,
        root: NodeId,
        requests: &mut WindowRequests,
    ) -> Option<FocusDirection> {
        let mut events = std::mem::take(&mut self.pending_focused_input);
        let retry = if self.focus_owner.keyboard_is_deferred() {
            None
        } else {
            drain_pending_focused_input(&mut events, |event| {
                let cause = match &event {
                    QueuedFocusedInput::Ime(event) => {
                        let (client, event) = &event.event;
                        (client.is_none_or(|client| {
                            Some(client) == self.focus_owner.active_handle_id()
                        }) && !matches!(
                            event,
                            winit::event::Ime::Enabled | winit::event::Ime::Disabled
                        ))
                        .then_some(winit::event::ImeChangeCause::InputMethod)
                    }
                    _ => Some(winit::event::ImeChangeCause::Other),
                };
                let retry = match event {
                    QueuedFocusedInput::Keyboard(event) => {
                        self.dispatch_keyboard_event(root, event, requests)
                    }
                    QueuedFocusedInput::Clipboard(request) => {
                        self.dispatch_clipboard_action(root, request);
                        None
                    }
                    QueuedFocusedInput::Ime(event) => {
                        self.dispatch_ime_input(root, &mut vec![event.event], requests);
                        None
                    }
                };
                if let (Some(request), Some(cause)) = (&mut requests.ime_request, cause) {
                    request.change_cause = cause;
                }
                self.focus_owner.commit_pending();
                (retry, self.focus_owner.keyboard_is_deferred())
            })
        };
        self.pending_focused_input = events;
        if retry.is_some()
            || self.focus_owner.keyboard_is_deferred()
            || self.focus_owner.has_pending_navigation()
        {
            requests.ime_request = None;
        } else {
            let cause = requests
                .ime_request
                .as_ref()
                .map_or(winit::event::ImeChangeCause::Other, |request| {
                    request.change_cause
                });
            self.dispatch_ime_input(root, &mut Vec::new(), requests);
            if let Some(request) = &mut requests.ime_request {
                request.change_cause = cause;
            }
        }
        retry
    }

    pub(crate) fn flush_focused_input(
        &mut self,
        cursor: &mut crate::cursor::CursorState,
        modifiers: winit::keyboard::ModifiersState,
        keyboard: Vec<QueuedInput>,
        ime: Vec<QueuedInput<crate::ime_state::ImeEvent>>,
    ) -> WindowRequests {
        self.queue_focused_input(keyboard, ime);
        let Some(root) = self.tree.get_node_id_at(NonZero::<usize>::MIN) else {
            return WindowRequests::default();
        };
        if self
            .metadatas
            .get(&root)
            .is_none_or(|metadata| metadata.computed_data.is_none())
        {
            return WindowRequests::default();
        }
        let mut pointer = cursor.take_events();
        let mut position = cursor.position();
        let mut requests =
            self.dispatch_pointer_input(root, &mut pointer, &mut position, modifiers);
        self.focus_owner.commit_pending();
        if self.focus_owner.keyboard_is_deferred() || self.focus_owner.has_pending_navigation() {
            requests.ime_request = None;
            return requests;
        }
        let retry = self.dispatch_pending_focused_input(root, &mut requests);
        self.focus_owner.retain_navigation_retry(retry);
        requests
    }

    fn dispatch_post_layout_focus(
        &mut self,
        root_node: NodeId,
        keyboard_events: Vec<QueuedInput>,
        ime_events: Vec<QueuedInput<crate::ime_state::ImeEvent>>,
        retry_focus_move: Option<FocusDirection>,
        window_requests: &mut WindowRequests,
    ) -> (Option<FocusDirection>, bool) {
        self.focus_owner.commit_pending();
        let requested_move = self
            .focus_owner
            .take_pending_navigation()
            .or(retry_focus_move);
        let pending_focus_move_retry = requested_move.and_then(|direction| {
            match try_dispatch_focus_move_request(&self.tree, direction, &mut self.focus_owner) {
                FocusMoveRequestResult::Retry(direction) => Some(direction),
                FocusMoveRequestResult::Moved | FocusMoveRequestResult::NotHandled => None,
            }
        });
        self.queue_focused_input(keyboard_events, ime_events);
        let pending_focus_move_retry = pending_focus_move_retry
            .or_else(|| self.dispatch_pending_focused_input(root_node, window_requests));
        self.focus_owner
            .retain_navigation_retry(pending_focus_move_retry);
        let pending_keyboard_retry =
            needs_deferred_focus_retry(&self.focus_owner, !self.pending_focused_input.is_empty());
        (pending_focus_move_retry, pending_keyboard_retry)
    }

    fn clear_frame_structure_changes(&mut self) {
        let live_nodes = self.node_ids_by_instance_key.len();
        for (nodes, previous_count) in
            [&mut self.changed_frame_nodes, &mut self.removed_frame_nodes]
                .into_iter()
                .zip(&mut self.previous_structure_change_counts)
        {
            // Large journals pay for retained capacity only when the work recurs.
            let recent_count = nodes
                .len()
                .min(std::mem::replace(previous_count, nodes.len()));
            let capacity_limit = recent_count.min(live_nodes).max(64).saturating_mul(2);
            if nodes.capacity() > capacity_limit {
                *nodes = node_map::DenseNodeSet::default();
            } else {
                nodes.clear();
            }
        }
    }

    #[tracing::instrument(level = "debug", skip(self, params))]
    pub(crate) fn compute(
        &mut self,
        params: ComputeParams,
        mode: ComputeMode,
    ) -> (
        RenderGraph,
        WindowRequests,
        LayoutFrameDiagnostics,
        ComputeTimings,
        Option<FocusDirection>,
        bool,
        bool,
    ) {
        let mut stage_timer =
            tracing::enabled!(target: "tessera_ui::frame_cost", tracing::Level::DEBUG)
                .then(Instant::now);
        self.metadatas.advance_measure_pass();
        self.metadatas.geometry_visits = 0;
        self.metadatas.geometry_changed.clear();
        self.metadatas.pure_rigid_translation_roots.clear();
        self.metadatas.pure_rigid_translation_complete = false;
        self.metadatas.size_changed.clear();
        self.metadatas.placement_order_changed.clear();
        self.metadatas.paint_changed.clear();
        self.focus_owner.begin_layout();
        let ComputeParams {
            screen_size,
            mut cursor_position,
            mut pointer_changes,
            keyboard_events,
            ime_events,
            retry_focus_move,
            retry_focus_reveal,
            modifiers,
            layout_dirty_nodes,
        } = params;
        let Some(root_node) = self
            .tree
            .get_node_id_at(NonZero::new(1).expect("root node index must be non-zero"))
        else {
            return (
                RenderGraph::default(),
                WindowRequests::default(),
                LayoutFrameDiagnostics {
                    pointer_nodes_dispatched: self.pointer_work.1.len() as u64,
                    ..Default::default()
                },
                ComputeTimings::default(),
                None,
                false,
                false,
            );
        };
        let screen_constraint = Constraint::exact(screen_size.width, screen_size.height);
        for key in &layout_dirty_nodes.transform_nodes {
            if let Some(&node_id) = self.node_ids_by_instance_key.get(key) {
                self.metadatas.mark_geometry_dirty(node_id);
            }
        }
        for key in &layout_dirty_nodes.paint_nodes {
            if let Some(&node_id) = self.node_ids_by_instance_key.get(key) {
                self.metadatas.mark_paint_dirty(node_id);
            }
        }
        let StructureReconcileResult {
            changed_nodes: structural_dirty_nodes,
            removed_nodes,
        } = crate::runtime::take_layout_structure_changes();
        self.remove_layout_snapshots(&removed_nodes);
        // Layout nodes dropped from the tree must also drop the state-read
        // dependencies they registered during measurement, otherwise recycled
        // instance keys would keep stale placement dirtiness alive.
        crate::runtime::remove_layout_state_read_dependencies(&removed_nodes);

        let mut measure_self_nodes = layout_dirty_nodes.measure_self_nodes;
        for key in &layout_dirty_nodes.parent_data_nodes {
            if let Some(&node_id) = self.node_ids_by_instance_key.get(key) {
                let mut parent = self.tree.get(node_id).and_then(|node| node.parent());
                while let Some(parent_id) = parent {
                    let node = &self.tree[parent_id];
                    if node.get().role == NodeRole::Layout || node.parent().is_none() {
                        measure_self_nodes.insert(node.get().instance_key);
                        break;
                    }
                    parent = node.parent();
                }
            }
        }
        let dirty_nodes_param = (measure_self_nodes.len()
            + layout_dirty_nodes
                .placement_self_nodes
                .difference(&measure_self_nodes)
                .count()) as u64;
        let dirty_nodes_structural = structural_dirty_nodes.len() as u64;
        let dirty_prepare_start = Instant::now();
        // Remeasure structural changes so placements use the current child set.
        let mut structural_dirty_nodes = structural_dirty_nodes;
        if measure_self_nodes.is_empty() {
            std::mem::swap(&mut measure_self_nodes, &mut structural_dirty_nodes);
        } else if !structural_dirty_nodes.is_empty() {
            measure_self_nodes.reserve(structural_dirty_nodes.len());
            measure_self_nodes.extend(structural_dirty_nodes.drain());
        }
        crate::runtime::recycle_layout_structure_changes(structural_dirty_nodes, removed_nodes);
        let mut dirty_paths = std::mem::take(&mut self.dirty_layout_paths);
        for (_, mut path) in dirty_paths.drain() {
            if path.children.spilled()
                && path.children.capacity() <= 512
                && self.recycled_dirty_path_vecs.len() < 64
            {
                path.children.clear();
                self.recycled_dirty_path_vecs.push(path.children);
            }
        }
        let can_use_relayout_boundaries = self.popup_layers.ordered.is_empty()
            && self.popups.is_empty()
            && self.layout_snapshots.deferred.is_empty()
            && (!measure_self_nodes.is_empty()
                || !layout_dirty_nodes.placement_self_nodes.is_empty())
            && self
                .tree
                .get(root_node)
                .and_then(|node| self.layout_snapshots.entries.get(&node.get().instance_key))
                .is_some_and(|entry| {
                    entry.constraint_key == screen_constraint
                        && self
                            .metadatas
                            .get(&root_node)
                            .is_some_and(|m| m.computed_data == Some(entry.size))
                });
        let mut relayout_roots = std::mem::take(&mut self.relayout_roots);
        relayout_roots.clear();
        collect_dirty_layout_paths(
            root_node,
            &self.tree,
            &self.node_ids_by_instance_key,
            &measure_self_nodes,
            &layout_dirty_nodes.placement_self_nodes,
            &mut dirty_paths,
            &mut self.recycled_dirty_path_vecs,
            can_use_relayout_boundaries.then_some((&self.layout_snapshots, &self.metadatas)),
            &mut relayout_roots,
        );
        let dirty_expand_ns = dirty_prepare_start.elapsed().as_nanos() as u64;
        record_frame_stage(&mut stage_timer, "layout_dirty_paths");
        let mut diagnostics = LayoutDiagnosticsCollector::default();

        tracing::debug!(
            target: "tessera_ui::frame_cost",
            changed = self.changed_frame_nodes.len(),
            removed = self.removed_frame_nodes.len(),
            "frame_consumer_candidates"
        );

        #[cfg(feature = "profiling")]
        {
            self.profiler_dirty_nodes
                .extend(self.changed_frame_nodes.iter().copied());
            self.profiler_dirty_nodes
                .extend(self.removed_frame_nodes.iter().copied());
            self.profiler_dirty_nodes.extend(dirty_paths.keys());
            self.profiler_dirty_nodes.insert(root_node);
        }
        self.pointer_index.invalidate(
            &self.tree,
            &self.changed_frame_nodes,
            &self.removed_frame_nodes,
        );
        self.accessibility_index
            .invalidate(&self.changed_frame_nodes, &self.removed_frame_nodes);
        self.focus_owner.sync_changes(
            &self.tree,
            &self.changed_frame_nodes,
            &self.removed_frame_nodes,
        );
        self.focus_owner.commit_pending();
        self.refresh_popup_layers();

        record_frame_stage(&mut stage_timer, "consumer_attachments");
        {
            let active_session = crate::RuntimeSession::current();
            let consumed_insets = Cell::new(crate::Insets::default());
            let mut escalated = SmallVec::<[NodeId; 4]>::new();
            let used_boundaries = can_use_relayout_boundaries
                && self.popup_layers.ordered.is_empty()
                && !relayout_roots.is_empty()
                && !dirty_paths.contains_key(root_node);
            if used_boundaries {
                let layout_ctx = LayoutContext::new(
                    &consumed_insets,
                    active_session.as_ref(),
                    &mut self.layout_snapshots,
                    &dirty_paths,
                    &mut diagnostics,
                );
                for &boundary_id in &relayout_roots {
                    let key = self.tree[boundary_id].get().instance_key;
                    let Some((constraint, insets, expected_size)) = layout_ctx
                        .snapshot(key)
                        .map(|entry| (entry.constraint_key, entry.consumed_insets, entry.size))
                    else {
                        escalated.push(boundary_id);
                        continue;
                    };
                    match layout_ctx.with_consumed_insets(insets, || {
                        measure_node(
                            boundary_id,
                            &constraint,
                            &self.tree,
                            &mut self.metadatas,
                            Some(&layout_ctx),
                        )
                    }) {
                        Ok(size) if size == expected_size => {}
                        Ok(_) => escalated.push(boundary_id),
                        Err(e) => {
                            panic!(
                                "Relayout boundary ({boundary_id:?}) measurement failed: {e:?}."
                            );
                        }
                    }
                }
            }
            if !used_boundaries || !escalated.is_empty() {
                if !used_boundaries && !relayout_roots.is_empty() {
                    expand_escalated_boundaries(&self.tree, &relayout_roots, &mut dirty_paths);
                } else if !escalated.is_empty() {
                    expand_escalated_boundaries(&self.tree, &escalated, &mut dirty_paths);
                }
                let layout_ctx = LayoutContext::new(
                    &consumed_insets,
                    active_session.as_ref(),
                    &mut self.layout_snapshots,
                    &dirty_paths,
                    &mut diagnostics,
                );

                let measure_timer = Instant::now();
                debug!("Start measuring the component tree...");

                match measure_node(
                    root_node,
                    &screen_constraint,
                    &self.tree,
                    &mut self.metadatas,
                    Some(&layout_ctx),
                ) {
                    Ok(_root_computed_data) => {
                        debug!("Component tree measured in {:?}", measure_timer.elapsed());
                    }
                    Err(e) => {
                        panic!(
                            "Root node ({root_node:?}) measurement failed: {e:?}. Aborting draw command computation."
                        );
                    }
                }
                let popup_constraint = Constraint::new(
                    AxisConstraint::at_most(screen_size.width),
                    AxisConstraint::at_most(screen_size.height),
                );
                for &popup in &self.popup_layers.ordered {
                    consumed_insets.set(crate::Insets::default());
                    if let Err(e) = measure_node(
                        popup,
                        &popup_constraint,
                        &self.tree,
                        &mut self.metadatas,
                        Some(&layout_ctx),
                    ) {
                        panic!("Popup node ({popup:?}) measurement failed: {e:?}.");
                    }
                }
            }
        }

        record_frame_stage(&mut stage_timer, "measure");
        let dirty_paths_len = dirty_paths.len() as u64;
        for (_, mut path) in dirty_paths.drain() {
            if path.children.spilled()
                && path.children.capacity() <= 512
                && self.recycled_dirty_path_vecs.len() < 64
            {
                path.children.clear();
                self.recycled_dirty_path_vecs.push(path.children);
            }
        }
        if dirty_paths.capacity() <= 16_384 {
            self.dirty_layout_paths = dirty_paths;
        }
        if relayout_roots.capacity() <= 4096 {
            relayout_roots.clear();
            self.relayout_roots = relayout_roots;
        }
        let mut diagnostics_snapshot = diagnostics.snapshot(
            dirty_nodes_param,
            dirty_nodes_structural,
            dirty_paths_len,
            dirty_expand_ns,
        );
        diagnostics_snapshot.geometry_nodes_updated = populate_layers(
            root_node,
            &self.popup_layers.ordered,
            screen_size,
            &self.tree,
            &mut self.metadatas,
        );
        if self.refresh_popup_modality() {
            self.apply_modal_change(root_node);
        }
        self.defer_unplaced_layout_paths(measure_self_nodes.iter().copied(), false);
        self.defer_unplaced_layout_paths(
            layout_dirty_nodes.placement_self_nodes.iter().copied(),
            true,
        );
        if !self.metadatas.unplaced_layout_roots.is_empty() {
            for key in &layout_dirty_nodes.transform_nodes {
                if let Some(id) = self.node_ids_by_instance_key.get(key)
                    && let Some(metadata) = self.metadatas.get_mut(id)
                    && metadata.abs_position.is_none()
                {
                    metadata.geometry_initialized = false;
                }
            }
        }
        crate::runtime::recycle_layout_dirty_nodes(crate::runtime::LayoutDirtyNodes {
            measure_self_nodes,
            placement_self_nodes: layout_dirty_nodes.placement_self_nodes,
            parent_data_nodes: layout_dirty_nodes.parent_data_nodes,
            transform_nodes: layout_dirty_nodes.transform_nodes,
            paint_nodes: layout_dirty_nodes.paint_nodes,
        });
        record_frame_stage(&mut stage_timer, "geometry");

        match mode {
            ComputeMode::Full => {}
            #[cfg(any(test, feature = "testing"))]
            ComputeMode::LayoutOnly => {
                self.frame_scene.clear_structure_changes();
                self.collect_globally_positioned_invocations(screen_size);
                diagnostics_snapshot.accessibility_nodes_updated =
                    self.sync_accessibility(root_node, true) as u64;
                self.focus_owner.sync_geometry_changes(
                    &self.tree,
                    &self.metadatas,
                    &self.metadatas.geometry_changed,
                    &self.changed_frame_nodes,
                );
                self.clear_frame_structure_changes();
                let mut window_requests = self.dispatch_pointer_input(
                    root_node,
                    pointer_changes.as_mut_slice(),
                    &mut cursor_position,
                    modifiers,
                );
                diagnostics_snapshot.geometry_nodes_visited = self.metadatas.geometry_visits;
                diagnostics_snapshot.pointer_nodes_updated = self.pointer_work.0;
                diagnostics_snapshot.pointer_nodes_dispatched = self.pointer_work.1.len() as u64;
                diagnostics_snapshot.pointer_hit_test_candidates =
                    self.pointer_index.hit_candidates.get();
                let (pending_focus_move_retry, pending_keyboard_retry) = self
                    .dispatch_post_layout_focus(
                        root_node,
                        keyboard_events,
                        ime_events,
                        retry_focus_move,
                        &mut window_requests,
                    );
                let pending_focus_reveal_retry = if pending_focus_move_retry.is_none()
                    && !self.focus_owner.keyboard_is_deferred()
                {
                    dispatch_pending_focus_reveal_request(
                        &self.tree,
                        &self.metadatas,
                        &mut self.focus_owner,
                        retry_focus_reveal,
                    )
                } else {
                    false
                };
                return (
                    RenderGraph::default(),
                    window_requests,
                    diagnostics_snapshot,
                    ComputeTimings::default(),
                    pending_focus_move_retry,
                    pending_focus_reveal_retry,
                    pending_keyboard_retry,
                );
            }
        };

        let record_timer = Instant::now();
        let _focus_owner_guard = bind_focus_owner(&mut self.focus_owner);
        record_layout_commands(root_node, &self.tree, &mut self.metadatas);
        let record_cost = record_timer.elapsed();
        record_frame_stage(&mut stage_timer, "paint");
        diagnostics_snapshot.geometry_nodes_updated += populate_layers(
            root_node,
            &self.popup_layers.ordered,
            screen_size,
            &self.tree,
            &mut self.metadatas,
        );
        if self.refresh_popup_modality() {
            self.apply_modal_change(root_node);
        }
        record_frame_stage(&mut stage_timer, "geometry_after_paint");
        tracing::debug!(
            target: "tessera_ui::frame_cost",
            geometry_journal_nodes = self.metadatas.geometry_changed.len(),
            rigid_roots = self.metadatas.pure_rigid_translation_roots.len(),
            rigid_complete = self.metadatas.pure_rigid_translation_complete,
            "geometry_journal"
        );
        self.collect_globally_positioned_invocations(screen_size);
        record_frame_stage(&mut stage_timer, "position_observers");
        diagnostics_snapshot.accessibility_nodes_updated =
            self.sync_accessibility(root_node, false) as u64;
        record_frame_stage(&mut stage_timer, "accessibility");
        diagnostics_snapshot.paint_nodes_recorded = self.metadatas.paint_changed.len() as u64;

        let compute_draw_timer = Instant::now();
        debug!("Start computing render graph...");
        let (graph, scene_updates) = self.frame_scene.update(
            root_node,
            &self.tree,
            &self.metadatas,
            &self.changed_frame_nodes,
            &self.removed_frame_nodes,
            screen_size,
        );
        let scene_cost = compute_draw_timer.elapsed();
        diagnostics_snapshot.scene_nodes_updated = scene_updates;
        record_frame_stage(&mut stage_timer, "scene");
        self.focus_owner.sync_geometry_changes(
            &self.tree,
            &self.metadatas,
            &self.metadatas.geometry_changed,
            &self.changed_frame_nodes,
        );
        self.clear_frame_structure_changes();
        record_frame_stage(&mut stage_timer, "focus_geometry");
        debug!(
            "Render graph built in {:?}, total ops: {}",
            compute_draw_timer.elapsed(),
            graph.ops().len()
        );

        let input_dispatch_timer = Instant::now();
        debug!("Start executing typed input dispatch...");
        let mut window_requests = self.dispatch_pointer_input(
            root_node,
            pointer_changes.as_mut_slice(),
            &mut cursor_position,
            modifiers,
        );
        #[cfg(any(
            target_os = "android",
            target_os = "ios",
            target_os = "macos",
            target_os = "windows",
            target_os = "linux"
        ))]
        let graph = if self.metadatas.platform_view_nodes.is_empty() {
            graph
        } else {
            graph.with_platform_input_blockers(
                self.pointer_index
                    .platform_view_input_blockers(&self.platform_view_order_paths(root_node)),
            )
        };
        record_frame_stage(&mut stage_timer, "pointer");

        diagnostics_snapshot.geometry_nodes_visited = self.metadatas.geometry_visits;
        diagnostics_snapshot.pointer_nodes_updated = self.pointer_work.0;
        diagnostics_snapshot.pointer_nodes_dispatched = self.pointer_work.1.len() as u64;
        diagnostics_snapshot.pointer_hit_test_candidates = self.pointer_index.hit_candidates.get();
        let (pending_focus_move_retry, pending_keyboard_retry) = self.dispatch_post_layout_focus(
            root_node,
            keyboard_events,
            ime_events,
            retry_focus_move,
            &mut window_requests,
        );
        let pending_focus_reveal_retry =
            if pending_focus_move_retry.is_none() && !self.focus_owner.keyboard_is_deferred() {
                dispatch_pending_focus_reveal_request(
                    &self.tree,
                    &self.metadatas,
                    &mut self.focus_owner,
                    retry_focus_reveal,
                )
            } else {
                false
            };

        let input_cost = input_dispatch_timer.elapsed();
        debug!("Typed input dispatch executed in {input_cost:?}");
        record_frame_stage(&mut stage_timer, "focused_input");
        (
            graph,
            window_requests,
            diagnostics_snapshot,
            ComputeTimings {
                record: record_cost,
                scene: scene_cost,
                input: input_cost,
            },
            pending_focus_move_retry,
            pending_focus_reveal_retry,
            pending_keyboard_retry,
        )
    }

    /// Orders the live popup roots.
    fn refresh_popup_layers(&mut self) {
        if self.popups.is_empty()
            && self.popup_layers.ordered.is_empty()
            && self.popup_layers.back.is_empty()
        {
            return;
        }
        let tree = &self.tree;
        self.popups.retain(|&id| {
            tree.get(id).is_some_and(|node| !node.is_removed()) && is_popup(tree, id)
        });
        let mut keyed: Vec<_> = self
            .popups
            .iter()
            .map(|&id| (layer_order_prefix(tree, id), id))
            .collect();
        keyed.sort_unstable();
        self.popup_layers.ordered = keyed.into_iter().map(|(_, id)| id).collect();
        self.frame_scene.set_popups(&self.popup_layers.ordered);
        self.popup_layers
            .back
            .retain(|id, _| self.popups.contains(id));
    }

    /// Selects the topmost placed modal popup and synchronizes popup dismissal
    /// through system back.
    fn refresh_popup_modality(&mut self) -> bool {
        let metadatas = &self.metadatas;
        let placed = |id: &NodeId| {
            metadatas
                .get(id)
                .is_some_and(|metadata| metadata.abs_position.is_some())
        };
        let modal = self.popup_layers.ordered.iter().rev().copied().find(|id| {
            placed(id)
                && self.tree[*id]
                    .get()
                    .popup()
                    .is_some_and(|popup| popup.modal)
        });
        for &id in &self.popup_layers.ordered {
            let popup = self.tree[id].get().popup().expect("popup root");
            let callback = popup
                .dismisses_on_back()
                .then_some(popup.on_dismiss_request)
                .flatten()
                .map(|dismiss| (dismiss, popup.on_back_preview))
                .filter(|_| placed(&id) && !blocked_by_modal(&self.tree, modal, id));
            match (callback, self.popup_layers.back.get(&id)) {
                (Some(callback), Some(registration)) => registration.set(Some(callback)),
                (Some(callback), None) => {
                    let registration = crate::system_back::DismissRegistration::new();
                    registration.set(Some(callback));
                    self.popup_layers.back.insert(id, registration);
                }
                (None, Some(registration)) => registration.set(None),
                (None, None) => {}
            }
        }
        let changed = modal != self.popup_layers.modal;
        self.popup_layers.modal = modal;
        changed
    }

    fn dismissible_popups(
        &self,
        dismisses: fn(&crate::popup::PopupConfig) -> bool,
    ) -> impl DoubleEndedIterator<Item = (NodeId, crate::Callback)> + '_ {
        self.popup_layers.ordered.iter().filter_map(move |&id| {
            let config = self.tree.get(id)?.get().popup()?;
            self.metadatas.get(&id)?.abs_position?;
            if !dismisses(config) || blocked_by_modal(&self.tree, self.popup_layers.modal, id) {
                return None;
            }
            Some((id, config.on_dismiss_request?))
        })
    }

    fn dismiss_popups_outside(&mut self, position: PxPosition) {
        let callbacks: Vec<_> = self
            .dismissible_popups(crate::popup::PopupConfig::dismisses_on_outside_press)
            .rev()
            .filter(|&(id, _)| {
                pointer::PointerIndex::is_outside_popup(
                    &self.tree,
                    &self.metadatas,
                    &self.popup_layers.ordered,
                    id,
                    position,
                )
            })
            .map(|(_, callback)| callback)
            .collect();
        for callback in callbacks {
            self.dispatch_popup_dismissal(callback);
        }
    }

    /// Offers an unhandled Escape press to the topmost dismissible popup.
    fn dismiss_popup_on_escape(&mut self) -> bool {
        let Some((_, callback)) = self
            .dismissible_popups(crate::popup::PopupConfig::dismisses_on_escape)
            .next_back()
        else {
            return false;
        };
        self.dispatch_popup_dismissal(callback);
        true
    }

    fn dispatch_popup_dismissal(&mut self, callback: crate::Callback) {
        let _phase = push_phase(RuntimePhase::Input);
        let _focus = bind_focus_owner(&mut self.focus_owner);
        callback.call();
    }

    fn apply_modal_change(&mut self, root: NodeId) {
        let modal = self.popup_layers.modal;
        let saved = self.focus_owner.active_requestable();
        self.focus_owner.set_modal_root(&self.tree, modal);
        let tree = &self.tree;
        let still_open = |id: NodeId| {
            modal.is_some_and(|modal| modal.ancestors(tree).any(|ancestor| ancestor == id))
        };
        while let Some(&(closed, target)) = self.popup_layers.modal_focus.last() {
            if still_open(closed) {
                break;
            }
            self.popup_layers.modal_focus.pop();
            if let Some(target) = target {
                self.focus_owner.restore_unless_focused(target);
            }
        }
        if let Some(modal) = modal
            && self
                .popup_layers
                .modal_focus
                .last()
                .is_none_or(|&(top, _)| top != modal)
        {
            self.popup_layers.modal_focus.push((modal, saved));
            self.focus_owner.focus_first_available();
        }
        self.focus_owner.commit_pending();
        self.accessibility_index.set_modal(&self.tree, root, modal);
    }

    #[cfg(any(
        target_os = "android",
        target_os = "ios",
        target_os = "macos",
        target_os = "windows",
        target_os = "linux"
    ))]
    fn platform_view_order_paths(&self, root_node: indextree::NodeId) -> Vec<(u64, Vec<usize>)> {
        if self.metadatas.platform_view_nodes.is_empty() {
            return Vec::new();
        }
        let mut views = Vec::new();
        for node_id in root_node.descendants(&self.tree) {
            let Some(metadata) = self.metadatas.get(&node_id) else {
                continue;
            };
            let ids = metadata
                .fragment
                .ops()
                .iter()
                .filter_map(|op| match &op.command {
                    crate::render::Command::PlatformView(id) => Some(*id),
                    _ => None,
                });
            for id in ids {
                views.push((id, layer_order_path(&self.tree, node_id)));
            }
        }
        views
    }
}

fn drain_pending_focused_input<E>(
    queue: &mut VecDeque<E>,
    mut dispatch: impl FnMut(E) -> (Option<FocusDirection>, bool),
) -> Option<FocusDirection> {
    while let Some(event) = queue.pop_front() {
        let (retry, defer) = dispatch(event);
        if let Some(direction) = retry {
            return Some(direction);
        }
        if defer {
            return None;
        }
    }
    None
}

#[derive(Clone)]
struct NodeInputContext {
    local_to_window: crate::LocalToWindow,
    input_transforms: Option<node::InputTransforms>,
    event_clip_bounds: Option<crate::FloatRect>,
    base_abs_pos: PxPosition,
    abs_pos: PxPosition,
    event_clip_rect: Option<PxRect>,
    node_computed_data: ComputedData,
    instance_logic_id: u64,
    instance_key: u64,
    fn_name: &'static str,
    parent_id: Option<indextree::NodeId>,
}

fn resolve_node_input_context(
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    node_id: indextree::NodeId,
) -> Option<NodeInputContext> {
    let Some(node_ref) = tree.get(node_id) else {
        warn!("Node not found for node {node_id:?}; skipping input handling");
        return None;
    };
    let node = node_ref.get();
    if node.role != NodeRole::Layout {
        return None;
    }

    let Some(metadata) = metadatas.get(&node_id) else {
        warn!("Input metadata missing for node {node_id:?}; skipping input handling");
        return None;
    };
    let Some(base_abs_pos) = metadata.base_abs_position else {
        warn!("Base absolute position missing for node {node_id:?}; skipping input handling");
        return None;
    };
    let Some(abs_pos) = metadata.abs_position else {
        warn!("Absolute position missing for node {node_id:?}; skipping input handling");
        return None;
    };
    let event_clip_rect = metadata.event_clip_rect();
    let Some(node_computed_data) = metadata.computed_data else {
        warn!(
            "Computed data not found for node {:?} during input dispatch.",
            node_id
        );
        return None;
    };
    let instance_logic_id = node.instance_logic_id;
    let instance_key = node.instance_key;
    let parent_id = node_ref.parent();

    Some(NodeInputContext {
        local_to_window: metadata.local_to_window().unwrap_or_else(|| {
            crate::LocalToWindow::new(1.0, abs_pos).expect("unit scale is a valid transform")
        }),
        input_transforms: metadata.input_transforms.as_deref().cloned(),
        event_clip_bounds: metadata.event_clip_bounds(),
        base_abs_pos,
        abs_pos,
        event_clip_rect,
        node_computed_data,
        instance_logic_id,
        instance_key,
        fn_name: node.fn_name,
        parent_id,
    })
}

fn attach_ime_position_if_needed(
    window_requests: &mut WindowRequests,
    transform: crate::LocalToWindow,
    source: Option<crate::focus::FocusHandleId>,
    active: Option<crate::focus::FocusHandleId>,
) {
    let Some(request) = window_requests.ime_request.as_mut() else {
        return;
    };
    let source = if request.position.is_none() {
        source
    } else {
        request.client_id
    };
    if source.is_none() || source != active {
        window_requests.ime_request = None;
        return;
    }
    if request.position.is_none() {
        request.client_id = source;
        request.position = Some(transform.map_point(request.local_position));
        let size = transform.map_size(request.size);
        request.size = PxSize::new(
            crate::Px(size[0].ceil() as i32),
            crate::Px(size[1].ceil() as i32),
        );
    }
}

fn inside_shape_clips(
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    node_id: indextree::NodeId,
    position: PxPosition,
) -> bool {
    if !metadatas
        .get(&node_id)
        .is_some_and(|metadata| metadata.has_shape_clipping)
    {
        return true;
    }
    layer_ancestors(tree, node_id).all(|ancestor| {
        let Some(metadata) = metadatas.get(&ancestor) else {
            return true;
        };
        let (Some(&region), Some(origin)) = (metadata.clip_region(), metadata.abs_position) else {
            return true;
        };
        let transform = metadata.local_to_window().unwrap_or_else(|| {
            crate::LocalToWindow::new(1.0, origin).expect("unit scale is a valid transform")
        });
        map_clip_region(region, transform).contains(position)
    })
}

fn bounds_hit_path(
    node_id: indextree::NodeId,
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    position: PxPosition,
) -> Option<indextree::NodeId> {
    let node = tree.get(node_id)?;
    if node.get().role != NodeRole::Layout {
        return None;
    }
    let metadata = metadatas.get(&node_id)?;
    let base_abs_pos = metadata.base_abs_position?;
    let abs_pos = metadata.abs_position?;
    let size = metadata.computed_data?;
    if size.width.0 <= 0 || size.height.0 <= 0 {
        return None;
    }
    if metadata
        .event_clip_bounds()
        .is_some_and(|bounds| !bounds.contains(position))
    {
        return None;
    }
    if let Some(clip_rect) = metadata.event_clip_rect()
        && !clip_rect.contains(position)
    {
        return None;
    }
    if !inside_shape_clips(tree, metadatas, node_id, position) {
        return None;
    }
    let transform = metadata.local_to_window().unwrap_or_else(|| {
        crate::LocalToWindow::new(1.0, abs_pos).expect("unit scale is a valid transform")
    });
    let bounds = transform.map_rect(crate::FloatRect::from_position_size(
        PxPosition::ZERO,
        PxSize::new(size.width, size.height),
    ));
    let node_data = node.get();
    let has_pointer_modifier = node_data.modifier.ordered_actions().iter().any(|action| {
        matches!(
            action,
            OrderedModifierAction::Cursor(_)
                | OrderedModifierAction::PointerPreviewInput(_)
                | OrderedModifierAction::PointerInput(_)
                | OrderedModifierAction::PointerFinalInput(_)
        )
    });
    let has_pointer_handler = node_data.interaction().has_pointer_handlers();
    if !has_pointer_modifier && !has_pointer_handler {
        return None;
    }
    let node_handles_hover = has_pointer_modifier
        && node_handles_pointer_at_position(
            node_data,
            base_abs_pos,
            size,
            position,
            transform.scale(),
            metadata.input_transforms.as_deref(),
        )
        || bounds.contains(position) && has_pointer_handler;
    node_handles_hover.then_some(node_id)
}

fn node_handles_pointer_at_position(
    node: &crate::component_tree::ComponentNode,
    base_abs_pos: PxPosition,
    size: ComputedData,
    position: PxPosition,
    scale: f32,
    transforms: Option<&node::InputTransforms>,
) -> bool {
    let mut current_abs_pos = base_abs_pos;
    let size = PxSize::new(size.width, size.height);
    for (index, action) in node.modifier.ordered_actions().into_iter().enumerate() {
        if let Some(transform) = transforms.and_then(|transforms| transforms.get(index)) {
            current_abs_pos = transform.translation();
        }
        match action {
            OrderedModifierAction::Placement(placement) => {
                if transforms.is_none() {
                    crate::work::record(
                        node.instance_logic_id,
                        crate::work::WorkPhase::Transform,
                        placement.node().diagnostic_name(),
                    );
                    current_abs_pos = placement.node().transform_position(current_abs_pos);
                }
            }
            OrderedModifierAction::Cursor(_)
            | OrderedModifierAction::PointerPreviewInput(_)
            | OrderedModifierAction::PointerInput(_)
            | OrderedModifierAction::PointerFinalInput(_) => {
                let bounds = crate::LocalToWindow::new(scale, current_abs_pos)
                    .expect("layout scale is finite and positive")
                    .map_rect(crate::FloatRect::from_position_size(PxPosition::ZERO, size));
                if bounds.contains(position) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn resolve_node_hover_cursor_icon(
    node: &crate::component_tree::ComponentNode,
    base_abs_pos: PxPosition,
    size: ComputedData,
    position: PxPosition,
    scale: f32,
    transforms: Option<&node::InputTransforms>,
) -> Option<winit::window::CursorIcon> {
    let mut current_abs_pos = base_abs_pos;
    let size = PxSize::new(size.width, size.height);
    let mut resolved = None;
    for (index, action) in node.modifier.ordered_actions().into_iter().enumerate() {
        if let Some(transform) = transforms.and_then(|transforms| transforms.get(index)) {
            current_abs_pos = transform.translation();
        }
        match action {
            OrderedModifierAction::Placement(placement) => {
                if transforms.is_none() {
                    crate::work::record(
                        node.instance_logic_id,
                        crate::work::WorkPhase::Transform,
                        placement.node().diagnostic_name(),
                    );
                    current_abs_pos = placement.node().transform_position(current_abs_pos);
                }
            }
            OrderedModifierAction::Cursor(cursor) => {
                let bounds = crate::LocalToWindow::new(scale, current_abs_pos)
                    .expect("layout scale is finite and positive")
                    .map_rect(crate::FloatRect::from_position_size(PxPosition::ZERO, size));
                if bounds.contains(position) {
                    resolved = Some(cursor.cursor_icon());
                }
            }
            _ => {}
        }
    }
    resolved
}

fn build_pointer_change_paths(
    index: &pointer::PointerIndex,
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    pointer_changes: &[PointerChange],
    cursor_position: Option<PxPosition>,
    active_pointer_paths: &mut HashMap<u64, Vec<u64>>,
) -> Vec<Vec<u64>> {
    let mut paths = Vec::with_capacity(pointer_changes.len());
    for change in pointer_changes {
        let debug_position = change.resolved_position(cursor_position);
        let path = match &change.content {
            CursorEventContent::Pressed(_) => {
                let computed_path = hit_path_instance_keys(index, tree, metadatas, debug_position);
                if computed_path.is_empty() {
                    active_pointer_paths.remove(&change.pointer_id);
                } else {
                    active_pointer_paths.insert(change.pointer_id, computed_path.clone());
                }
                computed_path
            }
            CursorEventContent::Moved(position) => active_pointer_paths
                .get(&change.pointer_id)
                .cloned()
                .unwrap_or_else(|| hit_path_instance_keys(index, tree, metadatas, Some(*position))),
            CursorEventContent::Released(_) | CursorEventContent::Cancelled(_) => {
                let computed = active_pointer_paths
                    .get(&change.pointer_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        hit_path_instance_keys(index, tree, metadatas, debug_position)
                    });
                active_pointer_paths.remove(&change.pointer_id);
                computed
            }
            CursorEventContent::Scroll(_) => active_pointer_paths
                .get(&change.pointer_id)
                .cloned()
                .unwrap_or_else(|| hit_path_instance_keys(index, tree, metadatas, debug_position)),
        };
        paths.push(path);
    }
    paths
}

fn hit_path_instance_keys(
    index: &pointer::PointerIndex,
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    position: Option<PxPosition>,
) -> Vec<u64> {
    index
        .hit_path(tree, metadatas, position)
        .into_iter()
        .filter_map(|node_id| tree.get(node_id).map(|node| node.get().instance_key))
        .collect()
}

fn collect_focus_chain_node_ids(
    root_node: indextree::NodeId,
    tree: &ComponentNodeTree,
    focus_owner: &FocusOwner,
) -> Vec<indextree::NodeId> {
    fn live_node(
        tree: &ComponentNodeTree,
        node_id: indextree::NodeId,
    ) -> Option<&indextree::Node<ComponentNode>> {
        tree.get(node_id).filter(|node| !node.is_removed())
    }

    let Some(focused_node_id) = focus_owner.active_component_node_id() else {
        return Vec::new();
    };
    if live_node(tree, focused_node_id).is_none() {
        return Vec::new();
    }

    let mut chain = Vec::new();
    let mut current = Some(focused_node_id);
    while let Some(node_id) = current {
        chain.push(node_id);
        if node_id == root_node {
            break;
        }
        current = live_node(tree, node_id).and_then(|node| node.parent());
    }
    if chain.last().copied() != Some(root_node) {
        return Vec::new();
    }
    chain.reverse();
    chain
}

#[derive(Clone)]
struct PointerNodePlan {
    context: NodeInputContext,
    modifier: Modifier,
}

struct PointerDispatchPlan {
    preorder: Vec<indextree::NodeId>,
    postorder: Vec<indextree::NodeId>,
    nodes: HashMap<indextree::NodeId, Rc<PointerNodePlan>>,
}

struct PointerInputDispatchContext<'a> {
    tree: &'a ComponentNodeTree,
    metadatas: &'a ComponentNodeMetaDatas,
    cursor_position: &'a mut Option<PxPosition>,
    pointer_changes: &'a mut [PointerChange],
    pointer_change_paths: &'a [Vec<u64>],
    nodes: &'a HashMap<indextree::NodeId, Rc<PointerNodePlan>>,
    active_pointer_paths: &'a HashMap<u64, Vec<u64>>,
    active_pointers: &'a HashMap<u64, ActivePointer>,
    modifiers: winit::keyboard::ModifiersState,
    modal: Option<indextree::NodeId>,
    popups: &'a [indextree::NodeId],
    window_requests: &'a mut WindowRequests,
    focus_owner: &'a mut FocusOwner,
}

fn dispatch_pointer_modifiers_for_node_pass(
    dispatch_ctx: &mut PointerInputDispatchContext<'_>,
    node_id: indextree::NodeId,
    pass: PointerEventPass,
) {
    let nodes = dispatch_ctx.nodes;
    let Some(plan) = nodes.get(&node_id) else {
        return;
    };
    let mut current_abs_pos = plan.context.base_abs_pos;
    for (index, action) in plan.modifier.ordered_actions().into_iter().enumerate() {
        if let Some(transform) = plan
            .context
            .input_transforms
            .as_ref()
            .and_then(|transforms| transforms.get(index))
        {
            current_abs_pos = transform.translation();
        }
        match action {
            OrderedModifierAction::Placement(placement) => {
                if plan.context.input_transforms.is_none() {
                    crate::work::record(
                        plan.context.instance_logic_id,
                        crate::work::WorkPhase::Transform,
                        placement.node().diagnostic_name(),
                    );
                    current_abs_pos = placement.node().transform_position(current_abs_pos);
                }
            }
            OrderedModifierAction::PointerPreviewInput(modifier)
                if pass == PointerEventPass::Initial =>
            {
                run_pointer_modifier_for_node(
                    dispatch_ctx,
                    node_id,
                    pass,
                    current_abs_pos,
                    modifier,
                );
            }
            OrderedModifierAction::PointerInput(modifier) if pass == PointerEventPass::Main => {
                run_pointer_modifier_for_node(
                    dispatch_ctx,
                    node_id,
                    pass,
                    current_abs_pos,
                    modifier,
                );
            }
            OrderedModifierAction::PointerFinalInput(modifier)
                if pass == PointerEventPass::Final =>
            {
                run_pointer_modifier_for_node(
                    dispatch_ctx,
                    node_id,
                    pass,
                    current_abs_pos,
                    modifier,
                );
            }
            _ => {}
        }
    }
}

fn run_pointer_handler_for_node(
    dispatch_ctx: &mut PointerInputDispatchContext<'_>,
    node_id: indextree::NodeId,
    pass: PointerEventPass,
    pointer_handler: &PointerInputHandlerFn,
) {
    let Some(abs_pos) = dispatch_ctx
        .nodes
        .get(&node_id)
        .map(|node| node.context.abs_pos)
    else {
        return;
    };
    run_pointer_input_for_node(dispatch_ctx, node_id, pass, abs_pos, false, pointer_handler);
}

fn run_pointer_modifier_for_node(
    dispatch_ctx: &mut PointerInputDispatchContext<'_>,
    node_id: indextree::NodeId,
    pass: PointerEventPass,
    abs_pos_override: PxPosition,
    pointer_modifier: &dyn PointerInputModifierNode,
) {
    run_pointer_input_for_node(
        dispatch_ctx,
        node_id,
        pass,
        abs_pos_override,
        pointer_modifier.receives_consumed(),
        |input| pointer_modifier.on_pointer_input(input),
    );
}

fn run_pointer_input_for_node<F>(
    dispatch_ctx: &mut PointerInputDispatchContext<'_>,
    node_id: indextree::NodeId,
    pass: PointerEventPass,
    abs_pos_override: PxPosition,
    receives_consumed: bool,
    dispatch: F,
) where
    F: FnOnce(PointerInput<'_>),
{
    let nodes = dispatch_ctx.nodes;
    let Some(NodeInputContext {
        local_to_window,
        input_transforms: _,
        event_clip_bounds,
        base_abs_pos: _,
        abs_pos: _,
        event_clip_rect,
        node_computed_data,
        instance_logic_id,
        instance_key,
        fn_name,
        parent_id,
    }) = nodes.get(&node_id).map(|node| &node.context)
    else {
        return;
    };
    let event_clip_rect = *event_clip_rect;
    let node_computed_data = *node_computed_data;
    let instance_logic_id = *instance_logic_id;
    let instance_key = *instance_key;
    let parent_id = *parent_id;
    #[cfg(not(feature = "profiling"))]
    let _ = parent_id;

    let abs_pos = abs_pos_override;
    let transform = crate::LocalToWindow::new(local_to_window.scale(), abs_pos)
        .expect("layout scale is finite and positive");

    let owns_sample = dispatch_ctx
        .pointer_change_paths
        .iter()
        .any(|path| path.contains(&instance_key));
    let captured_position = if owns_sample {
        None
    } else {
        dispatch_ctx
            .active_pointer_paths
            .iter()
            .filter_map(|(&pointer_id, path)| {
                if pointer_id == MOUSE_POINTER_ID || !path.contains(&instance_key) {
                    return None;
                }
                dispatch_ctx
                    .active_pointers
                    .get(&pointer_id)
                    .map(|pointer| (pointer_id, pointer.position))
            })
            .min_by_key(|(pointer_id, _)| *pointer_id)
            .map(|(_, position)| position)
    };
    let mut captured_cursor_position = captured_position.flatten();
    let mut cursor_position_ref = if captured_position.is_some() {
        &mut captured_cursor_position
    } else {
        &mut *dispatch_ctx.cursor_position
    };
    let mut dummy_cursor_position = None;
    if let (Some(cursor_pos), Some(clip_rect)) = (*cursor_position_ref, event_clip_rect)
        && !clip_rect.contains(cursor_pos)
    {
        cursor_position_ref = &mut dummy_cursor_position;
    }
    if let Some(position) = *cursor_position_ref
        && !inside_shape_clips(dispatch_ctx.tree, dispatch_ctx.metadatas, node_id, position)
    {
        cursor_position_ref = &mut dummy_cursor_position;
    }
    if let (Some(position), Some(bounds)) = (*cursor_position_ref, *event_clip_bounds)
        && !bounds.contains(position)
    {
        cursor_position_ref = &mut dummy_cursor_position;
    }
    let mut selected_change_indices = Vec::new();
    let mut local_pointer_changes = Vec::new();
    let mut propagation_blocked = false;
    for (index, change) in dispatch_ctx.pointer_changes.iter().enumerate() {
        if let Some((blocker, blocked_pass)) = change.propagation_blocker() {
            let descendant_final = blocked_pass == PointerEventPass::Main
                && pass == PointerEventPass::Final
                && node_id
                    .ancestors(dispatch_ctx.tree)
                    .any(|ancestor| ancestor == blocker);
            if !descendant_final {
                propagation_blocked = true;
                continue;
            }
        }
        if change.is_consumed() && !receives_consumed {
            continue;
        }
        let Some(path) = dispatch_ctx.pointer_change_paths.get(index) else {
            continue;
        };
        if path.contains(&instance_key) {
            selected_change_indices.push(index);
            let mut local_change = change.clone();
            if transform.scale() != 1.0
                && let CursorEventContent::Scroll(scroll) = &mut local_change.content
            {
                scroll.normalize_to_pixels();
                scroll.delta_x /= transform.scale();
                scroll.delta_y /= transform.scale();
            }
            local_pointer_changes.push(local_change);
        }
    }
    if (owns_sample && propagation_blocked && local_pointer_changes.is_empty())
        || (!owns_sample
            && captured_position.is_none()
            && cursor_position_ref.is_some_and(|position| {
                pointer::pointer_occluded(
                    dispatch_ctx.tree,
                    dispatch_ctx.metadatas,
                    dispatch_ctx.modal,
                    dispatch_ctx.popups,
                    node_id,
                    position,
                )
            }))
    {
        cursor_position_ref = &mut dummy_cursor_position;
    }
    let current_cursor_position = cursor_position_ref.map(|pos| transform.inverse_point(pos));
    #[cfg(feature = "profiling")]
    let mut profiler_guard = Some(ProfilerScopeGuard::new(
        ProfilerPhase::Input,
        Some(node_id),
        parent_id,
        Some(fn_name),
    ));
    let replay_boundary_instance_key =
        nearest_replay_boundary_instance_key(node_id, dispatch_ctx.tree);
    let _node_ctx_guard =
        push_current_node_with_instance_logic_id(node_id, instance_logic_id, fn_name);
    let _instance_ctx_guard = push_current_component_instance_key(replay_boundary_instance_key);
    let _phase_guard = push_phase(RuntimePhase::Input);
    let _focus_owner_guard = bind_focus_owner(dispatch_ctx.focus_owner);
    let input = PointerInput {
        node_id,
        pass,
        local_to_window: transform,
        computed_data: node_computed_data,
        cursor_position_rel: current_cursor_position,
        cursor_position_abs: cursor_position_ref,
        pointer_changes: &mut local_pointer_changes,
        key_modifiers: dispatch_ctx.modifiers,
        ime_request: &mut dispatch_ctx.window_requests.ime_request,
        request_window_drag: &mut dispatch_ctx.window_requests.request_window_drag,
    };
    crate::runtime::with_pointer_state_reader(instance_key, || dispatch(input));
    for (local_change, &original_index) in local_pointer_changes
        .iter()
        .zip(selected_change_indices.iter())
    {
        if let Some(original) = dispatch_ctx.pointer_changes.get_mut(original_index) {
            let mut window_change = local_change.clone();
            if let CursorEventContent::Scroll(scroll) = &mut window_change.content {
                scroll.delta_x *= transform.scale();
                scroll.delta_y *= transform.scale();
            }
            *original = window_change;
        }
    }

    #[cfg(feature = "profiling")]
    {
        let abs_tuple = (abs_pos.x_px().0, abs_pos.y_px().0);
        if let Some(g) = &mut profiler_guard {
            g.set_positions(Some(abs_tuple));
        }
        let _ = profiler_guard.take();
    }
    let ime_client = dispatch_ctx
        .window_requests
        .ime_request
        .as_ref()
        .filter(|request| request.position.is_none())
        .and_then(|_| dispatch_ctx.focus_owner.active_component_node_id())
        .filter(|focused| {
            focused
                .ancestors(dispatch_ctx.tree)
                .any(|owner| owner == node_id)
                || node_id
                    .ancestors(dispatch_ctx.tree)
                    .any(|owner| owner == *focused)
        })
        .and(dispatch_ctx.focus_owner.active_handle_id());
    attach_ime_position_if_needed(
        dispatch_ctx.window_requests,
        transform,
        ime_client,
        dispatch_ctx.focus_owner.active_handle_id(),
    );
}

struct KeyboardInputDispatchContext<'a> {
    tree: &'a ComponentNodeTree,
    metadatas: &'a ComponentNodeMetaDatas,
    keyboard_events: &'a mut Vec<crate::KeyboardEvent>,
    modifiers: winit::keyboard::ModifiersState,
    timestamp: crate::time::Instant,
    ime_client: Option<FocusHandleId>,
    window_requests: &'a mut WindowRequests,
    focus_owner: &'a mut FocusOwner,
}

fn run_keyboard_input_for_node<F>(
    dispatch_ctx: &mut KeyboardInputDispatchContext<'_>,
    node_id: indextree::NodeId,
    dispatch: F,
) where
    F: FnOnce(KeyboardInput<'_>),
{
    let Some(NodeInputContext {
        local_to_window: transform,
        abs_pos,
        event_clip_rect: _,
        node_computed_data,
        instance_logic_id,
        instance_key: _,
        fn_name,
        parent_id,
        ..
    }) = resolve_node_input_context(dispatch_ctx.tree, dispatch_ctx.metadatas, node_id)
    else {
        return;
    };
    #[cfg(not(feature = "profiling"))]
    let _ = (parent_id, abs_pos);

    #[cfg(feature = "profiling")]
    let mut profiler_guard = Some(ProfilerScopeGuard::new(
        ProfilerPhase::Input,
        Some(node_id),
        parent_id,
        Some(fn_name),
    ));
    let replay_boundary_instance_key =
        nearest_replay_boundary_instance_key(node_id, dispatch_ctx.tree);
    let _node_ctx_guard =
        push_current_node_with_instance_logic_id(node_id, instance_logic_id, fn_name);
    let _instance_ctx_guard = push_current_component_instance_key(replay_boundary_instance_key);
    let _phase_guard = push_phase(RuntimePhase::Input);
    let _focus_owner_guard = bind_focus_owner(dispatch_ctx.focus_owner);
    let input = KeyboardInput {
        computed_data: node_computed_data,
        keyboard_events: dispatch_ctx.keyboard_events,
        key_modifiers: dispatch_ctx.modifiers,
        timestamp: dispatch_ctx.timestamp,
        ime_request: &mut dispatch_ctx.window_requests.ime_request,
    };
    dispatch(input);

    #[cfg(feature = "profiling")]
    {
        let abs_tuple = (abs_pos.x_px().0, abs_pos.y_px().0);
        if let Some(g) = &mut profiler_guard {
            g.set_positions(Some(abs_tuple));
        }
        let _ = profiler_guard.take();
    }
    attach_ime_position_if_needed(
        dispatch_ctx.window_requests,
        transform,
        dispatch_ctx.ime_client,
        dispatch_ctx.focus_owner.active_handle_id(),
    );
}

struct ImeInputDispatchContext<'a> {
    tree: &'a ComponentNodeTree,
    metadatas: &'a ComponentNodeMetaDatas,
    ime_events: &'a mut Vec<winit::event::Ime>,
    window_requests: &'a mut WindowRequests,
    focus_owner: &'a mut FocusOwner,
    client: Option<FocusHandleId>,
}

impl ImeInputDispatchContext<'_> {
    fn run(&mut self, node_id: NodeId, dispatch: impl FnOnce(ImeInput<'_>)) {
        let Some(NodeInputContext {
            local_to_window: transform,
            abs_pos,
            event_clip_rect: _,
            node_computed_data,
            instance_logic_id,
            instance_key: _,
            fn_name,
            parent_id,
            ..
        }) = resolve_node_input_context(self.tree, self.metadatas, node_id)
        else {
            return;
        };
        #[cfg(not(feature = "profiling"))]
        let _ = (parent_id, abs_pos);

        #[cfg(feature = "profiling")]
        let mut profiler_guard = Some(ProfilerScopeGuard::new(
            ProfilerPhase::Input,
            Some(node_id),
            parent_id,
            Some(fn_name),
        ));
        let replay_boundary_instance_key = nearest_replay_boundary_instance_key(node_id, self.tree);
        let _node_ctx_guard =
            push_current_node_with_instance_logic_id(node_id, instance_logic_id, fn_name);
        let _instance_ctx_guard = push_current_component_instance_key(replay_boundary_instance_key);
        let _phase_guard = push_phase(RuntimePhase::Input);
        let _focus_owner_guard = bind_focus_owner(self.focus_owner);
        let input = ImeInput {
            computed_data: node_computed_data,
            ime_events: self.ime_events,
            ime_request: &mut self.window_requests.ime_request,
        };
        dispatch(input);

        #[cfg(feature = "profiling")]
        {
            let abs_tuple = (abs_pos.x_px().0, abs_pos.y_px().0);
            if let Some(g) = &mut profiler_guard {
                g.set_positions(Some(abs_tuple));
            }
            let _ = profiler_guard.take();
        }
        attach_ime_position_if_needed(
            self.window_requests,
            transform,
            self.client,
            self.focus_owner.active_handle_id(),
        );
    }
}

fn dispatch_default_focus_keyboard_navigation(
    tree: &ComponentNodeTree,
    keyboard_events: &mut Vec<crate::KeyboardEvent>,
    modifiers: winit::keyboard::ModifiersState,
    focus_owner: &mut FocusOwner,
) -> Option<FocusDirection> {
    if keyboard_events.is_empty() {
        return None;
    }

    let mut pending_focus_move_retry = None;
    keyboard_events.retain(|event| {
        if pending_focus_move_retry.is_some() {
            return false;
        }
        let Some(direction) = default_focus_navigation_direction(event, modifiers) else {
            return true;
        };
        match try_dispatch_focus_move_request(tree, direction, focus_owner) {
            FocusMoveRequestResult::Moved => false,
            FocusMoveRequestResult::Retry(direction) => {
                pending_focus_move_retry = Some(direction);
                false
            }
            FocusMoveRequestResult::NotHandled => true,
        }
    });
    pending_focus_move_retry
}

fn default_focus_navigation_direction(
    event: &crate::KeyboardEvent,
    modifiers: winit::keyboard::ModifiersState,
) -> Option<FocusDirection> {
    if event.state != winit::event::ElementState::Pressed {
        return None;
    }

    if modifiers.control_key() || modifiers.alt_key() || modifiers.super_key() {
        return None;
    }

    match &event.logical_key {
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Tab) => {
            if modifiers.shift_key() {
                Some(FocusDirection::Previous)
            } else {
                Some(FocusDirection::Next)
            }
        }
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::ArrowLeft) => {
            (!modifiers.shift_key()).then_some(FocusDirection::Left)
        }
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::ArrowRight) => {
            (!modifiers.shift_key()).then_some(FocusDirection::Right)
        }
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::ArrowUp) => {
            (!modifiers.shift_key()).then_some(FocusDirection::Up)
        }
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::ArrowDown) => {
            (!modifiers.shift_key()).then_some(FocusDirection::Down)
        }
        _ => None,
    }
}

enum FocusMoveRequestResult {
    NotHandled,
    Moved,
    Retry(FocusDirection),
}

fn try_dispatch_focus_move_request(
    tree: &ComponentNodeTree,
    direction: FocusDirection,
    focus_owner: &mut FocusOwner,
) -> FocusMoveRequestResult {
    if !focus_owner.allows_navigation() {
        return FocusMoveRequestResult::NotHandled;
    }
    if focus_owner.move_focus(direction) {
        return FocusMoveRequestResult::Moved;
    }
    if dispatch_focus_beyond_bounds_request(tree, direction, focus_owner) {
        return FocusMoveRequestResult::Retry(direction);
    }
    FocusMoveRequestResult::NotHandled
}

fn dispatch_focus_beyond_bounds_request(
    tree: &ComponentNodeTree,
    direction: FocusDirection,
    focus_owner: &FocusOwner,
) -> bool {
    let Some(active) = focus_owner.active_component_node_id() else {
        return false;
    };
    for node_id in layer_ancestors(tree, active) {
        let Some(node_ref) = tree.get(node_id) else {
            break;
        };
        let node = node_ref.get();
        if let Some(handler) = &node.interaction().focus_beyond_bounds_handler
            && handler.call(direction)
        {
            return true;
        }
    }
    false
}

fn needs_deferred_focus_retry(focus_owner: &FocusOwner, has_queued_input: bool) -> bool {
    focus_owner.keyboard_is_deferred() && (has_queued_input || focus_owner.has_pending_reveal())
}

pub(crate) fn dispatch_pending_focus_reveal_request(
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    focus_owner: &mut FocusOwner,
    retry_active_focus: bool,
) -> bool {
    let handle_id = focus_owner.take_pending_reveal().or_else(|| {
        retry_active_focus
            .then(|| focus_owner.active_handle_id())
            .flatten()
    });
    let Some(handle_id) = handle_id else {
        return false;
    };
    dispatch_focus_reveal_request(tree, metadatas, focus_owner, handle_id)
}

fn dispatch_focus_reveal_request(
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    focus_owner: &FocusOwner,
    handle_id: FocusHandleId,
) -> bool {
    let Some(target_node_id) = focus_owner.component_node_id_of(handle_id) else {
        return false;
    };
    let Some(target_bounds) = component_node_bounds_precise(metadatas, target_node_id) else {
        return false;
    };

    for node_id in layer_ancestors(tree, target_node_id) {
        let Some(node_ref) = tree.get(node_id) else {
            break;
        };
        let Some(viewport_rect) = component_node_viewport_rect(metadatas, node_id) else {
            continue;
        };
        let node = node_ref.get();
        if let Some(handler) = &node.interaction().focus_reveal_handler {
            let metadata = metadatas
                .get(&node_id)
                .expect("Reveal container must have metadata");
            let origin = metadata.abs_position.unwrap_or(PxPosition::ZERO);
            let transform = metadata.local_to_window().unwrap_or_else(|| {
                crate::LocalToWindow::new(1.0, origin).expect("unit scale is a valid transform")
            });
            let viewport_bounds = component_node_bounds_precise(metadatas, node_id)
                .and_then(|bounds| {
                    metadata
                        .event_clip_bounds()
                        .map_or(Some(bounds), |clip| clip.intersection(bounds))
                })
                .unwrap_or_else(|| viewport_rect.into());
            let handled = handler.call(crate::focus::FocusRevealRequest::with_geometry(
                target_bounds,
                viewport_bounds,
                transform,
            ));
            if handled {
                return true;
            }
        }
    }
    false
}

fn component_node_bounds_precise(
    metadatas: &ComponentNodeMetaDatas,
    node_id: NodeId,
) -> Option<crate::FloatRect> {
    let metadata = metadatas.get(&node_id)?;
    let origin = metadata.abs_position?;
    let size = metadata.computed_data?;
    let transform = metadata.local_to_window().unwrap_or_else(|| {
        crate::LocalToWindow::new(1.0, origin).expect("unit scale is a valid transform")
    });
    Some(transform.map_rect(crate::FloatRect::from_position_size(
        PxPosition::ZERO,
        PxSize::new(size.width, size.height),
    )))
}

fn component_node_bounds_rect(
    metadatas: &ComponentNodeMetaDatas,
    node_id: indextree::NodeId,
) -> Option<PxRect> {
    let metadata = metadatas.get(&node_id)?;
    let _ = metadata;
    component_node_bounds_precise(metadatas, node_id).map(crate::FloatRect::outward)
}

fn component_node_viewport_rect(
    metadatas: &ComponentNodeMetaDatas,
    node_id: indextree::NodeId,
) -> Option<PxRect> {
    let node_rect = component_node_bounds_rect(metadatas, node_id)?;
    let metadata = metadatas.get(&node_id)?;
    Some(
        metadata
            .event_clip_rect()
            .and_then(|clip_rect| clip_rect.intersection(&node_rect))
            .unwrap_or(node_rect),
    )
}

fn is_relayout_boundary(
    node_id: NodeId,
    instance_key: u64,
    snapshots: &LayoutSnapshotMap,
    metadatas: &ComponentNodeMetaDatas,
) -> bool {
    let Some(entry) = snapshots.entries.get(&instance_key) else {
        return false;
    };
    if entry.intrinsic_dependencies {
        return false;
    }
    let base = entry.draw_layout.base_constraint;
    if base.width.max != Some(base.width.min) || base.height.max != Some(base.height.min) {
        return false;
    }
    metadatas
        .get(&node_id)
        .is_some_and(|m| m.computed_data == Some(entry.size) && m.abs_position.is_some())
}

fn expand_escalated_boundaries(
    tree: &ComponentNodeTree,
    escalated: &[NodeId],
    paths: &mut node_map::DenseNodeMap<DirtyLayoutPath>,
) {
    for &boundary_id in escalated {
        let mut layout_child = boundary_id;
        let mut current = tree
            .get(boundary_id)
            .and_then(|node| node.parent().filter(|_| !node.get().has_popup()));
        while let Some(node_id) = current {
            let Some(node) = tree.get(node_id) else { break };
            let data = node.get();
            current = node.parent().filter(|_| !data.has_popup());
            if data.role != NodeRole::Layout && current.is_some() {
                continue;
            }
            let (path, new) = paths.get_or_insert_with_flag(node_id, || DirtyLayoutPath {
                measure: false,
                placement: false,
                children: SmallVec::new(),
            });
            if !path.measure && !path.children.contains(&layout_child) {
                path.children.push(layout_child);
            }
            if !new {
                break;
            }
            layout_child = node_id;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_dirty_layout_paths(
    root_node: NodeId,
    tree: &ComponentNodeTree,
    node_ids: &HashMap<u64, indextree::NodeId>,
    measure_self: &HashSet<u64>,
    placement_self: &HashSet<u64>,
    paths: &mut node_map::DenseNodeMap<DirtyLayoutPath>,
    recycled_vecs: &mut Vec<SmallVec<[NodeId; 1]>>,
    boundary_check: Option<(&LayoutSnapshotMap, &ComponentNodeMetaDatas)>,
    relayout_roots: &mut Vec<NodeId>,
) {
    let has_placement = !placement_self.is_empty();
    for (is_seed_measure, dirty_key) in measure_self
        .iter()
        .map(|k| (true, k))
        .chain(placement_self.difference(measure_self).map(|k| (false, k)))
    {
        let mut current = node_ids.get(dirty_key).copied();
        let mut layout_child = None;
        while let Some(node_id) = current {
            let Some(node) = tree.get(node_id) else { break };
            let data = node.get();
            current = node.parent().filter(|_| !data.has_popup());
            if data.role != NodeRole::Layout && current.is_some() {
                continue;
            }
            let is_seed = layout_child.is_none();
            let (path, new) = paths.get_or_insert_with_flag(node_id, || DirtyLayoutPath {
                measure: if is_seed {
                    is_seed_measure
                } else {
                    measure_self.contains(&data.instance_key)
                },
                placement: if !has_placement {
                    false
                } else if is_seed && !is_seed_measure {
                    true
                } else {
                    placement_self.contains(&data.instance_key)
                },
                children: SmallVec::new(),
            });
            if let Some(child) = layout_child
                && !path.measure
            {
                if path.children.len() == 1
                    && !path.children.spilled()
                    && let Some(mut buf) = recycled_vecs.pop()
                {
                    buf.push(path.children[0]);
                    path.children = buf;
                }
                path.children.push(child);
            }
            // A previously visited parent already carries its own path to the root.
            if !new {
                break;
            }
            if layout_child.is_some()
                && node_id != root_node
                && !path.measure
                && !path.placement
                && let Some((snapshots, metadatas)) = boundary_check
                && is_relayout_boundary(node_id, data.instance_key, snapshots, metadatas)
            {
                relayout_roots.push(node_id);
                break;
            }
            layout_child = Some(node_id);
        }
    }
}

fn record_layout_commands(
    root_node: indextree::NodeId,
    tree: &ComponentNodeTree,
    metadatas: &mut ComponentNodeMetaDatas,
) {
    struct DrawModifierChainContent<'a> {
        instance: u64,
        draw_nodes: &'a [(&'a dyn crate::modifier::DrawModifierNode, DrawLayoutBounds)],
        node_draw: Option<&'a dyn crate::modifier::DrawModifierNode>,
        node_bounds: Option<DrawLayoutBounds>,
        parent_bounds: DrawLayoutBounds,
        pending_start: usize,
    }

    struct TerminalDrawContent;

    impl DrawModifierContent for TerminalDrawContent {
        fn draw(&mut self, _input: &mut RenderInput<'_>) {}
    }

    impl DrawModifierContent for DrawModifierChainContent<'_> {
        fn draw(&mut self, input: &mut RenderInput<'_>) {
            input.finish_draw_range(self.pending_start, self.parent_bounds);
            if let Some(((draw_modifier, bounds), remaining)) = self.draw_nodes.split_first() {
                input.draw_bounds = *bounds;
                let start = input.recorded_op_count();
                let mut draw_ctx = DrawModifierContext {
                    render_input: input,
                };
                let mut next = DrawModifierChainContent {
                    instance: self.instance,
                    draw_nodes: remaining,
                    node_draw: self.node_draw,
                    node_bounds: self.node_bounds,
                    parent_bounds: *bounds,
                    pending_start: start,
                };
                crate::work::record(
                    self.instance,
                    crate::work::WorkPhase::Paint,
                    draw_modifier.diagnostic_name(),
                );
                draw_modifier.draw(&mut draw_ctx, &mut next);
                input.finish_draw_range(next.pending_start, *bounds);
            } else if let (Some(node_draw), Some(bounds)) = (self.node_draw, self.node_bounds) {
                input.draw_bounds = bounds;
                let start = input.recorded_op_count();
                let mut draw_ctx = DrawModifierContext {
                    render_input: input,
                };
                crate::work::record(
                    self.instance,
                    crate::work::WorkPhase::Paint,
                    node_draw.diagnostic_name(),
                );
                node_draw.draw(&mut draw_ctx, &mut TerminalDrawContent);
                input.finish_draw_range(start, bounds);
            }
            input.draw_bounds = self.parent_bounds;
            self.pending_start = input.recorded_op_count();
        }
    }

    let mut pending = std::mem::take(&mut metadatas.paint_dirty_nodes);
    if pending.is_empty() {
        metadatas.paint_dirty_nodes = pending;
        return;
    }
    let active_session = crate::RuntimeSession::current();
    let _phase = push_phase(RuntimePhase::Paint);
    for node_id in pending.drain() {
        let Some(node) = tree.get(node_id).filter(|node| !node.is_removed()) else {
            continue;
        };
        let visible = metadatas
            .get(&node_id)
            .is_some_and(|metadata| metadata.abs_position.is_some())
            || layer_ancestors(tree, node_id).all(|ancestor| {
                tree[ancestor].get().role != NodeRole::Layout
                    || metadatas.get(&ancestor).is_some_and(|metadata| {
                        metadata.computed_data.is_some()
                            && (ancestor == root_node || metadata.rel_position.is_some())
                    })
            });
        if !visible {
            continue;
        }
        let node_ref = node.get();
        let has_modifier_draw = node_ref.modifier.has_draw();
        let node_draw = node_ref.draw_node().and_then(|draw| draw.as_optional_ref());
        if !has_modifier_draw && node_draw.is_none() {
            let (had_ops, visual_changed) = if let Some(metadata) = metadatas.get_mut(&node_id) {
                let had_ops = !metadata.fragment.ops().is_empty();
                let visual_changed = metadata.clips_children
                    || metadata.clip_region().is_some()
                    || metadata.opacity != 1.0;
                if had_ops {
                    metadata.fragment = Default::default();
                }
                if visual_changed {
                    metadata.clips_children = false;
                    metadata.set_clip_region(None);
                    metadata.opacity = 1.0;
                }
                metadata.paint_dirty = false;
                (had_ops, visual_changed)
            } else {
                (false, false)
            };
            if had_ops {
                metadatas.paint_changed.insert(node_id);
                if !metadatas.platform_view_nodes.is_empty() {
                    metadatas.platform_view_nodes.remove(&node_id);
                }
            }
            if visual_changed {
                metadatas.mark_geometry_dirty(node_id);
            }
            continue;
        }
        struct PaintInstanceGuard<'a> {
            session: Option<&'a crate::RuntimeSession>,
            _fallback: Option<crate::runtime::CurrentComponentInstanceGuard>,
        }
        impl Drop for PaintInstanceGuard<'_> {
            fn drop(&mut self) {
                if let Some(session) = self.session {
                    session
                        .execution_context()
                        .borrow_mut()
                        .current_component_instance_stack
                        .pop();
                }
            }
        }
        let _instance = if let Some(session) = active_session.as_ref() {
            session
                .execution_context()
                .borrow_mut()
                .current_component_instance_stack
                .push(node_ref.instance_key);
            crate::runtime::clear_phase_state_reads_in(
                session,
                node_ref.instance_key,
                crate::runtime::ReadPhase::Paint,
            );
            PaintInstanceGuard {
                session: Some(session),
                _fallback: None,
            }
        } else {
            let guard = push_current_component_instance_key(node_ref.instance_key);
            crate::runtime::clear_phase_state_reads(
                node_ref.instance_key,
                crate::runtime::ReadPhase::Paint,
            );
            PaintInstanceGuard {
                session: None,
                _fallback: Some(guard),
            }
        };
        #[cfg(feature = "profiling")]
        let _record_profiler_guard = {
            let parent_id = node.parent();
            Some(ProfilerScopeGuard::new(
                ProfilerPhase::Record,
                Some(node_id),
                parent_id,
                Some(node_ref.fn_name),
            ))
        };
        // Recording also runs on layout cache hits, so visual state must be
        // reset independently of measurement invalidation.
        let previous_visual = metadatas.get_mut(&node_id).map(|metadata| {
            let prev = (
                metadata.clips_children,
                metadata.clip_region().copied(),
                metadata.opacity,
            );
            metadata.fragment = Default::default();
            metadata.clips_children = false;
            metadata.set_clip_region(None);
            metadata.opacity = 1.0;
            prev
        });
        let mut input = RenderInput::new(node_id, metadatas);
        let mut bounds = Some(input.draw_bounds);
        let mut draw_nodes = SmallVec::<[_; 4]>::new();
        if has_modifier_draw || node_ref.modifier.has_layout() {
            let mut layer_index = 0;
            let layers = input.draw_layers();
            node_ref.modifier.for_each_layout_or_draw_action(|action| {
                if let Some(draw) = action {
                    if let Some(bounds) = bounds {
                        draw_nodes.push((draw, bounds));
                    }
                } else {
                    bounds = layers.get(layer_index).copied().flatten();
                    layer_index += 1;
                }
            });
        }
        if draw_nodes.len() == 1 && node_draw.is_none() {
            let (draw_modifier, draw_bounds) = draw_nodes[0];
            input.draw_bounds = draw_bounds;
            let mut draw_ctx = DrawModifierContext {
                render_input: &mut input,
            };
            if let Some(session) = active_session.as_ref() {
                crate::work::record_in(
                    session,
                    node_ref.instance_logic_id,
                    crate::work::WorkPhase::Paint,
                    draw_modifier.diagnostic_name(),
                );
            } else {
                crate::work::record(
                    node_ref.instance_logic_id,
                    crate::work::WorkPhase::Paint,
                    draw_modifier.diagnostic_name(),
                );
            }
            draw_modifier.draw(&mut draw_ctx, &mut TerminalDrawContent);
            input.finish_draw_range(0, draw_bounds);
        } else if draw_nodes.is_empty()
            && let (Some(node_draw), Some(draw_bounds)) = (node_draw, bounds)
        {
            input.draw_bounds = draw_bounds;
            let mut draw_ctx = DrawModifierContext {
                render_input: &mut input,
            };
            if let Some(session) = active_session.as_ref() {
                crate::work::record_in(
                    session,
                    node_ref.instance_logic_id,
                    crate::work::WorkPhase::Paint,
                    node_draw.diagnostic_name(),
                );
            } else {
                crate::work::record(
                    node_ref.instance_logic_id,
                    crate::work::WorkPhase::Paint,
                    node_draw.diagnostic_name(),
                );
            }
            node_draw.draw(&mut draw_ctx, &mut TerminalDrawContent);
            input.finish_draw_range(0, draw_bounds);
        } else if !draw_nodes.is_empty() || node_draw.is_some() {
            let mut content = DrawModifierChainContent {
                instance: node_ref.instance_logic_id,
                draw_nodes: &draw_nodes,
                node_draw,
                node_bounds: bounds,
                parent_bounds: input.draw_bounds,
                pending_start: 0,
            };
            content.draw(&mut input);
        }
        metadatas.paint_changed.insert(node_id);
        let (has_platform_view, next_visual) = if let Some(metadata) = metadatas.get_mut(&node_id) {
            metadata.paint_dirty = false;
            let ops = metadata.fragment.ops();
            let has_pv = if ops.len() == 1 {
                matches!(ops[0].command, crate::render::Command::PlatformView(_))
            } else {
                ops.iter()
                    .any(|op| matches!(op.command, crate::render::Command::PlatformView(_)))
            };
            let next_vis = Some((
                metadata.clips_children,
                metadata.clip_region().copied(),
                metadata.opacity,
            ));
            (has_pv, next_vis)
        } else {
            (false, None)
        };
        if has_platform_view {
            metadatas.platform_view_nodes.insert(node_id);
        } else if !metadatas.platform_view_nodes.is_empty() {
            metadatas.platform_view_nodes.remove(&node_id);
        }
        if previous_visual != next_visual {
            metadatas.mark_geometry_dirty(node_id);
        }
    }
    if pending.capacity() <= 16_384 {
        metadatas.paint_dirty_nodes = pending;
    }
}

#[derive(Clone, Copy, PartialEq)]
struct PreparedLayoutMetadata {
    local_position: PxPosition,
    local_to_window: crate::LocalToWindow,
    child_local_to_window: crate::LocalToWindow,
    size: PxSize,
    clips_children: bool,
    cumulative_opacity: f32,
    has_shape_clipping: bool,
}

impl PreparedLayoutMetadata {
    fn child_geometry_eq(&self, other: &Self) -> bool {
        self.child_local_to_window == other.child_local_to_window
            && self.cumulative_opacity == other.cumulative_opacity
            && self.has_shape_clipping == other.has_shape_clipping
    }
}

fn map_clip_region(
    mut region: crate::render::ClipRegion,
    transform: crate::LocalToWindow,
) -> crate::render::ClipRegion {
    region.position = transform.map_point(region.position);
    region.size = [
        region.size[0] * transform.scale(),
        region.size[1] * transform.scale(),
    ];
    if let crate::render::ClipShape::RoundedRectangle { ref mut radii, .. } = region.shape {
        for radius in radii {
            *radius *= transform.scale();
        }
    }
    region
}

fn record_frame_stage(timer: &mut Option<Instant>, stage: &'static str) {
    if let Some(start) = timer {
        tracing::debug!(target: "tessera_ui::frame_cost", stage, duration_ns = start.elapsed().as_nanos(), "frame_stage_cpu");
        *start = Instant::now();
    }
}

fn geometry_parent(tree: &ComponentNodeTree, node_id: NodeId) -> Option<NodeId> {
    if is_popup(tree, node_id) {
        return None;
    }
    popup_anchor(tree, node_id)
}

/// The nearest layout ancestor, or the build root.
fn popup_anchor(tree: &ComponentNodeTree, node_id: NodeId) -> Option<NodeId> {
    node_id
        .ancestors(tree)
        .skip(1)
        .find(|&id| tree[id].get().role == NodeRole::Layout || tree[id].parent().is_none())
}

pub(crate) fn is_popup(tree: &ComponentNodeTree, node_id: NodeId) -> bool {
    tree.get(node_id).is_some_and(|node| node.get().has_popup())
}

/// Ancestors of `node_id` up to and including the root of its layer, from
/// the node upwards.
pub(crate) fn layer_ancestors(
    tree: &ComponentNodeTree,
    node_id: NodeId,
) -> impl Iterator<Item = NodeId> + '_ {
    let mut done = false;
    node_id.ancestors(tree).take_while(move |&id| {
        if done {
            return false;
        }
        done = is_popup(tree, id);
        true
    })
}

/// The popup roots containing `node_id`, outermost first.
pub(crate) fn popup_chain(tree: &ComponentNodeTree, node_id: NodeId) -> SmallVec<[NodeId; 2]> {
    let mut chain: SmallVec<[NodeId; 2]> = node_id
        .ancestors(tree)
        .filter(|&id| is_popup(tree, id))
        .collect();
    chain.reverse();
    chain
}

/// Orders the layer containing `node_id` before positions within that layer.
///
/// Comparing `prefix ++ path` lexicographically places main content below
/// every popup, a popup's content below the popups it declares, and sibling
/// popups by modality and then opening order.
pub(crate) fn layer_order_prefix(
    tree: &ComponentNodeTree,
    node_id: NodeId,
) -> SmallVec<[usize; 4]> {
    let mut prefix = SmallVec::new();
    for popup in popup_chain(tree, node_id) {
        let config = tree[popup].get().popup().expect("popup root");
        prefix.extend([
            1,
            usize::from(config.modal),
            usize::try_from(config.sequence).unwrap_or(usize::MAX),
        ]);
    }
    prefix.push(0);
    prefix
}

/// The stacking order of `node_id`: its layer, then its sibling path within
/// that layer. Later paths are drawn and hit-tested above earlier ones.
pub(crate) fn layer_order_path(tree: &ComponentNodeTree, node_id: NodeId) -> Vec<usize> {
    let mut path = layer_order_prefix(tree, node_id).to_vec();
    let start = path.len();
    path.extend(layer_ancestors(tree, node_id).map(|id| sibling_index(id, tree)));
    path[start..].reverse();
    path
}

/// Whether a modal popup blocks `node_id`.
pub(crate) fn blocked_by_modal(
    tree: &ComponentNodeTree,
    modal: Option<NodeId>,
    node_id: NodeId,
) -> bool {
    modal.is_some_and(|modal| !node_id.ancestors(tree).any(|id| id == modal))
}

fn layout_rect_in_space(
    tree: &ComponentNodeTree,
    metadata: &ComponentNodeMetaDatas,
    node_id: NodeId,
) -> Option<crate::FloatRect> {
    let size = metadata.get(&node_id)?.prepared_layout?.size;
    let mut transform = crate::LocalToWindow::IDENTITY;
    let mut child_position = None;
    let mut ancestors = node_id.ancestors(tree);
    while let Some(id) = ancestors.next() {
        let node = tree[id].get();
        if node.role != NodeRole::Layout {
            continue;
        }
        if node.has_popup() && !node.layout_coordinate_space {
            // Popup layers are placed in window coordinates rather than
            // relative to their parent, so map across them through the window.
            let space = ancestors.find(|&id| {
                let node = tree[id].get();
                node.role == NodeRole::Layout && node.layout_coordinate_space
            })?;
            let rect = metadata
                .get(&node_id)?
                .local_to_window()?
                .map_rect(crate::FloatRect::from_position_size(PxPosition::ZERO, size));
            return Some(metadata.get(&space)?.local_to_window()?.inverse_rect(rect));
        }
        let prepared = metadata.get(&id)?.prepared_layout?;
        if let Some(position) = child_position {
            transform = crate::LocalToWindow::new(node.children_scale, PxPosition::ZERO)?
                .with_local_origin(position)
                .compose(transform)?;
        }
        if node.layout_coordinate_space {
            return Some(
                transform.map_rect(crate::FloatRect::from_position_size(PxPosition::ZERO, size)),
            );
        }
        child_position = Some(prepared.local_position);
    }
    None
}

#[derive(Clone, Copy)]
struct InheritedGeometry {
    transform: crate::LocalToWindow,
    clip_bounds: Option<crate::FloatRect>,
    opacity: f32,
    has_shape_clipping: bool,
}

fn prepare_layout_metadata_for_node(
    node: &ComponentNode,
    metadata: &mut ComponentNodeMetaData,
    parent: InheritedGeometry,
    is_root: bool,
    reuse_local_placement: bool,
) -> (
    Option<PreparedLayoutMetadata>,
    Option<crate::FloatRect>,
    bool,
) {
    if reuse_local_placement
        && parent.transform.scale() == 1.0
        && node.children_scale == 1.0
        && !metadata.clips_children
        && !metadata.has_clip_regions()
        && metadata.opacity == 1.0
        && let Some(rel_pos) = metadata.rel_position
        && let Some(previous) = metadata.prepared_layout
    {
        if let Some(transforms) = &mut metadata.input_transforms {
            transforms.parent = parent.transform;
        }
        let local_position = previous.local_position;
        let base_self_position = parent.transform.translation() + rel_pos;
        let local_to_window = parent.transform.with_local_origin(local_position);
        let self_position = local_to_window.translation();
        metadata.has_shape_clipping = parent.has_shape_clipping;
        metadata.base_abs_position = Some(base_self_position);
        metadata.abs_position = Some(self_position);
        metadata.set_event_clip_bounds(parent.clip_bounds);
        metadata.set_child_clip_bounds(parent.clip_bounds);
        let prepared = PreparedLayoutMetadata {
            local_position,
            local_to_window,
            child_local_to_window: local_to_window,
            size: previous.size,
            clips_children: false,
            cumulative_opacity: parent.opacity,
            has_shape_clipping: parent.has_shape_clipping,
        };
        metadata.prepared_layout = Some(prepared);
        metadata.geometry_initialized = true;
        return (Some(prepared), parent.clip_bounds, false);
    }
    metadata.has_shape_clipping = parent.has_shape_clipping || metadata.clip_region().is_some();
    let rel_pos = match metadata.rel_position {
        Some(pos) => pos,
        None if is_root => PxPosition::ZERO,
        _ => {
            metadata.base_abs_position = None;
            metadata.abs_position = None;
            metadata.set_event_clip_bounds(None);
            metadata.set_child_clip_bounds(None);
            metadata.prepared_layout = None;
            metadata.set_prepared_clip_region(None);
            metadata.geometry_initialized = true;
            return (None, None, false);
        }
    };
    let base_self_position = parent.transform.map_point(rel_pos);
    let cached_position = reuse_local_placement
        .then(|| {
            metadata
                .prepared_layout
                .as_ref()
                .map(|previous| previous.local_position)
        })
        .flatten();
    let local_position = if let Some(position) = cached_position {
        if let Some(transforms) = &mut metadata.input_transforms {
            transforms.parent = parent.transform;
        }
        position
    } else if !node.modifier.has_placement_or_pointer() {
        if metadata.has_placement_reads {
            crate::runtime::clear_phase_state_reads(
                node.instance_key,
                crate::runtime::ReadPhase::Transform,
            );
            metadata.has_placement_reads = false;
        }
        if metadata.input_transforms.is_some() {
            metadata.set_input_transforms(parent.transform, Vec::new());
        }
        rel_pos
    } else {
        metadata.has_placement_reads = true;
        let _phase = push_phase(RuntimePhase::Place);
        let _instance = push_current_component_instance_key(node.instance_key);
        crate::runtime::clear_phase_state_reads(
            node.instance_key,
            crate::runtime::ReadPhase::Transform,
        );
        let (position, inputs) = node
            .modifier
            .resolve_placement(rel_pos, node.instance_logic_id);
        metadata.set_input_transforms(parent.transform, inputs);
        position
    };
    let local_to_window = parent.transform.with_local_origin(local_position);
    let self_position = local_to_window.translation();
    let child_scale = node.children_scale;
    let child_local_to_window = if child_scale == 1.0 {
        local_to_window
    } else {
        local_to_window
            .compose(
                crate::LocalToWindow::new(child_scale, PxPosition::ZERO)
                    .expect("Child scale must be finite and positive"),
            )
            .expect("Composed child transform must remain finite and invertible")
    };
    let cumulative_opacity = parent.opacity * metadata.opacity;
    metadata.base_abs_position = Some(base_self_position);
    metadata.abs_position = Some(self_position);
    metadata.set_event_clip_bounds(parent.clip_bounds);

    let size = metadata
        .computed_data
        .map(|d| PxSize {
            width: d.width,
            height: d.height,
        })
        .unwrap_or_default();
    let clips_children = metadata.clips_children;
    let (clip_region, shape_changed) = if clips_children {
        let clip_region = metadata
            .clip_region()
            .map(|&region| map_clip_region(region, local_to_window));
        let previous_shape = metadata
            .prepared_layout
            .as_ref()
            .filter(|layout| layout.clips_children)
            .and(metadata.prepared_clip_region());
        let shape_changed = previous_shape != clip_region.as_ref();
        (clip_region, shape_changed)
    } else {
        let had_shape = metadata
            .prepared_layout
            .as_ref()
            .is_some_and(|layout| layout.clips_children)
            && metadata.prepared_clip_region().is_some();
        (None, had_shape)
    };
    let child_clip_bounds = if clips_children {
        let own_clip_bounds = clip_region
            .map(|region| crate::FloatRect {
                x: region.position.x,
                y: region.position.y,
                width: region.size[0],
                height: region.size[1],
            })
            .unwrap_or_else(|| {
                local_to_window
                    .map_rect(crate::FloatRect::from_position_size(PxPosition::ZERO, size))
            });
        Some(parent.clip_bounds.map_or(own_clip_bounds, |parent| {
            parent
                .intersection(own_clip_bounds)
                .unwrap_or(crate::FloatRect::ZERO)
        }))
    } else {
        parent.clip_bounds
    };
    let prepared = PreparedLayoutMetadata {
        local_position,
        local_to_window,
        child_local_to_window,
        size,
        clips_children,
        cumulative_opacity,
        has_shape_clipping: metadata.has_shape_clipping,
    };
    metadata.prepared_layout = Some(prepared);
    metadata.set_child_clip_bounds(child_clip_bounds);
    metadata.set_prepared_clip_region(clip_region);
    metadata.geometry_initialized = true;
    (Some(prepared), child_clip_bounds, shape_changed)
}

fn popup_position(
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    popup: NodeId,
    window_size: PxSize,
) -> Option<PxPosition> {
    let config = tree.get(popup)?.get().popup()?;
    let anchor = popup_anchor(tree, popup)?;
    let anchor_metadata = metadatas.get(&anchor)?;
    anchor_metadata.abs_position?;
    let prepared = anchor_metadata.prepared_layout?;
    let size = metadatas.get(&popup)?.computed_data?;
    let anchor = crate::LayoutCoordinates {
        local_size: prepared.size,
        local_to_window: prepared.local_to_window,
    };
    let bounds = crate::FloatRect::from_position_size(PxPosition::ZERO, window_size);
    let anchor_bounds = anchor.window_bounds();
    let visible_anchor = anchor_metadata
        .event_clip_bounds()
        .map_or(Some(anchor_bounds), |clip| clip.intersection(anchor_bounds))
        .and_then(|visible| visible.intersection(bounds));
    Some(config.position.position(&crate::popup::PopupPositionInput {
        anchor,
        visible_anchor,
        bounds,
        popup_size: PxSize::new(size.width, size.height),
    }))
}

#[cfg(test)]
fn populate_layout_metadata(
    root_node: indextree::NodeId,
    tree: &ComponentNodeTree,
    metadatas: &mut ComponentNodeMetaDatas,
) -> u64 {
    populate_layers(root_node, &[], PxSize::default(), tree, metadatas)
}

fn populate_layers(
    root_node: indextree::NodeId,
    popups: &[NodeId],
    window_size: PxSize,
    tree: &ComponentNodeTree,
    metadatas: &mut ComponentNodeMetaDatas,
) -> u64 {
    if popups.is_empty()
        && metadatas.placement_order_dirty.is_empty()
        && metadatas.geometry_dirty.is_empty()
        && metadatas
            .get(&root_node)
            .is_some_and(|m| m.geometry_initialized)
    {
        return 0;
    }
    if !metadatas.placement_order_dirty.is_empty() {
        let order_dirty = std::mem::take(&mut metadatas.placement_order_dirty);
        for &id in &order_dirty {
            if let Some(node) = tree.get(id).filter(|node| !node.is_removed()) {
                let id = if node.get().role == NodeRole::Layout || id == root_node {
                    Some(id)
                } else {
                    geometry_parent(tree, id)
                };
                if let Some(id) = id {
                    metadatas.placement_order_dirty.insert(id);
                    metadatas.geometry_dirty.insert(id);
                }
            }
        }
    }
    let had_prior_rigid = !metadatas.pure_rigid_translation_roots.is_empty();
    metadatas.pure_rigid_translation_roots.clear();
    metadatas.pure_rigid_translation_complete = false;
    let mut dirty = std::mem::take(&mut metadatas.geometry_dirty);
    dirty.retain(|&id| {
        tree.get(id)
            .filter(|node| !node.is_removed())
            .is_some_and(|node| node.get().role == NodeRole::Layout || id == root_node)
    });
    let mut dirty_children = std::mem::take(&mut metadatas.geometry_dirty_children);
    if dirty_children.len() <= 64 {
        for children in dirty_children.values_mut() {
            children.clear();
        }
    } else {
        dirty_children.clear();
    }
    if !dirty.is_empty() {
        let mut routed = std::mem::take(&mut metadatas.geometry_routed);
        routed.clear();
        for &seed in &dirty {
            let mut id = seed;
            while let Some(parent) = geometry_parent(tree, id) {
                dirty_children
                    .get_or_insert_with(parent, || metadatas.take_dirty_children_vec())
                    .push(id);
                if dirty.contains(&parent) || !routed.insert(parent) {
                    break;
                }
                id = parent;
            }
        }
        routed.clear();
        metadatas.geometry_routed = routed;
    }
    struct PureTranslationCtx {
        parent_clip: Option<crate::FloatRect>,
        parent_opacity: f32,
        parent_shape_clip: bool,
    }
    struct LayoutVisit<'a> {
        tree: &'a ComponentNodeTree,
        metadatas: &'a mut ComponentNodeMetaDatas,
        dirty: &'a mut node_map::DenseNodeSet,
        dirty_children: &'a node_map::DenseNodeMap<SmallVec<[NodeId; 8]>>,
        root: NodeId,
        updates: u64,
        allow_rigid_translation: bool,
        single_dirty: bool,
        rigid_translation_roots: SmallVec<[(NodeId, PxPosition, usize, usize); 4]>,
        rigid_translation_complete: bool,
    }

    impl LayoutVisit<'_> {
        fn push_direct_layout_children_rev(
            tree: &ComponentNodeTree,
            parent_ref: &indextree::Node<ComponentNode>,
            self_position: PxPosition,
            stack: &mut SmallVec<[(NodeId, PxPosition); 64]>,
        ) {
            let mut cur = parent_ref.last_child();
            while let Some(child_id) = cur {
                let Some(child_ref) = tree.get(child_id) else {
                    break;
                };
                cur = child_ref.previous_sibling();
                let child = child_ref.get();
                if child.has_popup() {
                    continue;
                }
                if child.role == NodeRole::Layout {
                    stack.push((child_id, self_position));
                } else if child_ref.last_child().is_some() {
                    Self::push_direct_layout_children_rev(tree, child_ref, self_position, stack);
                }
            }
        }

        fn visit_pure_translation_subtree(
            &mut self,
            node_id: NodeId,
            parent_tx: PxPosition,
            delta: PxPosition,
            ctx: &PureTranslationCtx,
            visits: &mut u64,
            depth: usize,
        ) -> bool {
            let tree = self.tree;
            let Some(node_ref) = tree.get(node_id) else {
                return true;
            };
            let node = node_ref.get();
            if node.children_scale == 1.0
                && let Some(metadata) = self.metadatas.get_mut(&node_id)
                && metadata.geometry_initialized
                && !metadata.clips_children
                && metadata.opacity == 1.0
                && !metadata.observes_size
                && !metadata.paint_dirty
                && !metadata.has_clip_regions()
                && let Some(rel_pos) = metadata.rel_position
                && let Some(previous) = metadata.prepared_layout.as_mut()
            {
                if let Some(transforms) = &mut metadata.input_transforms {
                    transforms.parent = crate::LocalToWindow::IDENTITY.with_local_origin(parent_tx);
                }
                let local_position = previous.local_position;
                let base_self_position = parent_tx + rel_pos;
                let self_position = parent_tx + local_position;
                let local_to_window =
                    crate::LocalToWindow::IDENTITY.with_local_origin(self_position);
                metadata.base_abs_position = Some(base_self_position);
                metadata.abs_position = Some(self_position);
                previous.local_to_window = local_to_window;
                previous.child_local_to_window = local_to_window;
                debug_assert_eq!(previous.cumulative_opacity, ctx.parent_opacity);
                debug_assert_eq!(previous.has_shape_clipping, ctx.parent_shape_clip);
                debug_assert_eq!(metadata.child_clip_bounds(), ctx.parent_clip);
                let publishes = !metadata.fragment.ops().is_empty()
                    || metadata.observes_geometry
                    || metadata.accessibility_data.is_some();
                *visits += 1;
                if publishes {
                    self.metadatas.geometry_changed.insert(node_id);
                }
                if depth >= 48 {
                    let mut stack = SmallVec::<[(NodeId, PxPosition); 64]>::new();
                    if let Some(children) = node.layout_children.as_ref() {
                        for &child in children.iter().rev() {
                            stack.push((child, self_position));
                        }
                    } else if node_ref.last_child().is_some() {
                        Self::push_direct_layout_children_rev(
                            tree,
                            node_ref,
                            self_position,
                            &mut stack,
                        );
                    }
                    let mut all_rigid = true;
                    if !stack.is_empty() {
                        self.visit_pure_translation_stack(stack, ctx, &mut all_rigid, visits);
                    }
                    return all_rigid;
                }
                if let Some(children) = node.layout_children.as_ref() {
                    return self.visit_pure_translation_children(
                        &children[..],
                        self_position,
                        delta,
                        ctx,
                        visits,
                        depth + 1,
                    );
                }
                if node_ref.last_child().is_some() {
                    let children = direct_layout_children(node_id, tree);
                    return self.visit_pure_translation_children(
                        &children[..],
                        self_position,
                        delta,
                        ctx,
                        visits,
                        depth + 1,
                    );
                }
                return true;
            }
            self.visit(
                node_id,
                InheritedGeometry {
                    transform: crate::LocalToWindow::IDENTITY.with_local_origin(parent_tx),
                    clip_bounds: ctx.parent_clip,
                    opacity: ctx.parent_opacity,
                    has_shape_clipping: ctx.parent_shape_clip,
                },
                false,
                false,
                true,
            );
            false
        }

        fn visit_pure_translation_children(
            &mut self,
            children: &[NodeId],
            parent_tx: PxPosition,
            delta: PxPosition,
            ctx: &PureTranslationCtx,
            visits: &mut u64,
            depth: usize,
        ) -> bool {
            match children {
                [] => true,
                [only] => {
                    self.visit_pure_translation_subtree(*only, parent_tx, delta, ctx, visits, depth)
                }
                _ => {
                    let track_prior = children.len() <= 16;
                    let mut prior = SmallVec::<[(NodeId, usize, usize); 16]>::new();
                    let mut all_rigid = true;
                    for &child in children {
                        let g_start = self.metadatas.geometry_changed.len();
                        let child_rigid = self.visit_pure_translation_subtree(
                            child, parent_tx, delta, ctx, visits, depth,
                        );
                        let g_end = self.metadatas.geometry_changed.len();
                        if child_rigid {
                            if all_rigid {
                                if track_prior {
                                    prior.push((child, g_start, g_end));
                                }
                            } else {
                                self.rigid_translation_roots
                                    .push((child, delta, g_start, g_end));
                            }
                        } else if all_rigid {
                            all_rigid = false;
                            for (cid, s, e) in prior.drain(..) {
                                self.rigid_translation_roots.push((cid, delta, s, e));
                            }
                        }
                    }
                    all_rigid
                }
            }
        }

        fn visit_pure_translation_stack(
            &mut self,
            mut stack: SmallVec<[(NodeId, PxPosition); 64]>,
            ctx: &PureTranslationCtx,
            all_rigid: &mut bool,
            visits: &mut u64,
        ) {
            let tree = self.tree;
            while let Some((node_id, parent_tx)) = stack.pop() {
                let Some(node_ref) = tree.get(node_id) else {
                    continue;
                };
                let node = node_ref.get();
                if node.children_scale == 1.0
                    && let Some(metadata) = self.metadatas.get_mut(&node_id)
                    && metadata.geometry_initialized
                    && !metadata.clips_children
                    && metadata.opacity == 1.0
                    && !metadata.observes_size
                    && !metadata.paint_dirty
                    && !metadata.has_clip_regions()
                    && let Some(rel_pos) = metadata.rel_position
                    && let Some(previous) = metadata.prepared_layout.as_mut()
                {
                    if let Some(transforms) = &mut metadata.input_transforms {
                        transforms.parent =
                            crate::LocalToWindow::IDENTITY.with_local_origin(parent_tx);
                    }
                    let local_position = previous.local_position;
                    let base_self_position = parent_tx + rel_pos;
                    let self_position = parent_tx + local_position;
                    let local_to_window =
                        crate::LocalToWindow::IDENTITY.with_local_origin(self_position);
                    metadata.base_abs_position = Some(base_self_position);
                    metadata.abs_position = Some(self_position);
                    previous.local_to_window = local_to_window;
                    previous.child_local_to_window = local_to_window;
                    debug_assert_eq!(previous.cumulative_opacity, ctx.parent_opacity);
                    debug_assert_eq!(previous.has_shape_clipping, ctx.parent_shape_clip);
                    debug_assert_eq!(metadata.child_clip_bounds(), ctx.parent_clip);
                    let publishes = !metadata.fragment.ops().is_empty()
                        || metadata.observes_geometry
                        || metadata.accessibility_data.is_some();
                    *visits += 1;
                    if publishes {
                        self.metadatas.geometry_changed.insert(node_id);
                    }
                    if let Some(children) = node.layout_children.as_ref() {
                        for &child in children.iter().rev() {
                            stack.push((child, self_position));
                        }
                    } else if node_ref.last_child().is_some() {
                        Self::push_direct_layout_children_rev(
                            tree,
                            node_ref,
                            self_position,
                            &mut stack,
                        );
                    }
                    continue;
                }
                *all_rigid = false;
                self.visit(
                    node_id,
                    InheritedGeometry {
                        transform: crate::LocalToWindow::IDENTITY.with_local_origin(parent_tx),
                        clip_bounds: ctx.parent_clip,
                        opacity: ctx.parent_opacity,
                        has_shape_clipping: ctx.parent_shape_clip,
                    },
                    false,
                    false,
                    true,
                );
            }
        }

        fn visit(
            &mut self,
            node_id: NodeId,
            parent: InheritedGeometry,
            inherited_order_changed: bool,
            inherited_shape_clip_changed: bool,
            inherited_changed: bool,
        ) {
            let tree = self.tree;
            let metadatas = &mut *self.metadatas;
            metadatas.geometry_visits += 1;
            let Some(node) = tree.get(node_id).map(|node| node.get()) else {
                return;
            };
            let self_dirty = !self.dirty.is_empty() && self.dirty.contains(&node_id);
            if !inherited_changed
                && !self_dirty
                && let Some(metadata) = metadatas.get(&node_id)
                && metadata.geometry_initialized
            {
                if let Some(children) = self.dirty_children.get(node_id) {
                    let child_geometry =
                        metadata
                            .prepared_layout
                            .map_or(parent, |prepared| InheritedGeometry {
                                transform: prepared.child_local_to_window,
                                clip_bounds: metadata.child_clip_bounds(),
                                opacity: prepared.cumulative_opacity,
                                has_shape_clipping: prepared.has_shape_clipping,
                            });
                    for &child in children {
                        self.visit(child, child_geometry, false, false, false);
                    }
                }
                return;
            }
            let (
                previous,
                previous_child_clip_bounds,
                was_hidden,
                initialized,
                paint_dirty,
                prepared,
                child_clip_bounds,
                publishes_geometry,
                size_changed,
                own_shape_changed,
            ) = if let Some(metadata) = metadatas.get_mut(&node_id) {
                let initialized = metadata.geometry_initialized;
                if initialized && !inherited_changed && !self_dirty {
                    return;
                }
                let previous = metadata.prepared_layout;
                let previous_child_clip_bounds = metadata.child_clip_bounds();
                let was_placed = metadata.abs_position.is_some();
                let was_hidden = metadata.prepared_layout.is_none();
                let paint_dirty = metadata.paint_dirty;
                let (prepared, child_clip_bounds, own_shape_changed) =
                    prepare_layout_metadata_for_node(
                        node,
                        metadata,
                        parent,
                        node_id == self.root,
                        initialized && !self_dirty,
                    );
                let publishes_geometry = metadata.observes_geometry
                    || metadata.accessibility().is_some()
                    || metadata.clips_children
                    || !metadata.fragment.ops().is_empty()
                    || was_hidden != prepared.is_none();
                let size_changed = metadata.observes_size
                    && (was_placed != prepared.is_some()
                        || previous.map(|layout| layout.size)
                            != prepared.map(|layout| layout.size));
                (
                    previous,
                    previous_child_clip_bounds,
                    was_hidden,
                    initialized,
                    paint_dirty,
                    prepared,
                    child_clip_bounds,
                    publishes_geometry,
                    size_changed,
                    own_shape_changed,
                )
            } else {
                (
                    None, None, true, false, false, None, None, false, false, false,
                )
            };
            self.updates += 1;
            if size_changed {
                metadatas.size_changed.insert(node_id);
            }
            if initialized && was_hidden && prepared.is_none() && !self_dirty {
                return;
            }
            let order_changed = !metadatas.placement_order_dirty.is_empty()
                && metadatas.placement_order_dirty.remove(&node_id);
            let order_changed = order_changed || inherited_order_changed;
            if order_changed {
                metadatas.placement_order_changed.insert(node_id);
            }
            let changed = inherited_changed
                || !initialized
                || prepared != previous
                || child_clip_bounds != previous_child_clip_bounds
                || order_changed
                || own_shape_changed;
            if changed && publishes_geometry {
                metadatas.geometry_changed.insert(node_id);
            }
            if prepared.is_some() {
                if !metadatas.unplaced_layout_roots.is_empty() {
                    metadatas.unplaced_layout_roots.remove(&node_id);
                }
                if paint_dirty {
                    metadatas.paint_dirty_nodes.insert(node_id);
                }
            }
            if prepared.is_none() && node.role == NodeRole::Layout {
                metadatas.unplaced_layout_roots.insert(node_id);
                for descendant in node_id.descendants(tree) {
                    let size_hidden = if let Some(metadata) = metadatas.get_mut(&descendant) {
                        let size_hidden = metadata.observes_size && metadata.abs_position.is_some();
                        metadata.base_abs_position = None;
                        metadata.abs_position = None;
                        metadata.set_event_clip_bounds(None);
                        size_hidden
                    } else {
                        false
                    };
                    if size_hidden {
                        metadatas.size_changed.insert(descendant);
                    }
                    metadatas.geometry_changed.insert(descendant);
                }
                return;
            }
            let child_geometry = prepared.map_or(parent, |prepared| InheritedGeometry {
                transform: prepared.child_local_to_window,
                clip_bounds: child_clip_bounds,
                opacity: prepared.cumulative_opacity,
                has_shape_clipping: prepared.has_shape_clipping,
            });
            // Shape changes can invalidate descendant hit tests without changing
            // their rectangular clip bounds or coordinate transforms.
            let shape_clip_changed = inherited_shape_clip_changed || own_shape_changed;
            let children_changed = !initialized
                || order_changed
                || shape_clip_changed
                || child_clip_bounds != previous_child_clip_bounds
                || match (previous, prepared) {
                    (Some(previous), Some(prepared)) => !previous.child_geometry_eq(&prepared),
                    (None, None) => false,
                    _ => true,
                };
            let dirty_children = self.dirty_children;
            if children_changed {
                if self.allow_rigid_translation
                    && self_dirty
                    && initialized
                    && !order_changed
                    && !shape_clip_changed
                    && !size_changed
                    && let (Some(prev), Some(curr)) = (previous, prepared)
                    && prev.size == curr.size
                    && prev.clips_children == curr.clips_children
                    && (!curr.clips_children || prev.local_to_window == curr.local_to_window)
                    && prev.cumulative_opacity == curr.cumulative_opacity
                    && prev.has_shape_clipping == curr.has_shape_clipping
                    && previous_child_clip_bounds == child_clip_bounds
                    && prev.local_to_window.scale() == 1.0
                    && curr.local_to_window.scale() == 1.0
                    && prev.child_local_to_window.scale() == 1.0
                    && curr.child_local_to_window.scale() == 1.0
                {
                    let delta = curr.child_local_to_window.translation()
                        - prev.child_local_to_window.translation();
                    if delta != PxPosition::ZERO {
                        let parent_tx = curr.child_local_to_window.translation();
                        let ctx = PureTranslationCtx {
                            parent_clip: child_clip_bounds,
                            parent_opacity: curr.cumulative_opacity,
                            parent_shape_clip: curr.has_shape_clipping,
                        };
                        let mut visits = 0u64;
                        let g_before = self.metadatas.geometry_changed.len();
                        let children_owned;
                        let children_slice: &[NodeId] =
                            if let Some(children) = node.layout_children.as_ref() {
                                &children[..]
                            } else {
                                children_owned = direct_layout_children(node_id, tree);
                                &children_owned[..]
                            };
                        let all_rigid = if curr.clips_children {
                            let mut all = true;
                            for &child in children_slice {
                                let g_start = self.metadatas.geometry_changed.len();
                                let child_rigid = self.visit_pure_translation_subtree(
                                    child,
                                    parent_tx,
                                    delta,
                                    &ctx,
                                    &mut visits,
                                    0,
                                );
                                let g_end = self.metadatas.geometry_changed.len();
                                if child_rigid {
                                    self.rigid_translation_roots
                                        .push((child, delta, g_start, g_end));
                                } else {
                                    all = false;
                                }
                            }
                            all
                        } else {
                            let all = self.visit_pure_translation_children(
                                children_slice,
                                parent_tx,
                                delta,
                                &ctx,
                                &mut visits,
                                0,
                            );
                            if all {
                                let g_start = g_before.saturating_sub(1);
                                let g_end = self.metadatas.geometry_changed.len();
                                self.rigid_translation_roots
                                    .push((node_id, delta, g_start, g_end));
                            }
                            all
                        };
                        self.metadatas.geometry_visits += visits;
                        self.updates += visits;
                        self.rigid_translation_complete = self.single_dirty && all_rigid;
                        return;
                    }
                }
                if let Some(children) = node.layout_children.as_ref() {
                    for &child in children.iter() {
                        self.visit(
                            child,
                            child_geometry,
                            order_changed,
                            shape_clip_changed,
                            children_changed,
                        );
                    }
                } else {
                    for &child in direct_layout_children(node_id, tree).iter() {
                        self.visit(
                            child,
                            child_geometry,
                            order_changed,
                            shape_clip_changed,
                            children_changed,
                        );
                    }
                }
            } else if let Some(children) = dirty_children.get(node_id) {
                for &child in children {
                    self.visit(
                        child,
                        child_geometry,
                        order_changed,
                        shape_clip_changed,
                        children_changed,
                    );
                }
            }
        }
    }
    let single_dirty = dirty.len() == 1;
    let allow_rigid_translation = !had_prior_rigid
        && popups.is_empty()
        && !dirty.is_empty()
        && dirty.len() <= 16
        && metadatas.placement_order_dirty.is_empty()
        && metadatas.placement_order_changed.is_empty()
        && metadatas.size_changed.is_empty();
    let mut visit = LayoutVisit {
        tree,
        metadatas,
        dirty: &mut dirty,
        dirty_children: &dirty_children,
        root: root_node,
        updates: 0,
        allow_rigid_translation,
        single_dirty,
        rigid_translation_roots: SmallVec::new(),
        rigid_translation_complete: false,
    };
    visit.visit(
        root_node,
        InheritedGeometry {
            transform: crate::LocalToWindow::IDENTITY,
            clip_bounds: None,
            opacity: 1.0,
            has_shape_clipping: false,
        },
        false,
        false,
        false,
    );
    // Anchors precede the popups they position, either in the main tree or
    // in an earlier popup.
    for &popup in popups {
        let position = popup_position(tree, visit.metadatas, popup, window_size);
        if let Some(metadata) = visit.metadatas.get_mut(&popup)
            && metadata.rel_position != position
        {
            metadata.rel_position = position;
            visit.dirty.insert(popup);
        }
        visit.visit(
            popup,
            InheritedGeometry {
                transform: crate::LocalToWindow::IDENTITY,
                clip_bounds: None,
                opacity: 1.0,
                has_shape_clipping: false,
            },
            false,
            false,
            false,
        );
    }
    let updates = visit.updates;
    let rigid_translation_roots = visit.rigid_translation_roots;
    let rigid_translation_complete = visit.rigid_translation_complete;
    metadatas.pure_rigid_translation_roots = rigid_translation_roots;
    metadatas.pure_rigid_translation_complete = rigid_translation_complete;
    if metadatas.geometry_dirty.is_empty() && dirty.capacity() <= 16_384 {
        dirty.clear();
        metadatas.geometry_dirty = dirty;
    }
    if dirty_children.capacity() <= 16_384 {
        for (_, mut list) in dirty_children.drain() {
            if list.spilled() && list.capacity() <= 512 {
                list.clear();
                metadatas.recycle_dirty_children_vec(list);
            }
        }
        metadatas.geometry_dirty_children = dirty_children;
    }
    updates
}

#[cfg(test)]
fn build_render_graph(
    root: NodeId,
    tree: &ComponentNodeTree,
    metadata: &mut ComponentNodeMetaDatas,
    viewport: PxSize,
) -> RenderGraph {
    let changed = root.descendants(tree).collect();
    scene::FrameScene::default()
        .update(
            root,
            tree,
            metadata,
            &changed,
            &node_map::DenseNodeSet::default(),
            viewport,
        )
        .0
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::{
        Px,
        component_tree::{ComponentNode, NodeRole},
    };

    fn node_with_role(
        name: &'static str,
        role: NodeRole,
        instance_logic_id: u64,
        instance_key: u64,
    ) -> ComponentNode {
        ComponentNode {
            instance_logic_id,
            instance_key,
            ..ComponentNode::new(name, role)
        }
    }

    fn node(name: &'static str, instance_logic_id: u64, instance_key: u64) -> ComponentNode {
        node_with_role(name, NodeRole::Layout, instance_logic_id, instance_key)
    }

    #[test]
    fn unchanged_child_coordinates_stop_geometry_propagation_but_shape_changes_reach_inputs() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let moving = tree.add_node(node("moving", 2, 2));
        let pinned = tree.add_node(node("pinned", 3, 3));
        let inner = tree.add_node(node("inner", 4, 4));
        let mut control = node("control", 5, 5);
        control
            .interaction_mut()
            .pointer_handlers
            .push(Box::new(|_| {}));
        let leaf = tree.add_node(control);
        for _ in 0..5 {
            tree.pop_node();
        }
        for id in [root, moving, pinned, inner, leaf] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: Px(100),
                height: Px(100),
            });
            metadata.rel_position = Some(PxPosition::ZERO);
            metadata.placement_order = Some(0);
        }
        node::place_node(leaf, PxPosition::new(Px(2), Px(2)), 0, &mut tree.metadatas);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        tree.metadatas.geometry_changed.clear();
        tree.metadatas.geometry_visits = 0;

        node::place_node(
            moving,
            PxPosition::new(Px(35), Px(0)),
            0,
            &mut tree.metadatas,
        );
        node::place_node(
            pinned,
            PxPosition::new(Px(-35), Px(0)),
            0,
            &mut tree.metadatas,
        );
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        assert_eq!(
            tree.metadatas
                .get(&leaf)
                .expect("test fixture entry exists")
                .abs_position,
            Some(PxPosition::new(Px(2), Px(2)))
        );
        assert!(
            !tree.metadatas.geometry_changed.contains(&leaf),
            "a counter-translated branch must not invalidate unchanged descendant input geometry"
        );
        assert_eq!(tree.metadatas.geometry_visits, 3);

        tree.metadatas.geometry_changed.clear();
        tree.metadatas.entry_or_default(pinned).computed_data = Some(ComputedData {
            width: Px(120),
            height: Px(100),
        });
        tree.metadatas.mark_geometry_dirty(pinned);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        assert!(
            !tree.metadatas.geometry_changed.contains(&leaf),
            "an unclipped parent's size must not invalidate unchanged child coordinates"
        );

        node::place_node(leaf, PxPosition::new(Px(3), Px(3)), 0, &mut tree.metadatas);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        assert_eq!(
            tree.metadatas
                .get(&leaf)
                .expect("test fixture entry exists")
                .abs_position,
            Some(PxPosition::new(Px(3), Px(3)))
        );
        assert!(tree.metadatas.geometry_changed.contains(&leaf));

        let clip = crate::render::ClipRegion {
            position: PxPosition::ZERO,
            size: [100.0, 100.0],
            shape: crate::render::ClipShape::RoundedRectangle {
                radii: [0.0; 4],
                exponents: [2.0; 4],
            },
        };
        let metadata = tree.metadatas.entry_or_default(root);
        metadata.clips_children = true;
        metadata.set_clip_region(Some(clip));
        tree.metadatas.mark_geometry_dirty(root);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        assert!(inside_shape_clips(
            &tree.tree,
            &tree.metadatas,
            leaf,
            PxPosition::new(Px(4), Px(4))
        ));
        tree.metadatas.geometry_changed.clear();

        tree.metadatas
            .entry_or_default(root)
            .set_clip_region(Some(crate::render::ClipRegion {
                shape: crate::render::ClipShape::RoundedRectangle {
                    radii: [40.0; 4],
                    exponents: [2.0; 4],
                },
                ..clip
            }));
        tree.metadatas.mark_geometry_dirty(root);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        assert!(tree.metadatas.geometry_changed.contains(&leaf));
        assert!(!inside_shape_clips(
            &tree.tree,
            &tree.metadatas,
            leaf,
            PxPosition::new(Px(4), Px(4))
        ));

        tree.metadatas.geometry_changed.clear();
        tree.metadatas.entry_or_default(root).set_clip_region(None);
        tree.metadatas.mark_geometry_dirty(root);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        assert!(tree.metadatas.geometry_changed.contains(&leaf));
        assert!(inside_shape_clips(
            &tree.tree,
            &tree.metadatas,
            leaf,
            PxPosition::new(Px(4), Px(4))
        ));

        tree.metadatas.entry_or_default(pinned).rel_position = None;
        tree.metadatas.mark_geometry_dirty(pinned);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        assert!(
            tree.metadatas
                .get(&leaf)
                .expect("test fixture entry exists")
                .abs_position
                .is_none()
        );
        tree.metadatas.entry_or_default(inner).geometry_initialized = false;
        node::place_node(
            pinned,
            PxPosition::new(Px(-35), Px(0)),
            0,
            &mut tree.metadatas,
        );
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        assert_eq!(
            tree.metadatas
                .get(&leaf)
                .expect("test fixture entry exists")
                .abs_position,
            Some(PxPosition::new(Px(3), Px(3)))
        );
    }

    #[derive(Clone, Default, PartialEq)]
    struct RevealProbe {
        handler: crate::testing::TestProbe<
            Option<crate::CallbackWith<crate::focus::FocusRevealRequest, bool>>,
        >,
        scroll: crate::testing::TestProbe<i32>,
        rects: crate::testing::TestProbe<Vec<crate::PxRect>>,
    }

    #[crate::tessera]
    fn retry_reveal_callback_fixture(probe: RevealProbe) {
        let handler = crate::CallbackWith::new({
            let probe = probe.clone();
            move |request: crate::focus::FocusRevealRequest| {
                probe
                    .rects
                    .with_mut(|rects| rects.push(request.target_rect));
                probe.scroll.set(-request.target_rect.y.0);
                true
            }
        });
        probe.handler.set(Some(handler));
        crate::layout::layout(crate::layout::Stack);
    }

    fn reveal_viewport_tree(
        probe: RevealProbe,
    ) -> (
        ComponentTree,
        NodeId,
        crate::focus::FocusRegistration,
        crate::testing::UiTest<'static>,
    ) {
        use crate::focus::{FocusNode, FocusRegistration};

        let mut session = crate::testing::UiTest::new().content({
            let probe = probe.clone();
            move || retry_reveal_callback_fixture(probe.clone())
        });
        session.frame();
        probe.rects.with_mut(Vec::clear);
        probe.scroll.set(0);
        let mut tree = ComponentTree::new();
        let mut viewport = node("viewport", 1, 1);
        viewport.interaction_mut().focus_reveal_handler = probe.handler.get();
        let root = tree.add_node(viewport);
        let focus = FocusRegistration::target(FocusNode::new());
        let mut target = node("focused control", 2, 2);
        target.interaction_mut().focus_registration = Some(focus);
        let target = tree.add_node(target);
        tree.pop_node();
        tree.pop_node();
        for (id, y, width, height) in [(root, 0, 200, 100), (target, 300, 80, 24)] {
            let metadata = tree
                .metadatas
                .get_mut(&id)
                .expect("test fixture entry exists");
            metadata.abs_position = Some(PxPosition::new(Px::ZERO, Px(y)));
            metadata.base_abs_position = metadata.abs_position;
            metadata.computed_data = Some(ComputedData {
                width: Px(width),
                height: Px(height),
            });
        }
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        (tree, root, focus, session)
    }

    #[test]
    fn pending_focus_reveal_retries_a_keyboard_barrier_without_queued_input() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let probe = RevealProbe::default();
        use crate::focus::{self, bind_focus_owner};

        let (mut tree, _, focus, _session) = reveal_viewport_tree(probe.clone());
        {
            let _binding = bind_focus_owner(&mut tree.focus_owner);
            focus::defer_keyboard_until_layout();
        }
        assert!(
            !needs_deferred_focus_retry(&tree.focus_owner, false),
            "a barrier without pending work must not schedule an idle retry"
        );
        tree.focus_owner.request_focus(focus.id);
        assert!(
            needs_deferred_focus_retry(&tree.focus_owner, false),
            "a pending reveal must schedule another pass even without keyboard or IME events"
        );
        tree.focus_owner.begin_layout();
        assert!(needs_deferred_focus_retry(&tree.focus_owner, false));
        tree.focus_owner.finish_layout();
        assert!(
            tree.has_pending_focus_reveal(),
            "post-layout scheduling must still retry an unconsumed reveal even after the barrier clears"
        );
        assert!(tree.pending_focused_input.is_empty());
        assert!(dispatch_pending_focus_reveal_request(
            &tree.tree,
            &tree.metadatas,
            &mut tree.focus_owner,
            false
        ));
        assert_eq!(
            probe.scroll.get(),
            -300,
            "the settled barrier must allow the real viewport handler to reveal the pending target"
        );
        assert_eq!(
            probe.rects.with(|rects| rects.clone()),
            [crate::PxRect::new(Px::ZERO, Px(300), Px(80), Px(24))]
        );
        assert!(!needs_deferred_focus_retry(&tree.focus_owner, false));
        assert!(
            !tree.has_pending_focus_reveal(),
            "the post-flush scheduler must stop retrying once the viewport has handled the request"
        );
    }

    #[test]
    fn reveal_retry_consumes_the_request_before_a_later_pointer_frame() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let probe = RevealProbe::default();
        let (mut tree, root, focus, _session) = reveal_viewport_tree(probe.clone());
        tree.focus_owner.request_focus(focus.id);
        assert!(dispatch_pending_focus_reveal_request(
            &tree.tree,
            &tree.metadatas,
            &mut tree.focus_owner,
            true
        ));
        assert_eq!(
            probe.scroll.get(),
            -300,
            "the retry must deliver the actual pending reveal to the viewport handler"
        );
        assert_eq!(
            probe.rects.with(|rects| rects.clone()),
            [crate::PxRect::new(Px::ZERO, Px(300), Px(80), Px(24))]
        );
        probe.scroll.set(-600);
        let mut pointer = Some(PxPosition::new(Px(180), Px(50)));
        let mut changes = [crate::PointerChange {
            timestamp: crate::time::Instant::now(),
            pointer_id: crate::MOUSE_POINTER_ID,
            content: crate::CursorEventContent::Moved(
                pointer.expect("test fixture provides pointer"),
            ),
            gesture_state: crate::GestureState::TapCandidate,
            sampled_position: Default::default(),
            consumed: false,
            tap_claimed: false,
            scroll_discrete: None,
            live_consumption: None,
        }];
        tree.dispatch_pointer_input(
            root,
            &mut changes,
            &mut pointer,
            winit::keyboard::ModifiersState::empty(),
        );
        assert!(
            !dispatch_pending_focus_reveal_request(
                &tree.tree,
                &tree.metadatas,
                &mut tree.focus_owner,
                false
            ),
            "an ordinary pointer frame must not repeat a reveal already handled by the retry"
        );
        assert_eq!(
            probe.scroll.get(),
            -600,
            "the later pointer frame preserves the user's new scroll position"
        );
        assert_eq!(probe.rects.with(Vec::len), 1);
        assert!(
            dispatch_pending_focus_reveal_request(
                &tree.tree,
                &tree.metadatas,
                &mut tree.focus_owner,
                true
            ),
            "an explicit retry without a new request still visits the active target"
        );
        assert_eq!(probe.rects.with(Vec::len), 2);
    }

    #[test]
    fn newer_nonzero_scroll_suppresses_only_the_reveal_of_an_older_deferred_focus_command() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let probe = RevealProbe::default();
        use crate::focus::{FocusNode, FocusRegistration};

        for delta_y in [0.0, -24.0] {
            for newer_request_before_attach in [false, true] {
                let (mut tree, root, original, _session) = reveal_viewport_tree(probe.clone());
                let original_node = tree
                    .focus_owner
                    .component_node_id_of(original.id)
                    .expect("test fixture provides component_node_id_of");
                let delayed = FocusRegistration::target(FocusNode::new());
                tree.focus_owner.request_focus(delayed.id);
                let mut pointer = Some(PxPosition::new(Px(180), Px(50)));
                let mut changes = [crate::PointerChange {
                    timestamp: crate::time::Instant::now(),
                    pointer_id: crate::MOUSE_POINTER_ID,
                    content: crate::CursorEventContent::Scroll(crate::cursor::ScrollEventContent {
                        delta_x: 0.0,
                        delta_y,
                        unit: crate::cursor::ScrollDeltaUnit::Pixel,
                        source: crate::cursor::ScrollEventSource::Wheel,
                    }),
                    gesture_state: crate::GestureState::TapCandidate,
                    sampled_position: Default::default(),
                    consumed: false,
                    tap_claimed: false,
                    scroll_discrete: None,
                    live_consumption: None,
                }];
                tree.dispatch_pointer_input(
                    root,
                    &mut changes,
                    &mut pointer,
                    winit::keyboard::ModifiersState::empty(),
                );
                if newer_request_before_attach {
                    tree.focus_owner.request_focus(original.id);
                }

                let mut target = node("delayed focus target", 3, 3);
                target.interaction_mut().focus_registration = Some(delayed);
                let target = tree.add_node(target);
                tree.pop_node();
                root.append(target, &mut tree.tree);
                let metadata = tree
                    .metadatas
                    .get_mut(&target)
                    .expect("test fixture entry exists");
                metadata.abs_position = Some(PxPosition::new(Px(0), Px(500)));
                metadata.base_abs_position = metadata.abs_position;
                metadata.computed_data = Some(ComputedData {
                    width: Px(80),
                    height: Px(24),
                });
                tree.focus_owner.sync_from_component_tree(root, &tree.tree);
                tree.focus_owner.commit_pending();
                assert_eq!(
                    tree.focus_owner.active_component_node_id(),
                    Some(if newer_request_before_attach {
                        original_node
                    } else {
                        target
                    })
                );
                assert_eq!(
                    dispatch_pending_focus_reveal_request(
                        &tree.tree,
                        &tree.metadatas,
                        &mut tree.focus_owner,
                        false,
                    ),
                    newer_request_before_attach || delta_y == 0.0,
                    "a zero scroll must preserve the deferred reveal; a newer nonzero scroll must suppress it"
                );
                assert_eq!(
                    probe.rects.with(Vec::len),
                    usize::from(newer_request_before_attach || delta_y == 0.0)
                );

                tree.focus_owner
                    .request_focus(if newer_request_before_attach {
                        delayed.id
                    } else {
                        original.id
                    });
                assert!(dispatch_pending_focus_reveal_request(
                    &tree.tree,
                    &tree.metadatas,
                    &mut tree.focus_owner,
                    false,
                ));
                let revealed_y = if newer_request_before_attach {
                    500
                } else {
                    300
                };
                assert_eq!(probe.scroll.get(), -revealed_y);
                assert_eq!(
                    probe.rects.with(|rects| rects.last().copied()),
                    Some(crate::PxRect::new(Px(0), Px(revealed_y), Px(80), Px(24)))
                );
            }
        }
    }

    #[test]
    fn retained_scene_keeps_child_drawing_when_parent_paint_appears_and_disappears() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        #[derive(Clone)]
        struct Marker(u32);
        impl crate::render::DrawCommand for Marker {
            fn apply_opacity(&mut self, _: f32) {}
        }
        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let wrapper = tree.add_node(node("wrapper", 2, 2));
        let visual = tree.add_node(node("visual", 3, 3));
        let label = tree.add_node(node("label", 4, 4));
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();
        let sibling = tree.add_node(node("sibling", 5, 5));
        tree.pop_node();
        tree.pop_node();
        for id in [root, wrapper, visual, label, sibling] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: Px(32),
                height: Px(32),
            });
            metadata.rel_position = Some(PxPosition::ZERO);
        }
        tree.metadatas
            .entry_or_default(label)
            .fragment
            .push_draw_command(Marker(1));
        tree.metadatas
            .entry_or_default(sibling)
            .fragment
            .push_draw_command(Marker(2));
        tree.metadatas.entry_or_default(label).rel_position = None;
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let mut scene = scene::FrameScene::default();
        let viewport = PxSize::new(Px(100), Px(100));
        scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &root.descendants(&tree.tree).collect(),
            &node_map::DenseNodeSet::default(),
            viewport,
        );
        tree.metadatas.geometry_changed.clear();
        node::place_node(label, PxPosition::ZERO, 0, &mut tree.metadatas);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let (revealed, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &node_map::DenseNodeSet::default(),
            &node_map::DenseNodeSet::default(),
            viewport,
        );
        assert_eq!(revealed.ops().len(), 2);
        tree.metadatas.geometry_changed.clear();
        for painted in [true, false, true, false] {
            let metadata = tree.metadatas.entry_or_default(visual);
            metadata.fragment = Default::default();
            if painted {
                metadata.fragment.push_draw_command(Marker(3));
            }
            tree.metadatas.paint_changed.insert(visual);
            let (graph, _) = scene.update(
                root,
                &tree.tree,
                &tree.metadatas,
                &node_map::DenseNodeSet::default(),
                &node_map::DenseNodeSet::default(),
                viewport,
            );
            let values = graph
                .ops()
                .iter()
                .filter_map(|op| op.command.downcast_draw_ref::<Marker>())
                .map(|marker| marker.0)
                .collect::<Vec<_>>();
            assert_eq!(values, if painted { vec![3, 1, 2] } else { vec![1, 2] });
            tree.metadatas.paint_changed.clear();
        }
    }

    #[test]
    fn retained_scene_reuses_fragment_commands_on_translation_and_refreshes_paint() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::testing::TestProbe;

        struct Marker {
            clones: TestProbe<usize>,
            value: u32,
            opacity: f32,
        }

        impl Clone for Marker {
            fn clone(&self) -> Self {
                self.clones.with_mut(|clones| *clones += 1);
                Self {
                    clones: self.clones.clone(),
                    value: self.value,
                    opacity: self.opacity,
                }
            }
        }

        impl crate::render::DrawCommand for Marker {
            fn apply_opacity(&mut self, opacity: f32) {
                self.opacity *= opacity;
            }
        }

        let clones = TestProbe::new(0usize);
        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let leaf = tree.add_node(node("leaf", 2, 2));
        tree.pop_node();
        let outside = tree.add_node(node("outside", 3, 3));
        tree.pop_node();
        let sibling = tree.add_node(node("sibling", 4, 4));
        tree.pop_node();
        tree.pop_node();
        for id in [root, leaf, outside, sibling] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: Px(32),
                height: Px(32),
            });
            metadata.rel_position = Some(PxPosition::ZERO);
        }
        let outside_clones = TestProbe::new(0usize);
        let metadata = tree.metadatas.entry_or_default(outside);
        metadata.rel_position = Some(PxPosition::from_f32_xy(150.0, 0.0));
        metadata.fragment.push_draw_command(Marker {
            clones: outside_clones.clone(),
            value: 3,
            opacity: 1.0,
        });
        tree.metadatas
            .entry_or_default(sibling)
            .fragment
            .push_draw_command(Marker {
                clones: TestProbe::new(0usize),
                value: 5,
                opacity: 1.0,
            });
        tree.metadatas
            .entry_or_default(leaf)
            .fragment
            .push_draw_command(Marker {
                clones: clones.clone(),
                value: 1,
                opacity: 1.0,
            });
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let viewport = PxSize::new(Px(100), Px(100));
        let mut scene = scene::FrameScene::default();
        scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &root.descendants(&tree.tree).collect(),
            &node_map::DenseNodeSet::default(),
            viewport,
        );
        clones.set(0);
        tree.metadatas.geometry_changed.clear();
        let metadata = tree.metadatas.entry_or_default(outside);
        metadata.fragment = Default::default();
        metadata.fragment.push_draw_command(Marker {
            clones: outside_clones,
            value: 4,
            opacity: 1.0,
        });
        tree.metadatas.paint_changed.insert(outside);
        let (graph, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &node_map::DenseNodeSet::default(),
            &node_map::DenseNodeSet::default(),
            viewport,
        );
        assert_eq!(
            clones.get(),
            0,
            "offscreen paint must not reassemble unchanged visible commands"
        );
        assert_eq!(
            graph
                .ops()
                .iter()
                .filter_map(|op| op.command.downcast_draw_ref::<Marker>())
                .map(|marker| marker.value)
                .collect::<Vec<_>>(),
            vec![1, 5]
        );
        tree.metadatas.paint_changed.clear();
        tree.metadatas.geometry_changed.insert(leaf);
        scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &node_map::DenseNodeSet::default(),
            &node_map::DenseNodeSet::default(),
            viewport,
        );
        assert_eq!(
            clones.get(),
            0,
            "an unchanged draw in the geometry journal must retain its visible output"
        );
        for (offset, opacity) in [(1.25, 1.0), (2.5, 0.5), (3.75, 0.5)] {
            clones.set(0);
            tree.metadatas.geometry_changed.clear();
            tree.metadatas.mark_geometry_dirty(root);
            let metadata = tree.metadatas.entry_or_default(root);
            metadata.rel_position = Some(PxPosition::from_f32_xy(offset, 0.0));
            metadata.opacity = opacity;
            populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
            assert!(
                !tree.metadatas.geometry_changed.contains(&root),
                "a passive layout must not publish geometry notifications for its own translation"
            );
            assert_eq!(
                tree.metadatas
                    .get(&root)
                    .expect("test fixture entry exists")
                    .abs_position,
                Some(PxPosition::from_f32_xy(offset, 0.0)),
                "passive layout coordinates must remain available for inspection"
            );
            assert!(tree.metadatas.geometry_changed.contains(&leaf));
            let (graph, _) = scene.update(
                root,
                &tree.tree,
                &tree.metadatas,
                &node_map::DenseNodeSet::default(),
                &node_map::DenseNodeSet::default(),
                viewport,
            );
            let expected_clones = if opacity == 1.0 { 0 } else { 1 };
            assert_eq!(
                clones.get(),
                expected_clones,
                "translation must share unchanged commands and only copy when applying opacity"
            );
            let op = graph
                .ops()
                .iter()
                .find(|op| op.command.downcast_draw_ref::<Marker>().is_some())
                .expect("test fixture value is present");
            let marker = op
                .command
                .downcast_draw_ref::<Marker>()
                .expect("test fixture provides downcast_draw_ref");
            assert_eq!(marker.value, 1);
            assert_eq!(marker.opacity, opacity);
            assert_eq!(
                op.geometry.window_origin(),
                PxPosition::from_f32_xy(offset, 0.0)
            );
        }
        let metadata = tree.metadatas.entry_or_default(leaf);
        metadata.fragment = Default::default();
        metadata.fragment.push_draw_command(Marker {
            clones,
            value: 2,
            opacity: 1.0,
        });
        tree.metadatas.paint_changed.insert(leaf);
        let (graph, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &node_map::DenseNodeSet::default(),
            &node_map::DenseNodeSet::default(),
            viewport,
        );
        let marker = graph
            .ops()
            .iter()
            .find_map(|op| op.command.downcast_draw_ref::<Marker>())
            .expect("test fixture provides downcast_draw_ref");
        assert_eq!(marker.value, 2);
        assert_eq!(marker.opacity, 0.5);
        tree.metadatas.paint_changed.clear();
        for (offset, width, visible) in [
            (150.0, 100, false),
            (160.0, 100, false),
            (160.0, 200, true),
            (160.0, 100, false),
            (0.25, 100, true),
        ] {
            tree.metadatas.geometry_changed.clear();
            tree.metadatas.mark_geometry_dirty(root);
            tree.metadatas.entry_or_default(root).rel_position =
                Some(PxPosition::from_f32_xy(offset, 0.0));
            populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
            let (graph, _) = scene.update(
                root,
                &tree.tree,
                &tree.metadatas,
                &node_map::DenseNodeSet::default(),
                &node_map::DenseNodeSet::default(),
                PxSize::new(Px(width), Px(100)),
            );
            assert_eq!(
                graph
                    .ops()
                    .iter()
                    .any(|op| op.command.downcast_draw_ref::<Marker>().is_some()),
                visible,
                "retained visibility must follow translation and viewport resizing"
            );
        }
        tree.metadatas.geometry_changed.clear();
        tree.metadatas.mark_geometry_dirty(outside);
        tree.metadatas.entry_or_default(outside).rel_position =
            Some(PxPosition::from_f32_xy(40.0, 0.0));
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let (graph, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &node_map::DenseNodeSet::default(),
            &node_map::DenseNodeSet::default(),
            viewport,
        );
        assert_eq!(
            graph
                .ops()
                .iter()
                .filter_map(|op| op.command.downcast_draw_ref::<Marker>())
                .map(|marker| marker.value)
                .collect::<Vec<_>>(),
            vec![2, 4, 5],
            "revealing an omitted branch must publish its latest paint in sibling order"
        );
    }

    #[test]
    fn unplaced_layout_subtrees_hide_geometry_input_drawing_semantics_and_focus() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::focus::{FocusNode, FocusRegistration};

        #[derive(Clone)]
        struct Marker;

        impl crate::render::DrawCommand for Marker {
            fn apply_opacity(&mut self, _opacity: f32) {}
        }

        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        tree.add_node(node_with_role("transparent", NodeRole::Group, 2, 2));
        let panel = tree.add_node(node("panel", 3, 3));
        tree.add_node(node_with_role("content", NodeRole::Group, 4, 4));
        let leaf_focus = FocusRegistration::target(FocusNode::new());
        let mut leaf_node = node("leaf", 5, 5);
        leaf_node.interaction_mut().focus_registration = Some(leaf_focus);
        let leaf = tree.add_node(leaf_node);
        for _ in 0..4 {
            tree.pop_node();
        }
        let outside_focus = FocusRegistration::target(FocusNode::new());
        let mut outside_node = node("outside", 6, 6);
        outside_node.interaction_mut().focus_registration = Some(outside_focus);
        let outside = tree.add_node(outside_node);
        tree.pop_node();
        tree.pop_node();
        for (id, length) in [(root, 200), (panel, 30), (leaf, 6), (outside, 6)] {
            tree.metadatas.entry_or_default(id).computed_data = Some(ComputedData {
                width: Px(length),
                height: Px(length),
            });
        }
        tree.metadatas.entry_or_default(leaf).rel_position = Some(PxPosition::new(Px(4), Px(5)));
        tree.metadatas.entry_or_default(outside).rel_position =
            Some(PxPosition::new(Px(240), Px(240)));
        tree.metadatas.entry_or_default(root).clips_children = true;
        tree.metadatas.entry_or_default(leaf).set_accessibility(
            Some(
                crate::accessibility::AccessibilityNode::new()
                    .with_role(accesskit::Role::Button)
                    .with_label("Panel action"),
            ),
            None,
        );
        for position in [Some(20), None, Some(40)] {
            tree.metadatas.mark_geometry_dirty(panel);
            tree.metadatas.entry_or_default(panel).rel_position =
                position.map(|position| PxPosition::new(Px(position), Px(position)));
            let metadata = tree.metadatas.entry_or_default(leaf);
            metadata.fragment = Default::default();
            metadata.fragment.push_draw_command(Marker);
            populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
            assert_eq!(
                tree.metadatas
                    .get(&outside)
                    .expect("test fixture entry exists")
                    .event_clip_rect(),
                Some(PxRect::new(Px::ZERO, Px::ZERO, Px(200), Px(200))),
                "the placed traversal target is outside its ancestor's clip"
            );
            tree.focus_owner.sync_from_component_tree(root, &tree.tree);
            tree.focus_owner
                .sync_layout_from_component_tree(&tree.tree, &tree.metadatas);
            if position.is_none() {
                assert_eq!(
                    tree.focus_owner.active_component_node_id(),
                    None,
                    "hiding the active subtree releases focus, including capture"
                );
            }
            tree.focus_owner.clear_focus_global(true);
            tree.focus_owner.request_focus(leaf_focus.id);
            tree.focus_owner.commit_pending();
            assert_eq!(
                tree.focus_owner.active_component_node_id(),
                position.map(|_| leaf),
                "unplaced descendants reject direct focus requests"
            );
            tree.focus_owner.clear_focus_global(true);
            assert!(tree.focus_owner.move_focus(FocusDirection::Next));
            assert_eq!(
                tree.focus_owner.active_component_node_id(),
                Some(if position.is_some() { leaf } else { outside }),
                "forward traversal skips the unplaced subtree"
            );
            if position.is_some() {
                assert!(tree.focus_owner.move_focus(FocusDirection::Next));
            }
            assert_eq!(
                tree.focus_owner.move_focus(FocusDirection::Previous),
                position.is_some(),
                "reverse traversal also skips the unplaced subtree"
            );
            assert_eq!(
                tree.focus_owner.active_component_node_id(),
                Some(if position.is_some() { leaf } else { outside })
            );
            if position.is_some() {
                tree.focus_owner.capture_focus(leaf_focus.id);
            }
            let graph = build_render_graph(
                root,
                &tree.tree,
                &mut tree.metadatas,
                PxSize::new(Px(200), Px(200)),
            );
            let expected =
                position.map(|position| PxPosition::new(Px(position + 4), Px(position + 5)));
            assert_eq!(
                tree.metadatas
                    .get(&leaf)
                    .expect("test fixture entry exists")
                    .abs_position,
                expected
            );
            assert_eq!(
                tree.metadatas
                    .get(&leaf)
                    .expect("test fixture entry exists")
                    .base_abs_position,
                expected
            );
            assert_eq!(
                resolve_node_input_context(&tree.tree, &tree.metadatas, leaf).is_some(),
                expected.is_some()
            );
            let marker_ops: Vec<_> = graph
                .ops()
                .iter()
                .filter(|op| op.type_id == std::any::TypeId::of::<Marker>())
                .collect();
            assert_eq!(marker_ops.len(), usize::from(expected.is_some()));
            let accessibility = crate::accessibility::build_tree_update(
                &tree.tree,
                &tree.metadatas,
                root,
                None,
                Some(leaf),
            )
            .expect("accessibility tree");
            assert_eq!(
                accessibility
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some("Panel action")),
                expected.is_some()
            );
            assert_eq!(
                accessibility
                    .nodes
                    .iter()
                    .find(|(id, _)| *id == accessibility.focus)
                    .and_then(|(_, node)| node.label()),
                expected.map(|_| "Panel action")
            );
            if let Some(expected) = expected {
                assert_eq!(marker_ops[0].geometry.window_origin(), expected);
            } else {
                tree.metadatas.geometry_changed.clear();
                tree.metadatas.mark_geometry_dirty(root);
                tree.metadatas.entry_or_default(root).rel_position =
                    Some(PxPosition::from_f32_xy(0.25, 0.5));
                populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
                assert!(
                    !tree.metadatas.geometry_changed.contains(&leaf),
                    "moving an ancestor must not invalidate an already hidden subtree"
                );
                assert!(
                    tree.metadatas
                        .get(&leaf)
                        .expect("test fixture entry exists")
                        .abs_position
                        .is_none()
                );
                tree.metadatas.entry_or_default(root).rel_position = None;
                tree.metadatas.mark_geometry_dirty(root);
            }
        }
    }

    #[test]
    fn pointer_samples_route_at_their_own_positions_and_complete_passes_in_order() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::cursor::{GestureState, MOUSE_POINTER_ID, PressKeyEventType};

        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let origin = Instant::now();
        for index in 0..2 {
            let mut target = node("target", index + 2, index + 2);
            for pass in [
                PointerEventPass::Initial,
                PointerEventPass::Main,
                PointerEventPass::Final,
            ] {
                let log = Arc::clone(&log);
                let handler: Box<PointerInputHandlerFn> = Box::new(move |input| {
                    for change in input.pointer_changes.iter() {
                        log.lock().expect("test lock is not poisoned").push((
                            index,
                            pass,
                            change.timestamp.duration_since(origin).as_nanos(),
                            input.cursor_position_rel,
                        ));
                    }
                });
                match pass {
                    PointerEventPass::Initial => target
                        .interaction_mut()
                        .pointer_preview_handlers
                        .push(handler),
                    PointerEventPass::Main => {
                        target.interaction_mut().pointer_handlers.push(handler)
                    }
                    PointerEventPass::Final => target
                        .interaction_mut()
                        .pointer_final_handlers
                        .push(handler),
                }
            }
            let id = tree.add_node(target);
            let metadata = tree
                .metadatas
                .get_mut(&id)
                .expect("test fixture entry exists");
            let position = PxPosition::new(Px(index as i32 * 200), Px::ZERO);
            metadata.base_abs_position = Some(position);
            metadata.abs_position = Some(position);
            metadata.computed_data = Some(ComputedData {
                width: Px(100),
                height: Px(100),
            });
            tree.pop_node();
        }
        tree.pop_node();
        let metadata = tree
            .metadatas
            .get_mut(&root)
            .expect("test fixture entry exists");
        metadata.base_abs_position = Some(PxPosition::ZERO);
        metadata.abs_position = Some(PxPosition::ZERO);
        metadata.computed_data = Some(ComputedData {
            width: Px(400),
            height: Px(100),
        });
        let left = PxPosition::new(Px(20), Px(20));
        let right = PxPosition::new(Px(220), Px(20));
        let outside = PxPosition::new(Px(500), Px(20));
        let mut events: Vec<_> = [
            (
                CursorEventContent::Pressed(PressKeyEventType::Left),
                Some(left),
            ),
            (
                CursorEventContent::Released(PressKeyEventType::Left),
                Some(left),
            ),
            (CursorEventContent::Moved(outside), Some(outside)),
            (
                CursorEventContent::Pressed(PressKeyEventType::Left),
                Some(right),
            ),
            (
                CursorEventContent::Released(PressKeyEventType::Left),
                Some(right),
            ),
            (CursorEventContent::Moved(outside), Some(outside)),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (content, position))| {
            PointerChange::new(
                origin + std::time::Duration::from_nanos(index as u64),
                MOUSE_POINTER_ID,
                content,
                GestureState::TapCandidate,
            )
            .with_position(position)
        })
        .collect();
        tree.dispatch_pointer_input(
            root,
            &mut events,
            &mut Some(outside),
            winit::keyboard::ModifiersState::empty(),
        );
        let expected: Vec<_> = [(0, 0), (0, 1), (1, 3), (1, 4)]
            .into_iter()
            .flat_map(|(index, sample)| {
                [
                    PointerEventPass::Initial,
                    PointerEventPass::Main,
                    PointerEventPass::Final,
                ]
                .map(|pass| (index, pass, sample, Some(left)))
            })
            .collect();
        assert_eq!(*log.lock().expect("test lock is not poisoned"), expected);
        assert!(tree.active_pointer_paths.is_empty());
        log.lock().expect("test lock is not poisoned").clear();
        let mut captured: Vec<_> = [
            (
                CursorEventContent::Pressed(PressKeyEventType::Left),
                Some(left),
            ),
            (CursorEventContent::Moved(outside), Some(outside)),
            (CursorEventContent::Released(PressKeyEventType::Left), None),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (content, position))| {
            PointerChange::new(
                origin + std::time::Duration::from_nanos(index as u64),
                MOUSE_POINTER_ID,
                content,
                GestureState::TapCandidate,
            )
            .with_position(position)
        })
        .collect();
        tree.dispatch_pointer_input(
            root,
            &mut captured,
            &mut Some(right),
            winit::keyboard::ModifiersState::empty(),
        );
        let expected: Vec<_> = [Some(left), Some(outside), None]
            .into_iter()
            .enumerate()
            .flat_map(|(sample, position)| {
                [
                    PointerEventPass::Initial,
                    PointerEventPass::Main,
                    PointerEventPass::Final,
                ]
                .map(|pass| (0, pass, sample as u128, position))
            })
            .collect();
        assert_eq!(
            *log.lock().expect("test lock is not poisoned"),
            expected,
            "capture delivers outside movement and an unavailable-position release to the original target"
        );
        assert!(tree.active_pointer_paths.is_empty());

        let mut press = [PointerChange::new(
            origin,
            MOUSE_POINTER_ID,
            CursorEventContent::Pressed(PressKeyEventType::Left),
            GestureState::TapCandidate,
        )
        .with_position(Some(left))];
        tree.dispatch_pointer_input(
            root,
            &mut press,
            &mut Some(left),
            winit::keyboard::ModifiersState::empty(),
        );
        let target = tree
            .find_node_id_by_instance_key(2)
            .expect("test fixture entry exists");
        tree.metadatas
            .get_mut(&target)
            .expect("test fixture entry exists")
            .set_event_clip_bounds(Some(crate::FloatRect::ZERO));
        tree.metadatas.geometry_changed.insert(target);
        log.lock().expect("test lock is not poisoned").clear();
        let mut release = [PointerChange::new(
            origin + std::time::Duration::from_nanos(1),
            MOUSE_POINTER_ID,
            CursorEventContent::Released(PressKeyEventType::Left),
            GestureState::TapCandidate,
        )
        .with_position(Some(left))];
        tree.dispatch_pointer_input(
            root,
            &mut release,
            &mut Some(left),
            winit::keyboard::ModifiersState::empty(),
        );
        assert_eq!(
            *log.lock().expect("test lock is not poisoned"),
            [
                PointerEventPass::Initial,
                PointerEventPass::Main,
                PointerEventPass::Final
            ]
            .map(|pass| (0, pass, 1, None)),
            "a captured target scrolled outside its clip must still receive release"
        );
        assert!(tree.active_pointer_paths.is_empty());
    }

    #[test]
    fn surface_suspend_cancels_the_captured_pointer_without_releasing_it() {
        use crate::cursor::GestureState;

        let session = crate::RuntimeSession::new();
        let _scope = session.enter();
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut target = node("target", 1, 1);
        let events = Arc::clone(&log);
        target
            .interaction_mut()
            .pointer_handlers
            .push(Box::new(move |input| {
                events.lock().unwrap().extend(
                    input
                        .pointer_changes
                        .iter()
                        .map(|change| (change.content.clone(), change.gesture_state)),
                );
            }));
        let mut tree = ComponentTree::new();
        let root = tree.add_node(target);
        tree.pop_node();
        let metadata = tree.metadatas.get_mut(&root).unwrap();
        metadata.base_abs_position = Some(PxPosition::ZERO);
        metadata.abs_position = Some(PxPosition::ZERO);
        metadata.computed_data = Some(ComputedData {
            width: Px(100),
            height: Px(100),
        });
        let button = PressKeyEventType::Right;
        let position = PxPosition::new(Px(20), Px(20));
        let mut press = [PointerChange::new(
            Instant::now(),
            MOUSE_POINTER_ID,
            CursorEventContent::Pressed(button),
            GestureState::TapCandidate,
        )
        .with_position(position)];
        tree.dispatch_pointer_input(root, &mut press, &mut Some(position), Default::default());

        tree.suspend_window_input();
        tree.suspend_window_input();

        assert!(matches!(
            log.lock().unwrap().as_slice(),
            [
                (
                    CursorEventContent::Pressed(PressKeyEventType::Right),
                    GestureState::TapCandidate
                ),
                (
                    CursorEventContent::Cancelled(PressKeyEventType::Right),
                    GestureState::Dragged
                ),
            ]
        ));
    }

    #[test]
    fn recomposition_preserves_pointer_capture_but_runtime_reset_discards_it() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentTree::new();
        tree.active_pointer_paths.insert(7, vec![1, 2]);
        tree.active_pointers.insert(
            7,
            ActivePointer {
                position: Some(PxPosition::ZERO),
                button: PressKeyEventType::Left,
            },
        );
        tree.clear();
        assert_eq!(tree.active_pointer_paths.get(&7), Some(&vec![1, 2]));
        assert_eq!(
            tree.active_pointers.get(&7).map(|pointer| pointer.position),
            Some(Some(PxPosition::ZERO))
        );
        tree.reset();
        assert!(tree.active_pointer_paths.is_empty());
        assert!(tree.active_pointers.is_empty());
    }

    fn focus_targets(attach: bool) -> (ComponentTree, Vec<(NodeId, FocusHandleId)>) {
        use crate::focus::{FocusNode, FocusRegistration};

        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let mut targets = Vec::new();
        for index in 0..2 {
            let registration = FocusRegistration::target(FocusNode::new());
            let mut target = node("target", index + 2, index + 2);
            target.interaction_mut().focus_registration = Some(registration);
            let node_id = tree.add_node(target);
            targets.push((node_id, registration.id));
            tree.pop_node();
        }
        tree.pop_node();
        if attach {
            tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        }
        (tree, targets)
    }

    #[test]
    fn repeated_focus_request_does_not_replay_after_action_restores_another_target() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let (mut tree, targets) = focus_targets(true);
        let [(action, action_handle), (anchor, anchor_handle)] = targets.as_slice() else {
            unreachable!();
        };
        tree.focus_owner.request_focus(*action_handle);
        assert_eq!(tree.focus_owner.active_component_node_id(), Some(*action));
        tree.focus_owner.request_focus(*action_handle);
        tree.focus_owner.request_focus(*anchor_handle);
        tree.focus_owner.commit_pending();
        assert_eq!(tree.focus_owner.active_component_node_id(), Some(*anchor));
        tree.focus_owner.commit_pending();
        assert_eq!(tree.focus_owner.active_component_node_id(), Some(*anchor));
    }

    #[test]
    fn clearing_an_unfocused_attached_target_does_not_clear_its_future_focus() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let (mut tree, targets) = focus_targets(true);
        tree.focus_owner.request_focus(targets[1].1);
        tree.focus_owner.clear_focus(targets[0].1);
        tree.focus_owner.request_focus(targets[0].1);
        tree.focus_owner.commit_pending();
        assert_eq!(
            tree.focus_owner.active_component_node_id(),
            Some(targets[0].0)
        );
    }

    #[test]
    fn rejected_capture_does_not_capture_a_later_focus_request() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let (mut tree, targets) = focus_targets(true);
        tree.focus_owner.request_focus(targets[1].1);
        tree.focus_owner.capture_focus(targets[0].1);
        tree.focus_owner.request_focus(targets[0].1);
        tree.focus_owner.commit_pending();
        tree.focus_owner.request_focus(targets[1].1);
        tree.focus_owner.commit_pending();
        assert_eq!(
            tree.focus_owner.active_component_node_id(),
            Some(targets[1].0)
        );
    }

    #[test]
    fn redundant_free_does_not_release_a_later_capture() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let (mut tree, targets) = focus_targets(true);
        tree.focus_owner.request_focus(targets[0].1);
        tree.focus_owner.free_focus(targets[0].1);
        tree.focus_owner.capture_focus(targets[0].1);
        tree.focus_owner.commit_pending();
        tree.focus_owner.request_focus(targets[1].1);
        tree.focus_owner.commit_pending();
        assert_eq!(
            tree.focus_owner.active_component_node_id(),
            Some(targets[0].0)
        );
    }

    #[test]
    fn requests_before_attachment_are_consumed_once_the_target_is_attached() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let (mut tree, targets) = focus_targets(false);
        tree.focus_owner.request_focus(targets[0].1);
        tree.focus_owner.request_focus(targets[0].1);
        let root = tree
            .tree
            .get(targets[0].0)
            .expect("test fixture entry exists")
            .parent()
            .expect("test fixture provides parent");
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        tree.focus_owner.commit_pending();
        assert_eq!(
            tree.focus_owner.active_component_node_id(),
            Some(targets[0].0)
        );
        tree.focus_owner.request_focus(targets[1].1);
        tree.focus_owner.commit_pending();
        assert_eq!(
            tree.focus_owner.active_component_node_id(),
            Some(targets[1].0)
        );
    }

    #[test]
    fn deferred_request_rejected_after_attachment_does_not_activate_on_enable() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let (mut tree, targets) = focus_targets(false);
        tree.focus_owner.request_focus(targets[0].1);
        let root = tree
            .tree
            .get(targets[0].0)
            .expect("test fixture entry exists")
            .parent()
            .expect("test fixture provides parent");
        tree.tree
            .get_mut(targets[0].0)
            .expect("test fixture entry exists")
            .get_mut()
            .interaction_mut()
            .focus_registration
            .as_mut()
            .expect("test fixture value is present")
            .properties
            .can_focus = false;
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        tree.focus_owner.commit_pending();
        assert_eq!(tree.focus_owner.active_component_node_id(), None);
        tree.tree
            .get_mut(targets[0].0)
            .expect("test fixture entry exists")
            .get_mut()
            .interaction_mut()
            .focus_registration
            .as_mut()
            .expect("test fixture value is present")
            .properties
            .can_focus = true;
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        tree.focus_owner.commit_pending();
        assert_eq!(tree.focus_owner.active_component_node_id(), None);
    }

    #[test]
    fn queued_navigation_routes_activation_to_the_new_focus_chain() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::focus::{FocusNode, FocusRegistration};

        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let mut trigger = node("trigger", 2, 2);
        trigger.interaction_mut().focus_registration =
            Some(FocusRegistration::target(FocusNode::new()));
        let trigger = tree.add_node(trigger);
        tree.pop_node();
        let popup = tree.add_node(node("popup", 3, 3));
        let mut action = node("action", 4, 4);
        action.interaction_mut().focus_registration =
            Some(FocusRegistration::target(FocusNode::new()));
        let action = tree.add_node(action);
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        assert!(tree.focus_owner.move_focus(FocusDirection::Next));
        let mut events = VecDeque::from(["Tab", "Enter", "Shift+Tab", "Enter"]);
        let mut activations = Vec::new();
        let retry = drain_pending_focused_input(&mut events, |event| {
            match event {
                "Tab" => assert!(tree.focus_owner.move_focus(FocusDirection::Next)),
                "Shift+Tab" => assert!(tree.focus_owner.move_focus(FocusDirection::Previous)),
                "Enter" => activations.push(collect_focus_chain_node_ids(
                    root,
                    &tree.tree,
                    &tree.focus_owner,
                )),
                _ => unreachable!(),
            }
            tree.focus_owner.commit_pending();
            (None, false)
        });
        assert_eq!(retry, None);
        assert!(events.is_empty());
        assert_eq!(
            activations,
            [vec![root, popup, action], vec![root, trigger]]
        );
    }

    #[test]
    fn native_focus_slot_joins_tab_order_only_when_the_host_reports_it_focusable() {
        use crate::focus::{FocusNode, FocusRegistration};

        let session = crate::RuntimeSession::new();
        let _session = session.enter();
        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let platform_id = crate::PlatformViewId::new();
        let [before, native, after] = std::array::from_fn(|index| {
            let mut item = node("target", index as u64 + 2, index as u64 + 2);
            let mut target = FocusRegistration::target(FocusNode::new());
            target.platform_view = (index == 1).then_some(platform_id);
            item.interaction_mut().focus_registration = Some(target);
            let id = tree.add_node(item);
            tree.pop_node();
            id
        });
        tree.pop_node();
        let owner = &mut tree.focus_owner;
        owner.sync_from_component_tree(root, &tree.tree);
        assert!(owner.move_focus(FocusDirection::Next));
        assert_eq!(owner.active_component_node_id(), Some(before));
        assert!(owner.move_focus(FocusDirection::Next));
        assert_eq!(owner.active_component_node_id(), Some(after));

        let id = platform_id.as_raw();
        owner.sync_native_focus(&[id], 0, 0);
        assert!(owner.move_focus(FocusDirection::Previous));
        assert_eq!(owner.native_focus_target(), Some((id, true)));
        assert!(owner.move_focus(FocusDirection::Previous));
        owner.sync_native_focus(&[id], 0, id);
        assert_eq!(owner.active_component_node_id(), Some(before));

        owner.sync_native_focus(&[id], id, 0);
        assert_eq!(owner.active_component_node_id(), Some(native));
        owner.sync_native_focus(&[], 0, id);
        assert_eq!(owner.active_component_node_id(), None);
    }

    #[test]
    fn skipped_focus_targets_anchor_navigation_without_becoming_destinations() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::focus::{FocusNode, FocusRegistration, FocusScopeNode};

        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let scope = FocusRegistration::scope(FocusScopeNode::new());
        let mut container = node("scope", 2, 2);
        container.interaction_mut().focus_registration = Some(scope);
        tree.add_node(container);
        let mut targets = Vec::new();
        for index in 0..3 {
            let mut registration = FocusRegistration::target(FocusNode::new());
            registration.properties.skip_traversal = index == 1;
            let mut target = node("target", index + 3, index + 3);
            target.interaction_mut().focus_registration = Some(registration);
            targets.push((tree.add_node(target), registration.id));
            tree.pop_node();
        }
        tree.pop_node();
        tree.pop_node();
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        for scoped in [false, true] {
            for (direction, expected) in [(FocusDirection::Next, 2), (FocusDirection::Previous, 0)]
            {
                tree.focus_owner.request_focus(targets[1].1);
                assert_eq!(
                    tree.focus_owner.active_component_node_id(),
                    Some(targets[1].0)
                );
                assert!(if scoped {
                    tree.focus_owner
                        .move_focus_in_scope(scope.id, direction, true)
                } else {
                    tree.focus_owner.move_focus(direction)
                });
                assert_eq!(
                    tree.focus_owner.active_component_node_id(),
                    Some(targets[expected].0)
                );
            }
        }
        tree.focus_owner.request_focus(targets[0].1);
        assert!(tree.focus_owner.move_focus(FocusDirection::Next));
        assert_eq!(
            tree.focus_owner.active_component_node_id(),
            Some(targets[2].0)
        );
        for index in [0, 2] {
            tree.tree[targets[index].0]
                .get_mut()
                .interaction_mut()
                .focus_registration
                .as_mut()
                .expect("test fixture value is present")
                .properties
                .can_focus = false;
        }
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        tree.focus_owner.request_focus(targets[1].1);
        for direction in [FocusDirection::Next, FocusDirection::Previous] {
            assert!(
                !tree
                    .focus_owner
                    .move_focus_in_scope(scope.id, direction, true)
            );
        }
    }

    #[test]
    fn removing_unscoped_focus_does_not_activate_an_unrelated_control() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let (mut tree, targets) = focus_targets(true);
        tree.focus_owner.request_focus(targets[0].1);
        assert_eq!(
            tree.focus_owner.active_component_node_id(),
            Some(targets[0].0)
        );
        tree.focus_owner
            .remove_handles(&[targets[0].1].into_iter().collect(), &HashSet::default());
        assert_eq!(tree.focus_owner.active_component_node_id(), None);
    }

    #[test]
    fn removing_focused_handles_restores_to_a_surviving_scope_target() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::focus::{FocusNode, FocusRegistration, FocusRequester, FocusScopeNode};

        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let scope = FocusRegistration::scope(FocusScopeNode::new());
        let fallback = FocusRequester::new();
        let mut container = node("scope", 2, 2);
        container.interaction_mut().focus_registration = Some(scope);
        container.interaction_mut().focus_restorer_fallback = Some(fallback);
        tree.add_node(container);
        let removed = FocusRegistration::target(FocusNode::new());
        let mut target = node("removed", 3, 3);
        target.interaction_mut().focus_registration = Some(removed);
        let removed_node = tree.add_node(target);
        tree.pop_node();
        let mut target = node("survivor", 4, 4);
        target.interaction_mut().focus_registration =
            Some(FocusRegistration::target(FocusNode::new()));
        target.interaction_mut().focus_requester_binding = Some(fallback);
        let survivor = tree.add_node(target);
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        tree.focus_owner.request_focus(removed.id);
        assert_eq!(
            tree.focus_owner.active_component_node_id(),
            Some(removed_node)
        );
        tree.focus_owner
            .remove_handles(&[removed.id].into_iter().collect(), &HashSet::default());
        assert_eq!(tree.focus_owner.active_component_node_id(), Some(survivor));
    }

    #[test]
    fn detached_focus_scopes_retain_their_target_through_layout_until_reattached() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::focus::{FocusNode, FocusRegistration, FocusScopeNode};

        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let mut container = node_with_role("scope", NodeRole::Group, 2, 2);
        container.interaction_mut().focus_registration =
            Some(FocusRegistration::scope(FocusScopeNode::new()));
        let scope = tree.add_node(container);
        let registration = FocusRegistration::target(FocusNode::new());
        let mut target = node("target", 3, 3);
        target.interaction_mut().focus_registration = Some(registration);
        let target = tree.add_node(target);
        for _ in 0..3 {
            tree.pop_node();
        }
        for id in [root, target] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: Px(20),
                height: Px(20),
            });
            metadata.rel_position = Some(PxPosition::ZERO);
        }
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        tree.focus_owner
            .sync_layout_from_component_tree(&tree.tree, &tree.metadatas);
        tree.focus_owner.request_focus(registration.id);
        assert_eq!(tree.focus_owner.active_component_node_id(), Some(target));

        scope.detach(&mut tree.tree);
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        tree.focus_owner
            .sync_layout_from_component_tree(&tree.tree, &tree.metadatas);
        assert_eq!(tree.focus_owner.active_component_node_id(), None);
        root.append(scope, &mut tree.tree);
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        tree.focus_owner
            .sync_layout_from_component_tree(&tree.tree, &tree.metadatas);
        assert_eq!(tree.focus_owner.active_component_node_id(), Some(target));
    }

    #[test]
    fn redundant_scope_restore_does_not_pull_focus_back_from_another_scope() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::focus::{FocusNode, FocusRegistration, FocusScopeNode};

        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        let scope = FocusRegistration::scope(FocusScopeNode::new());
        let mut container = node("scope", 2, 2);
        container.interaction_mut().focus_registration = Some(scope);
        tree.add_node(container);
        let inside = FocusRegistration::target(FocusNode::new());
        let mut target = node("inside", 3, 3);
        target.interaction_mut().focus_registration = Some(inside);
        tree.add_node(target);
        tree.pop_node();
        tree.pop_node();
        let outside = FocusRegistration::target(FocusNode::new());
        let mut target = node("outside", 4, 4);
        target.interaction_mut().focus_registration = Some(outside);
        let outside_node = tree.add_node(target);
        tree.pop_node();
        tree.pop_node();
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        tree.focus_owner.request_focus(inside.id);
        tree.focus_owner.restore_focus(scope.id);
        tree.focus_owner.request_focus(outside.id);
        tree.focus_owner.commit_pending();
        assert_eq!(
            tree.focus_owner.active_component_node_id(),
            Some(outside_node)
        );
    }

    #[test]
    fn focus_retry_keeps_later_keys_before_newly_received_input() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut events = VecDeque::from(["Tab into lazy content", "Enter", "Shift+Tab"]);
        let mut dispatched = Vec::new();
        let retry = drain_pending_focused_input(&mut events, |event| {
            dispatched.push(event);
            (Some(FocusDirection::Next), false)
        });
        assert_eq!(retry, Some(FocusDirection::Next));
        assert_eq!(dispatched, ["Tab into lazy content"]);
        events.push_back("new input");
        assert_eq!(
            drain_pending_focused_input(&mut events, |event| {
                dispatched.push(event);
                (None, false)
            }),
            None
        );
        assert_eq!(
            dispatched,
            ["Tab into lazy content", "Enter", "Shift+Tab", "new input"]
        );
        assert!(events.is_empty());
    }

    #[test]
    fn keyboard_barrier_preserves_order_until_a_subsequent_layout_finishes() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::focus::{self, bind_focus_owner};

        let mut owner = FocusOwner::new();
        let mut events = VecDeque::from(["close popup", "Enter", "Tab"]);
        let mut delivered = Vec::new();
        assert_eq!(
            drain_pending_focused_input(&mut events, |event| {
                delivered.push(event);
                {
                    let _binding = bind_focus_owner(&mut owner);
                    focus::defer_keyboard_until_layout();
                }
                (None, owner.keyboard_is_deferred())
            }),
            None
        );
        assert_eq!(delivered, ["close popup"]);
        assert_eq!(events, ["Enter", "Tab"]);
        owner.finish_layout();
        assert!(
            owner.keyboard_is_deferred(),
            "the old layout cannot release the barrier"
        );
        owner.begin_layout();
        assert!(
            owner.keyboard_is_deferred(),
            "focus callbacks still have to finish"
        );
        {
            let _binding = bind_focus_owner(&mut owner);
            focus::defer_keyboard_until_layout();
        }
        owner.finish_layout();
        assert!(
            owner.keyboard_is_deferred(),
            "a new transition survives the old layout callback"
        );
        owner.begin_layout();
        owner.finish_layout();
        assert!(!owner.keyboard_is_deferred());
        events.push_back("new input");
        drain_pending_focused_input(&mut events, |event| {
            delivered.push(event);
            (None, owner.keyboard_is_deferred())
        });
        assert_eq!(delivered, ["close popup", "Enter", "Tab", "new input"]);
        assert!(events.is_empty());
    }

    #[test]
    fn recomposition_retains_deferred_input_but_runtime_reset_discards_it() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::focus::{self, bind_focus_owner};

        let mut tree = ComponentTree::new();
        {
            let _binding = bind_focus_owner(&mut tree.focus_owner);
            focus::defer_keyboard_until_layout();
            assert!(focus::request_move_focus(FocusDirection::Previous));
            assert!(focus::request_move_focus(FocusDirection::Next));
        }
        assert_eq!(
            tree.focus_owner.take_pending_navigation(),
            Some(FocusDirection::Next)
        );
        tree.focus_owner
            .retain_navigation_retry(Some(FocusDirection::Next));
        let mut ime = crate::ime_state::ImeState::default();
        ime.push_event_for(None, winit::event::Ime::Commit("pending text".into()));
        tree.queue_focused_input(Vec::new(), ime.take_events());
        clipboard::request_clipboard_action(
            crate::clipboard::ClipboardAction::Paste("pending paste".into()),
            |_| panic!("reset clipboard request must not execute"),
        );
        tree.pending_focused_input.extend(
            clipboard::take_requests()
                .into_iter()
                .map(QueuedFocusedInput::Clipboard),
        );
        tree.clear();
        assert_eq!(tree.pending_focused_input.len(), 2);
        assert!(tree.focus_owner.has_pending_navigation());
        assert!(tree.focus_owner.keyboard_is_deferred());
        assert!(matches!(
            tree.pending_focused_input.front(),
            Some(QueuedFocusedInput::Ime(QueuedInput { event: (None, winit::event::Ime::Commit(text)), .. })) if text == "pending text"
        ));
        tree.focus_owner.set_owner_focused(false);
        assert!(!tree.focus_owner.has_pending_navigation());
        {
            let _binding = bind_focus_owner(&mut tree.focus_owner);
            assert!(!focus::request_move_focus(FocusDirection::Previous));
        }
        tree.focus_owner.set_owner_focused(true);
        {
            let _binding = bind_focus_owner(&mut tree.focus_owner);
            assert!(focus::request_move_focus(FocusDirection::Previous));
        }
        tree.reset();
        assert!(!tree.focus_owner.has_pending_navigation());
        assert!(!tree.focus_owner.keyboard_is_deferred());
        assert!(tree.pending_focused_input.is_empty());
    }

    #[test]
    fn ime_commit_is_delivered_once_to_its_focused_client() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::focus::{FocusNode, FocusRegistration};

        let delivered = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut tree = ComponentTree::new();
        let root = tree.add_node(node("root", 1, 1));
        for index in 0..2 {
            let mut input = node("input", index + 2, index + 2);
            input.interaction_mut().focus_registration =
                Some(FocusRegistration::target(FocusNode::new()));
            let keys = Arc::clone(&delivered);
            input
                .interaction_mut()
                .keyboard_handlers
                .push(Box::new(move |input| {
                    for _ in input.keyboard_events.drain(..) {
                        keys.lock()
                            .expect("test lock is not poisoned")
                            .push((index, "key".into()));
                    }
                }));
            let delivered = Arc::clone(&delivered);
            input
                .interaction_mut()
                .ime_handlers
                .push(Box::new(move |input| {
                    for event in input.ime_events.drain(..) {
                        if let winit::event::Ime::Commit(text) = event {
                            delivered
                                .lock()
                                .expect("test lock is not poisoned")
                                .push((index, text));
                        }
                    }
                }));
            tree.add_node(input);
            if index == 1 {
                let mut content = node("content", 10, 10);
                content
                    .interaction_mut()
                    .pointer_handlers
                    .push(Box::new(|mut input| {
                        input
                            .ime_session()
                            .show(ImeRequest::new(PxSize::new(Px(1), Px(1))));
                    }));
                tree.add_node(content);
                tree.pop_node();
            }
            tree.pop_node();
        }
        tree.pop_node();
        for id in root.descendants(&tree.tree) {
            let metadata = tree
                .metadatas
                .get_mut(&id)
                .expect("test fixture entry exists");
            metadata.base_abs_position = Some(PxPosition::ZERO);
            metadata.abs_position = Some(PxPosition::ZERO);
            metadata.computed_data = Some(ComputedData {
                width: Px(100),
                height: Px(40),
            });
        }
        tree.focus_owner.sync_from_component_tree(root, &tree.tree);
        assert!(tree.focus_owner.move_focus(FocusDirection::Next));
        let stale_client = tree.focus_owner.active_handle_id();
        assert!(tree.focus_owner.move_focus(FocusDirection::Next));
        let requests = tree.dispatch_pointer_input(
            root,
            &mut [],
            &mut Some(PxPosition::new(Px(5), Px(5))),
            winit::keyboard::ModifiersState::empty(),
        );
        let request = requests
            .ime_request
            .expect("test fixture provides ime_request");
        assert_eq!(request.client_id, tree.focus_owner.active_handle_id());
        assert!(request.show_keyboard);
        let mut events = vec![
            (stale_client, winit::event::Ime::Commit("stale text".into())),
            (
                tree.focus_owner.active_handle_id(),
                winit::event::Ime::Commit("composed text".into()),
            ),
        ];
        let mut requests = WindowRequests::default();
        tree.dispatch_ime_input(root, &mut events, &mut requests);
        tree.dispatch_ime_input(root, &mut events, &mut requests);
        assert_eq!(
            *delivered.lock().expect("test lock is not poisoned"),
            [(1, "composed text".into())]
        );
        let mut ime = crate::ime_state::ImeState::default();
        let mut keyboard = crate::keyboard_state::KeyboardState::default();
        ime.push_event_for(None, winit::event::Ime::Commit("before".into()));
        keyboard.push_event(crate::KeyboardEvent::named(
            winit::keyboard::NamedKey::Backspace,
            winit::event::ElementState::Pressed,
        ));
        ime.push_event_for(None, winit::event::Ime::Commit("after".into()));
        tree.flush_focused_input(
            &mut crate::cursor::CursorState::default(),
            winit::keyboard::ModifiersState::empty(),
            keyboard.take_events(),
            ime.take_events(),
        );
        assert_eq!(
            &delivered.lock().expect("test lock is not poisoned")[1..],
            [(1, "before".into()), (1, "key".into()), (1, "after".into())]
        );
        let inputs: Vec<_> = root.children(&tree.tree).collect();
        tree.tree
            .get_mut(inputs[0])
            .expect("test fixture entry exists")
            .get_mut()
            .interaction_mut()
            .ime_handlers = vec![Box::new(|mut input| {
            assert!(crate::focus::move_focus(FocusDirection::Next));
            input
                .ime_session()
                .update(ImeRequest::new(PxSize::new(Px(1), Px(1))));
            input.block_ime();
        })];
        tree.tree
            .get_mut(inputs[1])
            .expect("test fixture entry exists")
            .get_mut()
            .interaction_mut()
            .ime_handlers
            .push(Box::new(|mut input| {
                input
                    .ime_session()
                    .update(ImeRequest::new(PxSize::new(Px(1), Px(1))));
            }));
        assert!(tree.focus_owner.move_focus(FocusDirection::Previous));
        events.push((
            tree.focus_owner.active_handle_id(),
            winit::event::Ime::Commit("switch".into()),
        ));
        tree.dispatch_ime_input(root, &mut events, &mut requests);
        assert!(requests.ime_request.is_none());
        events.push((
            tree.focus_owner.active_handle_id(),
            winit::event::Ime::Commit("next text".into()),
        ));
        tree.dispatch_ime_input(root, &mut events, &mut requests);
        assert_eq!(
            requests
                .ime_request
                .expect("test fixture provides ime_request")
                .client_id,
            tree.focus_owner.active_handle_id()
        );
        assert_eq!(
            delivered.lock().expect("test lock is not poisoned").last(),
            Some(&(1, "next text".into()))
        );
        requests = WindowRequests::default();
        tree.dispatch_ime_input(root, &mut events, &mut requests);
        assert_eq!(
            requests
                .ime_request
                .expect("test fixture provides ime_request")
                .client_id,
            tree.focus_owner.active_handle_id()
        );
        for (source, expected) in [
            (stale_client, winit::event::ImeChangeCause::Other),
            (
                tree.focus_owner.active_handle_id(),
                winit::event::ImeChangeCause::InputMethod,
            ),
        ] {
            let mut ime = crate::ime_state::ImeState::default();
            ime.push_event_for(source, winit::event::Ime::Commit("source".into()));
            let requests = tree.flush_focused_input(
                &mut crate::cursor::CursorState::default(),
                winit::keyboard::ModifiersState::empty(),
                Vec::new(),
                ime.take_events(),
            );
            assert_eq!(
                requests
                    .ime_request
                    .expect("test fixture provides ime_request")
                    .change_cause,
                expected
            );
        }
        tree.tree
            .get_mut(inputs[0])
            .expect("test fixture entry exists")
            .get_mut()
            .interaction_mut()
            .ime_handlers = vec![Box::new(|mut input| {
            input
                .ime_session()
                .update(ImeRequest::new(PxSize::new(Px(1), Px(1))));
        })];
        tree.tree
            .get_mut(root)
            .expect("test fixture entry exists")
            .get_mut()
            .interaction_mut()
            .ime_preview_handlers = vec![Box::new(|_| {
            assert!(crate::focus::move_focus(FocusDirection::Next));
        })];
        assert!(tree.focus_owner.move_focus(FocusDirection::Previous));
        requests = WindowRequests::default();
        tree.dispatch_ime_input(root, &mut events, &mut requests);
        assert!(requests.ime_request.is_none());
    }

    fn built_tree() -> ComponentTree {
        let mut tree = ComponentTree::new();
        tree.begin_build_root();
        tree
    }

    fn begin(tree: &mut ComponentTree, key: u64) {
        let (id, _) = tree.locate_call(key, |_, _| SnapshotUpdate::Keep);
        tree.begin_call(id, key, key, "node");
    }

    fn retain(tree: &mut ComponentTree, key: u64) -> bool {
        let (id, _) = tree.locate_call(key, |_, _| SnapshotUpdate::Keep);
        tree.attach_retained_call(id.expect("retained call is live"), key)
    }

    fn host(tree: &ComponentTree, key: u64) -> NodeId {
        let id = tree.calls.id(key).expect("call is live");
        tree.calls.host(id).expect("call has a host")
    }

    fn emit(tree: &mut ComponentTree, key: u64, role: NodeRole) -> NodeId {
        begin(tree, key);
        let (id, previous) = tree.rebuild_node(NodeInput {
            fn_name: "node",
            role,
            instance_logic_id: key,
            instance_key: key,
            policy: &crate::layout::Stack,
        });
        tree.emit_call_node(id, previous);
        id
    }

    fn end_call(tree: &mut ComponentTree, key: u64) {
        let _ = key;
        if tree.finish_call().is_some() {
            tree.pop_node();
        }
    }

    fn leaf(tree: &mut ComponentTree, key: u64) -> NodeId {
        let id = emit(tree, key, NodeRole::Layout);
        end_call(tree, key);
        id
    }

    fn replay(
        tree: &mut ComponentTree,
        key: u64,
        build: impl FnOnce(&mut ComponentTree),
    ) -> ReplayReplaceResult {
        let context = tree.begin_replace_call(tree.call_id(key).expect("replayed call is live"));
        build(tree);
        let mut result = ReplayReplaceResult::default();
        tree.finish_replace_subtree(context, &mut result);
        tree.finish_replay_round();
        result
    }

    #[test]
    fn replaying_a_call_replaces_its_output_before_the_following_sibling() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = built_tree();
        begin(&mut tree, 2);
        let reused = emit(&mut tree, 3, NodeRole::Layout);
        leaf(&mut tree, 30);
        end_call(&mut tree, 3);
        leaf(&mut tree, 4);
        end_call(&mut tree, 2);
        let following = leaf(&mut tree, 5);
        tree.pop_node();
        let root = host(&tree, 2);

        let result = replay(&mut tree, 2, |tree| {
            begin(tree, 2);
            assert_eq!(emit(tree, 3, NodeRole::Layout), reused);
            end_call(tree, 3);
            leaf(tree, 7);
            end_call(tree, 2);
        });

        let added = tree
            .find_node_id_by_instance_key(7)
            .expect("test fixture entry exists");
        assert_eq!(
            root.children(tree.tree()).collect::<Vec<_>>(),
            vec![reused, added, following]
        );
        assert_eq!(
            result.executed_keys().collect::<HashSet<_>>(),
            [2, 3, 7].into_iter().collect()
        );
        for removed in [4, 30] {
            assert!(result.removed_instance_keys.contains(&removed));
            assert!(result.removed_instance_logic_ids.contains(&removed));
            assert!(!tree.has_call(removed));
        }
        assert!(!result.removed_instance_keys.contains(&3));
    }

    #[test]
    fn adjacent_replay_roots_share_a_replacement_without_touching_the_next_sibling() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = built_tree();
        begin(&mut tree, 2);
        let first = leaf(&mut tree, 3);
        let second = leaf(&mut tree, 4);
        end_call(&mut tree, 2);
        let following = leaf(&mut tree, 5);
        tree.pop_node();
        let host = host(&tree, 3);
        let roots = [(3, tree.call_id(3).unwrap()), (4, tree.call_id(4).unwrap())];
        let mut batches = Vec::new();
        tree.group_replay_roots(&roots, &mut batches);
        assert_eq!(
            batches
                .iter()
                .map(|batch| batch.to_vec())
                .collect::<Vec<_>>(),
            [roots.to_vec()]
        );
        tree.group_replay_roots(&[roots[0], (5, tree.call_id(5).unwrap())], &mut batches);
        assert_eq!(batches.len(), 2);

        let context = tree.begin_replace_batch(&roots);
        assert_eq!(emit(&mut tree, 3, NodeRole::Layout), first);
        end_call(&mut tree, 3);
        tree.select_replay_batch_call(roots[1].1);
        assert_eq!(emit(&mut tree, 4, NodeRole::Layout), second);
        end_call(&mut tree, 4);
        let mut result = ReplayReplaceResult::default();
        tree.finish_replace_subtree(context, &mut result);
        tree.finish_replay_round();

        assert_eq!(
            host.children(tree.tree()).collect::<Vec<_>>(),
            vec![first, second, following]
        );
        assert_eq!(
            result.executed_keys().collect::<HashSet<_>>(),
            [3, 4].into_iter().collect()
        );
        assert!(result.removed_instance_keys.is_empty());
        assert!(tree.has_call(5));
    }

    #[test]
    fn a_call_without_output_reinserts_content_at_its_composition_position() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = built_tree();
        let before = leaf(&mut tree, 1);
        begin(&mut tree, 2);
        end_call(&mut tree, 2);
        let after = leaf(&mut tree, 3);
        tree.pop_node();
        let root = host(&tree, 2);

        replay(&mut tree, 2, |tree| {
            begin(tree, 2);
            let inserted = leaf(tree, 4);
            end_call(tree, 2);
            assert_eq!(
                root.children(tree.tree()).collect::<Vec<_>>(),
                vec![before, inserted, after]
            );
        });
    }

    #[test]
    fn retained_calls_keep_their_nodes_and_stay_out_of_removed_sets() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = built_tree();
        begin(&mut tree, 2);
        let retained = emit(&mut tree, 3, NodeRole::Layout);
        let nested = leaf(&mut tree, 30);
        end_call(&mut tree, 3);
        end_call(&mut tree, 2);
        let following = leaf(&mut tree, 4);
        tree.pop_node();
        let root = host(&tree, 2);

        let result = replay(&mut tree, 2, |tree| {
            begin(tree, 2);
            assert!(retain(tree, 3));
            end_call(tree, 2);
        });

        assert_eq!(
            root.children(tree.tree()).collect::<Vec<_>>(),
            vec![retained, following]
        );
        assert_eq!(tree.find_node_id_by_instance_key(30), Some(nested));
        assert!(result.executed_keys().eq([2]));
        assert!(result.removed_instance_keys.is_empty());
        assert!(result.removed_instance_logic_ids.is_empty());
        assert!(tree.removed_frame_nodes.is_empty());
    }

    #[test]
    fn reordered_calls_inside_a_group_update_layout_adjacency() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = built_tree();
        let outer = emit(&mut tree, 2, NodeRole::Layout);
        emit(&mut tree, 3, NodeRole::Group);
        let first = leaf(&mut tree, 4);
        let second = leaf(&mut tree, 5);
        end_call(&mut tree, 3);
        end_call(&mut tree, 2);
        tree.pop_node();
        assert_eq!(
            direct_layout_children(outer, tree.tree()).as_ref(),
            &[first, second]
        );

        replay(&mut tree, 3, |tree| {
            emit(tree, 3, NodeRole::Group);
            assert!(retain(tree, 5));
            assert!(retain(tree, 4));
            end_call(tree, 3);
        });

        assert_eq!(
            direct_layout_children(outer, tree.tree()).as_ref(),
            &[second, first]
        );
    }
}

#[cfg(all(test, feature = "testing"))]
#[path = "component_tree_behavior_tests.rs"]
mod component_tree_behavior_tests;
