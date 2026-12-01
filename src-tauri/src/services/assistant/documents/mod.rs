//! Deliverable documents: where the bundled engines are, how they run, and
//! the `create_document` tool that uses them.
pub mod create;
pub mod engines;
mod fix;
pub(crate) mod math_preview;
pub(crate) mod preview;
pub mod runner;
#[cfg(any(windows, target_os = "macos", test))]
mod svg_batch;
#[cfg(windows)]
pub(crate) mod windows_sandbox;

/// The tool a chat model makes a document with.
pub const CREATE_DOCUMENT: &str = "create_document";

pub fn is_document_tool(name: &str) -> bool {
    name == CREATE_DOCUMENT
}
