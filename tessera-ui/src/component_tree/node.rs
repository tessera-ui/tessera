use std::{
    num::NonZeroU32,
    ops::{Add, AddAssign, Deref},
    sync::Arc,
};

use indextree::NodeId;
use smallvec::SmallVec;
use tracing::debug;
use winit::window::CursorIcon;

use crate::{
    Px,
    accessibility::{AccessibilityActionHandler, AccessibilityNode, StoredSemantics},
    cursor::{CursorEventContent, PointerChange},
    focus::{
        FocusDirection, FocusRegistration, FocusRequester, FocusRevealRequest, FocusState,
        FocusTraversalPolicy,
    },
    layout::{ChildMeasure, LayoutInput, LayoutPolicyHandle, PlacementResult, PlacementScope},
    modifier::{LayoutModifier, LayoutModifierChild, LayoutModifierInput, Modifier},
    prop::CallbackWith,
    px::{PxPosition, PxRect, PxSize},
    render::ClipRegion,
    render_graph::RenderFragment,
    runtime::{RuntimePhase, push_phase},
    time::Instant,
};

use super::{
    ContainerSnapshotData, DrawLayoutBounds, LayoutContext, LayoutSnapshotEntry, NodeDrawLayout,
    constraint::{Constraint, ParentConstraint},
    node_map::{DenseNodeMap, DenseNodeSet},
};

#[cfg(feature = "profiling")]
use crate::profiler::{Phase as ProfilerPhase, ScopeGuard as ProfilerScopeGuard};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NodeRole {
    Group,
    Layout,
}

#[derive(Default)]
pub(crate) struct NodeExtras {
    pub(crate) interaction: Option<Box<NodeInteraction>>,
    pub(crate) layout_node: Option<Box<dyn crate::layout::LayoutPolicyDyn>>,
    pub(crate) draw_node: crate::layout::DrawModifierHandle,
    /// Present when this node roots a popup layer.
    pub(crate) popup: Option<Box<crate::popup::PopupConfig>>,
}

impl NodeExtras {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.interaction.is_none()
            && self.layout_node.is_none()
            && !self.draw_node.has_node()
            && self.popup.is_none()
    }
}

pub(crate) struct ComponentNode {
    pub(crate) fn_name: &'static str,
    pub(crate) role: NodeRole,
    pub(super) layout_children: Option<LayoutChildren>,
    pub(super) layout_children_dirty: bool,
    pub(crate) sibling_index: Option<NonZeroU32>,
    #[cfg(feature = "profiling")]
    pub(crate) subtree_len: usize,
    pub(crate) children_scale: f32,
    pub(crate) instance_logic_id: u64,
    pub(crate) instance_key: u64,
    pub(crate) layout_coordinate_space: bool,
    pub(crate) modifier: Modifier,
    pub(crate) attached_modifiers: Option<Box<crate::modifier::AttachedModifierChain>>,
    pub(crate) layout_policy_input: LayoutPolicyHandle,
    pub(crate) extras: Option<Box<NodeExtras>>,
}

impl ComponentNode {
    pub(crate) fn new(fn_name: &'static str, role: NodeRole) -> Self {
        Self {
            fn_name,
            role,
            layout_children: None,
            layout_children_dirty: true,
            sibling_index: None,
            #[cfg(feature = "profiling")]
            subtree_len: 1,
            children_scale: 1.0,
            instance_logic_id: 0,
            instance_key: 0,
            layout_coordinate_space: false,
            modifier: Modifier::default(),
            attached_modifiers: None,
            layout_policy_input: LayoutPolicyHandle::default(),
            extras: None,
        }
    }

    #[inline]
    pub(crate) fn extras_mut(&mut self) -> &mut NodeExtras {
        self.extras.get_or_insert_with(Box::default)
    }

    #[inline]
    pub(crate) fn has_interaction(&self) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|extras| extras.interaction.is_some())
    }

    #[inline]
    pub(crate) fn interaction_opt(&self) -> Option<&NodeInteraction> {
        self.extras
            .as_deref()
            .and_then(|extras| extras.interaction.as_deref())
    }

    #[inline]
    pub(crate) fn interaction(&self) -> &NodeInteraction {
        struct Empty(NodeInteraction);
        // SAFETY: the empty interaction owns no handlers and is never mutated.
        unsafe impl Sync for Empty {}
        static EMPTY: Empty = Empty(NodeInteraction::EMPTY);
        self.interaction_opt().unwrap_or(&EMPTY.0)
    }

    #[inline]
    pub(crate) fn layout_policy(&self) -> &dyn crate::layout::LayoutPolicyDyn {
        self.extras
            .as_deref()
            .and_then(|extras| extras.layout_node.as_deref())
            .unwrap_or_else(|| self.layout_policy_input.as_policy())
    }

    #[inline]
    pub(crate) fn interaction_mut(&mut self) -> &mut NodeInteraction {
        self.extras_mut()
            .interaction
            .get_or_insert_with(|| Box::new(NodeInteraction::EMPTY))
    }

    #[inline]
    pub(crate) fn draw_node(&self) -> Option<&crate::layout::DrawModifierHandle> {
        self.extras
            .as_deref()
            .map(|extras| &extras.draw_node)
            .filter(|draw| draw.has_node())
    }

    #[inline]
    pub(crate) fn has_draw_node(&self) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|extras| extras.draw_node.has_node())
    }

    #[inline]
    pub(crate) fn popup(&self) -> Option<&crate::popup::PopupConfig> {
        self.extras
            .as_deref()
            .and_then(|extras| extras.popup.as_deref())
    }

    #[inline]
    pub(crate) fn has_popup(&self) -> bool {
        self.popup().is_some()
    }
}

pub(crate) struct NodeInteraction {
    pub(crate) pointer_preview_handlers: Vec<Box<PointerInputHandlerFn>>,
    pub(crate) pointer_handlers: Vec<Box<PointerInputHandlerFn>>,
    pub(crate) pointer_final_handlers: Vec<Box<PointerInputHandlerFn>>,
    pub(crate) keyboard_preview_handlers: Vec<Box<KeyboardInputHandlerFn>>,
    pub(crate) keyboard_handlers: Vec<Box<KeyboardInputHandlerFn>>,
    pub(crate) ime_preview_handlers: Vec<Box<ImeInputHandlerFn>>,
    pub(crate) ime_handlers: Vec<Box<ImeInputHandlerFn>>,
    pub(crate) focus_requester_bindings: Vec<FocusRequester>,
    pub(crate) focus_registration: Option<FocusRegistration>,
    pub(crate) focus_restorer_fallback: Option<FocusRequester>,
    pub(crate) focus_traversal_policy: Option<FocusTraversalPolicy>,
    pub(crate) focus_changed_handler: Option<FocusChangedHandler>,
    pub(crate) focus_event_handler: Option<FocusEventHandler>,
    pub(crate) focus_beyond_bounds_handler: Option<FocusBeyondBoundsHandler>,
    pub(crate) focus_reveal_handler: Option<FocusRevealHandler>,
    pub(crate) globally_positioned_handlers: Vec<GloballyPositionedHandler>,
}

impl NodeInteraction {
    const EMPTY: Self = Self {
        pointer_preview_handlers: Vec::new(),
        pointer_handlers: Vec::new(),
        pointer_final_handlers: Vec::new(),
        keyboard_preview_handlers: Vec::new(),
        keyboard_handlers: Vec::new(),
        ime_preview_handlers: Vec::new(),
        ime_handlers: Vec::new(),
        focus_requester_bindings: Vec::new(),
        focus_registration: None,
        focus_restorer_fallback: None,
        focus_traversal_policy: None,
        focus_changed_handler: None,
        focus_event_handler: None,
        focus_beyond_bounds_handler: None,
        focus_reveal_handler: None,
        globally_positioned_handlers: Vec::new(),
    };

    pub(super) fn has_pointer_handlers(&self) -> bool {
        !self.pointer_preview_handlers.is_empty()
            || !self.pointer_handlers.is_empty()
            || !self.pointer_final_handlers.is_empty()
    }

    pub(super) fn observes_input_geometry(&self) -> bool {
        self.has_pointer_handlers()
            || !self.keyboard_preview_handlers.is_empty()
            || !self.keyboard_handlers.is_empty()
            || !self.ime_preview_handlers.is_empty()
            || !self.ime_handlers.is_empty()
            || self.focus_registration.is_some()
    }
}

#[derive(Clone)]
pub(super) struct InputTransforms {
    pub(super) parent: crate::LocalToWindow,
    positions: Arc<[PxPosition]>,
}

impl InputTransforms {
    pub(super) fn get(&self, index: usize) -> Option<crate::LocalToWindow> {
        self.positions
            .get(index)
            .map(|position| self.parent.with_local_origin(*position))
    }
}

pub(crate) struct ComponentNodeMetaData {
    pub(super) prepared_layout: Option<super::PreparedLayoutMetadata>,
    pub(super) clip_regions: Option<Box<ClipRegions>>,
    pub(super) geometry_initialized: bool,
    pub(super) has_placement_reads: bool,
    pub(super) observes_geometry: bool,
    pub(super) observes_size: bool,
    pub(super) paint_dirty: bool,
    accessibility_written: bool,
    pub computed_data: Option<ComputedData>,
    pub draw_layout_layers: super::DrawLayoutLayers,
    pub draw_base_size: ComputedData,
    pub layout_cache_hit: bool,
    pub(super) measured_pass_epoch: u32,
    pub placement_order: Option<u32>,
    pub rel_position: Option<PxPosition>,
    pub base_abs_position: Option<PxPosition>,
    pub(super) input_transforms: Option<Box<InputTransforms>>,
    pub abs_position: Option<PxPosition>,
    pub(crate) fragment: RenderFragment,
    pub clips_children: bool,
    pub(crate) has_shape_clipping: bool,
    pub opacity: f32,
    pub(crate) accessibility_data: Option<Box<NodeAccessibility>>,
}

pub(crate) struct NodeAccessibility {
    pub semantics: Option<StoredSemantics>,
    pub action_handler: Option<AccessibilityActionHandler>,
}

#[derive(Default)]
pub(super) struct ClipRegions {
    local: Option<ClipRegion>,
    prepared: Option<ClipRegion>,
    event_clip_bounds: Option<crate::FloatRect>,
    child_clip_bounds: Option<crate::FloatRect>,
}

impl ClipRegions {
    #[inline]
    fn is_empty(&self) -> bool {
        self.local.is_none()
            && self.prepared.is_none()
            && self.event_clip_bounds.is_none()
            && self.child_clip_bounds.is_none()
    }
}

impl ComponentNodeMetaData {
    pub fn none() -> Self {
        Self {
            prepared_layout: None,
            clip_regions: None,
            geometry_initialized: false,
            has_placement_reads: false,
            observes_geometry: false,
            observes_size: false,
            paint_dirty: true,
            accessibility_written: false,
            computed_data: None,
            draw_layout_layers: super::DrawLayoutLayers::Empty,
            draw_base_size: ComputedData::ZERO,
            layout_cache_hit: false,
            measured_pass_epoch: 0,
            placement_order: None,
            rel_position: None,
            base_abs_position: None,
            input_transforms: None,
            abs_position: None,
            fragment: RenderFragment::default(),
            clips_children: false,
            has_shape_clipping: false,
            opacity: 1.0,
            accessibility_data: None,
        }
    }

    #[inline]
    pub(crate) fn local_to_window(&self) -> Option<crate::LocalToWindow> {
        self.abs_position?;
        self.prepared_layout
            .map(|prepared| prepared.local_to_window)
    }

    #[inline]
    pub(crate) fn accessibility(&self) -> Option<&StoredSemantics> {
        self.accessibility_data
            .as_deref()
            .and_then(|data| data.semantics.as_ref())
    }

    #[inline]
    pub(crate) fn accessibility_action_handler(&self) -> Option<&AccessibilityActionHandler> {
        self.accessibility_data
            .as_deref()
            .and_then(|data| data.action_handler.as_ref())
    }

    #[cfg(test)]
    pub(crate) fn set_accessibility_semantics(&mut self, node: Option<AccessibilityNode>) {
        match node {
            Some(node) => {
                let data = self.accessibility_data.get_or_insert_with(|| {
                    Box::new(NodeAccessibility {
                        semantics: None,
                        action_handler: None,
                    })
                });
                StoredSemantics::write(&mut data.semantics, node);
            }
            None => {
                if let Some(data) = self.accessibility_data.as_deref_mut() {
                    data.semantics = None;
                    if data.action_handler.is_none() {
                        self.accessibility_data = None;
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn set_accessibility_action_handler(
        &mut self,
        handler: Option<AccessibilityActionHandler>,
    ) {
        match handler {
            Some(handler) => {
                let data = self.accessibility_data.get_or_insert_with(|| {
                    Box::new(NodeAccessibility {
                        semantics: None,
                        action_handler: None,
                    })
                });
                data.action_handler = Some(handler);
            }
            None => {
                if let Some(data) = self.accessibility_data.as_deref_mut() {
                    data.action_handler = None;
                    if data.semantics.is_none() {
                        self.accessibility_data = None;
                    }
                }
            }
        }
    }

    pub(crate) fn set_accessibility(
        &mut self,
        node: Option<AccessibilityNode>,
        handler: Option<AccessibilityActionHandler>,
    ) {
        if node.is_none() && handler.is_none() {
            self.accessibility_data = None;
        } else {
            let data = self.accessibility_data.get_or_insert_with(|| {
                Box::new(NodeAccessibility {
                    semantics: None,
                    action_handler: None,
                })
            });
            if let Some(node) = node {
                StoredSemantics::write(&mut data.semantics, node);
            } else {
                data.semantics = None;
            }
            data.action_handler = handler;
        }
        self.accessibility_written = true;
    }

    pub(super) fn begin_accessibility_rebuild(&mut self) {
        self.accessibility_written = false;
        if let Some(data) = self.accessibility_data.as_deref_mut() {
            data.action_handler = None;
            if data.semantics.is_none() {
                self.accessibility_data = None;
            }
        }
    }

    pub(super) fn finish_accessibility_rebuild(&mut self) {
        if !self.accessibility_written {
            self.accessibility_data = None;
        }
    }

    pub fn fragment_mut(&mut self) -> &mut RenderFragment {
        &mut self.fragment
    }

    #[inline]
    pub(crate) fn event_clip_bounds(&self) -> Option<crate::FloatRect> {
        self.clip_regions.as_ref()?.event_clip_bounds
    }

    #[inline]
    pub(crate) fn set_event_clip_bounds(&mut self, bounds: Option<crate::FloatRect>) {
        if let Some(bounds) = bounds {
            self.clip_regions
                .get_or_insert_with(Box::default)
                .event_clip_bounds = Some(bounds);
        } else if let Some(regions) = &mut self.clip_regions {
            regions.event_clip_bounds = None;
            if regions.is_empty() {
                self.clip_regions = None;
            }
        }
    }

    #[inline]
    pub(crate) fn child_clip_bounds(&self) -> Option<crate::FloatRect> {
        self.clip_regions.as_ref()?.child_clip_bounds
    }

    #[inline]
    pub(crate) fn set_child_clip_bounds(&mut self, bounds: Option<crate::FloatRect>) {
        if let Some(bounds) = bounds {
            self.clip_regions
                .get_or_insert_with(Box::default)
                .child_clip_bounds = Some(bounds);
        } else if let Some(regions) = &mut self.clip_regions {
            regions.child_clip_bounds = None;
            if regions.is_empty() {
                self.clip_regions = None;
            }
        }
    }

    pub(crate) fn event_clip_rect(&self) -> Option<PxRect> {
        self.event_clip_bounds().map(crate::FloatRect::outward)
    }

    pub(super) fn set_input_transforms(
        &mut self,
        parent: crate::LocalToWindow,
        positions: Vec<PxPosition>,
    ) {
        if positions.is_empty() {
            self.input_transforms = None;
        } else if let Some(transforms) = &mut self.input_transforms {
            transforms.parent = parent;
            if transforms.positions.as_ref() != positions.as_slice() {
                transforms.positions = positions.into();
            }
        } else {
            self.input_transforms = Some(Box::new(InputTransforms {
                parent,
                positions: positions.into(),
            }));
        }
    }

    #[inline]
    pub(super) fn has_clip_regions(&self) -> bool {
        self.clip_regions
            .as_deref()
            .is_some_and(|regions| regions.local.is_some() || regions.prepared.is_some())
    }

    pub(crate) fn clip_region(&self) -> Option<&ClipRegion> {
        self.clip_regions.as_ref()?.local.as_ref()
    }

    pub(crate) fn set_clip_region(&mut self, region: Option<ClipRegion>) {
        if region.is_some() {
            self.clip_regions.get_or_insert_with(Box::default).local = region;
        } else if let Some(regions) = &mut self.clip_regions {
            regions.local = None;
            if regions.is_empty() {
                self.clip_regions = None;
            }
        }
    }

    pub(super) fn prepared_clip_region(&self) -> Option<&ClipRegion> {
        self.clip_regions.as_ref()?.prepared.as_ref()
    }

    pub(super) fn set_prepared_clip_region(&mut self, region: Option<ClipRegion>) {
        if let Some(regions) = &mut self.clip_regions {
            if regions.prepared != region {
                regions.prepared = region;
            }
            if regions.is_empty() {
                self.clip_regions = None;
            }
        }
    }
}

impl Default for ComponentNodeMetaData {
    fn default() -> Self {
        Self::none()
    }
}

pub(crate) fn sibling_index(id: NodeId, tree: &ComponentNodeTree) -> usize {
    tree[id].get().sibling_index.map_or_else(
        || id.preceding_siblings(tree).skip(1).count(),
        |index| index.get() as usize - 1,
    )
}

#[derive(Clone)]
pub(crate) enum LayoutChildren {
    Empty,
    One(NodeId),
    Shared(Arc<[NodeId]>),
}

impl LayoutChildren {
    pub(super) fn new(children: &[NodeId]) -> Self {
        match children {
            [] => Self::Empty,
            [child] => Self::One(*child),
            _ => Self::Shared(children.into()),
        }
    }
}

impl AsRef<[NodeId]> for LayoutChildren {
    fn as_ref(&self) -> &[NodeId] {
        self
    }
}

impl Deref for LayoutChildren {
    type Target = [NodeId];

    fn deref(&self) -> &[NodeId] {
        match self {
            Self::Empty => &[],
            Self::One(child) => std::slice::from_ref(child),
            Self::Shared(children) => children,
        }
    }
}

pub(crate) fn direct_layout_children(node_id: NodeId, tree: &ComponentNodeTree) -> LayoutChildren {
    if let Some(children) = tree
        .get(node_id)
        .and_then(|node| node.get().layout_children.as_ref())
    {
        return children.clone();
    }
    fn collect(node_id: NodeId, tree: &ComponentNodeTree, output: &mut SmallVec<[NodeId; 4]>) {
        let Some(node_ref) = tree.get(node_id) else {
            return;
        };
        if node_ref.get().has_popup() {
            return;
        }
        if node_ref.get().role == NodeRole::Layout {
            output.push(node_id);
            return;
        }

        for child_id in node_id.children(tree) {
            collect(child_id, tree, output);
        }
    }

    let mut children = SmallVec::new();
    for child_id in node_id.children(tree) {
        collect(child_id, tree, &mut children);
    }
    LayoutChildren::new(&children)
}

fn reset_frame_metadata(
    node_id: NodeId,
    component_node_metadatas: &mut ComponentNodeMetaDatas,
) -> Option<ComputedData> {
    let metadata = component_node_metadatas.entry_or_default(node_id);
    metadata.layout_cache_hit = false;
    metadata.computed_data.take()
}

pub(crate) type ComponentNodeTree = indextree::Arena<ComponentNode>;

#[derive(Default)]
pub(crate) struct ComponentNodeMetaDatas {
    nodes: DenseNodeMap<ComponentNodeMetaData>,
    #[cfg(feature = "profiling")]
    pub(super) profiling_dirty: rustc_hash::FxHashSet<NodeId>,
    pub(super) measure_pass_epoch: u32,
    pub(super) geometry_visits: u64,
    pub(super) pure_rigid_translation_root: Option<(NodeId, PxPosition)>,
    pub(super) geometry_dirty: DenseNodeSet,
    pub(super) geometry_dirty_children: super::node_map::DenseNodeMap<SmallVec<[NodeId; 8]>>,
    recycled_dirty_children_vecs: Vec<SmallVec<[NodeId; 8]>>,
    pub(super) geometry_routed: DenseNodeSet,
    pub(super) geometry_changed: DenseNodeSet,
    pub(super) size_changed: rustc_hash::FxHashSet<NodeId>,
    pub(super) paint_changed: DenseNodeSet,
    pub(super) placement_order_dirty: rustc_hash::FxHashSet<NodeId>,
    pub(crate) placement_order_changed: rustc_hash::FxHashSet<NodeId>,
    pub(super) paint_dirty_nodes: DenseNodeSet,
    pub(super) platform_view_nodes: rustc_hash::FxHashSet<NodeId>,
    pub(super) unplaced_layout_roots: rustc_hash::FxHashSet<NodeId>,
}

impl ComponentNodeMetaDatas {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear(&mut self) {
        self.nodes.clear();
        #[cfg(feature = "profiling")]
        self.profiling_dirty.clear();
        self.geometry_dirty.clear();
        self.geometry_changed.clear();
        self.pure_rigid_translation_root = None;
        self.size_changed.clear();
        self.paint_dirty_nodes.clear();
        self.paint_changed.clear();
        self.placement_order_dirty.clear();
        self.placement_order_changed.clear();
        self.platform_view_nodes.clear();
        self.unplaced_layout_roots.clear();
    }

    pub(crate) fn remove(&mut self, node_id: &NodeId) -> Option<ComponentNodeMetaData> {
        #[cfg(feature = "profiling")]
        self.profiling_dirty.remove(node_id);
        self.geometry_dirty.remove(node_id);
        self.geometry_changed.remove(node_id);
        self.size_changed.remove(node_id);
        self.paint_dirty_nodes.remove(node_id);
        self.paint_changed.remove(node_id);
        self.placement_order_dirty.remove(node_id);
        self.placement_order_changed.remove(node_id);
        self.platform_view_nodes.remove(node_id);
        if !self.unplaced_layout_roots.is_empty() {
            self.unplaced_layout_roots.remove(node_id);
        }
        self.nodes.remove(*node_id)
    }

    pub(crate) fn get(&self, node_id: &NodeId) -> Option<&ComponentNodeMetaData> {
        self.nodes.get(*node_id)
    }

    pub(crate) fn get_mut(&mut self, node_id: &NodeId) -> Option<&mut ComponentNodeMetaData> {
        self.nodes.get_mut(*node_id)
    }

    pub(super) fn advance_measure_pass(&mut self) {
        self.measure_pass_epoch = self.measure_pass_epoch.wrapping_add(1);
        if self.measure_pass_epoch == 0 {
            self.measure_pass_epoch = 1;
        }
    }

    pub(super) fn was_measured_this_pass(&self, node_id: NodeId) -> bool {
        self.measure_pass_epoch != 0
            && self
                .nodes
                .get(node_id)
                .is_some_and(|meta| meta.measured_pass_epoch == self.measure_pass_epoch)
    }

    #[inline]
    pub(super) fn take_dirty_children_vec(&mut self) -> SmallVec<[NodeId; 8]> {
        self.recycled_dirty_children_vecs.pop().unwrap_or_default()
    }

    #[inline]
    pub(super) fn recycle_dirty_children_vec(&mut self, list: SmallVec<[NodeId; 8]>) {
        if self.recycled_dirty_children_vecs.len() < 64 {
            self.recycled_dirty_children_vecs.push(list);
        }
    }

    pub(crate) fn entry_or_default(&mut self, node_id: NodeId) -> &mut ComponentNodeMetaData {
        if let Some(previous) = self.nodes.id_at_slot(node_id) {
            if previous == node_id {
                return self.nodes.get_mut(node_id).expect("occupied node slot");
            }
            self.remove(&previous);
        }
        self.geometry_dirty.insert(node_id);
        self.paint_dirty_nodes.insert(node_id);
        self.nodes.insert(node_id, ComponentNodeMetaData::default())
    }

    pub(crate) fn mark_geometry_dirty(&mut self, node_id: NodeId) {
        self.geometry_dirty.insert(node_id);
    }

    pub(crate) fn mark_paint_dirty(&mut self, node_id: NodeId) {
        self.paint_dirty_nodes.insert(node_id);
        if let Some(metadata) = self.get_mut(&node_id) {
            metadata.paint_dirty = true;
        }
    }
}

/// Errors returned when a layout node cannot be measured.
#[derive(Debug, Clone, PartialEq)]
pub enum MeasurementError {
    /// The requested node is absent from the component tree.
    NodeNotFoundInTree,
    /// The node has no associated layout metadata.
    NodeNotFoundInMeta,
    /// The node's measurement policy returned an error.
    MeasureFnFailed(String),
    /// Measuring a child node failed.
    ChildMeasurementFailed(NodeId),
}

/// Pass in which a pointer handler receives an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerEventPass {
    /// Runs from ancestors toward descendants.
    Initial,
    /// Runs from descendants toward ancestors.
    Main,
    /// Runs from ancestors toward descendants after the main pass.
    Final,
}

pub type PointerInputHandlerFn = dyn Fn(PointerInput);
pub type KeyboardInputHandlerFn = dyn Fn(KeyboardInput);
pub type ImeInputHandlerFn = dyn Fn(ImeInput);
pub type FocusChangedHandler = CallbackWith<FocusState>;
pub type FocusEventHandler = CallbackWith<FocusState>;
pub type FocusBeyondBoundsHandler = CallbackWith<FocusDirection, bool>;
pub type FocusRevealHandler = CallbackWith<FocusRevealRequest, bool>;
#[derive(Clone, Copy, PartialEq)]
pub enum GloballyPositionedHandler {
    Pixels(CallbackWith<PxRect>),
    Precise(CallbackWith<crate::FloatRect>),
    Transform(CallbackWith<crate::LocalToWindow>),
    Coordinates(CallbackWith<crate::LayoutCoordinates>),
    Visible(CallbackWith<Option<crate::FloatRect>>),
    InSpace(CallbackWith<crate::FloatRect>),
    Size(CallbackWith<PxSize>),
}

#[derive(Clone, Copy)]
pub(crate) struct GeometryObservation {
    pub rounded: PxRect,
    pub precise: crate::FloatRect,
    pub transform: crate::LocalToWindow,
    pub coordinates: crate::LayoutCoordinates,
    pub in_space: crate::FloatRect,
    pub visible: Option<crate::FloatRect>,
}

impl GloballyPositionedHandler {
    pub(crate) fn changed(self, previous: GeometryObservation, next: GeometryObservation) -> bool {
        match self {
            Self::Pixels(_) => previous.rounded != next.rounded,
            Self::Precise(_) => previous.precise != next.precise,
            Self::Transform(_) => previous.transform != next.transform,
            Self::Coordinates(_) => previous.coordinates != next.coordinates,
            Self::Visible(_) => previous.visible != next.visible,
            Self::InSpace(_) => previous.in_space != next.in_space,
            Self::Size(_) => previous.coordinates.local_size != next.coordinates.local_size,
        }
    }

    pub(crate) fn call(self, geometry: GeometryObservation) {
        match self {
            Self::Pixels(handler) => handler.call(geometry.rounded),
            Self::Precise(handler) => handler.call(geometry.precise),
            Self::Transform(handler) => handler.call(geometry.transform),
            Self::Coordinates(handler) => handler.call(geometry.coordinates),
            Self::Visible(handler) => handler.call(geometry.visible),
            Self::InSpace(handler) => handler.call(geometry.in_space),
            Self::Size(handler) => handler.call(geometry.coordinates.local_size),
        }
    }
}

/// Pointer events and geometry provided to a node's input handler.
pub struct PointerInput<'a> {
    pub(crate) node_id: indextree::NodeId,
    /// Transform from local coordinates to window coordinates.
    pub local_to_window: crate::LocalToWindow,
    /// Current dispatch pass.
    pub pass: PointerEventPass,
    /// Measured size of the node.
    pub computed_data: ComputedData,
    /// Pointer position in local coordinates, when available.
    pub cursor_position_rel: Option<PxPosition>,
    pub(crate) cursor_position_abs: &'a mut Option<PxPosition>,
    /// Pointer changes offered to this handler; may be empty during hover updates.
    pub pointer_changes: &'a mut Vec<PointerChange>,
    /// Keyboard modifiers held with the pointer event.
    pub key_modifiers: winit::keyboard::ModifiersState,
    pub(crate) ime_request: &'a mut Option<ImeRequest>,
    pub(crate) request_window_drag: &'a mut Option<WindowDragRequest>,
}

impl PointerInput<'_> {
    /// Converts a window-space vector to local coordinates.
    pub fn local_delta(&self, dx: f32, dy: f32) -> (f32, f32) {
        let delta = self
            .local_to_window
            .inverse_vector(PxPosition::from_f32_xy(dx, dy));
        (delta.x, delta.y)
    }

    /// Consumes all pointer changes except scroll events.
    pub fn consume_pointer_changes(&mut self) {
        for change in self.pointer_changes.iter_mut() {
            if matches!(change.content, CursorEventContent::Scroll(_)) {
                continue;
            }
            change.consume();
        }
    }

    /// Returns whether a pointer release remains unconsumed.
    pub fn has_unconsumed_release(&self) -> bool {
        self.pointer_changes.iter().any(|change| {
            !change.is_consumed() && matches!(change.content, CursorEventContent::Released(_))
        })
    }

    /// Returns the current pointer position in window coordinates.
    pub fn cursor_position_abs(&self) -> Option<PxPosition> {
        *self.cursor_position_abs
    }

    /// Stops non-scroll changes from propagating without consuming them.
    /// Descendant handlers can still observe changes blocked in the main pass during the final pass.
    pub fn block_cursor(&mut self) {
        for change in self.pointer_changes.iter() {
            if !matches!(change.content, CursorEventContent::Scroll(_)) {
                change.block_propagation(self.node_id, self.pass);
            }
        }
    }

    /// Equivalent to [`Self::block_cursor`].
    pub fn block_all(&mut self) {
        self.block_cursor();
    }

    /// Requests a window drag for the current pointer interaction.
    pub fn drag_window(&mut self) {
        *self.request_window_drag = Some(WindowDragRequest {
            #[cfg(target_os = "macos")]
            mouse_press: self.pointer_changes.iter().find_map(|change| {
                (change.pointer_id == crate::cursor::MOUSE_POINTER_ID
                    && matches!(
                        change.content,
                        CursorEventContent::Pressed(crate::cursor::PressKeyEventType::Left)
                    ))
                .then_some(change.timestamp)
            }),
        });
    }

    /// Opens a session for updating the active IME request.
    pub fn ime_session(&mut self) -> ImeSession<'_> {
        ImeSession {
            request: self.ime_request,
        }
    }
}

/// Keyboard events and measured node data provided to a node handler.
pub struct KeyboardInput<'a> {
    /// Measured size of the node.
    pub computed_data: ComputedData,
    /// Keyboard events offered to this handler.
    pub keyboard_events: &'a mut Vec<crate::KeyboardEvent>,
    /// Keyboard modifiers held with the events.
    pub key_modifiers: winit::keyboard::ModifiersState,
    /// Timestamp of the input event.
    pub timestamp: crate::time::Instant,
    pub(crate) ime_request: &'a mut Option<ImeRequest>,
}

impl KeyboardInput<'_> {
    /// Consumes all keyboard events in this input.
    pub fn block_keyboard(&mut self) {
        self.keyboard_events.clear();
    }

    /// Opens a session for updating the active IME request.
    pub fn ime_session(&mut self) -> ImeSession<'_> {
        ImeSession {
            request: self.ime_request,
        }
    }
}

/// IME events and measured node data provided to a node handler.
pub struct ImeInput<'a> {
    /// Measured size of the node.
    pub computed_data: ComputedData,
    /// IME events offered to this handler.
    pub ime_events: &'a mut Vec<winit::event::Ime>,
    pub(crate) ime_request: &'a mut Option<ImeRequest>,
}

impl ImeInput<'_> {
    /// Consumes all IME events in this input.
    pub fn block_ime(&mut self) {
        self.ime_events.clear();
    }

    /// Opens a session for updating the active IME request.
    pub fn ime_session(&mut self) -> ImeSession<'_> {
        ImeSession {
            request: self.ime_request,
        }
    }
}

#[derive(Default, Debug)]
pub(crate) struct WindowRequests {
    pub cursor_icon: CursorIcon,
    pub ime_request: Option<ImeRequest>,
    pub request_window_drag: Option<WindowDragRequest>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct WindowDragRequest {
    #[cfg(target_os = "macos")]
    pub mouse_press: Option<Instant>,
}

impl WindowRequests {
    pub(crate) fn settle(&mut self, mut next: Self) {
        next.request_window_drag = next.request_window_drag.or(self.request_window_drag);
        if let (Some(previous), Some(request)) = (&self.ime_request, &mut next.ime_request) {
            request.show_keyboard |=
                previous.show_keyboard && previous.client_id == request.client_id;
            if previous.client_id == request.client_id && previous.text_state == request.text_state
            {
                request.change_cause = previous.change_cause;
            }
        }
        *self = next;
    }
}

/// Updates or clears the IME request for the current frame.
pub struct ImeSession<'a> {
    request: &'a mut Option<ImeRequest>,
}

impl ImeSession<'_> {
    /// Replaces the current IME request.
    pub fn update(&mut self, mut request: ImeRequest) {
        request.show_keyboard |= self
            .request
            .as_ref()
            .is_some_and(|request| request.show_keyboard);
        *self.request = Some(request);
    }

    /// Replaces the IME request and asks the platform to show the keyboard.
    pub fn show(&mut self, mut request: ImeRequest) {
        request.show_keyboard = true;
        self.update(request);
    }

    /// Clears the current IME request.
    pub fn clear(&mut self) {
        *self.request = None;
    }
}

/// Virtual keyboard layout requested from the platform input method.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KeyboardType {
    /// General-purpose text keyboard.
    #[default]
    Text,
    /// ASCII-capable text keyboard without automatic script switching.
    Ascii,
    /// Unsigned integer numeric keypad.
    Number,
    /// Numeric keypad with decimal and sign keys.
    Decimal,
    /// Telephone keypad with digits and dialing symbols.
    Phone,
    /// Text keyboard optimized for email addresses.
    Email,
    /// Text keyboard optimized for URLs and domain names.
    Uri,
    /// Text keyboard for passwords and sensitive secrets.
    Password,
    /// Numeric keypad for PINs and numeric passcodes.
    NumberPassword,
}

/// Primary action button displayed on the virtual keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImeAction {
    /// Uses the editor's default behavior (submit for single-line, newline for multiline).
    #[default]
    Default,
    /// Leaves the return key as a plain newline or default key without a special action label.
    None,
    /// Displays a completion action such as "Done".
    Done,
    /// Displays a navigation action such as "Go".
    Go,
    /// Displays a "Search" action.
    Search,
    /// Displays a "Send" action.
    Send,
    /// Displays a "Next" action that advances focus to the next focusable target.
    Next,
    /// Displays a "Previous" action that moves focus to the previous focusable target.
    Previous,
}

/// Automatic capitalization policy requested from the virtual keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KeyboardCapitalization {
    /// Does not automatically capitalize characters.
    #[default]
    None,
    /// Capitalizes every character.
    Characters,
    /// Capitalizes the first character of each word.
    Words,
    /// Capitalizes the first character of each sentence.
    Sentences,
}

/// Text input area, selection, and options requested from the platform IME.
#[derive(Clone, Debug, PartialEq)]
pub struct ImeRequest {
    /// Size of the input area in local pixels.
    pub size: PxSize,
    /// Position of the input area in local pixels.
    pub local_position: PxPosition,
    /// Current text, selection, and composition state.
    pub text_state: winit::event::ImeTextState,
    /// Platform keyboard and input options.
    pub options: winit::window::ImeOptions,
    /// Requested virtual keyboard layout.
    pub keyboard_type: KeyboardType,
    /// Requested virtual keyboard primary action key.
    pub ime_action: ImeAction,
    /// Requested virtual keyboard auto-capitalization mode.
    pub capitalization: KeyboardCapitalization,
    /// Whether the input method may apply automatic spelling correction and suggestions.
    pub auto_correct: bool,
    /// Whether the input target accepts multi-line text.
    pub multiline: bool,
    pub(crate) change_cause: winit::event::ImeChangeCause,
    pub(crate) show_keyboard: bool,
    pub(crate) client_id: Option<crate::focus::FocusHandleId>,
    pub(crate) position: Option<PxPosition>,
}

impl ImeRequest {
    /// Creates a request for an input area of the given size.
    pub fn new(size: PxSize) -> Self {
        Self {
            size,
            local_position: PxPosition::ZERO,
            text_state: winit::event::ImeTextState::default(),
            options: winit::window::ImeOptions::default(),
            keyboard_type: KeyboardType::Text,
            ime_action: ImeAction::Default,
            capitalization: KeyboardCapitalization::None,
            auto_correct: true,
            multiline: false,
            change_cause: winit::event::ImeChangeCause::Other,
            show_keyboard: false,
            client_id: None,
            position: None,
        }
    }

    /// Sets the input area's local position.
    pub fn with_local_position(mut self, local_position: PxPosition) -> Self {
        self.local_position = local_position;
        self
    }

    /// Sets the text state. Use UTF-8 byte offsets for selection and composition.
    pub fn with_text_state(mut self, text_state: winit::event::ImeTextState) -> Self {
        self.text_state = text_state;
        self
    }

    /// Sets platform input options.
    pub fn with_options(mut self, options: winit::window::ImeOptions) -> Self {
        self.options = options;
        self
    }

    /// Sets the requested virtual keyboard layout.
    pub fn with_keyboard_type(mut self, keyboard_type: KeyboardType) -> Self {
        self.keyboard_type = keyboard_type;
        self
    }

    /// Sets the requested virtual keyboard action button.
    pub fn with_ime_action(mut self, ime_action: ImeAction) -> Self {
        self.ime_action = ime_action;
        self
    }

    /// Sets the requested virtual keyboard auto-capitalization policy.
    pub fn with_capitalization(mut self, capitalization: KeyboardCapitalization) -> Self {
        self.capitalization = capitalization;
        self
    }

    /// Sets whether automatic spelling correction and suggestions are enabled.
    pub fn with_auto_correct(mut self, auto_correct: bool) -> Self {
        self.auto_correct = auto_correct;
        self
    }

    /// Sets whether the input target accepts multi-line text.
    pub fn with_multiline(mut self, multiline: bool) -> Self {
        self.multiline = multiline;
        self
    }

    /// Returns the source cause associated with this published IME state update.
    pub fn change_cause(&self) -> winit::event::ImeChangeCause {
        self.change_cause
    }

    pub(crate) fn context_key(
        &self,
    ) -> (
        Option<crate::focus::FocusHandleId>,
        winit::window::ImeOptions,
        KeyboardType,
        ImeAction,
        KeyboardCapitalization,
        bool,
        bool,
    ) {
        (
            self.client_id,
            self.options,
            self.keyboard_type,
            self.ime_action,
            self.capitalization,
            self.auto_correct,
            self.multiline,
        )
    }
}

#[cfg(any(target_os = "ios", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IosImeTraits {
    pub keyboard_type: isize,
    pub return_key_type: isize,
    pub autocapitalization_type: isize,
    pub autocorrection_type: isize,
    pub spell_checking_type: isize,
    pub secure_text_entry: bool,
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn encode_android_ime_editor_info(request: &ImeRequest) -> (i32, i32, i32) {
    const TYPE_CLASS_TEXT: i32 = 0x0000_0001;
    const TYPE_CLASS_NUMBER: i32 = 0x0000_0002;
    const TYPE_CLASS_PHONE: i32 = 0x0000_0003;
    const TYPE_TEXT_VARIATION_URI: i32 = 0x0000_0010;
    const TYPE_TEXT_VARIATION_EMAIL_ADDRESS: i32 = 0x0000_0020;
    const TYPE_TEXT_VARIATION_PASSWORD: i32 = 0x0000_0080;
    const TYPE_NUMBER_VARIATION_PASSWORD: i32 = 0x0000_0010;
    const TYPE_NUMBER_FLAG_SIGNED: i32 = 0x0000_1000;
    const TYPE_NUMBER_FLAG_DECIMAL: i32 = 0x0000_2000;
    const TYPE_TEXT_FLAG_CAP_CHARACTERS: i32 = 0x0000_1000;
    const TYPE_TEXT_FLAG_CAP_WORDS: i32 = 0x0000_2000;
    const TYPE_TEXT_FLAG_CAP_SENTENCES: i32 = 0x0000_4000;
    const TYPE_TEXT_FLAG_AUTO_CORRECT: i32 = 0x0000_8000;
    const TYPE_TEXT_FLAG_MULTI_LINE: i32 = 0x0002_0000;
    const TYPE_TEXT_FLAG_NO_SUGGESTIONS: i32 = 0x0008_0000;

    const IME_ACTION_NONE: i32 = 0x0000_0001;
    const IME_ACTION_GO: i32 = 0x0000_0002;
    const IME_ACTION_SEARCH: i32 = 0x0000_0003;
    const IME_ACTION_SEND: i32 = 0x0000_0004;
    const IME_ACTION_NEXT: i32 = 0x0000_0005;
    const IME_ACTION_DONE: i32 = 0x0000_0006;
    const IME_ACTION_PREVIOUS: i32 = 0x0000_0007;

    const IME_FLAG_NO_PERSONALIZED_LEARNING: i32 = 0x0100_0000;
    const IME_FLAG_NO_FULLSCREEN: i32 = 0x0200_0000;
    const IME_FLAG_NO_ENTER_ACTION: i32 = 0x4000_0000;
    const IME_FLAG_FORCE_ASCII: i32 = 0x8000_0000u32 as i32;

    let is_secure_purpose = request.options.purpose == winit::window::ImePurpose::Password;
    let is_terminal = request.options.purpose == winit::window::ImePurpose::Terminal;
    let is_multiline = request.multiline
        || (request.ime_action == ImeAction::Default
            && request.options.action == winit::event::ImeAction::Newline);

    let action_id = match request.ime_action {
        ImeAction::Default => match request.options.action {
            winit::event::ImeAction::Newline => IME_ACTION_NONE,
            winit::event::ImeAction::Submit => IME_ACTION_DONE,
            winit::event::ImeAction::Next => IME_ACTION_NEXT,
            winit::event::ImeAction::Previous => IME_ACTION_PREVIOUS,
        },
        ImeAction::None => IME_ACTION_NONE,
        ImeAction::Done => IME_ACTION_DONE,
        ImeAction::Go => IME_ACTION_GO,
        ImeAction::Search => IME_ACTION_SEARCH,
        ImeAction::Send => IME_ACTION_SEND,
        ImeAction::Next => IME_ACTION_NEXT,
        ImeAction::Previous => IME_ACTION_PREVIOUS,
    };

    let mut ime_options = IME_FLAG_NO_FULLSCREEN | action_id;
    let input_type = match request.keyboard_type {
        KeyboardType::Number if is_secure_purpose => {
            ime_options |= IME_FLAG_NO_PERSONALIZED_LEARNING;
            TYPE_CLASS_NUMBER | TYPE_NUMBER_VARIATION_PASSWORD
        }
        KeyboardType::Number => TYPE_CLASS_NUMBER,
        KeyboardType::NumberPassword => {
            ime_options |= IME_FLAG_NO_PERSONALIZED_LEARNING;
            TYPE_CLASS_NUMBER | TYPE_NUMBER_VARIATION_PASSWORD
        }
        KeyboardType::Decimal => {
            TYPE_CLASS_NUMBER | TYPE_NUMBER_FLAG_DECIMAL | TYPE_NUMBER_FLAG_SIGNED
        }
        KeyboardType::Phone => TYPE_CLASS_PHONE,
        KeyboardType::Password => {
            ime_options |= IME_FLAG_NO_PERSONALIZED_LEARNING;
            TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_PASSWORD | TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
        text_kind => {
            if is_secure_purpose {
                ime_options |= IME_FLAG_NO_PERSONALIZED_LEARNING;
                TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_PASSWORD | TYPE_TEXT_FLAG_NO_SUGGESTIONS
            } else {
                let mut bits = match text_kind {
                    KeyboardType::Email => TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
                    KeyboardType::Uri => TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_URI,
                    KeyboardType::Ascii => {
                        ime_options |= IME_FLAG_FORCE_ASCII;
                        TYPE_CLASS_TEXT
                    }
                    _ => TYPE_CLASS_TEXT,
                };
                match request.capitalization {
                    KeyboardCapitalization::None => {}
                    KeyboardCapitalization::Characters => bits |= TYPE_TEXT_FLAG_CAP_CHARACTERS,
                    KeyboardCapitalization::Words => bits |= TYPE_TEXT_FLAG_CAP_WORDS,
                    KeyboardCapitalization::Sentences => bits |= TYPE_TEXT_FLAG_CAP_SENTENCES,
                }
                if !is_terminal && request.auto_correct {
                    bits |= TYPE_TEXT_FLAG_AUTO_CORRECT;
                } else {
                    bits |= TYPE_TEXT_FLAG_NO_SUGGESTIONS;
                }
                if is_multiline {
                    bits |= TYPE_TEXT_FLAG_MULTI_LINE;
                    if action_id == IME_ACTION_NONE {
                        ime_options |= IME_FLAG_NO_ENTER_ACTION;
                    }
                }
                bits
            }
        }
    };

    (input_type, action_id, ime_options)
}

#[cfg(any(target_os = "ios", test))]
pub(crate) fn encode_ios_ime_traits(request: &ImeRequest) -> IosImeTraits {
    const UI_KEYBOARD_TYPE_DEFAULT: isize = 0;
    const UI_KEYBOARD_TYPE_ASCII_CAPABLE: isize = 1;
    const UI_KEYBOARD_TYPE_URL: isize = 3;
    const UI_KEYBOARD_TYPE_NUMBER_PAD: isize = 4;
    const UI_KEYBOARD_TYPE_PHONE_PAD: isize = 5;
    const UI_KEYBOARD_TYPE_EMAIL_ADDRESS: isize = 7;
    const UI_KEYBOARD_TYPE_DECIMAL_PAD: isize = 8;

    const UI_RETURN_KEY_DEFAULT: isize = 0;
    const UI_RETURN_KEY_GO: isize = 1;
    const UI_RETURN_KEY_NEXT: isize = 4;
    const UI_RETURN_KEY_SEARCH: isize = 6;
    const UI_RETURN_KEY_SEND: isize = 7;
    const UI_RETURN_KEY_DONE: isize = 9;

    const UI_TEXT_AUTOCAP_NONE: isize = 0;
    const UI_TEXT_AUTOCAP_WORDS: isize = 1;
    const UI_TEXT_AUTOCAP_SENTENCES: isize = 2;
    const UI_TEXT_AUTOCAP_ALL_CHARACTERS: isize = 3;

    const UI_TEXT_AUTOCORRECTION_DEFAULT: isize = 0;
    const UI_TEXT_AUTOCORRECTION_NO: isize = 1;

    const UI_TEXT_SPELL_CHECKING_DEFAULT: isize = 0;
    const UI_TEXT_SPELL_CHECKING_NO: isize = 1;

    let secure_text_entry = request.options.purpose == winit::window::ImePurpose::Password
        || matches!(
            request.keyboard_type,
            KeyboardType::Password | KeyboardType::NumberPassword
        );
    let is_terminal = request.options.purpose == winit::window::ImePurpose::Terminal;

    let keyboard_type = match request.keyboard_type {
        KeyboardType::Text | KeyboardType::Password => UI_KEYBOARD_TYPE_DEFAULT,
        KeyboardType::Ascii => UI_KEYBOARD_TYPE_ASCII_CAPABLE,
        KeyboardType::Number | KeyboardType::NumberPassword => UI_KEYBOARD_TYPE_NUMBER_PAD,
        KeyboardType::Decimal => UI_KEYBOARD_TYPE_DECIMAL_PAD,
        KeyboardType::Phone => UI_KEYBOARD_TYPE_PHONE_PAD,
        KeyboardType::Email => UI_KEYBOARD_TYPE_EMAIL_ADDRESS,
        KeyboardType::Uri => UI_KEYBOARD_TYPE_URL,
    };

    let return_key_type = match request.ime_action {
        ImeAction::Default => match request.options.action {
            winit::event::ImeAction::Newline | winit::event::ImeAction::Previous => {
                UI_RETURN_KEY_DEFAULT
            }
            winit::event::ImeAction::Submit => UI_RETURN_KEY_DONE,
            winit::event::ImeAction::Next => UI_RETURN_KEY_NEXT,
        },
        ImeAction::None | ImeAction::Previous => UI_RETURN_KEY_DEFAULT,
        ImeAction::Done => UI_RETURN_KEY_DONE,
        ImeAction::Go => UI_RETURN_KEY_GO,
        ImeAction::Search => UI_RETURN_KEY_SEARCH,
        ImeAction::Send => UI_RETURN_KEY_SEND,
        ImeAction::Next => UI_RETURN_KEY_NEXT,
    };

    let autocapitalization_type = if secure_text_entry
        || !matches!(
            request.keyboard_type,
            KeyboardType::Text | KeyboardType::Ascii
        ) {
        UI_TEXT_AUTOCAP_NONE
    } else {
        match request.capitalization {
            KeyboardCapitalization::None => UI_TEXT_AUTOCAP_NONE,
            KeyboardCapitalization::Words => UI_TEXT_AUTOCAP_WORDS,
            KeyboardCapitalization::Sentences => UI_TEXT_AUTOCAP_SENTENCES,
            KeyboardCapitalization::Characters => UI_TEXT_AUTOCAP_ALL_CHARACTERS,
        }
    };

    let allow_correction = !secure_text_entry && !is_terminal && request.auto_correct;
    let autocorrection_type = if allow_correction {
        UI_TEXT_AUTOCORRECTION_DEFAULT
    } else {
        UI_TEXT_AUTOCORRECTION_NO
    };
    let spell_checking_type = if allow_correction {
        UI_TEXT_SPELL_CHECKING_DEFAULT
    } else {
        UI_TEXT_SPELL_CHECKING_NO
    };

    IosImeTraits {
        keyboard_type,
        return_key_type,
        autocapitalization_type,
        autocorrection_type,
        spell_checking_type,
        secure_text_entry,
    }
}

fn apply_layout_placements(
    placements: &[(u64, PxPosition)],
    tree: &ComponentNodeTree,
    children: &[NodeId],
    component_node_metadatas: &mut ComponentNodeMetaDatas,
) {
    if placements.len() == children.len()
        && placements
            .iter()
            .zip(children.iter())
            .all(|(&(key, _), &child_id)| {
                tree.get(child_id)
                    .is_some_and(|child| child.get().instance_key == key)
            })
    {
        for (order, (&(_, position), &child_id)) in
            placements.iter().zip(children.iter()).enumerate()
        {
            place_node(child_id, position, order as u32, component_node_metadatas);
        }
        return;
    }
    if placements.len() <= 4 {
        for &child_id in children {
            let placement = tree.get(child_id).and_then(|child| {
                let key = child.get().instance_key;
                placements
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(_, (k, _))| *k == key)
                    .map(|(order, (_, pos))| (*pos, order as u64))
            });
            if let Some((position, order)) = placement {
                place_node(child_id, position, order as u32, component_node_metadatas);
                continue;
            }
            let metadata = component_node_metadatas.entry_or_default(child_id);
            let changed = metadata.rel_position.is_some();
            metadata.rel_position = None;
            metadata.placement_order = None;
            if changed {
                component_node_metadatas.mark_geometry_dirty(child_id);
            }
        }
        return;
    }
    let positions: rustc_hash::FxHashMap<_, _> = placements
        .iter()
        .enumerate()
        .map(|(order, (key, position))| (*key, (*position, order as u64)))
        .collect();
    for child_id in children {
        let placement = tree
            .get(*child_id)
            .and_then(|child| positions.get(&child.get().instance_key))
            .copied();
        if let Some((position, order)) = placement {
            place_node(*child_id, position, order as u32, component_node_metadatas);
            continue;
        }
        let metadata = component_node_metadatas.entry_or_default(*child_id);
        let changed = metadata.rel_position.is_some();
        metadata.rel_position = None;
        metadata.placement_order = None;
        if changed {
            component_node_metadatas.mark_geometry_dirty(*child_id);
        }
    }
}

#[derive(Clone, Default)]
pub(super) enum CachedLayoutChildren {
    #[default]
    Empty,
    Inline(SmallVec<[(u64, ChildMeasure); 2]>),
    Wide(Box<CachedLayoutChildList>),
}

#[derive(Clone)]
pub(super) struct CachedLayoutChildList {
    entries: Vec<(u64, ChildMeasure)>,
    indices: rustc_hash::FxHashMap<u64, usize>,
}

impl CachedLayoutChildren {
    fn new(entries: SmallVec<[(u64, ChildMeasure); 4]>) -> Self {
        if entries.is_empty() {
            return Self::Empty;
        }
        if entries.len() <= 2 {
            let mut inline = SmallVec::new();
            inline.extend(entries);
            return Self::Inline(inline);
        }
        let indices = if entries.len() <= 4 {
            rustc_hash::FxHashMap::default()
        } else {
            entries
                .iter()
                .enumerate()
                .map(|(index, &(key, _))| (key, index))
                .collect()
        };
        Self::Wide(Box::new(CachedLayoutChildList {
            entries: entries.into_vec(),
            indices,
        }))
    }

    pub(super) fn entries(&self) -> &[(u64, ChildMeasure)] {
        match self {
            Self::Empty => &[],
            Self::Inline(entries) => entries.as_slice(),
            Self::Wide(list) => &list.entries,
        }
    }

    pub(super) fn update_child_size(&mut self, index: usize, size: ComputedData) {
        match self {
            Self::Empty => {}
            Self::Inline(entries) => {
                if let Some((_, child)) = entries.get_mut(index) {
                    child.size = size;
                }
            }
            Self::Wide(list) => {
                if let Some((_, child)) = list.entries.get_mut(index) {
                    child.size = size;
                }
            }
        }
    }

    pub(super) fn matches_measured(
        &self,
        layout_children: &[NodeId],
        tree: &ComponentNodeTree,
        measured: &crate::layout::MeasuredChildren,
    ) -> bool {
        let entries = self.entries();
        if entries.len() != layout_children.len() {
            return false;
        }
        for (idx, (slot, &child_id)) in entries.iter().zip(layout_children.iter()).enumerate() {
            if slot.0 != tree[child_id].get().instance_key {
                return false;
            }
            let Some(measurement) = measured.get_at_index(idx, &child_id) else {
                return false;
            };
            if !measurement.consistent || slot.1 != *measurement {
                return false;
            }
        }
        true
    }

    pub(super) fn try_update_in_place(
        &mut self,
        layout_children: &[NodeId],
        tree: &ComponentNodeTree,
        measured: &crate::layout::MeasuredChildren,
    ) -> Option<bool> {
        let entries: &mut [(u64, ChildMeasure)] = match self {
            Self::Empty => {
                return Some(layout_children.is_empty());
            }
            Self::Inline(entries) => {
                if entries.len() != layout_children.len() {
                    return Some(false);
                }
                entries.as_mut_slice()
            }
            Self::Wide(list) => {
                if list.entries.len() != layout_children.len() {
                    return Some(false);
                }
                &mut list.entries
            }
        };
        for (idx, (slot, &child_id)) in entries.iter().zip(layout_children.iter()).enumerate() {
            let key = tree[child_id].get().instance_key;
            if slot.0 != key {
                return Some(false);
            }
            let measurement = measured.get_at_index(idx, &child_id)?;
            if !measurement.consistent {
                return None;
            }
        }
        for (idx, (slot, &child_id)) in entries.iter_mut().zip(layout_children.iter()).enumerate() {
            if let Some(measurement) = measured.get_at_index(idx, &child_id) {
                slot.1 = *measurement;
            }
        }
        Some(true)
    }

    fn index_of(&self, key: u64) -> Option<usize> {
        match self {
            Self::Empty => None,
            Self::Inline(entries) => entries.iter().position(|&(entry, _)| entry == key),
            Self::Wide(list) => {
                if list.indices.is_empty() {
                    list.entries.iter().position(|&(entry, _)| entry == key)
                } else {
                    list.indices.get(&key).copied()
                }
            }
        }
    }
}

#[derive(Clone)]
struct MeasuredNodeLayout {
    size: ComputedData,
    placements: Vec<(u64, PxPosition)>,
    base_placements: Vec<(u64, PxPosition)>,
    measured_children: crate::layout::MeasuredChildren,
    intrinsic_dependencies: bool,
    draw_layout: NodeDrawLayout,
}

struct MeasureLayoutContext<'a, 'ctx> {
    tree: &'a ComponentNodeTree,
    children: &'a [NodeId],
    layout_ctx: Option<&'a LayoutContext<'ctx>>,
}

fn measure_base_layout(
    policy: &dyn crate::layout::LayoutPolicyDyn,
    layout_ctx: &MeasureLayoutContext<'_, '_>,
    metadatas: &mut ComponentNodeMetaDatas,
    constraint: &Constraint,
) -> Result<MeasuredNodeLayout, MeasurementError> {
    let mut input = LayoutInput::new(
        layout_ctx.tree,
        ParentConstraint::new(constraint),
        layout_ctx.children,
        layout_ctx.layout_ctx,
    );
    let layout_result = {
        let mut scope = input.measure_scope(metadatas);
        policy.measure_dyn(&mut scope)?
    };
    Ok(MeasuredNodeLayout {
        size: layout_result.size,
        base_placements: Vec::new(),
        placements: layout_result.placements,
        intrinsic_dependencies: input.has_intrinsic_dependencies(),
        measured_children: input.take_measured_children(),
        draw_layout: NodeDrawLayout {
            layers: super::DrawLayoutLayers::Empty,
            base_constraint: *constraint,
            base_size: layout_result.size,
        },
    })
}

type LeafMeasureResult = (ComputedData, Constraint, ComputedData);
type LeafMeasureNext<'a> = dyn FnMut(
        &Constraint,
        &mut SmallVec<[Option<DrawLayoutBounds>; 4]>,
    ) -> Result<LeafMeasureResult, MeasurementError>
    + 'a;
type NodeMeasureNext<'a> = dyn FnMut(
        &Constraint,
        &mut SmallVec<[Option<DrawLayoutBounds>; 4]>,
    ) -> Result<MeasuredNodeLayout, MeasurementError>
    + 'a;

fn measure_leaf_with_layout_modifiers_inner(
    modifiers: &[&dyn LayoutModifier],
    layout_ctx: &MeasureLayoutContext<'_, '_>,
    constraint: &Constraint,
    base: &mut dyn FnMut(&Constraint) -> Result<LeafMeasureResult, MeasurementError>,
    layers: &mut SmallVec<[Option<DrawLayoutBounds>; 4]>,
) -> Result<LeafMeasureResult, MeasurementError> {
    if modifiers.is_empty() {
        return base(constraint);
    }

    struct LeafModifierChildRunner<'b> {
        next: &'b mut LeafMeasureNext<'b>,
        layers: &'b mut SmallVec<[Option<DrawLayoutBounds>; 4]>,
        tail_start: usize,
        last: Option<LeafMeasureResult>,
        position: Option<PxPosition>,
    }

    impl LayoutModifierChild for LeafModifierChildRunner<'_> {
        fn measure(&mut self, constraint: &Constraint) -> Result<ComputedData, MeasurementError> {
            self.layers.truncate(self.tail_start);
            let measured = (self.next)(constraint, self.layers)?;
            let size = measured.0;
            self.last = Some(measured);
            self.position = None;
            Ok(size)
        }

        fn place(&mut self, position: PxPosition) {
            debug_assert!(
                self.last.is_some(),
                "layout modifier child must be measured before placement"
            );
            self.position = Some(position);
        }
    }

    let head = &modifiers[0];
    let tail = &modifiers[1..];
    let slot_index = layers.len();
    layers.push(None);
    let tail_start = layers.len();
    let mut next = |next_constraint: &Constraint,
                    tail_layers: &mut SmallVec<[Option<DrawLayoutBounds>; 4]>| {
        measure_leaf_with_layout_modifiers_inner(
            tail,
            layout_ctx,
            next_constraint,
            base,
            tail_layers,
        )
    };
    let input = LayoutInput::new(
        layout_ctx.tree,
        ParentConstraint::new(constraint),
        layout_ctx.children,
        layout_ctx.layout_ctx,
    );
    let modifier_input = LayoutModifierInput {
        layout_input: &input,
    };
    let mut child = LeafModifierChildRunner {
        next: &mut next,
        layers,
        tail_start,
        last: None,
        position: None,
    };
    let size = head.measure(&modifier_input, &mut child)?.size;
    let LeafModifierChildRunner { last, position, .. } = child;
    let bounds = position
        .zip(last)
        .map(|(position, (child_size, _, _))| DrawLayoutBounds {
            position,
            size: child_size,
        });
    if !tail.is_empty() {
        if let Some(pos) = position {
            if pos != PxPosition::ZERO {
                for layer in &mut layers[tail_start..] {
                    if let Some(layer) = layer.as_mut() {
                        layer.position = layer.position + pos;
                    }
                }
            }
        } else {
            for layer in &mut layers[tail_start..] {
                *layer = None;
            }
        }
    }
    layers[slot_index] = bounds;
    let (base_constraint, base_size) = last
        .map(|(_, c, s)| (c, s))
        .unwrap_or_else(|| (*constraint, ComputedData::ZERO));
    Ok((size, base_constraint, base_size))
}

fn measure_with_layout_modifiers(
    modifiers: &[&dyn LayoutModifier],
    layout_ctx: &MeasureLayoutContext<'_, '_>,
    constraint: &Constraint,
    previous_layers: Option<&super::DrawLayoutLayers>,
    base: &mut dyn FnMut(&Constraint) -> Result<MeasuredNodeLayout, MeasurementError>,
) -> Result<MeasuredNodeLayout, MeasurementError> {
    if modifiers.is_empty() {
        return base(constraint);
    }
    let mut layers = SmallVec::<[Option<DrawLayoutBounds>; 4]>::new();
    let mut measured =
        measure_with_layout_modifiers_inner(modifiers, layout_ctx, constraint, base, &mut layers)?;
    measured.draw_layout.layers =
        super::DrawLayoutLayers::from_slice(layers.as_slice(), previous_layers);
    Ok(measured)
}

fn measure_with_layout_modifiers_inner(
    modifiers: &[&dyn LayoutModifier],
    layout_ctx: &MeasureLayoutContext<'_, '_>,
    constraint: &Constraint,
    base: &mut dyn FnMut(&Constraint) -> Result<MeasuredNodeLayout, MeasurementError>,
    layers: &mut SmallVec<[Option<DrawLayoutBounds>; 4]>,
) -> Result<MeasuredNodeLayout, MeasurementError> {
    if modifiers.is_empty() {
        return base(constraint);
    }

    struct ModifierChildRunner<'a, 'b> {
        next: &'b mut NodeMeasureNext<'b>,
        layers: &'b mut SmallVec<[Option<DrawLayoutBounds>; 4]>,
        tail_start: usize,
        last: Option<MeasuredNodeLayout>,
        placements: Vec<(u64, PxPosition)>,
        position: Option<PxPosition>,
        place_count: usize,
        _marker: std::marker::PhantomData<&'a ()>,
    }

    impl LayoutModifierChild for ModifierChildRunner<'_, '_> {
        fn measure(&mut self, constraint: &Constraint) -> Result<ComputedData, MeasurementError> {
            self.layers.truncate(self.tail_start);
            let measured = (self.next)(constraint, self.layers)?;
            let size = measured.size;
            self.last = Some(measured);
            self.placements.clear();
            self.position = None;
            self.place_count = 0;
            Ok(size)
        }

        fn place(&mut self, position: PxPosition) {
            let measured = self
                .last
                .as_ref()
                .expect("layout modifier child must be measured before placement");
            if self.place_count == 0 {
                self.position = Some(position);
                self.place_count = 1;
            } else {
                if self.place_count == 1
                    && let Some(first_position) = self.position
                {
                    self.placements.reserve(measured.placements.len() * 2);
                    for &(instance_key, child_position) in &measured.placements {
                        self.placements
                            .push((instance_key, first_position + child_position));
                    }
                }
                self.position = Some(position);
                self.place_count += 1;
                for &(instance_key, child_position) in &measured.placements {
                    self.placements
                        .push((instance_key, position + child_position));
                }
            }
        }
    }

    let head = &modifiers[0];
    let tail = &modifiers[1..];
    let slot_index = layers.len();
    layers.push(None);
    let tail_start = layers.len();
    let mut next = |next_constraint: &Constraint,
                    tail_layers: &mut SmallVec<[Option<DrawLayoutBounds>; 4]>| {
        measure_with_layout_modifiers_inner(tail, layout_ctx, next_constraint, base, tail_layers)
    };
    let mut input = LayoutInput::new(
        layout_ctx.tree,
        ParentConstraint::new(constraint),
        layout_ctx.children,
        layout_ctx.layout_ctx,
    );
    let modifier_input = LayoutModifierInput {
        layout_input: &input,
    };
    let mut child = ModifierChildRunner {
        next: &mut next,
        layers,
        tail_start,
        last: None,
        placements: Vec::new(),
        position: None,
        place_count: 0,
        _marker: std::marker::PhantomData,
    };
    let size = head.measure(&modifier_input, &mut child)?.size;
    let ModifierChildRunner {
        last,
        mut placements,
        position,
        place_count,
        ..
    } = child;
    let bounds = position
        .zip(last.as_ref())
        .map(|(position, measured)| DrawLayoutBounds {
            position,
            size: measured.size,
        });
    for layer in &mut layers[tail_start..] {
        *layer = layer.zip(position).map(|(mut layer, position)| {
            layer.position = layer.position + position;
            layer
        });
    }
    layers[slot_index] = bounds;
    let (draw_layout, base_placements, child_intrinsic, child_measured_children) = match last {
        Some(mut measured) => {
            if place_count == 1
                && let Some(offset) = position
            {
                if offset != PxPosition::ZERO {
                    if measured.base_placements.is_empty() && !measured.placements.is_empty() {
                        measured.base_placements = measured.placements.clone();
                    }
                    for (_, child_position) in &mut measured.placements {
                        *child_position = offset + *child_position;
                    }
                }
                placements = measured.placements;
            } else if measured.base_placements.is_empty() && !measured.placements.is_empty() {
                measured.base_placements = measured.placements;
            }
            (
                measured.draw_layout,
                measured.base_placements,
                measured.intrinsic_dependencies,
                Some(measured.measured_children),
            )
        }
        None => (NodeDrawLayout::default(), Vec::new(), false, None),
    };
    let has_own_intrinsic = input.has_intrinsic_dependencies();
    let mut own_measured = input.take_measured_children();
    let measured_children = match child_measured_children {
        Some(child_map) if own_measured.is_empty() => child_map,
        Some(child_map) => {
            own_measured.extend_from(child_map);
            own_measured
        }
        None => own_measured,
    };
    Ok(MeasuredNodeLayout {
        size,
        placements,
        base_placements,
        intrinsic_dependencies: has_own_intrinsic || child_intrinsic,
        measured_children,
        draw_layout,
    })
}

fn relayout_base_layout(
    policy: &dyn crate::layout::LayoutPolicyDyn,
    modifiers: &[&dyn LayoutModifier],
    layout_ctx: &MeasureLayoutContext<'_, '_>,
    entry: &LayoutSnapshotEntry,
    parent_constraint: &Constraint,
    update_placements: bool,
) -> Option<MeasuredNodeLayout> {
    let _phase = push_phase(RuntimePhase::Place);
    let children = layout_ctx.children;
    let child_entries = entry.child_entries();
    if child_entries.len() != children.len() {
        return None;
    }

    let scope = PlacementScope::new(
        layout_ctx.tree,
        ParentConstraint::new(&entry.draw_layout.base_constraint),
        children,
        child_entries,
        entry.draw_layout.base_size,
    );
    let placements = if update_placements {
        policy
            .place_dyn(&scope, &PlacementResult::new())?
            .into_placements()
    } else {
        if entry.base_placements().is_empty() {
            entry.placements().to_vec()
        } else {
            entry.base_placements().to_vec()
        }
    };
    if modifiers.is_empty() {
        if *parent_constraint != entry.draw_layout.base_constraint {
            return None;
        }
        return Some(MeasuredNodeLayout {
            size: entry.draw_layout.base_size,
            base_placements: Vec::new(),
            placements,
            measured_children: crate::layout::MeasuredChildren::Empty,
            intrinsic_dependencies: entry.intrinsic_dependencies,
            draw_layout: NodeDrawLayout {
                layers: super::DrawLayoutLayers::Empty,
                base_constraint: entry.draw_layout.base_constraint,
                base_size: entry.draw_layout.base_size,
            },
        });
    }
    let base_layout = MeasuredNodeLayout {
        size: entry.draw_layout.base_size,
        base_placements: Vec::new(),
        placements,
        measured_children: crate::layout::MeasuredChildren::Empty,
        intrinsic_dependencies: entry.intrinsic_dependencies,
        draw_layout: NodeDrawLayout {
            layers: super::DrawLayoutLayers::Empty,
            base_constraint: entry.draw_layout.base_constraint,
            base_size: entry.draw_layout.base_size,
        },
    };
    // Replay only the wrappers so their content bounds stay synchronized with
    // placement changes without measuring the policy or its child subtree.
    let mut base = |constraint: &Constraint| {
        if *constraint != entry.draw_layout.base_constraint {
            return Err(MeasurementError::MeasureFnFailed(
                "cached content constraints changed".into(),
            ));
        }
        Ok(base_layout.clone())
    };
    let measured = measure_with_layout_modifiers(
        modifiers,
        layout_ctx,
        parent_constraint,
        Some(&entry.draw_layout.layers),
        &mut base,
    )
    .ok()?;
    (measured.size == entry.size).then_some(measured)
}

fn save_measured_snapshot(
    instance_key: u64,
    constraint: &Constraint,
    layout: &MeasureLayoutContext<'_, '_>,
    measured: MeasuredNodeLayout,
) {
    let Some(layout_ctx) = layout.layout_ctx else {
        return;
    };
    let consumed_insets = layout_ctx.consumed_insets.get();
    let mut measured = measured;
    {
        match layout_ctx.try_update_snapshot_in_place(
            instance_key,
            *constraint,
            consumed_insets,
            layout.children,
            layout.tree,
            &measured.measured_children,
            measured.size,
            &mut measured.placements,
            &mut measured.base_placements,
            measured.intrinsic_dependencies,
            &mut measured.draw_layout,
        ) {
            super::SnapshotUpdateResult::Unchanged => {
                crate::layout::recycle_placements(measured.placements);
                crate::layout::recycle_placements(measured.base_placements);
                return;
            }
            super::SnapshotUpdateResult::Updated => {
                crate::layout::recycle_placements(measured.placements);
                crate::layout::recycle_placements(measured.base_placements);
                layout_ctx.inc_cache_store_count();
                return;
            }
            super::SnapshotUpdateResult::NonCacheable => {
                crate::layout::recycle_placements(measured.placements);
                crate::layout::recycle_placements(measured.base_placements);
                layout_ctx.remove_snapshot(instance_key);
                layout_ctx.inc_cache_drop_non_cacheable_count();
                return;
            }
            super::SnapshotUpdateResult::FallbackInsert => {}
        }
    }
    let collected: Option<SmallVec<[(u64, ChildMeasure); 4]>> = layout
        .children
        .iter()
        .enumerate()
        .map(|(idx, id)| {
            let measurement = measured.measured_children.get_at_index(idx, id)?;
            measurement
                .consistent
                .then(|| (layout.tree[*id].get().instance_key, *measurement))
        })
        .collect();
    if let Some(children) = collected {
        let container = if children.is_empty()
            && measured.placements.is_empty()
            && measured.base_placements.is_empty()
        {
            crate::layout::recycle_placements(measured.placements);
            crate::layout::recycle_placements(measured.base_placements);
            None
        } else {
            Some(Box::new(ContainerSnapshotData {
                children: CachedLayoutChildren::new(children),
                placements: measured.placements,
                base_placements: measured.base_placements,
            }))
        };
        layout_ctx.insert_snapshot(
            instance_key,
            LayoutSnapshotEntry {
                constraint_key: *constraint,
                consumed_insets,
                size: measured.size,
                container,
                intrinsic_dependencies: measured.intrinsic_dependencies,
                draw_layout: measured.draw_layout,
            },
        );
        layout_ctx.inc_cache_store_count();
    } else {
        layout_ctx.remove_snapshot(instance_key);
        layout_ctx.inc_cache_drop_non_cacheable_count();
    }
}

pub(crate) fn measure_node(
    node_id: NodeId,
    parent_constraint: &Constraint,
    tree: &ComponentNodeTree,
    component_node_metadatas: &mut ComponentNodeMetaDatas,
    layout_ctx: Option<&LayoutContext<'_>>,
) -> Result<ComputedData, MeasurementError> {
    let node_data_ref = tree
        .get(node_id)
        .ok_or(MeasurementError::NodeNotFoundInTree)?;
    let node_data = node_data_ref.get();
    #[cfg(feature = "profiling")]
    let mut profiler_guard = Some(ProfilerScopeGuard::new(
        ProfilerPhase::Measure,
        Some(node_id),
        node_data_ref.parent(),
        Some(node_data.fn_name),
    ));

    #[cfg(feature = "profiling")]
    if !layout_ctx.is_some_and(|context| context.intrinsic) {
        component_node_metadatas.profiling_dirty.insert(node_id);
    }
    let timer = tracing::enabled!(tracing::Level::DEBUG).then(Instant::now);
    let layout_node = node_data.layout_policy();
    if let Some(layout_ctx) = layout_ctx {
        layout_ctx.inc_measure_node_calls();
        if !layout_ctx.intrinsic
            && component_node_metadatas.was_measured_this_pass(node_id)
            && let Some(entry) = layout_ctx.snapshot_ref(node_data.instance_key)
            && entry.constraint_key == *parent_constraint
            && entry.consumed_insets == layout_ctx.consumed_insets.get()
        {
            let size = entry.size;
            component_node_metadatas
                .entry_or_default(node_id)
                .layout_cache_hit = true;
            layout_ctx.inc_cache_hit_direct();
            return Ok(size);
        }
    }
    let mut children_cache = None;
    let prepare_measurement = || {
        let guard = crate::runtime::push_measure_scope(
            layout_ctx.and_then(|context| context.session),
            node_id,
            node_data.instance_logic_id,
            node_data.instance_key,
            layout_ctx
                .and_then(|context| context.state_reader_instance_key)
                .unwrap_or(node_data.instance_key),
        );
        (guard, node_data.modifier.layout_modifiers())
    };
    let mut measurement = None;
    if let Some(layout_ctx) = layout_ctx {
        let path = layout_ctx.dirty_paths.and_then(|paths| paths.get(node_id));
        if path.is_some_and(|path| path.measure) {
            layout_ctx.inc_cache_miss_dirty_self();
        } else if let Some(entry_ref) = layout_ctx.snapshot_ref(node_data.instance_key) {
            let same_constraint = entry_ref.constraint_key == *parent_constraint;
            let deferred = layout_ctx.deferred_invalidation(node_data.instance_key);
            let node_self_measure_dirty = entry_ref.consumed_insets
                != layout_ctx.consumed_insets.get()
                || deferred.as_ref().is_some_and(|pending| pending.measure);
            let node_self_placement_dirty = path.is_some_and(|path| path.placement)
                || deferred.as_ref().is_some_and(|pending| pending.placement);
            let node_effective_dirty = path.is_some()
                || deferred
                    .as_ref()
                    .is_some_and(|pending| !pending.children.is_empty());
            if same_constraint
                && !node_self_measure_dirty
                && !node_self_placement_dirty
                && !node_effective_dirty
                && component_node_metadatas
                    .get(&node_id)
                    .is_some_and(|metadata| metadata.computed_data == Some(entry_ref.size))
            {
                let cached_size = entry_ref.size;
                component_node_metadatas
                    .entry_or_default(node_id)
                    .layout_cache_hit = true;
                layout_ctx.inc_cache_hit_direct();
                return Ok(cached_size);
            }
            let can_try_reuse = !node_self_measure_dirty
                && (!node_effective_dirty || !entry_ref.intrinsic_dependencies)
                && children_cache
                    .get_or_insert_with(|| direct_layout_children(node_id, tree))
                    .len()
                    == entry_ref.child_entries().len();
            if can_try_reuse {
                let mut snapshot = layout_ctx.snapshot(node_data.instance_key);
                let entry = snapshot.as_deref().expect("snapshot present");
                let children = children_cache.as_ref().expect("children populated");
                let mut child_size_changed = false;
                let mut updated_child_sizes = SmallVec::<[(usize, ComputedData); 2]>::new();
                if let Some(container) = entry.container.as_deref() {
                    let cached_children = container.children.entries();
                    let dirty_children = path
                        .map(|path| path.children.as_slice())
                        .into_iter()
                        .flatten()
                        .filter_map(|&id| {
                            layout_ctx.inc_dirty_child_checked();
                            let index = container.children.index_of(tree[id].get().instance_key)?;
                            Some((index, id))
                        })
                        .chain(
                            deferred
                                .iter()
                                .flat_map(|pending| pending.children.iter())
                                .filter_map(|key| {
                                    let index = container.children.index_of(*key)?;
                                    let &id = children.get(index)?;
                                    if tree[id].get().instance_key != *key
                                        || layout_ctx
                                            .dirty_paths
                                            .is_some_and(|paths| paths.contains_key(id))
                                    {
                                        return None;
                                    }
                                    layout_ctx.inc_dirty_child_checked();
                                    Some((index, id))
                                }),
                        );

                    for (index, child_id) in dirty_children {
                        let (_, previous) = cached_children[index];
                        let size =
                            layout_ctx.with_consumed_insets(previous.consumed_insets, || {
                                measure_node(
                                    child_id,
                                    &previous.constraint,
                                    tree,
                                    component_node_metadatas,
                                    Some(layout_ctx),
                                )
                            })?;
                        if size != previous.size {
                            if layout_node.child_size_change_invalidates(
                                &entry.draw_layout.base_constraint,
                                previous.size,
                                size,
                            ) {
                                child_size_changed = true;
                                break;
                            }
                            updated_child_sizes.push((index, size));
                        }
                    }
                }
                if !child_size_changed {
                    let cached_size = entry.size;
                    if same_constraint
                        && !node_self_placement_dirty
                        && component_node_metadatas
                            .get(&node_id)
                            .is_some_and(|metadata| metadata.computed_data == Some(cached_size))
                    {
                        if !updated_child_sizes.is_empty() {
                            drop(snapshot);
                            layout_ctx.update_snapshot_child_sizes(
                                node_data.instance_key,
                                &updated_child_sizes,
                            );
                        }
                        component_node_metadatas
                            .entry_or_default(node_id)
                            .layout_cache_hit = true;
                        layout_ctx.acknowledge_deferred_invalidation(node_data.instance_key);
                        layout_ctx.inc_cache_hit_boundary();
                        return Ok(cached_size);
                    }
                    let entry = if !updated_child_sizes.is_empty() {
                        drop(snapshot);
                        layout_ctx.update_snapshot_child_sizes(
                            node_data.instance_key,
                            &updated_child_sizes,
                        );
                        snapshot = layout_ctx.snapshot(node_data.instance_key);
                        snapshot
                            .as_deref()
                            .expect("updated layout snapshot must exist")
                    } else {
                        entry
                    };
                    let needs_relayout = node_self_placement_dirty || !same_constraint;
                    let relayout = if needs_relayout {
                        let (_, layout_modifiers) =
                            measurement.get_or_insert_with(&prepare_measurement);
                        crate::runtime::clear_phase_state_reads(
                            node_data.instance_key,
                            crate::runtime::ReadPhase::Place,
                        );
                        relayout_base_layout(
                            layout_node,
                            layout_modifiers,
                            &MeasureLayoutContext {
                                tree,
                                children,
                                layout_ctx: Some(layout_ctx),
                            },
                            entry,
                            parent_constraint,
                            node_self_placement_dirty,
                        )
                    } else {
                        None
                    };
                    if needs_relayout && relayout.is_none() {
                        if node_self_placement_dirty {
                            layout_ctx.inc_cache_miss_dirty_self();
                        }
                    } else {
                        let cached_size = entry.size;
                        if let Some(measured) = relayout {
                            let mut placements = measured.placements;
                            let mut draw_layout = measured.draw_layout;
                            let mut base_placements = measured.base_placements;
                            apply_layout_placements(
                                &placements,
                                tree,
                                children,
                                component_node_metadatas,
                            );
                            let mut paint_changed = false;
                            if let Some(metadata) = component_node_metadatas.get_mut(&node_id) {
                                metadata.computed_data = Some(cached_size);
                                if metadata.draw_layout_layers != draw_layout.layers
                                    || metadata.draw_base_size != draw_layout.base_size
                                {
                                    metadata.draw_layout_layers = draw_layout.layers.clone();
                                    metadata.draw_base_size = draw_layout.base_size;
                                    metadata.paint_dirty = true;
                                    paint_changed = true;
                                }
                                metadata.layout_cache_hit = true;
                            }
                            if paint_changed {
                                component_node_metadatas.mark_paint_dirty(node_id);
                            }
                            let should_store = !same_constraint
                                || placements.as_slice() != entry.placements()
                                || draw_layout != entry.draw_layout
                                || base_placements.as_slice() != entry.base_placements();
                            if should_store {
                                let consumed_insets = layout_ctx.consumed_insets.get();
                                drop(snapshot);
                                if layout_ctx.try_update_placement_snapshot_in_place(
                                    node_data.instance_key,
                                    *parent_constraint,
                                    consumed_insets,
                                    cached_size,
                                    &mut placements,
                                    &mut base_placements,
                                    &mut draw_layout,
                                ) {
                                    crate::layout::recycle_placements(placements);
                                    crate::layout::recycle_placements(base_placements);
                                } else if let Some(existing) =
                                    layout_ctx.snapshot(node_data.instance_key)
                                {
                                    let cached_children_clone = existing
                                        .container
                                        .as_deref()
                                        .map(|c| c.children.clone())
                                        .unwrap_or_default();
                                    let intrinsic_dependencies = existing.intrinsic_dependencies;
                                    drop(existing);
                                    let container = if cached_children_clone.entries().is_empty()
                                        && placements.is_empty()
                                        && base_placements.is_empty()
                                    {
                                        crate::layout::recycle_placements(placements);
                                        crate::layout::recycle_placements(base_placements);
                                        None
                                    } else {
                                        Some(Box::new(ContainerSnapshotData {
                                            children: cached_children_clone,
                                            placements,
                                            base_placements,
                                        }))
                                    };
                                    layout_ctx.insert_snapshot(
                                        node_data.instance_key,
                                        LayoutSnapshotEntry {
                                            constraint_key: *parent_constraint,
                                            consumed_insets,
                                            size: cached_size,
                                            container,
                                            intrinsic_dependencies,
                                            draw_layout,
                                        },
                                    );
                                }
                                layout_ctx.inc_cache_store_count();
                            } else {
                                crate::layout::recycle_placements(placements);
                                crate::layout::recycle_placements(base_placements);
                            }
                        } else {
                            apply_layout_placements(
                                entry.placements(),
                                tree,
                                children,
                                component_node_metadatas,
                            );
                            let mut paint_changed = false;
                            if let Some(metadata) = component_node_metadatas.get_mut(&node_id) {
                                metadata.computed_data = Some(cached_size);
                                if metadata.draw_layout_layers != entry.draw_layout.layers
                                    || metadata.draw_base_size != entry.draw_layout.base_size
                                {
                                    metadata.draw_layout_layers = entry.draw_layout.layers.clone();
                                    metadata.draw_base_size = entry.draw_layout.base_size;
                                    metadata.paint_dirty = true;
                                    paint_changed = true;
                                }
                                metadata.layout_cache_hit = true;
                            }
                            if paint_changed {
                                component_node_metadatas.mark_paint_dirty(node_id);
                            }
                        }
                        layout_ctx.acknowledge_deferred_invalidation(node_data.instance_key);
                        layout_ctx.inc_cache_hit_boundary();
                        return Ok(cached_size);
                    }
                }
            }
            if !same_constraint {
                layout_ctx.inc_cache_miss_constraint();
            } else if node_self_measure_dirty || node_self_placement_dirty {
                layout_ctx.inc_cache_miss_dirty_self();
            } else if node_effective_dirty {
                layout_ctx.inc_cache_miss_child_size();
            } else {
                layout_ctx.inc_cache_miss_no_entry();
            }
        } else {
            layout_ctx.inc_cache_miss_no_entry();
        }
    }

    let children = children_cache.unwrap_or_else(|| direct_layout_children(node_id, tree));
    let (_, layout_modifiers) = measurement.get_or_insert_with(prepare_measurement);
    if !layout_ctx.is_some_and(|context| context.intrinsic) {
        if let Some(session) = layout_ctx.and_then(|context| context.session) {
            crate::runtime::clear_measure_and_place_state_reads_in(session, node_data.instance_key);
        } else {
            crate::runtime::clear_measure_and_place_state_reads(node_data.instance_key);
        }
    }
    let previous_size = reset_frame_metadata(node_id, component_node_metadatas);
    let measure_layout_ctx = MeasureLayoutContext {
        tree,
        children: &children,
        layout_ctx,
    };
    let measured = if children.is_empty() {
        let mut layers = SmallVec::<[Option<DrawLayoutBounds>; 4]>::new();
        let (size, base_constraint, base_size) = measure_leaf_with_layout_modifiers_inner(
            layout_modifiers,
            &measure_layout_ctx,
            parent_constraint,
            &mut |constraint| {
                let mut input = LayoutInput::new(
                    measure_layout_ctx.tree,
                    ParentConstraint::new(constraint),
                    measure_layout_ctx.children,
                    measure_layout_ctx.layout_ctx,
                );
                let layout_result = {
                    let mut scope = input.measure_scope(component_node_metadatas);
                    layout_node.measure_dyn(&mut scope)?
                };
                Ok((layout_result.size, *constraint, layout_result.size))
            },
            &mut layers,
        )
        .inspect_err(|_| component_node_metadatas.mark_geometry_dirty(node_id))?;
        MeasuredNodeLayout {
            size,
            placements: Vec::new(),
            base_placements: Vec::new(),
            measured_children: crate::layout::MeasuredChildren::Empty,
            intrinsic_dependencies: false,
            draw_layout: NodeDrawLayout {
                layers: super::DrawLayoutLayers::from_slice(
                    layers.as_slice(),
                    if layers.len() > 2 {
                        layout_ctx
                            .and_then(|ctx| ctx.snapshot_ref(node_data.instance_key))
                            .map(|entry| &entry.draw_layout.layers)
                    } else {
                        None
                    },
                ),
                base_constraint,
                base_size,
            },
        }
    } else {
        let prev_snapshot = if layout_modifiers.len() > 2 {
            layout_ctx.and_then(|ctx| ctx.snapshot(node_data.instance_key))
        } else {
            None
        };
        let measured = measure_with_layout_modifiers(
            layout_modifiers,
            &measure_layout_ctx,
            parent_constraint,
            prev_snapshot
                .as_deref()
                .map(|entry| &entry.draw_layout.layers),
            &mut |constraint| {
                measure_base_layout(
                    layout_node,
                    &measure_layout_ctx,
                    component_node_metadatas,
                    constraint,
                )
            },
        )
        .inspect_err(|_| component_node_metadatas.mark_geometry_dirty(node_id))?;
        apply_layout_placements(
            &measured.placements,
            tree,
            &children,
            component_node_metadatas,
        );
        measured
    };
    let size = measured.size;

    let size_changed = previous_size != Some(size);
    let mark_measured = layout_ctx.is_some_and(|ctx| !ctx.intrinsic);
    let pass_epoch = component_node_metadatas.measure_pass_epoch;
    let has_node_paint = node_data.modifier.has_draw() || node_data.has_draw_node();
    let should_mark_paint = {
        let metadata = component_node_metadatas.entry_or_default(node_id);
        metadata.computed_data = Some(size);
        if mark_measured && pass_epoch != 0 {
            metadata.measured_pass_epoch = pass_epoch;
        }
        let changed = if metadata.draw_layout_layers != measured.draw_layout.layers
            || metadata.draw_base_size != measured.draw_layout.base_size
        {
            metadata.draw_layout_layers = measured.draw_layout.layers.clone();
            metadata.draw_base_size = measured.draw_layout.base_size;
            true
        } else {
            false
        };
        let needs_paint = (size_changed || changed)
            && (has_node_paint
                || !metadata.fragment.ops().is_empty()
                || metadata.clips_children
                || metadata.clip_region().is_some()
                || metadata.opacity != 1.0);
        if needs_paint {
            metadata.paint_dirty = true;
        }
        needs_paint
    };
    if size_changed {
        component_node_metadatas.mark_geometry_dirty(node_id);
    }
    if should_mark_paint {
        component_node_metadatas.paint_dirty_nodes.insert(node_id);
    }

    #[cfg(feature = "profiling")]
    if let Some(guard) = &mut profiler_guard {
        guard.set_computed_size(size.width.0, size.height.0);
    }

    save_measured_snapshot(
        node_data.instance_key,
        parent_constraint,
        &measure_layout_ctx,
        measured,
    );

    if let Some(timer) = timer {
        debug!(
            "Measured node {} in {:?} with size {:?}",
            node_data.fn_name,
            timer.elapsed(),
            size
        );
    }

    #[cfg(feature = "profiling")]
    if let Some(guard) = &mut profiler_guard {
        guard.set_computed_size(size.width.0, size.height.0);
    }

    Ok(size)
}

pub(crate) fn place_node(
    node: indextree::NodeId,
    rel_position: PxPosition,
    placement_order: u32,
    component_node_metadatas: &mut ComponentNodeMetaDatas,
) {
    let metadata = component_node_metadatas.entry_or_default(node);
    let changed = metadata.rel_position != Some(rel_position);
    let order_changed = metadata.placement_order != Some(placement_order);
    metadata.rel_position = Some(rel_position);
    metadata.placement_order = Some(placement_order);
    if order_changed {
        component_node_metadatas.placement_order_dirty.insert(node);
        component_node_metadatas.mark_geometry_dirty(node);
    }
    if changed {
        component_node_metadatas.mark_geometry_dirty(node);
    }
}

/// Measured width and height of a layout node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ComputedData {
    /// Measured width.
    pub width: Px,
    /// Measured height.
    pub height: Px,
}

impl Add for ComputedData {
    type Output = Self;
    fn add(self, rhs: Self) -> Self::Output {
        Self {
            width: self.width + rhs.width,
            height: self.height + rhs.height,
        }
    }
}

impl AddAssign for ComputedData {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl ComputedData {
    /// Zero width and height.
    pub const ZERO: Self = Self {
        width: Px(0),
        height: Px(0),
    };

    /// Returns the minimum dimensions allowed by `constraint`.
    pub fn min_from_constraint(constraint: &Constraint) -> Self {
        let width = constraint.width.min;
        let height = constraint.height.min;
        Self { width, height }
    }

    /// Returns the per-axis minimum of two sizes.
    pub fn min(self, rhs: Self) -> Self {
        Self {
            width: self.width.min(rhs.width),
            height: self.height.min(rhs.height),
        }
    }

    /// Returns the per-axis maximum of two sizes.
    pub fn max(self, rhs: Self) -> Self {
        Self {
            width: self.width.max(rhs.width),
            height: self.height.max(rhs.height),
        }
    }
}
