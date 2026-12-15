//! Modifier chains for node-local layout, drawing, focus, semantics, and other
//! node-scoped behavior.
//!
//! ## Usage
//!
//! Build reusable modifier chains that attach behavior directly to the current
//! component node.

mod attached;
mod diff;
mod storage;

use std::{
    any::{Any, TypeId},
    collections::HashMap,
    fmt,
    hash::{Hash, Hasher},
    rc::Rc,
};

use rustc_hash::FxHasher;
use smallvec::SmallVec;

pub(crate) use self::storage::clear_fragment_pool;

use self::storage::{Chain as ModifierElement, NodeRef};

pub use self::attached::{ModifierNodeContext, ModifierNodeId};

pub(crate) use self::attached::{AttachedModifierChain, flush_lifecycle};

macro_rules! modifier_lifecycle {
    () => {
        /// Called after this modifier node is attached to its component.
        fn on_attach(&self, _context: $crate::modifier::ModifierNodeContext) {}

        /// Called when compatible new inputs update this attached node.
        fn on_update(&self, _context: $crate::modifier::ModifierNodeContext) {}

        /// Called after this node is removed from its component.
        fn on_detach(&self, _context: $crate::modifier::ModifierNodeContext) {}

        /// Returns whether this modifier node overrides any lifecycle hook.
        #[doc(hidden)]
        fn has_lifecycle_hooks(&self) -> bool {
            true
        }
    };
}

pub(crate) use modifier_lifecycle;

use crate::{
    AccessibilityActionHandler, AccessibilityNode, ComputedData, Constraint, FocusGroupNode,
    FocusProperties, FocusRequester, FocusScopeNode, FocusState, FocusTraversalPolicy, ImeInput,
    KeyboardInput, MeasurementError, PointerInput, PxPosition,
    clipboard::ClipboardInputModifierNode,
    focus::{FocusDirection, FocusNode, FocusRevealRequest},
    layout::{
        LayoutInput, LayoutResult, MeasureScope, PlacementResult, PlacementScope, RenderInput,
    },
    prop::CallbackWith,
    runtime::TesseraRuntime,
    winit::window::CursorIcon,
};

/// Parent-data payloads collected from modifier nodes.
pub type ParentDataMap = HashMap<TypeId, Box<dyn Any>>;

/// Child measurement entry used by layout modifier nodes.
pub trait LayoutModifierChild {
    /// Measures the wrapped content under the given constraint.
    fn measure(&mut self, constraint: &Constraint) -> Result<ComputedData, MeasurementError>;

    /// Places the wrapped content at the provided relative position.
    fn place(&mut self, position: PxPosition);
}

/// Input passed to layout modifier nodes.
pub struct LayoutModifierInput<'a> {
    /// The original layout input for the current node.
    pub layout_input: &'a LayoutInput<'a>,
}

impl LayoutModifierInput<'_> {
    /// Calculates positions and placement bookkeeping independent of measured
    /// size.
    ///
    /// State reads invalidate placement. Size and constraint calculations must
    /// remain outside this closure.
    pub fn placement<R>(&self, calculate: impl FnOnce() -> R) -> R {
        let _phase = crate::runtime::push_phase(crate::runtime::RuntimePhase::Place);
        calculate()
    }
}

/// Draw continuation used by draw modifier nodes.
pub trait DrawModifierContent {
    /// Records the wrapped content.
    fn draw(&mut self, input: &mut RenderInput<'_>);
}

/// Draw input passed to draw modifier nodes.
pub struct DrawModifierContext<'a, 'b> {
    /// The render input for the current node.
    pub render_input: &'a mut RenderInput<'b>,
}

/// Measures a layout node's children and places them.
///
/// Pass a policy to [`crate::layout::layout`].
pub trait LayoutPolicy: Any {
    /// Measures the children and returns this node's size and placements.
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError>;

    /// Returns whether two values measure identically.
    fn measure_eq(&self, other: &Self) -> bool
    where
        Self: Sized + PartialEq,
    {
        self == other
    }

    /// Returns whether two values place identically.
    fn placement_eq(&self, other: &Self) -> bool
    where
        Self: Sized + PartialEq,
    {
        self == other
    }

    /// Returns whether measurement needs an isolated clone of this policy.
    ///
    /// Most policies are immutable configuration and should leave this false.
    /// Use [`StatefulLayoutPolicy`] when measurement intentionally mutates
    /// interior state that must not affect later build comparisons.
    #[doc(hidden)]
    fn isolate_measurement_state(&self) -> bool {
        false
    }

    /// Recomputes placements when only placement inputs changed.
    ///
    /// Returning `None` makes the node measure again instead.
    fn place(
        &self,
        _scope: &PlacementScope<'_>,
        _measured: &PlacementResult,
    ) -> Option<PlacementResult> {
        None
    }

    /// Returns whether a child changing size from `old_size` to `new_size`
    /// invalidates this node's cached measurement or child placements under
    /// `constraint`.
    ///
    /// By default, any size change invalidates the cached layout. Policies
    /// whose own size and child placements are unaffected along an axis can
    /// override this to return `false` and preserve boundary cache hits.
    fn child_size_change_invalidates(
        &self,
        _constraint: &Constraint,
        old_size: ComputedData,
        new_size: ComputedData,
    ) -> bool {
        old_size != new_size
    }
}

/// A modifier that measures and places the content it wraps.
pub trait LayoutModifier: Any {
    modifier_lifecycle!();

    /// Measures the wrapped content and returns the wrapped size.
    fn measure(
        &self,
        input: &LayoutModifierInput<'_>,
        child: &mut dyn LayoutModifierChild,
    ) -> Result<LayoutResult, MeasurementError>;

    /// Returns whether two values measure identically.
    fn measure_eq(&self, other: &Self) -> bool
    where
        Self: Sized + PartialEq,
    {
        self == other
    }

    /// Returns whether two values place identically.
    fn placement_eq(&self, other: &Self) -> bool
    where
        Self: Sized + PartialEq,
    {
        self == other
    }
}

/// Wraps a layout policy whose measurement state must persist across UI builds.
#[derive(Clone)]
pub struct StatefulLayoutPolicy<P>(pub P);

impl<P> PartialEq for StatefulLayoutPolicy<P>
where
    P: LayoutPolicy + PartialEq,
{
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<P> LayoutPolicy for StatefulLayoutPolicy<P>
where
    P: LayoutPolicy + Clone + PartialEq,
{
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        self.0.measure(scope)
    }

    fn measure_eq(&self, other: &Self) -> bool {
        self.0.measure_eq(&other.0)
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.0.placement_eq(&other.0)
    }

    fn place(
        &self,
        scope: &PlacementScope<'_>,
        measured: &PlacementResult,
    ) -> Option<PlacementResult> {
        self.0.place(scope, measured)
    }

    fn isolate_measurement_state(&self) -> bool {
        true
    }
}

/// A node-local placement modifier that transforms the current node position
/// without affecting measured size.
pub trait PlacementModifierNode: Any {
    modifier_lifecycle!();
    /// Returns the concrete modifier name used by layout inspection.
    fn diagnostic_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
    /// Returns the transformed node position relative to the parent.
    fn transform_position(&self, position: PxPosition) -> PxPosition;
}

/// A node-local draw modifier.
pub trait DrawModifierNode: Any {
    modifier_lifecycle!();
    /// Returns the concrete modifier name used by paint inspection.
    fn diagnostic_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

    /// Records drawing behavior around the wrapped content.
    ///
    /// Drawing uses the content bounds at this position in the modifier chain.
    /// For example, a background before padding includes that padding, while a
    /// background after padding covers only the inner content.
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent);
}

/// A node-local parent-data modifier.
pub trait ParentDataModifierNode: Any {
    modifier_lifecycle!();
    /// Applies parent data visible to the parent layout.
    fn apply_parent_data(&self, data: &mut ParentDataMap);

    /// Returns whether this node supplies the same layout inputs as another.
    ///
    /// The default conservatively invalidates the parent layout when the node
    /// is replaced. Override this for value-based parent data such as weights.
    fn equivalent(&self, _other: &dyn ParentDataModifierNode) -> bool {
        false
    }
}

/// A node-local build modifier.
pub trait BuildModifierNode: Any {
    modifier_lifecycle!();
    /// Applies build-time effects to the current component node.
    fn apply(&self, _runtime: &mut TesseraRuntime) {}

    /// Expands a stateful modifier at attachment time.
    ///
    /// Construct ordinary modifier data here. The context binds node state and
    /// frame subscriptions to this capability in its owning node.
    fn materialize(&self, _context: &mut ModifierBuildContext) -> Option<Modifier> {
        None
    }

    /// Returns this node's nested scroll attachment, when present.
    fn nested_scroll_connection(&self) -> Option<crate::nested_scroll::NestedScrollConnection> {
        None
    }
}

/// Node-owned services available while attaching a stateful modifier.
///
/// State lives with the node and capability; inserting unrelated modifiers does
/// not reset it.
pub struct ModifierBuildContext {
    instance: u64,
    path: Vec<u64>,
    state_positions: SmallVec<[(TypeId, usize); 4]>,
}

fn next_type_position(positions: &mut SmallVec<[(TypeId, usize); 4]>, id: TypeId) -> usize {
    if let Some((_, next)) = positions.iter_mut().find(|(kind, _)| *kind == id) {
        let position = *next;
        *next = next.checked_add(1).expect("modifier position exhausted");
        position
    } else {
        positions.push((id, 1));
        0
    }
}

fn modifier_type_key(id: TypeId) -> u64 {
    let mut hasher = FxHasher::default();
    id.hash(&mut hasher);
    hasher.finish()
}

impl ModifierBuildContext {
    /// Gets persistent state by value type and occurrence within this capability.
    ///
    /// Calls of a different value type do not shift existing state. Multiple
    /// values of the same type follow their declaration order.
    pub fn state<T: 'static>(&mut self, init: impl FnOnce() -> T) -> crate::State<T> {
        let ordinal = next_type_position(&mut self.state_positions, TypeId::of::<T>());
        crate::runtime::modifier_state(self.instance, &self.path, ordinal, init)
    }

    /// Runs `future` on the UI session while this capability stays attached.
    ///
    /// A running task keeps running when the capability attaches again; a
    /// finished task is replaced by `future`. Detaching cancels the task.
    pub fn launch(&mut self, future: impl std::future::Future<Output = ()> + 'static) {
        let task = self.state(|| None::<crate::Task>);
        if task.with(|task| task.as_ref().is_none_or(crate::Task::is_finished)) {
            let previous =
                task.with_mut(|task| task.replace(crate::async_dispatch::spawn_local(future)));
            drop(previous);
        }
    }

    /// Gets the nearest nested scroll connection above the attached node.
    pub fn nested_scroll_parent(&self) -> Option<crate::nested_scroll::NestedScrollConnection> {
        crate::nested_scroll::NestedScrollConnection::nearest()
    }
}

/// A node-local semantics modifier.
pub trait SemanticsModifierNode: Any {
    modifier_lifecycle!();
    /// Applies accessibility metadata and optional action handling.
    fn apply(
        &self,
        accessibility: &mut AccessibilityNode,
        action_handler: &mut Option<AccessibilityActionHandler>,
    );
}

/// A node-local pointer input modifier.
pub trait PointerInputModifierNode: Any {
    modifier_lifecycle!();
    /// Returns whether this node receives changes already consumed by another
    /// handler in the same dispatch pass.
    fn receives_consumed(&self) -> bool {
        false
    }
    /// Handles pointer input for the current node.
    fn on_pointer_input(&self, input: PointerInput<'_>);
}

/// A node-local hover cursor modifier.
pub trait CursorModifierNode: Any {
    modifier_lifecycle!();
    /// Returns the cursor icon that should be used when the pointer hovers this
    /// node.
    fn cursor_icon(&self) -> CursorIcon;
}

/// A node-local keyboard input modifier.
pub trait KeyboardInputModifierNode: Any {
    modifier_lifecycle!();
    /// Handles keyboard input for the current node.
    fn on_keyboard_input(&self, input: KeyboardInput<'_>);
}

/// A node-local IME input modifier.
pub trait ImeInputModifierNode: Any {
    modifier_lifecycle!();
    /// Handles IME input for the current node.
    fn on_ime_input(&self, input: ImeInput<'_>);
}

/// Low-level modifier primitive API for framework crates that build semantic
/// modifier extensions.
///
/// This trait is intended for crates such as `tessera-foundation` and
/// `tessera-components` that implement higher-level `Modifier` extensions. Most
/// application code should prefer those semantic extensions instead of calling
/// these methods directly.
pub trait ModifierCapabilityExt {
    /// Appends a layout modifier node to the current modifier chain.
    fn push_layout<N>(self, node: N) -> Self
    where
        N: LayoutModifier + PartialEq;

    /// Appends a placement modifier node to the current modifier chain.
    fn push_placement<N>(self, node: N) -> Self
    where
        N: PlacementModifierNode + PartialEq;

    /// Appends a draw modifier node to the current modifier chain.
    fn push_draw<N>(self, node: N) -> Self
    where
        N: DrawModifierNode + PartialEq;

    /// Appends a parent-data modifier node to the current modifier chain.
    fn push_parent_data<N>(self, node: N) -> Self
    where
        N: ParentDataModifierNode;

    /// Appends a build modifier node to the current modifier chain.
    fn push_build<N>(self, node: N) -> Self
    where
        N: BuildModifierNode;

    /// Appends a semantics modifier node to the current modifier chain.
    fn push_semantics<N>(self, node: N) -> Self
    where
        N: SemanticsModifierNode;

    /// Appends a preview pointer-input modifier node to the current modifier
    /// chain.
    fn push_pointer_preview_input<N>(self, node: N) -> Self
    where
        N: PointerInputModifierNode;

    /// Appends a pointer-input modifier node to the current modifier chain.
    fn push_pointer_input<N>(self, node: N) -> Self
    where
        N: PointerInputModifierNode;

    /// Appends a final pointer-input modifier node to the current modifier
    /// chain.
    fn push_pointer_final_input<N>(self, node: N) -> Self
    where
        N: PointerInputModifierNode;

    /// Appends a preview keyboard-input modifier node to the current modifier
    /// chain.
    fn push_keyboard_preview_input<N>(self, node: N) -> Self
    where
        N: KeyboardInputModifierNode;

    /// Appends a keyboard-input modifier node to the current modifier chain.
    fn push_keyboard_input<N>(self, node: N) -> Self
    where
        N: KeyboardInputModifierNode;

    /// Appends a clipboard-input modifier for focused content.
    fn push_clipboard_input<N>(self, node: N) -> Self
    where
        N: ClipboardInputModifierNode;

    /// Appends a preview IME-input modifier node to the current modifier chain.
    fn push_ime_preview_input<N>(self, node: N) -> Self
    where
        N: ImeInputModifierNode;

    /// Appends an IME-input modifier node to the current modifier chain.
    fn push_ime_input<N>(self, node: N) -> Self
    where
        N: ImeInputModifierNode;
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum FocusModifierRegistration {
    Target(Option<FocusNode>),
    Scope(Option<FocusScopeNode>),
    Group(Option<FocusGroupNode>),
    Restorer {
        scope: Option<FocusScopeNode>,
        fallback: Option<FocusRequester>,
    },
}

#[derive(Clone, PartialEq, Eq)]
enum FocusModifierOp {
    Requester(FocusRequester),
    Registration(FocusModifierRegistration),
    Properties(Rc<FocusProperties>),
    PreferredTabStop(bool),
    TraversalPolicy(FocusTraversalPolicy),
    ChangedHandler(CallbackWith<FocusState>),
    EventHandler(CallbackWith<FocusState>),
    BeyondBoundsHandler(CallbackWith<FocusDirection, bool>),
    RevealHandler(CallbackWith<FocusRevealRequest, bool>),
}

pub(crate) trait ErasedLayoutModifierNode: 'static {
    fn node(&self) -> &dyn LayoutModifier;

    fn concrete_type_id(&self) -> TypeId;

    fn eq_erased(&self, other: &dyn ErasedLayoutModifierNode) -> bool;

    fn measure_eq_erased(&self, other: &dyn ErasedLayoutModifierNode) -> bool;

    fn placement_eq_erased(&self, other: &dyn ErasedLayoutModifierNode) -> bool;
}

pub(crate) trait ErasedPlacementModifierNode: 'static {
    fn node(&self) -> &dyn PlacementModifierNode;

    fn concrete_type_id(&self) -> TypeId;

    fn eq_erased(&self, other: &dyn ErasedPlacementModifierNode) -> bool;
}

pub(crate) trait ErasedDrawModifierNode: 'static {
    fn node(&self) -> &dyn DrawModifierNode;

    fn concrete_type_id(&self) -> TypeId;

    fn eq_erased(&self, other: &dyn ErasedDrawModifierNode) -> bool;
}

struct ComparableLayoutModifierNode<N>
where
    N: LayoutModifier + PartialEq,
{
    node: N,
}

impl<N> ErasedLayoutModifierNode for ComparableLayoutModifierNode<N>
where
    N: LayoutModifier + PartialEq,
{
    fn node(&self) -> &dyn LayoutModifier {
        &self.node
    }

    #[inline]
    fn concrete_type_id(&self) -> TypeId {
        TypeId::of::<Self>()
    }

    fn eq_erased(&self, other: &dyn ErasedLayoutModifierNode) -> bool {
        if other.concrete_type_id() != TypeId::of::<Self>() {
            return false;
        }
        // SAFETY: verified concrete type matches `Self`.
        let other = unsafe { &*(other as *const dyn ErasedLayoutModifierNode as *const Self) };
        self.node == other.node
    }

    fn measure_eq_erased(&self, other: &dyn ErasedLayoutModifierNode) -> bool {
        if other.concrete_type_id() != TypeId::of::<Self>() {
            return false;
        }
        // SAFETY: verified concrete type matches `Self`.
        let other = unsafe { &*(other as *const dyn ErasedLayoutModifierNode as *const Self) };
        self.node.measure_eq(&other.node)
    }

    fn placement_eq_erased(&self, other: &dyn ErasedLayoutModifierNode) -> bool {
        if other.concrete_type_id() != TypeId::of::<Self>() {
            return false;
        }
        // SAFETY: verified concrete type matches `Self`.
        let other = unsafe { &*(other as *const dyn ErasedLayoutModifierNode as *const Self) };
        self.node.placement_eq(&other.node)
    }
}

struct ComparablePlacementModifierNode<N>
where
    N: PlacementModifierNode + PartialEq,
{
    node: N,
}

impl<N> ErasedPlacementModifierNode for ComparablePlacementModifierNode<N>
where
    N: PlacementModifierNode + PartialEq,
{
    fn node(&self) -> &dyn PlacementModifierNode {
        &self.node
    }

    #[inline]
    fn concrete_type_id(&self) -> TypeId {
        TypeId::of::<Self>()
    }

    fn eq_erased(&self, other: &dyn ErasedPlacementModifierNode) -> bool {
        if other.concrete_type_id() != TypeId::of::<Self>() {
            return false;
        }
        // SAFETY: verified concrete type matches `Self`.
        let other = unsafe { &*(other as *const dyn ErasedPlacementModifierNode as *const Self) };
        self.node == other.node
    }
}

struct ComparableDrawModifierNode<N>
where
    N: DrawModifierNode + PartialEq,
{
    node: N,
}

impl<N> ErasedDrawModifierNode for ComparableDrawModifierNode<N>
where
    N: DrawModifierNode + PartialEq,
{
    fn node(&self) -> &dyn DrawModifierNode {
        &self.node
    }

    #[inline]
    fn concrete_type_id(&self) -> TypeId {
        TypeId::of::<Self>()
    }

    fn eq_erased(&self, other: &dyn ErasedDrawModifierNode) -> bool {
        if other.concrete_type_id() != TypeId::of::<Self>() {
            return false;
        }
        // SAFETY: verified concrete type matches `Self`.
        let other = unsafe { &*(other as *const dyn ErasedDrawModifierNode as *const Self) };
        self.node == other.node
    }
}

struct TypedNodeRef<T: ?Sized> {
    node: NodeRef<T>,
}

impl TypedNodeRef<dyn ErasedLayoutModifierNode> {
    #[inline]
    fn eq_node(&self, other: &Self) -> bool {
        NodeRef::ptr_eq(&self.node, &other.node)
            || self.node.as_ref().eq_erased(other.node.as_ref())
    }

    #[inline]
    fn measure_eq_node(&self, other: &Self) -> bool {
        NodeRef::ptr_eq(&self.node, &other.node)
            || self.node.as_ref().measure_eq_erased(other.node.as_ref())
    }

    #[inline]
    fn placement_eq_node(&self, other: &Self) -> bool {
        NodeRef::ptr_eq(&self.node, &other.node)
            || self.node.as_ref().placement_eq_erased(other.node.as_ref())
    }
}

impl TypedNodeRef<dyn ErasedPlacementModifierNode> {
    #[inline]
    fn eq_node(&self, other: &Self) -> bool {
        NodeRef::ptr_eq(&self.node, &other.node)
            || self.node.as_ref().eq_erased(other.node.as_ref())
    }
}

impl TypedNodeRef<dyn ErasedDrawModifierNode> {
    #[inline]
    fn eq_node(&self, other: &Self) -> bool {
        NodeRef::ptr_eq(&self.node, &other.node)
            || self.node.as_ref().eq_erased(other.node.as_ref())
    }
}

enum ModifierAction {
    Layout(TypedNodeRef<dyn ErasedLayoutModifierNode>),
    Placement(TypedNodeRef<dyn ErasedPlacementModifierNode>),
    Draw(TypedNodeRef<dyn ErasedDrawModifierNode>),
    ParentData(NodeRef<dyn ParentDataModifierNode>),
    Build(NodeRef<dyn BuildModifierNode>),
    BuildOwner(NodeRef<Modifier>),
    Semantics(NodeRef<dyn SemanticsModifierNode>),
    Cursor(NodeRef<dyn CursorModifierNode>),
    PointerPreviewInput(NodeRef<dyn PointerInputModifierNode>),
    PointerInput(NodeRef<dyn PointerInputModifierNode>),
    PointerFinalInput(NodeRef<dyn PointerInputModifierNode>),
    KeyboardPreviewInput(NodeRef<dyn KeyboardInputModifierNode>),
    KeyboardInput(NodeRef<dyn KeyboardInputModifierNode>),
    ClipboardInput(NodeRef<dyn ClipboardInputModifierNode>),
    ImePreviewInput(NodeRef<dyn ImeInputModifierNode>),
    ImeInput(NodeRef<dyn ImeInputModifierNode>),
    TerminalDraw(crate::layout::DrawModifierHandle),
    Focus(NodeRef<FocusModifierOp>),
    GloballyPositioned(NodeRef<crate::component_tree::GloballyPositionedHandler>),
}

impl ModifierAction {
    fn kind(&self) -> ActionKinds {
        match self {
            Self::Layout(entry) => {
                if entry.node.node().has_lifecycle_hooks() {
                    ActionKinds::LAYOUT.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::LAYOUT
                }
            }
            Self::Placement(entry) => {
                if entry.node.node().has_lifecycle_hooks() {
                    ActionKinds::PLACEMENT.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::PLACEMENT
                }
            }
            Self::Draw(entry) => {
                if entry.node.node().has_lifecycle_hooks() {
                    ActionKinds::DRAW.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::DRAW
                }
            }
            Self::ParentData(node) => {
                if node.has_lifecycle_hooks() {
                    ActionKinds::PARENT_DATA.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::PARENT_DATA
                }
            }
            Self::Build(node) => {
                if node.has_lifecycle_hooks() {
                    ActionKinds::BUILD.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::BUILD
                }
            }
            Self::Semantics(node) => {
                if node.has_lifecycle_hooks() {
                    ActionKinds::SEMANTICS.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::SEMANTICS
                }
            }
            Self::Cursor(node) => {
                if node.has_lifecycle_hooks() {
                    ActionKinds::POINTER.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::POINTER
                }
            }
            Self::PointerPreviewInput(node)
            | Self::PointerInput(node)
            | Self::PointerFinalInput(node) => {
                if node.has_lifecycle_hooks() {
                    ActionKinds::POINTER.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::POINTER
                }
            }
            Self::KeyboardPreviewInput(node) | Self::KeyboardInput(node) => {
                if node.has_lifecycle_hooks() {
                    ActionKinds::KEY_INPUT.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::KEY_INPUT
                }
            }
            Self::ImePreviewInput(node) | Self::ImeInput(node) => {
                if node.has_lifecycle_hooks() {
                    ActionKinds::KEY_INPUT.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::KEY_INPUT
                }
            }
            Self::ClipboardInput(node) => {
                if node.has_lifecycle_hooks() {
                    ActionKinds::CLIPBOARD.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::CLIPBOARD
                }
            }
            Self::Focus(_) => ActionKinds::FOCUS,
            Self::GloballyPositioned(_) => ActionKinds::POSITIONED,
            Self::BuildOwner(owner) => {
                if owner
                    .element
                    .kinds()
                    .intersects(ActionKinds::NODE_LIFECYCLE)
                {
                    ActionKinds::LIFECYCLE.union(ActionKinds::NODE_LIFECYCLE)
                } else {
                    ActionKinds::LIFECYCLE
                }
            }
            Self::TerminalDraw(draw) => {
                if draw.has_lifecycle_hooks() {
                    ActionKinds::NODE_LIFECYCLE
                } else {
                    ActionKinds::default()
                }
            }
        }
    }
}

/// Action categories present in a modifier chain, combined when chains are
/// joined so capability queries and comparisons can skip absent categories.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ActionKinds(u16);

impl ActionKinds {
    const LAYOUT: Self = Self(1);
    const PLACEMENT: Self = Self(1 << 1);
    const DRAW: Self = Self(1 << 2);
    const PARENT_DATA: Self = Self(1 << 3);
    const BUILD: Self = Self(1 << 4);
    const SEMANTICS: Self = Self(1 << 5);
    const POINTER: Self = Self(1 << 6);
    const KEY_INPUT: Self = Self(1 << 7);
    const CLIPBOARD: Self = Self(1 << 8);
    const FOCUS: Self = Self(1 << 9);
    const POSITIONED: Self = Self(1 << 10);
    const LIFECYCLE: Self = Self(1 << 11);
    const NODE_LIFECYCLE: Self = Self(1 << 12);
    const INPUT_GEOMETRY: Self = Self(Self::POINTER.0 | Self::KEY_INPUT.0);
    const ATTACH_EFFECTS: Self = Self(
        Self::BUILD.0 | Self::SEMANTICS.0 | Self::FOCUS.0 | Self::POSITIONED.0 | Self::LIFECYCLE.0,
    );
    const COMPARED: Self = Self(
        Self::LAYOUT.0 | Self::PLACEMENT.0 | Self::DRAW.0 | Self::PARENT_DATA.0 | Self::POINTER.0,
    );

    fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

#[derive(Clone, Copy)]
pub(crate) enum OrderedModifierAction<'a> {
    Layout,
    Placement(&'a dyn ErasedPlacementModifierNode),
    Draw,
    ParentData,
    Cursor(&'a dyn CursorModifierNode),
    PointerPreviewInput(&'a dyn PointerInputModifierNode),
    PointerInput(&'a dyn PointerInputModifierNode),
    PointerFinalInput(&'a dyn PointerInputModifierNode),
    KeyboardPreviewInput(&'a dyn KeyboardInputModifierNode),
    KeyboardInput(&'a dyn KeyboardInputModifierNode),
    ClipboardInput(&'a dyn ClipboardInputModifierNode),
    ImePreviewInput(&'a dyn ImeInputModifierNode),
    ImeInput(&'a dyn ImeInputModifierNode),
}

/// A persistent handle to a modifier chain.
#[derive(Clone, Default)]
pub struct Modifier {
    element: ModifierElement,
}

/// Focus-specific modifier extensions for [`Modifier`].
pub trait FocusModifierExt {
    /// Registers a focus target for this subtree.
    fn focusable(self) -> Modifier;

    /// Binds an explicit focus requester to this subtree.
    fn focus_requester(self, requester: FocusRequester) -> Modifier;

    /// Applies explicit focus properties to this subtree.
    fn focus_properties(self, properties: FocusProperties) -> Modifier;

    /// Prefers this focus target when Tab enters a group with a single Tab
    /// stop, preserving its other focus properties.
    fn preferred_tab_stop(self, preferred: bool) -> Modifier;

    /// Registers a traversal-only focus group for this subtree.
    ///
    /// Pass `None` to use a group owned by the current component.
    fn focus_group(self, group: Option<FocusGroupNode>) -> Modifier;

    /// Registers a focus scope for this subtree.
    ///
    /// Pass `None` to use a scope owned by the current component.
    fn focus_scope(self, scope: Option<FocusScopeNode>) -> Modifier;

    /// Registers a focus scope with restore behavior for this subtree.
    ///
    /// Pass `None` as `scope` to use a scope owned by the current component.
    /// `fallback` optionally names the target to restore when no saved target
    /// is available.
    fn focus_restorer(
        self,
        scope: Option<FocusScopeNode>,
        fallback: Option<FocusRequester>,
    ) -> Modifier;

    /// Applies a traversal policy to the current focus group or scope.
    fn focus_traversal_policy(self, policy: FocusTraversalPolicy) -> Modifier;

    /// Registers a callback that runs when the subtree focus state changes.
    fn on_focus_changed<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<FocusState>>;

    /// Registers a callback that observes focus events for this subtree.
    fn on_focus_event<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<FocusState>>;

    /// Registers a callback that moves focus beyond the current viewport.
    fn focus_beyond_bounds_handler<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<FocusDirection, bool>>;

    /// Registers a callback that reveals the focused target within the
    /// viewport.
    fn focus_reveal_handler<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<FocusRevealRequest, bool>>;

    /// Registers a callback invoked with this node's window rectangle after
    /// attachment and whenever the rectangle changes.
    fn on_globally_positioned<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<crate::PxRect>>;

    /// Observes this node's exact fractional rectangle in window coordinates.
    fn on_globally_positioned_precise<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<crate::FloatRect>>;

    /// Observes the transformation from this node's local units to the window.
    fn on_local_to_window<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<crate::LocalToWindow>>;

    /// Observes local layout dimensions and their exact transformation to the
    /// window.
    fn on_layout_coordinates<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<crate::LayoutCoordinates>>;
}

/// Cursor-specific modifier extensions for [`Modifier`].
pub trait CursorModifierExt {
    /// Sets the cursor icon used while the pointer hovers this node.
    fn hover_cursor_icon(self, icon: CursorIcon) -> Modifier;
}

impl Modifier {
    /// Attaches an asynchronous pointer detector whose task restarts when
    /// `key` changes.
    ///
    /// Dropping this attachment cancels its task. Rebuilding with the same key
    /// preserves the running closure; capture state handles to read live values.
    /// Use the gesture detectors in `tessera-foundation` for taps, drags, long
    /// presses, and scrolling. Await a specific pointer pass for custom input
    /// arbitration; consumption is visible to later handlers in the same sample.
    pub fn pointer_input<K, F, Fut>(self, key: K, detector: F) -> Self
    where
        K: PartialEq + Clone + 'static,
        F: Fn(crate::PointerInputScope) -> Fut + 'static,
        Fut: std::future::Future<Output = ()> + 'static,
    {
        self.push_build(crate::pointer_input::PointerInputSource::new(key, detector))
    }

    /// Attaches one asynchronous pointer detector for this modifier
    /// attachment. The detector may handle any number of gestures itself.
    ///
    /// This is the unkeyed form of [`Self::pointer_input`], not a one-gesture
    /// listener. Recomposition does not replace the running detector closure.
    pub fn pointer_input_once<F, Fut>(self, detector: F) -> Self
    where
        F: Fn(crate::PointerInputScope) -> Fut + 'static,
        Fut: std::future::Future<Output = ()> + 'static,
    {
        self.pointer_input((), detector)
    }

    fn with_terminal_draw(mut self, draw: crate::layout::DrawModifierHandle) -> Self {
        if draw.has_node() {
            self = self.push_action(ModifierAction::TerminalDraw(draw));
        }
        self
    }

    /// Observes measured dimensions in local layout units after initial
    /// placement and size changes. Moving or scaling an ancestor does not
    /// trigger a callback unless the local measured size changes. Hidden
    /// layouts resume observation when placed again.
    pub fn on_layout_size_changed<F>(self, handler: F) -> Self
    where
        F: Into<CallbackWith<crate::PxSize>>,
    {
        self.push_globally_positioned_handler(
            crate::component_tree::GloballyPositionedHandler::Size(handler.into()),
        )
    }

    /// Observes the window-space bounds remaining after ancestor rectangular
    /// clipping and window boundaries. Reports `None` when fully clipped or
    /// when a previously placed layout becomes unplaced. Shape bounds are
    /// included; occlusion by other content is not considered.
    pub fn on_visible_window_bounds<F>(self, handler: F) -> Self
    where
        F: Into<CallbackWith<Option<crate::FloatRect>>>,
    {
        self.push_globally_positioned_handler(
            crate::component_tree::GloballyPositionedHandler::Visible(handler.into()),
        )
    }

    /// Uses this layout's local units as a coordinate space for descendant
    /// [`Self::on_layout_rect_in_space`] observers, including this layout.
    /// Nested spaces take precedence over their ancestors.
    pub fn layout_coordinate_space(self) -> Self {
        self.push_build(LayoutCoordinateSpace)
    }

    /// Observes this layout's fractional bounds in the nearest declared
    /// [`Self::layout_coordinate_space`]. Without a declared space, observes
    /// window bounds. Calls after initial placement and when these bounds
    /// change; moving or scaling the entire space does not trigger a callback.
    /// Hidden layouts resume observation when placed again.
    pub fn on_layout_rect_in_space<F>(self, handler: F) -> Self
    where
        F: Into<CallbackWith<crate::FloatRect>>,
    {
        self.push_globally_positioned_handler(
            crate::component_tree::GloballyPositionedHandler::InSpace(handler.into()),
        )
    }

    /// Creates an empty modifier chain.
    pub fn new() -> Self {
        Self::default()
    }

    fn push_action(self, action: ModifierAction) -> Self {
        Self {
            element: self.element.push(action),
        }
    }

    fn push_node<N: 'static, T: ?Sized>(
        self,
        node: N,
        erase: fn(&N) -> &T,
        action: impl FnOnce(NodeRef<T>) -> ModifierAction,
        action_kind: ActionKinds,
    ) -> Self {
        Self {
            element: self.element.push_node(node, erase, action, action_kind),
        }
    }

    /// Appends another modifier chain after this one without flattening it.
    pub fn then(self, other: Modifier) -> Self {
        Self {
            element: self.element.then(other.element),
        }
    }

    pub(crate) fn push_layout<N>(self, node: N) -> Self
    where
        N: LayoutModifier + PartialEq,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::LAYOUT.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::LAYOUT
        };
        self.push_node(
            ComparableLayoutModifierNode { node },
            |node| node as &dyn ErasedLayoutModifierNode,
            |node| ModifierAction::Layout(TypedNodeRef { node }),
            action_kind,
        )
    }

    pub(crate) fn push_placement<N>(self, node: N) -> Self
    where
        N: PlacementModifierNode + PartialEq,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::PLACEMENT.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::PLACEMENT
        };
        self.push_node(
            ComparablePlacementModifierNode { node },
            |node| node as &dyn ErasedPlacementModifierNode,
            |node| ModifierAction::Placement(TypedNodeRef { node }),
            action_kind,
        )
    }

    pub(crate) fn push_draw<N>(self, node: N) -> Self
    where
        N: DrawModifierNode + PartialEq,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::DRAW.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::DRAW
        };
        self.push_node(
            ComparableDrawModifierNode { node },
            |node| node as &dyn ErasedDrawModifierNode,
            |node| ModifierAction::Draw(TypedNodeRef { node }),
            action_kind,
        )
    }

    pub(crate) fn push_parent_data<N>(self, node: N) -> Self
    where
        N: ParentDataModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::PARENT_DATA.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::PARENT_DATA
        };
        self.push_node(
            node,
            |node| node as &dyn ParentDataModifierNode,
            ModifierAction::ParentData,
            action_kind,
        )
    }

    pub(crate) fn push_build<N>(self, node: N) -> Self
    where
        N: BuildModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::BUILD.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::BUILD
        };
        self.push_node(
            node,
            |node| node as &dyn BuildModifierNode,
            ModifierAction::Build,
            action_kind,
        )
    }

    pub(crate) fn push_semantics<N>(self, node: N) -> Self
    where
        N: SemanticsModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::SEMANTICS.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::SEMANTICS
        };
        self.push_node(
            node,
            |node| node as &dyn SemanticsModifierNode,
            ModifierAction::Semantics,
            action_kind,
        )
    }

    fn push_cursor<N>(self, node: N) -> Self
    where
        N: CursorModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::POINTER.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::POINTER
        };
        self.push_node(
            node,
            |node| node as &dyn CursorModifierNode,
            ModifierAction::Cursor,
            action_kind,
        )
    }

    pub(crate) fn push_pointer_preview_input<N>(self, node: N) -> Self
    where
        N: PointerInputModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::POINTER.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::POINTER
        };
        self.push_node(
            node,
            |node| node as &dyn PointerInputModifierNode,
            ModifierAction::PointerPreviewInput,
            action_kind,
        )
    }

    pub(crate) fn push_pointer_input<N>(self, node: N) -> Self
    where
        N: PointerInputModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::POINTER.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::POINTER
        };
        self.push_node(
            node,
            |node| node as &dyn PointerInputModifierNode,
            ModifierAction::PointerInput,
            action_kind,
        )
    }

    pub(crate) fn push_pointer_final_input<N>(self, node: N) -> Self
    where
        N: PointerInputModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::POINTER.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::POINTER
        };
        self.push_node(
            node,
            |node| node as &dyn PointerInputModifierNode,
            ModifierAction::PointerFinalInput,
            action_kind,
        )
    }

    pub(crate) fn push_keyboard_preview_input<N>(self, node: N) -> Self
    where
        N: KeyboardInputModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::KEY_INPUT.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::KEY_INPUT
        };
        self.push_node(
            node,
            |node| node as &dyn KeyboardInputModifierNode,
            ModifierAction::KeyboardPreviewInput,
            action_kind,
        )
    }

    pub(crate) fn push_keyboard_input<N>(self, node: N) -> Self
    where
        N: KeyboardInputModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::KEY_INPUT.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::KEY_INPUT
        };
        self.push_node(
            node,
            |node| node as &dyn KeyboardInputModifierNode,
            ModifierAction::KeyboardInput,
            action_kind,
        )
    }

    pub(crate) fn push_clipboard_input<N>(self, node: N) -> Self
    where
        N: ClipboardInputModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::CLIPBOARD.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::CLIPBOARD
        };
        self.push_node(
            node,
            |node| node as &dyn ClipboardInputModifierNode,
            ModifierAction::ClipboardInput,
            action_kind,
        )
    }

    pub(crate) fn push_ime_preview_input<N>(self, node: N) -> Self
    where
        N: ImeInputModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::KEY_INPUT.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::KEY_INPUT
        };
        self.push_node(
            node,
            |node| node as &dyn ImeInputModifierNode,
            ModifierAction::ImePreviewInput,
            action_kind,
        )
    }

    pub(crate) fn push_ime_input<N>(self, node: N) -> Self
    where
        N: ImeInputModifierNode,
    {
        let action_kind = if node.has_lifecycle_hooks() {
            ActionKinds::KEY_INPUT.union(ActionKinds::NODE_LIFECYCLE)
        } else {
            ActionKinds::KEY_INPUT
        };
        self.push_node(
            node,
            |node| node as &dyn ImeInputModifierNode,
            ModifierAction::ImeInput,
            action_kind,
        )
    }

    fn push_focus_requester(self, requester: FocusRequester) -> Self {
        self.push_focus_op(FocusModifierOp::Requester(requester))
    }

    fn push_focus_target(self) -> Self {
        self.push_focus_op(FocusModifierOp::Registration(
            FocusModifierRegistration::Target(None),
        ))
    }

    fn push_focus_properties(self, properties: FocusProperties) -> Self {
        self.push_focus_op(FocusModifierOp::Properties(Rc::new(properties)))
    }

    fn push_focus_traversal_policy(self, policy: FocusTraversalPolicy) -> Self {
        self.push_focus_op(FocusModifierOp::TraversalPolicy(policy))
    }

    fn push_focus_changed_handler(self, handler: CallbackWith<FocusState>) -> Self {
        self.push_focus_op(FocusModifierOp::ChangedHandler(handler))
    }

    fn push_focus_event_handler(self, handler: CallbackWith<FocusState>) -> Self {
        self.push_focus_op(FocusModifierOp::EventHandler(handler))
    }

    fn push_focus_beyond_bounds_handler(self, handler: CallbackWith<FocusDirection, bool>) -> Self {
        self.push_focus_op(FocusModifierOp::BeyondBoundsHandler(handler))
    }

    fn push_focus_reveal_handler(self, handler: CallbackWith<FocusRevealRequest, bool>) -> Self {
        self.push_focus_op(FocusModifierOp::RevealHandler(handler))
    }

    fn push_globally_positioned(self, handler: CallbackWith<crate::PxRect>) -> Self {
        self.push_globally_positioned_handler(
            crate::component_tree::GloballyPositionedHandler::Pixels(handler),
        )
    }

    fn push_globally_positioned_handler(
        self,
        handler: crate::component_tree::GloballyPositionedHandler,
    ) -> Self {
        self.push_node(
            handler,
            |handler| handler,
            ModifierAction::GloballyPositioned,
            ActionKinds::POSITIONED,
        )
    }

    fn push_focus_op(self, op: FocusModifierOp) -> Self {
        self.push_node(op, |op| op, ModifierAction::Focus, ActionKinds::FOCUS)
    }

    /// Attaches a nested scroll connection to this node.
    pub fn nested_scroll(self, connection: crate::nested_scroll::NestedScrollConnection) -> Self {
        self.push_build(connection)
    }

    pub(crate) fn nested_scroll_connection(
        &self,
    ) -> Option<crate::nested_scroll::NestedScrollConnection> {
        if !self.contains(ActionKinds::BUILD) {
            return None;
        }
        let mut connection = None;
        self.element.for_each_action_outer_first(&mut |action| {
            if let ModifierAction::Build(node) = action
                && let Some(attached) = node.nested_scroll_connection()
            {
                connection = Some(attached);
            }
        });
        connection
    }

    fn contains(&self, kinds: ActionKinds) -> bool {
        self.element.kinds().intersects(kinds)
    }

    fn materialize(self, instance: u64, path: &[u64]) -> Self {
        if !self.contains(ActionKinds::BUILD) {
            return self;
        }
        assert!(path.len() < 64, "recursive modifier materialization");
        let mut positions = SmallVec::new();
        let mut result = Modifier::new();
        let mut keep_start = 0;
        let mut changed = false;
        for (index, action) in self.element.actions().enumerate() {
            let ModifierAction::Build(node) = action else {
                continue;
            };
            let kind = node.as_ref().type_id();
            let position = next_type_position(&mut positions, kind);
            let mut path = path.to_vec();
            path.push(modifier_type_key(kind));
            path.push(position as u64);
            let mut context = ModifierBuildContext {
                instance,
                path: path.clone(),
                state_positions: SmallVec::new(),
            };
            if let Some(modifier) = node.materialize(&mut context) {
                result = result.then(Modifier {
                    element: self.element.slice(keep_start, index - keep_start),
                });
                result = result.push_node(
                    Modifier {
                        element: self.element.slice(index, 1),
                    },
                    |owner| owner,
                    ModifierAction::BuildOwner,
                    ActionKinds::BUILD,
                );
                result = result.then(modifier.materialize(instance, &path));
                keep_start = index + 1;
                changed = true;
            }
        }
        if !changed {
            return self;
        }
        result.then(Modifier {
            element: self
                .element
                .slice(keep_start, self.element.len() - keep_start),
        })
    }
    /// Attaches this modifier chain to the current component node.
    pub fn attach(self) {
        let session = crate::RuntimeSession::current().expect("a runtime session must be active");
        crate::runtime::ensure_build_phase_at(
            session
                .execution_context()
                .borrow()
                .phase_stack
                .last()
                .copied(),
        );

        let needs_build = self.contains(ActionKinds::BUILD);
        let needs_effects = self.contains(ActionKinds::ATTACH_EFFECTS);
        if !needs_build && !needs_effects {
            session.runtime_globals().with_runtime_mut(|runtime| {
                let tree = &mut runtime.component_tree;
                let id = tree
                    .executing_call_node()
                    .filter(|&id| tree.current_build_node_id() == Some(id))
                    .expect(
                        "modifiers attach to a node emitted by the current component; \
                         emit one with `layout(Stack)` or `group()`",
                    );
                let node = tree.get_mut(id).expect(
                    "modifiers attach to a node emitted by the current component; \
                     emit one with `layout(Stack)` or `group()`",
                );
                if node.modifier.is_empty() {
                    node.modifier = self;
                } else {
                    node.modifier = std::mem::take(&mut node.modifier).then(self);
                }
                if let Some(metadata) = tree.metadatas_mut().get_mut(&id) {
                    metadata.set_accessibility(None, None);
                }
            });
            if session.runtime_globals().has_nested_scroll_owners.get() {
                crate::nested_scroll::attachment_changed();
            }
            return;
        }

        let instance = session.runtime_globals().with_runtime(|runtime| {
            let tree = &runtime.component_tree;
            let node = tree
                .executing_call_node()
                .filter(|&id| tree.current_build_node_id() == Some(id))
                .and_then(|id| tree.get(id))
                .expect(
                    "modifiers attach to a node emitted by the current component; \
                     emit one with `layout(Stack)` or `group()`",
                );
            node.instance_logic_id
        });
        let materialized = if needs_build {
            self.materialize(instance, &crate::runtime::modifier_attachment_path())
        } else {
            self
        };
        let has_effects = materialized.contains(ActionKinds::ATTACH_EFFECTS);
        let effects = has_effects.then(|| materialized.clone());

        session.runtime_globals().with_runtime_mut(|runtime| {
            runtime.append_current_modifier(materialized);
        });
        if needs_build {
            crate::nested_scroll::attachment_changed();
        }

        if let Some(effects) = effects {
            let mut accessibility = AccessibilityNode::new();
            let mut action_handler = None;
            let mut has_semantics = false;
            effects.element.fold_actions(&mut |effect| match effect {
                ModifierAction::Build(node) => {
                    session
                        .runtime_globals()
                        .with_runtime_mut(|runtime| node.apply(runtime));
                }
                ModifierAction::Semantics(node) => {
                    has_semantics = true;
                    node.apply(&mut accessibility, &mut action_handler);
                }
                ModifierAction::Focus(op) => {
                    session.runtime_globals().with_runtime_mut(|runtime| {
                        apply_focus_op(
                            runtime::FocusModifierRuntime::new(runtime),
                            op.as_ref().clone(),
                        );
                    });
                }
                ModifierAction::GloballyPositioned(handler) => {
                    session.runtime_globals().with_runtime_mut(|runtime| {
                        runtime.push_current_globally_positioned_handler(*handler.as_ref());
                    });
                }
                _ => {}
            });
            session.runtime_globals().with_runtime_mut(|runtime| {
                runtime.set_current_accessibility(
                    has_semantics.then_some(accessibility),
                    action_handler,
                );
            });
        } else {
            session.runtime_globals().with_runtime_mut(|runtime| {
                runtime.set_current_accessibility(None, None);
            });
        }
    }

    /// Attaches this modifier chain to the current node and then runs `child`.
    pub fn run<F>(self, child: F)
    where
        F: Fn() + 'static,
    {
        self.attach();
        child();
    }

    /// Returns true when the modifier has no actions.
    pub fn is_empty(&self) -> bool {
        self.element.is_empty()
    }

    #[inline]
    pub(crate) fn has_draw(&self) -> bool {
        self.contains(ActionKinds::DRAW)
    }

    #[inline]
    pub(crate) fn has_layout(&self) -> bool {
        self.contains(ActionKinds::LAYOUT)
    }

    #[inline]
    pub(crate) fn for_each_layout_or_draw_action<'a>(
        &'a self,
        mut visitor: impl FnMut(Option<&'a dyn DrawModifierNode>),
    ) {
        if !self.contains(ActionKinds::LAYOUT) && !self.contains(ActionKinds::DRAW) {
            return;
        }
        self.element.fold_actions(&mut |action| match action {
            ModifierAction::Layout(_) => visitor(None),
            ModifierAction::Draw(entry) => visitor(Some(entry.node.node())),
            _ => {}
        });
    }

    pub(crate) fn ordered_actions(&self) -> SmallVec<[OrderedModifierAction<'_>; 8]> {
        let mut actions = SmallVec::new();
        self.element.fold_actions(&mut |action| {
            let action = match action {
                ModifierAction::Layout(_) => OrderedModifierAction::Layout,
                ModifierAction::Placement(entry) => {
                    OrderedModifierAction::Placement(entry.node.as_ref())
                }
                ModifierAction::Draw(_) => OrderedModifierAction::Draw,
                ModifierAction::ParentData(_) => OrderedModifierAction::ParentData,
                ModifierAction::Cursor(node) => OrderedModifierAction::Cursor(node.as_ref()),
                ModifierAction::PointerPreviewInput(node) => {
                    OrderedModifierAction::PointerPreviewInput(node.as_ref())
                }
                ModifierAction::PointerInput(node) => {
                    OrderedModifierAction::PointerInput(node.as_ref())
                }
                ModifierAction::PointerFinalInput(node) => {
                    OrderedModifierAction::PointerFinalInput(node.as_ref())
                }
                ModifierAction::KeyboardPreviewInput(node) => {
                    OrderedModifierAction::KeyboardPreviewInput(node.as_ref())
                }
                ModifierAction::KeyboardInput(node) => {
                    OrderedModifierAction::KeyboardInput(node.as_ref())
                }
                ModifierAction::ClipboardInput(node) => {
                    OrderedModifierAction::ClipboardInput(node.as_ref())
                }
                ModifierAction::ImePreviewInput(node) => {
                    OrderedModifierAction::ImePreviewInput(node.as_ref())
                }
                ModifierAction::ImeInput(node) => OrderedModifierAction::ImeInput(node.as_ref()),
                ModifierAction::Build(_)
                | ModifierAction::Semantics(_)
                | ModifierAction::Focus(_)
                | ModifierAction::GloballyPositioned(_)
                | ModifierAction::BuildOwner(_)
                | ModifierAction::TerminalDraw(_) => return,
            };
            actions.push(action);
        });
        actions
    }

    pub(crate) fn input_geometry_eq(&self, other: &Self) -> bool {
        if self.element.is_same(&other.element) {
            return true;
        }
        let (lhs_pointer, rhs_pointer) = (self.has_pointer_input(), other.has_pointer_input());
        if !lhs_pointer && !rhs_pointer {
            return true;
        }
        if lhs_pointer != rhs_pointer {
            return false;
        }
        fn shape(
            modifier: &Modifier,
        ) -> impl Iterator<Item = std::mem::Discriminant<ModifierAction>> + '_ {
            modifier
                .element
                .actions()
                .filter(|action| !action.kind().intersects(ActionKinds::ATTACH_EFFECTS))
                .map(std::mem::discriminant)
        }
        shape(self).eq(shape(other))
    }

    pub(crate) fn changes_from(&self, previous: &Self) -> ModifierChanges {
        let (current_kinds, previous_kinds) = (self.element.kinds(), previous.element.kinds());
        let kinds = current_kinds.union(previous_kinds);
        if !kinds.intersects(ActionKinds::COMPARED) || self.element.is_same(&previous.element) {
            return ModifierChanges::default();
        }
        let mut changes = ModifierChanges::default();
        let layout_both = current_kinds.intersects(ActionKinds::LAYOUT)
            && previous_kinds.intersects(ActionKinds::LAYOUT);
        if kinds.intersects(ActionKinds::LAYOUT) && !layout_both {
            changes.measure = true;
            changes.placement = true;
        }
        let placement_both = current_kinds.intersects(ActionKinds::PLACEMENT)
            && previous_kinds.intersects(ActionKinds::PLACEMENT);
        if kinds.intersects(ActionKinds::PLACEMENT) && !placement_both {
            changes.transform = true;
        }
        let draw_both = current_kinds.intersects(ActionKinds::DRAW)
            && previous_kinds.intersects(ActionKinds::DRAW);
        if kinds.intersects(ActionKinds::DRAW) && !draw_both {
            changes.draw = true;
        }
        let parent_data_both = current_kinds.intersects(ActionKinds::PARENT_DATA)
            && previous_kinds.intersects(ActionKinds::PARENT_DATA);
        if kinds.intersects(ActionKinds::PARENT_DATA) && !parent_data_both {
            changes.parent_data = true;
        }
        let (current_pointer, previous_pointer) = (
            current_kinds.intersects(ActionKinds::POINTER),
            previous_kinds.intersects(ActionKinds::POINTER),
        );
        let pointer_both = current_pointer && previous_pointer;
        if (current_pointer || previous_pointer) && !pointer_both {
            changes.input_geometry = true;
        }
        if !(layout_both || placement_both || draw_both || parent_data_both || pointer_both) {
            return changes;
        }

        fn collect(modifier: &Modifier) -> SmallVec<[&ModifierAction; 8]> {
            let mut actions = SmallVec::new();
            modifier
                .element
                .fold_actions(&mut |action| actions.push(action));
            actions
        }
        fn select<'a, 'b>(
            actions: &'b [&'a ModifierAction],
            kind: ActionKinds,
        ) -> impl Iterator<Item = &'a ModifierAction> + 'b {
            actions
                .iter()
                .copied()
                .filter(move |action| action.kind().intersects(kind))
        }
        fn filtered_differs<'a>(
            current: &[&'a ModifierAction],
            previous: &[&'a ModifierAction],
            kind: ActionKinds,
            mut differs: impl FnMut(&'a ModifierAction, &'a ModifierAction) -> bool,
        ) -> bool {
            let mut lhs = select(current, kind);
            let mut rhs = select(previous, kind);
            loop {
                match (lhs.next(), rhs.next()) {
                    (Some(a), Some(b)) => {
                        if differs(a, b) {
                            return true;
                        }
                    }
                    (None, None) => return false,
                    _ => return true,
                }
            }
        }

        if !pointer_both {
            let mut fast_changes = changes;
            if let Some(true) = self
                .element
                .try_zip_flat_actions(&previous.element, |lhs, rhs| {
                    if std::mem::discriminant(lhs) != std::mem::discriminant(rhs) {
                        return false;
                    }
                    match (lhs, rhs) {
                        (ModifierAction::Layout(lhs), ModifierAction::Layout(rhs))
                            if layout_both =>
                        {
                            if !fast_changes.measure {
                                fast_changes.measure = !lhs.measure_eq_node(rhs);
                            }
                            if !fast_changes.placement {
                                fast_changes.placement = !lhs.placement_eq_node(rhs);
                            }
                        }
                        (ModifierAction::Placement(lhs), ModifierAction::Placement(rhs))
                            if placement_both && !fast_changes.transform =>
                        {
                            fast_changes.transform = !lhs.eq_node(rhs);
                        }
                        (ModifierAction::Draw(lhs), ModifierAction::Draw(rhs))
                            if draw_both && !fast_changes.draw =>
                        {
                            fast_changes.draw = !lhs.eq_node(rhs);
                        }
                        (ModifierAction::ParentData(lhs), ModifierAction::ParentData(rhs))
                            if parent_data_both && !fast_changes.parent_data =>
                        {
                            fast_changes.parent_data =
                                !NodeRef::ptr_eq(lhs, rhs) && !lhs.equivalent(rhs.as_ref());
                        }
                        _ => {}
                    }
                    true
                })
            {
                return fast_changes;
            }
        }

        let (current, previous) = (collect(self), collect(previous));
        if layout_both {
            let mut lhs = select(&current, ActionKinds::LAYOUT);
            let mut rhs = select(&previous, ActionKinds::LAYOUT);
            loop {
                match (lhs.next(), rhs.next()) {
                    (Some(ModifierAction::Layout(lhs)), Some(ModifierAction::Layout(rhs))) => {
                        if !changes.measure {
                            changes.measure = !lhs.measure_eq_node(rhs);
                        }
                        if !changes.placement {
                            changes.placement = !lhs.placement_eq_node(rhs);
                        }
                        if changes.measure && changes.placement {
                            break;
                        }
                    }
                    (None, None) => break,
                    _ => {
                        changes.measure = true;
                        changes.placement = true;
                        break;
                    }
                }
            }
        }
        if placement_both {
            changes.transform = filtered_differs(
                &current,
                &previous,
                ActionKinds::PLACEMENT,
                |lhs, rhs| match (lhs, rhs) {
                    (ModifierAction::Placement(lhs), ModifierAction::Placement(rhs)) => {
                        !lhs.eq_node(rhs)
                    }
                    _ => true,
                },
            );
        }
        if draw_both {
            changes.draw = filtered_differs(&current, &previous, ActionKinds::DRAW, |lhs, rhs| {
                match (lhs, rhs) {
                    (ModifierAction::Draw(lhs), ModifierAction::Draw(rhs)) => !lhs.eq_node(rhs),
                    _ => true,
                }
            });
        }
        if parent_data_both {
            changes.parent_data = filtered_differs(
                &current,
                &previous,
                ActionKinds::PARENT_DATA,
                |lhs, rhs| match (lhs, rhs) {
                    (ModifierAction::ParentData(lhs), ModifierAction::ParentData(rhs)) => {
                        !NodeRef::ptr_eq(lhs, rhs) && !lhs.equivalent(rhs.as_ref())
                    }
                    _ => true,
                },
            );
        }
        if pointer_both {
            fn shape<'a>(
                actions: &'a [&ModifierAction],
            ) -> impl Iterator<Item = std::mem::Discriminant<ModifierAction>> + 'a {
                actions
                    .iter()
                    .copied()
                    .filter(|action| !action.kind().intersects(ActionKinds::ATTACH_EFFECTS))
                    .map(std::mem::discriminant)
            }
            changes.input_geometry = shape(&current).ne(shape(&previous));
        }
        changes
    }

    pub(crate) fn has_pointer_input(&self) -> bool {
        self.contains(ActionKinds::POINTER)
    }

    pub(crate) fn has_input_geometry(&self) -> bool {
        self.contains(ActionKinds::INPUT_GEOMETRY)
    }

    #[inline]
    pub(crate) fn has_placement_or_pointer(&self) -> bool {
        self.has_pointer_input() || self.contains(ActionKinds::PLACEMENT)
    }

    pub(crate) fn resolve_placement(
        &self,
        mut position: PxPosition,
        instance: u64,
    ) -> (PxPosition, Vec<PxPosition>) {
        let pointer = self.has_pointer_input();
        let mut positions = Vec::new();
        if !pointer && !self.contains(ActionKinds::PLACEMENT) {
            return (position, positions);
        }
        self.element.fold_actions(&mut |action| {
            if let ModifierAction::Placement(node) = action {
                crate::work::record(
                    instance,
                    crate::work::WorkPhase::Transform,
                    node.node.node().diagnostic_name(),
                );
                position = node.node.node().transform_position(position);
            }
            if pointer && !action.kind().intersects(ActionKinds::ATTACH_EFFECTS) {
                positions.push(position);
            }
        });
        (position, positions)
    }

    fn select_actions<'a, T>(
        &'a self,
        mut select: impl FnMut(&'a ModifierAction) -> Option<T>,
    ) -> SmallVec<[T; 4]> {
        let mut selected = SmallVec::new();
        self.element.fold_actions(&mut |action| {
            if let Some(value) = select(action) {
                selected.push(value);
            }
        });
        selected
    }

    pub(crate) fn layout_modifiers(&self) -> SmallVec<[&dyn LayoutModifier; 4]> {
        if !self.contains(ActionKinds::LAYOUT) {
            return SmallVec::new();
        }
        self.select_actions(|action| match action {
            ModifierAction::Layout(entry) => Some(entry.node.node()),
            _ => None,
        })
    }

    pub(crate) fn parent_data<T: Clone + 'static>(&self) -> Option<T> {
        if !self.contains(ActionKinds::PARENT_DATA) {
            return None;
        }
        let mut data = ParentDataMap::default();
        self.element.fold_actions(&mut |action| {
            if let ModifierAction::ParentData(node) = action {
                node.apply_parent_data(&mut data);
            }
        });
        data.get(&TypeId::of::<T>())?.downcast_ref::<T>().cloned()
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ModifierChanges {
    pub(crate) measure: bool,
    pub(crate) placement: bool,
    pub(crate) transform: bool,
    pub(crate) draw: bool,
    pub(crate) parent_data: bool,
    pub(crate) input_geometry: bool,
}

impl ModifierCapabilityExt for Modifier {
    fn push_clipboard_input<N>(self, node: N) -> Self
    where
        N: ClipboardInputModifierNode,
    {
        Modifier::push_clipboard_input(self, node)
    }
    fn push_layout<N>(self, node: N) -> Self
    where
        N: LayoutModifier + PartialEq,
    {
        Modifier::push_layout(self, node)
    }

    fn push_placement<N>(self, node: N) -> Self
    where
        N: PlacementModifierNode + PartialEq,
    {
        Modifier::push_placement(self, node)
    }

    fn push_draw<N>(self, node: N) -> Self
    where
        N: DrawModifierNode + PartialEq,
    {
        Modifier::push_draw(self, node)
    }

    fn push_parent_data<N>(self, node: N) -> Self
    where
        N: ParentDataModifierNode,
    {
        Modifier::push_parent_data(self, node)
    }

    fn push_build<N>(self, node: N) -> Self
    where
        N: BuildModifierNode,
    {
        Modifier::push_build(self, node)
    }

    fn push_semantics<N>(self, node: N) -> Self
    where
        N: SemanticsModifierNode,
    {
        Modifier::push_semantics(self, node)
    }

    fn push_pointer_preview_input<N>(self, node: N) -> Self
    where
        N: PointerInputModifierNode,
    {
        Modifier::push_pointer_preview_input(self, node)
    }

    fn push_pointer_input<N>(self, node: N) -> Self
    where
        N: PointerInputModifierNode,
    {
        Modifier::push_pointer_input(self, node)
    }

    fn push_pointer_final_input<N>(self, node: N) -> Self
    where
        N: PointerInputModifierNode,
    {
        Modifier::push_pointer_final_input(self, node)
    }

    fn push_keyboard_preview_input<N>(self, node: N) -> Self
    where
        N: KeyboardInputModifierNode,
    {
        Modifier::push_keyboard_preview_input(self, node)
    }

    fn push_keyboard_input<N>(self, node: N) -> Self
    where
        N: KeyboardInputModifierNode,
    {
        Modifier::push_keyboard_input(self, node)
    }

    fn push_ime_preview_input<N>(self, node: N) -> Self
    where
        N: ImeInputModifierNode,
    {
        Modifier::push_ime_preview_input(self, node)
    }

    fn push_ime_input<N>(self, node: N) -> Self
    where
        N: ImeInputModifierNode,
    {
        Modifier::push_ime_input(self, node)
    }
}

#[derive(Clone, Copy)]
struct StaticCursorModifierNode {
    icon: CursorIcon,
}

impl CursorModifierNode for StaticCursorModifierNode {
    fn has_lifecycle_hooks(&self) -> bool {
        false
    }

    fn cursor_icon(&self) -> CursorIcon {
        self.icon
    }
}

impl CursorModifierExt for Modifier {
    fn hover_cursor_icon(self, icon: CursorIcon) -> Modifier {
        self.push_cursor(StaticCursorModifierNode { icon })
    }
}

impl FocusModifierExt for Modifier {
    fn focusable(self) -> Modifier {
        self.push_focus_target()
    }

    fn focus_requester(self, requester: FocusRequester) -> Modifier {
        self.push_focus_requester(requester)
    }

    fn focus_properties(self, properties: FocusProperties) -> Modifier {
        self.push_focus_properties(properties)
    }

    fn preferred_tab_stop(self, preferred: bool) -> Modifier {
        self.push_focus_op(FocusModifierOp::PreferredTabStop(preferred))
    }

    fn focus_group(self, group: Option<FocusGroupNode>) -> Modifier {
        self.push_focus_op(FocusModifierOp::Registration(
            FocusModifierRegistration::Group(group),
        ))
    }

    fn focus_scope(self, scope: Option<FocusScopeNode>) -> Modifier {
        self.push_focus_op(FocusModifierOp::Registration(
            FocusModifierRegistration::Scope(scope),
        ))
    }

    fn focus_restorer(
        self,
        scope: Option<FocusScopeNode>,
        fallback: Option<FocusRequester>,
    ) -> Modifier {
        self.push_focus_op(FocusModifierOp::Registration(
            FocusModifierRegistration::Restorer { scope, fallback },
        ))
    }

    fn focus_traversal_policy(self, policy: FocusTraversalPolicy) -> Modifier {
        self.push_focus_traversal_policy(policy)
    }

    fn on_focus_changed<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<FocusState>>,
    {
        self.push_focus_changed_handler(handler.into())
    }

    fn on_focus_event<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<FocusState>>,
    {
        self.push_focus_event_handler(handler.into())
    }

    fn focus_beyond_bounds_handler<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<FocusDirection, bool>>,
    {
        self.push_focus_beyond_bounds_handler(handler.into())
    }

    fn focus_reveal_handler<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<FocusRevealRequest, bool>>,
    {
        self.push_focus_reveal_handler(handler.into())
    }

    fn on_globally_positioned<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<crate::PxRect>>,
    {
        self.push_globally_positioned(handler.into())
    }

    fn on_globally_positioned_precise<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<crate::FloatRect>>,
    {
        self.push_globally_positioned_handler(
            crate::component_tree::GloballyPositionedHandler::Precise(handler.into()),
        )
    }

    fn on_local_to_window<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<crate::LocalToWindow>>,
    {
        self.push_globally_positioned_handler(
            crate::component_tree::GloballyPositionedHandler::Transform(handler.into()),
        )
    }

    fn on_layout_coordinates<F>(self, handler: F) -> Modifier
    where
        F: Into<CallbackWith<crate::LayoutCoordinates>>,
    {
        self.push_globally_positioned_handler(
            crate::component_tree::GloballyPositionedHandler::Coordinates(handler.into()),
        )
    }
}

impl fmt::Debug for Modifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Modifier")
            .field("is_empty", &self.element.is_empty())
            .finish()
    }
}

fn modifier_action_eq(lhs: &ModifierAction, rhs: &ModifierAction) -> bool {
    match (lhs, rhs) {
        (ModifierAction::TerminalDraw(lhs), ModifierAction::TerminalDraw(rhs)) => lhs == rhs,
        (ModifierAction::BuildOwner(lhs), ModifierAction::BuildOwner(rhs)) => {
            lhs.as_ref() == rhs.as_ref()
        }
        (ModifierAction::Layout(lhs), ModifierAction::Layout(rhs)) => lhs.eq_node(rhs),
        (ModifierAction::Placement(lhs), ModifierAction::Placement(rhs)) => lhs.eq_node(rhs),
        (ModifierAction::Draw(lhs), ModifierAction::Draw(rhs)) => lhs.eq_node(rhs),
        (ModifierAction::ParentData(lhs), ModifierAction::ParentData(rhs)) => {
            NodeRef::ptr_eq(lhs, rhs)
        }
        (ModifierAction::Build(lhs), ModifierAction::Build(rhs)) => NodeRef::ptr_eq(lhs, rhs),
        (ModifierAction::Semantics(lhs), ModifierAction::Semantics(rhs)) => {
            NodeRef::ptr_eq(lhs, rhs)
        }
        (ModifierAction::Cursor(lhs), ModifierAction::Cursor(rhs)) => NodeRef::ptr_eq(lhs, rhs),
        (ModifierAction::PointerPreviewInput(lhs), ModifierAction::PointerPreviewInput(rhs)) => {
            NodeRef::ptr_eq(lhs, rhs)
        }
        (ModifierAction::PointerInput(lhs), ModifierAction::PointerInput(rhs)) => {
            NodeRef::ptr_eq(lhs, rhs)
        }
        (ModifierAction::PointerFinalInput(lhs), ModifierAction::PointerFinalInput(rhs)) => {
            NodeRef::ptr_eq(lhs, rhs)
        }
        (ModifierAction::KeyboardPreviewInput(lhs), ModifierAction::KeyboardPreviewInput(rhs)) => {
            NodeRef::ptr_eq(lhs, rhs)
        }
        (ModifierAction::KeyboardInput(lhs), ModifierAction::KeyboardInput(rhs)) => {
            NodeRef::ptr_eq(lhs, rhs)
        }
        (ModifierAction::ClipboardInput(lhs), ModifierAction::ClipboardInput(rhs)) => {
            NodeRef::ptr_eq(lhs, rhs)
        }
        (ModifierAction::ImePreviewInput(lhs), ModifierAction::ImePreviewInput(rhs)) => {
            NodeRef::ptr_eq(lhs, rhs)
        }
        (ModifierAction::ImeInput(lhs), ModifierAction::ImeInput(rhs)) => NodeRef::ptr_eq(lhs, rhs),
        (ModifierAction::Focus(lhs), ModifierAction::Focus(rhs)) => lhs.as_ref() == rhs.as_ref(),
        (ModifierAction::GloballyPositioned(lhs), ModifierAction::GloballyPositioned(rhs)) => {
            lhs.as_ref() == rhs.as_ref()
        }
        _ => false,
    }
}

struct LayoutCoordinateSpace;

impl BuildModifierNode for LayoutCoordinateSpace {
    fn has_lifecycle_hooks(&self) -> bool {
        false
    }

    fn apply(&self, runtime: &mut TesseraRuntime) {
        if let Some(node) = runtime.component_tree.current_node_mut() {
            node.layout_coordinate_space = true;
        }
    }
}

fn hash_rc<T: ?Sized, H: Hasher>(value: &NodeRef<T>, state: &mut H) {
    std::ptr::hash(value.as_ptr(), state);
}

fn hash_modifier_action<H: Hasher>(action: &ModifierAction, state: &mut H) {
    std::mem::discriminant(action).hash(state);
    match action {
        ModifierAction::TerminalDraw(node) => node.concrete_type_id().hash(state),
        ModifierAction::BuildOwner(node) => node.as_ref().hash(state),
        ModifierAction::Layout(entry) => entry.node.as_ref().concrete_type_id().hash(state),
        ModifierAction::Placement(entry) => entry.node.as_ref().concrete_type_id().hash(state),
        ModifierAction::Draw(entry) => entry.node.as_ref().concrete_type_id().hash(state),
        ModifierAction::ParentData(node) => hash_rc(node, state),
        ModifierAction::Build(node) => hash_rc(node, state),
        ModifierAction::Semantics(node) => hash_rc(node, state),
        ModifierAction::Cursor(node) => hash_rc(node, state),
        ModifierAction::PointerPreviewInput(node) => hash_rc(node, state),
        ModifierAction::PointerInput(node) => hash_rc(node, state),
        ModifierAction::PointerFinalInput(node) => hash_rc(node, state),
        ModifierAction::KeyboardPreviewInput(node) => hash_rc(node, state),
        ModifierAction::KeyboardInput(node) => hash_rc(node, state),
        ModifierAction::ClipboardInput(node) => hash_rc(node, state),
        ModifierAction::ImePreviewInput(node) => hash_rc(node, state),
        ModifierAction::ImeInput(node) => hash_rc(node, state),
        ModifierAction::Focus(op) => hash_focus_op(op.as_ref(), state),
        ModifierAction::GloballyPositioned(handler) => hash_rc(handler, state),
    }
}

fn hash_focus_op<H: Hasher>(op: &FocusModifierOp, state: &mut H) {
    std::mem::discriminant(op).hash(state);
    match op {
        FocusModifierOp::Requester(value) => value.hash(state),
        FocusModifierOp::Registration(FocusModifierRegistration::Target(node)) => {
            0u8.hash(state);
            node.map(|node| node.handle_id()).hash(state);
        }
        FocusModifierOp::Registration(FocusModifierRegistration::Scope(node)) => {
            1u8.hash(state);
            node.map(|node| node.handle_id()).hash(state);
        }
        FocusModifierOp::Registration(FocusModifierRegistration::Group(node)) => {
            2u8.hash(state);
            node.map(|node| node.handle_id()).hash(state);
        }
        FocusModifierOp::Registration(FocusModifierRegistration::Restorer { scope, fallback }) => {
            3u8.hash(state);
            scope.map(|node| node.handle_id()).hash(state);
            fallback.hash(state);
        }
        FocusModifierOp::Properties(value) => {
            value.can_focus.hash(state);
            value.can_request_focus.hash(state);
            value.skip_traversal.hash(state);
            value.preferred_tab_stop.hash(state);
            value.next.hash(state);
            value.previous.hash(state);
            value.up.hash(state);
            value.down.hash(state);
            value.left.hash(state);
            value.right.hash(state);
            value.enter.hash(state);
            value.exit.hash(state);
        }
        FocusModifierOp::TraversalPolicy(value) => value.hash(state),
        FocusModifierOp::PreferredTabStop(value) => value.hash(state),
        FocusModifierOp::ChangedHandler(value) => hash_callback_bits(value, state),
        FocusModifierOp::EventHandler(value) => hash_callback_bits(value, state),
        FocusModifierOp::BeyondBoundsHandler(value) => hash_callback_bits(value, state),
        FocusModifierOp::RevealHandler(value) => hash_callback_bits(value, state),
    }
}

fn hash_callback_bits<T, R, H: Hasher>(callback: &CallbackWith<T, R>, state: &mut H) {
    let bytes = unsafe {
        std::slice::from_raw_parts(
            (callback as *const CallbackWith<T, R>).cast::<u8>(),
            std::mem::size_of::<CallbackWith<T, R>>(),
        )
    };
    bytes.hash(state);
}

impl PartialEq for Modifier {
    fn eq(&self, other: &Self) -> bool {
        if self.element.is_same(&other.element) {
            return true;
        }
        if self.element.kinds() != other.element.kinds() {
            return false;
        }
        self.element.actions_eq(&other.element, modifier_action_eq)
    }
}

impl Eq for Modifier {}

impl Hash for Modifier {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let mut count = 0usize;
        self.element.fold_actions(&mut |action| {
            hash_modifier_action(action, state);
            count += 1;
        });
        count.hash(state);
    }
}

mod runtime {
    use super::FocusModifierRegistration;
    use crate::{
        FocusProperties, FocusRequester, FocusScopeNode, FocusState, FocusTraversalPolicy,
        focus::{FocusDirection, FocusRevealRequest},
        prop::CallbackWith,
        runtime::TesseraRuntime,
    };

    pub(super) struct FocusModifierRuntime<'a> {
        runtime: &'a mut TesseraRuntime,
    }

    impl<'a> FocusModifierRuntime<'a> {
        pub(super) fn new(runtime: &'a mut TesseraRuntime) -> Self {
            Self { runtime }
        }

        pub(super) fn bind_requester(&mut self, requester: FocusRequester) {
            self.runtime.bind_current_focus_requester(requester);
        }

        pub(super) fn ensure_registration(&mut self, registration: FocusModifierRegistration) {
            match registration {
                FocusModifierRegistration::Target(node) => {
                    let node = node.unwrap_or_else(|| {
                        self.runtime
                            .current_focus_target_handle()
                            .unwrap_or_else(|| {
                                crate::runtime::persistent_focus_target_for_current_instance(
                                    "__tessera_focus_target",
                                )
                            })
                    });
                    self.runtime.ensure_current_focus_target(node);
                }
                FocusModifierRegistration::Scope(scope) => {
                    let scope = scope.unwrap_or_else(|| {
                        self.runtime
                            .current_focus_scope_handle()
                            .unwrap_or_else(|| {
                                crate::runtime::persistent_focus_scope_for_current_instance(
                                    "__tessera_focus_scope",
                                )
                            })
                    });
                    self.runtime.ensure_current_focus_scope(scope);
                }
                FocusModifierRegistration::Group(group) => {
                    let group = group.unwrap_or_else(|| {
                        self.runtime
                            .current_focus_group_handle()
                            .unwrap_or_else(|| {
                                crate::runtime::persistent_focus_group_for_current_instance(
                                    "__tessera_focus_group",
                                )
                            })
                    });
                    self.runtime.ensure_current_focus_group(group);
                }
                FocusModifierRegistration::Restorer { scope, fallback } => {
                    let scope: FocusScopeNode = scope.unwrap_or_else(|| {
                        self.runtime
                            .current_focus_scope_handle()
                            .unwrap_or_else(|| {
                                crate::runtime::persistent_focus_scope_for_current_instance(
                                    "__tessera_focus_scope",
                                )
                            })
                    });
                    self.runtime.ensure_current_focus_scope(scope);
                    if let Some(fallback) = fallback {
                        self.runtime.set_current_focus_restorer_fallback(fallback);
                    }
                }
            }
        }

        pub(super) fn set_properties(&mut self, properties: FocusProperties) {
            self.runtime.set_current_focus_properties(properties);
        }

        pub(super) fn set_preferred_tab_stop(&mut self, preferred: bool) {
            self.runtime.set_current_preferred_tab_stop(preferred);
        }

        pub(super) fn set_traversal_policy(&mut self, policy: FocusTraversalPolicy) {
            self.runtime.set_current_focus_traversal_policy(policy);
        }

        pub(super) fn set_changed_handler(&mut self, handler: CallbackWith<FocusState>) {
            self.runtime.set_current_focus_changed_handler(handler);
        }

        pub(super) fn set_event_handler(&mut self, handler: CallbackWith<FocusState>) {
            self.runtime.set_current_focus_event_handler(handler);
        }

        pub(super) fn set_beyond_bounds_handler(
            &mut self,
            handler: CallbackWith<FocusDirection, bool>,
        ) {
            self.runtime
                .set_current_focus_beyond_bounds_handler(handler);
        }

        pub(super) fn set_reveal_handler(
            &mut self,
            handler: CallbackWith<FocusRevealRequest, bool>,
        ) {
            self.runtime.set_current_focus_reveal_handler(handler);
        }
    }
}

fn apply_focus_op(runtime: runtime::FocusModifierRuntime<'_>, op: FocusModifierOp) {
    let mut runtime = runtime;
    match op {
        FocusModifierOp::Requester(requester) => runtime.bind_requester(requester),
        FocusModifierOp::Registration(registration) => runtime.ensure_registration(registration),
        FocusModifierOp::Properties(properties) => runtime.set_properties(*properties),
        FocusModifierOp::PreferredTabStop(preferred) => runtime.set_preferred_tab_stop(preferred),
        FocusModifierOp::TraversalPolicy(policy) => runtime.set_traversal_policy(policy),
        FocusModifierOp::ChangedHandler(handler) => runtime.set_changed_handler(handler),
        FocusModifierOp::EventHandler(handler) => runtime.set_event_handler(handler),
        FocusModifierOp::BeyondBoundsHandler(handler) => runtime.set_beyond_bounds_handler(handler),
        FocusModifierOp::RevealHandler(handler) => runtime.set_reveal_handler(handler),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        any::TypeId,
        cell::Cell,
        collections::hash_map::DefaultHasher,
        hash::{Hash, Hasher},
        rc::Rc,
    };

    use super::{
        BuildModifierNode, DrawModifierContent, DrawModifierContext, DrawModifierNode,
        FocusModifierOp, Modifier, ModifierBuildContext, ParentDataMap, ParentDataModifierNode,
    };

    fn flag(value: bool) -> Modifier {
        Modifier::new().push_focus_op(FocusModifierOp::PreferredTabStop(value))
    }

    #[test]
    fn modifier_equality_flattens_different_groupings_and_checks_all_actions() {
        let left = flag(true).then(flag(false)).then(flag(true));
        let right = flag(true).then(flag(false).then(flag(true)));
        assert_eq!(left, right);

        let mut left_hash = DefaultHasher::new();
        let mut right_hash = DefaultHasher::new();
        left.hash(&mut left_hash);
        right.hash(&mut right_hash);
        assert_eq!(left_hash.finish(), right_hash.finish());

        assert_ne!(left, flag(true).then(flag(true)).then(flag(true)));
        assert_ne!(left, right.then(flag(false)));
    }

    #[derive(Clone, Copy, PartialEq)]
    struct DrawTag(u8);

    impl DrawModifierNode for DrawTag {
        fn draw(
            &self,
            ctx: &mut DrawModifierContext<'_, '_>,
            content: &mut dyn DrawModifierContent,
        ) {
            content.draw(ctx.render_input);
        }
    }

    #[test]
    fn draw_modifier_changes_are_reported_without_layout_changes() {
        let old = Modifier::new().push_draw(DrawTag(1));
        let same = Modifier::new().push_draw(DrawTag(1));
        let next = Modifier::new().push_draw(DrawTag(2));
        assert!(!same.changes_from(&old).draw);
        let changes = next.changes_from(&old);
        assert!(changes.draw);
        assert!(!changes.measure);
        assert!(!changes.transform);
    }

    #[derive(Clone, Copy, PartialEq)]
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

    #[derive(Clone)]
    struct LocalLayout(Rc<Cell<u32>>);

    impl PartialEq for LocalLayout {
        fn eq(&self, other: &Self) -> bool {
            self.0.get() == other.0.get()
        }
    }

    impl crate::modifier::LayoutModifier for LocalLayout {
        fn measure(
            &self,
            _: &crate::LayoutModifierInput<'_>,
            _: &mut dyn crate::LayoutModifierChild,
        ) -> Result<crate::LayoutResult, crate::MeasurementError> {
            unreachable!("modifier identity fixtures are not measured")
        }
    }

    #[derive(PartialEq)]
    struct LocalDraw(Rc<Cell<u32>>);

    impl DrawModifierNode for LocalDraw {
        fn draw(
            &self,
            ctx: &mut DrawModifierContext<'_, '_>,
            content: &mut dyn DrawModifierContent,
        ) {
            assert_eq!(self.0.get(), 24);
            content.draw(ctx.render_input);
        }
    }

    #[test]
    fn session_local_nodes_accept_rc_backed_values() {
        let state = Rc::new(Cell::new(24));
        let modifier = Modifier::new()
            .push_layout(LocalLayout(state.clone()))
            .push_draw(LocalDraw(state.clone()));
        let shared = modifier.clone();
        assert!(!shared.changes_from(&modifier).measure);
        assert!(!shared.changes_from(&modifier).draw);
    }

    #[derive(Clone)]
    struct LocalParent(Rc<Cell<u32>>);

    impl ParentDataModifierNode for LocalParent {
        fn apply_parent_data(&self, data: &mut ParentDataMap) {
            data.insert(TypeId::of::<Self>(), Box::new(self.clone()));
        }
    }

    #[test]
    fn parent_data_accepts_session_local_values() {
        let state = Rc::new(Cell::new(7));
        let modifier = Modifier::new().push_parent_data(LocalParent(state.clone()));
        let payload = modifier
            .parent_data::<LocalParent>()
            .expect("local parent data");
        assert_eq!(payload.0.get(), 7);
    }

    #[test]
    fn layout_values_are_compared_across_new_chains() {
        let first = Modifier::new().push_layout(Width(24));
        let second = Modifier::new().push_layout(Width(24));
        assert_eq!(first, second);
        let mut first_hash = DefaultHasher::new();
        let mut second_hash = DefaultHasher::new();
        first.hash(&mut first_hash);
        second.hash(&mut second_hash);
        assert_eq!(first_hash.finish(), second_hash.finish());
        assert!(!first.changes_from(&second).measure);
        assert!(
            Modifier::new()
                .push_layout(Width(25))
                .changes_from(&first)
                .measure
        );
    }

    #[test]
    fn draw_values_are_compared_across_new_chains_and_keep_order() {
        let original = Modifier::new().push_layout(Width(24)).push_draw(DrawTag(1));
        let recreated = Modifier::new().push_layout(Width(24)).push_draw(DrawTag(1));
        let changed = Modifier::new().push_layout(Width(24)).push_draw(DrawTag(2));
        assert_eq!(original, recreated);
        let mut original_hash = DefaultHasher::new();
        let mut recreated_hash = DefaultHasher::new();
        original.hash(&mut original_hash);
        recreated.hash(&mut recreated_hash);
        assert_eq!(original_hash.finish(), recreated_hash.finish());
        assert!(!recreated.changes_from(&original).draw);
        assert!(!recreated.changes_from(&original).measure);
        assert!(changed.changes_from(&original).draw);
        assert!(!changed.changes_from(&original).measure);
        assert_eq!(original.ordered_actions().len(), 2);
        assert!(matches!(
            original.ordered_actions()[0],
            super::OrderedModifierAction::Layout
        ));
        assert!(matches!(
            original.ordered_actions()[1],
            super::OrderedModifierAction::Draw
        ));
        assert_ne!(original, changed);
    }

    struct ExpandWidth;

    impl BuildModifierNode for ExpandWidth {
        fn materialize(&self, _: &mut ModifierBuildContext) -> Option<Modifier> {
            Some(Modifier::new().push_layout(Width(42)))
        }
    }

    #[test]
    fn two_action_materialization_retains_the_original_order() {
        let color = Modifier::new().push_draw(crate::layout::NoopDrawModifier);
        let before = Modifier::new().push_build(ExpandWidth).then(color.clone());
        let after = color.then(Modifier::new().push_build(ExpandWidth));
        let before = before.materialize(1, &[]);
        let after = after.materialize(1, &[]);
        let before = before.ordered_actions();
        let after = after.ordered_actions();
        assert!(matches!(
            before.as_slice(),
            [
                super::OrderedModifierAction::Layout,
                super::OrderedModifierAction::Draw
            ]
        ));
        assert!(matches!(
            after.as_slice(),
            [
                super::OrderedModifierAction::Draw,
                super::OrderedModifierAction::Layout
            ]
        ));
    }
}
