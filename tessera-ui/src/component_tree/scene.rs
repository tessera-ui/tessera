use std::sync::Arc;

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use smallvec::SmallVec;

use crate::{
    NodeId, Px, PxPosition, PxRect, PxSize,
    render::{ClipRegion, Command, DrawRegion},
    render_graph::{DrawGeometry, RenderFragment, RenderGraph, RenderGraphBuilder},
    time::Instant,
};

use super::{
    ComponentNodeMetaData, ComponentNodeMetaDatas, ComponentNodeTree, NodeRole,
    direct_layout_children, geometry_parent, node_map::DenseNodeMap, record_frame_stage,
};

#[derive(PartialEq)]
enum SceneClip {
    Shape(ClipRegion),
    Rect(PxRect),
}

#[derive(Clone)]
struct SceneDraw {
    fragment: RenderFragment,
    geometry: DrawGeometry,
    opacity: f32,
    visible: bool,
    bounds: Option<PxRect>,
    partial_redraw: bool,
    relative_region_only: bool,
}

#[inline]
fn fragment_is_relative_region_only(fragment: &RenderFragment) -> bool {
    fragment.ops().iter().all(|op| {
        !matches!(
            &op.command,
            Command::Draw(cmd)
                if matches!(
                    cmd.draw_region(),
                    DrawRegion::Global | DrawRegion::Absolute(_)
                )
        )
    })
}

const BRANCH_PARTIAL_REDRAW: u16 = 1 << 0;
const BRANCH_CULLED: u16 = 1 << 1;
const BRANCH_HAS_OUTPUT: u16 = 1 << 2;
const BRANCH_SUBTREE_ALL_VISIBLE: u16 = 1 << 3;
const BRANCH_SUBTREE_RIGID_TRANSLATABLE: u16 = 1 << 4;
const BRANCH_HAS_BOUNDS: u16 = 1 << 5;
const BRANCH_HAS_LAST_ORIGIN: u16 = 1 << 6;
const BRANCH_HAS_DRAW: u16 = 1 << 7;
const BRANCH_HAS_RIGID_STATE: u16 = 1 << 8;

#[derive(Clone, Copy)]
struct RigidSubtreeState {
    base_bounds: Option<PxRect>,
    base_origin: Option<PxPosition>,
    subtree_offset: PxPosition,
}

#[derive(Clone)]
struct RetainedBranch {
    parent: Option<NodeId>,
    children: SmallVec<[NodeId; 1]>,
    clip: Option<Arc<SceneClip>>,
    bounds: PxRect,
    last_origin: PxPosition,
    flags: u16,
}

impl Default for RetainedBranch {
    fn default() -> Self {
        Self {
            parent: None,
            children: SmallVec::new(),
            clip: None,
            bounds: PxRect::ZERO,
            last_origin: PxPosition::ZERO,
            flags: 0,
        }
    }
}

impl RetainedBranch {
    #[inline]
    fn flag(&self, bit: u16) -> bool {
        (self.flags & bit) != 0
    }

    #[inline]
    fn set_flag(&mut self, bit: u16, value: bool) {
        if value {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
    }

    #[inline]
    fn partial_redraw(&self) -> bool {
        self.flag(BRANCH_PARTIAL_REDRAW)
    }

    #[inline]
    fn set_partial_redraw(&mut self, value: bool) {
        self.set_flag(BRANCH_PARTIAL_REDRAW, value);
    }

    #[inline]
    fn culled(&self) -> bool {
        self.flag(BRANCH_CULLED)
    }

    #[inline]
    fn set_culled(&mut self, value: bool) {
        self.set_flag(BRANCH_CULLED, value);
    }

    #[inline]
    fn has_output(&self) -> bool {
        self.flag(BRANCH_HAS_OUTPUT)
    }

    #[inline]
    fn set_has_output(&mut self, value: bool) {
        self.set_flag(BRANCH_HAS_OUTPUT, value);
    }

    #[inline]
    fn subtree_all_visible(&self) -> bool {
        self.flag(BRANCH_SUBTREE_ALL_VISIBLE)
    }

    #[inline]
    fn set_subtree_all_visible(&mut self, value: bool) {
        self.set_flag(BRANCH_SUBTREE_ALL_VISIBLE, value);
    }

    #[inline]
    fn subtree_rigid_translatable(&self) -> bool {
        self.flag(BRANCH_SUBTREE_RIGID_TRANSLATABLE)
    }

    #[inline]
    fn set_subtree_rigid_translatable(&mut self, value: bool) {
        self.set_flag(BRANCH_SUBTREE_RIGID_TRANSLATABLE, value);
    }

    #[inline]
    fn has_draw(&self) -> bool {
        self.flag(BRANCH_HAS_DRAW)
    }

    #[inline]
    fn set_has_draw(&mut self, value: bool) {
        self.set_flag(BRANCH_HAS_DRAW, value);
    }

    #[inline]
    fn has_rigid_state(&self) -> bool {
        self.flag(BRANCH_HAS_RIGID_STATE)
    }

    #[inline]
    fn set_has_rigid_state(&mut self, value: bool) {
        self.set_flag(BRANCH_HAS_RIGID_STATE, value);
    }

    #[inline]
    fn bounds(&self) -> Option<PxRect> {
        self.flag(BRANCH_HAS_BOUNDS).then_some(self.bounds)
    }

    #[inline]
    fn set_bounds(&mut self, value: Option<PxRect>) {
        match value {
            Some(rect) => {
                self.bounds = rect;
                self.flags |= BRANCH_HAS_BOUNDS;
            }
            None => {
                self.flags &= !BRANCH_HAS_BOUNDS;
            }
        }
    }

    #[inline]
    fn last_origin(&self) -> Option<PxPosition> {
        self.flag(BRANCH_HAS_LAST_ORIGIN)
            .then_some(self.last_origin)
    }

    #[inline]
    fn set_last_origin(&mut self, value: Option<PxPosition>) {
        match value {
            Some(pos) => {
                self.last_origin = pos;
                self.flags |= BRANCH_HAS_LAST_ORIGIN;
            }
            None => {
                self.flags &= !BRANCH_HAS_LAST_ORIGIN;
            }
        }
    }
}

#[inline]
fn intersects_viewport_unscaled(origin: PxPosition, size: PxSize, viewport: PxRect) -> bool {
    let left = viewport.x.0 as f32;
    let top = viewport.y.0 as f32;
    let right = viewport.x.0.saturating_add(viewport.width.0) as f32;
    let bottom = viewport.y.0.saturating_add(viewport.height.0) as f32;
    origin.x < right
        && origin.x + size.width.0 as f32 > left
        && origin.y < bottom
        && origin.y + size.height.0 as f32 > top
}

#[derive(Clone, Default)]
pub(crate) struct RetainedScene {
    branches: DenseNodeMap<RetainedBranch>,
    draws: DenseNodeMap<SceneDraw>,
    rigid_subtrees: HashMap<NodeId, RigidSubtreeState>,
    root: Option<NodeId>,
    popups: SmallVec<[NodeId; 2]>,
    partial_redraw: bool,
}

impl RetainedScene {
    #[inline]
    fn has_any_subtree_offset(&self) -> bool {
        !self.rigid_subtrees.is_empty()
    }

    #[inline]
    fn subtree_offset(&self, id: NodeId, branch: &RetainedBranch) -> PxPosition {
        if !branch.has_rigid_state() {
            PxPosition::ZERO
        } else {
            self.rigid_subtrees
                .get(&id)
                .map_or(PxPosition::ZERO, |s| s.subtree_offset)
        }
    }

    #[inline]
    fn base_bounds(&self, id: NodeId, branch: &RetainedBranch) -> Option<PxRect> {
        if !branch.has_rigid_state() {
            branch.bounds()
        } else {
            self.rigid_subtrees
                .get(&id)
                .map_or_else(|| branch.bounds(), |s| s.base_bounds)
        }
    }

    #[inline]
    fn base_origin(&self, id: NodeId, branch: &RetainedBranch) -> Option<PxPosition> {
        if !branch.has_rigid_state() {
            branch.last_origin()
        } else {
            self.rigid_subtrees
                .get(&id)
                .map_or_else(|| branch.last_origin(), |s| s.base_origin)
        }
    }

    #[inline]
    fn draw(&self, id: NodeId, branch: &RetainedBranch) -> Option<&SceneDraw> {
        if branch.has_draw() {
            self.draws.get(id)
        } else {
            None
        }
    }

    pub(crate) fn emit(&self, builder: &mut RenderGraphBuilder, damage: Option<PxRect>) {
        if let Some(root) = self.root {
            self.emit_branch(root, builder, damage, PxPosition::ZERO);
        }
        for &popup in &self.popups {
            self.emit_branch(popup, builder, damage, PxPosition::ZERO);
        }
    }

    fn emit_branch(
        &self,
        id: NodeId,
        builder: &mut RenderGraphBuilder,
        damage: Option<PxRect>,
        parent_offset: PxPosition,
    ) {
        let Some(branch) = self.branches.get(id) else {
            return;
        };
        if branch.culled() || !branch.has_output() {
            return;
        }
        let intersects_damage = |bounds: Option<PxRect>| {
            damage.is_none_or(|damage| {
                bounds.is_some_and(|bounds| bounds.intersection(&damage).is_some())
            })
        };
        let branch_bounds = branch.bounds();
        let self_bounds = if parent_offset == PxPosition::ZERO {
            branch_bounds
        } else {
            branch_bounds.map(|b| shift_rect(b, parent_offset))
        };
        if !intersects_damage(self_bounds) {
            return;
        }
        debug_assert!(
            !(parent_offset != PxPosition::ZERO && branch.has_rigid_state()),
            "nested rigid subtrees would double-apply subtree_offset"
        );
        let total_offset = if !branch.has_rigid_state() {
            parent_offset
        } else {
            parent_offset + self.subtree_offset(id, branch)
        };
        match branch.clip.as_deref() {
            Some(SceneClip::Shape(region)) => {
                let mut region = *region;
                if total_offset != PxPosition::ZERO {
                    region.position = region.position + total_offset;
                }
                builder.push_shape_clip_push(region);
            }
            Some(SceneClip::Rect(rect)) => {
                let rect = if total_offset == PxPosition::ZERO {
                    *rect
                } else {
                    shift_rect(*rect, total_offset)
                };
                builder.push_clip_push(rect);
            }
            None => {}
        }
        if let Some(draw) = self.draw(id, branch)
            && draw.visible
        {
            let draw_bounds = if total_offset == PxPosition::ZERO {
                draw.bounds
            } else {
                draw.bounds.map(|b| shift_rect(b, total_offset))
            };
            if intersects_damage(draw_bounds) {
                let geometry = if total_offset == PxPosition::ZERO {
                    draw.geometry
                } else {
                    DrawGeometry::new(
                        draw.geometry.local_size,
                        draw.geometry.local_to_window.translate_window(total_offset),
                    )
                };
                builder.append_fragment(&draw.fragment, geometry, draw.opacity);
            }
        }
        for &child in &branch.children {
            self.emit_branch(child, builder, damage, total_offset);
        }
        if branch.clip.is_some() {
            builder.push_clip_pop();
        }
    }

    fn compute_partial_redraw(&self) -> bool {
        let root_ok = self
            .root
            .and_then(|id| self.branches.get(id))
            .is_none_or(|b| !b.has_output() || b.partial_redraw());
        root_ok
            && self.popups.iter().all(|&id| {
                self.branches
                    .get(id)
                    .is_none_or(|b| !b.has_output() || b.partial_redraw())
            })
    }

    fn has_any_output(&self) -> bool {
        let root_has = self
            .root
            .and_then(|id| self.branches.get(id))
            .is_some_and(|b| !b.culled() && b.has_output());
        root_has
            || self.popups.iter().any(|&id| {
                self.branches
                    .get(id)
                    .is_some_and(|b| !b.culled() && b.has_output())
            })
    }
}

#[derive(Clone, Copy)]
struct ShiftDelta {
    floor_x: i32,
    ceil_x: i32,
    floor_y: i32,
    ceil_y: i32,
}

impl ShiftDelta {
    #[inline]
    fn from_offset(offset: PxPosition) -> Self {
        Self {
            floor_x: crate::geometry::floor_to_i32(offset.x),
            ceil_x: crate::geometry::ceil_to_i32(offset.x),
            floor_y: crate::geometry::floor_to_i32(offset.y),
            ceil_y: crate::geometry::ceil_to_i32(offset.y),
        }
    }

    #[inline]
    fn shift_rect(self, rect: PxRect) -> PxRect {
        let min_x = rect.x.0.saturating_add(self.floor_x);
        let max_x = rect
            .x
            .0
            .saturating_add(rect.width.0)
            .saturating_add(self.ceil_x);
        let min_y = rect.y.0.saturating_add(self.floor_y);
        let max_y = rect
            .y
            .0
            .saturating_add(rect.height.0)
            .saturating_add(self.ceil_y);
        PxRect::new(
            Px(min_x),
            Px(min_y),
            Px(max_x.saturating_sub(min_x).max(0)),
            Px(max_y.saturating_sub(min_y).max(0)),
        )
    }

    #[inline]
    fn shifted_contained_in(self, rect: PxRect, outer: PxRect) -> bool {
        let min_x = rect.x.0.saturating_add(self.floor_x);
        let min_y = rect.y.0.saturating_add(self.floor_y);
        let max_x = rect
            .x
            .0
            .saturating_add(rect.width.0)
            .saturating_add(self.ceil_x);
        let max_y = rect
            .y
            .0
            .saturating_add(rect.height.0)
            .saturating_add(self.ceil_y);
        min_x >= outer.x.0
            && min_y >= outer.y.0
            && max_x <= outer.x.0.saturating_add(outer.width.0)
            && max_y <= outer.y.0.saturating_add(outer.height.0)
    }
}

#[inline]
fn shift_rect(rect: PxRect, offset: PxPosition) -> PxRect {
    ShiftDelta::from_offset(offset).shift_rect(rect)
}

const CHANGE_OWN: u8 = 1 << 0;
const CHANGE_STRUCTURE: u8 = 1 << 1;
const CHANGE_VISITED: u8 = 1 << 2;
const CHANGE_DIRTY: u8 = 1 << 3;
const CHANGE_TRANSLATED: u8 = 1 << 4;
const CHANGE_SKIP_GEOM: u8 = 1 << 5;
const CHANGE_AGG_DIRTY: u8 = 1 << 6;
const CHANGE_AFFECTS_PIXELS: u8 = CHANGE_OWN | CHANGE_STRUCTURE | CHANGE_TRANSLATED;

#[derive(Default)]
struct DenseBranchChanges {
    slots: Vec<u8>,
    owners: Vec<Option<NodeId>>,
    touched: Vec<NodeId>,
}

impl DenseBranchChanges {
    #[inline]
    fn clear(&mut self) {
        for id in self.touched.drain(..) {
            let idx = usize::from(id) - 1;
            if let Some(slot) = self.slots.get_mut(idx) {
                *slot = 0;
            }
            if let Some(owner) = self.owners.get_mut(idx) {
                *owner = None;
            }
        }
    }

    #[inline]
    fn get(&self, id: NodeId) -> u8 {
        let idx = usize::from(id) - 1;
        if self.owners.get(idx).is_some_and(|owner| *owner == Some(id)) {
            self.slots.get(idx).copied().unwrap_or(0)
        } else {
            0
        }
    }

    #[inline]
    fn slot_mut(&mut self, id: NodeId) -> &mut u8 {
        let idx = usize::from(id) - 1;
        if idx >= self.slots.len() {
            self.slots.resize(idx + 1, 0);
            self.owners.resize(idx + 1, None);
        }
        // Freed node slots are reused with a new generation. A removed node
        // and its replacement can both touch the same slot in one frame, so
        // flags must not leak across node identities.
        if self.owners[idx] != Some(id) {
            self.owners[idx] = Some(id);
            self.slots[idx] = 0;
        }
        let slot = &mut self.slots[idx];
        if *slot == 0 {
            self.touched.push(id);
        }
        slot
    }

    #[inline]
    fn set(&mut self, id: NodeId, flag: u8) -> u8 {
        let slot = self.slot_mut(id);
        let prev = *slot;
        *slot = prev | flag;
        prev
    }

    #[inline]
    fn clear_flag(&mut self, id: NodeId, flag: u8) {
        let idx = usize::from(id) - 1;
        if self.owners.get(idx).is_some_and(|owner| *owner == Some(id))
            && let Some(slot) = self.slots.get_mut(idx)
        {
            *slot &= !flag;
        }
    }

    fn trim(&mut self, max_capacity: usize) {
        if self.slots.capacity() > max_capacity || self.owners.capacity() > max_capacity {
            self.slots = Vec::new();
            self.owners = Vec::new();
        }
        if self.touched.capacity() > max_capacity {
            self.touched = Vec::new();
        }
    }
}

#[derive(Default)]
pub(super) struct FrameScene {
    scene: Arc<RetainedScene>,
    geometry_consumers: HashSet<NodeId>,
    structure_changed: HashSet<NodeId>,
    scratch_changes: DenseBranchChanges,
    scratch_candidates: Vec<NodeId>,
    scratch_ordered: Vec<(NodeId, Option<NodeId>)>,
    graph: Option<RenderGraph>,
    viewport: Option<PxSize>,
    popups: Vec<NodeId>,
    popups_restacked: bool,
}

impl FrameScene {
    pub(super) fn invalidate_structure(&mut self, id: NodeId) {
        self.structure_changed.insert(id);
    }

    /// Sets the popup roots drawn above the main scene, in stacking order.
    pub(super) fn set_popups(&mut self, popups: &[NodeId]) {
        let kept = |list: &[NodeId], other: &[NodeId]| -> Vec<NodeId> {
            list.iter()
                .copied()
                .filter(|id| other.contains(id))
                .collect()
        };
        // Opening or closing a popup damages only its bounds; reordering
        // retained popups changes pixels without changing any branch.
        self.popups_restacked |= kept(&self.popups, popups) != kept(popups, &self.popups);
        self.popups.clear();
        self.popups.extend_from_slice(popups);
    }

    #[cfg(any(test, feature = "testing"))]
    pub(super) fn clear_structure_changes(&mut self) {
        self.structure_changed.clear();
    }

    pub(super) fn update(
        &mut self,
        root: NodeId,
        tree: &ComponentNodeTree,
        metadata: &ComponentNodeMetaDatas,
        changed: &HashSet<NodeId>,
        removed: &HashSet<NodeId>,
        viewport: PxSize,
    ) -> (RenderGraph, u64) {
        let mut stage_timer =
            tracing::enabled!(target: "tessera_ui::frame_cost", tracing::Level::DEBUG)
                .then(Instant::now);

        let popups_changed = self.scene.popups.as_slice() != self.popups.as_slice();
        let root_changed = self.scene.root != Some(root);
        let full = self.viewport != Some(viewport)
            || self.graph.is_none()
            || std::mem::take(&mut self.popups_restacked);

        // Idle frame fast path: nothing changed at all.
        if !full
            && !popups_changed
            && !root_changed
            && removed.is_empty()
            && metadata.paint_changed.is_empty()
            && metadata.geometry_changed.is_empty()
            && changed.is_empty()
            && self.structure_changed.is_empty()
            && let Some(graph) = &self.graph
        {
            return (
                graph.clone().with_damage(Some(PxRect::ZERO), Some(graph)),
                0,
            );
        }

        // Release `self.graph` before `Arc::make_mut` so steady-state frames
        // mutate `RetainedScene` in-place with zero copies.
        let previous_token = self.graph.as_ref().map(RenderGraph::weak_token);
        let previous_flat_capacity = self.graph.as_ref().and_then(RenderGraph::cached_op_count);
        self.graph = None;

        let scene = Arc::make_mut(&mut self.scene);
        let mut changes = std::mem::take(&mut self.scratch_changes);
        changes.clear();
        let mut damage = None;
        let mut any_changed = root_changed || popups_changed;
        let mut fast_updated = 0_u64;

        let viewport_rect = PxRect::enclosing(PxPosition::ZERO, viewport);

        // Damage for newly added/removed popups.
        if popups_changed {
            for &old_popup in &scene.popups {
                if !self.popups.contains(&old_popup)
                    && let Some(bounds) = scene.branches.get(old_popup).and_then(|b| b.bounds())
                {
                    damage = Some(damage.map_or(bounds, |rect: PxRect| rect.union(&bounds)));
                }
            }
            for &new_popup in &self.popups {
                if !scene.popups.contains(&new_popup)
                    && let Some(bounds) = scene.branches.get(new_popup).and_then(|b| b.bounds())
                {
                    damage = Some(damage.map_or(bounds, |rect: PxRect| rect.union(&bounds)));
                }
            }
            scene.popups.clear();
            scene.popups.extend_from_slice(&self.popups);
        }
        scene.root = Some(root);

        for node_id in removed {
            let Some(branch) = scene.branches.get(*node_id) else {
                continue;
            };
            if let Some(bounds) = branch.bounds() {
                damage = Some(damage.map_or(bounds, |rect: PxRect| rect.union(&bounds)));
            }
            let mut parent = branch.parent;
            if let Some(parent) = parent {
                changes.set(parent, CHANGE_STRUCTURE);
            }
            while let Some(id) = parent {
                if (changes.set(id, CHANGE_DIRTY) & CHANGE_DIRTY) != 0 {
                    break;
                }
                parent = scene.branches.get(id).and_then(|branch| branch.parent);
            }
        }
        for node_id in removed {
            if let Some(old_branch) = scene.branches.remove(*node_id) {
                if old_branch.has_draw() {
                    scene.draws.remove(*node_id);
                }
                if old_branch.has_rigid_state() {
                    scene.rigid_subtrees.remove(node_id);
                }
                self.geometry_consumers.remove(node_id);
                any_changed = true;
            }
        }
        record_frame_stage(&mut stage_timer, "scene_removals");

        // Paint-only in-place leaf fast path: when only fragments changed on
        // existing visible leaf draws with unchanged bounds/partial_redraw,
        // update them in-place without walking ancestors at all.
        let can_fast_paint_base = !scene.has_any_subtree_offset()
            && self.viewport == Some(viewport)
            && removed.is_empty()
            && self.structure_changed.is_empty()
            && changed.is_empty();

        let no_structural_change =
            removed.is_empty() && self.structure_changed.is_empty() && !root_changed;
        let can_fast_paint = can_fast_paint_base && !root_changed;
        for &id in &metadata.paint_changed {
            if can_fast_paint
                && !metadata.geometry_changed.contains(&id)
                && let Some(branch) = scene.branches.get(id)
                && branch.children.is_empty()
                && !branch.culled()
                && branch.clip.is_none()
                && branch.has_draw()
                && let Some(existing_draw) = scene.draws.get_mut(id)
                && existing_draw.visible
                && let Some(node_meta) = metadata.get(&id)
                && !node_meta.fragment.ops().is_empty()
                && let Some(prepared) = node_meta.prepared_layout
                && !prepared.clips_children
                && prepared.cumulative_opacity == existing_draw.opacity
            {
                let ops = node_meta.fragment.ops();
                let new_partial = prepared.cumulative_opacity == 1.0
                    && node_meta.fragment.supports_partial_redraw();
                let (new_bounds, new_relative_only) = if ops.len() == 1 {
                    let op = &ops[0];
                    if op.size_override.is_some() || op.position_override.is_some() {
                        op_bounds_and_relative_override(op, existing_draw.geometry, viewport_rect)
                    } else {
                        let window_bounds = existing_draw.geometry.window_bounds().outward();
                        op_bounds_and_relative(
                            op,
                            existing_draw.geometry,
                            window_bounds,
                            viewport_rect,
                        )
                    }
                } else {
                    let window_bounds = existing_draw.geometry.window_bounds().outward();
                    fragment_bounds_and_relative(
                        &node_meta.fragment,
                        existing_draw.geometry,
                        window_bounds,
                        viewport_rect,
                    )
                };
                if new_bounds == existing_draw.bounds && new_partial == existing_draw.partial_redraw
                {
                    existing_draw.fragment = node_meta.fragment.clone();
                    existing_draw.relative_region_only = new_relative_only;
                    if let Some(b) = new_bounds {
                        damage = Some(damage.map_or(b, |rect: PxRect| rect.union(&b)));
                    }
                    any_changed = true;
                    fast_updated += 1;
                    continue;
                }
            } else if !(no_structural_change && scene.branches.get(id).is_some())
                && !is_scene_node(root, tree, id)
            {
                continue;
            }
            changes.set(id, CHANGE_OWN);
        }

        let pure_geometry_frame = metadata.paint_changed.is_empty()
            && metadata.size_changed.is_empty()
            && changed.is_empty()
            && removed.is_empty()
            && self.structure_changed.is_empty()
            && self.viewport == Some(viewport);

        // Pure-geometry subtree translation fast path: for any topmost moved
        // container branch (e.g. LazyColumn scroll container, even when a
        // sibling scrollbar thumb also moves), verify its subtree rigidly
        // translated and update only 1 `subtree_offset`.
        let mut translated_roots = SmallVec::<[(NodeId, PxPosition); 2]>::new();
        let mut skipped_geom_changed: usize = 0;
        let has_translated_or_rigid_ancestor =
            |scene: &RetainedScene, changes: &DenseBranchChanges, mut id: NodeId| -> bool {
                while let Some(parent) = scene.branches.get(id).and_then(|b| b.parent) {
                    if (changes.get(parent) & CHANGE_TRANSLATED) != 0 {
                        return true;
                    }
                    let Some(pb) = scene.branches.get(parent) else {
                        break;
                    };
                    if pb.has_rigid_state() {
                        return true;
                    }
                    id = parent;
                }
                false
            };
        if pure_geometry_frame && !metadata.geometry_changed.is_empty() {
            // Ultra-fast pruned path when populate_layers already proved the entire
            // frame's geometry change is a single rigidly translated subtree.
            let mut handled_by_pruned = false;
            if let Some((cand_id, delta)) = metadata.pure_rigid_translation_root
                && let Some(cand_branch) = scene.branches.get(cand_id)
                && !cand_branch.children.is_empty()
                && !cand_branch.culled()
                && cand_branch.clip.is_none()
                && cand_branch.has_output()
                && cand_branch.subtree_rigid_translatable()
                && !has_translated_or_rigid_ancestor(scene, &changes, cand_id)
                && let Some(cand_prep) = metadata.get(&cand_id).and_then(|m| m.prepared_layout)
                && !cand_prep.clips_children
                && cand_prep.local_to_window.scale() == 1.0
            {
                let new_origin = cand_prep.local_to_window.translation();
                let total_offset = scene
                    .base_origin(cand_id, cand_branch)
                    .map_or(scene.subtree_offset(cand_id, cand_branch) + delta, |base| {
                        new_origin - base
                    });
                let shift = ShiftDelta::from_offset(total_offset);
                let mut all_ok = true;
                let mut flipped = SmallVec::<[(NodeId, bool); 8]>::new();
                let pruned_whole = cand_branch.subtree_all_visible()
                    && scene
                        .base_bounds(cand_id, cand_branch)
                        .is_some_and(|bb| shift.shifted_contained_in(bb, viewport_rect));
                if !pruned_whole {
                    if let Some(d) = scene.draw(cand_id, cand_branch) {
                        let vis = intersects_viewport_unscaled(
                            d.geometry.local_to_window.translation() + total_offset,
                            d.geometry.local_size,
                            viewport_rect,
                        );
                        if vis != d.visible {
                            flipped.push((cand_id, vis));
                        }
                    }
                    let mut stack = SmallVec::<[NodeId; 16]>::new();
                    for &top_cid in &cand_branch.children {
                        let Some(cb) = scene.branches.get(top_cid) else {
                            all_ok = false;
                            break;
                        };
                        if cb.subtree_all_visible()
                            && scene
                                .base_bounds(top_cid, cb)
                                .is_some_and(|bb| shift.shifted_contained_in(bb, viewport_rect))
                        {
                            continue;
                        }
                        if let Some(d) = scene.draw(top_cid, cb) {
                            let vis = intersects_viewport_unscaled(
                                d.geometry.local_to_window.translation() + total_offset,
                                d.geometry.local_size,
                                viewport_rect,
                            );
                            if vis != d.visible {
                                flipped.push((top_cid, vis));
                            }
                        }
                        if !cb.children.is_empty() {
                            stack.extend(cb.children.iter().copied());
                            while let Some(cid) = stack.pop() {
                                let Some(cb) = scene.branches.get(cid) else {
                                    all_ok = false;
                                    break;
                                };
                                if cb.subtree_all_visible()
                                    && scene.base_bounds(cid, cb).is_some_and(|bb| {
                                        shift.shifted_contained_in(bb, viewport_rect)
                                    })
                                {
                                    continue;
                                }
                                if let Some(d) = scene.draw(cid, cb) {
                                    let vis = intersects_viewport_unscaled(
                                        d.geometry.local_to_window.translation() + total_offset,
                                        d.geometry.local_size,
                                        viewport_rect,
                                    );
                                    if vis != d.visible {
                                        flipped.push((cid, vis));
                                    }
                                }
                                if !cb.children.is_empty() {
                                    stack.extend(cb.children.iter().copied());
                                }
                            }
                            if !all_ok {
                                break;
                            }
                        }
                    }
                }
                if all_ok && !flipped.is_empty() {
                    for &(fid, new_vis) in &flipped {
                        if let Some(d) = scene.draws.get_mut(fid) {
                            d.visible = new_vis;
                            d.bounds = if new_vis {
                                fragment_bounds_in_base_coords(
                                    &d.fragment,
                                    d.geometry,
                                    shift,
                                    viewport_rect,
                                )
                            } else {
                                None
                            };
                        }
                    }
                    for &(fid, _) in &flipped {
                        let mut cur = Some(fid);
                        while let Some(nid) = cur {
                            let (
                                next_parent,
                                agg_bounds,
                                agg_partial,
                                agg_has_output,
                                agg_all_visible,
                            ) = {
                                let Some(b) = scene.branches.get(nid) else {
                                    break;
                                };
                                let draw = scene.draw(nid, b);
                                let visible_draw = draw.filter(|d| d.visible);
                                let mut bounds = visible_draw.and_then(|d| d.bounds);
                                let mut partial_redraw =
                                    visible_draw.is_none_or(|d| d.partial_redraw);
                                let mut has_output = visible_draw.is_some();
                                let mut all_visible =
                                    b.clip.is_none() && draw.is_none_or(|d| d.visible);
                                for &cid in &b.children {
                                    if let Some(cb) = scene.branches.get(cid) {
                                        all_visible &= cb.subtree_all_visible();
                                        if !cb.culled() && cb.has_output() {
                                            has_output = true;
                                            partial_redraw &= cb.partial_redraw();
                                            if let Some(cb_bounds) = scene.base_bounds(cid, cb) {
                                                bounds = Some(
                                                    bounds.map_or(cb_bounds, |acc: PxRect| {
                                                        acc.union(&cb_bounds)
                                                    }),
                                                );
                                            }
                                        }
                                    }
                                }
                                (
                                    if nid == cand_id { None } else { b.parent },
                                    if has_output { bounds } else { None },
                                    if has_output { partial_redraw } else { true },
                                    has_output,
                                    all_visible,
                                )
                            };
                            if let Some(rigid) = scene.rigid_subtrees.get_mut(&nid) {
                                rigid.base_bounds = agg_bounds;
                            }
                            if let Some(b) = scene.branches.get_mut(nid) {
                                if nid != cand_id || !b.has_rigid_state() {
                                    b.set_bounds(agg_bounds);
                                }
                                b.set_has_output(agg_has_output);
                                b.set_partial_redraw(agg_partial);
                                b.set_subtree_all_visible(agg_all_visible);
                            }
                            cur = next_parent;
                        }
                    }
                    if !scene
                        .branches
                        .get(cand_id)
                        .is_some_and(|b| b.has_output() && scene.base_bounds(cand_id, b).is_some())
                    {
                        all_ok = false;
                    }
                }
                if all_ok {
                    translated_roots.push((cand_id, delta));
                    changes.set(cand_id, CHANGE_TRANSLATED);
                    skipped_geom_changed = metadata.geometry_changed.len();
                    handled_by_pruned = true;
                }
            }
            if !handled_by_pruned {
                let mut tested = SmallVec::<[NodeId; 8]>::new();
                let mut stack = SmallVec::<[NodeId; 64]>::new();
                let mut descendants = SmallVec::<[NodeId; 128]>::new();
                let verify_clip = |clip: &SceneClip,
                                   node_meta: Option<&ComponentNodeMetaData>,
                                   total_offset: PxPosition|
                 -> bool {
                    let Some(node_meta) = node_meta else {
                        return false;
                    };
                    let Some(cp) = node_meta.prepared_layout else {
                        return false;
                    };
                    if !cp.clips_children || cp.local_to_window.scale() != 1.0 {
                        return false;
                    }
                    match clip {
                        SceneClip::Rect(old_rect) => {
                            node_meta.prepared_clip_region().is_none()
                                && node_meta.child_clip_bounds().map(crate::FloatRect::outward)
                                    == Some(shift_rect(*old_rect, total_offset))
                        }
                        SceneClip::Shape(old_region) => {
                            node_meta.prepared_clip_region().is_some_and(|new_region| {
                                new_region.shape == old_region.shape
                                    && new_region.size == old_region.size
                                    && (new_region.position.x
                                        - (old_region.position.x + total_offset.x))
                                        .abs()
                                        <= 1e-3
                                    && (new_region.position.y
                                        - (old_region.position.y + total_offset.y))
                                        .abs()
                                        <= 1e-3
                            })
                        }
                    }
                };
                let verify_draw = |d: &SceneDraw,
                                   cp: &crate::component_tree::PreparedLayoutMetadata,
                                   total_offset: PxPosition|
                 -> bool {
                    if !d.visible {
                        cp.local_to_window.scale() == 1.0
                            && !intersects_viewport_unscaled(
                                cp.local_to_window.translation(),
                                cp.size,
                                viewport_rect,
                            )
                    } else {
                        let expected = d.geometry.local_to_window.translation() + total_offset;
                        let actual = cp.local_to_window.translation();
                        d.relative_region_only
                            && cp.size == d.geometry.local_size
                            && cp.cumulative_opacity == d.opacity
                            && cp.local_to_window.scale() == 1.0
                            && (actual.x - expected.x).abs() <= 1e-3
                            && (actual.y - expected.y).abs() <= 1e-3
                            && intersects_viewport_unscaled(actual, cp.size, viewport_rect)
                    }
                };
                for &nid in &metadata.geometry_changed {
                    if (changes.get(nid) & (CHANGE_SKIP_GEOM | CHANGE_TRANSLATED)) != 0 {
                        continue;
                    }
                    // Walk up from this geometry-changed node to the highest rigidly
                    // translated ancestor branch (including non-drawing containers
                    // such as LazyColumn/LazyListLayout that are not in geometry_changed).
                    // Keep climbing past clipped containers that also moved rigidly so
                    // we pick the enclosing scroll content instead of nesting a child
                    // rigid subtree inside it.
                    let mut cur = nid;
                    let mut cand: Option<(NodeId, PxPosition)> = None;
                    while let Some(b) = scene.branches.get(cur) {
                        let moved = if !b.culled()
                            && b.has_output()
                            && let Some(prev_origin) = b.last_origin()
                            && let Some(prep) = metadata.get(&cur).and_then(|m| m.prepared_layout)
                            && prep.local_to_window.scale() == 1.0
                        {
                            let delta = prep.local_to_window.translation() - prev_origin;
                            (delta != PxPosition::ZERO)
                                .then_some((delta, b.clip.is_some() || prep.clips_children))
                        } else {
                            None
                        };
                        if let Some((delta, has_clip)) = moved {
                            if !has_clip {
                                cand = Some((cur, delta));
                            }
                            let Some(parent) = b.parent else {
                                break;
                            };
                            cur = parent;
                        } else {
                            break;
                        }
                    }
                    let Some((cand_id, delta)) = cand else {
                        continue;
                    };
                    let Some(cand_branch) = scene.branches.get(cand_id) else {
                        continue;
                    };
                    if cand_branch.children.is_empty() || tested.contains(&cand_id) {
                        continue;
                    }
                    if has_translated_or_rigid_ancestor(scene, &changes, cand_id) {
                        continue;
                    }
                    tested.push(cand_id);
                    let cand_new_origin =
                        cand_branch.last_origin().map_or(delta, |prev| prev + delta);
                    let total_offset = scene
                        .base_origin(cand_id, cand_branch)
                        .map_or(scene.subtree_offset(cand_id, cand_branch) + delta, |base| {
                            cand_new_origin - base
                        });
                    let mut all_ok = true;
                    if let Some(d) = scene.draw(cand_id, cand_branch) {
                        let Some(cp) = metadata.get(&cand_id).and_then(|m| m.prepared_layout)
                        else {
                            continue;
                        };
                        if !verify_draw(d, &cp, total_offset) {
                            continue;
                        }
                    }
                    stack.clear();
                    descendants.clear();
                    stack.extend(cand_branch.children.iter().copied());
                    while let Some(cid) = stack.pop() {
                        let Some(cb) = scene.branches.get(cid) else {
                            all_ok = false;
                            break;
                        };
                        if cb.has_rigid_state() {
                            all_ok = false;
                            break;
                        }
                        descendants.push(cid);
                        let node_meta = metadata.get(&cid);
                        if cb.culled() {
                            if !fully_clipped(tree[cid].get().role, node_meta, viewport_rect) {
                                all_ok = false;
                                break;
                            }
                            continue;
                        }
                        if let Some(clip) = cb.clip.as_deref() {
                            if !verify_clip(clip, node_meta, total_offset) {
                                all_ok = false;
                                break;
                            }
                        } else if node_meta
                            .and_then(|m| m.prepared_layout)
                            .is_some_and(|p| p.clips_children)
                        {
                            all_ok = false;
                            break;
                        }
                        if let Some(d) = scene.draw(cid, cb) {
                            let Some(cp) = node_meta.and_then(|m| m.prepared_layout) else {
                                all_ok = false;
                                break;
                            };
                            if !verify_draw(d, &cp, total_offset) {
                                all_ok = false;
                                break;
                            }
                        }
                        stack.extend(cb.children.iter().copied());
                    }
                    if all_ok {
                        translated_roots.push((cand_id, delta));
                        if (changes.set(cand_id, CHANGE_TRANSLATED) & CHANGE_SKIP_GEOM) == 0
                            && metadata.geometry_changed.contains(&cand_id)
                        {
                            skipped_geom_changed += 1;
                        }
                        for &cid in &descendants {
                            if (changes.get(cid) & CHANGE_TRANSLATED) != 0 {
                                translated_roots.retain(|entry| entry.0 != cid);
                                changes.clear_flag(cid, CHANGE_TRANSLATED);
                            }
                            let prev = changes.set(cid, CHANGE_SKIP_GEOM);
                            if (prev & (CHANGE_SKIP_GEOM | CHANGE_TRANSLATED)) == 0
                                && metadata.geometry_changed.contains(&cid)
                            {
                                skipped_geom_changed += 1;
                            }
                        }
                    }
                }
            }
        }

        if skipped_geom_changed < metadata.geometry_changed.len() {
            for &node_id in metadata.geometry_changed.as_slice() {
                if !self.geometry_consumers.contains(&node_id) {
                    continue;
                }
                if (changes.get(node_id) & (CHANGE_OWN | CHANGE_SKIP_GEOM | CHANGE_TRANSLATED)) != 0
                {
                    continue;
                }
                let Some(branch) = scene.branches.get(node_id) else {
                    changes.set(node_id, CHANGE_OWN);
                    continue;
                };
                let draw = scene.draw(node_id, branch);
                if !branch.culled() && draw.is_some_and(|draw| draw.visible) {
                    changes.set(node_id, CHANGE_OWN);
                    continue;
                }
                let node_metadata = metadata.get(&node_id);
                if branch.culled()
                    && fully_clipped(tree[node_id].get().role, node_metadata, viewport_rect)
                {
                    continue;
                }
                let prepared = node_metadata.and_then(|node| node.prepared_layout);
                let has_draw = node_metadata.is_some_and(|node| !node.fragment.ops().is_empty());
                if !branch.culled()
                    && draw.is_none()
                    && branch.clip.is_none()
                    && !has_draw
                    && prepared.is_none_or(|prepared| !prepared.clips_children)
                {
                    continue;
                }
                if branch.clip.is_none()
                    && draw.is_some_and(|draw| !draw.visible)
                    && prepared.is_some_and(|prepared| {
                        !prepared.clips_children
                            && DrawGeometry::new(prepared.size, prepared.local_to_window)
                                .window_bounds()
                                .outward()
                                .is_orthogonal(&viewport_rect)
                    })
                {
                    continue;
                }
                changes.set(node_id, CHANGE_OWN);
            }
        }

        if self.viewport != Some(viewport) {
            for (id, branch) in scene.branches.iter() {
                if branch.culled() || branch.has_draw() {
                    changes.set(id, CHANGE_OWN);
                }
            }
        }
        for id in self.structure_changed.drain() {
            changes.set(id, CHANGE_STRUCTURE);
        }
        for &node_id in changed {
            let in_scene = scene.branches.get(node_id).is_some();
            if (changes.get(node_id) & CHANGE_OWN) != 0 && in_scene {
                continue;
            }
            if !(no_structural_change && in_scene) && !is_scene_node(root, tree, node_id) {
                continue;
            }
            changes.set(node_id, CHANGE_OWN);
            if scene.branches.get(node_id).is_none() {
                changes.set(node_id, CHANGE_STRUCTURE);
                if let Some(parent) = geometry_parent(tree, node_id) {
                    changes.set(parent, CHANGE_STRUCTURE);
                }
            }
        }

        // If any branch currently holds a deferred `subtree_offset` and will
        // not stay on the `is_translated_only` path this frame (or its subtree
        // received non-translation changes), resync it so its bounds and leaves
        // have exact world coordinates again.
        if scene.has_any_subtree_offset() && !changes.touched.is_empty() {
            let mut stack = SmallVec::<[NodeId; 32]>::new();
            let to_resync: SmallVec<[NodeId; 4]> = scene
                .rigid_subtrees
                .keys()
                .copied()
                .filter(|&id| {
                    if !pure_geometry_frame {
                        return true;
                    }
                    let flags = changes.get(id);
                    let stays_translated = (flags & CHANGE_TRANSLATED) != 0
                        && (flags & (CHANGE_OWN | CHANGE_STRUCTURE)) == 0
                        && translated_roots.iter().any(|&(tid, _)| tid == id);
                    if !stays_translated {
                        return true;
                    }
                    stack.clear();
                    if let Some(b) = scene.branches.get(id) {
                        stack.extend(b.children.iter().copied());
                    }
                    while let Some(cid) = stack.pop() {
                        if (changes.get(cid) & (CHANGE_OWN | CHANGE_STRUCTURE)) != 0 {
                            return true;
                        }
                        if let Some(cb) = scene.branches.get(cid) {
                            stack.extend(cb.children.iter().copied());
                        }
                    }
                    false
                })
                .collect();
            for offset_root in to_resync {
                scene.rigid_subtrees.remove(&offset_root);
                stack.clear();
                if let Some(b) = scene.branches.get_mut(offset_root) {
                    b.set_has_rigid_state(false);
                    if let Some(old_bounds) = b.bounds() {
                        damage =
                            Some(damage.map_or(old_bounds, |rect: PxRect| rect.union(&old_bounds)));
                    }
                    stack.extend(b.children.iter().copied());
                }
                translated_roots.retain(|entry| entry.0 != offset_root);
                changes.clear_flag(offset_root, CHANGE_TRANSLATED | CHANGE_SKIP_GEOM);
                changes.set(offset_root, CHANGE_OWN | CHANGE_AGG_DIRTY);
                while let Some(cid) = stack.pop() {
                    if (changes.get(cid) & CHANGE_TRANSLATED) != 0 {
                        translated_roots.retain(|entry| entry.0 != cid);
                    }
                    changes.clear_flag(cid, CHANGE_TRANSLATED | CHANGE_SKIP_GEOM);
                    if let Some(cb) = scene.branches.get(cid) {
                        if cb.has_draw() || cb.clip.is_some() || cb.culled() {
                            changes.set(cid, CHANGE_OWN);
                        } else {
                            changes.set(cid, CHANGE_DIRTY);
                        }
                        stack.extend(cb.children.iter().copied());
                    }
                }
            }
        }

        record_frame_stage(&mut stage_timer, "scene_candidates");

        let mut updated = fast_updated;
        if !changes.touched.is_empty() {
            let mut candidates = std::mem::take(&mut self.scratch_candidates);
            candidates.extend(changes.touched.iter().copied().filter(|&id| {
                let flags = changes.get(id);
                (flags & (CHANGE_DIRTY | CHANGE_AFFECTS_PIXELS)) != 0
            }));
            let mut ordered = std::mem::take(&mut self.scratch_ordered);
            ordered.reserve(candidates.len());
            for node_id in candidates.drain(..) {
                if tree.get(node_id).is_none_or(|node| node.is_removed()) {
                    continue;
                }
                let start = ordered.len();
                let mut ancestor = Some(node_id);
                while let Some(id) = ancestor {
                    let prev = changes.set(id, CHANGE_VISITED);
                    if (prev & CHANGE_VISITED) != 0 {
                        break;
                    }
                    changes.set(id, CHANGE_DIRTY);
                    ancestor = if (prev & CHANGE_STRUCTURE) == 0
                        && let Some(branch) = scene.branches.get(id)
                    {
                        branch.parent
                    } else {
                        geometry_parent(tree, id)
                    };
                    ordered.push((id, ancestor));
                }
                ordered[start..].reverse();
            }
            record_frame_stage(&mut stage_timer, "scene_ancestry");
            updated += ordered.len() as u64;

            for (node_id, parent) in ordered.drain(..).rev() {
                let change_flags = changes.get(node_id);
                let has_structure = (change_flags & CHANGE_STRUCTURE) != 0;
                let has_own = (change_flags & CHANGE_OWN) != 0;
                let is_translated_only =
                    (change_flags & CHANGE_TRANSLATED) != 0 && !has_structure && !has_own;
                let affects_pixels = (change_flags & CHANGE_AFFECTS_PIXELS) != 0;

                if is_translated_only
                    && let Some(&(_, delta)) =
                        translated_roots.iter().find(|&&(tid, _)| tid == node_id)
                    && let Some(new_origin) = metadata
                        .get(&node_id)
                        .and_then(|m| m.prepared_layout)
                        .map(|p| p.local_to_window.translation())
                    && let Some(branch) = scene.branches.get_mut(node_id)
                    && let Some(old_bounds) = branch.bounds()
                {
                    let existing_rigid = scene.rigid_subtrees.get(&node_id).copied();
                    let had_rigid_state = branch.has_rigid_state();
                    let base_origin =
                        existing_rigid.map_or_else(|| branch.last_origin(), |r| r.base_origin);
                    let base_bounds = existing_rigid.map_or(Some(old_bounds), |r| r.base_bounds);
                    let prev_offset = existing_rigid.map_or(PxPosition::ZERO, |r| r.subtree_offset);
                    let new_offset =
                        base_origin.map_or(prev_offset + delta, |base| new_origin - base);
                    let shifted_bounds = shift_rect(base_bounds.unwrap_or(old_bounds), new_offset);
                    damage =
                        Some(damage.map_or(old_bounds, |rect: PxRect| rect.union(&old_bounds)));
                    damage = Some(
                        damage.map_or(shifted_bounds, |rect: PxRect| rect.union(&shifted_bounds)),
                    );
                    branch.parent = parent;
                    branch.set_last_origin(Some(new_origin));
                    branch.set_bounds(Some(shifted_bounds));
                    if new_offset == PxPosition::ZERO {
                        if branch.has_rigid_state() {
                            scene.rigid_subtrees.remove(&node_id);
                            branch.set_has_rigid_state(false);
                        }
                    } else {
                        scene.rigid_subtrees.insert(
                            node_id,
                            RigidSubtreeState {
                                base_bounds,
                                base_origin,
                                subtree_offset: new_offset,
                            },
                        );
                        branch.set_has_rigid_state(true);
                    }
                    if (shifted_bounds != old_bounds || had_rigid_state != branch.has_rigid_state())
                        && let Some(p) = parent
                    {
                        changes.set(p, CHANGE_AGG_DIRTY);
                    }
                    any_changed = true;
                    continue;
                }

                let node = &tree[node_id];
                if has_structure {
                    let mut children = SmallVec::<[NodeId; 1]>::new();
                    for &child in direct_layout_children(node_id, tree).iter() {
                        children.push(child);
                        if let Some(child_branch) = scene.branches.get_mut(child) {
                            child_branch.parent = Some(node_id);
                        }
                    }
                    if let Some(branch) = scene.branches.get_mut(node_id) {
                        branch.children = children;
                    } else {
                        let branch = RetainedBranch {
                            children,
                            ..Default::default()
                        };
                        scene.branches.insert(node_id, branch);
                    }
                } else if scene.branches.get(node_id).is_none() {
                    scene.branches.insert(node_id, RetainedBranch::default());
                }

                // Update own fields (draw, clip, culled, last_origin).
                let had_rigid_state;
                {
                    let branch = scene.branches.get_mut(node_id).expect("branch inserted");
                    if affects_pixels && let Some(bounds) = branch.bounds() {
                        damage = Some(damage.map_or(bounds, |rect: PxRect| rect.union(&bounds)));
                    }
                    branch.parent = parent;
                    had_rigid_state = branch.has_rigid_state();
                    let was_consumer =
                        branch.has_draw() || branch.clip.is_some() || branch.culled();
                    let node_metadata = metadata.get(&node_id);
                    if has_own {
                        let fragment_changed = (!changed.is_empty() && changed.contains(&node_id))
                            || (!metadata.paint_changed.is_empty()
                                && metadata.paint_changed.contains(&node_id));
                        let prepared = node_metadata.and_then(|metadata| metadata.prepared_layout);
                        if let Some(prepared) = prepared
                            && let Some(node_meta) = node_metadata
                            && !node_meta.fragment.ops().is_empty()
                        {
                            let geometry =
                                DrawGeometry::new(prepared.size, prepared.local_to_window);
                            let window_bounds = geometry.window_bounds().outward();
                            let visible = geometry.local_size.width.0 > 0
                                && geometry.local_size.height.0 > 0
                                && !window_bounds.is_orthogonal(&viewport_rect);
                            if !fragment_changed
                                && branch.has_draw()
                                && let Some(existing_draw) = scene.draws.get_mut(node_id)
                            {
                                let bounds = if visible {
                                    fragment_bounds_with_window_bounds(
                                        &existing_draw.fragment,
                                        geometry,
                                        window_bounds,
                                        viewport_rect,
                                    )
                                } else {
                                    None
                                };
                                if existing_draw.opacity != prepared.cumulative_opacity {
                                    existing_draw.opacity = prepared.cumulative_opacity;
                                    existing_draw.partial_redraw = prepared.cumulative_opacity
                                        == 1.0
                                        && existing_draw.fragment.supports_partial_redraw();
                                }
                                existing_draw.geometry = geometry;
                                existing_draw.visible = visible;
                                existing_draw.bounds = bounds;
                            } else {
                                let fragment = node_meta.fragment.clone();
                                let ops = fragment.ops();
                                let (bounds, relative_region_only) = if visible {
                                    if ops.len() == 1 {
                                        let op = &ops[0];
                                        if op.size_override.is_some()
                                            || op.position_override.is_some()
                                        {
                                            op_bounds_and_relative_override(
                                                op,
                                                geometry,
                                                viewport_rect,
                                            )
                                        } else {
                                            op_bounds_and_relative(
                                                op,
                                                geometry,
                                                window_bounds,
                                                viewport_rect,
                                            )
                                        }
                                    } else {
                                        fragment_bounds_and_relative(
                                            &fragment,
                                            geometry,
                                            window_bounds,
                                            viewport_rect,
                                        )
                                    }
                                } else {
                                    (None, fragment_is_relative_region_only(&fragment))
                                };
                                let partial_redraw = prepared.cumulative_opacity == 1.0
                                    && fragment.supports_partial_redraw();
                                if branch.has_draw()
                                    && let Some(existing_draw) = scene.draws.get_mut(node_id)
                                {
                                    existing_draw.partial_redraw = partial_redraw;
                                    existing_draw.relative_region_only = relative_region_only;
                                    existing_draw.bounds = bounds;
                                    existing_draw.fragment = fragment;
                                    existing_draw.geometry = geometry;
                                    existing_draw.opacity = prepared.cumulative_opacity;
                                    existing_draw.visible = visible;
                                } else {
                                    scene.draws.insert(
                                        node_id,
                                        SceneDraw {
                                            partial_redraw,
                                            relative_region_only,
                                            bounds,
                                            fragment,
                                            geometry,
                                            opacity: prepared.cumulative_opacity,
                                            visible,
                                        },
                                    );
                                    branch.set_has_draw(true);
                                }
                            }
                        } else if branch.has_draw() {
                            scene.draws.remove(node_id);
                            branch.set_has_draw(false);
                        }
                        let clip = prepared
                            .filter(|prepared| prepared.clips_children)
                            .map(|_| {
                                node_metadata
                                    .and_then(|metadata| metadata.prepared_clip_region())
                                    .copied()
                                    .map_or_else(
                                        || {
                                            SceneClip::Rect(
                                                node_metadata
                                                    .and_then(|metadata| {
                                                        metadata.child_clip_bounds()
                                                    })
                                                    .map(crate::FloatRect::outward)
                                                    .unwrap_or(PxRect::ZERO),
                                            )
                                        },
                                        SceneClip::Shape,
                                    )
                            });
                        if branch.clip.as_deref() != clip.as_ref() {
                            branch.clip = clip.map(Arc::new);
                        }
                    }
                    branch.set_culled(fully_clipped(node.get().role, node_metadata, viewport_rect));
                    let origin = node_metadata
                        .and_then(|m| m.prepared_layout)
                        .map(|p| p.local_to_window.translation());
                    branch.set_last_origin(origin);
                    if branch.has_rigid_state() {
                        scene.rigid_subtrees.remove(&node_id);
                        branch.set_has_rigid_state(false);
                    }
                    let is_consumer = branch.has_draw() || branch.clip.is_some() || branch.culled();
                    if is_consumer != was_consumer {
                        if is_consumer {
                            self.geometry_consumers.insert(node_id);
                        } else {
                            self.geometry_consumers.remove(&node_id);
                        }
                    }
                    if branch.children.is_empty() {
                        let old_summary = (
                            branch.bounds(),
                            branch.partial_redraw(),
                            branch.has_output(),
                            branch.subtree_all_visible(),
                            branch.subtree_rigid_translatable(),
                        );
                        let new_summary = if branch.culled() {
                            (None, true, false, false, false)
                        } else {
                            let draw = if branch.has_draw() {
                                scene.draws.get(node_id)
                            } else {
                                None
                            };
                            let visible_draw = draw.filter(|d| d.visible);
                            let bounds = visible_draw.and_then(|d| d.bounds);
                            let has_output = visible_draw.is_some();
                            (
                                if has_output { bounds } else { None },
                                visible_draw.is_none_or(|d| d.partial_redraw),
                                has_output,
                                branch.clip.is_none() && draw.is_none_or(|d| d.visible),
                                branch.clip.is_none()
                                    && draw.is_none_or(|d| {
                                        d.relative_region_only
                                            && d.geometry.local_to_window.scale() == 1.0
                                    }),
                            )
                        };
                        branch.set_bounds(new_summary.0);
                        branch.set_partial_redraw(new_summary.1);
                        branch.set_has_output(new_summary.2);
                        branch.set_subtree_all_visible(new_summary.3);
                        branch.set_subtree_rigid_translatable(new_summary.4);
                        if (has_structure || had_rigid_state || new_summary != old_summary)
                            && let Some(p) = parent
                        {
                            changes.set(p, CHANGE_AGG_DIRTY);
                        }
                        any_changed = true;
                        if affects_pixels && let Some(bounds) = branch.bounds() {
                            damage =
                                Some(damage.map_or(bounds, |rect: PxRect| rect.union(&bounds)));
                        }
                        continue;
                    }
                }

                // Recompute aggregate bounds, partial_redraw, has_output, subtree_all_visible
                // for container branches only when structure, own state, or a child summary changed.
                if has_structure
                    || has_own
                    || had_rigid_state
                    || (change_flags & CHANGE_AGG_DIRTY) != 0
                {
                    let (
                        new_bounds,
                        new_partial_redraw,
                        new_has_output,
                        new_all_visible,
                        new_rigid_translatable,
                    ) = {
                        let branch = scene.branches.get(node_id).expect("branch present");
                        if branch.culled() {
                            (None, true, false, false, false)
                        } else {
                            let draw = scene.draw(node_id, branch);
                            let visible_draw = draw.filter(|d| d.visible);
                            let mut bounds = visible_draw.and_then(|d| d.bounds);
                            let mut partial_redraw = visible_draw.is_none_or(|d| d.partial_redraw);
                            let mut has_output = visible_draw.is_some();
                            let mut all_visible =
                                branch.clip.is_none() && draw.is_none_or(|d| d.visible);
                            let mut rigid_translatable = branch.clip.is_none()
                                && draw.is_none_or(|d| {
                                    d.relative_region_only
                                        && d.geometry.local_to_window.scale() == 1.0
                                });
                            for &cid in &branch.children {
                                if let Some(cb) = scene.branches.get(cid) {
                                    all_visible &= cb.subtree_all_visible();
                                    rigid_translatable &=
                                        cb.subtree_rigid_translatable() && !cb.has_rigid_state();
                                    if !cb.culled() && cb.has_output() {
                                        has_output = true;
                                        partial_redraw &= cb.partial_redraw();
                                        if let Some(cb_bounds) = cb.bounds() {
                                            bounds = Some(bounds.map_or(cb_bounds, |b: PxRect| {
                                                b.union(&cb_bounds)
                                            }));
                                        }
                                    }
                                }
                            }
                            if !has_output {
                                (None, true, false, all_visible, rigid_translatable)
                            } else {
                                (
                                    bounds,
                                    partial_redraw,
                                    true,
                                    all_visible,
                                    rigid_translatable,
                                )
                            }
                        }
                    };

                    let branch = scene.branches.get_mut(node_id).expect("branch present");
                    let old_summary = (
                        branch.bounds(),
                        branch.partial_redraw(),
                        branch.has_output(),
                        branch.subtree_all_visible(),
                        branch.subtree_rigid_translatable(),
                    );
                    let new_summary = (
                        new_bounds,
                        new_partial_redraw,
                        new_has_output,
                        new_all_visible,
                        new_rigid_translatable,
                    );
                    branch.set_bounds(new_bounds);
                    branch.set_partial_redraw(new_partial_redraw);
                    branch.set_has_output(new_has_output);
                    branch.set_subtree_all_visible(new_all_visible);
                    branch.set_subtree_rigid_translatable(new_rigid_translatable);
                    if (has_structure || had_rigid_state || new_summary != old_summary)
                        && let Some(p) = parent
                    {
                        changes.set(p, CHANGE_AGG_DIRTY);
                    }
                    any_changed = true;
                    if affects_pixels && let Some(bounds) = branch.bounds() {
                        damage = Some(damage.map_or(bounds, |rect: PxRect| rect.union(&bounds)));
                    }
                }
            }

            const MAX_SCRATCH_CAPACITY: usize = 65_536;
            if candidates.capacity() <= MAX_SCRATCH_CAPACITY {
                self.scratch_candidates = candidates;
            }
            if ordered.capacity() <= MAX_SCRATCH_CAPACITY {
                self.scratch_ordered = ordered;
            }
        }

        if !removed.is_empty() {
            scene.branches.trim_spare_capacity();
        }
        record_frame_stage(&mut stage_timer, "scene_branches");

        let partial_redraw = scene.compute_partial_redraw();
        scene.partial_redraw = partial_redraw;
        let has_output = scene.has_any_output();

        let flat_capacity = previous_flat_capacity.unwrap_or(metadata.paint_changed.len());
        let next_graph = if !has_output {
            RenderGraphBuilder::with_capacity(0).finish()
        } else if partial_redraw {
            RenderGraph::from_partial_scene(Arc::clone(&self.scene), flat_capacity)
        } else {
            let mut builder = RenderGraphBuilder::with_capacity(flat_capacity);
            self.scene.emit(&mut builder, None);
            builder.finish()
        };
        self.graph = Some(next_graph);
        record_frame_stage(&mut stage_timer, "scene_emit");
        self.viewport = Some(viewport);

        let graph = self
            .graph
            .as_ref()
            .expect("frame scene is initialized")
            .clone()
            .with_damage_token(
                (!full).then_some(if any_changed {
                    damage
                        .and_then(|rect| rect.intersection(&viewport_rect))
                        .unwrap_or(PxRect::ZERO)
                } else {
                    PxRect::ZERO
                }),
                previous_token,
            );
        const MAX_SCRATCH_CAPACITY: usize = 65_536;
        changes.trim(MAX_SCRATCH_CAPACITY);
        self.scratch_changes = changes;
        (graph, updated)
    }
}

#[inline]
fn fragment_bounds_in_base_coords(
    fragment: &crate::render_graph::RenderFragment,
    geometry: DrawGeometry,
    shift: ShiftDelta,
    viewport: PxRect,
) -> Option<PxRect> {
    let window_bounds = geometry.window_bounds().outward();
    let mut bounds: Option<PxRect> = None;
    for op in fragment.ops() {
        let has_override = op.size_override.is_some() || op.position_override.is_some();
        let op_rect = if !has_override {
            match &op.command {
                Command::Draw(command) => match command.draw_region() {
                    DrawRegion::PaddedLocal(padding) => {
                        if padding.top.0 == 0
                            && padding.bottom.0 == 0
                            && padding.left.0 == 0
                            && padding.right.0 == 0
                        {
                            Some(window_bounds)
                        } else {
                            Some(geometry.padded_window_bounds(padding).outward())
                        }
                    }
                    DrawRegion::Global | DrawRegion::Absolute(_) => None,
                },
                Command::Compute(_) | Command::PlatformView(_) => Some(window_bounds),
                _ => None,
            }
        } else {
            let op_geom = DrawGeometry::new(
                op.size_override.unwrap_or(geometry.local_size),
                op.position_override
                    .map_or(geometry.local_to_window, |pos| {
                        geometry.local_to_window.with_local_origin(pos)
                    }),
            );
            match &op.command {
                Command::Draw(command) => match command.draw_region() {
                    DrawRegion::PaddedLocal(padding) => {
                        Some(op_geom.padded_window_bounds(padding).outward())
                    }
                    DrawRegion::Global | DrawRegion::Absolute(_) => None,
                },
                Command::Compute(_) | Command::PlatformView(_) => {
                    Some(op_geom.window_bounds().outward())
                }
                _ => None,
            }
        };
        if let Some(rect) = op_rect
            && !shift.shift_rect(rect).is_orthogonal(&viewport)
        {
            bounds = Some(bounds.map_or(rect, |acc: PxRect| acc.union(&rect)));
        }
    }
    bounds
}

#[inline]
fn op_bounds(
    op: &crate::render_graph::RenderFragmentOp,
    geometry: DrawGeometry,
    viewport: PxRect,
) -> Option<PxRect> {
    let geometry = if op.size_override.is_none() && op.position_override.is_none() {
        geometry
    } else {
        DrawGeometry::new(
            op.size_override.unwrap_or(geometry.local_size),
            op.position_override
                .map_or(geometry.local_to_window, |pos| {
                    geometry.local_to_window.with_local_origin(pos)
                }),
        )
    };
    let bounds = match &op.command {
        Command::Draw(command) => match command.draw_region() {
            DrawRegion::Global => viewport,
            DrawRegion::Absolute(rect) => rect,
            DrawRegion::PaddedLocal(padding) => geometry.padded_window_bounds(padding).outward(),
        },
        Command::Compute(_) => geometry.window_bounds().outward(),
        Command::PlatformView(_) => geometry.window_bounds().outward(),
        _ => return None,
    };
    (!bounds.is_orthogonal(&viewport)).then_some(bounds)
}

#[inline]
fn op_bounds_with_window_bounds(
    op: &crate::render_graph::RenderFragmentOp,
    geometry: DrawGeometry,
    window_bounds: PxRect,
    viewport: PxRect,
) -> Option<PxRect> {
    let has_override = op.size_override.is_some() || op.position_override.is_some();
    if !has_override {
        let bounds = match &op.command {
            Command::Draw(command) => match command.draw_region() {
                DrawRegion::Global => viewport,
                DrawRegion::Absolute(rect) => rect,
                DrawRegion::PaddedLocal(padding) => {
                    if padding.top.0 == 0
                        && padding.bottom.0 == 0
                        && padding.left.0 == 0
                        && padding.right.0 == 0
                    {
                        window_bounds
                    } else {
                        geometry.padded_window_bounds(padding).outward()
                    }
                }
            },
            Command::Compute(_) | Command::PlatformView(_) => window_bounds,
            _ => return None,
        };
        return (!bounds.is_orthogonal(&viewport)).then_some(bounds);
    }
    op_bounds(op, geometry, viewport)
}

#[inline]
fn op_bounds_and_relative(
    op: &crate::render_graph::RenderFragmentOp,
    geometry: DrawGeometry,
    window_bounds: PxRect,
    viewport: PxRect,
) -> (Option<PxRect>, bool) {
    let has_override = op.size_override.is_some() || op.position_override.is_some();
    if !has_override {
        let (bounds, relative) = match &op.command {
            Command::Draw(command) => match command.draw_region() {
                DrawRegion::Global => (viewport, false),
                DrawRegion::Absolute(rect) => (rect, false),
                DrawRegion::PaddedLocal(padding) => {
                    let b = if padding.top.0 == 0
                        && padding.bottom.0 == 0
                        && padding.left.0 == 0
                        && padding.right.0 == 0
                    {
                        window_bounds
                    } else {
                        geometry.padded_window_bounds(padding).outward()
                    };
                    (b, true)
                }
            },
            Command::Compute(_) | Command::PlatformView(_) => (window_bounds, true),
            _ => return (None, true),
        };
        return (
            (!bounds.is_orthogonal(&viewport)).then_some(bounds),
            relative,
        );
    }
    op_bounds_and_relative_override(op, geometry, viewport)
}

#[inline]
fn op_bounds_and_relative_override(
    op: &crate::render_graph::RenderFragmentOp,
    geometry: DrawGeometry,
    viewport: PxRect,
) -> (Option<PxRect>, bool) {
    let (bounds, relative) = match &op.command {
        Command::Draw(command) => match command.draw_region() {
            DrawRegion::Global => (viewport, false),
            DrawRegion::Absolute(rect) => (rect, false),
            DrawRegion::PaddedLocal(padding) => {
                let scale = geometry.local_to_window.scale();
                let size = op.size_override.unwrap_or(geometry.local_size);
                let b = if scale == 1.0
                    && padding.top.0 == 0
                    && padding.bottom.0 == 0
                    && padding.left.0 == 0
                    && padding.right.0 == 0
                {
                    let origin = match op.position_override {
                        Some(pos) => geometry.local_to_window.translation() + pos,
                        None => geometry.local_to_window.translation(),
                    };
                    crate::FloatRect::from_position_size(origin, size).outward()
                } else {
                    let eff = DrawGeometry::new(
                        size,
                        op.position_override
                            .map_or(geometry.local_to_window, |pos| {
                                geometry.local_to_window.with_local_origin(pos)
                            }),
                    );
                    eff.padded_window_bounds(padding).outward()
                };
                (b, true)
            }
        },
        Command::Compute(_) | Command::PlatformView(_) => {
            let size = op.size_override.unwrap_or(geometry.local_size);
            let b = if geometry.local_to_window.scale() == 1.0 {
                let origin = match op.position_override {
                    Some(pos) => geometry.local_to_window.translation() + pos,
                    None => geometry.local_to_window.translation(),
                };
                crate::FloatRect::from_position_size(origin, size).outward()
            } else {
                let eff = DrawGeometry::new(
                    size,
                    op.position_override
                        .map_or(geometry.local_to_window, |pos| {
                            geometry.local_to_window.with_local_origin(pos)
                        }),
                );
                eff.window_bounds().outward()
            };
            (b, true)
        }
        _ => return (None, true),
    };
    (
        (!bounds.is_orthogonal(&viewport)).then_some(bounds),
        relative,
    )
}

#[inline]
fn fragment_bounds_and_relative(
    fragment: &RenderFragment,
    geometry: DrawGeometry,
    window_bounds: PxRect,
    viewport: PxRect,
) -> (Option<PxRect>, bool) {
    let ops = fragment.ops();
    if ops.len() == 1 {
        return op_bounds_and_relative(&ops[0], geometry, window_bounds, viewport);
    }
    let mut bounds: Option<PxRect> = None;
    let mut relative = true;
    for op in ops {
        let (op_b, op_rel) = op_bounds_and_relative(op, geometry, window_bounds, viewport);
        relative &= op_rel;
        if let Some(b) = op_b {
            bounds = Some(bounds.map_or(b, |acc| acc.union(&b)));
        }
    }
    (bounds, relative)
}

#[inline]
fn fragment_bounds_with_window_bounds(
    fragment: &RenderFragment,
    geometry: DrawGeometry,
    window_bounds: PxRect,
    viewport: PxRect,
) -> Option<PxRect> {
    let ops = fragment.ops();
    if ops.len() == 1 {
        return op_bounds_with_window_bounds(&ops[0], geometry, window_bounds, viewport);
    }
    ops.iter()
        .filter_map(|op| op_bounds_with_window_bounds(op, geometry, window_bounds, viewport))
        .reduce(|a, b| a.union(&b))
}

fn is_scene_node(root: NodeId, tree: &ComponentNodeTree, id: NodeId) -> bool {
    tree.get(id).is_some_and(|node| {
        !node.is_removed() && (id == root || node.get().role == NodeRole::Layout)
    })
}

fn fully_clipped(
    role: NodeRole,
    metadata: Option<&ComponentNodeMetaData>,
    viewport: PxRect,
) -> bool {
    (role == NodeRole::Layout && metadata.is_none_or(|node| node.abs_position.is_none()))
        || metadata
            .filter(|node| node.prepared_layout.is_some())
            .and_then(|node| node.child_clip_bounds())
            .is_some_and(|bounds| {
                bounds.width <= 0.0
                    || bounds.height <= 0.0
                    || bounds.outward().is_orthogonal(&viewport)
            })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Px, RuntimeSession,
        component_tree::{
            ComponentNode, ComponentTree, ComputedData, node::place_node, populate_layout_metadata,
        },
        render::DrawCommand,
        runtime::TesseraRuntime,
    };

    #[derive(Clone)]
    struct Marker(u32);

    impl DrawCommand for Marker {
        fn supports_partial_redraw(&self) -> bool {
            true
        }

        fn apply_opacity(&mut self, _: f32) {}
    }

    fn drawing(graph: &RenderGraph) -> Vec<(u32, PxPosition)> {
        graph
            .ops()
            .iter()
            .filter_map(|op| {
                let marker = op.command.downcast_draw_ref::<Marker>()?;
                Some((marker.0, op.geometry.window_origin()))
            })
            .collect()
    }

    #[test]
    fn local_damage_keeps_ancestor_shape_clips_and_can_expand_the_full_scene() {
        let session = RuntimeSession::new();
        let _runtime_scope = session.enter();
        let mut tree = ComponentTree::new();
        let root = tree.add_node(ComponentNode::new("root", NodeRole::Layout));
        let clip = tree.add_node(ComponentNode::new("clip", NodeRole::Layout));
        let changed = tree.add_node(ComponentNode::new("changed", NodeRole::Layout));
        tree.pop_node();
        tree.pop_node();
        let outside = tree.add_node(ComponentNode::new("outside", NodeRole::Layout));
        tree.pop_node();
        tree.pop_node();

        let zero = PxPosition::ZERO;
        let far = PxPosition::new(Px(64), Px(64));
        for (id, size, position) in [
            (root, 100, zero),
            (clip, 16, zero),
            (changed, 16, zero),
            (outside, 16, far),
        ] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: Px(size),
                height: Px(size),
            });
            metadata.rel_position = Some(position);
        }
        let clip_metadata = tree.metadatas.entry_or_default(clip);
        clip_metadata.clips_children = true;
        let original_clip = ClipRegion {
            position: zero,
            size: [16.0, 16.0],
            shape: crate::render::ClipShape::RoundedRectangle {
                radii: [3.0; 4],
                exponents: [2.0; 4],
            },
        };
        clip_metadata.set_clip_region(Some(original_clip));
        tree.metadatas
            .entry_or_default(changed)
            .fragment
            .push_draw_command(Marker(1));
        tree.metadatas
            .entry_or_default(outside)
            .fragment
            .push_draw_command(Marker(2));

        let viewport = PxSize::new(Px(100), Px(100));
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let mut scene = FrameScene::default();
        let (previous, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &root.descendants(&tree.tree).collect(),
            &HashSet::default(),
            viewport,
        );
        tree.metadatas.geometry_changed.clear();
        let fragment = &mut tree.metadatas.entry_or_default(changed).fragment;
        fragment.clear();
        fragment.push_draw_command(Marker(3));
        tree.metadatas.paint_changed.insert(changed);
        let (graph, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &HashSet::default(),
            &HashSet::default(),
            viewport,
        );

        let damage = graph.damage_since(Some(&previous)).expect("local damage");
        let regional = graph.for_damage(damage).expect("regional graph");
        assert!(matches!(
            regional.ops(),
            [
                crate::render_graph::RenderGraphOp {
                    command: Command::ShapeClipPush(_),
                    ..
                },
                crate::render_graph::RenderGraphOp {
                    command: Command::Draw(_),
                    ..
                },
                crate::render_graph::RenderGraphOp {
                    command: Command::ClipPop,
                    ..
                },
            ]
        ));
        assert_eq!(drawing(&regional), [(3, zero)]);
        let new_clip = ClipRegion {
            shape: crate::render::ClipShape::Ellipse,
            ..original_clip
        };
        tree.metadatas
            .entry_or_default(clip)
            .set_clip_region(Some(new_clip));
        tree.metadatas.mark_geometry_dirty(clip);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let (updated, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &HashSet::default(),
            &HashSet::default(),
            viewport,
        );

        assert_eq!(graph.damage_since(None), None);
        assert!(matches!(
            &graph.ops()[0].command,
            Command::ShapeClipPush(clip) if *clip == original_clip
        ));
        assert!(matches!(
            &updated.ops()[0].command,
            Command::ShapeClipPush(clip) if *clip == new_clip
        ));
        assert_eq!(drawing(&graph), [(3, zero), (2, far)]);
    }

    #[test]
    fn popup_layers_draw_after_later_siblings_outside_anchor_clips_and_restack() {
        let session = RuntimeSession::new();
        let _runtime_scope = session.enter();
        let mut tree = ComponentTree::new();
        let popup_node = |name, sequence| {
            let mut node = ComponentNode::new(name, NodeRole::Layout);
            node.extras_mut().popup = Some(Box::new(crate::popup::PopupConfig {
                position: Box::new(crate::popup::WindowOrigin),
                modal: false,
                interactive: true,
                dismiss_on_outside_press: true,
                dismiss_on_escape: true,
                dismiss_on_back: true,
                on_dismiss_request: None,
                on_back_preview: None,
                sequence,
            }));
            node
        };
        let root = tree.add_node(ComponentNode::new("root", NodeRole::Layout));
        let anchor = tree.add_node(ComponentNode::new("anchor", NodeRole::Layout));
        let first = tree.add_node(popup_node("first", 1));
        tree.pop_node();
        let second = tree.add_node(popup_node("second", 2));
        tree.pop_node();
        tree.pop_node();
        let sibling = tree.add_node(ComponentNode::new("sibling", NodeRole::Layout));
        tree.pop_node();
        tree.pop_node();

        let zero = PxPosition::ZERO;
        let below = PxPosition::new(Px(0), Px(4));
        for (id, marker, position) in [
            (root, None, Some(zero)),
            (anchor, Some(0), Some(zero)),
            (first, Some(1), None),
            (second, Some(3), None),
            (sibling, Some(2), Some(below)),
        ] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: Px(16),
                height: Px(16),
            });
            metadata.rel_position = position;
            if let Some(marker) = marker {
                metadata.fragment.push_draw_command(Marker(marker));
            }
        }
        tree.metadatas.entry_or_default(anchor).clips_children = true;
        tree.metadatas.entry_or_default(anchor).computed_data = Some(ComputedData {
            width: Px(4),
            height: Px(4),
        });
        let viewport = PxSize::new(Px(100), Px(100));
        let frame = |tree: &mut ComponentTree, popups: &[NodeId]| {
            crate::component_tree::populate_layers(
                root,
                popups,
                viewport,
                &tree.tree,
                &mut tree.metadatas,
            );
            let changed = root.descendants(&tree.tree).collect();
            tree.frame_scene.set_popups(popups);
            let (graph, _) = tree.frame_scene.update(
                root,
                &tree.tree,
                &tree.metadatas,
                &changed,
                &HashSet::default(),
                viewport,
            );
            tree.metadatas.geometry_changed.clear();
            graph
        };

        let graph = frame(&mut tree, &[first, second]);
        assert_eq!(
            drawing(&graph),
            [(0, zero), (2, below), (1, zero), (3, zero)]
        );
        let clip_pop = graph
            .ops()
            .iter()
            .position(|op| matches!(op.command, Command::ClipPop))
            .expect("anchor clip");
        let popup_draw = graph
            .ops()
            .iter()
            .position(|op| {
                op.command
                    .downcast_draw_ref::<Marker>()
                    .is_some_and(|m| m.0 == 1)
            })
            .expect("popup draw");
        assert!(clip_pop < popup_draw);

        let restacked = frame(&mut tree, &[second, first]);
        assert_eq!(restacked.damage_since(Some(&graph)), None);
        assert_eq!(
            drawing(&restacked),
            [(0, zero), (2, below), (3, zero), (1, zero)]
        );
    }

    #[test]
    fn retained_scene_preserves_draw_order_and_geometry_across_child_count_changes() {
        let session = RuntimeSession::new();
        let _runtime_scope = session.enter();
        TesseraRuntime::with_mut(|runtime| {
            let tree = &mut runtime.component_tree;
            let root = tree.add_node(ComponentNode::new("root", NodeRole::Layout));
            let wrapper = tree.add_node(ComponentNode::new("wrapper", NodeRole::Group));
            let first = tree.add_node(ComponentNode::new("first", NodeRole::Layout));
            tree.pop_node();
            tree.pop_node();
            let second = tree.add_node(ComponentNode::new("second", NodeRole::Layout));
            tree.pop_node();
            tree.pop_node();
            let viewport = PxSize::new(Px(100), Px(100));
            for (id, value) in [(root, 0), (first, 1), (second, 2)] {
                let metadata = tree.metadatas.entry_or_default(id);
                metadata.computed_data = Some(ComputedData {
                    width: Px(16),
                    height: Px(16),
                });
                metadata.rel_position = Some(PxPosition::ZERO);
                metadata.fragment.push_draw_command(Marker(value));
            }
            let frame = |tree: &mut ComponentTree, changed: &[NodeId], removed: &[NodeId]| {
                populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
                let (graph, _) = tree.frame_scene.update(
                    root,
                    &tree.tree,
                    &tree.metadatas,
                    &changed.iter().copied().collect(),
                    &removed.iter().copied().collect(),
                    viewport,
                );
                tree.metadatas.geometry_changed.clear();
                graph
            };

            let initial = frame(tree, &[root, wrapper, first, second], &[]);
            let previous_root = Arc::clone(&tree.frame_scene.scene);
            let zero = PxPosition::ZERO;
            assert_eq!(drawing(&initial), [(0, zero), (1, zero), (2, zero)]);

            let translated = PxPosition::new(Px(20), Px(0));
            place_node(second, translated, 0, &mut tree.metadatas);
            let moved = frame(tree, &[], &[]);
            assert_eq!(drawing(&moved), [(0, zero), (1, zero), (2, translated)]);

            root.append(wrapper, &mut tree.tree);
            tree.refresh_layout_children(root);
            let reordered_wrapper = frame(tree, &[], &[]);
            assert_eq!(
                drawing(&reordered_wrapper),
                [(0, zero), (2, translated), (1, zero)]
            );

            first.detach(&mut tree.tree);
            tree.refresh_layout_children(wrapper);
            tree.refresh_layout_children(root);
            let one_child = frame(tree, &[], &[first]);
            assert_eq!(drawing(&one_child), [(0, zero), (2, translated)]);

            root.append(first, &mut tree.tree);
            tree.refresh_layout_children(root);
            let reordered = frame(tree, &[first], &[]);
            assert_eq!(drawing(&reordered), [(0, zero), (2, translated), (1, zero)]);

            let offset = PxPosition::new(Px(4), Px(0));
            tree.metadatas.entry_or_default(first).fragment.ops_mut()[0].position_override =
                Some(offset);
            let repainted = frame(tree, &[first], &[]);
            assert_eq!(
                repainted.damage_since(Some(&reordered)),
                Some(PxRect::new(Px::ZERO, Px::ZERO, Px(20), Px(16)))
            );
            assert_eq!(
                drawing(&repainted),
                [(0, zero), (2, translated), (1, offset)]
            );

            tree.metadatas.remove(&first);
            first.remove_subtree(&mut tree.tree);
            let replacement = tree
                .tree
                .new_node(ComponentNode::new("replacement", NodeRole::Layout));
            root.append(replacement, &mut tree.tree);
            tree.refresh_layout_children(root);
            let metadata = tree.metadatas.entry_or_default(replacement);
            metadata.computed_data = Some(ComputedData {
                width: Px(16),
                height: Px(16),
            });
            metadata.rel_position = Some(zero);
            metadata.fragment.push_draw_command(Marker(3));
            assert!(tree.metadatas.remove(&first).is_none());
            let recycled = frame(tree, &[replacement], &[first]);
            assert_eq!(drawing(&recycled), [(0, zero), (2, translated), (3, zero)]);

            let mut builder = RenderGraphBuilder::new();
            previous_root.emit(&mut builder, None);
            assert_eq!(
                drawing(&builder.finish()),
                [(0, zero), (1, zero), (2, zero)]
            );
        });
    }

    #[test]
    fn recycled_node_slot_replaces_removed_parent_branch_in_same_frame() {
        let session = RuntimeSession::new();
        let _runtime_scope = session.enter();
        let mut tree = ComponentTree::new();
        let root = tree.add_node(ComponentNode::new("root", NodeRole::Layout));
        let old_parent = tree.add_node(ComponentNode::new("old_parent", NodeRole::Layout));
        let old_child = tree.add_node(ComponentNode::new("old_child", NodeRole::Layout));
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();

        let zero = PxPosition::ZERO;
        let viewport = PxSize::new(Px(100), Px(100));
        for (id, marker) in [(root, 0), (old_parent, 1), (old_child, 2)] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: Px(16),
                height: Px(16),
            });
            metadata.rel_position = Some(zero);
            metadata.fragment.push_draw_command(Marker(marker));
        }
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let mut scene = FrameScene::default();
        let initial_changed: HashSet<NodeId> = root.descendants(&tree.tree).collect();
        let (initial, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &initial_changed,
            &HashSet::default(),
            viewport,
        );
        assert_eq!(drawing(&initial), [(0, zero), (1, zero), (2, zero)]);
        tree.metadatas.geometry_changed.clear();

        // The removed child dirties its old parent's branch. When the arena
        // recycles that parent's slot for a new node in the same frame, the
        // replacement's own paint and structure changes must still be applied.
        tree.metadatas.remove(&old_child);
        tree.metadatas.remove(&old_parent);
        old_parent.remove_subtree(&mut tree.tree);
        let filler = tree
            .tree
            .new_node(ComponentNode::new("filler", NodeRole::Layout));
        let replacement = tree
            .tree
            .new_node(ComponentNode::new("replacement", NodeRole::Layout));
        assert_eq!(usize::from(filler), usize::from(old_child));
        assert_eq!(usize::from(replacement), usize::from(old_parent));
        assert_ne!(replacement, old_parent);
        root.append(replacement, &mut tree.tree);
        tree.refresh_layout_children(root);
        let metadata = tree.metadatas.entry_or_default(replacement);
        metadata.computed_data = Some(ComputedData {
            width: Px(16),
            height: Px(16),
        });
        metadata.rel_position = Some(zero);
        metadata.fragment.push_draw_command(Marker(3));
        tree.metadatas.paint_changed.insert(replacement);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let changed: HashSet<NodeId> = [replacement].into_iter().collect();
        let removed: HashSet<NodeId> = [old_parent, old_child].into_iter().collect();
        let (recycled, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &changed,
            &removed,
            viewport,
        );
        assert_eq!(drawing(&recycled), [(0, zero), (3, zero)]);
    }

    #[test]
    fn rigid_translation_fast_path_supports_clipped_subtrees() {
        let session = RuntimeSession::new();
        let _runtime_scope = session.enter();
        let mut tree = ComponentTree::new();
        let root = tree.add_node(ComponentNode::new("root", NodeRole::Layout));
        let scroller = tree.add_node(ComponentNode::new("scroller", NodeRole::Layout));
        let rect_clip = tree.add_node(ComponentNode::new("rect_clip", NodeRole::Layout));
        let rect_child = tree.add_node(ComponentNode::new("rect_child", NodeRole::Layout));
        tree.pop_node();
        tree.pop_node();
        let shape_clip = tree.add_node(ComponentNode::new("shape_clip", NodeRole::Layout));
        let shape_child = tree.add_node(ComponentNode::new("shape_child", NodeRole::Layout));
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();

        let viewport = PxSize::new(Px(200), Px(400));
        for (id, pos, size) in [
            (root, PxPosition::ZERO, viewport),
            (
                scroller,
                PxPosition::new(Px(0), Px(10)),
                PxSize::new(Px(200), Px(200)),
            ),
            (
                rect_clip,
                PxPosition::new(Px(10), Px(10)),
                PxSize::new(Px(80), Px(80)),
            ),
            (
                rect_child,
                PxPosition::new(Px(4), Px(4)),
                PxSize::new(Px(20), Px(20)),
            ),
            (
                shape_clip,
                PxPosition::new(Px(10), Px(100)),
                PxSize::new(Px(80), Px(80)),
            ),
            (
                shape_child,
                PxPosition::new(Px(4), Px(4)),
                PxSize::new(Px(20), Px(20)),
            ),
        ] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: size.width,
                height: size.height,
            });
            metadata.rel_position = Some(pos);
        }
        tree.metadatas.entry_or_default(rect_clip).clips_children = true;
        tree.metadatas.entry_or_default(shape_clip).clips_children = true;
        tree.metadatas
            .entry_or_default(rect_child)
            .fragment
            .push_draw_command(Marker(1));
        tree.metadatas
            .entry_or_default(shape_child)
            .fragment
            .push_draw_command(Marker(2));

        let set_clips = |metadatas: &mut ComponentNodeMetaDatas, dy: i32| {
            let rect_bounds = crate::FloatRect {
                x: 10.0,
                y: (20 + dy) as f32,
                width: 80.0,
                height: 80.0,
            };
            metadatas
                .entry_or_default(rect_clip)
                .set_child_clip_bounds(Some(rect_bounds));
            let shape_region = ClipRegion {
                position: PxPosition::new(Px(10), Px(110 + dy)),
                size: [80.0, 80.0],
                shape: crate::render::ClipShape::RoundedRectangle {
                    radii: [8.0; 4],
                    exponents: [2.0; 4],
                },
            };
            let sm = metadatas.entry_or_default(shape_clip);
            sm.set_child_clip_bounds(Some(crate::FloatRect {
                x: 10.0,
                y: (110 + dy) as f32,
                width: 80.0,
                height: 80.0,
            }));
            sm.set_prepared_clip_region(Some(shape_region));
        };

        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        set_clips(&mut tree.metadatas, 0);
        let mut scene = FrameScene::default();
        let initial_changed: HashSet<NodeId> = root.descendants(&tree.tree).collect();
        let (initial, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &initial_changed,
            &HashSet::default(),
            viewport,
        );
        assert_eq!(
            drawing(&initial),
            [
                (1, PxPosition::new(Px(14), Px(24))),
                (2, PxPosition::new(Px(14), Px(114)))
            ]
        );

        tree.metadatas.geometry_changed.clear();
        let dy = 30;
        tree.metadatas.entry_or_default(scroller).rel_position =
            Some(PxPosition::new(Px(0), Px(10 + dy)));
        tree.metadatas.geometry_dirty.insert(scroller);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        set_clips(&mut tree.metadatas, dy);
        tree.metadatas.geometry_changed.clear();
        for id in [scroller, rect_clip, rect_child, shape_clip, shape_child] {
            tree.metadatas.geometry_changed.insert(id);
        }
        let (moved, updates) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &HashSet::default(),
            &HashSet::default(),
            viewport,
        );
        assert!(
            scene.scene.rigid_subtrees.contains_key(&scroller),
            "scroller with clipped children should take the rigid translation fast path"
        );
        assert!(
            updates <= 2,
            "expected rigid translation to update only scroller/root, got {updates}"
        );
        assert_eq!(
            drawing(&moved),
            [
                (1, PxPosition::new(Px(14), Px(24 + dy))),
                (2, PxPosition::new(Px(14), Px(114 + dy)))
            ]
        );

        let mut fresh_scene = FrameScene::default();
        let (fresh, _) = fresh_scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &initial_changed,
            &HashSet::default(),
            viewport,
        );
        let clip_rects = |g: &RenderGraph| -> Vec<(PxPosition, [f32; 2])> {
            g.ops()
                .iter()
                .filter_map(|op| match &op.command {
                    Command::ClipPush(r) => Some((
                        PxPosition::new(r.x, r.y),
                        [r.width.to_f32(), r.height.to_f32()],
                    )),
                    Command::ShapeClipPush(s) => Some((s.position, s.size)),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(clip_rects(&moved), clip_rects(&fresh));
    }

    #[test]
    fn rigid_translation_with_clipped_card_does_not_double_offset() {
        let session = RuntimeSession::new();
        let _runtime_scope = session.enter();
        let mut tree = ComponentTree::new();
        let root = tree.add_node(ComponentNode::new("root", NodeRole::Layout));
        let scroll_view = tree.add_node(ComponentNode::new("scroll_view", NodeRole::Layout));
        let scroll_content = tree.add_node(ComponentNode::new("scroll_content", NodeRole::Layout));
        let card = tree.add_node(ComponentNode::new("card", NodeRole::Layout));
        let card_body = tree.add_node(ComponentNode::new("card_body", NodeRole::Layout));
        let card_text = tree.add_node(ComponentNode::new("card_text", NodeRole::Layout));
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();
        let label = tree.add_node(ComponentNode::new("label", NodeRole::Layout));
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();

        let viewport = PxSize::new(Px(200), Px(400));
        for (id, pos, size) in [
            (root, PxPosition::ZERO, viewport),
            (scroll_view, PxPosition::ZERO, viewport),
            (
                scroll_content,
                PxPosition::new(Px(0), Px(10)),
                PxSize::new(Px(200), Px(200)),
            ),
            (
                card,
                PxPosition::new(Px(10), Px(10)),
                PxSize::new(Px(100), Px(80)),
            ),
            (
                card_body,
                PxPosition::new(Px(0), Px(0)),
                PxSize::new(Px(100), Px(80)),
            ),
            (
                card_text,
                PxPosition::new(Px(8), Px(8)),
                PxSize::new(Px(40), Px(20)),
            ),
            (
                label,
                PxPosition::new(Px(10), Px(110)),
                PxSize::new(Px(40), Px(20)),
            ),
        ] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: size.width,
                height: size.height,
            });
            metadata.rel_position = Some(pos);
        }
        tree.metadatas.entry_or_default(scroll_view).clips_children = true;
        tree.metadatas.entry_or_default(card).clips_children = true;
        tree.metadatas
            .entry_or_default(card_text)
            .fragment
            .push_draw_command(Marker(1));
        tree.metadatas
            .entry_or_default(label)
            .fragment
            .push_draw_command(Marker(2));

        let set_clips = |metadatas: &mut ComponentNodeMetaDatas, dy: i32| {
            metadatas
                .entry_or_default(scroll_view)
                .set_child_clip_bounds(Some(crate::FloatRect {
                    x: 0.0,
                    y: 0.0,
                    width: 200.0,
                    height: 400.0,
                }));
            metadatas
                .entry_or_default(card)
                .set_child_clip_bounds(Some(crate::FloatRect {
                    x: 10.0,
                    y: (20 + dy) as f32,
                    width: 100.0,
                    height: 80.0,
                }));
        };

        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        set_clips(&mut tree.metadatas, 0);
        let mut scene = FrameScene::default();
        let initial_changed: HashSet<NodeId> = root.descendants(&tree.tree).collect();
        let _ = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &initial_changed,
            &HashSet::default(),
            viewport,
        );

        let dy = 30;
        tree.metadatas.entry_or_default(scroll_content).rel_position =
            Some(PxPosition::new(Px(0), Px(10 + dy)));
        tree.metadatas.geometry_dirty.insert(scroll_content);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        set_clips(&mut tree.metadatas, dy);
        // Put the clipped card's leaf before the sibling label to exercise the
        // ordering that previously created nested rigid subtrees.
        tree.metadatas.geometry_changed.clear();
        for id in [card_text, card_body, card, label, scroll_content] {
            tree.metadatas.geometry_changed.insert(id);
        }
        let (moved, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &HashSet::default(),
            &HashSet::default(),
            viewport,
        );
        assert!(
            !scene.scene.rigid_subtrees.contains_key(&card_body),
            "clipped card interior must not register a nested rigid subtree"
        );
        assert!(scene.scene.rigid_subtrees.len() <= 1);
        assert_eq!(
            drawing(&moved),
            [
                (1, PxPosition::new(Px(18), Px(28 + dy))),
                (2, PxPosition::new(Px(10), Px(120 + dy))),
            ]
        );
    }

    #[test]
    fn rigid_subtree_resync_damages_old_shifted_bounds_and_syncs_all_descendants() {
        let session = RuntimeSession::new();
        let _runtime_scope = session.enter();
        let mut tree = ComponentTree::new();
        let root = tree.add_node(ComponentNode::new("root", NodeRole::Layout));
        let scroller = tree.add_node(ComponentNode::new("scroller", NodeRole::Layout));
        let middle = tree.add_node(ComponentNode::new("middle", NodeRole::Layout));
        let child = tree.add_node(ComponentNode::new("child", NodeRole::Layout));
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();

        let viewport = PxSize::new(Px(200), Px(400));
        for (id, pos, size) in [
            (root, PxPosition::ZERO, viewport),
            (
                scroller,
                PxPosition::new(Px(0), Px(10)),
                PxSize::new(Px(200), Px(60)),
            ),
            (
                middle,
                PxPosition::new(Px(0), Px(0)),
                PxSize::new(Px(200), Px(60)),
            ),
            (
                child,
                PxPosition::new(Px(10), Px(10)),
                PxSize::new(Px(40), Px(20)),
            ),
        ] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: size.width,
                height: size.height,
            });
            metadata.rel_position = Some(pos);
        }
        tree.metadatas
            .entry_or_default(scroller)
            .fragment
            .push_draw_command(Marker(1));
        tree.metadatas
            .entry_or_default(child)
            .fragment
            .push_draw_command(Marker(2));

        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let mut scene = FrameScene::default();
        let initial_changed: HashSet<NodeId> = root.descendants(&tree.tree).collect();
        let _ = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &initial_changed,
            &HashSet::default(),
            viewport,
        );

        let dy = 80;
        tree.metadatas.entry_or_default(scroller).rel_position =
            Some(PxPosition::new(Px(0), Px(10 + dy)));
        tree.metadatas.geometry_dirty.insert(scroller);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let (moved, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &HashSet::default(),
            &HashSet::default(),
            viewport,
        );
        assert!(scene.scene.rigid_subtrees.contains_key(&scroller));
        let shifted_child_rect = PxRect::new(Px(10), Px(20 + dy), Px(40), Px(20));

        // Snap back with a non-translation paint change on `scroller`.
        tree.metadatas.entry_or_default(scroller).rel_position =
            Some(PxPosition::new(Px(0), Px(10)));
        tree.metadatas.geometry_dirty.insert(scroller);
        tree.metadatas.paint_changed.insert(scroller);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let (resynced, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &HashSet::default(),
            &HashSet::default(),
            viewport,
        );
        assert!(scene.scene.rigid_subtrees.is_empty());
        assert_eq!(
            drawing(&resynced),
            [
                (1, PxPosition::new(Px(0), Px(10))),
                (2, PxPosition::new(Px(10), Px(20))),
            ]
        );
        assert_eq!(
            scene
                .scene
                .branches
                .get(middle)
                .and_then(|b| b.last_origin()),
            Some(PxPosition::new(Px(0), Px(10))),
            "intermediate non-drawing container origin must resync"
        );
        let damage = resynced
            .damage_since(Some(&moved))
            .expect("resync must report damage covering old shifted bounds");
        assert!(
            damage.intersection(&shifted_child_rect) == Some(shifted_child_rect),
            "damage {damage:?} must cover previous shifted child bounds {shifted_child_rect:?}"
        );
    }

    #[test]
    fn rigid_translation_updates_ancestor_bounds_for_partial_redraw() {
        let session = RuntimeSession::new();
        let _runtime_scope = session.enter();
        let mut tree = ComponentTree::new();
        let root = tree.add_node(ComponentNode::new("root", NodeRole::Layout));
        let scroll_view = tree.add_node(ComponentNode::new("scroll_view", NodeRole::Layout));
        let content = tree.add_node(ComponentNode::new("content", NodeRole::Layout));
        let item = tree.add_node(ComponentNode::new("item", NodeRole::Layout));
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();
        tree.pop_node();

        let viewport = PxSize::new(Px(200), Px(400));
        for (id, pos, size) in [
            (root, PxPosition::ZERO, viewport),
            (scroll_view, PxPosition::ZERO, viewport),
            (content, PxPosition::ZERO, PxSize::new(Px(200), Px(40))),
            (item, PxPosition::ZERO, PxSize::new(Px(50), Px(40))),
        ] {
            let metadata = tree.metadatas.entry_or_default(id);
            metadata.computed_data = Some(ComputedData {
                width: size.width,
                height: size.height,
            });
            metadata.rel_position = Some(pos);
        }
        tree.metadatas.entry_or_default(scroll_view).clips_children = true;
        tree.metadatas
            .entry_or_default(scroll_view)
            .set_child_clip_bounds(Some(crate::FloatRect {
                x: 0.0,
                y: 0.0,
                width: 200.0,
                height: 400.0,
            }));
        tree.metadatas
            .entry_or_default(item)
            .fragment
            .push_draw_command(Marker(1));

        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let mut scene = FrameScene::default();
        let initial_changed: HashSet<NodeId> = root.descendants(&tree.tree).collect();
        let _ = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &initial_changed,
            &HashSet::default(),
            viewport,
        );

        let dy = 200;
        tree.metadatas.entry_or_default(content).rel_position =
            Some(PxPosition::new(Px(0), Px(dy)));
        tree.metadatas.geometry_dirty.insert(content);
        populate_layout_metadata(root, &tree.tree, &mut tree.metadatas);
        let (moved, _) = scene.update(
            root,
            &tree.tree,
            &tree.metadatas,
            &HashSet::default(),
            &HashSet::default(),
            viewport,
        );
        let bottom_damage = PxRect::new(Px(0), Px(dy), Px(50), Px(40));
        let partial = moved
            .for_damage(bottom_damage)
            .expect("partial graph for moved subtree");
        assert_eq!(drawing(&partial), [(1, PxPosition::new(Px(0), Px(dy)))]);
    }
}
