//! Accessibility trees and action dispatch for assistive technology.
//!
//! ## Usage
//!
//! Expose controls, text, and semantic groups to assistive technology.

use std::collections::BTreeMap;

use accesskit::{Node, NodeId as AccessKitNodeId, Rect, TreeId, TreeInfo, TreeUpdate};
use indextree::NodeId as ComponentNodeId;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use crate::{
    accessibility::{AccessibilityId, StoredSemantics},
    component_tree::{
        ComponentNodeMetaDatas, ComponentNodeTree, ComputedData, NodeRole, blocked_by_modal,
        layer_ancestors, layer_order_prefix, sibling_index,
    },
    focus::{FocusOwner, bind_focus_owner},
    px::PxPosition,
};

struct DescendantContext {
    tooltip: Option<String>,
    traverses: bool,
}

struct SemanticEntry {
    parent: Option<AccessKitNodeId>,
    order: Vec<usize>,
    children: BTreeMap<Vec<usize>, AccessKitNodeId>,
    node: Node,
}

#[derive(Default)]
pub(crate) struct AccessibilityIndex {
    components: HashMap<ComponentNodeId, (AccessKitNodeId, Option<DescendantContext>)>,
    nodes: HashMap<AccessKitNodeId, SemanticEntry>,
    focused: BTreeMap<Vec<usize>, AccessKitNodeId>,
    pending: HashSet<AccessKitNodeId>,
    root: Option<AccessKitNodeId>,
    root_label: Option<String>,
    last_focus: Option<AccessKitNodeId>,
    changed: HashSet<ComponentNodeId>,
    previous_changed_count: usize,
    geometry_changed: HashSet<ComponentNodeId>,
    removed: HashSet<ComponentNodeId>,
    /// The modal popup outside of which semantics are hidden.
    modal: Option<ComponentNodeId>,
    #[cfg(test)]
    ancestor_visits: usize,
}

impl AccessibilityIndex {
    pub(crate) fn set_modal(
        &mut self,
        tree: &ComponentNodeTree,
        root: ComponentNodeId,
        modal: Option<ComponentNodeId>,
    ) {
        if self.modal == modal {
            return;
        }
        self.modal = modal;
        if self.root.is_some() {
            let removed = &self.removed;
            self.changed.extend(
                root.descendants(tree)
                    .filter(|id| !removed.contains(id) && !tree[*id].is_removed()),
            );
        }
    }

    #[cfg(test)]
    pub(crate) fn invalidate_geometry(&mut self, changed: &HashSet<ComponentNodeId>) {
        if self.root.is_some() {
            self.geometry_changed.extend(changed);
        }
    }

    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.root.is_some()
    }

    pub(crate) fn invalidate_geometry_slice(
        &mut self,
        changed: &[ComponentNodeId],
        root: ComponentNodeId,
        metadatas: &ComponentNodeMetaDatas,
    ) {
        if self.root.is_none() {
            return;
        }
        let has_components = !self.components.is_empty();
        for &id in changed {
            if id == root
                || (has_components && self.components.contains_key(&id))
                || metadatas
                    .get(&id)
                    .is_some_and(|node| node.accessibility().is_some())
            {
                self.geometry_changed.insert(id);
            }
        }
    }

    pub(crate) fn invalidate_changed_slice(&mut self, changed: &[ComponentNodeId]) {
        if self.root.is_none() {
            return;
        }
        for &id in changed {
            if self.components.contains_key(&id) {
                self.changed.insert(id);
            }
        }
    }

    pub(crate) fn invalidate_placement_order(&mut self, changed: &HashSet<ComponentNodeId>) {
        for id in changed {
            if self
                .components
                .get(id)
                .is_some_and(|(_, context)| context.is_some())
            {
                self.changed.insert(*id);
            }
        }
    }

    pub(crate) fn invalidate(
        &mut self,
        changed: &HashSet<ComponentNodeId>,
        removed: &HashSet<ComponentNodeId>,
    ) {
        if self.root.is_none() {
            return;
        }
        for id in removed {
            self.changed.remove(id);
            self.geometry_changed.remove(id);
            if self.components.contains_key(id) {
                self.removed.insert(*id);
            }
        }
        if removed.is_empty() {
            self.changed.extend(changed.iter().copied());
        } else {
            self.changed
                .extend(changed.iter().filter(|id| !removed.contains(id)).copied());
        }
    }

    pub(crate) fn update(
        &mut self,
        tree: &ComponentNodeTree,
        metadatas: &ComponentNodeMetaDatas,
        root: ComponentNodeId,
    ) -> usize {
        #[cfg(test)]
        {
            self.ancestor_visits = 0;
        }
        let mut changed = if self.root.is_some() {
            std::mem::take(&mut self.changed)
        } else {
            // Until first use, the live tree is the only source of semantic state.
            root.descendants(tree)
                .filter(|id| {
                    *id == root
                        || metadatas
                            .get(id)
                            .is_some_and(|node| node.accessibility().is_some())
                })
                .collect()
        };
        let mut geometry_updated = 0;
        for id in std::mem::take(&mut self.geometry_changed) {
            if changed.contains(&id) || self.removed.contains(&id) {
                continue;
            }
            let Some((key, _)) = self.components.get(&id) else {
                if id == root
                    || metadatas
                        .get(&id)
                        .is_some_and(|node| node.accessibility().is_some())
                {
                    changed.insert(id);
                }
                continue;
            };
            let bounds = semantic_bounds(tree, metadatas, id);
            if let (Some(entry), Some(bounds)) = (self.nodes.get_mut(key), bounds) {
                if entry.node.bounds() != Some(bounds) {
                    entry.node.set_bounds(bounds);
                    self.pending.insert(*key);
                }
                geometry_updated += 1;
            } else {
                changed.insert(id);
            }
        }
        let mut removed = HashMap::default();
        for id in std::mem::take(&mut self.removed) {
            if let Some((key, context)) = self.components.remove(&id) {
                removed.insert(key, context);
            }
        }
        if self.root.is_some() {
            let mut descendants = Vec::new();
            for &id in &changed {
                let Some(component) = tree.get(id).filter(|node| !node.is_removed()) else {
                    continue;
                };
                let key = AccessKitNodeId(component.get().instance_key);
                let previous = self
                    .components
                    .get(&id)
                    .map(|(_, context)| context)
                    .or_else(|| removed.get(&key))
                    .and_then(Option::as_ref);
                let semantics = metadatas
                    .get(&id)
                    .and_then(|node| node.accessibility())
                    .map(StoredSemantics::descendant_context);
                let context_changed = match (previous, semantics) {
                    (None, None) => false,
                    (Some(previous), Some((traverses, tooltip))) => {
                        previous.traverses != traverses || previous.tooltip.as_deref() != tooltip
                    }
                    _ => true,
                };
                if context_changed {
                    descendants.extend(id.children(tree));
                }
            }
            let mut inherited_changes = HashSet::default();
            while let Some(id) = descendants.pop() {
                if inherited_changes.insert(id) {
                    descendants.extend(id.children(tree));
                }
            }
            changed.extend(inherited_changes);
        }
        let mut child_changes = HashSet::default();
        for &id in &changed {
            let Some(component) = tree.get(id).filter(|node| !node.is_removed()) else {
                continue;
            };
            let key = AccessKitNodeId(component.get().instance_key);
            let semantics = metadatas.get(&id).and_then(|node| node.accessibility());
            if id != root && semantics.is_none() {
                if self.components.remove(&id).is_some() {
                    self.remove(key, &mut child_changes);
                }
                continue;
            }
            removed.remove(&key);
            let context = semantics.map(|semantics| {
                let (traverses, tooltip) = semantics.descendant_context();
                DescendantContext {
                    tooltip: tooltip.map(str::to_owned),
                    traverses,
                }
            });
            self.components.insert(id, (key, context));
            let mut parent = None;
            let mut tooltip = None;
            let mut visible = true;
            let mut path = Vec::new();
            let mut skip_composition_order = false;
            if id != root && blocked_by_modal(tree, self.modal, id) {
                visible = false;
            }
            for ancestor in layer_ancestors(tree, id) {
                #[cfg(test)]
                {
                    self.ancestor_visits += 1;
                }
                let metadata = metadatas.get(&ancestor);
                if tree[ancestor].get().role == NodeRole::Layout {
                    let Some(metadata) = metadata else {
                        visible = false;
                        break;
                    };
                    // Overlaid content can change paint order without changing
                    // logical reading order.
                    skip_composition_order = metadata.placement_order.is_some();
                    path.push(metadata.placement_order.map_or_else(
                        || sibling_index(ancestor, tree),
                        |order| usize::try_from(order).unwrap_or(usize::MAX),
                    ));
                    if ancestor != root && metadata.abs_position.is_none() {
                        visible = false;
                    }
                } else if !skip_composition_order {
                    path.push(sibling_index(ancestor, tree));
                }
                if let Some(semantics) = metadata.and_then(|metadata| metadata.accessibility()) {
                    let (traverses, hint) = semantics.descendant_context();
                    tooltip = tooltip.or(hint);
                    if ancestor != id {
                        if !traverses {
                            visible = false;
                        }
                        if parent.is_none() {
                            parent = Some(AccessKitNodeId(tree[ancestor].get().instance_key));
                        }
                    }
                }
            }
            path.reverse();
            let mut layered = layer_order_prefix(tree, id).to_vec();
            layered.append(&mut path);
            let path = layered;
            if id != root && parent.is_none() {
                parent = Some(AccessKitNodeId(tree[root].get().instance_key));
            }
            let built = visible
                .then(|| {
                    build_node(
                        tree,
                        metadatas,
                        id,
                        id == root,
                        self.root_label.as_deref(),
                        tooltip,
                    )
                })
                .flatten();
            let Some((mut node, focused)) = built else {
                self.remove(key, &mut child_changes);
                continue;
            };
            let mut focus_order = path.clone();
            focus_order.push(usize::MAX);
            let previous = self.nodes.get(&key);
            let relink = previous.is_none_or(|entry| entry.parent != parent || entry.order != path);
            if relink {
                if let Some(previous) = previous {
                    let previous_parent = previous.parent;
                    let previous_order = previous.order.clone();
                    if let Some(parent) = previous_parent {
                        if let Some(entry) = self.nodes.get_mut(&parent) {
                            entry.children.remove(&previous_order);
                        }
                        child_changes.insert(parent);
                    }
                    let mut old_focus_order = previous_order;
                    old_focus_order.push(usize::MAX);
                    self.focused.remove(&old_focus_order);
                }
                if let Some(parent) = parent {
                    child_changes.insert(parent);
                }
            }
            if focused {
                self.focused.insert(focus_order, key);
            } else {
                self.focused.remove(&focus_order);
            }
            let entry = self.nodes.entry(key).or_insert_with(|| SemanticEntry {
                parent,
                order: path.clone(),
                children: BTreeMap::new(),
                node: Node::default(),
            });
            entry.parent = parent;
            entry.order = path;
            node.set_children(entry.children.values().copied().collect::<Vec<_>>());
            if entry.node != node {
                entry.node = node;
                self.pending.insert(key);
            }
        }
        for key in removed.into_keys() {
            self.remove(key, &mut child_changes);
        }
        // Parents can be inserted after their children in the change journal.
        for &id in &changed {
            let Some((key, _)) = self.components.get(&id) else {
                continue;
            };
            let Some(entry) = self.nodes.get(key) else {
                continue;
            };
            let (parent, path) = (entry.parent, entry.order.clone());
            if let Some(parent) = parent.filter(|parent| child_changes.contains(parent))
                && let Some(entry) = self.nodes.get_mut(&parent)
            {
                entry.children.insert(path, *key);
            }
        }
        for parent in child_changes {
            if let Some(entry) = self.nodes.get_mut(&parent) {
                let children: Vec<_> = entry.children.values().copied().collect();
                if entry.node.children() != children.as_slice() {
                    entry.node.set_children(children);
                    self.pending.insert(parent);
                }
            }
        }
        self.root = Some(AccessKitNodeId(tree[root].get().instance_key));
        let changed_count = changed.len();
        let updated = changed_count + geometry_updated;
        // Retain large journal capacity only when similar-sized updates recur.
        let recent_count = changed_count.min(std::mem::replace(
            &mut self.previous_changed_count,
            changed_count,
        ));
        let capacity_limit = recent_count.max(64).saturating_mul(2);
        if self.changed.is_empty() && changed.capacity() <= capacity_limit {
            changed.clear();
            self.changed = changed;
        }
        updated
    }

    fn remove(&mut self, key: AccessKitNodeId, changed: &mut HashSet<AccessKitNodeId>) {
        if let Some(entry) = self.nodes.remove(&key) {
            if let Some(parent) = entry.parent {
                if let Some(parent_entry) = self.nodes.get_mut(&parent) {
                    parent_entry.children.remove(&entry.order);
                }
                changed.insert(parent);
            }
            let mut order = entry.order;
            order.push(usize::MAX);
            self.focused.remove(&order);
        }
        self.pending.remove(&key);
    }

    pub(crate) fn set_label(&mut self, label: Option<&str>, root: ComponentNodeId) {
        if self.root_label.as_deref() != label {
            self.root_label = label.map(str::to_owned);
            if self.root.is_some() {
                self.changed.insert(root);
            }
        }
    }

    pub(crate) fn tree_update(
        &mut self,
        tree: &ComponentNodeTree,
        focused: Option<ComponentNodeId>,
        full: bool,
    ) -> Option<TreeUpdate> {
        let root = self.root?;
        let full = full || self.last_focus.is_none();
        let focus = focused
            .and_then(|focused| {
                tree.get(focused).filter(|node| !node.is_removed())?;
                focused.ancestors(tree).find_map(|id| {
                    let key = AccessKitNodeId(tree[id].get().instance_key);
                    self.nodes
                        .get(&key)
                        .filter(|entry| !entry.node.is_hidden())
                        .map(|_| key)
                })
            })
            .or_else(|| self.focused.last_key_value().map(|(_, key)| *key))
            .unwrap_or(root);
        if !full && self.pending.is_empty() && self.last_focus == Some(focus) {
            return None;
        }
        self.last_focus = Some(focus);
        let keys = if full {
            self.nodes.keys().copied().collect()
        } else {
            std::mem::take(&mut self.pending)
        };
        self.pending.clear();
        let mut nodes: Vec<_> = keys
            .into_iter()
            .filter_map(|key| self.nodes.get(&key).map(|entry| (key, entry)))
            .collect();
        nodes.sort_unstable_by(|(_, left), (_, right)| {
            left.order
                .iter()
                .copied()
                .chain(std::iter::once(usize::MAX))
                .cmp(
                    right
                        .order
                        .iter()
                        .copied()
                        .chain(std::iter::once(usize::MAX)),
                )
        });
        Some(TreeUpdate {
            nodes: nodes
                .into_iter()
                .map(|(key, entry)| (key, entry.node.clone()))
                .collect(),
            tree: Some(TreeInfo::new(root)),
            tree_id: TreeId::ROOT,
            focus,
        })
    }
}

#[cfg(test)]
pub(crate) fn build_tree_update(
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    root: ComponentNodeId,
    label: Option<&str>,
    focused: Option<ComponentNodeId>,
) -> Option<TreeUpdate> {
    let mut index = AccessibilityIndex::default();
    index.set_label(label, root);
    index.update(tree, metadatas, root);
    index.tree_update(tree, focused, true)
}

fn build_node(
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    node_id: ComponentNodeId,
    is_root: bool,
    root_label: Option<&str>,
    inherited_tooltip: Option<&str>,
) -> Option<(Node, bool)> {
    let metadata = metadatas.get(&node_id)?;
    let accessibility_node = metadata.accessibility().map(StoredSemantics::snapshot);
    let tooltip_description = accessibility_node.as_ref().and_then(|node| {
        (node.focusable && node.description.is_none())
            .then(|| inherited_tooltip.map(str::to_owned))
            .flatten()
    });
    let mut focused = false;
    if let Some(accessibility_node) = accessibility_node {
        // Build AccessKit Node
        let mut node = Node::new(accessibility_node.role.unwrap_or_else(|| {
            if accessibility_node.heading_level.is_some() {
                accesskit::Role::Heading
            } else {
                accesskit::Role::Unknown
            }
        }));

        // Set label
        if let Some(label) = accessibility_node.label {
            node.set_label(label);
        }

        // Set description
        if let Some(description) = accessibility_node.description.or(tooltip_description) {
            node.set_description(description);
        }

        if let Some(state_description) = accessibility_node.state_description {
            node.set_state_description(state_description);
        }

        if let Some(role_description) = accessibility_node.role_description {
            node.set_role_description(role_description);
        }

        if let Some(tooltip) = accessibility_node.tooltip {
            node.set_tooltip(tooltip);
        }

        if let Some(live) = accessibility_node.live {
            node.set_live(live);
        }

        if let Some(level) = accessibility_node.heading_level {
            node.set_level(level as usize);
        }

        // Set value
        if let Some(value) = accessibility_node.value {
            node.set_value(value);
        }

        // Set numeric value
        if let Some(numeric_value) = accessibility_node.numeric_value {
            node.set_numeric_value(numeric_value);
        }
        if let Some(orientation) = accessibility_node.orientation {
            node.set_orientation(orientation);
        }

        if let Some(min) = accessibility_node.min_numeric_value {
            node.set_min_numeric_value(min);
        }

        if let Some(max) = accessibility_node.max_numeric_value {
            node.set_max_numeric_value(max);
        }

        if let Some(step) = accessibility_node.numeric_value_step {
            node.set_numeric_value_step(step);
        }

        if let Some(jump) = accessibility_node.numeric_value_jump {
            node.set_numeric_value_jump(jump);
        }

        if let Some((value, min, max)) = accessibility_node.scroll_x {
            node.set_scroll_x(value);
            node.set_scroll_x_min(min);
            node.set_scroll_x_max(max);
        }

        if let Some((value, min, max)) = accessibility_node.scroll_y {
            node.set_scroll_y(value);
            node.set_scroll_y_min(min);
            node.set_scroll_y_max(max);
        }

        if let Some((rows, cols, hierarchical)) = accessibility_node.collection_info {
            node.set_row_count(rows);
            node.set_column_count(cols);
            if hierarchical {
                node.set_level(1);
            }
        }

        if let Some((row_index, row_span, col_index, col_span, heading)) =
            accessibility_node.collection_item_info
        {
            node.set_row_index(row_index);
            node.set_row_span(row_span);
            node.set_column_index(col_index);
            node.set_column_span(col_span);
            if heading {
                node.set_level(1);
            }
        }

        if accessibility_node.is_editable_text {
            node.set_live(accesskit::Live::Polite);
        }

        // Set focusable
        if accessibility_node.focusable {
            node.add_action(accesskit::Action::Focus);
        }

        // Set focused (and remember for TreeUpdate)
        if accessibility_node.focused {
            focused = true;
        }

        // Set toggled state
        if let Some(toggled) = accessibility_node.toggled {
            node.set_toggled(toggled);
        }
        if let Some(invalid) = accessibility_node.invalid {
            node.set_invalid(invalid);
        }
        if let Some(selected) = accessibility_node.selected {
            node.set_selected(selected);
        }
        if let Some(expanded) = accessibility_node.expanded {
            node.set_expanded(expanded);
        }
        if let Some(popup) = accessibility_node.has_popup {
            node.set_has_popup(popup);
        }

        // Set disabled
        if accessibility_node.disabled {
            node.set_disabled();
        }

        // Set hidden
        if accessibility_node.hidden {
            node.set_hidden();
        }
        if accessibility_node.modal {
            node.set_modal();
        }

        // Add actions
        for action in accessibility_node.actions {
            node.add_action(action);
        }

        if let Some(bounds) = semantic_bounds(tree, metadatas, node_id) {
            node.set_bounds(bounds);
        }

        Some((node, focused))
    } else if is_root {
        let mut node = Node::new(accesskit::Role::Window);
        if let Some(label) = root_label {
            node.set_label(label.to_string());
        }

        if let Some(bounds) = semantic_bounds(tree, metadatas, node_id) {
            node.set_bounds(bounds);
        }

        Some((node, false))
    } else {
        None
    }
}

fn semantic_bounds(
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    node_id: ComponentNodeId,
) -> Option<Rect> {
    let metadata = metadatas.get(&node_id)?;
    let scale = metadata
        .local_to_window()
        .map_or(1.0, |transform| transform.scale());
    let bounds = match metadata
        .accessibility()
        .and_then(StoredSemantics::extended)
        .and_then(|node| node.bounds_padding)
    {
        Some(padding) => rect_from_geometry_with_padding(
            metadata.abs_position,
            metadata.computed_data,
            padding,
            scale,
        ),
        None => rect_from_geometry(metadata.abs_position, metadata.computed_data, scale),
    }?;
    Some(if metadata.accessibility().is_some() {
        clipped_shape_bounds(bounds, node_id, tree, metadatas)
    } else {
        bounds
    })
}

fn rect_from_geometry(
    abs_position: Option<PxPosition>,
    computed_data: Option<ComputedData>,
    scale: f32,
) -> Option<Rect> {
    let position = abs_position?;
    let size = computed_data?;

    let x0 = position.x as f64;
    let y0 = position.y as f64;
    let x1 = x0 + size.width.0 as f64 * scale as f64;
    let y1 = y0 + size.height.0 as f64 * scale as f64;

    Some(Rect { x0, y0, x1, y1 })
}

fn clipped_shape_bounds(
    mut bounds: Rect,
    node_id: ComponentNodeId,
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
) -> Rect {
    let Some(metadata) = metadatas
        .get(&node_id)
        .filter(|metadata| metadata.has_shape_clipping)
    else {
        return bounds;
    };
    let intersect = |bounds: Rect, clip: Rect| {
        let x0 = bounds.x0.max(clip.x0);
        let y0 = bounds.y0.max(clip.y0);
        Rect {
            x0,
            y0,
            x1: bounds.x1.min(clip.x1).max(x0),
            y1: bounds.y1.min(clip.y1).max(y0),
        }
    };
    if let Some(clip) = metadata.event_clip_bounds() {
        bounds = intersect(
            bounds,
            Rect {
                x0: clip.x as f64,
                y0: clip.y as f64,
                x1: (clip.x + clip.width) as f64,
                y1: (clip.y + clip.height) as f64,
            },
        );
    }
    for ancestor in layer_ancestors(tree, node_id) {
        let Some(metadata) = metadatas.get(&ancestor) else {
            continue;
        };
        let (Some(clip), Some(origin)) = (metadata.clip_region(), metadata.abs_position) else {
            continue;
        };
        let transform = metadata.local_to_window().unwrap_or_else(|| {
            crate::LocalToWindow::new(1.0, origin).expect("unit scale is a valid transform")
        });
        let origin = transform.map_point(clip.position);
        let scale = transform.scale();
        bounds = intersect(
            bounds,
            Rect {
                x0: origin.x as f64,
                y0: origin.y as f64,
                x1: (origin.x + clip.size[0] * scale) as f64,
                y1: (origin.y + clip.size[1] * scale) as f64,
            },
        );
    }
    bounds
}

fn rect_from_geometry_with_padding(
    abs_position: Option<PxPosition>,
    computed_data: Option<ComputedData>,
    padding: crate::accessibility::AccessibilityPadding,
    scale: f32,
) -> Option<Rect> {
    let position = abs_position?;
    let size = computed_data?;

    let x0 = position.x as f64 - padding.left.0 as f64 * scale as f64;
    let y0 = position.y as f64 - padding.top.0 as f64 * scale as f64;
    let x1 = x0
        + size.width.0 as f64 * scale as f64
        + (padding.left + padding.right).0 as f64 * scale as f64;
    let y1 = y0
        + size.height.0 as f64 * scale as f64
        + (padding.top + padding.bottom).0 as f64 * scale as f64;

    Some(Rect { x0, y0, x1, y1 })
}

/// Dispatches an action to a visible component. Focus requests the registered
/// focus target without activating it. Returns whether the action was handled.
pub fn dispatch_action(
    tree: &ComponentNodeTree,
    metadatas: &ComponentNodeMetaDatas,
    focus_owner: &mut FocusOwner,
    action_request: accesskit::ActionRequest,
    timestamp: crate::time::Instant,
) -> bool {
    if action_request.target_tree != TreeId::ROOT {
        return false;
    }

    let accessibility_id = AccessibilityId::from_accesskit_id(action_request.target_node);

    let Some(target) = tree
        .iter()
        .find(|node| !node.is_removed() && node.get().instance_key == accessibility_id.0)
        .and_then(|node| tree.get_node_id(node))
    else {
        return false;
    };
    if blocked_by_modal(tree, focus_owner.modal_root(), target) {
        return false;
    }
    for ancestor in layer_ancestors(tree, target) {
        let metadata = metadatas.get(&ancestor);
        if tree[ancestor].get().role == NodeRole::Layout
            && metadata.is_none_or(|metadata| metadata.abs_position.is_none())
        {
            return false;
        }
        if let Some(semantics) = metadata.and_then(|metadata| metadata.accessibility())
            && (semantics.extended().is_some_and(|node| node.hidden)
                || (ancestor != target && !semantics.descendant_context().0))
        {
            return false;
        }
    }

    if action_request.action == accesskit::Action::Focus {
        let eligible = metadatas.get(&target).is_some_and(|metadata| {
            metadata.abs_position.is_some()
                && metadata
                    .accessibility()
                    .and_then(StoredSemantics::extended)
                    .is_some_and(|node| node.focusable && !node.disabled && !node.hidden)
        });
        let registration = tree[target].get().interaction().focus_registration;
        if eligible && let Some(registration) = registration {
            focus_owner.record_accessibility_focus(timestamp);
            focus_owner.request_focus(registration.id);
            return true;
        }
        return false;
    }

    let _focus_owner_guard = bind_focus_owner(focus_owner);
    if tree[target]
        .get()
        .modifier
        .dispatch_semantics_action_request(&action_request)
    {
        return true;
    }

    if let Some(metadata) = metadatas.get(&target)
        && let Some(handler) = metadata.accessibility_action_handler()
    {
        handler(action_request.action);
        return true;
    }

    false
}

#[cfg(test)]
mod tests {

    use accesskit::{Action, Role};

    use crate::{
        Px,
        accessibility::AccessibilityNode,
        component_tree::{ComponentNode, NodeRole},
    };

    use super::*;

    fn edit_semantics(
        metadatas: &mut ComponentNodeMetaDatas,
        id: ComponentNodeId,
        edit: impl FnOnce(&mut AccessibilityNode),
    ) {
        let metadata = metadatas.get_mut(&id).expect("semantic fixture");
        let mut node = metadata
            .accessibility()
            .expect("semantic fixture")
            .snapshot();
        edit(&mut node);
        metadata.set_accessibility_semantics(Some(node));
    }

    fn append_node(
        tree: &mut ComponentNodeTree,
        metadatas: &mut ComponentNodeMetaDatas,
        parent: Option<ComponentNodeId>,
        accessibility: Option<AccessibilityNode>,
    ) -> ComponentNodeId {
        let id = tree.new_node(ComponentNode::new("test_node", NodeRole::Layout));
        tree[id].get_mut().instance_key = usize::from(id) as u64;
        if let Some(parent) = parent {
            parent.append(id, tree);
        }
        let metadata = metadatas.entry_or_default(id);
        metadata.set_accessibility(accessibility, None);
        metadata.abs_position = Some(PxPosition::new(Px(10), Px(20)));
        metadata.computed_data = Some(ComputedData {
            width: Px(40),
            height: Px(50),
        });
        id
    }

    #[test]
    fn deferred_semantic_publication_coalesces_removed_instances_and_publishes_current_geometry() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let unchanged = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode::new().with_label("Unchanged")),
        );
        let mut child = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(
                AccessibilityNode::new()
                    .with_role(Role::Button)
                    .with_label("Initial")
                    .with_action(Action::Click),
            ),
        );
        let mut index = AccessibilityIndex::default();
        index.update(&tree, &metadatas, root);
        assert!(
            index
                .tree_update(&tree, None, false)
                .expect("test fixture provides tree_update")
                .tree
                .is_some()
        );
        for revision in 1..=128 {
            let previous = child;
            previous.remove_subtree(&mut tree);
            metadatas.remove(&previous);
            child = append_node(
                &mut tree,
                &mut metadatas,
                Some(root),
                Some(
                    AccessibilityNode::new()
                        .with_role(Role::Button)
                        .with_label(format!("Revision {revision}"))
                        .with_action(Action::Click),
                ),
            );
            tree[child].get_mut().instance_key = 1000 + revision;
            metadatas
                .get_mut(&child)
                .expect("test fixture entry exists")
                .abs_position = Some(PxPosition::from_f32_xy(12.5, revision as f32));
            index.invalidate(
                &[root, child].into_iter().collect(),
                &[previous].into_iter().collect(),
            );
            index.invalidate_geometry(&[child].into_iter().collect());
            assert!(index.changed.len() <= 2);
            assert!(index.removed.len() <= 1);
            assert!(index.geometry_changed.len() <= 1);
        }
        index.update(&tree, &metadatas, root);
        let delta = index
            .tree_update(&tree, None, false)
            .expect("test fixture provides tree_update");
        assert_eq!(delta.nodes.len(), 2);
        let current = delta
            .nodes
            .iter()
            .find(|(id, _)| *id == AccessKitNodeId(1128))
            .expect("test fixture provides AccessKitNodeId");
        assert_eq!(current.1.label(), Some("Revision 128"));
        assert_eq!(
            current.1.bounds().expect("test fixture provides bounds").x0,
            12.5
        );
        assert_eq!(
            current.1.bounds().expect("test fixture provides bounds").y0,
            128.0
        );
        assert!(current.1.supports_action(Action::Click));
        assert_eq!(
            node(&delta, root).children(),
            &[accesskit_id(unchanged), AccessKitNodeId(1128)]
        );
        assert!(index.tree_update(&tree, None, false).is_none());
    }

    #[test]
    fn semantic_deltas_preserve_siblings_and_refresh_inherited_tooltips() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let parent = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode {
                tooltip: Some("First hint".into()),
                ..AccessibilityNode::new()
            }),
        );
        let mut wrappers = Vec::new();
        let mut child_parent = parent;
        for _ in 0..12 {
            child_parent = append_node(&mut tree, &mut metadatas, Some(child_parent), None);
            wrappers.push(child_parent);
        }
        let child = append_node(
            &mut tree,
            &mut metadatas,
            Some(child_parent),
            Some(AccessibilityNode {
                label: Some("Control".into()),
                focusable: true,
                ..AccessibilityNode::new()
            }),
        );
        let sibling = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode {
                label: Some("Sibling".into()),
                ..AccessibilityNode::new()
            }),
        );
        let mut index = AccessibilityIndex::default();
        index.update(&tree, &metadatas, root);
        let initial = index
            .tree_update(&tree, Some(child), true)
            .expect("test fixture value is present");
        assert_eq!(
            initial
                .nodes
                .iter()
                .map(|(key, _)| *key)
                .collect::<Vec<_>>(),
            [child, parent, sibling, root].map(|id| AccessKitNodeId(tree[id].get().instance_key))
        );
        let child_key = AccessKitNodeId(tree[child].get().instance_key);
        assert_eq!(
            initial
                .nodes
                .iter()
                .find(|(id, _)| *id == child_key)
                .expect("test fixture entry exists")
                .1
                .description(),
            Some("First hint")
        );
        assert_eq!(index.update(&tree, &metadatas, root), 0);
        assert!(index.tree_update(&tree, Some(child), false).is_none());

        index.invalidate(&wrappers.iter().copied().collect(), &HashSet::default());
        assert_eq!(index.update(&tree, &metadatas, root), wrappers.len());
        assert_eq!(index.ancestor_visits, 0);
        assert!(index.tree_update(&tree, Some(child), false).is_none());

        edit_semantics(&mut metadatas, parent, |node| {
            node.tooltip = Some("Updated hint".into())
        });
        index.invalidate(&[parent].into_iter().collect(), &HashSet::default());
        assert_eq!(index.update(&tree, &metadatas, root), wrappers.len() + 2);
        let delta = index
            .tree_update(&tree, Some(child), false)
            .expect("test fixture value is present");
        assert_eq!(delta.nodes.len(), 2);
        assert_eq!(delta.focus, child_key);
        assert_eq!(
            delta
                .nodes
                .iter()
                .find(|(id, _)| *id == child_key)
                .expect("test fixture entry exists")
                .1
                .description(),
            Some("Updated hint")
        );
        assert!(
            !delta
                .nodes
                .iter()
                .any(|(id, _)| *id == AccessKitNodeId(tree[sibling].get().instance_key))
        );

        metadatas
            .get_mut(&parent)
            .expect("test fixture entry exists")
            .set_accessibility_semantics(None);
        index.invalidate(&[parent].into_iter().collect(), &HashSet::default());
        index.update(&tree, &metadatas, root);
        let delta = index
            .tree_update(&tree, Some(child), false)
            .expect("test fixture value is present");
        assert_eq!(delta.focus, child_key);
        assert_eq!(delta.nodes.len(), 2);
        assert_eq!(node(&delta, child).description(), None);
        assert_eq!(
            node(&delta, root).children(),
            &[child_key, accesskit_id(sibling)]
        );
        assert!(!index.nodes.contains_key(&accesskit_id(parent)));

        metadatas
            .get_mut(&child)
            .expect("test fixture entry exists")
            .abs_position = Some(PxPosition::from_f32_xy(10.25, -20.75));
        index.invalidate(
            &wrappers.iter().copied().chain([child]).collect(),
            &HashSet::default(),
        );
        index.update(&tree, &metadatas, root);
        assert!(index.ancestor_visits > 0);
        let delta = index
            .tree_update(&tree, Some(child), false)
            .expect("test fixture value is present");
        assert_eq!(delta.nodes.len(), 1);
        assert_eq!(delta.nodes[0].0, child_key);
        assert_eq!(
            node(&delta, child).bounds(),
            Some(Rect {
                x0: 10.25,
                y0: -20.75,
                x1: 50.25,
                y1: 29.25,
            })
        );
        assert_eq!(delta.focus, child_key);
        assert!(index.tree_update(&tree, Some(child), false).is_none());

        let wrapper = wrappers[0];
        metadatas
            .get_mut(&wrapper)
            .expect("test fixture entry exists")
            .set_accessibility(
                Some(AccessibilityNode {
                    tooltip: Some("New group hint".into()),
                    ..AccessibilityNode::new()
                }),
                None,
            );
        index.invalidate(&[wrapper].into_iter().collect(), &HashSet::default());
        index.update(&tree, &metadatas, root);
        let delta = index
            .tree_update(&tree, Some(child), false)
            .expect("test fixture value is present");
        assert_eq!(delta.focus, child_key);
        assert_eq!(delta.nodes.len(), 3);
        assert_eq!(node(&delta, child).description(), Some("New group hint"));
        assert_eq!(node(&delta, wrapper).children(), &[child_key]);
        assert_eq!(
            node(&delta, root).children(),
            &[accesskit_id(wrapper), accesskit_id(sibling)]
        );
    }

    #[test]
    fn semantic_value_replacement_keeps_parent_children_and_stable_identity() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let old = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode {
                label: Some("Before".into()),
                ..AccessibilityNode::new()
            }),
        );
        let key = tree[old].get().instance_key;
        let mut index = AccessibilityIndex::default();
        index.update(&tree, &metadatas, root);
        let initial = index
            .tree_update(&tree, None, true)
            .expect("test fixture provides tree_update");
        let children = initial
            .nodes
            .iter()
            .find(|(id, _)| *id == AccessKitNodeId(tree[root].get().instance_key))
            .expect("test fixture entry exists")
            .1
            .children()
            .to_vec();
        old.remove_subtree(&mut tree);
        metadatas.remove(&old);
        let new = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode {
                label: Some("After".into()),
                ..AccessibilityNode::new()
            }),
        );
        tree[new].get_mut().instance_key = key;
        index.invalidate(&[new].into_iter().collect(), &[old].into_iter().collect());
        index.update(&tree, &metadatas, root);
        let delta = index
            .tree_update(&tree, None, false)
            .expect("test fixture provides tree_update");
        assert_eq!(delta.nodes.len(), 1);
        assert_eq!(delta.nodes[0].0, AccessKitNodeId(key));
        assert_eq!(delta.nodes[0].1.label(), Some("After"));
        assert_eq!(
            index
                .tree_update(&tree, None, true)
                .expect("test fixture provides tree_update")
                .nodes
                .iter()
                .find(|(id, _)| *id == AccessKitNodeId(tree[root].get().instance_key))
                .expect("test fixture entry exists")
                .1
                .children(),
            children
        );
    }

    #[test]
    fn fractional_shape_masks_clip_semantic_bounds_without_removing_controls() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let wrapper = append_node(&mut tree, &mut metadatas, Some(root), None);
        let child = append_node(
            &mut tree,
            &mut metadatas,
            Some(wrapper),
            Some(
                AccessibilityNode::new()
                    .with_role(Role::Button)
                    .with_label("Masked action")
                    .with_action(Action::Click)
                    .focusable()
                    .focused(),
            ),
        );
        let metadata = metadatas.get_mut(&wrapper).expect("wrapper metadata");
        metadata.set_clip_region(Some(crate::render::ClipRegion {
            position: PxPosition::from_f32_xy(5.0, 3.0),
            size: [10.25, 12.5],
            shape: crate::render::ClipShape::Ellipse,
        }));
        metadata.has_shape_clipping = true;
        metadatas
            .get_mut(&child)
            .expect("child metadata")
            .has_shape_clipping = true;
        let mut index = AccessibilityIndex::default();
        index.set_label(Some("Fixture"), root);
        index.update(&tree, &metadatas, root);
        let update = index.tree_update(&tree, None, true).expect("tree update");
        assert_eq!(update.nodes.len(), 2);
        assert_eq!(
            node(&update, child).bounds(),
            Some(Rect {
                x0: 15.0,
                y0: 23.0,
                x1: 25.25,
                y1: 35.5
            })
        );
        assert!(node(&update, child).supports_action(Action::Click));
        assert!(node(&update, child).supports_action(Action::Focus));
        assert_eq!(update.focus, accesskit_id(child));

        metadatas
            .get_mut(&child)
            .expect("test fixture entry exists")
            .abs_position = Some(PxPosition::from_f32_xy(20.5, 25.25));
        index.invalidate_geometry(&[child].into_iter().collect());
        index.update(&tree, &metadatas, root);
        assert_eq!(index.ancestor_visits, 0);
        let delta = index
            .tree_update(&tree, None, false)
            .expect("test fixture provides tree_update");
        assert_eq!(delta.nodes.len(), 1);
        assert_eq!(node(&delta, child).label(), Some("Masked action"));
        assert!(node(&delta, child).supports_action(Action::Click));
        assert_eq!(delta.focus, accesskit_id(child));
        assert_eq!(
            node(&delta, child).bounds(),
            Some(Rect {
                x0: 20.5,
                y0: 25.25,
                x1: 25.25,
                y1: 35.5,
            })
        );

        metadatas
            .get_mut(&child)
            .expect("test fixture entry exists")
            .abs_position = None;
        index.invalidate_geometry(&[child].into_iter().collect());
        index.update(&tree, &metadatas, root);
        let hidden = index
            .tree_update(&tree, None, true)
            .expect("test fixture provides tree_update");
        assert!(
            !hidden
                .nodes
                .iter()
                .any(|(id, _)| *id == accesskit_id(child))
        );
        metadatas
            .get_mut(&child)
            .expect("test fixture entry exists")
            .abs_position = Some(PxPosition::from_f32_xy(20.5, 25.25));
        index.invalidate_geometry(&[child].into_iter().collect());
        index.update(&tree, &metadatas, root);
        let restored = index
            .tree_update(&tree, None, true)
            .expect("test fixture provides tree_update");
        assert!(node(&restored, child).supports_action(Action::Focus));
        assert_eq!(restored.focus, accesskit_id(child));
    }

    fn accesskit_id(id: ComponentNodeId) -> AccessKitNodeId {
        AccessibilityId::from_component_node_id(id).to_accesskit_id()
    }

    fn node(update: &TreeUpdate, id: ComponentNodeId) -> &Node {
        &update
            .nodes
            .iter()
            .find(|(node_id, _)| *node_id == accesskit_id(id))
            .expect("semantic node must be present")
            .1
    }

    #[test]
    fn placement_order_relinks_semantic_children_across_composition_wrappers() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let content_wrapper = append_node(&mut tree, &mut metadatas, Some(root), None);
        let navigation_wrapper = append_node(&mut tree, &mut metadatas, Some(root), None);
        tree[content_wrapper].get_mut().role = NodeRole::Group;
        tree[navigation_wrapper].get_mut().role = NodeRole::Group;
        metadatas.remove(&content_wrapper);
        metadatas.remove(&navigation_wrapper);
        let content = append_node(
            &mut tree,
            &mut metadatas,
            Some(content_wrapper),
            Some(
                AccessibilityNode::new()
                    .with_role(Role::Link)
                    .with_label("Content"),
            ),
        );
        let navigation = append_node(
            &mut tree,
            &mut metadatas,
            Some(navigation_wrapper),
            Some(
                AccessibilityNode::new()
                    .with_role(Role::Tab)
                    .with_label("Navigation"),
            ),
        );
        metadatas
            .get_mut(&content)
            .expect("test fixture entry exists")
            .placement_order = Some(1);
        metadatas
            .get_mut(&navigation)
            .expect("test fixture entry exists")
            .placement_order = Some(0);
        let mut index = AccessibilityIndex::default();
        index.update(&tree, &metadatas, root);
        let initial = index
            .tree_update(&tree, Some(navigation), true)
            .expect("test fixture value is present");
        assert_eq!(
            node(&initial, root).children(),
            &[accesskit_id(navigation), accesskit_id(content)]
        );
        metadatas
            .get_mut(&content)
            .expect("test fixture entry exists")
            .placement_order = Some(0);
        metadatas
            .get_mut(&navigation)
            .expect("test fixture entry exists")
            .placement_order = Some(1);
        let changed = [content, navigation].into_iter().collect();
        metadatas.placement_order_changed = changed;
        index.invalidate_geometry(&metadatas.placement_order_changed);
        index.invalidate_placement_order(&metadatas.placement_order_changed);
        metadatas.placement_order_changed.clear();
        index.update(&tree, &metadatas, root);
        let delta = index
            .tree_update(&tree, Some(navigation), false)
            .expect("test fixture value is present");
        assert_eq!(
            node(&delta, root).children(),
            &[accesskit_id(content), accesskit_id(navigation)]
        );
        assert_eq!(delta.focus, accesskit_id(navigation));
    }

    #[test]
    fn wrappers_preserve_semantic_groups_order_bounds_and_focus() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let wrapper = append_node(&mut tree, &mut metadatas, Some(root), None);
        let group = append_node(
            &mut tree,
            &mut metadatas,
            Some(wrapper),
            Some(AccessibilityNode::new().with_role(Role::Group)),
        );
        let mut parent = group;
        for _ in 0..12 {
            parent = append_node(&mut tree, &mut metadatas, Some(parent), None);
        }
        let day = append_node(
            &mut tree,
            &mut metadatas,
            Some(parent),
            Some(
                AccessibilityNode::new()
                    .with_role(Role::Button)
                    .with_label("12")
                    .with_action(Action::Click)
                    .focusable()
                    .focused(),
            ),
        );
        let label = append_node(
            &mut tree,
            &mut metadatas,
            Some(parent),
            Some(AccessibilityNode::new().with_role(Role::Label)),
        );
        let next = append_node(
            &mut tree,
            &mut metadatas,
            Some(wrapper),
            Some(AccessibilityNode::new().with_role(Role::Button)),
        );

        let update = build_tree_update(&tree, &metadatas, root, Some("Calendar"), None)
            .expect("valid tree must produce an accessibility update");
        assert_eq!(update.nodes.len(), 5);
        assert_eq!(node(&update, root).role(), Role::Window);
        assert_eq!(node(&update, root).label(), Some("Calendar"));
        assert_eq!(
            node(&update, root).children(),
            &[accesskit_id(group), accesskit_id(next)]
        );
        assert_eq!(node(&update, group).role(), Role::Group);
        assert_eq!(
            node(&update, group).children(),
            &[accesskit_id(day), accesskit_id(label)]
        );
        assert_eq!(node(&update, day).label(), Some("12"));
        assert_eq!(
            node(&update, day).bounds(),
            Some(Rect {
                x0: 10.0,
                y0: 20.0,
                x1: 50.0,
                y1: 70.0
            })
        );
        assert!(node(&update, day).supports_action(Action::Click));
        assert!(node(&update, day).supports_action(Action::Focus));
        assert_eq!(update.focus, accesskit_id(day));
    }

    #[test]
    fn cleared_semantics_still_suppress_descendants_and_their_focus() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let mut semantics = AccessibilityNode::new().with_role(Role::Button);
        semantics.hide_descendants = true;
        let button = append_node(&mut tree, &mut metadatas, Some(root), Some(semantics));
        let wrapper = append_node(&mut tree, &mut metadatas, Some(button), None);
        append_node(
            &mut tree,
            &mut metadatas,
            Some(wrapper),
            Some(AccessibilityNode::new().with_role(Role::Label).focused()),
        );

        let update = build_tree_update(&tree, &metadatas, root, None, None)
            .expect("valid tree must produce an accessibility update");
        assert_eq!(update.nodes.len(), 2);
        assert_eq!(node(&update, root).children(), &[accesskit_id(button)]);
        assert!(node(&update, button).children().is_empty());
        assert_eq!(update.focus, accesskit_id(root));
    }

    #[test]
    fn rebuilt_controls_keep_identity_and_receive_actions_at_their_new_arena_index() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let slider = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode::new().with_role(Role::Slider).focused()),
        );
        tree[slider].get_mut().instance_key = 700;
        let before = build_tree_update(&tree, &metadatas, root, None, None)
            .expect("test fixture provides build_tree_update");
        let target = before.focus;
        assert_eq!(target, AccessKitNodeId(700));

        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let decoration = append_node(&mut tree, &mut metadatas, Some(root), None);
        let wrapper = append_node(&mut tree, &mut metadatas, Some(root), None);
        tree[wrapper].get_mut().role = NodeRole::Group;
        metadatas.remove(&wrapper);
        let slider = append_node(
            &mut tree,
            &mut metadatas,
            Some(wrapper),
            Some(AccessibilityNode::new().with_role(Role::Slider).focused()),
        );
        tree[slider].get_mut().instance_key = 700;
        let after = build_tree_update(&tree, &metadatas, root, None, None)
            .expect("test fixture provides build_tree_update");
        assert_eq!(after.focus, target);
        assert_eq!(
            after
                .nodes
                .iter()
                .find(|(id, _)| *id == target)
                .expect("test fixture entry exists")
                .1
                .role(),
            Role::Slider
        );

        let calls = crate::testing::TestProbe::new(0usize);
        let observed = calls.clone();
        metadatas
            .get_mut(&slider)
            .expect("test fixture entry exists")
            .set_accessibility_action_handler(Some(Box::new(move |action| {
                assert_eq!(action, Action::Increment);
                observed.with_mut(|calls| *calls += 1);
            })));
        metadatas
            .get_mut(&decoration)
            .expect("test fixture entry exists")
            .set_accessibility_action_handler(Some(Box::new(|_| {
                panic!("an arena index must not receive another control's action")
            })));
        let mut focus_owner = FocusOwner::new();
        let request = || accesskit::ActionRequest {
            action: Action::Increment,
            target_tree: TreeId::ROOT,
            target_node: target,
            data: None,
        };
        assert!(dispatch_action(
            &tree,
            &metadatas,
            &mut focus_owner,
            request(),
            crate::time::Instant::now(),
        ));
        assert_eq!(calls.get(), 1);
        tree[slider].get_mut().instance_key = 701;
        assert!(!dispatch_action(
            &tree,
            &metadatas,
            &mut focus_owner,
            request(),
            crate::time::Instant::now(),
        ));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn contextual_help_describes_focusable_descendants_without_overriding_explicit_descriptions() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let mut help = AccessibilityNode::new().with_role(Role::Group);
        help.tooltip = Some("Contextual help".to_string());
        let anchor = append_node(&mut tree, &mut metadatas, Some(root), Some(help));
        let wrapper = append_node(&mut tree, &mut metadatas, Some(anchor), None);
        let button = append_node(
            &mut tree,
            &mut metadatas,
            Some(wrapper),
            Some(
                AccessibilityNode::new()
                    .with_role(Role::Button)
                    .with_label("Action")
                    .focusable(),
            ),
        );
        let mut custom = AccessibilityNode::new().with_role(Role::Button).focusable();
        custom.description = Some("Explicit description".to_string());
        let explicit = append_node(&mut tree, &mut metadatas, Some(anchor), Some(custom));
        let update = build_tree_update(&tree, &metadatas, root, None, None).expect("tree");
        assert_eq!(node(&update, button).label(), Some("Action"));
        assert_eq!(node(&update, button).description(), Some("Contextual help"));
        assert_eq!(
            node(&update, explicit).description(),
            Some("Explicit description")
        );
    }

    #[test]
    fn runtime_focus_overrides_stale_semantic_focus_and_survives_layout_wrappers() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let stale = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode::new().with_role(Role::Button).focused()),
        );
        let current = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(
                AccessibilityNode::new()
                    .with_role(Role::Button)
                    .with_label("Current")
                    .focusable(),
            ),
        );
        let wrapper = append_node(&mut tree, &mut metadatas, Some(current), None);
        let update = build_tree_update(&tree, &metadatas, root, None, Some(wrapper)).expect("tree");
        assert_eq!(update.focus, accesskit_id(current));
        assert_ne!(update.focus, accesskit_id(stale));
    }

    #[test]
    fn numeric_controls_publish_current_value_bounds_and_steps() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let mut semantics = AccessibilityNode::new().with_role(Role::Slider);
        semantics.numeric_value = Some(0.4);
        semantics.min_numeric_value = Some(0.2);
        semantics.max_numeric_value = Some(0.8);
        semantics.numeric_value_step = Some(0.01);
        semantics.numeric_value_jump = Some(0.1);
        semantics.orientation = Some(accesskit::Orientation::Vertical);
        let slider = append_node(&mut tree, &mut metadatas, Some(root), Some(semantics));

        let update = build_tree_update(&tree, &metadatas, root, None, None)
            .expect("test fixture provides build_tree_update");
        let slider = node(&update, slider);
        assert_eq!(slider.numeric_value(), Some(0.4));
        assert_eq!(slider.min_numeric_value(), Some(0.2));
        assert_eq!(slider.max_numeric_value(), Some(0.8));
        assert_eq!(slider.numeric_value_step(), Some(0.01));
        assert_eq!(slider.numeric_value_jump(), Some(0.1));
        assert_eq!(slider.orientation(), Some(accesskit::Orientation::Vertical));
    }

    #[test]
    fn menu_trigger_publishes_expanded_and_popup_type() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let mut semantics = AccessibilityNode::new()
            .with_role(Role::Button)
            .with_label("Create");
        semantics.expanded = Some(true);
        semantics.has_popup = Some(accesskit::HasPopup::Menu);
        let trigger = append_node(&mut tree, &mut metadatas, Some(root), Some(semantics));
        let update = build_tree_update(&tree, &metadatas, root, None, None)
            .expect("test fixture provides build_tree_update");
        assert_eq!(node(&update, trigger).is_expanded(), Some(true));
        assert_eq!(
            node(&update, trigger).has_popup(),
            Some(accesskit::HasPopup::Menu)
        );
    }

    #[test]
    fn button_selection_distinguishes_selected_unselected_and_not_applicable() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let button = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode::new().with_role(Role::Button)),
        );
        for selected in [Some(true), Some(false), None] {
            edit_semantics(&mut metadatas, button, |node| node.selected = selected);
            let update =
                build_tree_update(&tree, &metadatas, root, None, None).expect("semantic fixture");
            assert_eq!(node(&update, button).is_selected(), selected);
            assert_eq!(node(&update, button).toggled(), None);
        }
    }

    #[test]
    fn actions_reject_inaccessible_ancestors_and_resume_after_reveal() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let parent = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode::new().with_role(Role::Group)),
        );
        let target = append_node(
            &mut tree,
            &mut metadatas,
            Some(parent),
            Some(
                AccessibilityNode::new()
                    .with_role(Role::Button)
                    .with_action(Action::Click),
            ),
        );
        let calls = crate::testing::TestProbe::new(0usize);
        let observed = calls.clone();
        metadatas
            .get_mut(&target)
            .expect("test fixture entry exists")
            .set_accessibility_action_handler(Some(Box::new(move |action| {
                assert_eq!(action, Action::Click);
                observed.with_mut(|calls| *calls += 1);
            })));
        let mut owner = FocusOwner::new();
        let request = || accesskit::ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: accesskit_id(target),
            data: None,
        };
        assert!(dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            request(),
            crate::time::Instant::now()
        ));
        assert_eq!(calls.get(), 1);
        edit_semantics(&mut metadatas, parent, |node| node.hidden = true);
        assert!(!dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            request(),
            crate::time::Instant::now()
        ));
        assert_eq!(calls.get(), 1);
        edit_semantics(&mut metadatas, parent, |node| {
            node.hidden = false;
            node.hide_descendants = true;
        });
        assert!(!dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            request(),
            crate::time::Instant::now()
        ));
        assert_eq!(calls.get(), 1);
        edit_semantics(&mut metadatas, parent, |node| node.hide_descendants = false);
        let metadata = metadatas
            .get_mut(&parent)
            .expect("test fixture entry exists");
        let position = metadata.abs_position.take();
        assert!(!dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            request(),
            crate::time::Instant::now()
        ));
        assert_eq!(calls.get(), 1);
        metadatas
            .get_mut(&parent)
            .expect("test fixture entry exists")
            .abs_position = position;
        assert!(dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            request(),
            crate::time::Instant::now()
        ));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn focus_actions_reach_registered_targets_without_activating_their_handlers() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::focus::{FocusNode, FocusRegistration, FocusRequester};

        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let target = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode::new().with_role(Role::Button).focusable()),
        );
        let requester = FocusRequester::new();
        tree[target]
            .get_mut()
            .interaction_mut()
            .focus_requester_bindings
            .push(requester);
        tree[target].get_mut().interaction_mut().focus_registration =
            Some(FocusRegistration::target(FocusNode::new()));
        metadatas
            .get_mut(&target)
            .expect("semantic fixture")
            .set_accessibility_action_handler(Some(Box::new(|_| {
                panic!("a focus action must not activate a control");
            })));
        let mut owner = FocusOwner::new();
        owner.sync_from_component_tree(root, &tree);
        owner.sync_layout_from_component_tree(&tree, &metadatas);
        let request = || accesskit::ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: accesskit_id(target),
            data: None,
        };
        assert!(dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            request(),
            crate::time::Instant::now()
        ));
        assert_eq!(owner.active_component_node_id(), Some(target));
        assert!(owner.is_requester_focus_visible(requester.requester_id()));
        owner.record_pointer_press(crate::time::Instant::now());
        assert!(!owner.is_requester_focus_visible(requester.requester_id()));
        assert!(dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            request(),
            crate::time::Instant::now()
        ));
        assert_eq!(owner.active_component_node_id(), Some(target));
        assert!(owner.is_requester_focus_visible(requester.requester_id()));
        owner.clear_focus_global(true);
        edit_semantics(&mut metadatas, target, |node| node.disabled = true);
        assert!(!dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            request(),
            crate::time::Instant::now()
        ));
        assert_eq!(owner.active_component_node_id(), None);
        edit_semantics(&mut metadatas, target, |node| node.disabled = false);
        metadatas
            .get_mut(&target)
            .expect("semantic fixture")
            .abs_position = None;
        assert!(!dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            request(),
            crate::time::Instant::now()
        ));
        assert_eq!(owner.active_component_node_id(), None);
    }

    #[test]
    fn tree_without_semantics_keeps_only_the_window_root() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let wrapper = append_node(&mut tree, &mut metadatas, Some(root), None);
        append_node(&mut tree, &mut metadatas, Some(wrapper), None);

        let update = build_tree_update(&tree, &metadatas, root, Some("Empty"), None)
            .expect("valid tree must produce an accessibility update");
        assert_eq!(update.nodes.len(), 1);
        assert_eq!(node(&update, root).role(), Role::Window);
        assert!(node(&update, root).children().is_empty());
        assert_eq!(update.focus, accesskit_id(root));
    }

    #[test]
    fn action_request_reaches_semantics_modifier_node_and_respects_guards() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use crate::{
            Modifier, SemanticsModifierNode,
            focus::{FocusNode, FocusRegistration},
        };

        struct ValueSemantics(crate::testing::TestProbe<Vec<String>>);

        impl SemanticsModifierNode for ValueSemantics {
            fn apply(
                &self,
                accessibility: &mut AccessibilityNode,
                _action_handler: &mut Option<crate::AccessibilityActionHandler>,
            ) {
                accessibility.role = Some(Role::TextInput);
                accessibility.focusable = true;
                accessibility.actions.push(Action::SetValue);
            }

            fn on_action_request(&self, request: &accesskit::ActionRequest) -> bool {
                assert_ne!(
                    request.action,
                    Action::Focus,
                    "focus actions must not invoke on_action_request"
                );
                if request.action == Action::SetValue
                    && let Some(accesskit::ActionData::Value(value)) = request.data.as_ref()
                {
                    self.0.with_mut(|values| values.push(value.to_string()));
                    return true;
                }
                false
            }
        }

        let received = crate::testing::TestProbe::new(Vec::new());
        let mut tree = ComponentNodeTree::new();
        let mut metadatas = ComponentNodeMetaDatas::new();
        let root = append_node(&mut tree, &mut metadatas, None, None);
        let parent = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode::new().with_role(Role::GenericContainer)),
        );
        let modal = append_node(
            &mut tree,
            &mut metadatas,
            Some(root),
            Some(AccessibilityNode::new().with_role(Role::Dialog)),
        );
        let target = append_node(
            &mut tree,
            &mut metadatas,
            Some(parent),
            Some(
                AccessibilityNode::new()
                    .with_role(Role::TextInput)
                    .focusable()
                    .with_action(Action::SetValue),
            ),
        );
        tree[target].get_mut().modifier =
            Modifier::new().push_semantics(ValueSemantics(received.clone()));
        tree[target].get_mut().interaction_mut().focus_registration =
            Some(FocusRegistration::target(FocusNode::new()));
        metadatas
            .get_mut(&target)
            .expect("semantic fixture")
            .set_accessibility_action_handler(Some(Box::new(|_| {
                panic!("consumed on_action_request must not fall through to legacy handler");
            })));

        let mut owner = FocusOwner::new();
        owner.sync_from_component_tree(root, &tree);
        owner.sync_layout_from_component_tree(&tree, &metadatas);
        let set_value_request = |value: &str| accesskit::ActionRequest {
            action: Action::SetValue,
            target_tree: TreeId::ROOT,
            target_node: accesskit_id(target),
            data: Some(accesskit::ActionData::Value(value.into())),
        };
        assert!(dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            set_value_request("remote"),
            crate::time::Instant::now(),
        ));
        assert_eq!(received.get(), vec!["remote".to_string()]);

        assert!(dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            accesskit::ActionRequest {
                action: Action::Focus,
                target_tree: TreeId::ROOT,
                target_node: accesskit_id(target),
                data: None,
            },
            crate::time::Instant::now(),
        ));
        assert_eq!(received.get(), vec!["remote".to_string()]);

        edit_semantics(&mut metadatas, parent, |node| node.hidden = true);
        assert!(!dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            set_value_request("hidden"),
            crate::time::Instant::now(),
        ));
        edit_semantics(&mut metadatas, parent, |node| node.hidden = false);

        let position = metadatas
            .get_mut(&parent)
            .expect("semantic fixture")
            .abs_position
            .take();
        assert!(!dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            set_value_request("unplaced"),
            crate::time::Instant::now(),
        ));
        metadatas
            .get_mut(&parent)
            .expect("semantic fixture")
            .abs_position = position;

        owner.set_modal_root(&tree, Some(modal));
        assert!(!dispatch_action(
            &tree,
            &metadatas,
            &mut owner,
            set_value_request("blocked"),
            crate::time::Instant::now(),
        ));
        assert_eq!(received.get(), vec!["remote".to_string()]);
    }
}
