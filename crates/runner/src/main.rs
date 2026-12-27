use std::path::PathBuf;

use ff_engine::brand::APP_NAME;
use ff_engine::demo::starter_inclinometer_demo;
use ff_engine::{read_embedded_bundle, Schematic};

fn main() -> eframe::Result<()> {
    let headless = std::env::args().any(|a| a == "--headless");

    // 1. Check if this executable has an embedded schematic bundle appended to itself.
    let sc = if let Ok(exe) = std::env::current_exe() {
        if let Ok(Some(embedded)) = read_embedded_bundle(&exe) {
            Some(embedded)
        } else {
            None
        }
    } else {
        None
    };

    // 2. Otherwise check for an explicit .ffp file path argument (ignoring flags).
    let sc = sc.unwrap_or_else(|| {
        let mut file_arg: Option<String> = None;
        let mut iter = std::env::args().skip(1);
        while let Some(arg) = iter.next() {
            if arg == "--api-port" {
                let _ = iter.next();
                continue;
            }
            if !arg.starts_with("--") {
                file_arg = Some(arg);
                break;
            }
        }
        if let Some(arg) = file_arg {
            let p = PathBuf::from(arg);
            Schematic::load_from_file(&p).unwrap_or_else(|e| {
                eprintln!("{} runner failed to load {}: {}", APP_NAME, p.display(), e);
                starter_inclinometer_demo()
            })
        } else {
            starter_inclinometer_demo()
        }
    });

    if headless {
        ff_studio::run_standalone_headless(sc);
        return Ok(());
    }

    ff_studio::run_standalone_panel(sc)
}
