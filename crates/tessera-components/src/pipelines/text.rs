//! Text rendering pipeline.

#[cfg(any(target_os = "android", test))]
mod android;
mod atlas;
pub mod command;
pub(crate) mod editor;
pub mod pipeline;
mod rasterizer;
