//! Clipboard access for Tessera platform plugins.
//!
//! ## Usage
//!
//! Enable copy and paste in text inputs and editors.
use std::sync::Arc;

use tessera_ui::{Plugin, PluginContext, PluginResult, with_plugin};

#[cfg(target_family = "wasm")]
mod web;

#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
use tracing::warn;

#[cfg(target_os = "android")]
use tessera_ui::android::{ActivityRef, activity};
#[cfg(target_os = "android")]
use tessera_ui::winit::platform::android::activity::AndroidApp;

#[cfg(target_os = "android")]
tessera_ui::android::jni_bind! {
    class "com.tessera.platform.ClipboardPlugin" as ClipboardPluginJni {
        /// Whether the clipboard contains text.
        fn hasText(activity: ActivityRef) -> bool;
        /// Returns clipboard text.
        fn getText(activity: ActivityRef) -> String;
        /// Sets clipboard text.
        fn setText(activity: ActivityRef, text: &str) -> ();
        /// Clears clipboard contents.
        fn clear(activity: ActivityRef) -> ();
    }
}

/// Decoded RGBA8 image read from or written to the system clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardImage {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Row-major RGBA8 pixel data (`width * height * 4` bytes).
    pub rgba: Arc<[u8]>,
}

impl ClipboardImage {
    /// Creates a clipboard image when dimensions are non-zero and `rgba` holds
    /// `width * height * 4` bytes.
    pub fn new(width: u32, height: u32, rgba: impl Into<Arc<[u8]>>) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let expected = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)?;
        let rgba: Arc<[u8]> = rgba.into();
        (rgba.len() == expected).then_some(Self {
            width,
            height,
            rgba,
        })
    }
}

/// Clipboard plugin that wires platform clipboard services.
#[derive(Default)]
pub struct ClipboardPlugin {
    clipboard: Option<Clipboard>,
}

impl std::fmt::Debug for ClipboardPlugin {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ClipboardPlugin")
            .field("available", &self.clipboard.is_some())
            .finish()
    }
}

impl ClipboardPlugin {
    /// Creates a clipboard plugin.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Plugin for ClipboardPlugin {
    fn on_resumed(&mut self, context: &PluginContext) -> PluginResult {
        #[cfg(target_family = "wasm")]
        web::install(context.window_handle())
            .map_err(|_| "Failed to install browser clipboard events")?;
        self.clipboard = Clipboard::new(context);
        Ok(())
    }

    fn on_suspended(&mut self, _context: &PluginContext) -> PluginResult {
        #[cfg(target_family = "wasm")]
        web::clear();
        self.clipboard = None;
        Ok(())
    }

    fn on_shutdown(&mut self, _context: &PluginContext) -> PluginResult {
        #[cfg(target_family = "wasm")]
        web::clear();
        self.clipboard = None;
        Ok(())
    }
}

/// Clipboard handle backed by platform-specific implementations.
pub struct Clipboard {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    manager: arboard::Clipboard,
    #[cfg(target_os = "android")]
    android_app: AndroidApp,
}

impl Clipboard {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    fn new(_context: &PluginContext) -> Option<Self> {
        match arboard::Clipboard::new() {
            Ok(manager) => Some(Self { manager }),
            Err(err) => {
                warn!("Failed to initialize clipboard: {err}");
                None
            }
        }
    }

    #[cfg(target_os = "android")]
    fn new(context: &PluginContext) -> Option<Self> {
        Some(Self {
            android_app: context.android_app().clone(),
        })
    }

    #[cfg(any(target_family = "wasm", target_os = "ios"))]
    fn new(_context: &PluginContext) -> Option<Self> {
        Some(Self {})
    }

    /// Sets clipboard text, replacing previous content.
    pub fn set_text(&mut self, text: &str) {
        #[cfg(target_os = "ios")]
        if objc2::MainThreadMarker::new().is_some() {
            // SAFETY: Pasteboard properties are accessed serially on the UI thread.
            unsafe {
                objc2_ui_kit::UIPasteboard::generalPasteboard()
                    .setString(Some(&objc2_foundation::NSString::from_str(text)));
            }
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        {
            let _ = self.manager.set_text(text.to_string());
        }
        #[cfg(target_os = "android")]
        {
            let activity = activity(&self.android_app);
            if let Err(err) = ClipboardPluginJni::setText(&self.android_app, activity, text) {
                warn!("Android clipboard set_text failed: {err}");
            }
        }
        #[cfg(target_family = "wasm")]
        {
            web::write_text(text.to_owned(), |_| {});
        }
    }

    /// Returns whether the clipboard currently contains non-empty text without
    /// reading the full payload on mobile platforms.
    pub fn has_text(&mut self) -> bool {
        #[cfg(target_os = "ios")]
        {
            return objc2::MainThreadMarker::new().is_some_and(|_| {
                // SAFETY: Pasteboard metadata queries run serially on the UI thread.
                unsafe { objc2_ui_kit::UIPasteboard::generalPasteboard().hasStrings() }
            });
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        {
            self.manager.get_text().is_ok_and(|text| !text.is_empty())
        }
        #[cfg(target_os = "android")]
        {
            let activity = activity(&self.android_app);
            ClipboardPluginJni::hasText(&self.android_app, activity).unwrap_or(false)
        }
        #[cfg(target_family = "wasm")]
        {
            true
        }
    }

    /// Returns clipboard text when available synchronously.
    ///
    /// Browser paste text is delivered through clipboard input events instead.
    pub fn get_text(&mut self) -> Option<String> {
        #[cfg(target_os = "ios")]
        {
            objc2::MainThreadMarker::new()?;
            // SAFETY: Pasteboard properties are accessed serially on the UI thread.
            return unsafe { objc2_ui_kit::UIPasteboard::generalPasteboard().string() }
                .map(|text| text.to_string());
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        {
            self.manager.get_text().ok()
        }
        #[cfg(target_os = "android")]
        {
            let activity = activity(&self.android_app);
            let has_text = match ClipboardPluginJni::hasText(&self.android_app, activity) {
                Ok(value) => value,
                Err(err) => {
                    warn!("Android clipboard has_text failed: {err}");
                    return None;
                }
            };
            if !has_text {
                return None;
            }
            match ClipboardPluginJni::getText(&self.android_app, activity) {
                Ok(text) => Some(text),
                Err(err) => {
                    warn!("Android clipboard get_text failed: {err}");
                    None
                }
            }
        }
        #[cfg(target_family = "wasm")]
        {
            None
        }
    }

    /// Writes an RGBA8 image to the clipboard when supported by the host
    /// platform.
    pub fn set_image(&mut self, image: &ClipboardImage) -> bool {
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        {
            let Ok(width) = usize::try_from(image.width) else {
                return false;
            };
            let Ok(height) = usize::try_from(image.height) else {
                return false;
            };
            let expected = width
                .checked_mul(height)
                .and_then(|pixels| pixels.checked_mul(4));
            if expected != Some(image.rgba.len()) {
                return false;
            }
            self.manager
                .set_image(arboard::ImageData {
                    width,
                    height,
                    bytes: std::borrow::Cow::Borrowed(&image.rgba),
                })
                .is_ok()
        }
        #[cfg(any(target_os = "android", target_os = "ios", target_family = "wasm"))]
        {
            let _ = image;
            false
        }
    }

    /// Reads an RGBA8 image from the clipboard when available synchronously.
    pub fn get_image(&mut self) -> Option<ClipboardImage> {
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        {
            let image = self.manager.get_image().ok()?;
            let width = u32::try_from(image.width).ok()?;
            let height = u32::try_from(image.height).ok()?;
            ClipboardImage::new(width, height, image.bytes.into_owned())
        }
        #[cfg(any(target_os = "android", target_os = "ios", target_family = "wasm"))]
        {
            None
        }
    }

    /// Clears clipboard contents.
    pub fn clear(&mut self) {
        #[cfg(target_os = "ios")]
        if objc2::MainThreadMarker::new().is_some() {
            // SAFETY: Pasteboard properties are accessed serially on the UI thread.
            unsafe {
                objc2_ui_kit::UIPasteboard::generalPasteboard()
                    .setItems(&objc2_foundation::NSArray::new());
            }
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        {
            let _ = self.manager.clear();
        }
        #[cfg(target_os = "android")]
        {
            let activity = activity(&self.android_app);
            if let Err(err) = ClipboardPluginJni::clear(&self.android_app, activity) {
                warn!("Android clipboard clear failed: {err}");
            }
        }
        #[cfg(target_family = "wasm")]
        {
            web::write_text(String::new(), |_| {});
        }
    }
}

/// Runs a closure with mutable clipboard access when available.
pub fn with_clipboard_mut<R>(f: impl FnOnce(&mut Clipboard) -> R) -> Option<R> {
    with_plugin::<ClipboardPlugin, _>(|plugin| plugin.clipboard.as_mut().map(f)).flatten()
}

/// Sets the clipboard text when clipboard access is available.
pub fn set_text(text: &str) {
    let _ = with_clipboard_mut(|clipboard| clipboard.set_text(text));
}

/// Returns whether the clipboard currently holds non-empty text, or `None` when
/// no platform clipboard plugin is active.
pub fn has_text() -> Option<bool> {
    with_clipboard_mut(|clipboard| clipboard.has_text())
}

/// Returns clipboard text when synchronous clipboard access is available.
///
/// Browser paste text is delivered through clipboard input events instead.
pub fn get_text() -> Option<String> {
    with_clipboard_mut(|clipboard| clipboard.get_text()).flatten()
}

/// Requests an asynchronous paste from the system clipboard on platforms where
/// synchronous reads are unavailable (such as browsers).
///
/// Returns `true` when an asynchronous clipboard read was initiated and will
/// deliver a `ClipboardAction::Paste` event to the focused input control.
/// Returns `false` on platforms that support synchronous [`get_text`] reads or
/// when clipboard access is unavailable.
pub fn request_paste() -> bool {
    #[cfg(target_family = "wasm")]
    {
        return web::request_paste();
    }
    #[cfg(not(target_family = "wasm"))]
    {
        false
    }
}

/// Clears clipboard contents when clipboard access is available.
pub fn clear() {
    let _ = with_clipboard_mut(|clipboard| clipboard.clear());
}

/// Writes an RGBA8 image to the clipboard when supported by the platform.
pub fn set_image(image: &ClipboardImage) -> bool {
    with_clipboard_mut(|clipboard| clipboard.set_image(image)).unwrap_or(false)
}

/// Reads an RGBA8 image from the clipboard when synchronous image access is
/// available.
pub fn get_image() -> Option<ClipboardImage> {
    with_clipboard_mut(|clipboard| clipboard.get_image()).flatten()
}

#[cfg(test)]
mod tests {
    use super::ClipboardImage;

    #[test]
    fn clipboard_image_validates_non_zero_dimensions_and_rgba_byte_length() {
        assert!(ClipboardImage::new(0, 2, vec![0u8; 8]).is_none());
        assert!(ClipboardImage::new(2, 0, vec![0u8; 8]).is_none());
        assert!(ClipboardImage::new(2, 2, vec![0u8; 15]).is_none());
        let image = ClipboardImage::new(2, 2, vec![255u8; 16]).expect("valid 2x2 RGBA8");
        assert_eq!((image.width, image.height, image.rgba.len()), (2, 2, 16));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn request_paste_returns_false_outside_wasm() {
        assert!(!super::request_paste());
    }
}
