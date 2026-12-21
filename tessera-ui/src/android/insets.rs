use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicI64, Ordering},
    },
};

use jni::{
    JNIEnv, JavaVM, NativeMethod,
    objects::{GlobalRef, JObject, JValue},
    sys::jlong,
};
use parking_lot::Mutex;
use winit::platform::android::activity::AndroidApp;

static NEXT_ID: AtomicI64 = AtomicI64::new(1);
static WAKERS: LazyLock<Mutex<HashMap<jlong, Arc<dyn Fn() + Send + Sync>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

unsafe extern "C" {
    fn GameActivity_restartInput(activity: *mut c_void);
}

pub(crate) struct InsetsBridge {
    vm: JavaVM,
    activity: GlobalRef,
    id: jlong,
}

impl InsetsBridge {
    pub(crate) fn new(app: &AndroidApp, wake: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        // SAFETY: Android owns the VM and keeps the Activity reference alive.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.ok()?;
        let activity = {
            let mut env = vm.attach_current_thread().ok()?;
            let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
            let class = env.get_object_class(&activity).ok()?;
            if env
                .get_method_id(&class, "setTesseraWindowInsetsHandler", "(J)V")
                .is_err()
            {
                let _ = env.exception_clear();
                return None;
            }
            if let Err(error) = env.register_native_methods(
                class,
                &[NativeMethod {
                    name: "dispatchTesseraWindowInsetsChanged".into(),
                    sig: "(J)V".into(),
                    fn_ptr: dispatch_insets_changed as *mut _,
                }],
            ) {
                let _ = env.exception_clear();
                tracing::warn!(%error, "Failed to register the Android window insets callback");
                return None;
            }
            env.new_global_ref(activity).ok()?
        };
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        WAKERS.lock().insert(id, wake);
        let bridge = Self { vm, activity, id };
        bridge.set_registered(true);
        Some(bridge)
    }

    fn set_registered(&self, registered: bool) {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let id = if registered { self.id } else { 0 };
        if let Err(error) = env.call_method(
            self.activity.as_obj(),
            "setTesseraWindowInsetsHandler",
            "(J)V",
            &[JValue::Long(id)],
        ) {
            let _ = env.exception_clear();
            tracing::warn!(%error, "Failed to update the Android window insets callback");
        }
    }
}

impl Drop for InsetsBridge {
    fn drop(&mut self) {
        WAKERS.lock().remove(&self.id);
        self.set_registered(false);
    }
}

extern "system" fn dispatch_insets_changed(_env: JNIEnv<'_>, _activity: JObject<'_>, id: jlong) {
    let waker = WAKERS.lock().get(&id).cloned();
    if let Some(wake) = waker {
        wake();
    }
}

pub(crate) fn restart_ime_input(app: &AndroidApp) {
    // SAFETY: Android owns the VM and keeps the Activity reference alive during the event loop.
    let Ok(vm) = (unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    match env.call_method(&activity, "getGameActivityNativeHandle", "()J", &[]) {
        Ok(value) => {
            if let Ok(handle) = value.j()
                && handle != 0
            {
                // SAFETY: `getGameActivityNativeHandle` returns the live `GameActivity*` pointer,
                // and `GameActivity_restartInput` queues `CMD_RESTART_INPUT` onto the same main-work
                // pipe after `CMD_SET_SOFT_INPUT_STATE`.
                unsafe { GameActivity_restartInput(handle as *mut c_void) };
            }
        }
        Err(_) => {
            let _ = env.exception_clear();
        }
    }
}

pub(crate) fn set_ime_input_options(
    active: bool,
    input_type: i32,
    action_id: i32,
    ime_options: i32,
) {
    let ctx = crate::ndk_context::android_context();
    if ctx.vm().is_null() || ctx.context().is_null() {
        return;
    }
    // SAFETY: Android owns the VM and keeps the Activity reference alive for the session.
    let Ok(vm) = (unsafe { JavaVM::from_raw(ctx.vm().cast()) }) else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
    if env
        .call_method(
            &activity,
            "setTesseraImeInputOptions",
            "(ZIII)V",
            &[
                JValue::Bool(u8::from(active)),
                JValue::Int(input_type),
                JValue::Int(action_id),
                JValue::Int(ime_options),
            ],
        )
        .is_err()
    {
        let _ = env.exception_clear();
    }
}

pub(crate) fn set_ime_cursor_area(position: crate::PxPosition, size: crate::PxSize) {
    let ctx = crate::ndk_context::android_context();
    if ctx.vm().is_null() || ctx.context().is_null() {
        return;
    }
    // SAFETY: Android owns the VM and keeps the Activity reference alive for the session.
    let Ok(vm) = (unsafe { JavaVM::from_raw(ctx.vm().cast()) }) else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
    if env
        .call_method(
            &activity,
            "setTesseraImeCursorArea",
            "(FFFF)V",
            &[
                JValue::Float(position.x),
                JValue::Float(position.y),
                JValue::Float(size.width.to_f32()),
                JValue::Float(size.height.to_f32()),
            ],
        )
        .is_err()
    {
        let _ = env.exception_clear();
    }
}
