use bevy::app::AppExit;
mod frontier_city;
use std::{ffi::OsString, path::Path};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn check_core() -> Result<(), String> {
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let kit: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join("kit.json"))
        .map_err(|_| "Enable the pre-CU era core in the launcher.")?).map_err(|_| "Invalid era core receipt.")?;
    if kit["id"] != "mod-core-pre-cu" || kit["version"] != "0.1.0" || kit["era"] != "pre-cu" {
        return Err("City Planner requires the enabled pre-CU core 0.1.0.".into());
    }
    let registered = || -> Option<std::path::PathBuf> {
        let file = std::fs::read(root.join(".local/client.json")).ok()?;
        let data: serde_json::Value = serde_json::from_slice(file.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(&file)).ok()?;
        Some(data["executable"].as_str()?.into())
    };
    let client = std::env::var_os("SWG_CORE_CLIENT").map(std::path::PathBuf::from)
        .or_else(registered).unwrap_or_else(|| root.join(format!("poc-client{}",std::env::consts::EXE_SUFFIX)));
    if !client.is_absolute() || !client.is_file() { return Err("Install and select the Galaxies Reborn core client.".into()); }
    let mut probe = std::process::Command::new(client);
    #[cfg(windows)] { use std::os::windows::process::CommandExt; probe.creation_flags(0x08000000); }
    let result = probe.arg("--desktop-launcher-version").output().map_err(|_| "Cannot start the core client.")?;
    if !result.status.success() || !matches!(String::from_utf8_lossy(&result.stdout).trim(), "swg-desktop-launcher/1" | "swg-desktop-launcher/2") {
        return Err("The selected Galaxies Reborn core client is incompatible.".into());
    }
    Ok(())
}

fn main() -> AppExit {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|f| f != "--frontier-city-version") && let Err(message) = check_core() { eprintln!("{message}"); return AppExit::error(); }
    match args.as_slice() {
        [flag] if flag == "--frontier-city-version" => {
            println!("swg-frontier-city/2");
            AppExit::Success
        }
        [flag] if flag == "--frontier-city" => frontier_city::run(),
        [flag, path] if flag == "--visit-city" => frontier_city::run_scene(Some(Path::new(path))),
        [flag, path] if flag == "--import-city-charter" => {
            frontier_city::import_charter(Path::new(path))
        }
        [flag, path] if flag == "--register-city" => {
            let result = std::env::current_dir()
                .map_err(|e| e.to_string())
                .and_then(|root| frontier_city::import_saved(&root, Path::new(path)))
                .and_then(|saved| serde_json::to_string(&saved).map_err(|e| e.to_string()));
            match result {
                Ok(path) => {
                    println!("{path}");
                    AppExit::Success
                }
                Err(e) => {
                    eprintln!("{e}");
                    AppExit::error()
                }
            }
        }
        _ => {
            eprintln!("Open City Planner through Launch SWG.");
            AppExit::error()
        }
    }
}
