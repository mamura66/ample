mod human;
mod scan;
mod strings;
mod views;
mod volume;

use ac_core::catalog;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use strings::{catalog_load_failed, too_many_paths, unknown_command, unknown_option, SCAN_HELP, TOP_LEVEL_HELP};

fn main() -> ExitCode {
    #[cfg(not(debug_assertions))]
    env::remove_var("AC_DATA_HOME");
    ac_core::data_home::use_original_app_folders();
    let args: Vec<String> = env::args().skip(1).collect();

    if args.is_empty() {
        print!("{TOP_LEVEL_HELP}");
        return ExitCode::SUCCESS;
    }

    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            print!("{TOP_LEVEL_HELP}");
            ExitCode::SUCCESS
        }
        "scan" => run_scan_command(&args[1..]),
        "explain" => views::explain(&args[1..]),
        other => {
            eprintln!("{}", unknown_command(other));
            ExitCode::from(2)
        }
    }
}

struct ScanArgs {
    path: Option<PathBuf>,
    json: bool,
}

fn parse_scan_args(args: &[String]) -> Result<ScanArgs, String> {
    let mut path = None;
    let mut json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            other if other.starts_with('-') => return Err(unknown_option(other)),
            other => {
                if path.is_some() {
                    return Err(too_many_paths(other));
                }
                path = Some(PathBuf::from(other));
            }
        }
    }
    Ok(ScanArgs { path, json })
}

fn run_scan_command(args: &[String]) -> ExitCode {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print!("{SCAN_HELP}");
        return ExitCode::SUCCESS;
    }

    let parsed = match parse_scan_args(args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };

    let root = match parsed.path {
        Some(path) => path,
        None => match ac_core::data_home::user_home() {
            Some(home) => home,
            None => {
                eprintln!("ample scan: could not determine your home directory; pass a path to scan instead.");
                return ExitCode::FAILURE;
            }
        },
    };

    let catalog = match catalog::load_catalog_dir(&catalog_dir()) {
        Ok(catalog) => catalog,
        Err(err) => {
            eprintln!("{}", catalog_load_failed(&err.to_string()));
            return ExitCode::FAILURE;
        }
    };

    let started = Instant::now();
    let walk_result = scan::walk_with_progress(root.clone(), !parsed.json);
    let duration_ms = started.elapsed().as_millis() as u64;

    let report = scan::perform_scan(&root, &catalog, &walk_result, duration_ms);

    if parsed.json {
        match serde_json::to_string_pretty(&report) {
            Ok(json) => println!("{json}"),
            Err(err) => {
                eprintln!("ample scan: failed to encode the result as JSON: {err}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        print!("{}", human::render(&report));
    }

    ExitCode::SUCCESS
}

fn catalog_dir() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(dir) = env::var_os("AC_CATALOG_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(installed) = installed_catalog_dir() {
        return installed;
    }
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../catalog"))
}

fn installed_catalog_dir() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?.canonicalize().ok()?;
    let prefix = exe.parent()?.parent()?;
    let dir = prefix.join("share").join("ample").join("catalog");
    dir.is_dir().then_some(dir)
}
