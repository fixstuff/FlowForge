use std::sync::Arc;

use ff_engine::brand::{APP_NAME, APP_VERSION};
use ff_studio::StudioApp;

/// Embedded Docusaurus-style interactive Docs Portal.
/// Linked ONLY into the `ff-studio` binary — NEVER into `ff-studio` lib or `ff-runner`,
/// so exported standalone executables contain zero documentation overhead.
const DOCS_HTML_TEMPLATE: &str = include_str!("docs_ui.html");

fn build_docs_html() -> Arc<String> {
    Arc::new(
        DOCS_HTML_TEMPLATE
            .replace("__APP_NAME__", APP_NAME)
            .replace("__APP_VERSION__", APP_VERSION),
    )
}

fn main() -> eframe::Result<()> {
    let title = format!("{} v{}", APP_NAME, APP_VERSION);
    let docs_html = build_docs_html();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([1360.0, 840.0]),
        ..Default::default()
    };
    eframe::run_native(
        &title,
        opts,
        Box::new(move |cc| Ok(Box::new(StudioApp::new(cc, Some(docs_html))))),
    )
}
