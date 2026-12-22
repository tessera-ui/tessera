//! Text rendering pipeline.

#[cfg(any(target_os = "android", test))]
mod android;
pub mod command;
pub mod pipeline;
