#[cfg(any(target_os = "macos", target_os = "ios"))]
use std::ptr::NonNull;

#[cfg(any(target_os = "macos", target_os = "ios"))]
use block2::RcBlock;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use objc2::{
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};
#[cfg(target_os = "ios")]
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSNotification, NSObjectProtocol};
#[cfg(target_os = "ios")]
use objc2_ui_kit::{
    UIAccessibilityIsReduceTransparencyEnabled,
    UIAccessibilityReduceTransparencyStatusDidChangeNotification,
};
#[cfg(target_family = "wasm")]
use wasm_bindgen::{JsCast, closure::Closure};
#[cfg(target_family = "wasm")]
use web_sys::{Event, MediaQueryList};

#[cfg(target_family = "wasm")]
const REDUCE_TRANSPARENCY_MEDIA_QUERY: &str = "(prefers-reduced-transparency: reduce)";

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) struct SystemThemeObserver {
    observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
impl Drop for SystemThemeObserver {
    fn drop(&mut self) {
        let observer: &AnyObject = (*self.observer).as_ref();
        #[cfg(target_os = "macos")]
        {
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            // SAFETY: `self.observer` was registered with this notification center on creation.
            unsafe {
                center.removeObserver(observer);
            }
        }
        #[cfg(target_os = "ios")]
        {
            let center = NSNotificationCenter::defaultCenter();
            // SAFETY: `self.observer` was registered with this notification center on creation.
            unsafe {
                center.removeObserver(observer);
            }
        }
    }
}

#[cfg(target_family = "wasm")]
pub(crate) struct SystemThemeObserver {
    media_query: MediaQueryList,
    callback: Closure<dyn FnMut(Event)>,
}

#[cfg(target_family = "wasm")]
impl Drop for SystemThemeObserver {
    fn drop(&mut self) {
        let _ = self
            .media_query
            .remove_event_listener_with_callback("change", self.callback.as_ref().unchecked_ref());
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_family = "wasm")))]
pub(crate) struct SystemThemeObserver;

pub(crate) fn read_reduce_transparency() -> bool {
    #[cfg(target_os = "macos")]
    {
        return NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency();
    }
    #[cfg(target_os = "ios")]
    {
        return UIAccessibilityIsReduceTransparencyEnabled();
    }
    #[cfg(target_os = "windows")]
    {
        use windows::{
            Win32::{
                Foundation::ERROR_SUCCESS,
                System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            },
            core::w,
        };

        let mut value: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: Both key strings are NUL-terminated UTF-16 literals, and `value`/`size`
        // point to valid writable memory for a DWORD output.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                w!("EnableTransparency"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut value as *mut u32).cast()),
                Some(&mut size),
            )
        };
        return status == ERROR_SUCCESS && value == 0;
    }
    #[cfg(target_family = "wasm")]
    {
        return web_sys::window()
            .and_then(|window| window.match_media(REDUCE_TRANSPARENCY_MEDIA_QUERY).ok())
            .flatten()
            .is_some_and(|query| query.matches());
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_family = "wasm"
    )))]
    {
        false
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
pub(crate) fn install_reduce_transparency_observer(
    on_change: impl Fn() + Send + Sync + 'static,
) -> Option<SystemThemeObserver> {
    #[cfg(target_os = "macos")]
    {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        let block = RcBlock::new(move |_notification: NonNull<NSNotification>| {
            on_change();
        });
        // SAFETY: `NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification` is a valid
        // static notification name and `block` is `'static` and safe to invoke repeatedly.
        let observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                None,
                None,
                &block,
            )
        };
        return Some(SystemThemeObserver { observer });
    }
    #[cfg(target_os = "ios")]
    {
        let center = NSNotificationCenter::defaultCenter();
        let block = RcBlock::new(move |_notification: NonNull<NSNotification>| {
            on_change();
        });
        // SAFETY: `UIAccessibilityReduceTransparencyStatusDidChangeNotification` is a valid
        // static notification name and `block` is `'static` and safe to invoke repeatedly.
        let observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(UIAccessibilityReduceTransparencyStatusDidChangeNotification),
                None,
                None,
                &block,
            )
        };
        return Some(SystemThemeObserver { observer });
    }
    #[cfg(target_family = "wasm")]
    {
        let media_query = web_sys::window()?
            .match_media(REDUCE_TRANSPARENCY_MEDIA_QUERY)
            .ok()??;
        let callback = Closure::wrap(Box::new(move |_event: Event| {
            on_change();
        }) as Box<dyn FnMut(Event)>);
        media_query
            .add_event_listener_with_callback("change", callback.as_ref().unchecked_ref())
            .ok()?;
        Some(SystemThemeObserver {
            media_query,
            callback,
        })
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_family = "wasm")))]
#[allow(dead_code)]
pub(crate) fn install_reduce_transparency_observer(
    on_change: impl Fn() + Send + Sync + 'static,
) -> Option<SystemThemeObserver> {
    let _ = on_change;
    None
}
