//! Application identity constants for FlowForge.
//! Note: Under the FlowForge Non-Commercial License (`LICENSE`), the `FlowForge`
//! name and attribution must remain intact in all copies and redistributions.

pub const APP_NAME: &str = "FlowForge";
pub const APP_TAGLINE: &str = "Always-Live Visual Dataflow & Front-Panel Studio";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default schematic file extension (without leading dot).
pub const FILE_EXT: &str = "ffp";

/// Human-readable file dialog filter derived automatically from `APP_NAME`.
pub fn file_filter_name() -> String {
    format!("{} Project", APP_NAME)
}

/// Magic trailer appended to standalone exported binaries so `ff-runner`
/// can execute a bundled schematic as a single self-contained file.
pub const BUNDLE_MAGIC: &[u8; 8] = b"FFBNDL01";
