//! VSync-paced frame scheduling on Android via `AChoreographer`.

use std::{
    ffi::c_void,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

type GetInstanceFn = unsafe extern "C" fn() -> *mut c_void;
type FrameCallback64 = unsafe extern "C" fn(frame_time_nanos: i64, data: *mut c_void);
type PostFrameCallback64Fn = unsafe extern "C" fn(*mut c_void, FrameCallback64, *mut c_void);
type FrameCallback32 = unsafe extern "C" fn(frame_time_nanos: libc::c_long, data: *mut c_void);
type PostFrameCallback32Fn = unsafe extern "C" fn(*mut c_void, FrameCallback32, *mut c_void);

#[derive(Clone, Copy)]
enum PostFn {
    V64(PostFrameCallback64Fn),
    V32(PostFrameCallback32Fn),
}

struct ChoreographerState {
    alive: AtomicBool,
    scheduled: AtomicBool,
    send_tick: Box<dyn Fn() + Send + Sync>,
}

/// Schedules VSync-aligned frame ticks on the calling thread's Android looper.
pub(crate) struct AndroidChoreographer {
    instance: *mut c_void,
    post: PostFn,
    state: Arc<ChoreographerState>,
}

unsafe extern "C" fn on_frame_callback_64(_frame_time_nanos: i64, data: *mut c_void) {
    finish_callback(data);
}

unsafe extern "C" fn on_frame_callback_32(_frame_time_nanos: libc::c_long, data: *mut c_void) {
    finish_callback(data);
}

fn finish_callback(data: *mut c_void) {
    if data.is_null() {
        return;
    }
    // SAFETY: Each scheduled callback owns one `Arc` strong reference created by `Arc::into_raw`.
    let state = unsafe { Arc::from_raw(data.cast::<ChoreographerState>()) };
    state.scheduled.store(false, Ordering::Release);
    if state.alive.load(Ordering::Acquire) {
        (state.send_tick)();
    }
}

impl AndroidChoreographer {
    /// Resolves `AChoreographer` dynamically so older NDK link stubs stay compatible.
    pub(crate) fn new(send_tick: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        // SAFETY: `dlsym` reads symbols from the current process address space with static NUL-terminated names.
        let get_instance_sym =
            unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"AChoreographer_getInstance".as_ptr()) };
        if get_instance_sym.is_null() {
            return None;
        }
        // SAFETY: Signature matches NDK `AChoreographer_getInstance`.
        let get_instance: GetInstanceFn = unsafe { std::mem::transmute(get_instance_sym) };
        // SAFETY: Safe on a thread attached to an Android `ALooper`.
        let instance = unsafe { get_instance() };
        if instance.is_null() {
            return None;
        }

        let post64_sym = unsafe {
            libc::dlsym(
                libc::RTLD_DEFAULT,
                c"AChoreographer_postFrameCallback64".as_ptr(),
            )
        };
        let post = if !post64_sym.is_null() {
            // SAFETY: Signature matches NDK `AChoreographer_postFrameCallback64` (API 29+).
            PostFn::V64(unsafe { std::mem::transmute(post64_sym) })
        } else {
            let post32_sym = unsafe {
                libc::dlsym(
                    libc::RTLD_DEFAULT,
                    c"AChoreographer_postFrameCallback".as_ptr(),
                )
            };
            if post32_sym.is_null() {
                return None;
            }
            // SAFETY: Signature matches NDK `AChoreographer_postFrameCallback` (API 24+).
            PostFn::V32(unsafe { std::mem::transmute(post32_sym) })
        };

        Some(Self {
            instance,
            post,
            state: Arc::new(ChoreographerState {
                alive: AtomicBool::new(true),
                scheduled: AtomicBool::new(false),
                send_tick: Box::new(send_tick),
            }),
        })
    }

    /// Requests one VSync callback if none is currently pending.
    pub(crate) fn schedule(&self) {
        if !self.state.alive.load(Ordering::Acquire) {
            return;
        }
        if self
            .state
            .scheduled
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let data = Arc::into_raw(Arc::clone(&self.state)) as *mut c_void;
        // SAFETY: `instance` was returned by `AChoreographer_getInstance` for this thread's looper,
        // and `data` transfers ownership of one `Arc<ChoreographerState>` to the callback.
        unsafe {
            match self.post {
                PostFn::V64(post) => post(self.instance, on_frame_callback_64, data),
                PostFn::V32(post) => post(self.instance, on_frame_callback_32, data),
            }
        }
    }
}

impl Drop for AndroidChoreographer {
    fn drop(&mut self) {
        self.state.alive.store(false, Ordering::Release);
    }
}
