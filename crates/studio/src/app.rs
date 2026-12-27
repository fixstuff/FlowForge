use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use egui::{
    Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2 as EguiVec2,
};
use ff_engine::brand::{file_filter_name, APP_NAME, APP_VERSION, FILE_EXT};
use ff_engine::demo::{
    starter_bench_io_demo, starter_inclinometer_demo, starter_poly_synth_demo, starter_synth_demo,
    starter_workstation_demo,
};
use ff_engine::{
    catalog, evaluate_schematic, execute_operation, export_clap_plugin, export_standalone_bundle,
    export_vst3_bundle, handle_mcp_jsonrpc, ApiCallKind, ApiServer, AudioEngine, AudioTelemetry,
    Category, IoEngine, LiveContext, Module, NodeId, NodeKind, OpResponse, PinType, Schematic,
    Vec2,
};

use crate::widgets::{draw_node_body, parse_hex_color, pin_color, PresetAction};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Schematic,
    FrontPanel,
}

#[derive(Debug, Clone, Copy)]
struct DragWire {
    from_node: NodeId,
    from_pin: usize,
    ty: PinType,
}

pub struct StudioApp {
    schematic: Schematic,
    current_file: Option<PathBuf>,
    nav_path: Vec<NodeId>,
    view_mode: ViewMode,
    panel_edit_mode: bool,

    // Canvas camera
    pan: EguiVec2,
    zoom: f32,
    pending_fit_view: bool,

    // Toolbox filters
    active_category: Option<Category>,
    search_query: String,
    pin_filter: Option<PinType>,
    dragging_catalog_idx: Option<usize>,

    // Selection & interaction
    selected: HashSet<NodeId>,
    dragging_wire: Option<DragWire>,
    renaming_node: Option<(NodeId, String)>,

    // Status toast, real-time audio engine, live I/O engine, and built-in REST/MCP/Docs server
    status_msg: String,
    last_tick: Instant,
    audio_engine: AudioEngine,
    audio_telemetry: AudioTelemetry,
    io_engine: IoEngine,
    api_server: Option<ApiServer>,
}

impl StudioApp {
    pub fn new(cc: &eframe::CreationContext<'_>, docs_html: Option<Arc<String>>) -> Self {
        let mut sc = starter_workstation_demo();
        evaluate_schematic(&mut sc, 0.016);
        let mut audio_engine = AudioEngine::start();
        let audio_telemetry = audio_engine.sync(&sc);
        let mut io_engine = IoEngine::new();
        io_engine.sync(&mut sc);
        let preferred_port = std::env::var("FF_API_PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(7420);
        let egui_ctx = cc.egui_ctx.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || egui_ctx.request_repaint());
        let api_server = ApiServer::start(preferred_port, docs_html, Some(wake)).ok();
        let api_hint = api_server
            .as_ref()
            .map(|s| format!(" · API/Docs/MCP: {}/docs", s.base_url))
            .unwrap_or_default();
        Self {
            schematic: sc,
            current_file: None,
            nav_path: Vec::new(),
            view_mode: ViewMode::Schematic,
            panel_edit_mode: false,
            pan: EguiVec2::new(20.0, 16.0),
            zoom: 0.72,
            pending_fit_view: true,
            active_category: None,
            search_query: String::new(),
            pin_filter: None,
            dragging_catalog_idx: None,
            selected: HashSet::new(),
            dragging_wire: None,
            renaming_node: None,
            status_msg: format!(
                "{} v{} — Synth Workstation ready! Hit PLAY on Sequencer, play A..K, or Rec WAV{}",
                APP_NAME, APP_VERSION, api_hint
            ),
            last_tick: Instant::now(),
            audio_engine,
            audio_telemetry,
            io_engine,
            api_server,
        }
    }

    fn poll_api(&mut self) {
        let pending: Vec<_> = match &self.api_server {
            Some(srv) => srv.rx.try_iter().collect(),
            None => return,
        };
        if pending.is_empty() {
            return;
        }
        let mut is_fp = self.view_mode == ViewMode::FrontPanel;
        for call in pending {
            let mut lctx = LiveContext {
                schematic: &mut self.schematic,
                nav_path: &mut self.nav_path,
                audio: &self.audio_telemetry,
                audio_engine: &mut self.audio_engine,
                is_front_panel: &mut is_fp,
                pending_fit_view: &mut self.pending_fit_view,
                status_msg: &mut self.status_msg,
            };
            let resp = match call.kind {
                ApiCallKind::Operation { tool, args } => execute_operation(&mut lctx, &tool, &args),
                ApiCallKind::McpJsonRpc { req } => {
                    let body = handle_mcp_jsonrpc(&mut lctx, &req);
                    OpResponse::ok(body)
                }
            };
            let _ = call.reply.send(resp);
        }
        self.view_mode = if is_fp {
            ViewMode::FrontPanel
        } else {
            ViewMode::Schematic
        };
    }

    fn open_docs_in_browser(&mut self) {
        let Some(srv) = &self.api_server else {
            self.status_msg = "Built-in API/Docs server is not running.".into();
            return;
        };
        let url = format!("{}/docs", srv.base_url);
        let launched = if cfg!(target_os = "macos") {
            std::process::Command::new("open").arg(&url).spawn()
        } else if cfg!(target_os = "windows") {
            std::process::Command::new("cmd")
                .args(["/C", "start", "", &url])
                .spawn()
        } else {
            std::process::Command::new("xdg-open").arg(&url).spawn()
        };
        match launched {
            Ok(_) => self.status_msg = format!("Opened Docs & API Explorer: {}", url),
            Err(_) => self.status_msg = format!("Docs & API Explorer live at: {}", url),
        }
    }

    fn current_module(&self) -> &Module {
        self.schematic
            .module_at(&self.nav_path)
            .unwrap_or(&self.schematic.root)
    }

    fn current_module_mut(&mut self) -> &mut Module {
        if self.schematic.module_at(&self.nav_path).is_none() {
            self.nav_path.clear();
        }
        self.schematic
            .module_at_mut(&self.nav_path)
            .expect("root always exists")
    }

    fn world_to_screen(&self, canvas_origin: Pos2, p: Vec2) -> Pos2 {
        Pos2::new(
            canvas_origin.x + self.pan.x + p.x * self.zoom,
            canvas_origin.y + self.pan.y + p.y * self.zoom,
        )
    }

    fn screen_to_world(&self, canvas_origin: Pos2, p: Pos2) -> Vec2 {
        Vec2::new(
            (p.x - canvas_origin.x - self.pan.x) / self.zoom,
            (p.y - canvas_origin.y - self.pan.y) / self.zoom,
        )
    }

    /// Automatically frame every node in the active module inside `canvas_rect`
    /// with comfortable padding so nothing is ever clipped off-screen.
    fn fit_view_to_canvas(&mut self, canvas_rect: Rect) {
        let m = self.current_module();
        if m.nodes.is_empty() {
            self.zoom = 1.0;
            self.pan = EguiVec2::new(28.0, 24.0);
            return;
        }
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        for n in &m.nodes {
            min_x = min_x.min(n.pos.x);
            min_y = min_y.min(n.pos.y);
            max_x = max_x.max(n.pos.x + n.size.x);
            max_y = max_y.max(n.pos.y + n.size.y);
        }
        let content_w = (max_x - min_x).max(120.0);
        let content_h = (max_y - min_y).max(100.0);
        let pad = 40.0;
        let avail_w = (canvas_rect.width() - pad * 2.0).max(160.0);
        let avail_h = (canvas_rect.height() - pad * 2.0).max(120.0);

        let fit_zoom = (avail_w / content_w).min(avail_h / content_h).clamp(0.35, 1.15);
        self.zoom = fit_zoom;

        let drawn_w = content_w * fit_zoom;
        let drawn_h = content_h * fit_zoom;
        let cx_off = (canvas_rect.width() - drawn_w) * 0.5;
        let cy_off = (canvas_rect.height() - drawn_h) * 0.5;
        self.pan = EguiVec2::new(cx_off - min_x * fit_zoom, cy_off - min_y * fit_zoom);
    }

    fn load_factory_patch(&mut self, patch_name: &str, auto_play: bool) {
        let has_pm = self.schematic.root.nodes.iter().any(|n| {
            matches!(n.kind, NodeKind::PresetManager { .. })
        });
        if !has_pm {
            self.schematic = starter_workstation_demo();
            self.current_file = None;
            self.nav_path.clear();
            self.selected.clear();
            self.pending_fit_view = true;
        }
        let chosen = {
            let mut found = None;
            for n in &mut self.schematic.root.nodes {
                if let NodeKind::PresetManager { presets, current } = &mut n.kind {
                    if let Some(idx) = presets
                        .iter()
                        .position(|p| p.name.eq_ignore_ascii_case(patch_name))
                    {
                        *current = idx;
                        found = Some(presets[idx].clone());
                    }
                    break;
                }
            }
            found
        };
        if let Some(entry) = chosen {
            self.schematic.root.apply_preset(&entry);
            if auto_play {
                for n in &mut self.schematic.root.nodes {
                    if let NodeKind::StepSequencer { playing, .. } = &mut n.kind {
                        *playing = true;
                    }
                }
            }
            self.status_msg = format!(
                "Loaded Factory Patch: {} (64-step 4-bar groove ready!)",
                entry.name
            );
        }
    }

    fn export_standalone(&mut self) {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let runner_name = if cfg!(windows) {
            "ff-runner.exe"
        } else {
            "ff-runner"
        };
        let runner_path = exe_dir.map(|d| d.join(runner_name));
        let Some(runner_bin) = runner_path.filter(|p| p.exists()) else {
            self.status_msg = format!(
                "Build `{}` first (`cargo build`) so standalone export has its runner template.",
                runner_name
            );
            return;
        };

        let default_name = self
            .schematic
            .title
            .to_lowercase()
            .replace(' ', "_");
        let dest = rfd::FileDialog::new()
            .set_title(format!("Export Standalone {} App", APP_NAME))
            .set_file_name(if cfg!(windows) {
                format!("{}.exe", default_name)
            } else {
                default_name
            })
            .save_file();

        if let Some(dest_path) = dest {
            match export_standalone_bundle(&self.schematic, &runner_bin, &dest_path) {
                Ok(()) => {
                    self.status_msg =
                        format!("Exported standalone executable: {}", dest_path.display());
                }
                Err(e) => {
                    self.status_msg = format!("Export failed: {}", e);
                }
            }
        }
    }

    fn plugin_template_path() -> Option<PathBuf> {
        let lib_name = if cfg!(target_os = "windows") {
            "ff_plugin.dll"
        } else if cfg!(target_os = "macos") {
            "libff_plugin.dylib"
        } else {
            "libff_plugin.so"
        };
        let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let p = exe_dir.join(lib_name);
        p.exists().then_some(p)
    }

    fn export_clap(&mut self) {
        let Some(lib_path) = Self::plugin_template_path() else {
            self.status_msg =
                "Build `ff-plugin` first (`cargo build --workspace`) to export CLAP plugins.".into();
            return;
        };
        let slug = self
            .schematic
            .title
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>();
        if let Some(mut dest) = rfd::FileDialog::new()
            .set_title(format!("Export CLAP Plugin ({})", APP_NAME))
            .add_filter("CLAP Audio Plugin", &["clap"])
            .set_file_name(format!("{}.clap", slug))
            .save_file()
        {
            if dest.extension().and_then(|e| e.to_str()) != Some("clap") {
                dest.set_extension("clap");
            }
            match export_clap_plugin(&self.schematic, &lib_path, &dest) {
                Ok(()) => {
                    self.status_msg = format!("Exported CLAP plugin: {}", dest.display());
                }
                Err(e) => self.status_msg = format!("CLAP export failed: {}", e),
            }
        }
    }

    fn export_vst3(&mut self) {
        let Some(lib_path) = Self::plugin_template_path() else {
            self.status_msg =
                "Build `ff-plugin` first (`cargo build --workspace`) to export VST3 plugins.".into();
            return;
        };
        let slug = self
            .schematic
            .title
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>();
        if let Some(mut dest) = rfd::FileDialog::new()
            .set_title(format!("Export VST3 Plugin Bundle ({})", APP_NAME))
            .set_file_name(format!("{}.vst3", slug))
            .save_file()
        {
            if dest.extension().and_then(|e| e.to_str()) != Some("vst3") {
                dest.set_extension("vst3");
            }
            match export_vst3_bundle(&self.schematic, &lib_path, &dest) {
                Ok(bin) => {
                    self.status_msg = format!(
                        "Exported VST3 bundle: {} ({})",
                        dest.display(),
                        bin.display()
                    );
                }
                Err(e) => self.status_msg = format!("VST3 export failed: {}", e),
            }
        }
    }
}

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Handle incoming live REST / MCP API commands from AI agents or ControlForge.
        self.poll_api();
        // Mirror sub-ms UDP/SHM MIDI & CC events visually onto on-screen keyboard/knobs.
        self.audio_engine
            .mirror_rt_events_to_schematic(&mut self.schematic);

        // Always-live evaluation tick (drives Pulsers, Lua Cards, probes, live I/O workers, and Blue/White audio DSP).
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64().min(0.1);
        self.last_tick = now;
        evaluate_schematic(&mut self.schematic, dt);
        self.io_engine.sync(&mut self.schematic);
        self.audio_telemetry = self.audio_engine.sync(&self.schematic);
        ctx.request_repaint_after(std::time::Duration::from_millis(16));

        // ── Top Menu Bar ──
        egui::TopBottomPanel::top("menu_bar").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.strong(format!("{} ", APP_NAME));
                ui.separator();

                ui.menu_button("File", |ui| {
                    if ui.button("New Blank Schematic").clicked() {
                        self.schematic = Schematic::new("Untitled");
                        self.current_file = None;
                        self.nav_path.clear();
                        self.selected.clear();
                        self.status_msg = "New blank schematic created.".into();
                        ui.close_menu();
                    }
                    if ui.button("Load Synth Workstation Demo (Seq + FX + Presets)").clicked() {
                        self.schematic = starter_workstation_demo();
                        self.current_file = None;
                        self.nav_path.clear();
                        self.selected.clear();
                        self.pending_fit_view = true;
                        self.status_msg = "Loaded Synth Workstation demo — hit PLAY or switch Wireless Presets!".into();
                        ui.close_menu();
                    }
                    if ui.button("Load Field Bench I/O Demo (Serial + TCP + CF)").clicked() {
                        self.schematic = starter_bench_io_demo();
                        self.current_file = None;
                        self.nav_path.clear();
                        self.selected.clear();
                        self.pending_fit_view = true;
                        self.status_msg = "Loaded Field Bench I/O demo (Modbus CRC-16 + TCP loopback + Serial COM + ControlForge).".into();
                        ui.close_menu();
                    }
                    if ui.button("Load 8-Voice Poly Synth Demo").clicked() {
                        self.schematic = starter_poly_synth_demo();
                        self.current_file = None;
                        self.nav_path.clear();
                        self.selected.clear();
                        self.pending_fit_view = true;
                        self.status_msg = "Loaded 8-Voice Poly Synth demo — play keys A..K or click piano!".into();
                        ui.close_menu();
                    }
                    if ui.button("Load Mono Drone Synth Demo").clicked() {
                        self.schematic = starter_synth_demo();
                        self.current_file = None;
                        self.nav_path.clear();
                        self.selected.clear();
                        self.pending_fit_view = true;
                        self.status_msg = "Loaded Live Mono Audio Synth demo.".into();
                        ui.close_menu();
                    }
                    if ui.button("Load Inclinometer Bench Demo").clicked() {
                        self.schematic = starter_inclinometer_demo();
                        self.current_file = None;
                        self.nav_path.clear();
                        self.selected.clear();
                        self.pending_fit_view = true;
                        self.status_msg = "Loaded Inclinometer bench demo.".into();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Open...").clicked() {
                        let filter = file_filter_name();
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter(&filter, &[FILE_EXT, "json"])
                            .pick_file()
                        {
                            match Schematic::load_from_file(&path) {
                                Ok(sc) => {
                                    self.schematic = sc;
                                    self.current_file = Some(path.clone());
                                    self.nav_path.clear();
                                    self.selected.clear();
                                    self.pending_fit_view = true;
                                    self.status_msg = format!("Opened {}", path.display());
                                }
                                Err(e) => self.status_msg = format!("Open failed: {}", e),
                            }
                        }
                        ui.close_menu();
                    }
                    if ui.button("Save").clicked() {
                        if let Some(path) = self.current_file.clone() {
                            match self.schematic.save_to_file(&path) {
                                Ok(()) => self.status_msg = format!("Saved {}", path.display()),
                                Err(e) => self.status_msg = format!("Save failed: {}", e),
                            }
                        } else if let Some(path) = rfd::FileDialog::new()
                            .add_filter(&file_filter_name(), &[FILE_EXT])
                            .set_file_name(format!("project.{}", FILE_EXT))
                            .save_file()
                        {
                            match self.schematic.save_to_file(&path) {
                                Ok(()) => {
                                    self.current_file = Some(path.clone());
                                    self.status_msg = format!("Saved {}", path.display());
                                }
                                Err(e) => self.status_msg = format!("Save failed: {}", e),
                            }
                        }
                        ui.close_menu();
                    }
                    if ui.button("Save As...").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter(&file_filter_name(), &[FILE_EXT])
                            .set_file_name(format!("project.{}", FILE_EXT))
                            .save_file()
                        {
                            match self.schematic.save_to_file(&path) {
                                Ok(()) => {
                                    self.current_file = Some(path.clone());
                                    self.status_msg = format!("Saved {}", path.display());
                                }
                                Err(e) => self.status_msg = format!("Save failed: {}", e),
                            }
                        }
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Export Standalone App (No Docs)...").clicked() {
                        self.export_standalone();
                        ui.close_menu();
                    }
                    if ui.button("Export CLAP Plugin (.clap)...").clicked() {
                        self.export_clap();
                        ui.close_menu();
                    }
                    if ui.button("Export VST3 Plugin (.vst3)...").clicked() {
                        self.export_vst3();
                        ui.close_menu();
                    }
                });

                ui.menu_button("Edit", |ui| {
                    if ui.button("Auto Layout & Fit").clicked() {
                        self.current_module_mut().auto_layout();
                        self.pending_fit_view = true;
                        self.status_msg = "Auto-laid out flow left-to-right and framed all nodes.".into();
                        ui.close_menu();
                    }
                    if ui.button("Fit All to View").clicked() {
                        self.pending_fit_view = true;
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Group Selected into Sub-Module").clicked() {
                        let sel: Vec<NodeId> = self.selected.iter().copied().collect();
                        if let Some(sub_id) = self.current_module_mut().group_selection(&sel, "Sub-Module") {
                            self.selected.clear();
                            self.selected.insert(sub_id);
                            self.status_msg = "Grouped selection into Sub-Module.".into();
                        }
                        ui.close_menu();
                    }
                    if ui.button("Delete Selected (Del)").clicked() {
                        let sel: Vec<NodeId> = self.selected.drain().collect();
                        let m = self.current_module_mut();
                        for id in sel {
                            m.remove_node(id);
                        }
                        ui.close_menu();
                    }
                });

                ui.menu_button("Factory Patches", |ui| {
                    let groups: &[(&str, &[&str])] = &[
                        (
                            "Acid & Bass",
                            &[
                                "Acid Starter",
                                "Classic 303 Squelch",
                                "Dark Berlin Techno",
                                "Deep Sub Dub",
                            ],
                        ),
                        (
                            "Pads & Leads",
                            &[
                                "Super Saw Pad",
                                "80s Brass Stab",
                                "Fat Detuned Hoover",
                                "Cyber Shimmer HP",
                                "Ambient Space Swell",
                            ],
                        ),
                        (
                            "Arps & Keys",
                            &[
                                "Synthwave Pluck Arp",
                                "Dreamy Lo-Fi Keys",
                                "Rotary Organ Groove",
                                "Glass Marimba",
                            ],
                        ),
                        (
                            "Experimental & FX",
                            &[
                                "West-Coast Fold",
                                "Screaming Rez Lead",
                                "Hollow Bandpass Funk",
                            ],
                        ),
                    ];
                    for (gi, (cat, items)) in groups.iter().enumerate() {
                        if gi > 0 {
                            ui.separator();
                        }
                        ui.label(egui::RichText::new(*cat).strong().color(Color32::from_rgb(138, 198, 255)));
                        for &pname in *items {
                            if ui.button(pname).clicked() {
                                self.load_factory_patch(pname, true);
                                ui.close_menu();
                            }
                        }
                    }
                });

                ui.separator();
                ui.selectable_value(&mut self.view_mode, ViewMode::Schematic, "Schematic");
                ui.selectable_value(&mut self.view_mode, ViewMode::FrontPanel, "Front Panel");

                if self.view_mode == ViewMode::FrontPanel {
                    ui.separator();
                    ui.checkbox(&mut self.panel_edit_mode, "Edit Panel Layout");
                }

                // ── Live Stereo WAV Recorder & Player Controls ──
                ui.separator();
                let is_rec = self.audio_telemetry.recording;
                let is_play = self.audio_telemetry.playing_back;
                let rec_btn = egui::Button::new(
                    egui::RichText::new(if is_rec { "REC *" } else { "Rec" })
                        .strong()
                        .color(if is_rec {
                            Color32::WHITE
                        } else {
                            Color32::from_rgb(248, 120, 120)
                        }),
                )
                .fill(if is_rec {
                    Color32::from_rgb(185, 32, 32)
                } else {
                    Color32::from_rgb(38, 26, 30)
                });
                if ui
                    .add(rec_btn)
                    .on_hover_text("Record live stereo synth audio")
                    .clicked()
                {
                    if is_rec {
                        let s = self.audio_engine.stop_recording();
                        self.status_msg = format!("Stopped recording ({:.1}s captured).", s);
                    } else {
                        self.audio_engine.start_recording();
                        self.status_msg = "Recording live stereo audio...".into();
                    }
                }
                if ui
                    .small_button(if is_play { "Stop" } else { "Play" })
                    .on_hover_text("Play or stop recorded/loaded WAV audio")
                    .clicked()
                {
                    if is_play || is_rec {
                        self.audio_engine.stop_recording();
                        self.audio_engine.stop_playback();
                        self.status_msg = "Recorder/player stopped.".into();
                    } else {
                        match self.audio_engine.start_playback() {
                            Ok(s) => {
                                self.status_msg = format!("Playing back {:.1}s stereo audio...", s);
                            }
                            Err(e) => self.status_msg = e,
                        }
                    }
                }
                let time_txt = if is_play {
                    format!(
                        "{:.1}/{:.1}s",
                        self.audio_telemetry.playback_secs, self.audio_telemetry.recorded_secs
                    )
                } else {
                    format!("{:.1}s", self.audio_telemetry.recorded_secs)
                };
                ui.monospace(time_txt);
                if ui
                    .small_button("Save WAV")
                    .on_hover_text("Save recorded stereo audio to a 16-bit .wav file")
                    .clicked()
                {
                    let def_name = format!(
                        "{}.wav",
                        self.schematic.title.to_lowercase().replace(' ', "_")
                    );
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("WAV Audio", &["wav"])
                        .set_file_name(def_name)
                        .save_file()
                    {
                        match self.audio_engine.save_wav(&path) {
                            Ok((_, sr, secs)) => {
                                self.status_msg = format!(
                                    "Saved {:.1}s stereo WAV ({} Hz): {}",
                                    secs,
                                    sr,
                                    path.display()
                                );
                            }
                            Err(e) => self.status_msg = format!("WAV save failed: {}", e),
                        }
                    }
                }
                if ui
                    .small_button("Load WAV")
                    .on_hover_text("Load a .wav file into the studio player")
                    .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("WAV Audio", &["wav"])
                        .pick_file()
                    {
                        match self.audio_engine.load_wav(&path) {
                            Ok((_, sr, secs)) => {
                                self.status_msg = format!(
                                    "Loaded {:.1}s WAV ({} Hz) — hit Play! ({})",
                                    secs,
                                    sr,
                                    path.display()
                                );
                            }
                            Err(e) => self.status_msg = format!("WAV load failed: {}", e),
                        }
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Export App").clicked() {
                        self.export_standalone();
                    }
                    if ui
                        .small_button("Docs / API")
                        .on_hover_text("Open built-in Docusaurus Docs, OpenAPI 3.1 Explorer & MCP guide")
                        .clicked()
                    {
                        self.open_docs_in_browser();
                    }
                    ui.separator();
                    if ui
                        .small_button("Tidy")
                        .on_hover_text("Auto-layout nodes left-to-right with zero overlap & fit all")
                        .clicked()
                    {
                        self.current_module_mut().auto_layout();
                        self.pending_fit_view = true;
                        self.status_msg = "Tidy layout applied and fitted to view.".into();
                    }
                    if ui
                        .small_button("Fit All")
                        .on_hover_text("Frame every node inside the visible canvas")
                        .clicked()
                    {
                        self.pending_fit_view = true;
                    }
                    ui.add(egui::Slider::new(&mut self.zoom, 0.35..=2.0).text("Zoom"));
                    if ui.small_button("100%").clicked() {
                        self.zoom = 1.0;
                        self.pan = EguiVec2::new(24.0, 20.0);
                    }
                });
            });
        });

        // ── Bottom Status Bar ──
        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let (dot_rect, _) = ui.allocate_exact_size(EguiVec2::new(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 4.5, Color32::from_rgb(76, 214, 126));
                ui.colored_label(Color32::from_rgb(76, 214, 126), "LIVE");
                ui.separator();
                ui.label(&self.status_msg);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let m = self.current_module();
                    ui.label(format!(
                        "{} nodes · {} wires",
                        m.nodes.len(),
                        m.wires.len()
                    ));
                    if let Some(srv) = &self.api_server {
                        ui.separator();
                        ui.colored_label(
                            Color32::from_rgb(168, 130, 255),
                            format!("API/MCP :{}", srv.port),
                        );
                    }
                    let rt = self.audio_engine.rt_sync_status();
                    if let Some(up) = rt.udp_port {
                        ui.separator();
                        let rx_total = rt.udp_packets_rx + rt.shm_events_rx;
                        ui.colored_label(
                            Color32::from_rgb(80, 224, 180),
                            format!("RT UDP :{} · SHM ({})", up, rx_total),
                        );
                    }
                    ui.separator();
                    let audio_col = if self.audio_telemetry.active {
                        Color32::from_rgb(92, 182, 255)
                    } else {
                        Color32::from_rgb(176, 152, 92)
                    };
                    ui.colored_label(
                        audio_col,
                        format!(
                            "Audio: {} ({} Hz)",
                            self.audio_telemetry.device_name, self.audio_telemetry.sample_rate
                        ),
                    );
                });
            });
        });

        // ── Left Dual-Axis Toolbox ──
        if self.view_mode == ViewMode::Schematic {
            egui::SidePanel::left("toolbox")
                .default_width(248.0)
                .min_width(210.0)
                .max_width(320.0)
                .resizable(true)
                .show(ctx, |ui| {
                    ui.set_max_width(248.0);
                    self.draw_toolbox(ui);
                });
        }

        // ── Top Live Minimap Hierarchy Breadcrumb Strip ──
        egui::TopBottomPanel::top("minimap_strip")
            .exact_height(88.0)
            .show(ctx, |ui| {
                self.draw_minimap_strip(ui);
            });

        // ── Main Workspace (Schematic Canvas OR Front Panel) ──
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(24, 29, 36)))
            .show(ctx, |ui| match self.view_mode {
                ViewMode::Schematic => self.draw_schematic_canvas(ui),
                ViewMode::FrontPanel => self.draw_front_panel(ui),
            });

        // Keyboard shortcuts (Delete selected)
        if ctx.input(|i| i.key_pressed(egui::Key::Delete)) && !ctx.wants_keyboard_input() {
            let sel: Vec<NodeId> = self.selected.drain().collect();
            let m = self.current_module_mut();
            for id in sel {
                m.remove_node(id);
            }
        }
    }
}

impl StudioApp {
    fn draw_toolbox(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        // Search box with one-click clear (x)
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search_query)
                    .hint_text("Search components...")
                    .desired_width(ui.available_width() - 28.0),
            );
            if ui.small_button("×").clicked() {
                self.search_query.clear();
            }
        });

        ui.add_space(4.0);
        // Pin-type filter row (FlowStone-style data-type filter icons)
        ui.horizontal_wrapped(|ui| {
            let types = [
                PinType::Float,
                PinType::Int,
                PinType::Bool,
                PinType::String,
                PinType::Trigger,
                PinType::View,
                PinType::Audio,
                PinType::Poly,
                PinType::Midi,
            ];
            for ty in types {
                let active = self.pin_filter == Some(ty);
                let col = pin_color(ty);
                let btn = egui::Button::new(
                    egui::RichText::new(ty.short_label())
                        .strong()
                        .color(if active { Color32::BLACK } else { Color32::WHITE }),
                )
                .fill(if active {
                    col
                } else {
                    Color32::from_rgb(42, 49, 60)
                })
                .min_size(EguiVec2::new(24.0, 22.0));
                if ui.add(btn).on_hover_text(ty.display_name()).clicked() {
                    self.pin_filter = if active { None } else { Some(ty) };
                }
            }
        });

        ui.add_space(4.0);
        // Category pills
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(self.active_category.is_none(), "All")
                .clicked()
            {
                self.active_category = None;
            }
            for &cat in Category::ALL {
                if ui
                    .selectable_label(self.active_category == Some(cat), cat.label())
                    .clicked()
                {
                    self.active_category = Some(cat);
                }
            }
        });

        ui.separator();

        let query = self.search_query.trim().to_ascii_lowercase();
        let items = catalog();

        egui::ScrollArea::vertical().show(ui, |ui| {
            for (idx, item) in items.iter().enumerate() {
                if let Some(cat) = self.active_category {
                    if item.category != cat {
                        continue;
                    }
                }
                if let Some(pty) = self.pin_filter {
                    if !item.pin_types.contains(&pty) {
                        continue;
                    }
                }
                if !query.is_empty()
                    && !item.name.to_ascii_lowercase().contains(&query)
                    && !item.summary.to_ascii_lowercase().contains(&query)
                {
                    continue;
                }

                let card = egui::Frame::NONE
                    .fill(Color32::from_rgb(34, 40, 50))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(56, 66, 80)))
                    .corner_radius(5.0)
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong(item.name);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    for &pty in item.pin_types {
                                        let c = pin_color(pty);
                                        ui.colored_label(c, pty.short_label());
                                    }
                                },
                            );
                        });
                        ui.small(
                            egui::RichText::new(item.summary)
                                .color(Color32::from_rgb(156, 170, 188)),
                        );
                    });

                let resp = ui.interact(
                    card.response.rect,
                    ui.id().with(("tb_item", idx)),
                    Sense::click_and_drag(),
                );
                if resp.drag_started() {
                    self.dragging_catalog_idx = Some(idx);
                }
                if resp.clicked() {
                    // Quick click places component neatly near current view center.
                    let offset = (self.current_module().nodes.len() as f32 % 8.0) * 24.0;
                    let world_pos = Vec2::new(
                        (180.0 - self.pan.x) / self.zoom + offset,
                        (120.0 - self.pan.y) / self.zoom + offset,
                    );
                    let node = (item.builder)(world_pos);
                    let new_id = self.current_module_mut().add_node(node);
                    self.selected.clear();
                    self.selected.insert(new_id);
                    self.status_msg = format!("Placed {}", item.name);
                }
                ui.add_space(4.0);
            }
        });
    }

    fn draw_minimap_strip(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(6.0);
            // Collect breadcrumb levels: [Top, child1, child2, ...]
            let mut jump_to: Option<usize> = None;
            let depth = self.nav_path.len();

            for level in 0..=depth {
                let slice = &self.nav_path[..level];
                let Some(m) = self.schematic.module_at(slice) else {
                    break;
                };
                let is_current = level == depth;
                let (thumb_rect, resp) =
                    ui.allocate_exact_size(EguiVec2::new(112.0, 74.0), Sense::click());
                let painter = ui.painter_at(thumb_rect);

                painter.rect_filled(
                    thumb_rect,
                    4.0,
                    if is_current {
                        Color32::from_rgb(36, 46, 62)
                    } else {
                        Color32::from_rgb(26, 32, 42)
                    },
                );
                painter.rect_stroke(
                    thumb_rect,
                    4.0,
                    Stroke::new(
                        if is_current { 2.0 } else { 1.0 },
                        if is_current {
                            Color32::from_rgb(86, 174, 246)
                        } else {
                            Color32::from_rgb(64, 76, 92)
                        },
                    ),
                    StrokeKind::Inside,
                );

                // Miniature schematic preview inside the thumbnail!
                let plot = thumb_rect.shrink2(EguiVec2::new(6.0, 14.0));
                if !m.nodes.is_empty() {
                    let mut min_x = f32::MAX;
                    let mut min_y = f32::MAX;
                    let mut max_x = f32::MIN;
                    let mut max_y = f32::MIN;
                    for n in &m.nodes {
                        min_x = min_x.min(n.pos.x);
                        min_y = min_y.min(n.pos.y);
                        max_x = max_x.max(n.pos.x + n.size.x);
                        max_y = max_y.max(n.pos.y + n.size.y);
                    }
                    let span_x = (max_x - min_x).max(200.0);
                    let span_y = (max_y - min_y).max(140.0);
                    let scale = (plot.width() / span_x).min(plot.height() / span_y);

                    for w in &m.wires {
                        if let (Some(a), Some(b)) = (m.node(w.from_node), m.node(w.to_node)) {
                            let pa = Pos2::new(
                                plot.left() + (a.pos.x + a.size.x - min_x) * scale,
                                plot.top() + (a.pos.y + a.size.y * 0.5 - min_y) * scale,
                            );
                            let pb = Pos2::new(
                                plot.left() + (b.pos.x - min_x) * scale,
                                plot.top() + (b.pos.y + b.size.y * 0.5 - min_y) * scale,
                            );
                            painter.line_segment(
                                [pa, pb],
                                Stroke::new(1.0, Color32::from_rgb(76, 186, 108)),
                            );
                        }
                    }
                    for n in &m.nodes {
                        let r = Rect::from_min_size(
                            Pos2::new(
                                plot.left() + (n.pos.x - min_x) * scale,
                                plot.top() + (n.pos.y - min_y) * scale,
                            ),
                            EguiVec2::new((n.size.x * scale).max(3.0), (n.size.y * scale).max(3.0)),
                        );
                        painter.rect_filled(r, 1.0, Color32::from_rgb(168, 188, 212));
                    }
                }

                painter.text(
                    Pos2::new(thumb_rect.left() + 6.0, thumb_rect.bottom() - 8.0),
                    Align2::LEFT_CENTER,
                    &m.name,
                    FontId::proportional(10.5),
                    Color32::from_rgb(218, 228, 240),
                );

                if resp.clicked() && !is_current {
                    jump_to = Some(level);
                }

                if level < depth {
                    ui.label(egui::RichText::new("→").size(16.0).color(Color32::from_rgb(120, 140, 166)));
                }
            }

            if let Some(level) = jump_to {
                self.nav_path.truncate(level);
                self.selected.clear();
                self.pending_fit_view = true;
            }
        });
    }

    fn draw_schematic_canvas(&mut self, ui: &mut Ui) {
        let canvas_rect = ui.available_rect_before_wrap();
        if self.pending_fit_view && canvas_rect.width() > 64.0 && canvas_rect.height() > 64.0 {
            self.fit_view_to_canvas(canvas_rect);
            self.pending_fit_view = false;
        }
        let canvas_resp = ui.allocate_rect(canvas_rect, Sense::click_and_drag());
        let origin = canvas_rect.min;

        // Pan with middle-drag or right-drag on canvas
        if canvas_resp.dragged_by(egui::PointerButton::Middle)
            || canvas_resp.dragged_by(egui::PointerButton::Secondary)
        {
            self.pan += canvas_resp.drag_delta();
        }
        // Scroll wheel zoom toward cursor
        if canvas_resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let old_zoom = self.zoom;
                self.zoom = (self.zoom * (1.0 + scroll * 0.0015)).clamp(0.45, 2.2);
                if let Some(cursor) = ui.input(|i| i.pointer.hover_pos()) {
                    let rel = cursor - origin - self.pan;
                    self.pan -= rel * (self.zoom / old_zoom - 1.0);
                }
            }
        }
        if canvas_resp.clicked() {
            self.selected.clear();
            self.renaming_node = None;
        }

        // Handle dropping a dragged Toolbox item onto the canvas
        if let Some(cat_idx) = self.dragging_catalog_idx {
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                    if canvas_rect.contains(pos) {
                        let world = self.screen_to_world(origin, pos);
                        let item = &catalog()[cat_idx];
                        let node = (item.builder)(world);
                        let id = self.current_module_mut().add_node(node);
                        self.selected.clear();
                        self.selected.insert(id);
                        self.status_msg = format!("Dropped {}", item.name);
                    }
                }
                self.dragging_catalog_idx = None;
            }
        }

        // Draw subtle engineering grid
        let painter = ui.painter_at(canvas_rect);
        let step = 24.0 * self.zoom;
        let offset_x = self.pan.x.rem_euclid(step);
        let offset_y = self.pan.y.rem_euclid(step);
        let grid_col = Color32::from_rgb(34, 41, 50);
        let mut x = canvas_rect.left() + offset_x;
        while x < canvas_rect.right() {
            painter.line_segment(
                [Pos2::new(x, canvas_rect.top()), Pos2::new(x, canvas_rect.bottom())],
                Stroke::new(1.0, grid_col),
            );
            x += step;
        }
        let mut y = canvas_rect.top() + offset_y;
        while y < canvas_rect.bottom() {
            painter.line_segment(
                [Pos2::new(canvas_rect.left(), y), Pos2::new(canvas_rect.right(), y)],
                Stroke::new(1.0, grid_col),
            );
            y += step;
        }

        // Precompute pin screen positions for drawing wires
        let header_h = 20.0 * self.zoom;
        let pin_r = (6.5 * self.zoom).clamp(4.5, 9.0);
        let mut out_pin_pos: std::collections::HashMap<(NodeId, usize), (Pos2, PinType)> =
            std::collections::HashMap::new();
        let mut in_pin_pos: std::collections::HashMap<(NodeId, usize), (Pos2, PinType)> =
            std::collections::HashMap::new();

        {
            let m = self.current_module();
            for n in &m.nodes {
                let top_left = self.world_to_screen(origin, n.pos);
                let sz = EguiVec2::new(n.size.x * self.zoom, n.size.y * self.zoom);
                let rect = Rect::from_min_size(top_left, sz);
                let ins = n.input_pins();
                for (i, p) in ins.iter().enumerate() {
                    let py = rect.top() + header_h + 12.0 * self.zoom + i as f32 * 18.0 * self.zoom;
                    in_pin_pos.insert((n.id, i), (Pos2::new(rect.left(), py), p.ty));
                }
                let outs = n.output_pins();
                for (i, p) in outs.iter().enumerate() {
                    let py = rect.top() + header_h + 12.0 * self.zoom + i as f32 * 18.0 * self.zoom;
                    out_pin_pos.insert((n.id, i), (Pos2::new(rect.right(), py), p.ty));
                }
            }

            // Draw directional smooth Bezier wires
            for w in &m.wires {
                if let (Some(&(p1, ty)), Some(&(p2, _))) = (
                    out_pin_pos.get(&(w.from_node, w.from_pin)),
                    in_pin_pos.get(&(w.to_node, w.to_pin)),
                ) {
                    draw_wire(&painter, p1, p2, pin_color(ty), 2.2 * self.zoom);
                }
            }
        }

        // Rubber-band wire currently being dragged
        if let Some(dw) = self.dragging_wire {
            if let Some(&(p1, _)) = out_pin_pos.get(&(dw.from_node, dw.from_pin)) {
                if let Some(cursor) = ui.input(|i| i.pointer.hover_pos()) {
                    draw_wire(&painter, p1, cursor, pin_color(dw.ty), 2.4 * self.zoom);
                }
            }
        }

        // Draw every node & handle live interactions
        let mut pending_enter_sub: Option<NodeId> = None;
        let mut pending_delete: Vec<NodeId> = Vec::new();
        let mut pending_connect: Option<(NodeId, usize, NodeId, usize)> = None;
        let mut pending_disconnect_in: Option<(NodeId, usize)> = None;
        let mut pending_group = false;
        let mut pending_preset: Option<PresetAction> = None;
        let zoom = self.zoom;
        let pan = self.pan;

        let node_ids: Vec<NodeId> = self.current_module().nodes.iter().map(|n| n.id).collect();
        for node_id in node_ids {
            let (node_rect, is_selected, ins, outs, is_sub, show_panel, label_copy) = {
                let m = self.current_module();
                let Some(n) = m.node(node_id) else {
                    continue;
                };
                let tl = Pos2::new(origin.x + pan.x + n.pos.x * zoom, origin.y + pan.y + n.pos.y * zoom);
                let r = Rect::from_min_size(tl, EguiVec2::new(n.size.x * zoom, n.size.y * zoom));
                (
                    r,
                    self.selected.contains(&node_id),
                    n.input_pins(),
                    n.output_pins(),
                    matches!(n.kind, NodeKind::SubModule { .. }),
                    n.show_on_panel,
                    n.label.clone(),
                )
            };

            let header_rect = Rect::from_min_max(
                node_rect.min,
                Pos2::new(node_rect.right(), node_rect.top() + header_h),
            );
            let body_rect = Rect::from_min_max(
                Pos2::new(node_rect.left(), node_rect.top() + header_h),
                node_rect.max,
            );

            // Node card frame
            let border_col = if is_selected {
                Color32::from_rgb(92, 182, 255)
            } else {
                Color32::from_rgb(70, 82, 98)
            };
            painter.rect_filled(node_rect, 5.0 * zoom, Color32::from_rgb(36, 43, 54));
            painter.rect_filled(
                header_rect,
                egui::CornerRadius {
                    nw: (5.0 * zoom) as u8,
                    ne: (5.0 * zoom) as u8,
                    sw: 0,
                    se: 0,
                },
                if is_selected {
                    Color32::from_rgb(46, 74, 108)
                } else {
                    Color32::from_rgb(46, 54, 68)
                },
            );
            painter.rect_stroke(
                node_rect,
                5.0 * zoom,
                Stroke::new(if is_selected { 2.0 } else { 1.0 }, border_col),
                StrokeKind::Outside,
            );

            // Header title & drag handle
            painter.text(
                Pos2::new(header_rect.left() + 8.0 * zoom, header_rect.center().y),
                Align2::LEFT_CENTER,
                &label_copy,
                FontId::proportional((11.5 * zoom).max(8.5)),
                Color32::from_rgb(230, 238, 248),
            );

            // Tiny 'P' Front Panel badge in bottom-right corner
            if show_panel {
                let p_badge = Rect::from_min_max(
                    Pos2::new(node_rect.right() - 16.0 * zoom, node_rect.bottom() - 15.0 * zoom),
                    Pos2::new(node_rect.right() - 3.0 * zoom, node_rect.bottom() - 3.0 * zoom),
                );
                painter.rect_filled(p_badge, 2.0, Color32::from_rgb(54, 108, 166));
                painter.text(
                    p_badge.center(),
                    Align2::CENTER_CENTER,
                    "P",
                    FontId::monospace((8.5 * zoom).max(7.0)),
                    Color32::WHITE,
                );
            }

            let hdr_resp = ui.interact(
                header_rect,
                ui.id().with(("node_hdr", node_id)),
                Sense::click_and_drag(),
            );
            if hdr_resp.clicked() {
                if ui.input(|i| i.modifiers.shift) {
                    if !self.selected.remove(&node_id) {
                        self.selected.insert(node_id);
                    }
                } else {
                    self.selected.clear();
                    self.selected.insert(node_id);
                }
            }
            if hdr_resp.dragged_by(egui::PointerButton::Primary) {
                let delta = hdr_resp.drag_delta() / zoom;
                if let Some(n) = self.current_module_mut().node_mut(node_id) {
                    n.pos.x += delta.x;
                    n.pos.y += delta.y;
                }
            }
            if hdr_resp.double_clicked() && is_sub {
                pending_enter_sub = Some(node_id);
            }

            // Live widget body
            let audio_snapshot = self.audio_telemetry.clone();
            let serial_ports = self.io_engine.available_ports.clone();
            if let Some(n) = self.current_module_mut().node_mut(node_id) {
                if let Some(act) = draw_node_body(ui, n, body_rect, true, zoom, &audio_snapshot, &serial_ports) {
                    pending_preset = Some(act);
                }
            }
            if is_sub {
                let sub_resp = ui.interact(body_rect, ui.id().with(("sub_dbl", node_id)), Sense::click());
                if sub_resp.double_clicked() {
                    pending_enter_sub = Some(node_id);
                }
            }

            // Draw input pins + connect target / right-click disconnect
            for (i, pin) in ins.iter().enumerate() {
                if let Some(&(pos, ty)) = in_pin_pos.get(&(node_id, i)) {
                    let col = pin_color(ty);
                    painter.circle_filled(pos, pin_r, col);
                    painter.circle_stroke(pos, pin_r, Stroke::new(1.2, Color32::from_rgb(16, 20, 26)));
                    painter.text(
                        pos,
                        Align2::CENTER_CENTER,
                        ty.short_label(),
                        FontId::monospace((8.5 * zoom).max(7.0)),
                        Color32::BLACK,
                    );
                    let hit = Rect::from_center_size(pos, EguiVec2::splat(pin_r * 2.6));
                    let resp = ui.interact(hit, ui.id().with(("in_pin", node_id, i)), Sense::click());
                    if resp.secondary_clicked() {
                        pending_disconnect_in = Some((node_id, i));
                    }
                    if let Some(dw) = self.dragging_wire {
                        if ui.input(|inp| inp.pointer.any_released()) {
                            if let Some(p) = ui.input(|inp| inp.pointer.interact_pos()) {
                                if hit.contains(p) {
                                    pending_connect = Some((dw.from_node, dw.from_pin, node_id, i));
                                }
                            }
                        }
                    }
                    resp.on_hover_text(format!("{} ({})", pin.name, ty.display_name()));
                }
            }

            // Draw output pins + drag start
            for (i, pin) in outs.iter().enumerate() {
                if let Some(&(pos, ty)) = out_pin_pos.get(&(node_id, i)) {
                    let col = pin_color(ty);
                    painter.circle_filled(pos, pin_r, col);
                    painter.circle_stroke(pos, pin_r, Stroke::new(1.2, Color32::from_rgb(16, 20, 26)));
                    painter.text(
                        pos,
                        Align2::CENTER_CENTER,
                        ty.short_label(),
                        FontId::monospace((8.5 * zoom).max(7.0)),
                        Color32::BLACK,
                    );
                    let hit = Rect::from_center_size(pos, EguiVec2::splat(pin_r * 2.6));
                    let resp = ui.interact(
                        hit,
                        ui.id().with(("out_pin", node_id, i)),
                        Sense::click_and_drag(),
                    );
                    if resp.drag_started() {
                        self.dragging_wire = Some(DragWire {
                            from_node: node_id,
                            from_pin: i,
                            ty,
                        });
                    }
                    resp.on_hover_text(format!("{} ({}) — drag to wire", pin.name, ty.display_name()));
                }
            }

            // FlowStone-style floating action bar directly under the selected node
            if is_selected && self.selected.len() == 1 {
                let bar_rect = Rect::from_min_size(
                    Pos2::new(node_rect.left(), node_rect.bottom() + 6.0),
                    EguiVec2::new(260.0, 26.0),
                );
                let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar_rect));
                egui::Frame::NONE
                    .fill(Color32::from_rgb(24, 30, 40))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(86, 146, 214)))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(5, 2))
                    .show(&mut bar_ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.small_button("×").on_hover_text("Delete").clicked() {
                                pending_delete.push(node_id);
                            }
                            if ui
                                .selectable_label(show_panel, "P")
                                .on_hover_text("Show on Front Panel")
                                .clicked()
                            {
                                if let Some(n) = self.current_module_mut().node_mut(node_id) {
                                    n.show_on_panel = !n.show_on_panel;
                                }
                            }
                            if ui.small_button("Rename").clicked() {
                                self.renaming_node = Some((node_id, label_copy.clone()));
                            }
                            if is_sub && ui.small_button("Enter →").clicked() {
                                pending_enter_sub = Some(node_id);
                            }
                            if !is_sub && ui.small_button("Group").on_hover_text("Wrap in Sub-Module").clicked() {
                                pending_group = true;
                            }
                        });
                    });
            }
        }

        // Clear wire drag on mouse release
        if ui.input(|i| i.pointer.any_released()) {
            self.dragging_wire = None;
        }

        // Apply deferred mutations cleanly
        if let Some((fn_id, fp, tn_id, tp)) = pending_connect {
            match self.current_module_mut().connect(fn_id, fp, tn_id, tp) {
                Ok(_) => self.status_msg = "Connected wire.".into(),
                Err(e) => self.status_msg = e,
            }
        }
        if let Some((nid, pin)) = pending_disconnect_in {
            self.current_module_mut().disconnect_input(nid, pin);
            self.status_msg = "Disconnected wire.".into();
        }
        for id in pending_delete {
            self.current_module_mut().remove_node(id);
            self.selected.remove(&id);
        }
        if pending_group {
            let sel: Vec<NodeId> = self.selected.iter().copied().collect();
            if let Some(sub_id) = self.current_module_mut().group_selection(&sel, "Sub-Module") {
                self.selected.clear();
                self.selected.insert(sub_id);
            }
        }
        if let Some(sub_id) = pending_enter_sub {
            self.nav_path.push(sub_id);
            self.selected.clear();
            self.pending_fit_view = true;
        }
        if let Some(act) = pending_preset {
            if let Some(msg) = handle_preset_action(self.current_module_mut(), act) {
                self.status_msg = msg;
            }
        }

        // Inline rename modal if active
        if let Some((rid, mut buf)) = self.renaming_node.take() {
            let mut keep = true;
            egui::Window::new("Rename Component")
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.text_edit_singleline(&mut buf);
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            if let Some(n) = self.current_module_mut().node_mut(rid) {
                                n.label = buf.clone();
                                if let NodeKind::SubModule { module } = &mut n.kind {
                                    module.name = buf.clone();
                                }
                            }
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            if keep {
                self.renaming_node = Some((rid, buf));
            }
        }
    }

    fn draw_front_panel(&mut self, ui: &mut Ui) {
        let edit_mode = self.panel_edit_mode;
        let audio = self.audio_telemetry.clone();
        let serial_ports = self.io_engine.available_ports.clone();
        let m = self.current_module_mut();
        render_module_front_panel(ui, m, edit_mode, &audio, &serial_ports);
    }
}

/// Draw a FlowStone-style framed Front Panel containing all `show_on_panel` (`P`)
/// controls of `module`. Shared identically between Studio and standalone `ff-runner`.
pub fn render_module_front_panel(
    ui: &mut Ui,
    module: &mut Module,
    edit_layout: bool,
    audio: &AudioTelemetry,
    serial_ports: &[String],
) {
    let avail = ui.available_rect_before_wrap();
    let panel_sz = EguiVec2::new(module.panel_size.x, module.panel_size.y);
    let panel_rect = Rect::from_center_size(avail.center(), panel_sz);

    let painter = ui.painter_at(avail);
    let bg = parse_hex_color(&module.panel_bg, Color32::from_rgb(22, 38, 58));
    painter.rect_filled(panel_rect, 10.0, bg);
    painter.rect_stroke(
        panel_rect,
        10.0,
        Stroke::new(2.0, Color32::from_rgb(82, 126, 174)),
        StrokeKind::Outside,
    );

    let ids: Vec<NodeId> = module
        .nodes
        .iter()
        .filter(|n| n.show_on_panel)
        .map(|n| n.id)
        .collect();
    let mut pending_preset: Option<PresetAction> = None;

    for id in ids {
        let Some(n) = module.node_mut(id) else {
            continue;
        };
        let widget_rect = Rect::from_min_size(
            Pos2::new(panel_rect.left() + n.panel_pos.x, panel_rect.top() + n.panel_pos.y),
            EguiVec2::new(n.size.x, n.size.y),
        );

        let show_title = !matches!(n.kind, NodeKind::Label { .. });
        let body_rect = if show_title {
            let hdr_h = 18.0;
            painter.text(
                Pos2::new(widget_rect.center().x, widget_rect.top() + 8.0),
                Align2::CENTER_CENTER,
                &n.label,
                FontId::proportional(11.0),
                Color32::from_rgb(198, 218, 240),
            );
            Rect::from_min_max(
                Pos2::new(widget_rect.left(), widget_rect.top() + hdr_h),
                widget_rect.max,
            )
        } else {
            widget_rect
        };

        if edit_layout {
            painter.rect_stroke(
                widget_rect,
                4.0,
                Stroke::new(1.2, Color32::from_rgb(240, 200, 68)),
                StrokeKind::Outside,
            );
            let _ = draw_node_body(ui, n, body_rect, false, 1.0, audio, serial_ports);
            let resp = ui.interact(
                widget_rect,
                ui.id().with(("fp_drag", id)),
                Sense::drag(),
            );
            if resp.dragged() {
                let d = resp.drag_delta();
                n.panel_pos.x = (n.panel_pos.x + d.x).clamp(4.0, panel_sz.x - n.size.x - 4.0);
                n.panel_pos.y = (n.panel_pos.y + d.y).clamp(4.0, panel_sz.y - n.size.y - 4.0);
            }
        } else if let Some(act) = draw_node_body(ui, n, body_rect, true, 1.0, audio, serial_ports) {
            pending_preset = Some(act);
        }
    }

    if let Some(act) = pending_preset {
        let _ = handle_preset_action(module, act);
    }
}

fn handle_preset_action(module: &mut Module, action: PresetAction) -> Option<String> {
    match action {
        PresetAction::Select(pid, idx) => {
            let chosen = {
                let n = module.node_mut(pid)?;
                if let NodeKind::PresetManager { presets, current } = &mut n.kind {
                    if idx >= presets.len() {
                        return None;
                    }
                    *current = idx;
                    presets[idx].clone()
                } else {
                    return None;
                }
            };
            module.apply_preset(&chosen);
            Some(format!("Recalled preset: {}", chosen.name))
        }
        PresetAction::Prev(pid) | PresetAction::Next(pid) => {
            let dir: isize = if matches!(action, PresetAction::Prev(_)) { -1 } else { 1 };
            let chosen = {
                let n = module.node_mut(pid)?;
                if let NodeKind::PresetManager { presets, current } = &mut n.kind {
                    if presets.is_empty() {
                        return None;
                    }
                    let len = presets.len() as isize;
                    *current = ((*current as isize + dir).rem_euclid(len)) as usize;
                    presets[*current].clone()
                } else {
                    return None;
                }
            };
            module.apply_preset(&chosen);
            Some(format!("Recalled preset: {}", chosen.name))
        }
        PresetAction::SaveCurrent(pid) => {
            let cur_name = {
                let n = module.node(pid)?;
                if let NodeKind::PresetManager { presets, current } = &n.kind {
                    presets
                        .get(*current)
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| "User 1".into())
                } else {
                    return None;
                }
            };
            let snap = module.capture_preset(cur_name.clone());
            if let Some(n) = module.node_mut(pid) {
                if let NodeKind::PresetManager { presets, current } = &mut n.kind {
                    if *current < presets.len() {
                        presets[*current] = snap;
                    } else {
                        presets.push(snap);
                        *current = presets.len() - 1;
                    }
                }
            }
            Some(format!("Saved preset: {}", cur_name))
        }
        PresetAction::AddNew(pid) => {
            let next_num = {
                let n = module.node(pid)?;
                if let NodeKind::PresetManager { presets, .. } = &n.kind {
                    presets.len() + 1
                } else {
                    return None;
                }
            };
            let name = format!("User {}", next_num);
            let snap = module.capture_preset(name.clone());
            if let Some(n) = module.node_mut(pid) {
                if let NodeKind::PresetManager { presets, current } = &mut n.kind {
                    presets.push(snap);
                    *current = presets.len() - 1;
                }
            }
            Some(format!("Created preset: {}", name))
        }
        PresetAction::SaveSeq(sid) => {
            let pat = {
                let n = module.node(sid)?;
                if let NodeKind::StepSequencer {
                    bpm,
                    step_count,
                    gate_ratio,
                    steps_active,
                    steps_note,
                    steps_accent,
                    ..
                } = &n.kind
                {
                    ff_engine::SeqPatternFile {
                        bpm: *bpm,
                        step_count: *step_count,
                        gate_ratio: *gate_ratio,
                        steps_active: steps_active.clone(),
                        steps_note: steps_note.clone(),
                        steps_accent: steps_accent.clone(),
                    }
                } else {
                    return None;
                }
            };
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Save Sequencer Pattern")
                .add_filter("Sequencer Pattern", &["ffseq.json", "json"])
                .set_file_name("pattern.ffseq.json")
                .save_file()
            {
                match pat.save_to_file(&path) {
                    Ok(()) => Some(format!("Saved sequencer pattern: {}", path.display())),
                    Err(e) => Some(format!("Sequencer save failed: {}", e)),
                }
            } else {
                None
            }
        }
        PresetAction::LoadSeq(sid) => {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Load Sequencer Pattern")
                .add_filter("Sequencer Pattern", &["ffseq.json", "json"])
                .pick_file()
            {
                match ff_engine::SeqPatternFile::load_from_file(&path) {
                    Ok(pat) => {
                        if let Some(n) = module.node_mut(sid) {
                            if let NodeKind::StepSequencer {
                                bpm,
                                step_count,
                                gate_ratio,
                                steps_active,
                                steps_note,
                                steps_accent,
                                current_step,
                                ..
                            } = &mut n.kind
                            {
                                *bpm = pat.bpm;
                                *step_count = pat.step_count;
                                *gate_ratio = pat.gate_ratio;
                                *steps_active = pat.steps_active;
                                *steps_note = pat.steps_note;
                                *steps_accent = pat.steps_accent;
                                *current_step = 0;
                            }
                        }
                        Some(format!("Loaded sequencer pattern: {}", path.display()))
                    }
                    Err(e) => Some(format!("Sequencer load failed: {}", e)),
                }
            } else {
                None
            }
        }
    }
}

fn draw_wire(painter: &egui::Painter, p1: Pos2, p2: Pos2, color: Color32, width: f32) {
    let dx = ((p2.x - p1.x).abs() * 0.45).clamp(32.0, 140.0);
    let c1 = Pos2::new(p1.x + dx, p1.y);
    let c2 = Pos2::new(p2.x - dx, p2.y);

    let steps = 24usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let mt = 1.0 - t;
        let x = mt * mt * mt * p1.x
            + 3.0 * mt * mt * t * c1.x
            + 3.0 * mt * t * t * c2.x
            + t * t * t * p2.x;
        let y = mt * mt * mt * p1.y
            + 3.0 * mt * mt * t * c1.y
            + 3.0 * mt * t * t * c2.y
            + t * t * t * p2.y;
        pts.push(Pos2::new(x, y));
    }
    painter.add(Shape::line(pts.clone(), Stroke::new(width, color)));

    // Small directional arrowhead just before p2
    if pts.len() >= 3 {
        let tip = pts[pts.len() - 1];
        let prev = pts[pts.len() - 3];
        let dir = (tip - prev).normalized();
        let perp = EguiVec2::new(-dir.y, dir.x);
        let arrow_len = 8.5;
        let arrow_w = 4.2;
        let base = tip - dir * arrow_len;
        painter.add(Shape::convex_polygon(
            vec![tip, base + perp * arrow_w, base - perp * arrow_w],
            color,
            Stroke::NONE,
        ));
    }
}

/// Launch a standalone Front Panel player window (used by `ff-runner`).
/// Note: Standalone binaries NEVER embed the Docs Portal (`docs_html = None`),
/// and automatically expose the live ControlForge MIDI/Audio REST + MCP API
/// (default port `7425`, override via `FF_API_PORT` / `--api-port <N>`, or disable via `--no-api`).
pub fn run_standalone_panel(mut schematic: Schematic) -> eframe::Result<()> {
    let win_w = (schematic.root.panel_size.x + 48.0).max(360.0);
    let win_h = (schematic.root.panel_size.y + 72.0).max(284.0);
    let title = schematic.title.clone();

    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([win_w, win_h]),
        ..Default::default()
    };

    evaluate_schematic(&mut schematic, 0.016);
    let mut audio_engine = AudioEngine::start();
    let audio_telemetry = audio_engine.sync(&schematic);
    let mut io_engine = IoEngine::new();
    io_engine.sync(&mut schematic);

    let api_port = parse_standalone_api_port();

    eframe::run_native(
        &title,
        opts,
        Box::new(move |cc| {
            let egui_ctx = cc.egui_ctx.clone();
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || egui_ctx.request_repaint());
            let api_server = api_port.and_then(|p| ApiServer::start(p, None, Some(wake)).ok());
            if let Some(srv) = &api_server {
                eprintln!("Standalone API/MCP live at {} (docs omitted)", srv.base_url);
            }
            Ok(Box::new(StandalonePlayer {
                schematic,
                last_tick: Instant::now(),
                audio_engine,
                audio_telemetry,
                io_engine,
                api_server,
            }))
        }),
    )
}

/// Run a standalone exported schematic completely headless (no GUI window) as a
/// zero-docs ControlForge audio/MIDI microservice with sub-16ms REST/MCP loop.
pub fn run_standalone_headless(mut schematic: Schematic) {
    let port = parse_standalone_api_port().unwrap_or(7425);
    evaluate_schematic(&mut schematic, 0.016);
    let mut audio_engine = AudioEngine::start();
    let mut audio_telemetry = audio_engine.sync(&schematic);
    let mut io_engine = IoEngine::new();
    io_engine.sync(&mut schematic);

    let api_server = ApiServer::start(port, None, None).expect("Failed to bind headless API port");
    eprintln!(
        "Headless standalone runtime '{}' live at {} (Audio: {} {} Hz, docs omitted)",
        schematic.title, api_server.base_url, audio_telemetry.device_name, audio_telemetry.sample_rate
    );

    let mut last_tick = Instant::now();
    let mut nav = Vec::new();
    let mut is_fp = true;
    let mut fit = false;
    let mut status = String::new();
    loop {
        for call in api_server.rx.try_iter() {
            let mut lctx = LiveContext {
                schematic: &mut schematic,
                nav_path: &mut nav,
                audio: &audio_telemetry,
                audio_engine: &mut audio_engine,
                is_front_panel: &mut is_fp,
                pending_fit_view: &mut fit,
                status_msg: &mut status,
            };
            let resp = match call.kind {
                ApiCallKind::Operation { tool, args } => execute_operation(&mut lctx, &tool, &args),
                ApiCallKind::McpJsonRpc { req } => {
                    OpResponse::ok(handle_mcp_jsonrpc(&mut lctx, &req))
                }
            };
            let _ = call.reply.send(resp);
        }
        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f64().min(0.1);
        last_tick = now;
        audio_engine.mirror_rt_events_to_schematic(&mut schematic);
        evaluate_schematic(&mut schematic, dt);
        io_engine.sync(&mut schematic);
        audio_telemetry = audio_engine.sync(&schematic);
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
}

fn parse_standalone_api_port() -> Option<u16> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--no-api") {
        return None;
    }
    for i in 0..args.len() {
        if args[i] == "--api-port" {
            if let Some(p) = args.get(i + 1).and_then(|s| s.parse::<u16>().ok()) {
                return Some(p);
            }
        }
    }
    if let Ok(v) = std::env::var("FF_API_PORT") {
        if let Ok(p) = v.parse::<u16>() {
            return Some(p);
        }
    }
    Some(7425)
}

struct StandalonePlayer {
    schematic: Schematic,
    last_tick: Instant,
    audio_engine: AudioEngine,
    audio_telemetry: AudioTelemetry,
    io_engine: IoEngine,
    api_server: Option<ApiServer>,
}

impl eframe::App for StandalonePlayer {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(srv) = &self.api_server {
            let pending: Vec<_> = srv.rx.try_iter().collect();
            if !pending.is_empty() {
                let mut nav = Vec::new();
                let mut is_fp = true;
                let mut fit = false;
                let mut status = String::new();
                for call in pending {
                    let mut lctx = LiveContext {
                        schematic: &mut self.schematic,
                        nav_path: &mut nav,
                        audio: &self.audio_telemetry,
                        audio_engine: &mut self.audio_engine,
                        is_front_panel: &mut is_fp,
                        pending_fit_view: &mut fit,
                        status_msg: &mut status,
                    };
                    let resp = match call.kind {
                        ApiCallKind::Operation { tool, args } => {
                            execute_operation(&mut lctx, &tool, &args)
                        }
                        ApiCallKind::McpJsonRpc { req } => {
                            OpResponse::ok(handle_mcp_jsonrpc(&mut lctx, &req))
                        }
                    };
                    let _ = call.reply.send(resp);
                }
            }
        }

        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64().min(0.1);
        self.last_tick = now;
        self.audio_engine
            .mirror_rt_events_to_schematic(&mut self.schematic);
        evaluate_schematic(&mut self.schematic, dt);
        self.io_engine.sync(&mut self.schematic);
        self.audio_telemetry = self.audio_engine.sync(&self.schematic);
        ctx.request_repaint_after(std::time::Duration::from_millis(16));

        let serial_ports = self.io_engine.available_ports.clone();
        let rt_st = self.audio_engine.rt_sync_status();
        egui::TopBottomPanel::bottom("standalone_status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::from_rgb(76, 214, 126), "LIVE");
                ui.separator();
                ui.label(format!(
                    "Audio: {} ({} Hz)",
                    self.audio_telemetry.device_name, self.audio_telemetry.sample_rate
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(srv) = &self.api_server {
                        ui.colored_label(
                            Color32::from_rgb(168, 130, 255),
                            format!("API/MCP :{} (no docs)", srv.port),
                        );
                    }
                    if let Some(up) = rt_st.udp_port {
                        ui.separator();
                        ui.colored_label(
                            Color32::from_rgb(80, 224, 180),
                            format!(
                                "RT UDP :{} · SHM ({})",
                                up,
                                rt_st.udp_packets_rx + rt_st.shm_events_rx
                            ),
                        );
                    }
                });
            });
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(16, 22, 30)))
            .show(ctx, |ui| {
                render_module_front_panel(
                    ui,
                    &mut self.schematic.root,
                    false,
                    &self.audio_telemetry,
                    &serial_ports,
                );
            });
    }
}
