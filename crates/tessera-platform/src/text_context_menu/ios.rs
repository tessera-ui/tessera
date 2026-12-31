use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
    rc::Rc,
    sync::{Arc, Weak},
};

use block2::RcBlock;
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class,
    rc::Retained,
    runtime::{AnyClass, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSBundle, NSString};
use objc2_ui_kit::{
    UIAction, UIEditMenuConfiguration, UIEditMenuInteraction, UIEditMenuInteractionAnimating,
    UIEditMenuInteractionDelegate, UIImpactFeedbackGenerator, UIMenu, UIMenuElement, UIView,
};
use tessera_ui::{PluginContext, winit::window::Window};

use super::{
    SharedMenuActionInbox, TextContextMenuAction, TextContextMenuRequest, TextContextMenuSessionId,
};

#[derive(Clone)]
struct MenuDelegateState {
    target_rect: CGRect,
    session_id: TextContextMenuSessionId,
    can_cut: bool,
    can_copy: bool,
    can_paste: bool,
    can_select_all: bool,
    inbox: SharedMenuActionInbox,
    is_visible: Rc<Cell<bool>>,
    programmatic_dismiss: Rc<Cell<bool>>,
    window: Weak<Window>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "TesseraEditMenuInteractionDelegate"]
    #[ivars = RefCell<Option<MenuDelegateState>>]
    struct EditMenuDelegate;

    unsafe impl NSObjectProtocol for EditMenuDelegate {}

    unsafe impl UIEditMenuInteractionDelegate for EditMenuDelegate {
        #[unsafe(method_id(editMenuInteraction:menuForConfiguration:suggestedActions:))]
        fn menu_for_configuration(
            &self,
            _interaction: &UIEditMenuInteraction,
            _configuration: &UIEditMenuConfiguration,
            _suggested_actions: &NSArray<UIMenuElement>,
        ) -> Option<Retained<UIMenu>> {
            self.build_menu()
        }

        #[unsafe(method(editMenuInteraction:targetRectForConfiguration:))]
        fn target_rect_for_configuration(
            &self,
            _interaction: &UIEditMenuInteraction,
            _configuration: &UIEditMenuConfiguration,
        ) -> CGRect {
            self.ivars()
                .borrow()
                .as_ref()
                .map_or(CGRect::ZERO, |state| state.target_rect)
        }

        #[unsafe(method(editMenuInteraction:willDismissMenuForConfiguration:animator:))]
        fn will_dismiss_menu_for_configuration(
            &self,
            _interaction: &UIEditMenuInteraction,
            _configuration: &UIEditMenuConfiguration,
            _animator: &ProtocolObject<dyn UIEditMenuInteractionAnimating>,
        ) {
            let Some(state) = self.ivars().borrow().clone() else {
                return;
            };
            if state.programmatic_dismiss.get() || !state.is_visible.get() {
                return;
            }
            state.is_visible.set(false);
            state
                .inbox
                .lock()
                .push(state.session_id, TextContextMenuAction::Dismissed);
            if let Some(win) = state.window.upgrade() {
                win.request_redraw();
            }
        }
    }
);

impl EditMenuDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(RefCell::new(None));
        // SAFETY: `NSObject::init` has no additional preconditions.
        unsafe { objc2::msg_send![super(this), init] }
    }

    fn build_menu(&self) -> Option<Retained<UIMenu>> {
        let state = self.ivars().borrow().clone()?;
        let mtm = MainThreadMarker::from(self);
        let mut elements: Vec<Retained<UIMenuElement>> = Vec::with_capacity(4);

        if state.can_cut {
            elements.push(build_ui_action(
                mtm,
                "Cut",
                TextContextMenuAction::Cut,
                &state,
            ));
        }
        if state.can_copy {
            elements.push(build_ui_action(
                mtm,
                "Copy",
                TextContextMenuAction::Copy,
                &state,
            ));
        }
        if state.can_paste {
            elements.push(build_ui_action(
                mtm,
                "Paste",
                TextContextMenuAction::Paste,
                &state,
            ));
        }
        if state.can_select_all {
            elements.push(build_ui_action(
                mtm,
                "Select All",
                TextContextMenuAction::SelectAll,
                &state,
            ));
        }

        let array = NSArray::from_retained_slice(&elements);
        Some(UIMenu::menuWithChildren(&array, mtm))
    }
}

fn localized_uikit_title(key: &str) -> Retained<NSString> {
    let key_ns = NSString::from_str(key);
    // SAFETY: `UIView::class()` is a valid Objective-C class loaded by UIKit.
    let bundle = unsafe { NSBundle::bundleForClass(UIView::class()) };
    bundle.localizedStringForKey_value_table(&key_ns, Some(&key_ns), None)
}

fn build_ui_action(
    mtm: MainThreadMarker,
    title_key: &str,
    action: TextContextMenuAction,
    state: &MenuDelegateState,
) -> Retained<UIMenuElement> {
    let title = localized_uikit_title(title_key);
    let inbox = state.inbox.clone();
    let is_visible = state.is_visible.clone();
    let window = state.window.clone();
    let session_id = state.session_id;
    let block = RcBlock::new(move |_ui_action: NonNull<UIAction>| {
        is_visible.set(false);
        inbox.lock().push(session_id, action.clone());
        if let Some(win) = window.upgrade() {
            win.request_redraw();
        }
    });
    // SAFETY: `block` outlives the call because `UIAction` copies the Objective-C block onto the heap.
    let ui_action = unsafe {
        UIAction::actionWithTitle_image_identifier_handler(
            &title,
            None,
            None,
            RcBlock::as_ptr(&block),
            mtm,
        )
    };
    Retained::into_super(ui_action)
}

pub(super) struct IosTextContextMenu {
    view: Retained<UIView>,
    delegate: Retained<EditMenuDelegate>,
    interaction: Retained<UIEditMenuInteraction>,
    window: Arc<Window>,
    inbox: SharedMenuActionInbox,
    is_visible: Rc<Cell<bool>>,
    programmatic_dismiss: Rc<Cell<bool>>,
    last_flags: Option<(bool, bool, bool, bool)>,
}

impl IosTextContextMenu {
    pub(super) fn new(context: &PluginContext, inbox: SharedMenuActionInbox) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        AnyClass::get(c"UIEditMenuInteraction")?;
        let view = context.ui_view()?;
        let delegate = EditMenuDelegate::new(mtm);
        let proto_delegate = ProtocolObject::from_ref(&*delegate);
        let interaction = UIEditMenuInteraction::initWithDelegate(
            UIEditMenuInteraction::alloc(mtm),
            Some(proto_delegate),
        );
        let proto_interaction = ProtocolObject::from_ref(&*interaction);
        view.addInteraction(proto_interaction);

        Some(Self {
            view,
            delegate,
            interaction,
            window: context.window_handle(),
            inbox,
            is_visible: Rc::new(Cell::new(false)),
            programmatic_dismiss: Rc::new(Cell::new(false)),
            last_flags: None,
        })
    }

    pub(super) fn is_supported(&self) -> bool {
        true
    }

    pub(super) fn show_or_update(
        &mut self,
        session_id: TextContextMenuSessionId,
        request: &TextContextMenuRequest,
    ) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        if request.haptic_feedback {
            let generator = UIImpactFeedbackGenerator::new(mtm);
            generator.impactOccurred();
        }
        let scale = self.window.scale_factor().max(1.0);
        let x = f64::from(request.rect.left) / scale;
        let y = f64::from(request.rect.top) / scale;
        let width = (f64::from(request.rect.right - request.rect.left) / scale).max(1.0);
        let height = (f64::from(request.rect.bottom - request.rect.top) / scale).max(1.0);
        let target_rect = CGRect::new(CGPoint::new(x, y), CGSize::new(width, height));

        let flags = (
            request.can_cut,
            request.can_copy,
            request.can_paste,
            request.can_select_all,
        );
        *self.delegate.ivars().borrow_mut() = Some(MenuDelegateState {
            target_rect,
            session_id,
            can_cut: request.can_cut,
            can_copy: request.can_copy,
            can_paste: request.can_paste,
            can_select_all: request.can_select_all,
            inbox: self.inbox.clone(),
            is_visible: self.is_visible.clone(),
            programmatic_dismiss: self.programmatic_dismiss.clone(),
            window: Arc::downgrade(&self.window),
        });

        if self.is_visible.get() {
            if self.last_flags != Some(flags) {
                self.interaction.reloadVisibleMenu();
            }
            self.interaction.updateVisibleMenuPositionAnimated(false);
        } else {
            let center = CGPoint::new(x + width * 0.5, y);
            // SAFETY: `identifier` is `None` and `center` is a finite `CGPoint` on the UIKit main thread.
            let config = unsafe {
                UIEditMenuConfiguration::configurationWithIdentifier_sourcePoint(None, center, mtm)
            };
            self.interaction.presentEditMenuWithConfiguration(&config);
            self.is_visible.set(true);
        }
        self.last_flags = Some(flags);
    }

    pub(super) fn hide(&mut self) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        if self.is_visible.get() {
            self.programmatic_dismiss.set(true);
            self.interaction.dismissMenu();
            self.is_visible.set(false);
            self.last_flags = None;
            self.programmatic_dismiss.set(false);
        }
        *self.delegate.ivars().borrow_mut() = None;
    }

    pub(super) fn perform_haptic(&self, selection_tick: bool) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let generator = UIImpactFeedbackGenerator::new(mtm);
        if selection_tick && objc2::available!(ios = 13.0) {
            // SAFETY: `impactOccurredWithIntensity:` is available on iOS 13+ with a `CGFloat` argument.
            unsafe {
                let send: unsafe extern "C-unwind" fn(
                    &UIImpactFeedbackGenerator,
                    objc2::runtime::Sel,
                    f64,
                ) = std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
                send(&generator, objc2::sel!(impactOccurredWithIntensity:), 0.35);
            }
        } else {
            generator.impactOccurred();
        }
    }
}

impl Drop for IosTextContextMenu {
    fn drop(&mut self) {
        self.hide();
        if MainThreadMarker::new().is_some() {
            let proto_interaction = ProtocolObject::from_ref(&*self.interaction);
            self.view.removeInteraction(proto_interaction);
        }
    }
}
