use std::{
    cell::{Cell, RefCell, UnsafeCell},
    mem::{self, MaybeUninit},
    ops::Deref,
    ptr::NonNull,
    rc::Rc,
};

use bumpalo::Bump;
use smallvec::SmallVec;

const INLINE_WORDS: usize = 10;
const INLINE_BYTES: usize = INLINE_WORDS * mem::size_of::<u64>();
const MAX_POOLED_FRAGMENTS: usize = 2048;

thread_local! {
    static FRAGMENT_POOL: RefCell<Vec<Rc<Fragment>>> = const { RefCell::new(Vec::new()) };
    static FRAGMENT_POOL_FULL: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn clear_fragment_pool() {
    let _ = FRAGMENT_POOL_FULL.try_with(|full| full.set(false));
    let _ = FRAGMENT_POOL.try_with(|pool| {
        let mut pool = pool.borrow_mut();
        pool.clear();
        pool.shrink_to_fit();
    });
}

fn acquire_fragment() -> Rc<Fragment> {
    let popped = FRAGMENT_POOL
        .try_with(|pool| pool.borrow_mut().pop())
        .ok()
        .flatten();
    if let Some(fragment) = popped {
        let _ = FRAGMENT_POOL_FULL.try_with(|full| full.set(false));
        fragment
    } else {
        Rc::new(Fragment::default())
    }
}

fn recycle_fragment(mut root: Rc<Fragment>) {
    let pool_full = FRAGMENT_POOL_FULL.try_with(Cell::get).unwrap_or(true);
    if let Some(fragment) = Rc::get_mut(&mut root) {
        if !fragment.has_nested_chain {
            if pool_full
                || fragment.arena.is_some()
                || fragment.entries.capacity() > 8
                || fragment
                    .destructors
                    .as_ref()
                    .is_some_and(|destructors| destructors.capacity() > 8)
            {
                return;
            }
            fragment.entries.clear();
            if let Some(destructors) = &mut fragment.destructors {
                destructors.clear();
            }
            fragment.inline_len = 0;
            fragment.action_len = 0;
            let _ = FRAGMENT_POOL.try_with(|pool| {
                let mut pool = pool.borrow_mut();
                if pool.len() < MAX_POOLED_FRAGMENTS {
                    pool.push(root);
                    if pool.len() >= MAX_POOLED_FRAGMENTS {
                        let _ = FRAGMENT_POOL_FULL.try_with(|full| full.set(true));
                    }
                } else {
                    let _ = FRAGMENT_POOL_FULL.try_with(|full| full.set(true));
                }
            });
            return;
        }
    } else {
        return;
    }
    let mut pending = SmallVec::<[Rc<Fragment>; 4]>::new();
    pending.push(root);
    let mut is_full = pool_full;
    while let Some(mut current) = pending.pop() {
        let Some(fragment) = Rc::get_mut(&mut current) else {
            continue;
        };
        if fragment.has_nested_chain {
            for entry in fragment.entries.drain(..) {
                if let Entry::Chain(mut child) = entry
                    && let Some(child_root) = child.root.take()
                {
                    pending.push(child_root);
                }
            }
            fragment.has_nested_chain = false;
        } else if is_full {
            continue;
        } else {
            fragment.entries.clear();
        }
        if is_full
            || fragment.arena.is_some()
            || fragment.entries.capacity() > 8
            || fragment
                .destructors
                .as_ref()
                .is_some_and(|destructors| destructors.capacity() > 8)
        {
            continue;
        }
        if let Some(destructors) = &mut fragment.destructors {
            destructors.clear();
        }
        fragment.inline_len = 0;
        fragment.action_len = 0;
        let _ = FRAGMENT_POOL.try_with(|pool| {
            let mut pool = pool.borrow_mut();
            if pool.len() < MAX_POOLED_FRAGMENTS {
                pool.push(current);
                if pool.len() >= MAX_POOLED_FRAGMENTS {
                    is_full = true;
                    let _ = FRAGMENT_POOL_FULL.try_with(|full| full.set(true));
                }
            } else {
                is_full = true;
                let _ = FRAGMENT_POOL_FULL.try_with(|full| full.set(true));
            }
        });
    }
}

use super::{ActionKinds, ModifierAction};

pub(super) struct NodeRef<T: ?Sized>(NonNull<T>);

impl<T: ?Sized> NodeRef<T> {
    pub(super) fn as_ref(&self) -> &T {
        // SAFETY: references never leave their owning chain's borrow. Each
        // pointer is registered in the fragment that owns the allocation.
        unsafe { self.0.as_ref() }
    }

    pub(super) fn ptr_eq(lhs: &Self, rhs: &Self) -> bool {
        std::ptr::addr_eq(lhs.0.as_ptr(), rhs.0.as_ptr())
    }

    pub(super) fn as_ptr(&self) -> *const T {
        self.0.as_ptr()
    }
}

impl<T: ?Sized> Deref for NodeRef<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.as_ref()
    }
}

struct Destructor {
    pointer: NonNull<()>,
    drop_value: unsafe fn(NonNull<()>),
}

impl Drop for Destructor {
    fn drop(&mut self) {
        // SAFETY: the registered value is initialized, uniquely owned by this
        // record, and its arena is destroyed only after all records are dropped.
        unsafe { (self.drop_value)(self.pointer) };
    }
}

enum Entry {
    Action(ModifierAction),
    Chain(Chain),
}

struct Fragment {
    entries: SmallVec<[Entry; 3]>,
    // Declared before `inline` and `arena` so registered destructors run while
    // backing storage is still alive.
    #[allow(clippy::box_collection)] // Keeps Fragment compact when no destructors are registered.
    destructors: Option<Box<Vec<Destructor>>>,
    inline: UnsafeCell<MaybeUninit<[u64; INLINE_WORDS]>>,
    arena: Option<Box<Bump>>,
    action_len: u32,
    inline_len: u16,
    has_nested_chain: bool,
}

impl Default for Fragment {
    fn default() -> Self {
        Self {
            entries: SmallVec::new(),
            destructors: None,
            inline: UnsafeCell::new(MaybeUninit::uninit()),
            arena: None,
            action_len: 0,
            inline_len: 0,
            has_nested_chain: false,
        }
    }
}

impl Fragment {
    fn allocate<N: 'static, T: ?Sized>(&mut self, node: N, erase: fn(&N) -> &T) -> NodeRef<T> {
        let size = mem::size_of::<N>();
        let align = mem::align_of::<N>();
        // Store small `!needs_drop` nodes in the inline buffer inside `Rc<Fragment>`
        // to avoid a separate `Bump` chunk allocation for typical modifier chains.
        // Because `Fragment` is only moved during `Rc::try_unwrap` in `Drop` when no
        // live `NodeRef` remains and `!needs_drop` nodes register no destructors,
        // inline pointers remain valid for the entire lifetime of the fragment.
        if align <= mem::align_of::<u64>() {
            let alloc_size = size.max(1);
            let offset = (self.inline_len as usize + align - 1) & !(align - 1);
            if offset + alloc_size <= INLINE_BYTES {
                self.inline_len = (offset + alloc_size) as u16;
                // SAFETY: `offset` is aligned for `N`, `offset + alloc_size <= INLINE_BYTES`,
                // and this slice of `self.inline` is unaliased and never reused.
                // `destructors` is declared before `inline` and cleared before recycling,
                // so any registered drop runs while `self.inline` is still live and pinned in `Rc`.
                unsafe {
                    let base = self.inline.get().cast::<u8>();
                    let dst = base.add(offset).cast::<N>();
                    dst.write(node);
                    if mem::needs_drop::<N>() {
                        unsafe fn drop_value<N>(pointer: NonNull<()>) {
                            unsafe { pointer.cast::<N>().as_ptr().drop_in_place() };
                        }
                        self.destructors
                            .get_or_insert_with(|| Box::new(Vec::new()))
                            .push(Destructor {
                                pointer: NonNull::new_unchecked(dst).cast(),
                                drop_value: drop_value::<N>,
                            });
                    }
                    return NodeRef(NonNull::from(erase(&*dst)));
                }
            }
        }

        let arena = self.arena.get_or_insert_with(|| Box::new(Bump::new()));
        // Zero-sized values still need distinct retained identities.
        let value = if size == 0 {
            &mut arena.alloc((0u8, node)).1
        } else {
            arena.alloc(node)
        };
        let pointer = NonNull::from(&mut *value);
        if mem::needs_drop::<N>() {
            unsafe fn drop_value<N>(pointer: NonNull<()>) {
                // SAFETY: this record was registered for precisely this N.
                unsafe { pointer.cast::<N>().as_ptr().drop_in_place() };
            }
            self.destructors
                .get_or_insert_with(|| Box::new(Vec::new()))
                .push(Destructor {
                    pointer: pointer.cast(),
                    drop_value: drop_value::<N>,
                });
        }
        NodeRef(NonNull::from(erase(value)))
    }
}

impl Drop for Fragment {
    fn drop(&mut self) {
        if !self.has_nested_chain {
            return;
        }
        let mut pending = SmallVec::<[Chain; 4]>::new();
        let collect = |entries: SmallVec<[Entry; 3]>, pending: &mut SmallVec<[Chain; 4]>| {
            for entry in entries {
                if let Entry::Chain(chain) = entry {
                    pending.push(chain);
                }
            }
        };
        collect(mem::take(&mut self.entries), &mut pending);
        while let Some(mut chain) = pending.pop() {
            if let Some(root) = chain.root.take()
                && let Ok(mut fragment) = Rc::try_unwrap(root)
            {
                collect(mem::take(&mut fragment.entries), &mut pending);
            }
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Chain {
    root: Option<Rc<Fragment>>,
    start: u32,
    len: u32,
    kinds: ActionKinds,
}

impl Drop for Chain {
    fn drop(&mut self) {
        if let Some(root) = self.root.take() {
            recycle_fragment(root);
        }
    }
}

impl Chain {
    pub(super) fn len(&self) -> usize {
        self.len as usize
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(super) fn is_same(&self, other: &Self) -> bool {
        self.start == other.start
            && self.len == other.len
            && match (&self.root, &other.root) {
                (None, None) => true,
                (Some(lhs), Some(rhs)) => Rc::ptr_eq(lhs, rhs),
                _ => false,
            }
    }

    pub(super) fn kinds(&self) -> ActionKinds {
        self.kinds
    }

    pub(super) fn actions_eq(
        &self,
        other: &Self,
        mut eq: impl FnMut(&ModifierAction, &ModifierAction) -> bool,
    ) -> bool {
        if self.is_same(other) {
            return true;
        }
        if self.len != other.len || self.kinds != other.kinds {
            return false;
        }
        if self.len == 0 {
            return true;
        }
        if let (Some(lhs_root), Some(rhs_root)) = (&self.root, &other.root)
            && !lhs_root.has_nested_chain
            && !rhs_root.has_nested_chain
        {
            let lhs_start = self.start as usize;
            let lhs_len = self.len as usize;
            let rhs_start = other.start as usize;
            let rhs_len = other.len as usize;
            let lhs_slice = &lhs_root.entries[lhs_start..lhs_start + lhs_len];
            let rhs_slice = &rhs_root.entries[rhs_start..rhs_start + rhs_len];
            for (lhs_entry, rhs_entry) in lhs_slice.iter().zip(rhs_slice.iter()) {
                if let (Entry::Action(lhs), Entry::Action(rhs)) = (lhs_entry, rhs_entry)
                    && !eq(lhs, rhs)
                {
                    return false;
                }
            }
            return true;
        }
        let mut lhs = self.actions();
        let mut rhs = other.actions();
        loop {
            match (lhs.next(), rhs.next()) {
                (Some(lhs), Some(rhs)) if eq(lhs, rhs) => {}
                (None, None) => return true,
                _ => return false,
            }
        }
    }

    fn writable(&mut self) -> &mut Fragment {
        let unique = self.start == 0
            && self
                .root
                .as_mut()
                .is_some_and(|root| self.len == root.action_len && Rc::get_mut(root).is_some());
        if !unique {
            let previous = mem::take(self);
            self.len = previous.len;
            self.kinds = previous.kinds;
            let mut root = acquire_fragment();
            let fragment = Rc::get_mut(&mut root).expect("pooled fragment is uniquely owned");
            if !previous.is_empty() {
                fragment.entries.push(Entry::Chain(previous));
                fragment.has_nested_chain = true;
            }
            fragment.action_len = self.len;
            self.root = Some(root);
        }
        Rc::get_mut(self.root.as_mut().expect("writable fragment")).expect("unique fragment")
    }

    pub(super) fn push(mut self, action: ModifierAction) -> Self {
        let kinds = self.kinds.union(action.kind());
        let fragment = self.writable();
        fragment.entries.push(Entry::Action(action));
        fragment.action_len += 1;
        self.len += 1;
        self.kinds = kinds;
        self
    }

    pub(super) fn push_node<N: 'static, T: ?Sized>(
        mut self,
        node: N,
        erase: fn(&N) -> &T,
        action: impl FnOnce(NodeRef<T>) -> ModifierAction,
        action_kind: ActionKinds,
    ) -> Self {
        let fragment = self.writable();
        let erased = fragment.allocate(node, erase);
        let action = action(erased);
        fragment.entries.push(Entry::Action(action));
        fragment.action_len += 1;
        self.len += 1;
        self.kinds = self.kinds.union(action_kind);
        self
    }

    pub(super) fn then(mut self, other: Self) -> Self {
        if other.is_empty() {
            return self;
        }
        if self.is_empty() {
            return other;
        }
        let added = other.len;
        let len = self.len + added;
        let kinds = self.kinds.union(other.kinds);
        let fragment = self.writable();
        fragment.entries.push(Entry::Chain(other));
        fragment.has_nested_chain = true;
        fragment.action_len += added;
        self.len = len;
        self.kinds = kinds;
        self
    }

    pub(super) fn slice(&self, start: usize, len: usize) -> Self {
        let self_len = self.len as usize;
        assert!(start <= self_len && len <= self_len - start);
        if len == 0 {
            return Self::default();
        }
        let mut kinds = ActionKinds::default();
        for action in self.actions().skip(start).take(len) {
            kinds = kinds.union(action.kind());
        }
        Self {
            root: self.root.clone(),
            start: self.start + start as u32,
            len: len as u32,
            kinds,
        }
    }

    pub(super) fn actions(&self) -> ActionsIter<'_> {
        match &self.root {
            None => ActionsIter(ActionsIterInner::Flat([].iter())),
            Some(root) if !root.has_nested_chain => {
                let start = self.start as usize;
                let len = self.len as usize;
                ActionsIter(ActionsIterInner::Flat(
                    root.entries[start..start + len].iter(),
                ))
            }
            Some(root) => {
                let mut stack = SmallVec::<[ActionRange<'_>; 4]>::new();
                stack.push(ActionRange {
                    entries: root.entries.iter(),
                    skip: self.start as usize,
                    remaining: self.len as usize,
                });
                ActionsIter(ActionsIterInner::Nested(stack))
            }
        }
    }

    /// Zips two flat chains of equal length directly over their backing slices,
    /// returning `None` if either chain is nested or lengths differ.
    #[inline]
    pub(super) fn try_zip_flat_actions(
        &self,
        other: &Self,
        mut visit: impl FnMut(&ModifierAction, &ModifierAction) -> bool,
    ) -> Option<bool> {
        if self.len != other.len {
            return None;
        }
        let (Some(lhs_root), Some(rhs_root)) = (&self.root, &other.root) else {
            return Some(true);
        };
        if lhs_root.has_nested_chain || rhs_root.has_nested_chain {
            return None;
        }
        let lhs_start = self.start as usize;
        let lhs_len = self.len as usize;
        let rhs_start = other.start as usize;
        let rhs_len = other.len as usize;
        let lhs_slice = &lhs_root.entries[lhs_start..lhs_start + lhs_len];
        let rhs_slice = &rhs_root.entries[rhs_start..rhs_start + rhs_len];
        for (lhs_entry, rhs_entry) in lhs_slice.iter().zip(rhs_slice.iter()) {
            let (Entry::Action(lhs), Entry::Action(rhs)) = (lhs_entry, rhs_entry) else {
                unreachable!("flat fragment contains no nested chains");
            };
            if !visit(lhs, rhs) {
                return Some(false);
            }
        }
        Some(true)
    }

    pub(super) fn fold_actions<'a>(&'a self, visit: &mut impl FnMut(&'a ModifierAction)) {
        if let Some(root) = &self.root
            && !root.has_nested_chain
        {
            let start = self.start as usize;
            let len = self.len as usize;
            for entry in &root.entries[start..start + len] {
                if let Entry::Action(action) = entry {
                    visit(action);
                }
            }
            return;
        }
        for action in self.actions() {
            visit(action);
        }
    }

    pub(super) fn for_each_action_outer_first(&self, visit: &mut impl FnMut(&ModifierAction)) {
        if let Some(root) = &self.root
            && !root.has_nested_chain
        {
            let start = self.start as usize;
            let len = self.len as usize;
            for entry in root.entries[start..start + len].iter().rev() {
                if let Entry::Action(action) = entry {
                    visit(action);
                }
            }
            return;
        }
        let actions: SmallVec<[&ModifierAction; 8]> = self.actions().collect();
        for action in actions.into_iter().rev() {
            visit(action);
        }
    }
}

struct ActionRange<'a> {
    entries: std::slice::Iter<'a, Entry>,
    skip: usize,
    remaining: usize,
}

enum ActionsIterInner<'a> {
    Flat(std::slice::Iter<'a, Entry>),
    Nested(SmallVec<[ActionRange<'a>; 4]>),
}

pub(super) struct ActionsIter<'a>(ActionsIterInner<'a>);

impl<'a> Iterator for ActionsIter<'a> {
    type Item = &'a ModifierAction;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            ActionsIterInner::Flat(iter) => match iter.next()? {
                Entry::Action(action) => Some(action),
                Entry::Chain(_) => unreachable!("flat fragment contains no nested chains"),
            },
            ActionsIterInner::Nested(stack) => {
                while let Some(range) = stack.last_mut() {
                    if range.remaining == 0 {
                        stack.pop();
                        continue;
                    }
                    match range.entries.next() {
                        None => {
                            stack.pop();
                        }
                        Some(Entry::Action(action)) => {
                            if range.skip > 0 {
                                range.skip -= 1;
                                continue;
                            }
                            range.remaining -= 1;
                            return Some(action);
                        }
                        Some(Entry::Chain(chain)) => {
                            let chain_len = chain.len as usize;
                            if range.skip >= chain_len {
                                range.skip -= chain_len;
                                continue;
                            }
                            let skip = mem::take(&mut range.skip);
                            let len = range.remaining.min(chain_len - skip);
                            range.remaining -= len;
                            if let Some(root) = &chain.root {
                                stack.push(ActionRange {
                                    entries: root.entries.iter(),
                                    skip: chain.start as usize + skip,
                                    remaining: len,
                                });
                            }
                        }
                    }
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use crate::modifier::{
        DrawModifierContent, DrawModifierContext, DrawModifierNode, Modifier, ModifierAction,
    };

    #[derive(PartialEq)]
    struct Width(u32);

    impl crate::modifier::LayoutModifier for Width {
        fn measure(
            &self,
            _: &crate::LayoutModifierInput<'_>,
            _: &mut dyn crate::LayoutModifierChild,
        ) -> Result<crate::LayoutResult, crate::MeasurementError> {
            unreachable!("modifier identity fixtures are not measured")
        }
    }

    #[derive(PartialEq)]
    #[repr(align(64))]
    struct LargeNode {
        bytes: [u8; 8192],
        drops: Rc<Cell<usize>>,
    }

    impl DrawModifierNode for LargeNode {
        fn diagnostic_name(&self) -> &'static str {
            assert_eq!((self.bytes[0], self.bytes[8191]), (37, 37));
            "large user node"
        }

        fn draw(&self, _: &mut DrawModifierContext<'_, '_>, _: &mut dyn DrawModifierContent) {}
    }

    impl Drop for LargeNode {
        fn drop(&mut self) {
            self.drops.set(self.drops.get() + 1);
        }
    }

    fn large(drops: &Rc<Cell<usize>>) -> LargeNode {
        LargeNode {
            bytes: [37; 8192],
            drops: drops.clone(),
        }
    }

    #[test]
    fn heterogeneous_arena_keeps_large_aligned_non_clone_values_stable_until_last_owner() {
        let drops = Rc::new(Cell::new(0));
        let mut chain = Modifier::new().push_draw(large(&drops));
        let first = match chain.element.actions().next().unwrap() {
            ModifierAction::Draw(node) => node.node.as_ptr(),
            _ => unreachable!(),
        };
        assert_eq!((first as *const () as usize) % 64, 0);
        for _ in 0..64 {
            chain = chain.push_draw(large(&drops));
        }
        assert_eq!(chain.element.len(), 65);
        match chain.element.actions().next().unwrap() {
            ModifierAction::Draw(node) => {
                assert!(std::ptr::addr_eq(first, node.node.as_ptr()));
                assert_eq!(node.node.node().diagnostic_name(), "large user node");
            }
            _ => unreachable!(),
        }
        let shared = chain.clone();
        drop(chain);
        assert_eq!(drops.get(), 0);
        drop(shared);
        assert_eq!(drops.get(), 65);
    }

    #[test]
    fn shared_base_does_not_keep_discarded_branch_allocations_alive() {
        let base_drops = Rc::new(Cell::new(0));
        let branch_drops = Rc::new(Cell::new(0));
        let base = Modifier::new().push_draw(large(&base_drops));
        for _ in 0..128 {
            let branch = base.clone().push_draw(large(&branch_drops));
            drop(branch);
        }
        assert_eq!(branch_drops.get(), 128);
        assert_eq!(base_drops.get(), 0);
        drop(base);
        assert_eq!(base_drops.get(), 1);
    }

    #[test]
    fn appending_to_a_unique_slice_does_not_restore_its_discarded_suffix() {
        let original = Modifier::new().push_layout(Width(1)).push_layout(Width(2));
        let slice = Modifier {
            element: original.element.slice(0, 1),
        };
        drop(original);
        let extended = slice.push_layout(Width(3));
        let expected = Modifier::new().push_layout(Width(1)).push_layout(Width(3));
        assert_eq!(extended, expected);
    }

    #[test]
    fn deep_shared_descriptions_iterate_and_release_without_recursive_chain_drops() {
        let mut chain = Modifier::new();
        for index in 0..20_000 {
            chain = chain
                .clone()
                .then(Modifier::new().push_layout(Width(index)));
        }
        assert_eq!(chain.element.actions().count(), 20_000);
        drop(chain);
    }
}
