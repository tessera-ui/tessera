use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use crate::{NodeId, PxPosition, PxSize, modifier::OrderedModifierAction, time::Instant};

use super::{
    ComponentNodeMetaDatas, ComponentNodeTree, NodeRole, PointerDispatchPlan, PointerNodePlan,
    blocked_by_modal, bounds_hit_path, record_frame_stage, resolve_node_input_context,
};

#[cfg(any(
    target_os = "android",
    target_os = "ios",
    target_os = "macos",
    target_os = "windows",
    target_os = "linux"
))]
use crate::{PxRect, render_graph::PlatformViewInputBlocker};

const CELL_SIZE: f32 = 256.0;
const MAX_CELLS: usize = 256;

struct Entry {
    plan: Rc<PointerNodePlan>,
    order: Vec<usize>,
    #[cfg(any(
        target_os = "android",
        target_os = "ios",
        target_os = "macos",
        target_os = "windows",
        target_os = "linux"
    ))]
    bounds: PxRect,
    #[cfg(any(
        target_os = "android",
        target_os = "ios",
        target_os = "macos",
        target_os = "windows",
        target_os = "linux"
    ))]
    blocks_native_input: bool,
    coverage: Coverage,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CellRange {
    min: (i32, i32),
    max: (i32, i32),
}

impl CellRange {
    fn contains(self, (x, y): (i32, i32)) -> bool {
        x >= self.min.0 && x <= self.max.0 && y >= self.min.1 && y <= self.max.1
    }

    fn iter(self) -> impl Iterator<Item = (i32, i32)> {
        (self.min.0..=self.max.0).flat_map(move |x| (self.min.1..=self.max.1).map(move |y| (x, y)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Coverage {
    Hidden,
    Grid(CellRange),
    Oversized,
}

impl Coverage {
    fn contains(self, cell: (i32, i32)) -> bool {
        matches!(self, Self::Grid(range) if range.contains(cell))
    }
}

type HitCache = HashMap<(u32, u32), Rc<[NodeId]>>;

#[derive(Default)]
pub(super) struct PointerIndex {
    eligible: HashSet<NodeId>,
    entries: HashMap<NodeId, Entry>,
    cells: HashMap<(i32, i32), HashSet<NodeId>>,
    oversized: HashSet<NodeId>,
    pending: HashSet<NodeId>,
    hovered: Rc<[NodeId]>,
    changed: HashSet<NodeId>,
    removed: HashSet<NodeId>,
    updates_scratch: Vec<NodeId>,
    hit_cache: RefCell<HitCache>,
    modal: Option<NodeId>,
    popups: Vec<NodeId>,
    pub(super) hit_candidates: Cell<u64>,
    grid_additions: usize,
    grid_removals: usize,
}

fn cell(position: PxPosition) -> (i32, i32) {
    (
        (position.x / CELL_SIZE).floor() as i32,
        (position.y / CELL_SIZE).floor() as i32,
    )
}

impl PointerIndex {
    #[inline]
    pub(super) fn has_no_hover_or_pending(&self) -> bool {
        self.hovered.is_empty() && self.pending.is_empty()
    }

    #[inline]
    pub(super) fn clear_idle_dispatch_cache(&mut self) {
        if !self.hit_cache.get_mut().is_empty() {
            self.hit_cache.get_mut().clear();
        }
        self.hit_candidates.set(0);
    }

    pub(super) fn begin_dispatch(&mut self, modal: Option<NodeId>, popups: &[NodeId]) {
        self.modal = modal;
        self.popups.clear();
        self.popups.extend_from_slice(popups);
        self.hit_cache.borrow_mut().clear();
        self.hit_candidates.set(0);
    }

    /// Whether `position` lies outside `popup` and every popup it declares.
    pub(super) fn is_outside_popup(
        tree: &ComponentNodeTree,
        metadatas: &ComponentNodeMetaDatas,
        popups: &[NodeId],
        popup: NodeId,
        position: PxPosition,
    ) -> bool {
        !popups.iter().any(|&candidate| {
            candidate.ancestors(tree).any(|id| id == popup)
                && popup_contains(metadatas, candidate, position)
        })
    }
}

fn popup_contains(metadatas: &ComponentNodeMetaDatas, popup: NodeId, position: PxPosition) -> bool {
    metadatas.get(&popup).is_some_and(|metadata| {
        metadata.abs_position.is_some()
            && metadata
                .local_to_window()
                .zip(metadata.computed_data)
                .is_some_and(|(transform, size)| {
                    transform
                        .map_rect(crate::FloatRect::from_position_size(
                            PxPosition::ZERO,
                            PxSize::new(size.width, size.height),
                        ))
                        .contains(position)
                })
    })
}

fn popup_is_interactive(tree: &ComponentNodeTree, popup: NodeId) -> bool {
    tree.get(popup)
        .and_then(|node| node.get().popup())
        .is_none_or(|config| config.interactive)
}

/// Whether a modal popup, or the topmost interactive popup under `position`,
/// hides `node_id` from pointer input at that position. Nodes inside a
/// non-interactive popup are always occluded.
pub(super) fn pointer_occluded(
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    modal: Option<NodeId>,
    popups: &[NodeId],
    node_id: NodeId,
    position: PxPosition,
) -> bool {
    if node_id
        .ancestors(tree)
        .any(|id| !popup_is_interactive(tree, id))
    {
        return true;
    }
    blocked_by_modal(tree, modal, node_id)
        || popups
            .iter()
            .rev()
            .find(|&&popup| {
                popup_is_interactive(tree, popup) && popup_contains(metadatas, popup, position)
            })
            .is_some_and(|&popup| !node_id.ancestors(tree).any(|id| id == popup))
}

impl PointerIndex {
    pub(super) fn invalidate(
        &mut self,
        tree: &ComponentNodeTree,
        changed: &HashSet<NodeId>,
        removed: &HashSet<NodeId>,
    ) {
        if !changed.is_empty() {
            let has_eligible = !self.eligible.is_empty();
            for &id in changed {
                if (has_eligible && self.eligible.contains(&id)) || has_pointer_input(tree, id) {
                    self.changed.insert(id);
                }
            }
        }
        if !removed.is_empty() {
            self.removed.extend(removed);
        }
    }

    pub(super) fn update(
        &mut self,
        tree: &ComponentNodeTree,
        metadatas: &ComponentNodeMetaDatas,
    ) -> usize {
        self.grid_additions = 0;
        self.grid_removals = 0;
        if self.removed.is_empty()
            && self.changed.is_empty()
            && (self.eligible.is_empty()
                || (metadatas.geometry_changed.is_empty()
                    && metadatas.placement_order_changed.is_empty()))
        {
            return 0;
        }
        let mut stage_timer =
            tracing::enabled!(target: "tessera_ui::frame_cost", tracing::Level::DEBUG)
                .then(Instant::now);
        let mut removed = std::mem::take(&mut self.removed);
        let mut structural = std::mem::take(&mut self.changed);
        let mut updates = std::mem::take(&mut self.updates_scratch);
        updates.clear();
        let geometry = &metadatas.geometry_changed;
        let order_changed = &metadatas.placement_order_changed;
        // Retire removals before registering current structural nodes.
        // A tree reset can reuse identities present in both journals.
        for &id in &removed {
            self.eligible.remove(&id);
            self.remove(id);
            self.pending.remove(&id);
        }
        if !removed.is_empty() && self.hovered.iter().any(|id| removed.contains(id)) {
            self.hovered = self
                .hovered
                .iter()
                .copied()
                .filter(|id| !removed.contains(id))
                .collect();
        }
        for &id in &structural {
            if has_pointer_input(tree, id) {
                self.eligible.insert(id);
                updates.push(id);
            } else if self.eligible.remove(&id) {
                self.remove(id);
            }
        }
        let has_structural = !structural.is_empty();
        if self.eligible.len() < geometry.len() + order_changed.len() {
            for &id in &self.eligible {
                if (geometry.contains(&id) || order_changed.contains(&id))
                    && (!has_structural || !structural.contains(&id))
                {
                    updates.push(id);
                }
            }
        } else {
            for &id in geometry {
                if self.eligible.contains(&id) && (!has_structural || !structural.contains(&id)) {
                    updates.push(id);
                }
            }
            for &id in order_changed {
                if self.eligible.contains(&id)
                    && !geometry.contains(&id)
                    && (!has_structural || !structural.contains(&id))
                {
                    updates.push(id);
                }
            }
        }
        if tracing::enabled!(target: "tessera_ui::frame_cost", tracing::Level::TRACE) {
            let mut structural_nodes = HashMap::default();
            let mut stale = 0_usize;
            for &id in &structural {
                if let Some(node) = tree.get(id).filter(|node| !node.is_removed()) {
                    *structural_nodes
                        .entry(node.get().fn_name)
                        .or_insert(0_usize) += 1;
                } else {
                    stale += 1;
                }
            }
            tracing::trace!(
                target: "tessera_ui::frame_cost",
                geometry = geometry.len(),
                structural = structural.len(),
                removed = removed.len(),
                stale,
                ?structural_nodes,
                "pointer_index_invalidations"
            );
        }
        record_frame_stage(&mut stage_timer, "pointer_invalidations");
        for &id in &updates {
            let Some(node) = tree.get(id).filter(|node| !node.is_removed()) else {
                self.remove(id);
                continue;
            };
            let node = node.get();
            if node.role != NodeRole::Layout {
                if self.entries.contains_key(&id) {
                    self.remove(id);
                }
                continue;
            }
            let raw_input = node.interaction().has_pointer_handlers();
            #[cfg(any(
                target_os = "android",
                target_os = "ios",
                target_os = "macos",
                target_os = "windows",
                target_os = "linux"
            ))]
            let blocks_native_input = raw_input || node.modifier.has_pointer_input();
            let Some(metadata) = metadatas.get(&id) else {
                self.remove(id);
                continue;
            };
            if !raw_input && metadata.input_transforms.is_none() {
                if self.entries.contains_key(&id) {
                    self.remove(id);
                }
                continue;
            }
            if metadata.abs_position.is_none() {
                self.remove(id);
                continue;
            }
            let previous = self.entries.remove(&id);
            let previous_coverage = previous
                .as_ref()
                .map_or(Coverage::Hidden, |entry| entry.coverage);
            let was_exposed = previous_coverage != Coverage::Hidden;
            let retained = previous.filter(|_| !structural.contains(&id));
            let (retained_plan, retained_order) = match retained {
                Some(entry) => (
                    Some(entry.plan),
                    (!order_changed.contains(&id)).then_some(entry.order),
                ),
                None => (None, None),
            };
            let Some(context) = resolve_node_input_context(tree, metadatas, id) else {
                self.update_coverage(id, previous_coverage, Coverage::Hidden);
                continue;
            };
            let plan = if let Some(mut plan) = retained_plan {
                Rc::make_mut(&mut plan).context = context;
                plan
            } else {
                Rc::new(PointerNodePlan {
                    context,
                    modifier: node.modifier.clone(),
                })
            };
            let context = &plan.context;
            let size = PxSize::new(
                context.node_computed_data.width,
                context.node_computed_data.height,
            );
            let mut bounds = raw_input.then(|| {
                context
                    .local_to_window
                    .map_rect(crate::FloatRect::from_position_size(PxPosition::ZERO, size))
                    .outward()
            });
            let mut position = context.base_abs_pos;
            for (index, action) in plan.modifier.ordered_actions().into_iter().enumerate() {
                if let Some(transform) = context
                    .input_transforms
                    .as_ref()
                    .and_then(|transforms| transforms.get(index))
                {
                    position = transform.translation();
                }
                match action {
                    OrderedModifierAction::Placement(placement) => {
                        if context.input_transforms.is_none() {
                            crate::work::record(
                                context.instance_logic_id,
                                crate::work::WorkPhase::Transform,
                                placement.node().diagnostic_name(),
                            );
                            position = placement.node().transform_position(position);
                        }
                    }
                    OrderedModifierAction::Cursor(_)
                    | OrderedModifierAction::PointerPreviewInput(_)
                    | OrderedModifierAction::PointerInput(_)
                    | OrderedModifierAction::PointerFinalInput(_) => {
                        let rect =
                            crate::LocalToWindow::new(context.local_to_window.scale(), position)
                                .expect("layout scale is finite and positive")
                                .map_rect(crate::FloatRect::from_position_size(
                                    PxPosition::ZERO,
                                    size,
                                ))
                                .outward();
                        bounds = Some(bounds.map_or(rect, |bounds| bounds.union(&rect)));
                    }
                    _ => {}
                }
            }
            let Some(mut bounds) = bounds else {
                self.update_coverage(id, previous_coverage, Coverage::Hidden);
                continue;
            };
            let mut exposed = bounds.width.0 > 0 && bounds.height.0 > 0;
            if let Some(clip) = context.event_clip_rect {
                if let Some(clipped) = bounds.intersection(&clip) {
                    bounds = clipped;
                } else {
                    exposed = false;
                }
            }
            let min = cell(PxPosition::new(bounds.x, bounds.y));
            let max = cell(PxPosition::from_f32_xy(
                bounds.x.0 as f32 + bounds.width.0 as f32,
                bounds.y.0 as f32 + bounds.height.0 as f32,
            ));
            let width = (i64::from(max.0) - i64::from(min.0) + 1).max(0);
            let height = (i64::from(max.1) - i64::from(min.1) + 1).max(0);
            let coverage = if !exposed {
                Coverage::Hidden
            } else if width.saturating_mul(height) > MAX_CELLS as i64 {
                Coverage::Oversized
            } else {
                Coverage::Grid(CellRange { min, max })
            };
            self.update_coverage(id, previous_coverage, coverage);
            let path = retained_order.unwrap_or_else(|| super::layer_order_path(tree, id));
            self.entries.insert(
                id,
                Entry {
                    plan,
                    order: path,
                    #[cfg(any(
                        target_os = "android",
                        target_os = "ios",
                        target_os = "macos",
                        target_os = "windows",
                        target_os = "linux"
                    ))]
                    bounds,
                    #[cfg(any(
                        target_os = "android",
                        target_os = "ios",
                        target_os = "macos",
                        target_os = "windows",
                        target_os = "linux"
                    ))]
                    blocks_native_input,
                    coverage,
                },
            );
            if exposed || was_exposed || structural.contains(&id) {
                self.pending.insert(id);
            }
        }
        record_frame_stage(&mut stage_timer, "pointer_index");
        tracing::debug!(target: "tessera_ui::frame_cost", additions = self.grid_additions, removals = self.grid_removals, "pointer_grid_changes");
        let update_count = updates.len();
        updates.clear();
        self.updates_scratch = updates;
        removed.clear();
        if self.removed.is_empty() {
            self.removed = removed;
        }
        structural.clear();
        if self.changed.is_empty() {
            self.changed = structural;
        }
        update_count
    }

    fn remove(&mut self, id: NodeId) -> Option<Entry> {
        let entry = self.entries.remove(&id);
        if let Some(entry) = &entry {
            self.update_coverage(id, entry.coverage, Coverage::Hidden);
        }
        self.oversized.remove(&id);
        entry
    }

    fn update_coverage(&mut self, id: NodeId, previous: Coverage, next: Coverage) {
        if previous == next {
            return;
        }
        if let Coverage::Grid(range) = previous {
            for cell in range.iter().filter(|&cell| !next.contains(cell)) {
                if let Some(nodes) = self.cells.get_mut(&cell) {
                    if nodes.remove(&id) {
                        self.grid_removals += 1;
                    }
                    if nodes.is_empty() {
                        self.cells.remove(&cell);
                    }
                }
            }
        }
        if let Coverage::Grid(range) = next {
            for cell in range.iter().filter(|&cell| !previous.contains(cell)) {
                if self.cells.entry(cell).or_default().insert(id) {
                    self.grid_additions += 1;
                }
            }
        }
        if previous == Coverage::Oversized {
            self.oversized.remove(&id);
        }
        if next == Coverage::Oversized {
            self.oversized.insert(id);
        }
    }

    fn hits(
        &self,
        tree: &ComponentNodeTree,
        metadatas: &ComponentNodeMetaDatas,
        position: Option<PxPosition>,
    ) -> Rc<[NodeId]> {
        let Some(position) = position else {
            thread_local! {
                static EMPTY_HITS: Rc<[NodeId]> = Rc::from([]);
            }
            return EMPTY_HITS.with(Rc::clone);
        };
        let key = (position.x.to_bits(), position.y.to_bits());
        if let Some(hits) = self.hit_cache.borrow().get(&key) {
            return Rc::clone(hits);
        }
        // Grid cells and `oversized` are disjoint sets of unique node IDs.
        let hits: Rc<[NodeId]> = self
            .cells
            .get(&cell(position))
            .into_iter()
            .flatten()
            .chain(&self.oversized)
            .copied()
            .filter(|&id| {
                self.hit_candidates.set(self.hit_candidates.get() + 1);
                bounds_hit_path(id, tree, metadatas, position).is_some()
                    && !pointer_occluded(tree, metadatas, self.modal, &self.popups, id, position)
            })
            .collect();
        self.hit_cache.borrow_mut().insert(key, Rc::clone(&hits));
        hits
    }

    pub(super) fn sample_targets(
        &self,
        tree: &ComponentNodeTree,
        metadatas: &ComponentNodeMetaDatas,
        position: Option<PxPosition>,
    ) -> Rc<[NodeId]> {
        self.hits(tree, metadatas, position)
    }

    pub(super) fn hit_path(
        &self,
        tree: &ComponentNodeTree,
        metadatas: &ComponentNodeMetaDatas,
        position: Option<PxPosition>,
    ) -> Vec<NodeId> {
        let hits = self.hits(tree, metadatas, position);
        let Some(&leaf) = hits
            .iter()
            .max_by(|a, b| self.entries[a].order.cmp(&self.entries[b].order))
        else {
            return Vec::new();
        };
        let mut path: Vec<_> = super::layer_ancestors(tree, leaf)
            .filter(|id| {
                tree.get(*id)
                    .is_some_and(|node| node.get().role == NodeRole::Layout)
                    && metadatas
                        .get(id)
                        .is_some_and(|metadata| metadata.abs_position.is_some())
            })
            .collect();
        path.reverse();
        path
    }

    #[cfg(any(
        target_os = "android",
        target_os = "ios",
        target_os = "macos",
        target_os = "windows",
        target_os = "linux"
    ))]
    pub(super) fn platform_view_input_blockers(
        &self,
        views: &[(u64, Vec<usize>)],
    ) -> Vec<PlatformViewInputBlocker> {
        views
            .iter()
            .flat_map(|(id, view_order)| {
                self.entries
                    .values()
                    .filter(move |entry| {
                        entry.blocks_native_input
                            && entry.coverage != Coverage::Hidden
                            && entry.order.as_slice() >= view_order.as_slice()
                    })
                    .map(move |entry| PlatformViewInputBlocker {
                        id: *id,
                        bounds: entry.bounds,
                    })
            })
            .collect()
    }

    pub(super) fn plan(
        &mut self,
        tree: &ComponentNodeTree,
        metadatas: &ComponentNodeMetaDatas,
        position: Option<PxPosition>,
        paths: impl Iterator<Item = NodeId>,
    ) -> PointerDispatchPlan {
        let hovered = self.hits(tree, metadatas, position);
        let mut selected = std::mem::take(&mut self.pending);
        let previous_hovered = std::mem::replace(&mut self.hovered, Rc::clone(&hovered));
        selected.extend(previous_hovered.iter().copied());
        selected.extend(hovered.iter().copied());
        selected.extend(paths);
        let mut preorder: Vec<_> = selected
            .into_iter()
            .filter(|id| self.entries.contains_key(id))
            .collect();
        preorder.sort_unstable_by(|a, b| self.entries[a].order.cmp(&self.entries[b].order));
        PointerDispatchPlan {
            postorder: preorder.iter().rev().copied().collect(),
            nodes: preorder
                .iter()
                .map(|id| (*id, self.entries[id].plan.clone()))
                .collect(),
            preorder,
        }
    }
}

fn has_pointer_input(tree: &ComponentNodeTree, id: NodeId) -> bool {
    tree.get(id)
        .filter(|node| !node.is_removed())
        .is_some_and(|node| {
            let node = node.get();
            node.role == NodeRole::Layout
                && (node
                    .interaction_opt()
                    .is_some_and(|interaction| interaction.has_pointer_handlers())
                    || node.modifier.has_pointer_input())
        })
}

#[cfg(test)]
mod tests {

    use crate::{
        ComputedData, Constraint, LayoutResult, Modifier, Px, PxPosition, State,
        layout::{MeasureScope, layout},
        modifier::{LayoutPolicy, PlacementModifierNode, PointerInputModifierNode},
        remember,
        runtime::TesseraRuntime,
        tessera,
        testing::UiTest,
    };

    #[derive(Clone, Default, PartialEq)]
    struct PointerProbe {
        position: crate::testing::TestProbe<Option<State<PxPosition>>>,
        size: crate::testing::TestProbe<Option<State<ComputedData>>>,
        placed: crate::testing::TestProbe<Option<State<bool>>>,
        rebuild: crate::testing::TestProbe<Option<State<bool>>>,
        observed_handler: crate::testing::TestProbe<bool>,
    }

    #[derive(Clone, PartialEq)]
    struct Canvas(State<bool>);

    impl LayoutPolicy for Canvas {
        fn measure(
            &self,
            scope: &mut MeasureScope<'_>,
        ) -> Result<LayoutResult, crate::MeasurementError> {
            let child = scope.children()[0].measure(scope, &Constraint::NONE)?;
            let mut result = LayoutResult::new(ComputedData {
                width: Px(8000),
                height: Px(8000),
            });
            if self.0.get() {
                result.place_child(child, PxPosition::ZERO);
            }
            Ok(result)
        }
    }

    #[derive(Clone, PartialEq)]
    struct ControlSize(State<ComputedData>);

    impl LayoutPolicy for ControlSize {
        fn measure(
            &self,
            _: &mut MeasureScope<'_>,
        ) -> Result<LayoutResult, crate::MeasurementError> {
            Ok(LayoutResult::new(self.0.get()))
        }
    }

    #[derive(PartialEq)]
    struct Position(State<PxPosition>);

    impl PlacementModifierNode for Position {
        fn transform_position(&self, position: PxPosition) -> PxPosition {
            position + self.0.get()
        }
    }

    struct Input(bool, crate::testing::TestProbe<bool>);

    impl PointerInputModifierNode for Input {
        fn on_pointer_input(&self, input: crate::PointerInput<'_>) {
            if input.pass == crate::PointerEventPass::Main {
                self.1.set(self.0);
            }
        }
    }

    #[tessera]
    fn moving_control(probe: PointerProbe) {
        let position = remember(|| PxPosition::new(Px(10), Px(10)));
        let size = remember(|| ComputedData {
            width: Px(20),
            height: Px(20),
        });
        let placed = remember(|| true);
        let rebuild = remember(|| false);
        probe.position.set(Some(position));
        probe.size.set(Some(size));
        probe.placed.set(Some(placed));
        probe.rebuild.set(Some(rebuild));
        let generation = rebuild.get();
        crate::layout::layout(Canvas(placed)).child(move || {
            crate::layout::layout(ControlSize(size)).modifier(
                Modifier::new()
                    .push_placement(Position(position))
                    .push_pointer_input(Input(generation, probe.observed_handler.clone())),
            );
        });
    }

    #[derive(Clone, Default, PartialEq)]
    struct AsyncPointerProbe {
        detector_starts: crate::testing::TestProbe<usize>,
        pressed: crate::testing::TestProbe<bool>,
        consumed: crate::testing::TestProbe<bool>,
        parent_pressed: crate::testing::TestProbe<bool>,
    }

    #[tessera]
    fn async_pointer_control(probe: AsyncPointerProbe) {
        let size = crate::remember(|| ComputedData {
            width: Px(80),
            height: Px(80),
        });
        let parent_probe = probe.clone();
        layout(ControlSize(size)).modifier(
            Modifier::new()
                .pointer_input_once(move |mut scope| {
                    let probe = probe.clone();
                    async move {
                        probe.detector_starts.with_mut(|count| *count += 1);
                        loop {
                            let Some(mut down) = scope
                                .await_first_down(
                                    crate::PointerEventPass::Main,
                                    Some(crate::PressKeyEventType::Left),
                                    crate::DownRequirement::Unconsumed,
                                )
                                .await
                            else {
                                return;
                            };
                            probe.pressed.set(true);
                            let consumed = down.change.is_consumed();
                            down.change.consume();
                            probe.consumed.set(!consumed && down.change.is_consumed());
                            if matches!(
                                scope
                                    .wait_for_up_or_cancellation(
                                        crate::PointerEventPass::Main,
                                        down.change.pointer_id,
                                    )
                                    .await,
                                crate::GestureEnd::Cancelled
                            ) {
                                return;
                            }
                        }
                    }
                })
                .pointer_input_once(move |mut scope| {
                    let probe = parent_probe.clone();
                    async move {
                        if scope
                            .await_first_down(
                                crate::PointerEventPass::Main,
                                Some(crate::PressKeyEventType::Left),
                                crate::DownRequirement::Unconsumed,
                            )
                            .await
                            .is_some()
                        {
                            probe.parent_pressed.set(true);
                        }
                    }
                }),
        );
    }

    #[test]
    fn asynchronous_pointer_detector_runs_in_the_current_pass_and_consumes_live_input() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let probe = AsyncPointerProbe::default();
        let mut session = UiTest::new()
            .content(|| async_pointer_control(probe.clone()))
            .viewport(80, 80);
        session.frame();
        session.pointer_press(
            crate::MOUSE_POINTER_ID,
            PxPosition::new(Px(20), Px(20)),
            crate::PressKeyEventType::Left,
        );
        session.frame();
        assert!(probe.pressed.get());
        assert!(probe.consumed.get());
        assert!(!probe.parent_pressed.get());
    }

    #[test]
    fn asynchronous_pointer_detector_hover_does_not_leave_pending_dispatch_work() {
        let probe = AsyncPointerProbe::default();
        let mut session = UiTest::new()
            .content(|| async_pointer_control(probe.clone()))
            .viewport(80, 80);
        session.frame();
        session.pointer_move(crate::MOUSE_POINTER_ID, PxPosition::new(Px(20), Px(20)));
        session.frame();
        assert!(
            !session.run(crate::dispatcher::has_pending),
            "hovering a pointer_input node must not leave pending dispatch work"
        );
        // Subsequent idle frame with cursor still inside the node must also stay quiet.
        session.frame();
        assert!(
            !session.run(crate::dispatcher::has_pending),
            "resting cursor on a pointer_input node must not schedule continuous redraws"
        );
    }

    #[test]
    fn density_recomposition_keeps_pointer_targets_and_detectors_live() {
        let probe = AsyncPointerProbe::default();
        let mut session = UiTest::new()
            .content(|| async_pointer_control(probe.clone()))
            .viewport(160, 160)
            .scale_factor(2.625);
        let position = PxPosition::new(Px(20), Px(20));
        session.frame();
        session.click_at(position);
        assert!(probe.pressed.get());

        for density in [2.375, 2.625] {
            session.run(|| crate::dp::set_scale_factor(density));
            session.frame();
            probe.pressed.set(false);
            probe.consumed.set(false);
            session.click_at(position);
            assert!(probe.pressed.get(), "no press at density {density}");
            assert!(probe.consumed.get(), "press was not consumed at {density}");
            assert!(!probe.parent_pressed.get());
            assert_eq!(probe.detector_starts.get(), 1);
        }
    }

    #[tessera]
    fn removable_pointer_detector(
        attachment: crate::testing::TestProbe<Option<State<bool>>>,
        cancelled: crate::testing::TestProbe<bool>,
    ) {
        struct ObserveCancellation(crate::testing::TestProbe<bool>);

        impl Drop for ObserveCancellation {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }

        let attached = remember(|| true);
        attachment.set(Some(attached));
        let size = remember(|| ComputedData {
            width: Px(80),
            height: Px(80),
        });
        let modifier = if attached.get() {
            Modifier::new().pointer_input_once(move |_| {
                let cancellation = ObserveCancellation(cancelled.clone());
                async move {
                    let _cancellation = cancellation;
                    std::future::pending::<()>().await;
                }
            })
        } else {
            Modifier::new()
        };
        layout(ControlSize(size)).modifier(modifier);
    }

    #[test]
    fn removing_pointer_modifier_cancels_its_detector_without_unmounting_layout() {
        let attachment = crate::testing::TestProbe::default();
        let cancelled = crate::testing::TestProbe::default();
        let mut session = UiTest::new()
            .viewport(80, 80)
            .content(|| removable_pointer_detector(attachment.clone(), cancelled.clone()));
        session.frames(2);
        assert!(!cancelled.get());
        attachment.get().unwrap().set(false);
        session.frames(1);
        assert!(cancelled.get());
    }

    #[test]
    fn pointer_grid_reuses_overlapping_cells_and_updates_hits_across_visibility_and_size_changes() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let probe = PointerProbe::default();
        let mut session = UiTest::new()
            .content(|| moving_control(probe.clone()))
            .viewport(8000, 8000);
        session.frame();
        let target = TesseraRuntime::with(|runtime| {
            let index = &runtime.component_tree.pointer_index;
            assert_eq!(index.eligible.len(), 1);
            *index
                .eligible
                .iter()
                .next()
                .expect("test fixture value is present")
        });
        let check = |additions, removals, hit: PxPosition, expected| {
            TesseraRuntime::with(|runtime| {
                let tree = &runtime.component_tree;
                let index = &tree.pointer_index;
                assert_eq!(
                    (index.grid_additions, index.grid_removals),
                    (additions, removals)
                );
                assert_eq!(
                    index
                        .sample_targets(tree.tree(), tree.metadatas(), Some(hit))
                        .contains(&target),
                    expected
                );
            });
        };
        check(1, 0, PxPosition::new(Px(15), Px(15)), true);
        let position = probe.position.get().expect("test fixture entry exists");
        position.set(PxPosition::new(Px(40), Px(10)));
        session.frames(1);
        check(0, 0, PxPosition::new(Px(15), Px(15)), false);
        check(0, 0, PxPosition::new(Px(45), Px(15)), true);
        position.set(PxPosition::new(Px(250), Px(10)));
        session.frames(1);
        check(1, 0, PxPosition::new(Px(265), Px(15)), true);
        position.set(PxPosition::new(Px(270), Px(10)));
        session.frames(1);
        check(0, 1, PxPosition::new(Px(265), Px(15)), false);
        check(0, 1, PxPosition::new(Px(275), Px(15)), true);

        let placed = probe.placed.get().expect("test fixture entry exists");
        placed.set(false);
        session.frames(1);
        check(0, 1, PxPosition::new(Px(275), Px(15)), false);
        placed.set(true);
        session.frames(1);
        check(1, 0, PxPosition::new(Px(275), Px(15)), true);

        let size = probe.size.get().expect("test fixture entry exists");
        size.set(ComputedData {
            width: Px(5000),
            height: Px(5000),
        });
        session.frames(1);
        check(0, 1, PxPosition::new(Px(500), Px(500)), true);
        size.set(ComputedData {
            width: Px(20),
            height: Px(20),
        });
        session.frames(1);
        check(1, 0, PxPosition::new(Px(500), Px(500)), false);
        check(1, 0, PxPosition::new(Px(275), Px(15)), true);

        TesseraRuntime::with_mut(|runtime| {
            let tree = &mut runtime.component_tree;
            let canvas = super::super::geometry_parent(tree.tree(), target)
                .expect("test fixture value is present");
            tree.metadatas.entry_or_default(canvas).clips_children = true;
            tree.metadatas.mark_geometry_dirty(canvas);
        });
        position.set(PxPosition::new(Px(8100), Px(10)));
        session.frames(1);
        check(0, 1, PxPosition::new(Px(8105), Px(15)), false);
        TesseraRuntime::with(|runtime| {
            assert!(
                runtime
                    .component_tree
                    .pointer_index
                    .entries
                    .contains_key(&target)
            );
        });
        position.set(PxPosition::new(Px(270), Px(10)));
        session.frames(1);
        check(1, 0, PxPosition::new(Px(275), Px(15)), true);
        session.frames(1);
        check(0, 0, PxPosition::new(Px(275), Px(15)), true);

        probe.observed_handler.set(false);
        probe
            .rebuild
            .get()
            .expect("test fixture entry exists")
            .set(true);
        session.frames(1);
        assert!(
            probe.observed_handler.get(),
            "replay must replace the cached input handler"
        );
        TesseraRuntime::with(|runtime| {
            let tree = &runtime.component_tree;
            let current = *tree
                .pointer_index
                .eligible
                .iter()
                .next()
                .expect("test fixture value is present");
            assert!(
                tree.pointer_index
                    .sample_targets(
                        tree.tree(),
                        tree.metadatas(),
                        Some(PxPosition::new(Px(275), Px(15)))
                    )
                    .contains(&current)
            );
        });
    }

    #[derive(Clone, Default, PartialEq)]
    struct NonInteractivePopupProbe {
        under_clicks: crate::testing::TestProbe<usize>,
        popup_clicks: crate::testing::TestProbe<usize>,
        interactive: crate::testing::TestProbe<Option<State<bool>>>,
    }

    struct PressCounter(crate::testing::TestProbe<usize>);

    impl PointerInputModifierNode for PressCounter {
        fn on_pointer_input(&self, input: crate::PointerInput<'_>) {
            if input.pass != crate::PointerEventPass::Main {
                return;
            }
            for change in input.pointer_changes.iter_mut() {
                if matches!(
                    change.content,
                    crate::CursorEventContent::Pressed(crate::PressKeyEventType::Left)
                ) && !change.is_consumed()
                {
                    change.consume();
                    self.0.with_mut(|count| *count += 1);
                }
            }
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    struct FixedBox(i32, i32);

    impl LayoutPolicy for FixedBox {
        fn measure(
            &self,
            scope: &mut MeasureScope<'_>,
        ) -> Result<LayoutResult, crate::MeasurementError> {
            let size = ComputedData {
                width: Px(self.0),
                height: Px(self.1),
            };
            let mut result = LayoutResult::new(size);
            if let Some(&child) = scope.children().first() {
                child.measure(scope, &Constraint::exact(size.width, size.height))?;
                result.place_child(child, PxPosition::ZERO);
            }
            Ok(result)
        }
    }

    #[tessera]
    fn non_interactive_popup_fixture(probe: NonInteractivePopupProbe) {
        let interactive = remember(|| false);
        probe.interactive.set(Some(interactive));
        let under_clicks = probe.under_clicks.clone();
        let popup_clicks = probe.popup_clicks.clone();
        layout(FixedBox(100, 100))
            .modifier(Modifier::new().push_pointer_input(PressCounter(under_clicks)))
            .child(move || {
                let popup_clicks = popup_clicks.clone();
                crate::popup::popup(crate::popup::WindowOrigin)
                    .modal(interactive.get())
                    .interactive(interactive.get())
                    .child(move || {
                        layout(FixedBox(100, 100)).modifier(
                            Modifier::new().push_pointer_input(PressCounter(popup_clicks)),
                        );
                    });
            });
    }

    #[test]
    fn non_interactive_popup_does_not_occlude_or_intercept_underneath() {
        let probe = NonInteractivePopupProbe::default();
        let fixture_probe = probe.clone();
        let mut ui = UiTest::new()
            .viewport(100, 100)
            .content(move || non_interactive_popup_fixture(fixture_probe.clone()));
        ui.frame();
        let center = PxPosition::new(Px(50), Px(50));
        ui.click_at(center);
        ui.frame();
        assert_eq!(probe.under_clicks.get(), 1);
        assert_eq!(probe.popup_clicks.get(), 0);

        probe
            .interactive
            .get()
            .expect("interactive state")
            .set(true);
        ui.frame();
        ui.click_at(center);
        ui.frame();
        assert_eq!(probe.under_clicks.get(), 1);
        assert_eq!(probe.popup_clicks.get(), 1);

        probe
            .interactive
            .get()
            .expect("interactive state")
            .set(false);
        ui.frame();
        ui.click_at(center);
        ui.frame();
        assert_eq!(probe.under_clicks.get(), 2);
        assert_eq!(probe.popup_clicks.get(), 1);
    }

    struct BlockBubbling;

    impl PointerInputModifierNode for BlockBubbling {
        fn receives_consumed(&self) -> bool {
            true
        }

        fn on_pointer_input(&self, mut input: crate::PointerInput<'_>) {
            if input.pass == crate::PointerEventPass::Main {
                input.block_cursor();
            }
        }
    }

    struct ChildPressTracker {
        pressed: State<bool>,
        press_count: crate::testing::TestProbe<usize>,
        release_count: crate::testing::TestProbe<usize>,
    }

    impl PointerInputModifierNode for ChildPressTracker {
        fn on_pointer_input(&self, input: crate::PointerInput<'_>) {
            if input.pass != crate::PointerEventPass::Main {
                return;
            }
            for change in input.pointer_changes.iter_mut() {
                if change.is_consumed() {
                    continue;
                }
                match change.content {
                    crate::CursorEventContent::Pressed(crate::PressKeyEventType::Left) => {
                        self.press_count.with_mut(|n| *n += 1);
                        self.pressed.set(true);
                    }
                    crate::CursorEventContent::Released(crate::PressKeyEventType::Left) => {
                        change.consume();
                        self.release_count.with_mut(|n| *n += 1);
                        self.pressed.set(false);
                    }
                    _ => {}
                }
            }
        }
    }

    #[derive(Clone, Default, PartialEq)]
    struct SiblingPopupOrderProbe {
        show_popup: crate::testing::TestProbe<Option<State<bool>>>,
        press_count: crate::testing::TestProbe<usize>,
        release_count: crate::testing::TestProbe<usize>,
    }

    #[tessera]
    fn sibling_popup_child(
        press_count: crate::testing::TestProbe<usize>,
        release_count: crate::testing::TestProbe<usize>,
    ) {
        let pressed = remember(|| false);
        let _active = pressed.get();
        layout(FixedBox(100, 60)).modifier(Modifier::new().push_pointer_input(ChildPressTracker {
            pressed,
            press_count,
            release_count,
        }));
    }

    #[tessera]
    fn dummy_popup() {
        crate::popup::popup(crate::popup::WindowOrigin)
            .interactive(false)
            .child(|| {
                layout(FixedBox(10, 10));
            });
    }

    #[tessera]
    fn sibling_popup_parent(
        press_count: crate::testing::TestProbe<usize>,
        release_count: crate::testing::TestProbe<usize>,
    ) {
        layout(FixedBox(100, 60))
            .modifier(Modifier::new().push_pointer_input(BlockBubbling))
            .child(move || {
                sibling_popup_child(press_count.clone(), release_count.clone());
            });
    }

    #[tessera]
    fn sibling_popup_order_fixture(probe: SiblingPopupOrderProbe) {
        let show_popup = remember(|| false);
        probe.show_popup.set(Some(show_popup));
        let press_count = probe.press_count.clone();
        let release_count = probe.release_count.clone();
        layout(FixedBox(100, 100)).child(move || {
            if show_popup.get() {
                dummy_popup();
                dummy_popup();
            }
            sibling_popup_parent(press_count.clone(), release_count.clone());
        });
    }

    #[test]
    fn sibling_popup_mount_and_unmount_keeps_pointer_order_consistent_when_child_rebuilds() {
        let probe = SiblingPopupOrderProbe::default();
        let fixture_probe = probe.clone();
        let mut ui = UiTest::new()
            .viewport(100, 100)
            .content(move || sibling_popup_order_fixture(fixture_probe.clone()));
        ui.frame();
        let show_popup = probe.show_popup.get().expect("show_popup state");

        // Mount then unmount sibling popups before the blocking parent container so its
        // sibling_index shifts 0 -> 2 -> 0.
        show_popup.set(true);
        ui.frames(2);
        show_popup.set(false);
        ui.frames(2);

        let center = PxPosition::new(Px(50), Px(30));
        ui.pointer_press(1, center, crate::PressKeyEventType::Left);
        ui.frames(2);
        ui.pointer_release(1, center, crate::PressKeyEventType::Left);
        ui.frames(2);
        assert_eq!(probe.press_count.get(), 1);
        assert_eq!(
            probe.release_count.get(),
            1,
            "parent block_cursor must not run before the child after sibling popup unmount"
        );

        ui.pointer_press(2, center, crate::PressKeyEventType::Left);
        ui.frames(2);
        ui.pointer_release(2, center, crate::PressKeyEventType::Left);
        ui.frames(2);
        assert_eq!(probe.press_count.get(), 2);
        assert_eq!(probe.release_count.get(), 2);
    }
}
