//! Locate executable candidates in PATH and add the caller shell's resolution.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::util;

fn visible(text: &str) -> String {
    let mut output = String::new();
    for ch in text.chars() {
        if ch.is_control() { output.extend(ch.escape_default()); } else { output.push(ch); }
    }
    output
}

const USAGE: &str = "usage: complete-me path list | add [--prepend|--append] [--move] [--dry-run] FOLDER… | why COMMAND";

fn path() -> Vec<PathBuf> {
    std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default()
}

/// The PATH that Bash and zsh are to set, on stdout, or nothing; what is said to the person goes to stderr. 1: nothing to change.
/// fish has fish_add_path for it.
fn add(args: &[String]) -> i32 {
    let known = ["--prepend", "--append", "--move", "--dry-run"];
    let (flags, folders): (Vec<_>, Vec<_>) = args.iter().filter(|arg| *arg != "--").partition(|arg| arg.starts_with('-'));
    let has = |flag: &str| flags.iter().any(|arg| *arg == flag);
    if folders.is_empty() || flags.iter().any(|arg| !known.contains(&arg.as_str())) || has("--append") && has("--prepend") {
        eprintln!("{USAGE}");
        return 2;
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let old = path();
    let mut kept = old.clone();
    let mut new: Vec<PathBuf> = vec![];
    for folder in folders {
        // Whole, and without a slash at the end. A link keeps its name, except where `..` has to be followed.
        let mut folder = cwd.join(folder).components().collect::<PathBuf>();
        if folder.components().any(|part| part == std::path::Component::ParentDir) {
            folder = folder.canonicalize().unwrap_or(folder);
        }
        let shown = visible(&folder.to_string_lossy());
        if !folder.is_dir() {
            eprintln!("complete-me path add: no such folder: {shown}");
        } else if folder.to_string_lossy().contains([':', '\n']) {
            eprintln!("complete-me path add: PATH cannot hold this name: {shown}");
        } else if !new.contains(&folder) && (has("--move") || !old.contains(&folder)) {
            kept.retain(|dir| *dir != folder);
            new.push(folder);
        }
    }
    let after: Vec<PathBuf> = if has("--append") { kept.into_iter().chain(new).collect() } else { new.into_iter().chain(kept).collect() };
    let Ok(joined) = std::env::join_paths(&after) else { return 2 };
    if after == old {
        eprintln!("PATH stays as it is.");
        return 1;
    }
    if has("--dry-run") {
        eprintln!("PATH would be {}", visible(&joined.to_string_lossy()));
        return 0;
    }
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    i32::from(std::io::stdout().write_all(joined.as_bytes()).is_err())
}

pub(crate) fn run(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        None | Some("list") if args.len() < 2 => {
            for dir in path() {
                println!("{}", visible(&dir.to_string_lossy()));
            }
            return 0;
        }
        Some("_add") => return add(&args[1..]),
        Some("add") => {
            eprintln!("complete-me path add: only the shell itself can change its PATH, and complete-me's part of it is not loaded here (see complete-me doctor)");
            return 2;
        }
        _ => {}
    }
    let (name, shell_kind, shell_file) = match args {
        [mode, name] if mode == "why" => (name, "", ""),
        [mode, name, kind, file] if mode == "_why" => (name, kind.as_str(), file.as_str()),
        _ => {
            eprintln!("{USAGE}");
            return 2;
        }
    };
    if name.is_empty() || name.starts_with('-') || name.chars().any(char::is_control) {
        eprintln!("complete-me path why: expected a command name");
        return 2;
    }

    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let absolute = |path: &Path| cwd.join(path);
    let dirs = path();
    let count_duplicates = !name.contains('/');
    let candidates: Vec<_> = if count_duplicates {
        dirs.iter().enumerate().filter_map(|(index, dir)| {
            let candidate = absolute(dir).join(name);
            util::is_executable(&candidate).then_some((Some(index + 1), candidate))
        }).collect()
    } else {
        let explicit = absolute(Path::new(name));
        util::is_executable(&explicit).then_some((None, explicit)).into_iter().collect()
    };
    let selected_path = (!shell_file.is_empty()).then(|| absolute(Path::new(shell_file)))
        .or_else(|| candidates.first().map(|(_, path)| path.clone()));
    let selected_exists = match shell_kind {
        kind @ ("alias" | "function" | "builtin" | "reserved") => {
            println!("Selected: {kind} {}", visible(name));
            true
        }
        _ if selected_path.is_some() => {
            let file = selected_path.as_ref().unwrap();
            println!("Selected: {}", visible(&file.to_string_lossy()));
            true
        }
        _ => {
            println!("{} was not found.", visible(name));
            false
        }
    };

    let mut selected_row = false;
    for (index, candidate) in candidates {
        let Some(index) = index else { continue };
        let label = if !selected_row && !matches!(shell_kind, "alias" | "function" | "builtin" | "reserved")
            && selected_path.as_ref() == Some(&candidate)
        {
            selected_row = true;
            "selected"
        } else {
            "shadowed"
        };
        println!("  PATH[{index}] {label}: {}", visible(&candidate.to_string_lossy()));
    }
    if count_duplicates {
        let mut seen = HashMap::new();
        for (index, dir) in dirs.into_iter().enumerate() {
            let dir = absolute(&dir);
            if let Some(first) = seen.get(&dir) {
                println!("  PATH[{}] duplicates PATH[{first}]: {}", index + 1, visible(&dir.to_string_lossy()));
            } else {
                seen.insert(dir, index + 1);
            }
        }
    }
    i32::from(!selected_exists)
}
