use std::{
    cell::UnsafeCell,
    marker::PhantomData,
    mem::{self, MaybeUninit},
    num::NonZeroU32,
    ops::Deref,
    ptr::NonNull,
};

use bumpalo::Bump;
use smallvec::SmallVec;

use super::{ActionKinds, ModifierAction};

const INLINE_WORDS: usize = 24;
const INLINE_BYTES: usize = INLINE_WORDS * mem::size_of::<u64>();
const CHUNK_SHIFT: u32 = 8;
const CHUNK_SIZE: usize = 1 << CHUNK_SHIFT;
const CHUNK_MASK: usize = CHUNK_SIZE - 1;
const MAX_RETAINED_ARENA_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Eq, PartialEq)]
struct FragmentHandle(NonZeroU32);

impl FragmentHandle {
    #[inline]
    fn from_index(index: u32) -> Self {
        Self(NonZeroU32::new(index + 1).expect("fragment slab index overflow"))
    }

    #[inline]
    fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }
}

struct FragmentSlab {
    chunks: Vec<Box<[UnsafeCell<Fragment>; CHUNK_SIZE]>>,
    free: Vec<u32>,
    next_index: u32,
    live_count: usize,
}

impl FragmentSlab {
    const fn new() -> Self {
        Self {
            chunks: Vec::new(),
            free: Vec::new(),
            next_index: 0,
            live_count: 0,
        }
    }

    #[inline]
    fn slot_ptr(&self, handle: FragmentHandle) -> *mut Fragment {
        let idx = handle.index();
        let chunk_idx = idx >> CHUNK_SHIFT;
        let offset = idx & CHUNK_MASK;
        self.chunks[chunk_idx][offset].get()
    }

    fn acquire(&mut self) -> FragmentHandle {
        let index = if let Some(idx) = self.free.pop() {
            idx
        } else {
            let idx = self.next_index;
            let chunk_idx = (idx as usize) >> CHUNK_SHIFT;
            if chunk_idx >= self.chunks.len() {
                let chunk: Box<[UnsafeCell<Fragment>; CHUNK_SIZE]> =
                    Box::new(std::array::from_fn(|_| UnsafeCell::new(Fragment::default())));
                self.chunks.push(chunk);
            }
            self.next_index = idx.checked_add(1).expect("modifier fragment slab exhausted");
            idx
        };
        let handle = FragmentHandle::from_index(index);
        // SAFETY: slot is unreferenced (fresh or popped from `free`).
        unsafe {
            let frag = &mut *self.slot_ptr(handle);
            frag.refcount = 1;
        }
        self.live_count += 1;
        handle
    }

    #[inline]
    fn clone_handle(&mut self, handle: FragmentHandle) -> FragmentHandle {
        // SAFETY: `handle` is live; only refcount is updated.
        unsafe {
            let frag = &mut *self.slot_ptr(handle);
            frag.refcount = frag
                .refcount
                .checked_add(1)
                .expect("modifier fragment refcount overflow");
        }
        handle
    }

    #[inline]
    fn is_unique(&self, handle: FragmentHandle) -> bool {
        // SAFETY: `handle` is live.
        unsafe { (*self.slot_ptr(handle)).refcount == 1 }
    }

    fn release(&mut self, root: FragmentHandle) {
        // Decrement refcount; if still shared, return immediately.
        let became_zero = unsafe {
            let frag = &mut *self.slot_ptr(root);
            frag.refcount -= 1;
            frag.refcount == 0
        };
        if !became_zero {
            return;
        }
        let mut pending = SmallVec::<[FragmentHandle; 8]>::new();
        pending.push(root);
        while let Some(handle) = pending.pop() {
            // SAFETY: `refcount == 0`, so no live `Chain` or `&Fragment` points here.
            // Extract nested chains & destructors before resetting inline/arena storage.
            let (nested, destructors) = unsafe {
                let frag = &mut *self.slot_ptr(handle);
                let mut nested = SmallVec::<[FragmentHandle; 4]>::new();
                for entry in frag.entries.drain(..) {
                    if let Entry::Chain(mut child) = entry
                        && let Some(child_handle) = child.root.take()
                    {
                        nested.push(child_handle);
                    }
                }
                let destructors = if frag.destructors.is_empty() {
                    Vec::new()
                } else {
                    mem::take(&mut frag.destructors)
                };
                (nested, destructors)
            };
            // Drop destructors while `inline` / `arena` memory is still valid.
            drop(destructors);
            // Reset fragment storage and return slot to free list.
            unsafe {
                let frag = &mut *self.slot_ptr(handle);
                frag.inline_len = 0;
                frag.action_len = 0;
                if let Some(arena) = frag.arena.as_mut() {
                    if arena.allocated_bytes() > MAX_RETAINED_ARENA_BYTES {
                        frag.arena = None;
                    } else {
                        arena.reset();
                    }
                }
                if frag.entries.capacity() > 8 {
                    frag.entries = SmallVec::new();
                }
            }
            self.free.push(handle.index() as u32);
            self.live_count -= 1;
            for child_handle in nested {
                let child_zero = unsafe {
                    let child = &mut *self.slot_ptr(child_handle);
                    child.refcount -= 1;
                    child.refcount == 0
                };
                if child_zero {
                    pending.push(child_handle);
                }
            }
        }
    }

    fn clear_if_idle(&mut self) {
        if self.live_count == 0 {
            self.chunks.clear();
            self.chunks.shrink_to_fit();
            self.free.clear();
            self.free.shrink_to_fit();
            self.next_index = 0;
        }
    }
}

thread_local! {
    static FRAGMENT_SLAB: UnsafeCell<FragmentSlab> = const { UnsafeCell::new(FragmentSlab::new()) };
}

pub(crate) fn clear_fragment_pool() {
    let _ = FRAGMENT_SLAB.try_with(|slab| {
        // SAFETY: single-threaded TLS, non-reentrant housekeeping.
        unsafe { (*slab.get()).clear_if_idle() };
    });
}

#[inline]
fn slab_acquire() -> FragmentHandle {
    FRAGMENT_SLAB.with(|slab| unsafe { (*slab.get()).acquire() })
}

#[inline]
fn slab_clone(handle: FragmentHandle) -> FragmentHandle {
    FRAGMENT_SLAB.with(|slab| unsafe { (*slab.get()).clone_handle(handle) })
}

#[inline]
fn slab_release(handle: FragmentHandle) {
    let _ = FRAGMENT_SLAB.try_with(|slab| unsafe { (*slab.get()).release(handle) });
}

#[inline]
fn slab_is_unique(handle: FragmentHandle) -> bool {
    FRAGMENT_SLAB.with(|slab| unsafe { (*slab.get()).is_unique(handle) })
}

#[inline]
unsafe fn slab_fragment_ref<'a>(handle: FragmentHandle) -> &'a Fragment {
    FRAGMENT_SLAB.with(|slab| unsafe { &*(*slab.get()).slot_ptr(handle) })
}

#[inline]
unsafe fn slab_fragment_mut<'a>(handle: FragmentHandle) -> &'a mut Fragment {
    FRAGMENT_SLAB.with(|slab| unsafe { &mut *(*slab.get()).slot_ptr(handle) })
}

pub(super) struct NodeRef<T: ?Sized>(NonNull<T>);

impl<T: ?Sized> NodeRef<T> {
    pub(super) fn as_ref(&self) -> &T {
        // SAFETY: references never leave their owning chain's borrow. Each
        // pointer is registered in the pinned slab fragment that owns it.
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
        // record, and its inline/arena storage is destroyed only after all
        // destructors are dropped.
        unsafe { (self.drop_value)(self.pointer) };
    }
}

enum Entry {
    Action(ModifierAction),
    Chain(Chain),
}

struct Fragment {
    refcount: u32,
    action_len: u32,
    inline_len: usize,
    entries: SmallVec<[Entry; 4]>,
    destructors: Vec<Destructor>,
    inline: UnsafeCell<MaybeUninit<[u64; INLINE_WORDS]>>,
    arena: Option<Box<Bump>>,
}

impl Default for Fragment {
    fn default() -> Self {
        Self {
            refcount: 0,
            action_len: 0,
            inline_len: 0,
            entries: SmallVec::new(),
            destructors: Vec::new(),
            inline: UnsafeCell::new(MaybeUninit::uninit()),
            arena: None,
        }
    }
}

impl Fragment {
    fn allocate<N: 'static, T: ?Sized>(&mut self, node: N, erase: fn(&N) -> &T) -> NodeRef<T> {
        let size = mem::size_of::<N>();
        let align = mem::align_of::<N>();
        // Store small nodes directly in the pinned inline buffer inside the
        // chunked slab to avoid a separate `Bump` allocation for typical chains.
        if align <= mem::align_of::<u64>() {
            let alloc_size = size.max(1);
            let offset = (self.inline_len + align - 1) & !(align - 1);
            if offset + alloc_size <= INLINE_BYTES {
                self.inline_len = offset + alloc_size;
                // SAFETY: `Fragment` lives in a pinned `Box<[UnsafeCell<Fragment>; CHUNK_SIZE]>`
                // slot, `offset` is aligned for `N`, `offset + alloc_size <= INLINE_BYTES`,
                // and destructors are dropped before recycling the slot.
                unsafe {
                    let base = self.inline.get().cast::<u8>();
                    let dst = base.add(offset).cast::<N>();
                    dst.write(node);
                    if mem::needs_drop::<N>() {
                        unsafe fn drop_value<N>(pointer: NonNull<()>) {
                            unsafe { pointer.cast::<N>().as_ptr().drop_in_place() };
                        }
                        self.destructors.push(Destructor {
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
            self.destructors.push(Destructor {
                pointer: pointer.cast(),
                drop_value: drop_value::<N>,
            });
        }
        NodeRef(NonNull::from(erase(value)))
    }
}

#[derive(Default)]
pub(super) struct Chain {
    root: Option<FragmentHandle>,
    start: u32,
    len: u32,
    kinds: ActionKinds,
    // Keep `Chain` `!Send + !Sync`, matching the thread-local slab.
    _not_send_sync: PhantomData<*const ()>,
}

impl Clone for Chain {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            root: self.root.map(slab_clone),
            start: self.start,
            len: self.len,
            kinds: self.kinds,
            _not_send_sync: PhantomData,
        }
    }
}

impl Drop for Chain {
    #[inline]
    fn drop(&mut self) {
        if let Some(root) = self.root.take() {
            slab_release(root);
        }
    }
}

impl Chain {
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.len as usize
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub(super) fn is_same(&self, other: &Self) -> bool {
        self.start == other.start && self.len == other.len && self.root == other.root
    }

    #[inline]
    pub(super) fn kinds(&self) -> ActionKinds {
        self.kinds
    }

    pub(super) fn actions_eq(
        &self,
        other: &Self,
        mut eq: impl FnMut(&ModifierAction, &ModifierAction) -> bool,
    ) -> bool {
        if self.len != other.len {
            return false;
        }
        if self.len == 0 {
            return true;
        }
        if self.start == 0
            && other.start == 0
            && let (Some(lhs_handle), Some(rhs_handle)) = (self.root, other.root)
        {
            if lhs_handle == rhs_handle {
                return true;
            }
            // SAFETY: both handles are live for the duration of `&self` and `&other`.
            let lhs_root = unsafe { slab_fragment_ref(lhs_handle) };
            let rhs_root = unsafe { slab_fragment_ref(rhs_handle) };
            if lhs_root.entries.len() == self.len as usize
                && rhs_root.entries.len() == other.len as usize
            {
                let mut all_flat = true;
                for (lhs_entry, rhs_entry) in lhs_root.entries.iter().zip(rhs_root.entries.iter()) {
                    match (lhs_entry, rhs_entry) {
                        (Entry::Action(lhs), Entry::Action(rhs)) => {
                            if !eq(lhs, rhs) {
                                return false;
                            }
                        }
                        _ => {
                            all_flat = false;
                            break;
                        }
                    }
                }
                if all_flat {
                    return true;
                }
            }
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

    fn writable(&mut self) -> FragmentHandle {
        let unique = self.start == 0
            && self.root.is_some_and(|handle| {
                // SAFETY: `handle` is live for `&mut self`.
                slab_is_unique(handle)
                    && self.len == unsafe { slab_fragment_ref(handle).action_len }
            });
        if !unique {
            let previous = mem::take(self);
            self.len = previous.len;
            self.kinds = previous.kinds;
            let handle = slab_acquire();
            // SAFETY: freshly acquired handle is uniquely owned.
            let fragment = unsafe { slab_fragment_mut(handle) };
            if !previous.is_empty() {
                fragment.entries.push(Entry::Chain(previous));
            }
            fragment.action_len = self.len;
            self.root = Some(handle);
        }
        self.root.expect("writable fragment")
    }

    pub(super) fn push(mut self, action: ModifierAction) -> Self {
        let kinds = self.kinds.union(action.kind());
        let handle = self.writable();
        // SAFETY: `handle` is uniquely owned by `self`.
        let fragment = unsafe { slab_fragment_mut(handle) };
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
        action: fn(NodeRef<T>) -> ModifierAction,
    ) -> Self {
        let handle = self.writable();
        // SAFETY: `handle` is uniquely owned by `self`.
        let fragment = unsafe { slab_fragment_mut(handle) };
        let erased = fragment.allocate(node, erase);
        let action = action(erased);
        let action_kind = action.kind();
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
        let handle = self.writable();
        // SAFETY: `handle` is uniquely owned by `self`.
        let fragment = unsafe { slab_fragment_mut(handle) };
        fragment.entries.push(Entry::Chain(other));
        fragment.action_len += added;
        self.len = len;
        self.kinds = kinds;
        self
    }

    pub(super) fn slice(&self, start: usize, len: usize) -> Self {
        assert!(start <= self.len as usize && len <= self.len as usize - start);
        if len == 0 {
            return Self::default();
        }
        let mut kinds = ActionKinds::default();
        for action in self.actions().skip(start).take(len) {
            kinds = kinds.union(action.kind());
        }
        Self {
            root: self.root.map(slab_clone),
            start: self.start + start as u32,
            len: len as u32,
            kinds,
            _not_send_sync: PhantomData,
        }
    }

    pub(super) fn actions(&self) -> impl Iterator<Item = &ModifierAction> {
        struct Range<'a> {
            entries: std::slice::Iter<'a, Entry>,
            skip: usize,
            remaining: usize,
        }
        let mut stack = SmallVec::<[Range<'_>; 4]>::new();
        if let Some(root) = self.root {
            // SAFETY: `self` keeps `root` alive and immutable for `'a`.
            let fragment = unsafe { slab_fragment_ref(root) };
            stack.push(Range {
                entries: fragment.entries.iter(),
                skip: self.start as usize,
                remaining: self.len as usize,
            });
        }
        std::iter::from_fn(move || {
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
                        if let Some(root) = chain.root {
                            // SAFETY: `chain` keeps `root` alive and immutable for `'a`.
                            let fragment = unsafe { slab_fragment_ref(root) };
                            stack.push(Range {
                                entries: fragment.entries.iter(),
                                skip: chain.start as usize + skip,
                                remaining: len,
                            });
                        }
                    }
                }
            }
            None
        })
    }

    pub(super) fn fold_actions<'a>(&'a self, visit: &mut impl FnMut(&'a ModifierAction)) {
        for action in self.actions() {
            visit(action);
        }
    }

    pub(super) fn for_each_action_outer_first(&self, visit: &mut impl FnMut(&ModifierAction)) {
        let actions: SmallVec<[&ModifierAction; 8]> = self.actions().collect();
        for action in actions.into_iter().rev() {
            visit(action);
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
            ModifierAction::Draw(node) => node.as_ptr(),
            _ => unreachable!(),
        };
        assert_eq!((first as *const () as usize) % 64, 0);
        for _ in 0..64 {
            chain = chain.push_draw(large(&drops));
        }
        assert_eq!(chain.element.len(), 65);
        match chain.element.actions().next().unwrap() {
            ModifierAction::Draw(node) => {
                assert!(std::ptr::addr_eq(first, node.as_ptr()));
                assert_eq!(node.node().diagnostic_name(), "large user node");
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
