//! Text rendering pipeline.

#[cfg(any(target_os = "android", test))]
mod android;
#[cfg(any(target_vendor = "apple", test))]
mod apple;
mod atlas;
pub mod command;
pub(crate) mod editor;
pub mod pipeline;
mod rasterizer;
