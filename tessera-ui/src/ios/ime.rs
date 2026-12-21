use objc2::{
    ClassType,
    ffi::objc_msgSend,
    runtime::{Bool, NSObjectProtocol, Sel},
    sel,
};
use objc2_ui_kit::{UITextView, UIView};

use crate::{
    component_tree::IosImeTraits,
    winit::{
        raw_window_handle::{HasWindowHandle, RawWindowHandle},
        window::Window,
    },
};

pub(crate) fn sync_ime_traits(window: &Window, traits: IosImeTraits) {
    let Ok(window_handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::UiKit(handle) = window_handle.as_raw() else {
        return;
    };
    // SAFETY: Winit owns the root UIView and UIKit calls run on the main thread.
    let root_view = unsafe { &*handle.ui_view.as_ptr().cast::<UIView>() };
    for child in root_view.subviews().iter() {
        if !child.isKindOfClass(UITextView::class()) || !child.isHidden() {
            continue;
        }
        // SAFETY: `UITextView` forwards `UITextInputTraits` setters dynamically, so dispatch
        // through `objc_msgSend` with the exact UIKit ABI signatures (`NSInteger` and `BOOL`).
        unsafe {
            let send_int: unsafe extern "C-unwind" fn(&UIView, Sel, isize) =
                std::mem::transmute(objc_msgSend as *const ());
            let send_bool: unsafe extern "C-unwind" fn(&UIView, Sel, Bool) =
                std::mem::transmute(objc_msgSend as *const ());
            send_bool(
                &child,
                sel!(setSecureTextEntry:),
                Bool::new(traits.secure_text_entry),
            );
            send_int(&child, sel!(setKeyboardType:), traits.keyboard_type);
            send_int(&child, sel!(setReturnKeyType:), traits.return_key_type);
            send_int(
                &child,
                sel!(setAutocapitalizationType:),
                traits.autocapitalization_type,
            );
            send_int(
                &child,
                sel!(setAutocorrectionType:),
                traits.autocorrection_type,
            );
            send_int(
                &child,
                sel!(setSpellCheckingType:),
                traits.spell_checking_type,
            );
        }
        child.reloadInputViews();
        break;
    }
}
