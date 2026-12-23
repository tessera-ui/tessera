use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{
        LazyLock, Weak,
        atomic::{AtomicI64, Ordering},
    },
};

use jni::{
    JNIEnv, NativeMethod,
    objects::{JClass, JObject, JString},
    sys::{jint, jlong},
};
use parking_lot::Mutex;
use tessera_ui::{
    PluginContext,
    android::{ActivityRef, activity, jni::load_class},
    winit::{platform::android::activity::AndroidApp, window::Window},
};
use tracing::warn;

use super::{
    SharedMenuActionInbox, TextContextMenuAction, TextContextMenuRequest, TextContextMenuSessionId,
};

const ACTION_DISMISSED: jint = 0;
const ACTION_CUT: jint = 1;
const ACTION_COPY: jint = 2;
const ACTION_PASTE: jint = 3;
const ACTION_SELECT_ALL: jint = 4;
const ACTION_REPLACE_SELECTION: jint = 5;

struct HostEntry {
    inbox: SharedMenuActionInbox,
    window: Weak<Window>,
}

static NEXT_HOST_ID: AtomicI64 = AtomicI64::new(1);
static HOSTS: LazyLock<Mutex<HashMap<jlong, HostEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

tessera_ui::android::jni_bind! {
    class "com.tessera.platform.TextContextMenuPlugin" as TextContextMenuPluginJni {
        fn showOrUpdate(
            activity: ActivityRef,
            host_id: i64,
            session_id: i64,
            left: f32,
            top: f32,
            right: f32,
            bottom: f32,
            selected_text: &str,
            can_cut: bool,
            can_copy: bool,
            can_paste: bool,
            can_select_all: bool,
            read_only: bool,
            haptic: bool,
        ) -> ();
        fn hide(activity: ActivityRef) -> ();
        fn performHaptic(activity: ActivityRef, kind: i32) -> ();
    }
}

extern "system" fn native_on_menu_action(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    host_id: jlong,
    session_id: jlong,
    action: jint,
    replacement: JString<'_>,
) {
    let parsed_action = match action {
        ACTION_DISMISSED => Some(TextContextMenuAction::Dismissed),
        ACTION_CUT => Some(TextContextMenuAction::Cut),
        ACTION_COPY => Some(TextContextMenuAction::Copy),
        ACTION_PASTE => Some(TextContextMenuAction::Paste),
        ACTION_SELECT_ALL => Some(TextContextMenuAction::SelectAll),
        ACTION_REPLACE_SELECTION => {
            if replacement.is_null() {
                None
            } else {
                env.get_string(&replacement)
                    .ok()
                    .map(|java_str| TextContextMenuAction::ReplaceSelection(java_str.into()))
            }
        }
        _ => None,
    };

    let Some(parsed_action) = parsed_action else {
        return;
    };

    let window = {
        let hosts = HOSTS.lock();
        let Some(entry) = hosts.get(&host_id) else {
            return;
        };
        entry.inbox.lock().push(session_id as u64, parsed_action);
        entry.window.upgrade()
    };

    if let Some(window) = window {
        window.request_redraw();
    }
}

fn register_jni_callback(
    android_app: &AndroidApp,
) -> Result<(), tessera_ui::android::AndroidJniError> {
    // SAFETY: `AndroidApp` owns a live JavaVM pointer for the duration of the process.
    let jvm = unsafe { jni::JavaVM::from_raw(android_app.vm_as_ptr().cast()) }?;
    let mut env = jvm.attach_current_thread()?;
    // SAFETY: `activity_as_ptr()` is a valid global/weak JNI jobject managed by GameActivity.
    let activity_obj = unsafe { JObject::from_raw(android_app.activity_as_ptr().cast()) };
    env.with_local_frame(8, |env| {
        let class = load_class(
            env,
            &activity_obj,
            "com.tessera.platform.TextContextMenuPlugin",
        )?;
        let methods = [NativeMethod {
            name: "nativeOnMenuAction".into(),
            sig: "(JJILjava/lang/String;)V".into(),
            fn_ptr: native_on_menu_action as *mut c_void,
        }];
        env.register_native_methods(class, &methods)
            .map_err(|err| tessera_ui::android::jni::map_jni_error(env, err))
    })
}

pub(super) struct AndroidTextContextMenu {
    android_app: AndroidApp,
    host_id: jlong,
}

impl AndroidTextContextMenu {
    pub(super) fn new(context: &PluginContext, inbox: SharedMenuActionInbox) -> Option<Self> {
        let android_app = context.android_app().clone();
        if let Err(err) = register_jni_callback(&android_app) {
            warn!("Failed to register Android TextContextMenuPlugin JNI callback: {err}");
            return None;
        }
        let host_id = NEXT_HOST_ID.fetch_add(1, Ordering::Relaxed);
        let window = std::sync::Arc::downgrade(&context.window_handle());
        HOSTS.lock().insert(host_id, HostEntry { inbox, window });
        Some(Self {
            android_app,
            host_id,
        })
    }

    pub(super) fn show_or_update(
        &self,
        session_id: TextContextMenuSessionId,
        request: &TextContextMenuRequest,
    ) {
        let act = activity(&self.android_app);
        if let Err(err) = TextContextMenuPluginJni::showOrUpdate(
            &self.android_app,
            act,
            self.host_id,
            session_id as i64,
            request.rect.left,
            request.rect.top,
            request.rect.right,
            request.rect.bottom,
            &request.selected_text,
            request.can_cut,
            request.can_copy,
            request.can_paste,
            request.can_select_all,
            request.read_only,
            request.haptic_feedback,
        ) {
            warn!("Failed to show Android floating text context menu: {err}");
        }
    }

    pub(super) fn hide(&self) {
        let act = activity(&self.android_app);
        if let Err(err) = TextContextMenuPluginJni::hide(&self.android_app, act) {
            warn!("Failed to hide Android floating text context menu: {err}");
        }
    }

    pub(super) fn perform_haptic(&self, selection_tick: bool) {
        let act = activity(&self.android_app);
        let _ = TextContextMenuPluginJni::performHaptic(
            &self.android_app,
            act,
            i32::from(selection_tick),
        );
    }
}

impl Drop for AndroidTextContextMenu {
    fn drop(&mut self) {
        HOSTS.lock().remove(&self.host_id);
        self.hide();
    }
}
