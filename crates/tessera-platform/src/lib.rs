//! Platform services for Tessera applications.
//!
//! ## Usage
//!
//! Register platform services like the clipboard and system text context menus
//! at app startup.
#![deny(
    missing_docs,
    rustdoc::broken_intra_doc_links,
    rustdoc::invalid_rust_codeblocks,
    rustdoc::invalid_html_tags
)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod clipboard;
pub mod text_context_menu;
pub mod window;

use tessera_ui::{EntryRegistry, TesseraPackage};

pub use clipboard::{Clipboard, ClipboardImage, ClipboardPlugin};
pub use text_context_menu::{
    TextContextMenuAction, TextContextMenuPlugin, TextContextMenuRect, TextContextMenuRequest,
    TextContextMenuSessionId,
};

/// Package that registers platform plugins.
#[derive(Clone, Debug, Default)]
pub struct PlatformPackage;

impl PlatformPackage {
    /// Creates a platform package.
    pub fn new() -> Self {
        Self
    }
}

impl TesseraPackage for PlatformPackage {
    fn register(self, registry: &mut EntryRegistry) {
        registry.register_plugin(ClipboardPlugin::new());
        registry.register_plugin(TextContextMenuPlugin::new());
    }
}
