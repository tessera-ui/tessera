use std::{
    any::{Any, TypeId},
    cell::{RefCell, RefMut},
    hash::{Hash, Hasher},
    marker::PhantomData,
};

use rustc_hash::{FxHashMap, FxHasher};
use smallbox::{SmallBox, smallbox, space::S8};
use smallvec::SmallVec;

use crate::{
    NodeId, RuntimeSession, RuntimeSessionId,
    context::ContextMap,
    execution_context::OrderFrame,
    prop::{ComponentProps, PendingProps, Prop},
    runtime::{GroupPath, ensure_build_phase_at, reserve_component_identity_in},
    session::{with_current_session_state, with_runtime_globals},
};

// Typical callback and content captures stay inline.
type PropUpdate = SmallBox<dyn FnMut(&mut dyn Any), S8>;
// Most declarations configure at most a couple of content or callback props.
type PropUpdates = SmallVec<[(&'static str, usize, PropUpdate); 2]>;

struct PendingCall {
    declaration: PendingDeclaration,
    configuration: PendingConfiguration,
}

impl PendingCall {
    fn execute(
        mut self,
        session: &RuntimeSession,
        pending: RefMut<'_, PendingCalls>,
        scope_ctx_addr: Option<usize>,
    ) {
        let PendingConfiguration { props, updates } = self.configuration;
        (props.vtable.execute)(
            session,
            pending,
            &mut self.declaration,
            scope_ctx_addr,
            updates,
            props.slab_index,
            props.index,
        );
    }

    fn discard(self) {
        let PendingConfiguration { props, updates } = self.configuration;
        drop(updates);
        (props.vtable.discard)(props.slab_index, props.index);
    }
}

struct PendingDeclaration {
    name: &'static str,
    #[cfg(feature = "profiling")]
    callsite: &'static std::panic::Location<'static>,
    parent: Option<NodeId>,
    execution_parent: Option<NodeId>,
    identity: u64,
    prop_owner: u64,
    creator: u64,
    group_path: GroupPath,
    key_override: Option<u64>,
    context: Option<ContextMap>,
}

struct PendingConfiguration {
    props: PropsSlot,
    updates: Option<Box<PropUpdates>>,
}

type ExecutePendingFn = fn(
    &RuntimeSession,
    RefMut<'_, PendingCalls>,
    &mut PendingDeclaration,
    Option<usize>,
    Option<Box<PropUpdates>>,
    u32,
    u32,
);

struct PropsVTable {
    execute: ExecutePendingFn,
    discard: fn(u32, u32),
}

trait PropVTable: Prop {
    const VTABLE: &'static PropsVTable = &PropsVTable {
        execute: execute_pending::<Self>,
        discard: discard_pending::<Self>,
    };
}

impl<P: Prop> PropVTable for P {}

/// Declared props stored in the per-type slab until execution.
#[derive(Clone, Copy)]
struct PropsSlot {
    slab_index: u32,
    index: u32,
    vtable: &'static PropsVTable,
}

fn execute_pending<P: Prop>(
    session: &RuntimeSession,
    mut pending: RefMut<'_, PendingCalls>,
    declaration: &mut PendingDeclaration,
    scope_ctx_addr: Option<usize>,
    updates: Option<Box<PropUpdates>>,
    slab_index: u32,
    index: u32,
) {
    let mut props = pending.props.slab_at::<P>(slab_index).take_option(index);
    drop(pending);
    execute_call(session, declaration, scope_ctx_addr, updates, &mut props);
}

fn discard_pending<P: Prop>(slab_index: u32, index: u32) {
    let props = with_pending_calls(|calls| {
        calls
            .borrow_mut()
            .props
            .slab_at::<P>(slab_index)
            .take_option(index)
    });
    drop(props);
}

struct PropSlab<P: Prop> {
    values: Vec<Option<ComponentProps<P>>>,
    free: Vec<u32>,
}

impl<P: Prop> PropSlab<P> {
    #[inline]
    fn insert(&mut self, props: P) -> u32 {
        let entry = Some(ComponentProps::Owned(props));
        if let Some(index) = self.free.pop() {
            self.values[index as usize] = entry;
            return index;
        }
        let index = u32::try_from(self.values.len()).expect("pending props capacity exhausted");
        self.values.push(entry);
        index
    }

    #[inline]
    fn insert_default(&mut self) -> u32
    where
        P: Default,
    {
        let entry = Some(ComponentProps::Owned(P::default()));
        if let Some(index) = self.free.pop() {
            self.values[index as usize] = entry;
            return index;
        }
        let index = u32::try_from(self.values.len()).expect("pending props capacity exhausted");
        self.values.push(entry);
        index
    }

    #[inline]
    fn get_mut(&mut self, index: u32) -> &mut P {
        match self.values[index as usize]
            .as_mut()
            .expect("pending props are present")
        {
            ComponentProps::Owned(props) => props,
            ComponentProps::Shared(_) => unreachable!("pending props are uniquely owned"),
        }
    }

    fn lend(&mut self, index: u32) -> ComponentProps<P> {
        self.values[index as usize]
            .take()
            .expect("pending props are present")
    }

    fn restore(&mut self, index: u32, props: ComponentProps<P>) {
        self.values[index as usize] = Some(props);
    }

    #[inline]
    fn release(&mut self, index: u32) {
        self.free.push(index);
    }

    #[inline]
    fn take_option(&mut self, index: u32) -> Option<ComponentProps<P>> {
        let props = self.values[index as usize].take();
        self.release(index);
        props
    }
}

/// Pending props are stored by value so a declaration that is skipped as
/// unchanged never allocates.
#[derive(Default)]
struct PropSlabs {
    slabs: Vec<Box<dyn Any>>,
    indices: FxHashMap<TypeId, u32>,
    last: Option<(TypeId, u32)>,
}

impl PropSlabs {
    #[inline]
    fn slab_index<P: Prop>(&mut self) -> u32 {
        let type_id = TypeId::of::<P>();
        if let Some((last_type, last_index)) = self.last
            && last_type == type_id
        {
            last_index
        } else {
            self.resolve_slab_index::<P>(type_id)
        }
    }

    #[inline]
    fn insert<P: Prop>(&mut self, props: P) -> (u32, u32) {
        let slab_index = self.slab_index::<P>();
        let index = self.slab_at::<P>(slab_index).insert(props);
        (slab_index, index)
    }

    #[inline]
    fn insert_default<P: Prop + Default>(&mut self) -> (u32, u32) {
        let slab_index = self.slab_index::<P>();
        let index = self.slab_at::<P>(slab_index).insert_default();
        (slab_index, index)
    }

    #[inline(never)]
    fn resolve_slab_index<P: Prop>(&mut self, type_id: TypeId) -> u32 {
        let slab_index = *self.indices.entry(type_id).or_insert_with(|| {
            let index = u32::try_from(self.slabs.len()).expect("prop slab type space exhausted");
            self.slabs.push(Box::new(PropSlab::<P> {
                values: Vec::new(),
                free: Vec::new(),
            }));
            index
        });
        self.last = Some((type_id, slab_index));
        slab_index
    }

    #[inline]
    fn slab_at<P: Prop>(&mut self, slab_index: u32) -> &mut PropSlab<P> {
        self.slabs[slab_index as usize]
            .downcast_mut()
            .expect("prop slab type")
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct PendingToken {
    index: u32,
    serial: u64,
}

struct PendingEntry {
    serial: u64,
    declaration: PendingDeclaration,
    configuration: Option<PendingConfiguration>,
}

struct PendingScope {
    start: usize,
    cursor: usize,
    base_context: Option<ContextMap>,
}

#[derive(Default)]
struct PendingCalls {
    entries: Vec<Option<PendingEntry>>,
    free: Vec<u32>,
    props: PropSlabs,
    queue: Vec<PendingToken>,
    scopes: Vec<PendingScope>,
    #[allow(clippy::vec_box)]
    updates_pool: Vec<Box<PropUpdates>>,
    next_serial: u64,
    epoch: u64,
}

#[inline]
fn pending_entry(
    entries: &mut [Option<PendingEntry>],
    token: PendingToken,
) -> Option<&mut PendingEntry> {
    entries
        .get_mut(token.index as usize)?
        .as_mut()
        .filter(|entry| entry.serial == token.serial)
}

#[track_caller]
#[inline]
fn pending_configuration(
    entries: &mut [Option<PendingEntry>],
    token: PendingToken,
) -> &mut PendingConfiguration {
    pending_entry(entries, token)
        .and_then(|entry| entry.configuration.as_mut())
        .unwrap_or_else(|| panic!("component call {} is no longer Pending", token.serial))
}

impl PendingCalls {
    #[track_caller]
    fn declare_and_push(
        &mut self,
        exec_ctx: &RefCell<crate::execution_context::ExecutionContext>,
        globals: &crate::runtime::RuntimeGlobals,
        name: &'static str,
        component_type_id: u64,
        props: PropsSlot,
    ) -> PendingToken {
        let scope = self
            .scopes
            .last_mut()
            .expect("component declarations require an active build fragment");
        let declaration = {
            let mut context = exec_ctx.borrow_mut();
            ensure_build_phase_at(context.phase_stack.last().copied());

            let identity = reserve_component_identity_in(&mut context, component_type_id);
            let parent = globals.current_build_parent.get();
            let decl_context = match &mut scope.base_context {
                Some(base) if context.context_map.ptr_eq(base) => None,
                Some(_) => Some(context.context_map.clone()),
                None => {
                    scope.base_context = Some(context.context_map.clone());
                    None
                }
            };
            PendingDeclaration {
                name,
                #[cfg(feature = "profiling")]
                callsite: std::panic::Location::caller(),
                parent,
                execution_parent: context.node_context_stack.last().copied(),
                identity,
                prop_owner: context.instance_logic_id_stack.last().copied().unwrap_or(0),
                creator: context
                    .current_component_instance_stack
                    .last()
                    .copied()
                    .unwrap_or(0),
                group_path: context.group_path,
                key_override: context.instance_key_override,
                context: decl_context,
            }
        };
        let serial = self
            .next_serial
            .checked_add(1)
            .expect("component call token space exhausted");
        self.next_serial = serial;
        let entry = PendingEntry {
            serial,
            declaration,
            configuration: Some(PendingConfiguration {
                props,
                updates: None,
            }),
        };
        let index = if let Some(idx) = self.free.pop() {
            self.entries[idx as usize] = Some(entry);
            idx
        } else {
            let idx = u32::try_from(self.entries.len()).expect("pending calls capacity exhausted");
            self.entries.push(Some(entry));
            idx
        };
        let token = PendingToken { index, serial };
        self.queue.push(token);
        token
    }

    #[inline]
    fn recycle_updates(&mut self, mut updates: Box<PropUpdates>) {
        updates.clear();
        if !updates.spilled() && self.updates_pool.len() < 64 {
            self.updates_pool.push(updates);
        }
    }

    #[inline]
    fn remove(&mut self, token: PendingToken) -> Option<PendingCall> {
        let slot = self.entries.get_mut(token.index as usize)?;
        if slot.as_ref()?.serial != token.serial {
            return None;
        }
        let entry = slot.take()?;
        self.free.push(token.index);
        Some(PendingCall {
            declaration: entry.declaration,
            configuration: entry.configuration?,
        })
    }
}

#[derive(Default)]
pub(crate) struct ComponentCalls {
    pending: RefCell<PendingCalls>,
}

impl ComponentCalls {
    #[inline]
    pub(crate) fn has_pending_in_current_scope(&self) -> bool {
        let pending = self.pending.borrow();
        pending
            .scopes
            .last()
            .is_some_and(|scope| scope.cursor < pending.queue.len())
    }
}

fn with_pending_calls<R>(access: impl FnOnce(&RefCell<PendingCalls>) -> R) -> R {
    with_runtime_globals(|globals| access(&globals.component_calls.pending))
}

/// A configuration handle to one registered component use.
pub struct ComponentCall<P: Prop> {
    session: RuntimeSessionId,
    id: PendingToken,
    marker: PhantomData<fn(P)>,
}

impl<P: Prop> Copy for ComponentCall<P> {}

impl<P: Prop> Clone for ComponentCall<P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Prop> ComponentCall<P> {
    fn owning_session(&self) -> RuntimeSession {
        let session = RuntimeSession::current();
        assert_eq!(
            session.as_ref().map(RuntimeSession::identity),
            Some(self.session),
            "component handle belongs to a different runtime session"
        );
        session.expect("validated component session")
    }
    /// Set a property while this call is pending.
    #[track_caller]
    pub fn configure<F>(&self, property: &'static str, update: F)
    where
        F: FnOnce(&mut P),
    {
        let session = self.owning_session();
        let mut guard = ConfigurationGuard::<P>::begin(
            &session.runtime_globals().component_calls.pending,
            self.id,
        );
        let configuration = guard.configuration.as_mut().expect("active configuration");
        if let Some(updates) = configuration.updates.as_mut() {
            updates.retain(|entry| entry.0 != property);
        }
        let props = match guard.props.as_mut().expect("active configuration") {
            ComponentProps::Owned(props) => props,
            ComponentProps::Shared(_) => unreachable!("pending props are uniquely owned"),
        };
        update(props);
    }

    /// Assign a generated value property without detaching its pending call.
    /// The update must only move the previous value out; it is dropped after
    /// the pending registry borrow ends. Reentrant updates use `configure`.
    #[doc(hidden)]
    #[track_caller]
    pub fn configure_value<T>(&self, property: &'static str, update: impl FnOnce(&mut P) -> T) {
        enum Outcome<T> {
            Updated(T),
            NeedsConfigure,
        }
        let mut update = Some(update);
        let outcome = with_current_session_state(|session| {
            assert_eq!(
                session.identity(),
                self.session,
                "component handle belongs to a different runtime session"
            );
            let calls = &session.runtime_globals().component_calls.pending;
            let mut pending = calls.borrow_mut();
            let PendingCalls { entries, props, .. } = &mut *pending;
            let configuration = pending_configuration(entries, self.id);
            if let Some(updates) = configuration.updates.as_deref()
                && !updates.is_empty()
                && updates.iter().any(|entry| entry.0 == property)
            {
                return Outcome::NeedsConfigure;
            }
            Outcome::Updated((update.take().expect("update"))(
                props
                    .slab_at::<P>(configuration.props.slab_index)
                    .get_mut(configuration.props.index),
            ))
        });
        match outcome {
            Outcome::Updated(previous) => drop(previous),
            Outcome::NeedsConfigure => {
                let mut previous = None;
                let update = update.take().expect("update");
                self.configure(property, |props| previous = Some(update(props)));
                drop(previous);
            }
        }
    }

    /// Materialize a property in this call's declaration scope before execution.
    #[track_caller]
    pub fn configure_deferred<F>(&self, property: &'static str, update: F)
    where
        F: FnOnce(&mut P) + 'static,
    {
        self.store(property, false, update);
    }

    /// Append one configuration operation to a property collection.
    #[track_caller]
    pub fn append<F>(&self, property: &'static str, update: F)
    where
        F: FnOnce(&mut P) + 'static,
    {
        self.store(property, true, update);
    }

    #[track_caller]
    fn store<F>(&self, property: &'static str, append: bool, update: F)
    where
        F: FnOnce(&mut P) + 'static,
    {
        // `SmallBox` cannot call `dyn FnOnce` by value; each update runs once.
        let mut update = Some(update);
        let update: PropUpdate = smallbox!(move |props: &mut dyn Any| {
            (update.take().expect("property update runs once"))(
                props
                    .downcast_mut::<P>()
                    .expect("registered component props type"),
            );
        });
        let previous = with_current_session_state(|session| {
            assert_eq!(
                session.identity(),
                self.session,
                "component handle belongs to a different runtime session"
            );
            store_update_inner(
                &session.runtime_globals().component_calls.pending,
                self.id,
                property,
                append,
                update,
            )
        });
        drop(previous);
    }

    #[allow(dead_code)]
    pub(crate) fn execute_now(self) {
        let session = self.owning_session();
        let calls = &session.runtime_globals().component_calls.pending;
        loop {
            let id = take_and_execute_next(&session, calls)
                .expect("render-slot call must belong to the active fragment");
            if id == self.id {
                break;
            }
        }
    }
}

#[track_caller]
fn store_update_inner(
    calls: &RefCell<PendingCalls>,
    id: PendingToken,
    property: &'static str,
    append: bool,
    update: PropUpdate,
) -> Vec<(&'static str, usize, PropUpdate)> {
    let mut calls = calls.borrow_mut();
    let PendingCalls {
        entries,
        updates_pool,
        ..
    } = &mut *calls;
    let configuration = pending_configuration(entries, id);
    let updates = configuration.updates.get_or_insert_with(|| {
        updates_pool
            .pop()
            .unwrap_or_else(|| Box::new(SmallVec::new()))
    });
    if append {
        let occurrence = updates.iter().filter(|entry| entry.0 == property).count();
        updates.push((property, occurrence, update));
        Vec::new()
    } else {
        let mut previous = Vec::new();
        let mut index = 0;
        while index < updates.len() {
            if updates[index].0 == property {
                previous.push(updates.remove(index));
            } else {
                index += 1;
            }
        }
        updates.push((property, 0, update));
        previous
    }
}

// Detach the configuration and props so the update can register more calls.
struct ConfigurationGuard<'a, P: Prop> {
    calls: &'a RefCell<PendingCalls>,
    id: PendingToken,
    epoch: u64,
    configuration: Option<PendingConfiguration>,
    props: Option<ComponentProps<P>>,
}

impl<'a, P: Prop> ConfigurationGuard<'a, P> {
    #[track_caller]
    fn begin(calls: &'a RefCell<PendingCalls>, id: PendingToken) -> Self {
        let mut pending = calls.borrow_mut();
        let PendingCalls {
            entries,
            props,
            epoch,
            ..
        } = &mut *pending;
        let configuration = pending_entry(entries, id)
            .and_then(|entry| entry.configuration.take())
            .unwrap_or_else(|| panic!("component call {} is no longer Pending", id.serial));
        let props = props
            .slab_at::<P>(configuration.props.slab_index)
            .lend(configuration.props.index);
        Self {
            calls,
            id,
            epoch: *epoch,
            configuration: Some(configuration),
            props: Some(props),
        }
    }
}

impl<P: Prop> Drop for ConfigurationGuard<'_, P> {
    fn drop(&mut self) {
        let mut pending = self.calls.borrow_mut();
        let PendingCalls {
            entries,
            props,
            epoch,
            ..
        } = &mut *pending;
        let configuration = self.configuration.take().expect("active configuration");
        let slab_index = configuration.props.slab_index;
        let index = configuration.props.index;
        if let Some(entry) = pending_entry(entries, self.id) {
            entry.configuration = Some(configuration);
            props
                .slab_at::<P>(slab_index)
                .restore(index, self.props.take().expect("active configuration"));
        } else if *epoch == self.epoch {
            // The call was committed or abandoned while detached.
            props.slab_at::<P>(slab_index).release(index);
        }
        drop(pending);
    }
}

/// Register a component use in the active build fragment.
#[track_caller]
pub fn register_component_call<P: Prop>(
    name: &'static str,
    component_type_id: u64,
    props: P,
) -> ComponentCall<P> {
    with_current_session_state(|session| {
        let globals = session.runtime_globals();
        let mut pending = globals.component_calls.pending.borrow_mut();
        let (slab_index, index) = pending.props.insert(props);
        let id = pending.declare_and_push(
            session.execution_context(),
            globals,
            name,
            component_type_id,
            PropsSlot {
                slab_index,
                index,
                vtable: P::VTABLE,
            },
        );
        ComponentCall {
            session: session.identity(),
            id,
            marker: PhantomData,
        }
    })
}

/// Register a component use with default-initialized props in the active build fragment.
#[doc(hidden)]
#[track_caller]
pub fn register_component_call_default<P: Prop + Default>(
    name: &'static str,
    component_type_id: u64,
) -> ComponentCall<P> {
    with_current_session_state(|session| {
        let globals = session.runtime_globals();
        let mut pending = globals.component_calls.pending.borrow_mut();
        let (slab_index, index) = pending.props.insert_default::<P>();
        let id = pending.declare_and_push(
            session.execution_context(),
            globals,
            name,
            component_type_id,
            PropsSlot {
                slab_index,
                index,
                vtable: P::VTABLE,
            },
        );
        ComponentCall {
            session: session.identity(),
            id,
            marker: PhantomData,
        }
    })
}

struct ScopeGuard {
    root_order_frame: bool,
    defused: bool,
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        if self.defused {
            return;
        }
        let abandoned = with_current_session_state(|session| {
            let mut calls = session
                .runtime_globals()
                .component_calls
                .pending
                .borrow_mut();
            let scope = calls.scopes.pop().expect("balanced build fragments");
            let abandoned = if scope.cursor < calls.queue.len() {
                let mut list = Vec::with_capacity(calls.queue.len() - scope.cursor);
                for idx in scope.cursor..calls.queue.len() {
                    let token = calls.queue[idx];
                    if let Some(call) = calls.remove(token) {
                        list.push(call);
                    }
                }
                list
            } else {
                Vec::new()
            };
            calls.queue.truncate(scope.start);
            drop(calls);
            if self.root_order_frame {
                session
                    .execution_context()
                    .borrow_mut()
                    .order_frame_stack
                    .pop();
            }
            abandoned
        });
        if !abandoned.is_empty() {
            abandoned.into_iter().for_each(PendingCall::discard);
        }
    }
}

/// Build a fragment and expand all uses registered by that fragment.
pub fn with_pending_scope<R>(build: impl FnOnce() -> R) -> R {
    let mut guard = begin_pending_scope();
    let result = build();
    // Fast path for leaf scopes (zero pending child calls): pop scope in a
    // single TLS + RefCell borrow without touching `commit_pending` or Drop.
    let done = with_current_session_state(|session| {
        let mut calls = session
            .runtime_globals()
            .component_calls
            .pending
            .borrow_mut();
        let is_empty = calls
            .scopes
            .last()
            .is_some_and(|scope| scope.cursor >= calls.queue.len());
        if !is_empty {
            return false;
        }
        let scope = calls.scopes.pop().expect("balanced build fragments");
        calls.queue.truncate(scope.start);
        drop(calls);
        if guard.root_order_frame {
            session
                .execution_context()
                .borrow_mut()
                .order_frame_stack
                .pop();
        }
        true
    });
    if done {
        guard.defused = true;
    } else {
        let session = RuntimeSession::current().expect("a runtime session must be active");
        let calls = &session.runtime_globals().component_calls.pending;
        while take_and_execute_next_or_pop_scope(&session, calls) {}
        if guard.root_order_frame {
            session
                .execution_context()
                .borrow_mut()
                .order_frame_stack
                .pop();
        }
        guard.defused = true;
    }
    result
}

fn begin_pending_scope() -> ScopeGuard {
    let root_order_frame = with_current_session_state(|session| {
        let mut calls = session
            .runtime_globals()
            .component_calls
            .pending
            .borrow_mut();
        let root_order_frame = if calls.scopes.is_empty() {
            let mut context = session.execution_context().borrow_mut();
            if context.order_frame_stack.is_empty() {
                context.order_frame_stack.push(OrderFrame::default());
                true
            } else {
                false
            }
        } else {
            false
        };
        let start = calls.queue.len();
        calls.scopes.push(PendingScope {
            start,
            cursor: start,
            base_context: None,
        });
        root_order_frame
    });
    ScopeGuard {
        root_order_frame,
        defused: false,
    }
}

pub(crate) fn commit_pending() {
    if !with_current_session_state(|session| {
        session
            .runtime_globals()
            .component_calls
            .has_pending_in_current_scope()
    }) {
        return;
    }
    let session = RuntimeSession::current().expect("a runtime session must be active");
    let calls = &session.runtime_globals().component_calls.pending;
    while take_and_execute_next(&session, calls).is_some() {}
}

#[track_caller]
pub(crate) fn commit_pending_for_render_slot() {
    let has_pending = with_current_session_state(|session| {
        {
            let context = session.execution_context().borrow();
            ensure_build_phase_at(context.phase_stack.last().copied());
        }
        let pending = session.runtime_globals().component_calls.pending.borrow();
        let scope = pending
            .scopes
            .last()
            .expect("component declarations require an active build fragment");
        scope.cursor < pending.queue.len()
    });
    if has_pending {
        let session = RuntimeSession::current().expect("a runtime session must be active");
        let calls = &session.runtime_globals().component_calls.pending;
        while take_and_execute_next(&session, calls).is_some() {}
    }
}

#[inline]
fn scope_base_context_addr(pending: &PendingCalls, call: &PendingCall) -> Option<usize> {
    if call.declaration.context.is_none() {
        pending
            .scopes
            .last()
            .expect("active build fragment")
            .base_context
            .as_ref()
            .map(ContextMap::ptr_addr)
    } else {
        None
    }
}

fn take_and_execute_next(
    session: &RuntimeSession,
    calls: &RefCell<PendingCalls>,
) -> Option<PendingToken> {
    let mut pending = calls.borrow_mut();
    let queue_len = pending.queue.len();
    let scope = pending.scopes.last_mut().expect("active build fragment");
    if scope.cursor >= queue_len {
        return None;
    }
    let idx = scope.cursor;
    scope.cursor = idx + 1;
    let id = pending.queue[idx];
    if let Some(call) = pending.remove(id) {
        let scope_ctx_addr = scope_base_context_addr(&pending, &call);
        call.execute(session, pending, scope_ctx_addr);
    }
    Some(id)
}

fn take_and_execute_next_or_pop_scope(
    session: &RuntimeSession,
    calls: &RefCell<PendingCalls>,
) -> bool {
    let mut pending = calls.borrow_mut();
    let queue_len = pending.queue.len();
    let scope = pending.scopes.last_mut().expect("active build fragment");
    if scope.cursor >= queue_len {
        let scope = pending.scopes.pop().expect("balanced build fragments");
        pending.queue.truncate(scope.start);
        return false;
    }
    let idx = scope.cursor;
    scope.cursor = idx + 1;
    let id = pending.queue[idx];
    if let Some(call) = pending.remove(id) {
        let scope_ctx_addr = scope_base_context_addr(&pending, &call);
        call.execute(session, pending, scope_ctx_addr);
    }
    true
}

struct ParentQueueGuard<'a> {
    session: &'a RuntimeSession,
    queue: Option<Vec<NodeId>>,
}

impl Drop for ParentQueueGuard<'_> {
    fn drop(&mut self) {
        if let Some(queue) = self.queue.take() {
            self.session
                .runtime_globals()
                .with_runtime_mut(|runtime| runtime.component_tree.restore_build_queue(queue));
        }
    }
}

struct CallScopeGuard<'a> {
    session: &'a RuntimeSession,
    node_stack: Option<Vec<NodeId>>,
    group_path: GroupPath,
    key_override: Option<u64>,
    logic_id_override: Option<u64>,
    context_map: Option<ContextMap>,
    prop_stacks_pushed: bool,
}

impl Drop for CallScopeGuard<'_> {
    fn drop(&mut self) {
        let mut exec_ctx = self.session.execution_context().borrow_mut();
        if self.prop_stacks_pushed {
            exec_ctx.instance_logic_id_stack.pop();
            exec_ctx.current_component_instance_stack.pop();
            exec_ctx.order_frame_stack.pop();
        }
        if let Some(node_stack) = self.node_stack.take() {
            exec_ctx.node_context_stack = node_stack;
        }
        exec_ctx.group_path = self.group_path;
        exec_ctx.instance_key_override = self.key_override;
        exec_ctx.next_node_instance_logic_id_override = self.logic_id_override;
        if let Some(previous_map) = self.context_map.take() {
            exec_ctx.context_map = previous_map;
        }
    }
}

fn execute_call(
    session: &RuntimeSession,
    declaration: &mut PendingDeclaration,
    scope_ctx_addr: Option<usize>,
    mut updates: Option<Box<PropUpdates>>,
    props: &mut dyn PendingProps,
) {
    let name = declaration.name;
    #[cfg(feature = "profiling")]
    let callsite = declaration.callsite;
    let parent = declaration.parent;
    let execution_parent = declaration.execution_parent;
    let identity = declaration.identity;
    let prop_owner = declaration.prop_owner;
    let creator = declaration.creator;
    let group_path = declaration.group_path;
    let key_override = declaration.key_override;
    let context = declaration.context.take();
    let globals = session.runtime_globals();
    let _parent_queue_guard = ParentQueueGuard {
        session,
        queue: if globals.current_build_parent.get() == parent {
            None
        } else {
            globals.with_runtime_mut(|runtime| runtime.component_tree.replace_build_parent(parent))
        },
    };
    let first_prop_group_path =
        updates
            .as_deref()
            .and_then(|u| u.first())
            .map(|(property, occurrence, _)| {
                let mut hasher = FxHasher::default();
                (identity, name, property, occurrence).hash(&mut hasher);
                GroupPath::default().extend(hasher.finish())
            });
    let mut scope_guard = {
        let mut exec_ctx = session.execution_context().borrow_mut();
        let node_stack = if exec_ctx.node_context_stack.last().copied() == execution_parent {
            None
        } else {
            Some(std::mem::replace(
                &mut exec_ctx.node_context_stack,
                execution_parent.into_iter().collect(),
            ))
        };
        let previous_map = if let Some(ctx) = context {
            if !exec_ctx.context_map.ptr_eq(&ctx) {
                Some(std::mem::replace(&mut exec_ctx.context_map, ctx))
            } else {
                None
            }
        } else if let Some(expected_addr) = scope_ctx_addr
            && exec_ctx.context_map.ptr_addr() != expected_addr
        {
            let ctx = globals
                .component_calls
                .pending
                .borrow()
                .scopes
                .last()
                .and_then(|scope| scope.base_context.clone());
            ctx.map(|ctx| std::mem::replace(&mut exec_ctx.context_map, ctx))
        } else {
            None
        };
        let saved_group_path = exec_ctx.group_path;
        let saved_key_override =
            std::mem::replace(&mut exec_ctx.instance_key_override, key_override);
        let saved_logic_id_override = if let Some(first_group_path) = first_prop_group_path {
            exec_ctx.instance_logic_id_stack.push(prop_owner);
            exec_ctx.current_component_instance_stack.push(creator);
            exec_ctx.order_frame_stack.push(OrderFrame::default());
            exec_ctx.group_path = first_group_path;
            exec_ctx.next_node_instance_logic_id_override
        } else {
            exec_ctx.group_path = group_path;
            exec_ctx
                .next_node_instance_logic_id_override
                .replace(identity)
        };
        CallScopeGuard {
            session,
            node_stack,
            group_path: saved_group_path,
            key_override: saved_key_override,
            logic_id_override: saved_logic_id_override,
            context_map: previous_map,
            prop_stacks_pushed: first_prop_group_path.is_some(),
        }
    };
    if first_prop_group_path.is_some()
        && let Some(mut updates) = updates.take()
    {
        for (index, (property, occurrence, mut update)) in updates.drain(..).enumerate() {
            if index > 0 {
                let mut hasher = FxHasher::default();
                (identity, name, property, occurrence).hash(&mut hasher);
                let prop_group_path = GroupPath::default().extend(hasher.finish());
                let mut exec_ctx = session.execution_context().borrow_mut();
                exec_ctx
                    .order_frame_stack
                    .last_mut()
                    .expect("prop order frame")
                    .reset();
                exec_ctx.group_path = prop_group_path;
                exec_ctx.instance_key_override = key_override;
            }
            update(props.as_any_mut());
        }
        session
            .runtime_globals()
            .component_calls
            .pending
            .borrow_mut()
            .recycle_updates(updates);
        {
            let mut exec_ctx = session.execution_context().borrow_mut();
            exec_ctx.instance_logic_id_stack.pop();
            exec_ctx.current_component_instance_stack.pop();
            exec_ctx.order_frame_stack.pop();
            scope_guard.prop_stacks_pushed = false;
            exec_ctx.group_path = group_path;
            exec_ctx.instance_key_override = key_override;
            exec_ctx.next_node_instance_logic_id_override = Some(identity);
        }
    }
    #[cfg(feature = "profiling")]
    let _callsite = crate::profiler::enter_component_callsite(callsite);
    props.run();
}

pub(crate) fn reset_pending_calls() {
    let removed = with_pending_calls(|calls| {
        let mut calls = calls.borrow_mut();
        calls.queue.clear();
        for scope in &mut calls.scopes {
            scope.start = 0;
            scope.cursor = 0;
            scope.base_context = None;
        }
        calls.free.clear();
        calls.epoch = calls.epoch.wrapping_add(1);
        (
            std::mem::take(&mut calls.entries),
            std::mem::take(&mut calls.props),
        )
    });
    drop(removed);
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use crate::{
        RenderSlot,
        execution_context::reset_execution_context,
        prop::{ComponentProps, Prop},
        runtime::{GroupGuard, RuntimePhase, push_phase, reset_slots},
    };

    use super::{ComponentCall, register_component_call, with_pending_scope};

    #[derive(Clone)]
    struct Props {
        value: u32,
        slot: Option<RenderSlot>,
        recorder: Recorder,
    }

    impl Prop for Props {
        fn prop_eq(&self, other: &Self) -> bool {
            self.value == other.value && self.slot == other.slot
        }

        fn run_component(props: ComponentProps<Self>) {
            props
                .recorder
                .observed
                .with_mut(|values| values.push((props.value, props.slot)));
        }
    }

    #[derive(Clone, Default)]
    struct Recorder {
        observed: crate::testing::TestProbe<Vec<(u32, Option<RenderSlot>)>>,
    }

    impl Recorder {
        fn declare(&self, value: u32) -> ComponentCall<Props> {
            register_component_call(
                "probe",
                123,
                Props {
                    value,
                    slot: None,
                    recorder: self.clone(),
                },
            )
        }

        fn build<R>(&self, body: impl FnOnce() -> R) -> R {
            reset_execution_context();
            self.observed.with_mut(Vec::clear);
            let _phase = push_phase(RuntimePhase::Build);
            with_pending_scope(body)
        }

        fn values(&self) -> Vec<u32> {
            self.observed
                .with(|values| values.iter().map(|(value, _)| *value).collect())
        }
    }

    #[test]
    fn registered_uses_survive_handle_disposal_and_execute_in_declaration_order() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorder = Recorder::default();
        struct OwnedHandle(ComponentCall<Props>);
        recorder.build(|| {
            let first = OwnedHandle(recorder.declare(1));
            let second = recorder.declare(2);
            {
                let _group = GroupGuard::new(17);
                second.configure("value", |props| props.value = 20);
                first.0.configure("value", |props| props.value = 10);
            }
            drop(first);
            std::mem::forget(OwnedHandle(recorder.declare(3)));
            assert!(recorder.values().is_empty());
        });
        assert_eq!(recorder.values(), [10, 20, 3]);
    }

    #[test]
    fn only_the_final_property_configuration_is_materialized() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorder = Recorder::default();
        recorder.build(|| {
            let call = recorder.declare(1);
            call.configure_deferred("value", |_| panic!("superseded configuration executed"));
            call.configure_deferred("value", |props| props.value = 9);
        });
        assert_eq!(recorder.values(), [9]);
    }

    #[test]
    fn direct_value_assignment_supersedes_a_deferred_property_update() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorder = Recorder::default();
        recorder.build(|| {
            let call = recorder.declare(1);
            call.configure_deferred("value", |_| panic!("superseded update ran"));
            call.configure_value("value", |props| std::mem::replace(&mut props.value, 9));
        });
        assert_eq!(recorder.values(), [9]);
    }

    #[test]
    fn generated_value_assignment_drops_replaced_props_after_registry_borrow() {
        #[derive(Clone)]
        struct Value(Recorder, u32);
        impl Drop for Value {
            fn drop(&mut self) {
                if self.1 == 1 {
                    self.0.declare(2);
                }
            }
        }
        #[derive(Clone)]
        struct ValueProps(Option<Value>);
        impl Prop for ValueProps {
            fn prop_eq(&self, _other: &Self) -> bool {
                true
            }
            fn run_component(_: ComponentProps<Self>) {}
        }
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorder = Recorder::default();
        recorder.build(|| {
            let call = register_component_call("drop_probe", 345, ValueProps(None));
            call.configure_value("value", |props| {
                std::mem::replace(&mut props.0, Some(Value(recorder.clone(), 1)))
            });
            call.configure_value("value", |props| {
                std::mem::replace(&mut props.0, Some(Value(recorder.clone(), 0)))
            });
        });
        assert_eq!(recorder.values(), [2]);
    }

    #[test]
    fn stale_handles_cannot_configure_a_new_registered_use() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorder = Recorder::default();
        let stale = recorder.build(|| recorder.declare(1));
        recorder.build(|| {
            recorder.declare(2);
            let error = catch_unwind(AssertUnwindSafe(|| {
                stale.configure("value", |props| props.value = 99);
            }))
            .expect_err("a committed handle must fail");
            let message = error
                .downcast_ref::<String>()
                .expect("call status diagnostic");
            assert!(message.contains("is no longer Pending"));
        });
        assert_eq!(recorder.values(), [2]);
    }

    #[test]
    fn property_slot_identity_is_independent_of_configuration_groups_and_order() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorder = Recorder::default();
        reset_slots();
        let configure = |call: ComponentCall<Props>| {
            call.configure_deferred("slot", |props| props.slot = Some(RenderSlot::new(|| {})));
        };
        recorder.build(|| {
            let first = recorder.declare(1);
            let second = recorder.declare(2);
            configure(first);
            configure(second);
        });
        let first = recorder.observed.get();
        recorder.build(|| {
            let a = recorder.declare(1);
            let b = recorder.declare(2);
            let _group = GroupGuard::new(81);
            configure(b);
            configure(a);
        });
        recorder.observed.with(|observed| {
            let [(_, first_slot), (_, second_slot)] = first.as_slice() else {
                panic!("expected two recorded calls");
            };
            let [(_, observed_first), (_, observed_second)] = observed.as_slice() else {
                panic!("expected two replayed calls");
            };
            assert!(first_slot == observed_first);
            assert!(second_slot == observed_second);
            assert!(observed_first != observed_second);
        });
    }

    #[test]
    fn aborted_fragments_discard_their_pending_uses() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorder = Recorder::default();
        recorder.build(|| {
            let mut abandoned = None;
            let error = catch_unwind(AssertUnwindSafe(|| {
                with_pending_scope(|| {
                    abandoned = Some(recorder.declare(99));
                    panic!("abort fragment");
                });
            }));
            assert!(error.is_err());
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    abandoned
                        .expect("test fixture provides abandoned")
                        .configure("value", |props| props.value = 99);
                }))
                .is_err()
            );
            recorder.declare(7);
        });
        assert_eq!(recorder.values(), [7]);
    }

    #[test]
    fn runtime_reset_invalidates_pending_handles_without_reusing_their_tokens() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorder = Recorder::default();
        recorder.build(|| {
            let stale = recorder.declare(1);
            stale.configure("value", |props| {
                reset_slots();
                recorder.declare(2);
                props.value = 99;
            });
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    stale.configure("value", |props| props.value = 99);
                }))
                .is_err()
            );
        });
        assert_eq!(recorder.values(), [2]);
    }

    #[test]
    fn configuration_can_register_more_calls_without_borrowing_the_pending_registry() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorder = Recorder::default();
        recorder.build(|| {
            let first = recorder.declare(1);
            first.configure("value", |props| {
                props.value = 10;
                recorder.declare(2);
            });
        });
        assert_eq!(recorder.values(), [10, 2]);
    }

    #[test]
    fn configuration_rejects_a_handle_from_another_session_with_the_same_token() {
        let owner = crate::RuntimeSession::new();
        let other = crate::RuntimeSession::new();
        let first = Recorder::default();
        let second = Recorder::default();
        owner.run(|| {
            first.build(|| {
                let owned = first.declare(1);
                other.run(|| {
                    second.build(|| {
                        let local = second.declare(2);
                        assert!(owned.id == local.id);
                        assert!(
                            catch_unwind(AssertUnwindSafe(|| {
                                owned.configure("value", |props| props.value = 99);
                            }))
                            .is_err()
                        );
                    });
                });
                owned.configure("value", |props| props.value = 10);
            });
        });
        assert_eq!(first.values(), [10]);
        assert_eq!(second.values(), [2]);
    }

    #[test]
    fn superseded_configuration_captures_drop_outside_the_pending_registry_borrow() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorder = Recorder::default();
        struct RegisterOnDrop(Recorder);

        impl Drop for RegisterOnDrop {
            fn drop(&mut self) {
                self.0.declare(2);
            }
        }

        recorder.build(|| {
            let first = recorder.declare(1);
            let capture = RegisterOnDrop(recorder.clone());
            first.configure_deferred("value", move |_| drop(capture));
            first.configure("value", |props| props.value = 10);
        });
        assert_eq!(recorder.values(), [10, 2]);
    }
}
