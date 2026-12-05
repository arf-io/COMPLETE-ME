//! Apple's eslogger prints the event names supported by this OS in inventory mode.
use super::Rows;

const PROGRAM: &str = "/usr/bin/eslogger";

pub(super) fn candidates(words: &[String], current: &str) -> Rows {
    if !cfg!(target_os = "macos")
        || crate::util::which(&words[0]).and_then(|p| p.canonicalize().ok()).as_deref() != Some(std::path::Path::new(PROGRAM))
    {
        return vec![];
    }
    complete(&words[1..], current, || super::query(PROGRAM, &[], &["--list-events"]))
}

fn complete(args: &[String], current: &str, list_events: impl FnOnce() -> String) -> Rows {
    let mut pending = None;
    let mut positional = false;
    let mut used = std::collections::HashSet::new();
    for arg in args {
        if pending.take().is_some() {
            continue;
        }
        if positional || !arg.starts_with('-') {
            used.insert(arg.as_str());
            continue;
        }
        match arg.split_once('=').map_or(arg.as_str(), |(flag, _)| flag) {
            "--" => positional = true,
            "--oslog" => {}
            flag @ ("--format" | "--select" | "--oslog-category" | "--oslog-subsystem") => {
                if !arg.contains('=') {
                    pending = Some(flag);
                }
            }
            _ => return vec![],
        }
    }
    let format_prefix = if pending == Some("--format") {
        ""
    } else if !positional && pending.is_none() && current.starts_with("--format=") {
        "--format="
    } else {
        if pending.is_some() || current.starts_with('-') {
            return vec![];
        }
        return list_events().lines().map(str::trim)
            .filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                && name.starts_with(current) && !used.contains(name))
            .map(|name| (name.to_string(), "Endpoint Security event".into())).collect();
    };
    let value = format!("{format_prefix}json");
    if value.starts_with(current) { vec![(value, "JSON output".into())] } else { vec![] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_and_option_values_use_their_own_slots() {
        let rows = |args: &[&str], current: &str| {
            let args: Vec<_> = args.iter().map(|a| a.to_string()).collect();
            complete(&args, current, || "exec\nexit\nopen\nerror: denied\n".into())
                .into_iter().map(|(name, _)| name).collect::<Vec<_>>()
        };
        assert_eq!(rows(&["--oslog", "exec"], "ex"), ["exit"]);
        assert_eq!(rows(&["--oslog-category", "exec", "--"], "ex"), ["exec", "exit"]);
        assert_eq!(rows(&["--select=/bin/zsh"], "op"), ["open"]);
        for args in [vec!["--select"], vec!["--oslog-subsystem"], vec!["--list-events"], vec!["--help"]] {
            assert!(rows(&args, "").is_empty());
        }
        assert_eq!(rows(&["--format"], "j"), ["json"]);
        assert_eq!(rows(&[], "--format=j"), ["--format=json"]);
        assert!(rows(&[], "error").is_empty());
    }
}
