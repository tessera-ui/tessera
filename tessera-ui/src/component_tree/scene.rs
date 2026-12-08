use std::sync::Arc;

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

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
}

impl SceneDraw {
    fn same_as(&self, other: &Self) -> bool {
        self.fragment.shares_ops(&other.fragment)
            && self.geometry == other.geometry
            && self.opacity == other.opacity
            && self.visible == other.visible
            && self.bounds == other.bounds
            && self.partial_redraw == other.partial_redraw
    }
}

pub(crate) struct SceneRope {
    draw: Option<SceneDraw>,
    clip: Option<Arc<SceneClip>>,
    children: SceneChildren,
    bounds: Option<PxRect>,
    offset: PxPosition,
    partial_redraw: bool,
}

enum SceneChildren {
    Empty,
    One(Arc<SceneRope>),
    Two([Arc<SceneRope>; 2]),
    Three([Arc<SceneRope>; 3]),
    Four([Arc<SceneRope>; 4]),
    Many(Arc<Vec<Arc<SceneRope>>>),
}

impl SceneChildren {
    fn as_slice(&self) -> &[Arc<SceneRope>] {
        match self {
            Self::Empty => &[],
            Self::One(child) => std::slice::from_ref(child),
            Self::Two(children) => children.as_slice(),
            Self::Three(children) => children.as_slice(),
            Self::Four(children) => children.as_slice(),
            Self::Many(children) => children.as_slice(),
        }
    }

    fn values(&self) -> std::slice::Iter<'_, Arc<SceneRope>> {
        self.as_slice().iter()
    }

    fn ptr_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Empty, Self::Empty) => true,
            (Self::One(a), Self::One(b)) => Arc::ptr_eq(a, b),
            (Self::Two([a0, a1]), Self::Two([b0, b1])) => {
                Arc::ptr_eq(a0, b0) && Arc::ptr_eq(a1, b1)
            }
            (Self::Three(a), Self::Three(b)) => {
                a.iter().zip(b.iter()).all(|(x, y)| Arc::ptr_eq(x, y))
            }
            (Self::Four(a), Self::Four(b)) => {
                a.iter().zip(b.iter()).all(|(x, y)| Arc::ptr_eq(x, y))
            }
            (Self::Many(a), Self::Many(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

#[derive(Default)]
enum BranchChildren {
    #[default]
    Empty,
    One {
        id: NodeId,
        output: Option<Arc<SceneRope>>,
    },
    Two {
        ids: [NodeId; 2],
        outputs: [Option<Arc<SceneRope>>; 2],
    },
    Three {
        ids: [NodeId; 3],
        outputs: [Option<Arc<SceneRope>>; 3],
    },
    Many(Box<WideBranchChildren>),
}

#[derive(Default)]
struct WideBranchChildren {
    indices: HashMap<NodeId, usize>,
    outputs: Vec<Option<Arc<SceneRope>>>,
    present_count: usize,
    snapshot: Option<Arc<Vec<Arc<SceneRope>>>>,
}

impl BranchChildren {
    fn rebuild(
        &mut self,
        mut ids: impl Iterator<Item = NodeId>,
        mut output: impl FnMut(NodeId) -> Option<Arc<SceneRope>>,
    ) {
        let Some(first) = ids.next() else {
            *self = Self::Empty;
            return;
        };
        let Some(second) = ids.next() else {
            *self = Self::One {
                id: first,
                output: output(first),
            };
            return;
        };
        let Some(third) = ids.next() else {
            *self = Self::Two {
                ids: [first, second],
                outputs: [output(first), output(second)],
            };
            return;
        };
        let Some(fourth) = ids.next() else {
            *self = Self::Three {
                ids: [first, second, third],
                outputs: [output(first), output(second), output(third)],
            };
            return;
        };
        let mut many = match std::mem::take(self) {
            Self::Many(mut many) => {
                many.indices.clear();
                many.outputs.clear();
                many.present_count = 0;
                many.snapshot = None;
                many
            }
            _ => Box::<WideBranchChildren>::default(),
        };
        for (index, id) in [first, second, third, fourth].into_iter().chain(ids).enumerate() {
            many.indices.insert(id, index);
            let rope = output(id);
            if rope.is_some() {
                many.present_count += 1;
            }
            many.outputs.push(rope);
        }
        *self = Self::Many(many);
    }

    fn single(&self) -> Option<NodeId> {
        match self {
            Self::One { id, .. } => Some(*id),
            _ => None,
        }
    }

    fn update_output(&mut self, id: NodeId, output: Option<&Arc<SceneRope>>) {
        match self {
            Self::One {
                id: child,
                output: previous,
            } if *child == id => {
                *previous = output.cloned();
            }
            Self::Two { ids, outputs } => {
                if ids[0] == id {
                    outputs[0] = output.cloned();
                } else if ids[1] == id {
                    outputs[1] = output.cloned();
                }
            }
            Self::Three { ids, outputs } => {
                for (cid, slot) in ids.iter().zip(outputs.iter_mut()) {
                    if *cid == id {
                        *slot = output.cloned();
                        break;
                    }
                }
            }
            Self::Many(many) => {
                let Some(&index) = many.indices.get(&id) else {
                    return;
                };
                let slot = &mut many.outputs[index];
                match (slot.as_ref(), output) {
                    (Some(previous), Some(next)) if Arc::ptr_eq(previous, next) => {}
                    (None, None) => {}
                    (None, Some(next)) => {
                        *slot = Some(Arc::clone(next));
                        many.present_count += 1;
                        many.snapshot = None;
                    }
                    (Some(_), Some(next)) => {
                        *slot = Some(Arc::clone(next));
                        many.snapshot = None;
                    }
                    (Some(_), None) => {
                        *slot = None;
                        many.present_count -= 1;
                        many.snapshot = None;
                    }
                }
            }
            _ => {}
        }
    }

    fn snapshot_inline(outputs: &[Option<Arc<SceneRope>>]) -> SceneChildren {
        let mut present = outputs.iter().flatten();
        let Some(a) = present.next() else {
            return SceneChildren::Empty;
        };
        let Some(b) = present.next() else {
            return SceneChildren::One(Arc::clone(a));
        };
        let Some(c) = present.next() else {
            return SceneChildren::Two([Arc::clone(a), Arc::clone(b)]);
        };
        let Some(d) = present.next() else {
            return SceneChildren::Three([Arc::clone(a), Arc::clone(b), Arc::clone(c)]);
        };
        SceneChildren::Four([Arc::clone(a), Arc::clone(b), Arc::clone(c), Arc::clone(d)])
    }

    fn snapshot(&mut self, vec_pool: &mut Vec<Arc<Vec<Arc<SceneRope>>>>) -> SceneChildren {
        match self {
            Self::Empty | Self::One { output: None, .. } => SceneChildren::Empty,
            Self::One {
                output: Some(rope), ..
            } => SceneChildren::One(Arc::clone(rope)),
            Self::Two { outputs, .. } => match (&outputs[0], &outputs[1]) {
                (None, None) => SceneChildren::Empty,
                (Some(rope), None) | (None, Some(rope)) => SceneChildren::One(Arc::clone(rope)),
                (Some(first), Some(second)) => {
                    SceneChildren::Two([Arc::clone(first), Arc::clone(second)])
                }
            },
            Self::Three { outputs, .. } => Self::snapshot_inline(outputs),
            Self::Many(many) => match many.present_count {
                0 => SceneChildren::Empty,
                1 => SceneChildren::One(Arc::clone(
                    many.outputs
                        .iter()
                        .flatten()
                        .next()
                        .expect("one output is present"),
                )),
                2 => {
                    let mut present = many.outputs.iter().flatten();
                    let first = Arc::clone(present.next().expect("first output is present"));
                    let second = Arc::clone(present.next().expect("second output is present"));
                    SceneChildren::Two([first, second])
                }
                _ => {
                    if let Some(cached) = &many.snapshot {
                        return SceneChildren::Many(Arc::clone(cached));
                    }
                    let mut slice = loop {
                        if let Some(mut pooled) = vec_pool.pop() {
                            if Arc::get_mut(&mut pooled).is_some() {
                                break pooled;
                            }
                        } else {
                            break Arc::new(Vec::with_capacity(many.present_count));
                        }
                    };
                    let vec = Arc::get_mut(&mut slice).expect("unique pooled children vec");
                    vec.clear();
                    if vec.capacity() < many.present_count {
                        vec.reserve(many.present_count - vec.len());
                    }
                    if many.present_count == many.outputs.len() {
                        vec.extend(
                            many.outputs
                                .iter()
                                .map(|slot| Arc::clone(slot.as_ref().expect("all outputs present"))),
                        );
                    } else {
                        vec.extend(many.outputs.iter().flatten().cloned());
                    }
                    many.snapshot = Some(Arc::clone(&slice));
                    SceneChildren::Many(slice)
                }
            },
        }
    }
}

#[derive(Default)]
struct SceneBranch {
    parent: Option<NodeId>,
    children: BranchChildren,
    draw: Option<SceneDraw>,
    clip: Option<Arc<SceneClip>>,
    output: Option<Arc<SceneRope>>,
    last_origin: Option<PxPosition>,
    base_bounds: Option<PxRect>,
    subtree_offset: PxPosition,
    culled: bool,
}

impl SceneBranch {
    fn transparent_child(&self) -> Option<NodeId> {
        if !self.culled && self.draw.is_none() && self.clip.is_none() {
            self.children.single()
        } else {
            None
        }
    }
}

#[inline]
fn shift_rect(rect: PxRect, offset: PxPosition) -> PxRect {
    let min_x = rect.x.0.saturating_add(offset.x.floor() as i32);
    let max_x = rect
        .x
        .0
        .saturating_add(rect.width.0)
        .saturating_add(offset.x.ceil() as i32);
    let min_y = rect.y.0.saturating_add(offset.y.floor() as i32);
    let max_y = rect
        .y
        .0
        .saturating_add(rect.height.0)
        .saturating_add(offset.y.ceil() as i32);
    PxRect::new(
        Px(min_x),
        Px(min_y),
        Px(max_x.saturating_sub(min_x).max(0)),
        Px(max_y.saturating_sub(min_y).max(0)),
    )
}

const CHANGE_OWN: u8 = 1 << 0;
const CHANGE_STRUCTURE: u8 = 1 << 1;
const CHANGE_VISITED: u8 = 1 << 2;
const CHANGE_DIRTY: u8 = 1 << 3;
const CHANGE_TRANSLATED: u8 = 1 << 4;
const CHANGE_AFFECTS_PIXELS: u8 = CHANGE_OWN | CHANGE_STRUCTURE | CHANGE_TRANSLATED;

#[derive(Default)]
struct DenseBranchChanges {
    slots: Vec<u8>,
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
        }
    }

    #[inline]
    fn get(&self, id: NodeId) -> u8 {
        self.slots.get(usize::from(id) - 1).copied().unwrap_or(0)
    }

    #[inline]
    fn slot_mut(&mut self, id: NodeId) -> &mut u8 {
        let idx = usize::from(id) - 1;
        if idx >= self.slots.len() {
            self.slots.resize(idx + 1, 0);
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

    fn trim(&mut self, max_capacity: usize) {
        if self.slots.capacity() > max_capacity {
            self.slots = Vec::new();
        }
        if self.touched.capacity() > max_capacity {
            self.touched = Vec::new();
        }
    }
}

const MAX_POOLED_SCENE_ROPES: usize = 2048;
const MAX_POOLED_CHILDREN_VECS: usize = 64;

fn acquire_rope(
    pool: &mut Vec<Arc<SceneRope>>,
    bounds: Option<PxRect>,
    offset: PxPosition,
    partial_redraw: bool,
    draw: Option<SceneDraw>,
    clip: Option<Arc<SceneClip>>,
    children: SceneChildren,
) -> Arc<SceneRope> {
    while let Some(mut rope) = pool.pop() {
        if let Some(inner) = Arc::get_mut(&mut rope) {
            inner.bounds = bounds;
            inner.offset = offset;
            inner.partial_redraw = partial_redraw;
            inner.draw = draw;
            inner.clip = clip;
            inner.children = children;
            return rope;
        }
    }
    Arc::new(SceneRope {
        draw,
        clip,
        children,
        bounds,
        offset,
        partial_redraw,
    })
}

fn recycle_rope_tree(
    pool: &mut Vec<Arc<SceneRope>>,
    vec_pool: &mut Vec<Arc<Vec<Arc<SceneRope>>>>,
    root: Arc<SceneRope>,
) {
    if Arc::strong_count(&root) != 1 || pool.len() >= MAX_POOLED_SCENE_ROPES {
        return;
    }
    let mut stack = smallvec::SmallVec::<[Arc<SceneRope>; 16]>::new();
    stack.push(root);
    while let Some(mut rope) = stack.pop() {
        let Some(inner) = Arc::get_mut(&mut rope) else {
            continue;
        };
        inner.draw = None;
        inner.clip = None;
        let children = std::mem::replace(&mut inner.children, SceneChildren::Empty);
        match children {
            SceneChildren::Empty => {}
            SceneChildren::One(c) => stack.push(c),
            SceneChildren::Two([a, b]) => {
                stack.push(a);
                stack.push(b);
            }
            SceneChildren::Three([a, b, c]) => {
                stack.push(a);
                stack.push(b);
                stack.push(c);
            }
            SceneChildren::Four([a, b, c, d]) => {
                stack.push(a);
                stack.push(b);
                stack.push(c);
                stack.push(d);
            }
            SceneChildren::Many(mut vec_arc) => {
                if let Some(children) = Arc::get_mut(&mut vec_arc) {
                    stack.extend(children.drain(..));
                    if children.capacity() <= 512 && vec_pool.len() < MAX_POOLED_CHILDREN_VECS {
                        vec_pool.push(vec_arc);
                    }
                }
            }
        }
        if pool.len() < MAX_POOLED_SCENE_ROPES {
            pool.push(rope);
        }
    }
}

#[derive(Default)]
pub(super) struct FrameScene {
    branches: DenseNodeMap<SceneBranch>,
    geometry_consumers: HashSet<NodeId>,
    structure_changed: HashSet<NodeId>,
    scratch_changes: DenseBranchChanges,
    scratch_candidates: Vec<NodeId>,
    scratch_ordered: Vec<(NodeId, Option<NodeId>)>,
    rope_pool: Vec<Arc<SceneRope>>,
    children_vec_pool: Vec<Arc<Vec<Arc<SceneRope>>>>,
    root: Option<Arc<SceneRope>>,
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

    fn output(&self, mut node_id: NodeId) -> Option<Arc<SceneRope>> {
        loop {
            let branch = self.branches.get(node_id)?;
            if branch.culled {
                return None;
            }
            // Draw-free, unclipped branches forward the current child output.
            if let Some(child) = branch.transparent_child() {
                node_id = child;
            } else {
                return branch.output.clone();
            }
        }
    }

    /// Stacks popup layers above the main scene, reusing the previous rope
    /// while every layer output is unchanged.
    fn layered_output(&self, root: NodeId) -> Option<Arc<SceneRope>> {
        let main = self.output(root);
        if self.popups.is_empty() {
            return main;
        }
        let layers: Vec<Arc<SceneRope>> = main
            .into_iter()
            .chain(self.popups.iter().filter_map(|&popup| self.output(popup)))
            .collect();
        let layers = Arc::new(layers);
        let children = match layers.len() {
            0 => return None,
            1 => return Some(Arc::clone(&layers[0])),
            _ => SceneChildren::Many(layers),
        };
        if let Some(previous) = &self.root
            && previous.draw.is_none()
            && previous.clip.is_none()
            && previous.children.values().count() == children.values().count()
            && previous
                .children
                .values()
                .zip(children.values())
                .all(|(previous, next)| Arc::ptr_eq(previous, next))
        {
            return Some(Arc::clone(previous));
        }
        let (bounds, partial_redraw) =
            children
                .values()
                .fold((None, true), |(bounds, partial_redraw), child| {
                    (
                        child.bounds.map_or(bounds, |child_bounds| {
                            Some(
                                bounds.map_or(child_bounds, |bounds: PxRect| {
                                    bounds.union(&child_bounds)
                                }),
                            )
                        }),
                        partial_redraw && child.partial_redraw,
                    )
                });
        Some(Arc::new(SceneRope {
            draw: None,
            clip: None,
            children,
            bounds,
            offset: PxPosition::ZERO,
            partial_redraw,
        }))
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
        let mut changes = std::mem::take(&mut self.scratch_changes);
        changes.clear();
        let mut damage = None;
        for node_id in removed {
            let Some(branch) = self.branches.get(*node_id) else {
                continue;
            };
            if let Some(bounds) = branch.output.as_ref().and_then(|rope| rope.bounds) {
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
                parent = self.branches.get(id).and_then(|branch| branch.parent);
            }
        }
        for node_id in removed {
            if self.branches.remove(*node_id).is_some() {
                self.geometry_consumers.remove(node_id);
            }
        }
        record_frame_stage(&mut stage_timer, "scene_removals");
        for &id in &metadata.paint_changed {
            if is_scene_node(root, tree, id) {
                changes.set(id, CHANGE_OWN);
            }
        }
        let viewport_rect = PxRect::enclosing(PxPosition::ZERO, viewport);
        let pure_geometry_frame = metadata.paint_changed.is_empty()
            && metadata.size_changed.is_empty()
            && changed.is_empty()
            && removed.is_empty()
            && self.structure_changed.is_empty()
            && self.viewport == Some(viewport);
        for &node_id in self
            .geometry_consumers
            .intersection(&metadata.geometry_changed)
        {
            if pure_geometry_frame
                && let Some(child_branch) = self.branches.get(node_id)
                && !child_branch.culled
                && child_branch.clip.is_none()
                && child_branch.draw.as_ref().is_some_and(|draw| draw.visible)
                && let Some(parent_id) = child_branch.parent
                && let Some(parent_branch) = self.branches.get(parent_id)
                && !parent_branch.culled
                && parent_branch.draw.is_none()
                && parent_branch.clip.is_none()
                && let Some(parent_rope) = parent_branch.output.as_ref()
                && let Some(old_bounds) = parent_rope.bounds
                && let Some(prev_origin) = parent_branch.last_origin
                && let Some(parent_meta) = metadata.get(&parent_id)
                && let Some(parent_prep) = parent_meta.prepared_layout
                && !parent_prep.clips_children
                && parent_prep.local_to_window.scale() == 1.0
            {
                let effective_clip = parent_prep
                    .child_clip_bounds
                    .map_or(Some(viewport_rect), |cb| cb.outward().intersection(&viewport_rect));
                let new_origin = parent_prep.local_to_window.translation();
                let delta = new_origin - prev_origin;
                let shifted = shift_rect(parent_branch.base_bounds.unwrap_or(old_bounds), parent_branch.subtree_offset + delta);
                let inside_clip = |clip: PxRect, r: PxRect| {
                    r.x >= clip.x
                        && r.y >= clip.y
                        && r.x + r.width <= clip.x + clip.width
                        && r.y + r.height <= clip.y + clip.height
                };
                if let Some(clip) = effective_clip
                    && inside_clip(clip, old_bounds)
                    && inside_clip(clip, shifted)
                {
                    if (changes.get(parent_id) & CHANGE_TRANSLATED) != 0 {
                        continue;
                    }
                    // Verify all children of parent_id are leaf draws that only translated by `delta`.
                    let all_children_ok = match &parent_branch.children {
                        BranchChildren::One { id, .. } => {
                            let cids = [*id];
                            cids.iter().all(|&cid| {
                                self.branches.get(cid).is_some_and(|cb| {
                                    !cb.culled
                                        && cb.clip.is_none()
                                        && matches!(cb.children, BranchChildren::Empty)
                                        && cb.draw.as_ref().is_some_and(|d| {
                                            d.visible
                                                && metadata
                                                    .get(&cid)
                                                    .and_then(|m| m.prepared_layout)
                                                    .is_some_and(|cp| {
                                                        cp.size == d.geometry.local_size
                                                            && cp.cumulative_opacity == d.opacity
                                                            && !cp.clips_children
                                                            && cp.local_to_window.scale() == 1.0
                                                            && cp.local_to_window.translation()
                                                                - d.geometry
                                                                    .local_to_window
                                                                    .translation()
                                                                == parent_branch.subtree_offset
                                                                    + delta
                                                    })
                                        })
                                })
                            })
                        }
                        BranchChildren::Two { ids, .. } => ids.iter().all(|&cid| {
                            self.branches.get(cid).is_some_and(|cb| {
                                !cb.culled
                                    && cb.clip.is_none()
                                    && matches!(cb.children, BranchChildren::Empty)
                                    && cb.draw.as_ref().is_some_and(|d| {
                                        d.visible
                                            && metadata
                                                .get(&cid)
                                                .and_then(|m| m.prepared_layout)
                                                .is_some_and(|cp| {
                                                    cp.size == d.geometry.local_size
                                                        && cp.cumulative_opacity == d.opacity
                                                        && !cp.clips_children
                                                        && cp.local_to_window.scale() == 1.0
                                                        && cp.local_to_window.translation()
                                                            - d.geometry
                                                                .local_to_window
                                                                .translation()
                                                            == parent_branch.subtree_offset + delta
                                                })
                                    })
                            })
                        }),
                        BranchChildren::Three { ids, .. } => ids.iter().all(|&cid| {
                            self.branches.get(cid).is_some_and(|cb| {
                                !cb.culled
                                    && cb.clip.is_none()
                                    && matches!(cb.children, BranchChildren::Empty)
                                    && cb.draw.as_ref().is_some_and(|d| {
                                        d.visible
                                            && metadata
                                                .get(&cid)
                                                .and_then(|m| m.prepared_layout)
                                                .is_some_and(|cp| {
                                                    cp.size == d.geometry.local_size
                                                        && cp.cumulative_opacity == d.opacity
                                                        && !cp.clips_children
                                                        && cp.local_to_window.scale() == 1.0
                                                        && cp.local_to_window.translation()
                                                            - d.geometry
                                                                .local_to_window
                                                                .translation()
                                                            == parent_branch.subtree_offset + delta
                                                })
                                    })
                            })
                        }),
                        _ => false,
                    };
                    if all_children_ok {
                        changes.set(parent_id, CHANGE_TRANSLATED);
                        continue;
                    }
                }
            }
            let Some(branch) = self.branches.get(node_id) else {
                changes.set(node_id, CHANGE_OWN);
                continue;
            };
            if !branch.culled && branch.draw.as_ref().is_some_and(|draw| draw.visible) {
                changes.set(node_id, CHANGE_OWN);
                continue;
            }
            let node_metadata = metadata.get(&node_id);
            if branch.culled
                && fully_clipped(tree[node_id].get().role, node_metadata, viewport_rect)
            {
                continue;
            }
            let prepared = node_metadata.and_then(|node| node.prepared_layout);
            let has_draw = node_metadata.is_some_and(|node| !node.fragment.ops().is_empty());
            if !branch.culled
                && branch.draw.is_none()
                && branch.clip.is_none()
                && !has_draw
                && prepared.is_none_or(|prepared| !prepared.clips_children)
            {
                continue;
            }
            if branch.clip.is_none()
                && branch.draw.as_ref().is_some_and(|draw| !draw.visible)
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
        if self.viewport != Some(viewport) {
            for (id, branch) in self.branches.iter() {
                if branch.culled || branch.draw.is_some() {
                    changes.set(id, CHANGE_OWN);
                }
            }
        }
        for id in self.structure_changed.drain() {
            changes.set(id, CHANGE_STRUCTURE);
        }
        for &node_id in changed {
            if !is_scene_node(root, tree, node_id) {
                continue;
            }
            changes.set(node_id, CHANGE_OWN);
            // Existing branches receive child changes through the layout journal.
            if self.branches.get(node_id).is_none() {
                changes.set(node_id, CHANGE_STRUCTURE);
                if let Some(parent) = geometry_parent(tree, node_id) {
                    changes.set(parent, CHANGE_STRUCTURE);
                }
            }
        }
        // Any branch that previously held a deferred subtree_offset and is now
        // undergoing a non-translation update must resync its children's draws.
        if !pure_geometry_frame || !changes.touched.is_empty() {
            let mut resync_parents = smallvec::SmallVec::<[NodeId; 8]>::new();
            for &id in &changes.touched {
                let flags = changes.get(id);
                if (flags & CHANGE_TRANSLATED) != 0 && (flags & (CHANGE_OWN | CHANGE_STRUCTURE)) == 0 {
                    continue;
                }
                if let Some(branch) = self.branches.get(id) {
                    if branch.subtree_offset != PxPosition::ZERO {
                        resync_parents.push(id);
                    }
                    if let Some(parent_id) = branch.parent
                        && (changes.get(parent_id) & CHANGE_TRANSLATED) == 0
                        && self
                            .branches
                            .get(parent_id)
                            .is_some_and(|p| p.subtree_offset != PxPosition::ZERO)
                    {
                        resync_parents.push(parent_id);
                    }
                }
            }
            for parent_id in resync_parents {
                if let Some(parent_branch) = self.branches.get_mut(parent_id) {
                    if parent_branch.subtree_offset == PxPosition::ZERO {
                        continue;
                    }
                    parent_branch.subtree_offset = PxPosition::ZERO;
                    match &parent_branch.children {
                        BranchChildren::One { id, .. } => {
                            changes.set(*id, CHANGE_OWN);
                        }
                        BranchChildren::Two { ids, .. } => {
                            for &cid in ids {
                                changes.set(cid, CHANGE_OWN);
                            }
                        }
                        BranchChildren::Three { ids, .. } => {
                            for &cid in ids {
                                changes.set(cid, CHANGE_OWN);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        record_frame_stage(&mut stage_timer, "scene_candidates");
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
                let existing_branch = self.branches.get(id);
                let is_dirty = (prev & (CHANGE_DIRTY | CHANGE_AFFECTS_PIXELS)) != 0
                    || existing_branch
                        .and_then(SceneBranch::transparent_child)
                        .is_none();
                if is_dirty {
                    changes.set(id, CHANGE_DIRTY);
                }
                ancestor = if (prev & CHANGE_STRUCTURE) == 0
                    && let Some(branch) = existing_branch
                {
                    branch.parent
                } else {
                    geometry_parent(tree, id)
                };
                if is_dirty {
                    ordered.push((id, ancestor));
                }
            }
            // The visited prefix already contains any shared ancestors.
            ordered[start..].reverse();
        }
        record_frame_stage(&mut stage_timer, "scene_ancestry");
        if tracing::enabled!(target: "tessera_ui::frame_cost", tracing::Level::DEBUG) {
            tracing::debug!(
                target: "tessera_ui::frame_cost",
                structural_nodes = changes
                    .touched
                    .iter()
                    .filter(|&&id| (changes.get(id) & CHANGE_STRUCTURE) != 0)
                    .count(),
                geometry_changes = metadata.geometry_changed.len(),
                own_changes = changes
                    .touched
                    .iter()
                    .filter(|&&id| (changes.get(id) & CHANGE_OWN) != 0)
                    .count(),
                updated_branches = ordered.len(),
                "scene_update_work"
            );
        }
        let updated = ordered.len() as u64;
        for (node_id, parent) in ordered.drain(..).rev() {
            let change_flags = changes.get(node_id);
            let has_structure = (change_flags & CHANGE_STRUCTURE) != 0;
            let has_own = (change_flags & CHANGE_OWN) != 0;
            let is_translated_only = (change_flags & CHANGE_TRANSLATED) != 0
                && !has_structure
                && !has_own;
            let affects_pixels = (change_flags & CHANGE_AFFECTS_PIXELS) != 0;
            if is_translated_only
                && let Some(new_origin) = metadata
                    .get(&node_id)
                    .and_then(|m| m.prepared_layout)
                    .map(|p| p.local_to_window.translation())
                && let Some(branch) = self.branches.get_mut(node_id)
                && let Some(prev_origin) = branch.last_origin
                && let Some(prev_rope) = branch.output.take()
                && let Some(old_bounds) = prev_rope.bounds
            {
                let delta = new_origin - prev_origin;
                let shifted_bounds = shift_rect(branch.base_bounds.unwrap_or(old_bounds), branch.subtree_offset + delta);
                damage = Some(damage.map_or(old_bounds, |rect: PxRect| rect.union(&old_bounds)));
                damage = Some(damage.map_or(shifted_bounds, |rect: PxRect| rect.union(&shifted_bounds)));
                branch.parent = parent;
                branch.last_origin = Some(new_origin);
                branch.subtree_offset = branch.subtree_offset + delta;
                let children = match &prev_rope.children {
                    SceneChildren::Empty => SceneChildren::Empty,
                    SceneChildren::One(c) => SceneChildren::One(Arc::clone(c)),
                    SceneChildren::Two([a, b]) => SceneChildren::Two([Arc::clone(a), Arc::clone(b)]),
                    SceneChildren::Three([a, b, c]) => {
                        SceneChildren::Three([Arc::clone(a), Arc::clone(b), Arc::clone(c)])
                    }
                    SceneChildren::Four([a, b, c, d]) => SceneChildren::Four([
                        Arc::clone(a),
                        Arc::clone(b),
                        Arc::clone(c),
                        Arc::clone(d),
                    ]),
                    SceneChildren::Many(v) => SceneChildren::Many(Arc::clone(v)),
                };
                let next_rope = acquire_rope(
                    &mut self.rope_pool,
                    Some(shifted_bounds),
                    branch.subtree_offset,
                    prev_rope.partial_redraw,
                    None,
                    None,
                    children,
                );
                branch.output = Some(next_rope);
                recycle_rope_tree(&mut self.rope_pool, &mut self.children_vec_pool, prev_rope);
                let branch_output_for_parent = branch.output.clone();
                let mut child = node_id;
                let mut parent_cursor = branch.parent;
                while let Some(id) = parent_cursor {
                    if (changes.get(id) & CHANGE_DIRTY) == 0 {
                        child = id;
                        parent_cursor = self
                            .branches
                            .get(id)
                            .map(|b| b.parent)
                            .unwrap_or_else(|| geometry_parent(tree, id));
                        continue;
                    }
                    if let Some(parent_branch) = self.branches.get_mut(id) {
                        parent_branch
                            .children
                            .update_output(child, branch_output_for_parent.as_ref());
                    }
                    break;
                }
                continue;
            }
            let node = &tree[node_id];
            if has_structure {
                let mut branch = self
                    .branches
                    .get_mut(node_id)
                    .map(std::mem::take)
                    .unwrap_or_default();
                branch.children.rebuild(
                    direct_layout_children(node_id, tree).iter().copied(),
                    |child| {
                        if let Some(child_branch) = self.branches.get_mut(child) {
                            child_branch.parent = Some(node_id);
                        }
                        self.output(child)
                    },
                );
                self.branches.insert(node_id, branch);
            } else if self.branches.get(node_id).is_none() {
                self.branches.insert(node_id, SceneBranch::default());
            }
            let (was_transparent, is_transparent, single_child) = {
                let branch = self.branches.get_mut(node_id).expect("branch inserted");
                if affects_pixels
                    && let Some(bounds) = branch.output.as_ref().and_then(|rope| rope.bounds)
                {
                    damage = Some(damage.map_or(bounds, |rect: PxRect| rect.union(&bounds)));
                }
                branch.parent = parent;
                let was_transparent = branch.transparent_child().is_some();
                let was_consumer = branch.draw.is_some() || branch.clip.is_some() || branch.culled;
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
                        let geometry = DrawGeometry::new(prepared.size, prepared.local_to_window);
                        let window_bounds = geometry.window_bounds().outward();
                        let visible = geometry.local_size.width.0 > 0
                            && geometry.local_size.height.0 > 0
                            && !window_bounds.is_orthogonal(&viewport_rect);
                        if !fragment_changed
                            && let Some(existing_draw) = branch.draw.as_mut()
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
                                existing_draw.partial_redraw = prepared.cumulative_opacity == 1.0
                                    && existing_draw.fragment.supports_partial_redraw();
                            }
                            existing_draw.geometry = geometry;
                            existing_draw.visible = visible;
                            existing_draw.bounds = bounds;
                        } else {
                            let fragment = node_meta.fragment.clone();
                            let bounds = if visible {
                                fragment_bounds_with_window_bounds(
                                    &fragment,
                                    geometry,
                                    window_bounds,
                                    viewport_rect,
                                )
                            } else {
                                None
                            };
                            branch.draw = Some(SceneDraw {
                                partial_redraw: prepared.cumulative_opacity == 1.0
                                    && fragment.supports_partial_redraw(),
                                bounds,
                                fragment,
                                geometry,
                                opacity: prepared.cumulative_opacity,
                                visible,
                            });
                        }
                    } else {
                        branch.draw = None;
                    }
                    let clip = prepared
                        .filter(|prepared| prepared.clips_children)
                        .map(|prepared| {
                            node_metadata
                                .and_then(|metadata| metadata.prepared_clip_region())
                                .copied()
                                .map_or_else(
                                    || {
                                        SceneClip::Rect(
                                            prepared
                                                .child_clip_bounds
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
                branch.culled = fully_clipped(node.get().role, node_metadata, viewport_rect);
                branch.last_origin = node_metadata
                    .and_then(|m| m.prepared_layout)
                    .map(|p| p.local_to_window.translation());
                branch.subtree_offset = PxPosition::ZERO;
                let is_consumer = branch.draw.is_some() || branch.clip.is_some() || branch.culled;
                if is_consumer != was_consumer {
                    if is_consumer {
                        self.geometry_consumers.insert(node_id);
                    } else {
                        self.geometry_consumers.remove(&node_id);
                    }
                }
                let is_transparent = branch.transparent_child().is_some();
                (was_transparent, is_transparent, branch.children.single())
            };
            if was_transparent != is_transparent
                && let Some(child) = single_child
            {
                let child_out = self.output(child);
                if let Some(branch) = self.branches.get_mut(node_id) {
                    branch.children.update_output(child, child_out.as_ref());
                }
            }
            let (branch_output_for_parent, branch_parent) = {
                let branch = self.branches.get_mut(node_id).expect("branch present");
                let children = branch.children.snapshot(&mut self.children_vec_pool);
                let previous_branch_output = branch.output.take();
                let next_branch_output = if branch.culled
                    || (branch.draw.as_ref().is_none_or(|draw| !draw.visible)
                        && matches!(children, SceneChildren::Empty))
                {
                    None
                } else if branch.draw.is_none()
                    && branch.clip.is_none()
                    && let SceneChildren::One(rope) = children
                {
                    Some(rope)
                } else if let Some(previous) = &previous_branch_output
                    && previous.offset == PxPosition::ZERO
                    && previous.clip == branch.clip
                    && match (&previous.draw, &branch.draw) {
                        (Some(previous), Some(next)) => previous.same_as(next),
                        (None, None) => true,
                        _ => false,
                    }
                    && previous.children.ptr_eq(&children)
                {
                    Some(Arc::clone(previous))
                } else {
                    let visible_draw = branch.draw.as_ref().filter(|draw| draw.visible);
                    let (bounds, partial_redraw) = if matches!(children, SceneChildren::Empty) {
                        (
                            visible_draw.and_then(|draw| draw.bounds),
                            visible_draw.is_none_or(|draw| draw.partial_redraw),
                        )
                    } else {
                        children.values().fold(
                            (
                                visible_draw.and_then(|draw| draw.bounds),
                                visible_draw.is_none_or(|draw| draw.partial_redraw),
                            ),
                            |(bounds, partial_redraw), child| {
                                (
                                    child.bounds.map_or(bounds, |child_bounds| {
                                        Some(bounds.map_or(child_bounds, |bounds| {
                                            bounds.union(&child_bounds)
                                        }))
                                    }),
                                    partial_redraw && child.partial_redraw,
                                )
                            },
                        )
                    };
                    Some(acquire_rope(
                        &mut self.rope_pool,
                        bounds,
                        PxPosition::ZERO,
                        partial_redraw,
                        branch.draw.clone(),
                        branch.clip.clone(),
                        children,
                    ))
                };
                branch.base_bounds = next_branch_output.as_ref().and_then(|rope| rope.bounds);
                branch.output = next_branch_output;
                if let Some(prev_out) = previous_branch_output {
                    recycle_rope_tree(&mut self.rope_pool, &mut self.children_vec_pool, prev_out);
                }
                if affects_pixels
                    && let Some(bounds) = branch.output.as_ref().and_then(|rope| rope.bounds)
                {
                    damage = Some(damage.map_or(bounds, |rect: PxRect| rect.union(&bounds)));
                }
                (branch.output.clone(), branch.parent)
            };
            let mut child = node_id;
            let mut parent = branch_parent;
            while let Some(id) = parent {
                if (changes.get(id) & CHANGE_DIRTY) == 0 {
                    child = id;
                    parent = self
                        .branches
                        .get(id)
                        .map(|branch| branch.parent)
                        .unwrap_or_else(|| geometry_parent(tree, id));
                    continue;
                }
                if let Some(parent_branch) = self.branches.get_mut(id) {
                    parent_branch
                        .children
                        .update_output(child, branch_output_for_parent.as_ref());
                }
                break;
            }
        }
        if !removed.is_empty() {
            self.branches.trim_spare_capacity();
        }
        record_frame_stage(&mut stage_timer, "scene_branches");
        let next_root = self.layered_output(root);
        let same = match (&self.root, &next_root) {
            (Some(previous), Some(next)) => Arc::ptr_eq(previous, next),
            (None, None) => true,
            _ => false,
        };
        let previous_graph = self.graph.clone();
        let full = self.viewport != Some(viewport)
            || self.graph.is_none()
            || std::mem::take(&mut self.popups_restacked);
        if !same || full {
            let flat_capacity = self
                .graph
                .as_ref()
                .and_then(RenderGraph::cached_op_count)
                .unwrap_or(metadata.paint_changed.len());
            self.graph = Some(match &next_root {
                Some(root) if root.partial_redraw => {
                    RenderGraph::from_partial_scene(Arc::clone(root), flat_capacity)
                }
                root => {
                    let capacity = flat_capacity;
                    let mut builder = RenderGraphBuilder::with_capacity(capacity);
                    if let Some(root) = root {
                        root.emit(&mut builder, None);
                    }
                    builder.finish()
                }
            });
        }
        record_frame_stage(&mut stage_timer, "scene_emit");
        let previous_root = std::mem::replace(&mut self.root, next_root);
        self.viewport = Some(viewport);
        let graph = self
            .graph
            .as_ref()
            .expect("frame scene is initialized")
            .clone()
            .with_damage(
                (!full).then_some(damage.unwrap_or(PxRect::ZERO)),
                previous_graph.as_ref(),
            );
        drop(previous_graph);
        if let Some(prev_root) = previous_root {
            recycle_rope_tree(&mut self.rope_pool, &mut self.children_vec_pool, prev_root);
        }
        const MAX_SCRATCH_CAPACITY: usize = 65_536;
        changes.trim(MAX_SCRATCH_CAPACITY);
        self.scratch_changes = changes;
        if candidates.capacity() <= MAX_SCRATCH_CAPACITY {
            self.scratch_candidates = candidates;
        }
        if ordered.capacity() <= MAX_SCRATCH_CAPACITY {
            self.scratch_ordered = ordered;
        }
        (graph, updated)
    }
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
    bounds.intersection(&viewport)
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
        return bounds.intersection(&viewport);
    }
    op_bounds(op, geometry, viewport)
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
            .and_then(|node| node.prepared_layout)
            .and_then(|prepared| prepared.child_clip_bounds)
            .is_some_and(|bounds| {
                bounds.width <= 0.0
                    || bounds.height <= 0.0
                    || bounds.outward().is_orthogonal(&viewport)
            })
}

impl SceneRope {
    pub(crate) fn emit(&self, builder: &mut RenderGraphBuilder, damage: Option<PxRect>) {
        self.emit_with_offset(builder, damage, PxPosition::ZERO);
    }

    fn emit_with_offset(
        &self,
        builder: &mut RenderGraphBuilder,
        damage: Option<PxRect>,
        parent_offset: PxPosition,
    ) {
        let intersects_damage = |bounds: Option<PxRect>| {
            damage.is_none_or(|damage| {
                bounds.is_some_and(|bounds| bounds.intersection(&damage).is_some())
            })
        };
        let self_bounds = if parent_offset == PxPosition::ZERO {
            self.bounds
        } else {
            self.bounds.map(|b| shift_rect(b, parent_offset))
        };
        if !intersects_damage(self_bounds) {
            return;
        }
        let total_offset = parent_offset + self.offset;
        match self.clip.as_deref() {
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
        if let Some(draw) = &self.draw && draw.visible {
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
        for child in self.children.values() {
            child.emit_with_offset(builder, damage, total_offset);
        }
        if self.clip.is_some() {
            builder.push_clip_pop();
        }
    }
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
            node.popup = Some(Box::new(crate::popup::PopupConfig {
                position: Box::new(crate::popup::WindowOrigin),
                modal: false,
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
            let previous_root = Arc::clone(
                tree.frame_scene
                    .root
                    .as_ref()
                    .expect("test fixture provides as_ref"),
            );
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
}
