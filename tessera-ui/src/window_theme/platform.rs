#[cfg(target_os = "macos")]
use std::ptr::NonNull;
#[cfg(target_os = "ios")]
use std::{
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::NonNull,
    sync::Arc,
};

#[cfg(any(target_os = "macos", target_os = "ios"))]
use block2::RcBlock;
#[cfg(target_os = "ios")]
use objc2::{
    AnyThread,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
#[cfg(target_os = "macos")]
use objc2::{
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};
#[cfg(target_os = "ios")]
use objc2_core_foundation::{
    CFDictionary, CFNotificationCenter, CFNotificationName, CFNotificationSuspensionBehavior,
    CFRetained, CFString,
};
#[cfg(target_os = "ios")]
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNumber, NSObjectProtocol, NSOperatingSystemVersion,
    NSProcessInfo, NSString, NSUserDefaults,
};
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
#[cfg(target_os = "ios")]
const UIKIT_DEFAULTS_SUITE: &str = "com.apple.UIKit";
#[cfg(target_os = "ios")]
const IOS27_GLASS_TINT_KEY: &str = "UIViewGlassTintAmount";
#[cfg(target_os = "ios")]
const IOS27_GLASS_TINT_NOTIFICATION: &str = "UIViewGlassTintAmountUpdateNotification";
#[cfg(target_os = "ios")]
const IOS26_GLASS_LEGIBILITY_KEY: &str = "UIViewGlassLegibilitySetting";
#[cfg(target_os = "ios")]
const IOS26_GLASS_LEGIBILITY_NOTIFICATION: &str = "UIViewGlassLegibilityUpdateNotification";

#[cfg(target_os = "ios")]
struct DarwinNotifyContext {
    on_change: Arc<dyn Fn() + Send + Sync + 'static>,
}

#[cfg(target_os = "ios")]
struct DarwinObserver {
    center: CFRetained<CFNotificationCenter>,
    name: CFRetained<CFString>,
    context: *mut DarwinNotifyContext,
}

#[cfg(target_os = "ios")]
impl Drop for DarwinObserver {
    fn drop(&mut self) {
        // SAFETY: `self.context` was registered with `self.center` and `self.name` on creation.
        unsafe {
            self.center
                .remove_observer(self.context.cast(), Some(&self.name), std::ptr::null());
        }
        // SAFETY: The observer was removed above, so no further callbacks can dereference
        // `self.context`; ownership returns to `Box` for deallocation.
        unsafe {
            drop(Box::from_raw(self.context));
        }
    }
}

#[cfg(target_os = "ios")]
unsafe extern "C-unwind" fn darwin_glass_tint_callback(
    _center: *mut CFNotificationCenter,
    observer: *mut c_void,
    _name: *const CFNotificationName,
    _object: *const c_void,
    _user_info: *const CFDictionary,
) {
    if observer.is_null() {
        return;
    }
    // SAFETY: `observer` is the boxed `DarwinNotifyContext` registered with
    // `CFNotificationCenter::darwin_notify_center()` and removed in `DarwinObserver::drop`
    // before freeing.
    let context = unsafe { &*observer.cast::<DarwinNotifyContext>() };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        (context.on_change)();
    }));
}

#[cfg(target_os = "ios")]
fn ios_version_at_least(major: isize, minor: isize) -> bool {
    let version = NSOperatingSystemVersion {
        majorVersion: major,
        minorVersion: minor,
        patchVersion: 0,
    };
    NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(version)
}

#[cfg(target_os = "ios")]
fn glass_tint_notification_name() -> Option<&'static str> {
    if ios_version_at_least(27, 0) {
        Some(IOS27_GLASS_TINT_NOTIFICATION)
    } else if ios_version_at_least(26, 1) {
        Some(IOS26_GLASS_LEGIBILITY_NOTIFICATION)
    } else {
        None
    }
}

#[cfg(target_os = "ios")]
fn read_uikit_number(key: &str) -> Option<Retained<NSNumber>> {
    let suite = NSString::from_str(UIKIT_DEFAULTS_SUITE);
    let defaults = NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&suite))?;
    let key = NSString::from_str(key);
    let object = defaults.objectForKey(&key)?;
    object.downcast::<NSNumber>().ok()
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) struct SystemThemeObserver {
    observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    #[cfg(target_os = "ios")]
    _darwin_observer: Option<DarwinObserver>,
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
            // `self._darwin_observer` drops after this body, removing the Darwin observer
            // before freeing its context pointer.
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

pub(crate) fn read_liquid_glass_tint() -> Option<f32> {
    #[cfg(target_os = "ios")]
    {
        if ios_version_at_least(27, 0) {
            let raw = read_uikit_number(IOS27_GLASS_TINT_KEY).map(|number| number.doubleValue());
            return Some(super::parse_ios27_tint_amount(raw));
        }
        if ios_version_at_least(26, 1) {
            let raw =
                read_uikit_number(IOS26_GLASS_LEGIBILITY_KEY).map(|number| number.longLongValue());
            return Some(super::map_ios26_legibility_setting(raw));
        }
        None
    }
    #[cfg(not(target_os = "ios"))]
    {
        None
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
pub(crate) fn install_system_display_preferences_observer(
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
        let on_change: Arc<dyn Fn() + Send + Sync + 'static> = Arc::new(on_change);
        let ns_on_change = Arc::clone(&on_change);
        let center = NSNotificationCenter::defaultCenter();
        let block = RcBlock::new(move |_notification: NonNull<NSNotification>| {
            ns_on_change();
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
        let darwin_observer = glass_tint_notification_name().and_then(|notification_name| {
            let darwin_center = CFNotificationCenter::darwin_notify_center()?;
            let name = CFString::from_static_str(notification_name);
            let context = Box::into_raw(Box::new(DarwinNotifyContext { on_change }));
            // SAFETY: `context` stays alive until `DarwinObserver::drop` removes the observer
            // before dropping the box, and `darwin_glass_tint_callback` catches panics.
            unsafe {
                darwin_center.add_observer(
                    context.cast(),
                    Some(darwin_glass_tint_callback),
                    Some(&name),
                    std::ptr::null(),
                    CFNotificationSuspensionBehavior::DeliverImmediately,
                );
            }
            Some(DarwinObserver {
                center: darwin_center,
                name,
                context,
            })
        });
        return Some(SystemThemeObserver {
            observer,
            _darwin_observer: darwin_observer,
        });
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
pub(crate) fn install_system_display_preferences_observer(
    on_change: impl Fn() + Send + Sync + 'static,
) -> Option<SystemThemeObserver> {
    let _ = on_change;
    None
}
