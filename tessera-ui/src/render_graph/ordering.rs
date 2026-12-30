use std::{
    any::TypeId,
    cell::RefCell,
    cmp::Reverse,
    collections::BinaryHeap,
    ops::{ControlFlow, Range},
};

use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::{px::PxRect, render::Command};

use super::{OpCategory, OpInfo, RenderGraphOp, is_state_change};

#[derive(Default)]
struct OrderScratch {
    ready: ReadyQueue,
    span: SpanScratch,
}

thread_local! {
    static ORDER_SCRATCH: RefCell<OrderScratch> = RefCell::new(OrderScratch::default());
}

pub(super) fn order_indices(ops: &[RenderGraphOp], infos: &[OpInfo]) -> Vec<usize> {
    let mut sequence: Vec<_> = (0..ops.len()).collect();
    if !infos
        .windows(2)
        .all(|pair| pair[0].sequence_index <= pair[1].sequence_index)
    {
        sequence.sort_by_key(|&index| infos[index].sequence_index);
    }

    let mut depth = 0;
    for &index in &sequence {
        match ops[index].command {
            Command::ClipPush(_) | Command::ShapeClipPush(_) => depth += 1,
            Command::ClipPop if depth == 0 => return sequence,
            Command::ClipPop => depth -= 1,
            _ => {}
        }
    }
    if depth != 0 {
        return sequence;
    }

    let run = |order: &mut OrderScratch| {
        order.ready.reset(infos);
        if order.ready.active_batches <= 1 {
            return sequence;
        }

        let mut ordered = Vec::with_capacity(sequence.len());
        let mut start = 0;
        // Clip changes order everything before and after them. Splitting at the boundary
        // enforces that ordering without storing an edge from every draw to every clip.
        for (position, &index) in sequence.iter().enumerate() {
            if is_state_change(&ops[index]) {
                order_span(
                    &sequence[start..position],
                    infos,
                    &mut order.ready,
                    &mut order.span,
                    &mut ordered,
                );
                ordered.push(index);
                start = position + 1;
            }
        }
        order_span(
            &sequence[start..],
            infos,
            &mut order.ready,
            &mut order.span,
            &mut ordered,
        );
        ordered
    };

    ORDER_SCRATCH.with(|cell| match cell.try_borrow_mut() {
        Ok(mut order) => run(&mut order),
        Err(_) => {
            let mut order = OrderScratch::default();
            run(&mut order)
        }
    })
}

fn order_span(
    members: &[usize],
    infos: &[OpInfo],
    ready: &mut ReadyQueue,
    scratch: &mut SpanScratch,
    ordered: &mut Vec<usize>,
) {
    if members.len() < 2 {
        ordered.extend_from_slice(members);
        return;
    }

    // A single-batch span is already optimally batched in painter order.
    let first_batch = ready.for_operation[members[0]];
    if members[1..]
        .iter()
        .all(|&member| ready.for_operation[member] == first_batch)
    {
        ordered.extend_from_slice(members);
        return;
    }

    if !scratch.build_dependencies(members, infos) {
        ordered.extend_from_slice(members);
        return;
    }

    for (position, &degree) in scratch.in_degree.iter().enumerate() {
        if degree == 0 {
            ready.push(members[position], position);
        }
    }

    let mut previous = None;
    while let Some((position, batch_id)) = ready.pop(previous) {
        previous = Some(batch_id);
        ordered.push(members[position]);
        for &next in &scratch.outgoing[position] {
            scratch.in_degree[next] -= 1;
            if scratch.in_degree[next] == 0 {
                ready.push(members[next], next);
            }
        }
    }
}

#[derive(Default)]
struct SpanScratch {
    op_bounds: Vec<OpBounds>,
    entries: Vec<Entry>,
    nodes: Vec<Node>,
    outgoing: Vec<SmallVec<[usize; 4]>>,
    in_degree: Vec<usize>,
}

impl SpanScratch {
    fn build_dependencies(&mut self, members: &[usize], infos: &[OpInfo]) -> bool {
        self.op_bounds.clear();
        self.entries.clear();
        self.nodes.clear();
        self.in_degree.clear();
        self.in_degree.resize(members.len(), 0);
        for edges in &mut self.outgoing {
            edges.clear();
        }
        if self.outgoing.len() < members.len() {
            self.outgoing.resize_with(members.len(), SmallVec::new);
        }

        for (position, &operation) in members.iter().enumerate() {
            let bounds = OpBounds::new(&infos[operation]);
            self.op_bounds.push(bounds);
            if let Some(envelope) = bounds.envelope() {
                self.entries.push(Entry {
                    position,
                    bounds: envelope,
                });
            }
        }
        if !self.entries.is_empty() {
            BoundsIndex::build(&mut self.entries, 0, &mut self.nodes);
        }
        let Some(root) = self.nodes.len().checked_sub(1) else {
            return true;
        };

        // Dense overlap can defeat spatial pruning. Painter order is already correct,
        // so bound the work and edges spent looking for opportunities to batch.
        let depth = members.len().ilog2() as usize + 1;
        let mut checks = members.len().saturating_mul(depth * BoundsIndex::LEAF_SIZE);
        for left in 0..members.len() {
            let bounds = self.op_bounds[left];
            if let Some(envelope) = bounds.envelope()
                && BoundsIndex::visit(
                    &self.entries,
                    &self.nodes,
                    root,
                    envelope,
                    left,
                    &mut checks,
                    &mut |right| {
                        if bounds.conflicts(self.op_bounds[right]) {
                            self.outgoing[left].push(right);
                            self.in_degree[right] += 1;
                        }
                    },
                )
                .is_break()
            {
                return false;
            }
        }
        true
    }
}

type BatchKey = (OpCategory, TypeId);

struct Batch {
    key: BatchKey,
    total: usize,
    positions: BinaryHeap<Reverse<usize>>,
}

#[derive(Default)]
struct ReadyQueue {
    by_key: FxHashMap<BatchKey, usize>,
    for_operation: Vec<usize>,
    batches: Vec<Batch>,
    active_batches: usize,
    ready_by_category: [usize; 4],
}

impl ReadyQueue {
    fn reset(&mut self, infos: &[OpInfo]) {
        self.by_key.clear();
        self.for_operation.clear();
        self.ready_by_category = [0; 4];
        self.active_batches = 0;
        self.for_operation.reserve(infos.len());
        for info in infos {
            let key = (info.category, info.type_id);
            let id = if let Some(&id) = self.by_key.get(&key) {
                id
            } else {
                let id = self.active_batches;
                self.active_batches += 1;
                if let Some(batch) = self.batches.get_mut(id) {
                    batch.key = key;
                    batch.total = 0;
                    batch.positions.clear();
                } else {
                    self.batches.push(Batch {
                        key,
                        total: 0,
                        positions: BinaryHeap::new(),
                    });
                }
                self.by_key.insert(key, id);
                id
            };
            self.batches[id].total += 1;
            self.for_operation.push(id);
        }
        for batch in &mut self.batches[self.active_batches..] {
            batch.total = 0;
            batch.positions.clear();
        }
    }

    fn highest_ready_category(&self) -> Option<OpCategory> {
        if self.ready_by_category[OpCategory::StateChange as usize] > 0 {
            Some(OpCategory::StateChange)
        } else if self.ready_by_category[OpCategory::Compute as usize] > 0 {
            Some(OpCategory::Compute)
        } else if self.ready_by_category[OpCategory::BarrierDraw as usize] > 0 {
            Some(OpCategory::BarrierDraw)
        } else if self.ready_by_category[OpCategory::ContinuationDraw as usize] > 0 {
            Some(OpCategory::ContinuationDraw)
        } else {
            None
        }
    }

    fn push(&mut self, operation: usize, position: usize) {
        let id = self.for_operation[operation];
        let batch = &mut self.batches[id];
        batch.positions.push(Reverse(position));
        self.ready_by_category[batch.key.0 as usize] += 1;
    }

    fn pop(&mut self, previous: Option<usize>) -> Option<(usize, usize)> {
        let category = previous
            .map(|id| self.batches[id].key.0)
            .filter(|&cat| self.ready_by_category[cat as usize] > 0)
            .or_else(|| self.highest_ready_category())?;
        let id = previous
            .and_then(|previous_id| {
                let previous_batch = &self.batches[previous_id];
                if previous_batch.key.0 == category {
                    (!previous_batch.positions.is_empty()).then_some(previous_id)
                } else {
                    self.by_key
                        .get(&(category, previous_batch.key.1))
                        .copied()
                        .filter(|&id| !self.batches[id].positions.is_empty())
                }
            })
            .unwrap_or_else(|| {
                let mut best: Option<(Reverse<usize>, Reverse<usize>, usize)> = None;
                for (id, batch) in self.batches[..self.active_batches].iter().enumerate() {
                    if batch.key.0 == category
                        && let Some(&position) = batch.positions.peek()
                    {
                        let key = (Reverse(batch.total), position, id);
                        if best.is_none_or(|best_key| key > best_key) {
                            best = Some(key);
                        }
                    }
                }
                best.expect("category has at least one ready batch").2
            });
        let Reverse(position) = self.batches[id]
            .positions
            .pop()
            .expect("selected batch is ready");
        self.ready_by_category[category as usize] -= 1;
        Some((position, id))
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    start: [i64; 2],
    end: [i64; 2],
}

impl From<PxRect> for Bounds {
    fn from(rect: PxRect) -> Self {
        let x = i64::from(rect.x.0);
        let y = i64::from(rect.y.0);
        Self {
            start: [x, y],
            end: [x + i64::from(rect.width.0), y + i64::from(rect.height.0)],
        }
    }
}

impl Bounds {
    fn envelope(self) -> Self {
        Self {
            start: [
                self.start[0].min(self.end[0]),
                self.start[1].min(self.end[1]),
            ],
            end: [
                self.start[0].max(self.end[0]),
                self.start[1].max(self.end[1]),
            ],
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            start: [
                self.start[0].min(other.start[0]),
                self.start[1].min(other.start[1]),
            ],
            end: [self.end[0].max(other.end[0]), self.end[1].max(other.end[1])],
        }
    }

    fn overlaps(self, other: Self) -> bool {
        self.start[0] < other.end[0]
            && other.start[0] < self.end[0]
            && self.start[1] < other.end[1]
            && other.start[1] < self.end[1]
    }

    fn center_sum(self, axis: usize) -> i64 {
        self.start[axis] + self.end[axis]
    }
}

#[derive(Clone, Copy)]
struct OpBounds {
    read: Option<Bounds>,
    write: Option<Bounds>,
}

impl OpBounds {
    fn new(info: &OpInfo) -> Self {
        Self {
            read: info.read_rect.map(Bounds::from),
            write: info.write_rect.map(Bounds::from),
        }
    }

    fn envelope(&self) -> Option<Bounds> {
        match (self.read, self.write) {
            (Some(read), Some(write)) => Some(read.envelope().union(write.envelope())),
            (Some(bounds), None) | (None, Some(bounds)) => Some(bounds.envelope()),
            (None, None) => None,
        }
    }

    fn conflicts(&self, other: Self) -> bool {
        fn overlap(a: Option<Bounds>, b: Option<Bounds>) -> bool {
            matches!((a, b), (Some(a), Some(b)) if a.overlaps(b))
        }
        overlap(self.write, other.write)
            || overlap(self.write, other.read)
            || overlap(self.read, other.write)
    }
}

struct Entry {
    position: usize,
    bounds: Bounds,
}

enum Children {
    Entries(Range<usize>),
    Branch(usize, usize),
}

struct Node {
    bounds: Bounds,
    last_position: usize,
    children: Children,
}

struct BoundsIndex;

impl BoundsIndex {
    const LEAF_SIZE: usize = 8;

    fn build(entries: &mut [Entry], offset: usize, nodes: &mut Vec<Node>) -> usize {
        let mut bounds = entries[0].bounds;
        let mut last_position = 0;
        let mut min_center = [i64::MAX; 2];
        let mut max_center = [i64::MIN; 2];
        for entry in entries.iter() {
            bounds = bounds.union(entry.bounds);
            last_position = last_position.max(entry.position);
            for axis in 0..2 {
                let center = entry.bounds.center_sum(axis);
                min_center[axis] = min_center[axis].min(center);
                max_center[axis] = max_center[axis].max(center);
            }
        }

        let children = if entries.len() <= Self::LEAF_SIZE {
            Children::Entries(offset..offset + entries.len())
        } else {
            let axis = usize::from(max_center[1] - min_center[1] > max_center[0] - min_center[0]);
            let middle = entries.len() / 2;
            entries.select_nth_unstable_by_key(middle, |entry| entry.bounds.center_sum(axis));
            let (left, right) = entries.split_at_mut(middle);
            Children::Branch(
                Self::build(left, offset, nodes),
                Self::build(right, offset + middle, nodes),
            )
        };
        let index = nodes.len();
        nodes.push(Node {
            bounds,
            last_position,
            children,
        });
        index
    }

    fn visit(
        entries: &[Entry],
        nodes: &[Node],
        index: usize,
        bounds: Bounds,
        position: usize,
        checks: &mut usize,
        visit: &mut impl FnMut(usize),
    ) -> ControlFlow<()> {
        let Some(remaining) = checks.checked_sub(1) else {
            return ControlFlow::Break(());
        };
        *checks = remaining;
        let node = &nodes[index];
        if node.last_position <= position || !node.bounds.overlaps(bounds) {
            return ControlFlow::Continue(());
        }
        match &node.children {
            Children::Entries(range) => {
                let Some(remaining) = checks.checked_sub(range.len()) else {
                    return ControlFlow::Break(());
                };
                *checks = remaining;
                for entry in &entries[range.clone()] {
                    if entry.position > position && entry.bounds.overlaps(bounds) {
                        visit(entry.position);
                    }
                }
            }
            &Children::Branch(left, right) => {
                Self::visit(entries, nodes, left, bounds, position, checks, visit)?;
                Self::visit(entries, nodes, right, bounds, position, checks, visit)?;
            }
        }
        ControlFlow::Continue(())
    }
}
