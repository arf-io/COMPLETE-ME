//! Report what the calling shell knows and inspect completion state without generating it.
use crate::{extras, probe, util};
use serde_json::{json, Value};

const HELP: &str = "usage: complete-me doctor [--shell fish|bash|zsh] [--command CMD | --line LEFT-OF-CURSOR] [--json]";

fn basename(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

pub(crate) fn run(args: &[String]) -> i32 {
    let a = util::Args::parse(args, &["--shell", "--command", "--line", "--binding", "--handler"]);
    if a.has("--help") || a.has("-h") {
        println!("{HELP}");
        return 0;
    }
    let line = a.value("--line").map(|line| extras::split_line(&line));
    let cmd = a
        .value("--command")
        .or_else(|| line.as_ref().and_then(|line| line.words.first().cloned()));
    let name = cmd.as_deref().map(basename).unwrap_or("");
    if !name.is_empty() && !probe::safe_name(name) {
        eprintln!("complete-me doctor: invalid command name");
        return 2;
    }
    if a.has("--target-only") {
        println!("{name}");
        return 0;
    }
    let explicit_shell = a.value("--shell");
    let inferred_shell = std::env::var("SHELL").ok();
    let shell = explicit_shell
        .as_deref()
        .or_else(|| inferred_shell.as_deref().map(basename))
        .unwrap_or("unknown");
    if explicit_shell.is_some() && !matches!(shell, "fish" | "bash" | "zsh") {
        eprintln!("{HELP}");
        return 2;
    }
    // The shell's part of complete-me calls with both. Without them it was not asked.
    let asked = a.has("--binding") || a.has("--handler");
    let binding = status(a.value("--binding"), &["complete-me", "native", "custom", "unbound"]);
    let handler = status(
        a.value("--handler"),
        &["generated", "native", "live-adapter", "loader", "none"],
    );
    let cache_root = util::cache_home().join("complete-me");
    let file = match shell {
        "fish" => Some(cache_root.join("fish").join(format!("{name}.fish"))),
        "bash" => Some(cache_root.join("bash").join(name)),
        "zsh" => Some(cache_root.join("zsh").join(format!("{name}.zsh"))),
        _ => None,
    }
    .filter(|_| !name.is_empty());
    let cache = file.as_ref().map(|file| {
        let metadata = file.metadata().ok().filter(|m| m.is_file());
        let age = metadata
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .map(|d| d.as_secs());
        json!({"path": file, "present": metadata.is_some(), "age_seconds": age, "loaded": handler == "generated"})
    });
    let live = line
        .as_ref()
        .map(|line| crate::live::diagnose(&line.words, &line.cur, &line.scope));
    let advice = (!asked).then(|| not_asked(shell, explicit_shell.is_some()));
    let report = json!({
        "advice": advice,
        "version": crate::VERSION, "shell": shell, "binding": binding, "handler": handler,
        "command": name, "cache": cache, "live": live,
        "help_sandbox": match probe::sandbox() {
            Some(probe::Sandbox::Bwrap(_)) => "bubblewrap-configured",
            Some(probe::Sandbox::Seatbelt(_)) => "seatbelt-configured",
            None => "help-fallback",
        },
    });
    if a.has("--json") {
        println!("{report}");
    } else {
        summary(&report);
    }
    // With --shell the question was about the files on disk, and that is answered.
    i32::from(!asked && explicit_shell.is_none())
}

/// Where the installer puts the line that loads complete-me in SHELL.
fn start_file(shell: &str) -> Option<std::path::PathBuf> {
    match shell {
        "fish" => Some(util::config_home().join("fish/conf.d/complete_me.fish")),
        "bash" => Some(util::home().join(".bashrc")),
        "zsh" => Some(util::home().join(".zshrc")),
        _ => None,
    }
}

/// What it means that the shell's part of complete-me did not answer, and what to do.
fn not_asked(shell: &str, on_purpose: bool) -> String {
    if on_purpose {
        return format!("This looked at the files only. For Tab itself, run `complete-me doctor` in {shell}, without --shell.");
    }
    let Some(file) = start_file(shell) else {
        return "This shell is none that complete-me has a part for: it knows fish, Bash and zsh.".into();
    };
    let marker = format!("/complete_me.{shell}");
    let line = std::fs::read_to_string(&file).unwrap_or_default().lines().map(str::trim)
        .find(|line| !line.starts_with('#') && line.contains(&marker)).map(String::from);
    let cause = format!("complete-me's part for {shell} did not answer. If it is not loaded in this shell, Tab is not complete-me's here.");
    let cure = match line {
        Some(_) if shell == "fish" => format!("{} loads it. Open a new terminal, or run:\n    source {}", file.display(), util::fq(&file.to_string_lossy())),
        Some(line) => format!("{} loads it. Open a new terminal, or run:\n    {line}", file.display()),
        None => format!("{} has no line that loads it. Run the installer again: ./install.sh in the folder of complete-me.", file.display()),
    };
    format!("{cause}\n{cure}\n(The shell is taken from $SHELL. If you are in another one, or called complete-me with `command`, this says nothing of it.)")
}

fn status(value: Option<String>, accepted: &[&str]) -> String {
    value
        .filter(|value| accepted.contains(&value.as_str()))
        .unwrap_or_else(|| "unknown".into())
}

fn summary(report: &Value) {
    let string = |v: &Value| v.as_str().unwrap_or_default().to_string();
    println!(
        "COMPLETE-ME {} · {}",
        string(&report["version"]),
        string(&report["shell"])
    );
    if report["advice"].is_null() {
        println!("Tab binding   {}", string(&report["binding"]));
        println!("Shell handler {}", string(&report["handler"]));
    }
    println!("Help probe    {}", match report["help_sandbox"].as_str() {
        Some("bubblewrap-configured") => "fenced in by bubblewrap: no network, and nothing of yours is written",
        Some("seatbelt-configured") => "fenced in by sandbox-exec: no network, and nothing of yours is written",
        _ => "no sandbox: many programs are not run at all, and scripts are only read",
    });
    if let Some(cache) = report["cache"].as_object() {
        println!(
            "Cache         {} ({})",
            string(&cache["path"]),
            if cache["loaded"] == true {
                "loaded"
            } else if cache["present"] == true {
                "present"
            } else {
                "missing"
            }
        );
    }
    if let Some(live) = report["live"].as_object() {
        println!(
            "Live lookup   {} · {} candidates · {} ms",
            string(&live["status"]),
            live["matches"],
            live["elapsed_ms"]
        );
        for source in live["sources"].as_array().into_iter().flatten() {
            let scope = source["selectors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ");
            println!(
                "  {} {} {} {}",
                string(&source["source"]),
                string(&source["operation"]),
                string(&source["status"]),
                scope
            );
        }
    }
    if let Some(advice) = report["advice"].as_str() {
        println!("\n{advice}");
    }
}
