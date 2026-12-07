pub const TOP_LEVEL_HELP: &str = "\
ample — see what is taking space on your Mac

Finds the files on this Mac that your own tools can make again: build caches,
container disks, model weights and more. It explains each one. It only reads:
this program never deletes, moves or changes a file.

USAGE:
    ample <COMMAND> [OPTIONS]

COMMANDS:
    scan        Measure what can be made again
    explain     Say what one folder or file is, and whether it comes back

Run `ample <COMMAND> --help` for the options of one command.

AmpleCapacity Z is the paid app built on the same catalog. It can also move
what the scan finds, with seven days to put it back: https://amplecapacity.com
";

pub const SCAN_HELP: &str = "\
ample scan — measure reclaimable space

USAGE:
    ample scan [PATH] [--json]

ARGS:
    PATH    Directory to scan. Defaults to your home directory.

OPTIONS:
    --json        Print the full result as JSON on stdout, with no progress output.
    -h, --help    Print this help.

Progress is written to stderr; results are written to stdout, so
`ample scan --json > out.json` is always valid.

This only reads. It never deletes, moves or changes a file.
";

pub fn unknown_command(command: &str) -> String {
    format!("ample: unrecognized command '{command}'\n\nRun `ample --help` for usage.")
}

pub fn unknown_option(option: &str) -> String {
    format!("ample scan: unrecognized option '{option}'\n\nRun `ample scan --help` for usage.")
}

pub fn too_many_paths(extra: &str) -> String {
    format!("ample scan: only one path can be scanned at a time, got an extra argument '{extra}'\n\nRun `ample scan --help` for usage.")
}

pub fn catalog_load_failed(reason: &str) -> String {
    format!("ample scan: could not load the catalog: {reason}")
}

pub fn scanning_line(path: &str, elapsed_secs: f64) -> String {
    format!("\rScanning {path} … {elapsed_secs:.1}s")
}

pub fn clear_line(width: usize) -> String {
    format!("\r{}\r", " ".repeat(width))
}

pub const TIER_LABEL_SAFE: &str = "Safe";

pub const TIER_LABEL_ASK: &str = "Ask me";

pub const ESTIMATE_CAVEAT: &str = "This total may be higher than what you would actually get back. Some files here could share disk space with other files, a filesystem feature Apple calls cloning, and there is no cheap way to tell which ones do. What is below is what this scanner can see, not a promise of what you would recover.";

pub fn category_display_name(id: &str) -> &'static str {
    match id {
        "apple-developer" => "Apple developer",
        "containers" => "Containers",
        "ai-models" => "AI models",
        "package-caches" => "Package caches",
        "system-leftovers" => "System leftovers",
        "photos-videos" => "Photos and videos",
        "downloads" => "Downloads",
        "iphone-backups" => "iPhone backups",
        "app-caches" => "App caches",
        "mail-attachments" => "Mail attachments",
        "trash-installers" => "Trash and installers",
        _ => "Other",
    }
}

pub fn unknown_option_for(command: &str, option: &str) -> String {
    format!("ample {command}: unrecognized option '{option}'\n\nRun `ample {command} --help` for usage.")
}

pub const EXPLAIN_HELP: &str = "\
ample explain — what one folder or file is

USAGE:
    ample explain <PATH> [--json]
";

pub const GET_IT_BACK: &str = "Get this space back, with seven days to put anything back, in AmpleCapacity Z: https://amplecapacity.com";
