use ac_core::catalog::{Catalog, Rule};
use ac_core::scan::ItemReport;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use crate::human::format_bytes;
use crate::strings;
use crate::scan;


struct Args {
    positional: Option<String>,
    flags: Vec<String>,
    values: HashMap<String, String>,
}

impl Args {
    fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|held| held == flag)
    }
}

fn parse(command: &str, args: &[String], flags: &[&str], valued: &[&str]) -> Result<Args, ExitCode> {
    let mut parsed = Args {
        positional: None,
        flags: Vec::new(),
        values: HashMap::new(),
    };
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if valued.contains(&arg.as_str()) {
            let Some(value) = args.get(index + 1) else {
                eprintln!("{}", strings::unknown_option_for(command, arg));
                return Err(ExitCode::from(2));
            };
            parsed.values.insert(arg.clone(), value.clone());
            index += 2;
            continue;
        }
        if flags.contains(&arg.as_str()) {
            parsed.flags.push(arg.clone());
        } else if arg.starts_with('-') {
            eprintln!("{}", strings::unknown_option_for(command, arg));
            return Err(ExitCode::from(2));
        } else if parsed.positional.is_none() {
            parsed.positional = Some(arg.clone());
        } else {
            eprintln!("{}", strings::unknown_option_for(command, arg));
            return Err(ExitCode::from(2));
        }
        index += 1;
    }
    Ok(parsed)
}

pub(crate) fn wants_help(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "-h" || arg == "--help")
}

fn home() -> PathBuf {
    ac_core::data_home::user_home().unwrap_or_else(|| PathBuf::from("/"))
}

pub(crate) fn expand(raw: Option<&str>) -> PathBuf {
    match raw {
        None => home(),
        Some("~") => home(),
        Some(text) if text.starts_with("~/") => home().join(&text[2..]),
        Some(text) => {
            let path = PathBuf::from(text);
            if path.is_absolute() {
                path
            } else {
                std::env::current_dir().map(|dir| dir.join(&path)).unwrap_or(path)
            }
        }
    }
}

pub(crate) fn tilde(path: &str) -> String {
    let home = home().to_string_lossy().into_owned();
    match path.strip_prefix(&home) {
        Some(rest) => format!("~{rest}"),
        None => path.to_string(),
    }
}

fn print_json(value: &Value) -> ExitCode {
    match serde_json::to_string_pretty(value) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(1)
        }
    }
}

pub(crate) fn load_catalog() -> Result<Catalog, ExitCode> {
    ac_core::catalog::load_catalog_dir(&crate::catalog_dir()).map_err(|err| {
        eprintln!("{}", strings::catalog_load_failed(&err.to_string()));
        ExitCode::from(1)
    })
}

fn rule<'a>(catalog: &'a Catalog, id: &str) -> Option<&'a Rule> {
    catalog.rules().iter().find(|rule| rule.id == id)
}

fn walk(root: &Path, quiet: bool) -> (ac_core::walker::WalkResult, u64) {
    let started = Instant::now();
    let walked = scan::walk_with_progress(root.to_path_buf(), !quiet);
    (walked, started.elapsed().as_millis() as u64)
}

pub fn explain(args: &[String]) -> ExitCode {
    if wants_help(args) {
        print!("{}", strings::EXPLAIN_HELP);
        return ExitCode::SUCCESS;
    }
    let parsed = match parse("explain", args, &["--json"], &[]) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let Some(raw) = parsed.positional.as_deref() else {
        print!("{}", strings::EXPLAIN_HELP);
        return ExitCode::from(2);
    };
    let path = expand(Some(raw));
    if std::fs::symlink_metadata(&path).is_err() {
        eprintln!("ample explain: nothing exists at {}", tilde(&path.to_string_lossy()));
        return ExitCode::from(1);
    }
    let catalog = match load_catalog() {
        Ok(catalog) => catalog,
        Err(code) => return code,
    };
    let (walked, duration_ms) = walk(&path, true);
    let report = scan::perform_scan(&path, &catalog, &walked, duration_ms);
    let mut items: Vec<&ItemReport> = report.items.iter().collect();
    items.sort_by(|left, right| right.bytes.cmp(&left.bytes));

    if parsed.has("--json") {
        let explained: Vec<Value> = items
            .iter()
            .map(|item| {
                let found = rule(&catalog, &item.rule_id);
                json!({
                    "path": item.path,
                    "bytes": item.bytes,
                    "ruleId": item.rule_id,
                    "disposition": item.disposition,
                    "lastUsed": item.last_used,
                    "what": found.map(|rule| rule.explain.what.clone()),
                    "comesBack": found.map(|rule| rule.explain.regenerates),
                    "ifRemoved": found.and_then(|rule| rule.explain.regenerate_cost.clone()),
                    "consequence": found.map(|rule| rule.explain.consequence.clone()),
                })
            })
            .collect();
        return print_json(&json!({ "path": path, "bytes": walked.deduplicated_size_on_disk(), "matches": explained }));
    }

    let shown = tilde(&path.to_string_lossy());
    println!("{:<60}  {:>9}", shown, format_bytes(walked.deduplicated_size_on_disk()));
    println!();
    if items.is_empty() {
        println!("  Nothing in the catalog matches this. That means AmpleCapacity does not know");
        println!("  how it could be made again, so it is never offered for clearing.");
        return ExitCode::SUCCESS;
    }
    for item in items.iter().take(5) {
        let Some(found) = rule(&catalog, &item.rule_id) else {
            continue;
        };
        if items.len() > 1 {
            println!("  {}  {}", format_bytes(item.bytes), tilde(&item.path));
        }
        println!("  What it is      {}", found.explain.what);
        if let Some(owner) = found.owner_app.as_ref() {
            println!("  What made it    {}", owner.name);
        }
        let if_removed = found
            .explain
            .regenerate_cost
            .clone()
            .unwrap_or_else(|| found.explain.consequence.clone());
        println!("  If removed      {if_removed}");
        if let Some(when) = item.last_used.as_deref() {
            println!("  Last used       {}", when.chars().take(10).collect::<String>());
        }
        let verdict = if found.explain.regenerates {
            "Comes back on its own if removed"
        } else {
            "Does not come back on its own"
        };
        println!("  Verdict         {verdict} ({})", item.disposition);
        println!("  Rule            {}", found.id);
        println!();
    }
    if items.len() > 5 {
        println!("  … {} more matches inside. See them with --json.", items.len() - 5);
    }
    ExitCode::SUCCESS
}
