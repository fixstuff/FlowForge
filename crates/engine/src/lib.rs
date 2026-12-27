#![recursion_limit = "256"]

pub mod api_ops;
pub mod audio;
pub mod brand;
pub mod demo;
pub mod dictionary;
pub mod dsp_code;
pub mod eval;
pub mod graph;
pub mod http_server;
pub mod io_rt;
pub mod lua_rt;
pub mod rt_sync;
pub mod types;
pub mod wav;

pub use api_ops::{
    build_openapi_spec, execute_operation, handle_mcp_jsonrpc, operation_registry, LiveContext,
    OpMeta, OpResponse,
};
pub use audio::{
    AudioEngine, AudioTelemetry, DriveMode, FilterMode, OscWave, PluginAudioRuntime,
    PluginParamSpec, SCOPE_LEN,
};
pub use brand::{file_filter_name, APP_NAME, APP_TAGLINE, APP_VERSION, FILE_EXT};
pub use dictionary::{build_function_dictionary, FunctionDictionary};
pub use dsp_code::{compile_dsp_code, CompiledDspProgram};
pub use eval::evaluate_schematic;
pub use graph::{
    catalog, export_clap_plugin, export_standalone_bundle, export_vst3_bundle, make_node,
    read_embedded_bundle, ArpMode, CatalogItem, Module, Node, NodeId, NodeKind, PinDef,
    PresetEntry, PresetVal, Schematic, SeqPatternFile, Vec2, Wire, WireId,
};
pub use http_server::{ApiCall, ApiCallKind, ApiServer};
pub use io_rt::{format_hex_bytes, list_serial_ports, parse_hex_bytes, IoEngine};
pub use rt_sync::{RtMidiEvent, RtSyncBus, RtSyncStatus, ShmBlock, SHM_MAGIC};
pub use types::{Category, DrawCmd, PinType, Value};
pub use wav::{read_wav_stereo, write_wav_stereo};
