//! macOS `log(1)`: each subcommand's options from the installed binary's own `log help SUB`,
//! value lists for its enumerated and formatted arguments, and a predicate builder fed by the
//! subsystems, categories, processes and sender images on this Mac.
//!
//! Tab never reads the log store. Subsystems come from the logging preference plists, processes
//! from `ps`, and a background `complete-me _log-catalog` run adds what logged recently
//! (subsystems, categories, senders and image paths) to a cache that is refreshed every six hours.
use super::Rows;
use crate::model::{Command, Opt};
use crate::parse::{infer_kind, parse_help};
use crate::util::{cache_dir, run_captured};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const LOG: &str = "/usr/bin/log";
const SUBS: &[&str] = &["collect", "config", "diagnose", "erase", "repack", "show", "stream", "stats", "emit"];
const CATALOG_TTL: u64 = 6 * 3600;

fn help(args: &[&str]) -> String {
    let mut argv = vec![LOG.to_string()];
    argv.extend(args.iter().map(|s| s.to_string()));
    run_captured(&argv, Duration::from_secs(3), Some(&crate::util::help_env()))
}

/// True for Apple's unified-logging `log`, not some other tool with that name.
pub(crate) fn is_macos_log(path: &std::path::Path) -> bool {
    cfg!(target_os = "macos") && path == std::path::Path::new(LOG)
}

// ------------------------------------------------------------------ model

fn values(list: &[&str]) -> Vec<(String, String)> {
    list.iter()
        .map(|v| match v.split_once('\t') {
            Some((v, d)) => (v.to_string(), d.to_string()),
            None => (v.to_string(), String::new()),
        })
        .collect()
}

const DURATIONS: &[&str] = &[
    "30s\t30 seconds", "1m\t1 minute", "5m\t5 minutes", "15m\t15 minutes", "30m\t30 minutes", "1h\t1 hour",
    "3h\t3 hours", "6h\t6 hours", "12h\t12 hours", "24h\t24 hours", "2d\t2 days", "7d\t7 days",
];

/// Value lists and argument kinds the help text states in prose, keyed by long option.
fn overlay(sub: &str, o: &mut Opt) {
    let long = o.longs.first().cloned().unwrap_or_default();
    let set = |o: &mut Opt, v: Vec<(String, String)>| {
        o.values = v;
        o.kind = "enum".into();
    };
    match long.as_str() {
        "color" => set(o, values(&["auto\tcolour on a terminal", "always", "none"])),
        "style" if sub == "stats" => set(o, values(&["human", "json"])),
        "style" => set(o, values(&[
            "default\tdate, thread, type, activity, pid, TTL, process, subsystem, category, message",
            "compact\tshorter human-readable columns",
            "json\tan array of JSON events",
            "ndjson\tone JSON event per line",
            "syslog\tsyslog(1)-style lines",
        ])),
        "level" => set(o, values(&["default", "info\tinfo and default", "debug\tdebug, info and default"])),
        "type" if sub == "emit" => set(o, values(&[
            "default", "info", "debug", "error", "fault", "signpost-event\tsignpost marker",
            "signpost-begin\tstart a signpost interval", "signpost-end\tend a signpost interval",
        ])),
        "type" => set(o, values(&["activity", "log", "trace"])),
        "sort" => set(o, values(&["events\tsort by event count", "bytes\tsort by total byte count"])),
        "count" => set(o, values(&["all\tevery row", "5", "10", "25", "50", "100"])),
        "last" => {
            let mut v = values(DURATIONS);
            if sub != "collect" {
                v.push(("boot".into(), "since the last boot".into()));
            }
            set(o, v);
        }
        "timeout" => set(o, values(&["30s", "1m", "5m", "15m", "1h", "6h", "1d"])),
        "size" => set(o, values(&["100k\t100 kilobytes", "1m\t1 megabyte", "20m\t20 megabytes", "100m\t100 megabytes"])),
        "archive" | "directory" => o.kind = "dir".into(),
        "file" | "output" => o.kind = "file".into(),
        // Values that come from this Mac: the live provider supplies them; never files.
        "predicate" | "highlight-predicate" | "process" | "user" | "subsystem" | "category" | "mode" | "sender"
        | "start" | "end" | "timezone" | "signpost-id" | "device-name" | "device-udid" => o.kind = "value".into(),
        _ => {
            if o.kind.is_empty() {
                o.kind = infer_kind(o);
            }
        }
    }
    if o.arg.is_none() && (o.kind == "value" || o.kind == "dir" || o.kind == "file" || !o.values.is_empty()) {
        o.arg = Some(long.clone());
    }
}

/// `--[no-]debug` is two switches, and `--last <num>[s|m|h|d] | boot` or
/// `--level default | info | debug` is one option with one value: rewrite both into the
/// `-x, --long <long>  description` shape the help parser reads.
fn split_negatable(text: &str) -> String {
    let spec = crate::re!(r"^(?P<lead>\s*(?:-\S, )?--(?P<long>[\w-]+)) (?P<arg>(?:<[^>]+>(?:\[[^\]]*\])?|[\w-]+)(?: ?\| ?(?:<[^>]+>(?:\[[^\]]*\])?|[\w-]+))*)(?P<rest>\s.*)?$");
    text.lines()
        .map(|l| {
            if let Some(c) = crate::util::find(spec, l) {
                let lead = crate::util::named(&c, "lead");
                if !lead.trim_start().starts_with("--[") {
                    let long = crate::util::named(&c, "long");
                    let rest = crate::util::named(&c, "rest").trim();
                    return format!("{lead} <{long}>    {rest}");
                }
            }
            let t = l.trim_start();
            if let Some(rest) = t.strip_prefix("--[no-]").or_else(|| t.strip_prefix("--[no]-")) {
                let (name, desc) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                let indent = &l[..l.len() - t.len()];
                format!("{indent}--{name}, --no-{name}    {}", desc.trim())
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The `options:` and `modes:` sections of a `log help SUB` page (stats lists its output
/// modes as options under `modes:`), with their headers.
fn option_sections(text: &str) -> String {
    let mut keep = false;
    let mut out = vec![];
    for l in text.lines() {
        if !l.starts_with(char::is_whitespace) && l.trim_end().ends_with(':') {
            keep = matches!(l.trim_end(), "options:" | "modes:" | "global options:");
        }
        if keep {
            out.push(l);
        }
    }
    out.join("\n")
}

/// The whole `log` model, read from the installed binary's help pages.
pub(crate) fn model() -> Option<Command> {
    let top = help(&["help"]);
    if !top.contains("log help predicates") {
        return None;
    }
    let mut cmd = parse_help(&top, "log", "help");
    cmd.takes_files = false;
    let handles: Vec<_> = SUBS
        .iter()
        .map(|sub| {
            let sub = sub.to_string();
            std::thread::spawn(move || {
                let text = help(&["help", &sub]);
                (sub, text)
            })
        })
        .collect();
    for h in handles {
        let Ok((sub, text)) = h.join() else { continue };
        if !text.contains("usage:") {
            continue;
        }
        // Only the option sections: the description, notes and examples mention flags in prose.
        let opts_text = split_negatable(&option_sections(&text));
        let mut parsed = parse_help(&opts_text, &sub, "help");
        parsed.subcommands.clear();
        let node = cmd.subcommands.entry(sub.clone()).or_insert_with(|| Command::with_source(&sub, "help"));
        node.options = parsed.options;
        for o in &mut node.options {
            overlay(&sub, o);
        }
        node.takes_files = sub == "show";
        if node.desc.is_empty() {
            node.desc = parsed.desc;
        }
    }
    // log help <topic>
    let mut topics = Command::with_source("help", "help");
    topics.desc = "general help, or help for a command or topic".into();
    topics.takes_files = false;
    for sub in SUBS.iter().copied().chain(["predicates", "shorthand"]) {
        let mut t = Command::with_source(sub, "help");
        t.takes_files = false;
        t.desc = match sub {
            "predicates" => "predicate fields, types, values and operators".into(),
            "shorthand" => "shorthand query fields and operators".into(),
            _ => cmd.subcommands.get(sub).map(|s| s.desc.clone()).unwrap_or_default(),
        };
        topics.subcommands.insert(sub.into(), t);
    }
    cmd.subcommands.insert("help".into(), topics);
    for o in &mut cmd.options {
        overlay("", o);
    }
    if !cmd.sources.iter().any(|s| s == "man") && crate::probe::man_text("log").contains("PREDICATE") {
        cmd.sources.push("man".into());
    }
    Some(cmd)
}

// ------------------------------------------------------------------ catalog

#[derive(Default)]
pub(crate) struct Catalog {
    subsystems: BTreeMap<String, u64>,
    categories: BTreeMap<String, BTreeMap<String, u64>>,
    processes: BTreeMap<String, u64>,
    process_paths: BTreeMap<String, u64>,
    senders: BTreeMap<String, u64>,
    sender_paths: BTreeMap<String, u64>,
}

fn catalog_path() -> std::path::PathBuf {
    cache_dir("log").join("catalog.json")
}

fn age(path: &std::path::Path) -> Option<u64> {
    let m = std::fs::metadata(path).ok()?.modified().ok()?;
    std::time::SystemTime::now().duration_since(m).ok().map(|d| d.as_secs())
}

fn read_map(v: &serde_json::Value) -> BTreeMap<String, u64> {
    v.as_object()
        .map(|o| o.iter().map(|(k, n)| (k.clone(), n.as_u64().unwrap_or(0))).collect())
        .unwrap_or_default()
}

/// Start a background refresh when the cache is missing or old. Never waits for it.
fn refresh_in_background() {
    let path = catalog_path();
    if age(&path).is_some_and(|a| a < CATALOG_TTL) || std::env::var_os("COMPLETE_ME_NO_LOG_CATALOG").is_some() {
        return;
    }
    let lock = cache_dir("log").join("catalog.lock");
    if age(&lock).is_some_and(|a| a < 600) {
        return;
    }
    let _ = std::fs::write(&lock, "");
    let Ok(exe) = std::env::current_exe() else { return };
    let mut c = std::process::Command::new(exe);
    c.arg("_log-catalog")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    unsafe {
        use std::os::unix::process::CommandExt;
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let _ = c.spawn();
}

pub(crate) fn catalog() -> Catalog {
    refresh_in_background();
    let mut cat = Catalog::default();
    if let Ok(text) = std::fs::read_to_string(catalog_path()) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            cat.subsystems = read_map(&v["subsystems"]);
            cat.processes = read_map(&v["processes"]);
            cat.process_paths = read_map(&v["process_paths"]);
            cat.senders = read_map(&v["senders"]);
            cat.sender_paths = read_map(&v["sender_paths"]);
            if let Some(o) = v["categories"].as_object() {
                for (s, m) in o {
                    cat.categories.insert(s.clone(), read_map(m));
                }
            }
        }
    }
    // Subsystems with logging preferences installed on this Mac.
    let home = crate::util::home();
    for dir in [
        std::path::PathBuf::from("/System/Library/Preferences/Logging/Subsystems"),
        std::path::PathBuf::from("/Library/Preferences/Logging/Subsystems"),
        home.join("Library/Preferences/Logging/Subsystems"),
    ] {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(s) = n.strip_suffix(".plist") {
                cat.subsystems.entry(s.to_string()).or_insert(0);
            }
        }
    }
    cat
}

/// Running processes: (pid, name, path).
pub(crate) fn processes() -> Vec<(String, String, String)> {
    let out = crate::util::query_stdout(&["/bin/ps".into(), "-axo".into(), "pid=,comm=".into()], Duration::from_millis(400));
    out.lines()
        .filter_map(|l| {
            let l = l.trim_start();
            let (pid, path) = l.split_once(' ')?;
            let path = path.trim();
            let name = path.rsplit('/').next().unwrap_or(path).to_string();
            Some((pid.to_string(), name, path.to_string()))
        })
        .collect()
}

/// Categories a subsystem's preference plist names (keys other than DEFAULT-OPTIONS).
fn plist_categories(subsystem: &str) -> Vec<String> {
    if subsystem.contains('/') || subsystem.starts_with('.') {
        return vec![];
    }
    let home = crate::util::home();
    for dir in [
        std::path::PathBuf::from("/System/Library/Preferences/Logging/Subsystems"),
        std::path::PathBuf::from("/Library/Preferences/Logging/Subsystems"),
        home.join("Library/Preferences/Logging/Subsystems"),
    ] {
        let p = dir.join(format!("{subsystem}.plist"));
        if !p.is_file() {
            continue;
        }
        let out = crate::util::query_stdout(
            &["/usr/bin/plutil".into(), "-convert".into(), "json".into(), "-o".into(), "-".into(), p.to_string_lossy().into_owned()],
            Duration::from_millis(300),
        );
        if let Ok(serde_json::Value::Object(o)) = serde_json::from_str::<serde_json::Value>(&out) {
            return o.keys().filter(|k| !k.contains("OPTIONS") && !matches!(k.as_str(), "Pass" | "Level" | "Enable" | "Persist")).cloned().collect();
        }
    }
    vec![]
}

/// `complete-me _log-catalog`: read the last 20 minutes of the log store as ndjson and record
/// which subsystems, categories, processes and senders appear, with counts.
pub fn harvest(_args: &[String]) -> i32 {
    use std::io::BufRead;
    let lock = cache_dir("log").join("catalog.lock");
    let mut child = match std::process::Command::new(LOG)
        .args(["show", "--last", "20m", "--style", "ndjson", "--info", "--no-pager"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => {
            let _ = std::fs::remove_file(&lock);
            return 1;
        }
    };
    let started = std::time::Instant::now();
    let mut cat = Catalog::default();
    let bump = |m: &mut BTreeMap<String, u64>, k: &str| {
        if !k.is_empty() && k.len() < 300 {
            *m.entry(k.to_string()).or_insert(0) += 1;
        }
    };
    if let Some(out) = child.stdout.take() {
        for line in std::io::BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            if started.elapsed() > Duration::from_secs(90) {
                break;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
            let s = v["subsystem"].as_str().unwrap_or("");
            let c = v["category"].as_str().unwrap_or("");
            bump(&mut cat.subsystems, s);
            if !s.is_empty() && !c.is_empty() {
                bump(cat.categories.entry(s.to_string()).or_default(), c);
            }
            let pp = v["processImagePath"].as_str().unwrap_or("");
            bump(&mut cat.process_paths, pp);
            bump(&mut cat.processes, pp.rsplit('/').next().unwrap_or(""));
            let sp = v["senderImagePath"].as_str().unwrap_or("");
            bump(&mut cat.sender_paths, sp);
            bump(&mut cat.senders, sp.rsplit('/').next().unwrap_or(""));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let obj = |m: &BTreeMap<String, u64>| serde_json::Value::Object(m.iter().map(|(k, v)| (k.clone(), (*v).into())).collect());
    let categories: serde_json::Map<String, serde_json::Value> = cat.categories.iter().map(|(s, m)| (s.clone(), obj(m))).collect();
    let json = serde_json::json!({
        "subsystems": obj(&cat.subsystems), "categories": categories,
        "processes": obj(&cat.processes), "process_paths": obj(&cat.process_paths),
        "senders": obj(&cat.senders), "sender_paths": obj(&cat.sender_paths),
    });
    let ok = !cat.subsystems.is_empty() && crate::util::atomic_write(&catalog_path(), &json.to_string()).is_ok();
    let _ = std::fs::remove_file(&lock);
    if ok { 0 } else { 1 }
}

// ------------------------------------------------------------------ predicate builder

/// Field types from `log help predicates` (and the man page's older names).
pub(crate) const FIELDS: &[(&str, &str, &str)] = &[
    ("subsystem", "string", "subsystem used to log the event (os_log)"),
    ("category", "string", "category used to log the event; use with subsystem"),
    ("process", "string", "name of the process that originated the event"),
    ("processImagePath", "string", "full path of the originating process"),
    ("processIdentifier", "integer", "pid of the originating process"),
    ("sender", "string", "library, framework, kext or image that logged the event"),
    ("senderImagePath", "string", "full path of the sending image"),
    ("composedMessage", "string", "the message text"),
    ("eventMessage", "string", "the message text, or an activity name"),
    ("formatString", "string", "the message's format string"),
    ("logType", "log type", "default, release, info, debug, error or fault"),
    ("messageType", "log type", "type of a log or trace message"),
    ("type", "event type", "kind of event"),
    ("eventType", "event type", "kind of event"),
    ("date", "date", "when the event happened"),
    ("signpostName", "string", "signpost name"),
    ("signpostType", "signpost type", "event, begin or end"),
    ("signpostScope", "signpost scope", "thread, process or system"),
    ("signpostIdentifier", "integer", "signpost identifier"),
    ("activityIdentifier", "integer", "activity id"),
    ("parentActivityIdentifier", "integer", "parent activity id"),
    ("creatorActivityIdentifier", "integer", "creator activity id"),
    ("transitionActivityIdentifier", "integer", "transition activity id"),
    ("creatorProcessUniqueIdentifier", "integer", "creator process unique id"),
    ("threadIdentifier", "integer", "thread id"),
    ("traceIdentifier", "integer", "trace id"),
    ("timeToLive", "integer", "time-to-live in days"),
    ("size", "integer", "event size in bytes"),
    ("senderImageOffset", "integer", "offset in the sending image"),
    ("machContinuousTimestamp", "integer", "mach continuous time"),
    ("continuousNanosecondsSinceBoot", "integer", "nanoseconds since boot"),
    ("bootUUID", "uuid", "boot session UUID"),
    ("processImageUUID", "uuid", "UUID of the process image"),
    ("senderImageUUID", "uuid", "UUID of the sending image"),
];

pub(crate) const ENUMS: &[(&str, &[&str])] = &[
    ("log type", &["default", "release", "info", "debug", "error", "fault"]),
    ("event type", &["logEvent", "activityCreateEvent", "activityTransitionEvent", "userActionEvent", "traceEvent", "timesyncEvent", "signpostEvent", "lossEvent", "stateEvent"]),
    ("signpost scope", &["thread", "process", "system"]),
    ("signpost type", &["event", "begin", "end"]),
];

const SHORTHAND: &[(&str, &str)] = &[
    ("m", "message"), ("message", "message"), ("p", "process"), ("proc", "process"), ("process", "process"),
    ("pip", "processImagePath"), ("processImagePath", "processImagePath"), ("pid", "pid"), ("tid", "tid"),
    ("s", "subsystem"), ("subsystem", "subsystem"), ("c", "category"), ("cat", "category"), ("category", "category"),
    ("l", "library"), ("lib", "library"), ("library", "library"), ("a", "activityid"), ("aid", "activityid"),
    ("activityid", "activityid"), ("pad", "parentActivityIdentifier"), ("signpostIdentifier", "signpostIdentifier"),
    ("type", "type"),
];
const SHORTHAND_TYPES: &[&str] = &["default", "info", "debug", "error", "fault", "loss", "signpost", "statedump", "activity", "timesync"];

pub(crate) fn field_type(name: &str) -> Option<&'static str> {
    FIELDS.iter().find(|(f, _, _)| f.eq_ignore_ascii_case(name)).map(|(_, t, _)| *t)
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Word(String),
    Op(String),
    Str(String, bool), // text, closed
    Open,
    Close,
    Set(bool),         // { … }, closed
}

/// Split a predicate into tokens, keeping each token's start offset (bytes).
pub(crate) fn tokenize(s: &str) -> Vec<(usize, Tok)> {
    let b: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    let byte = |i: usize| b[..i].iter().map(|c| c.len_utf8()).sum::<usize>();
    while i < b.len() {
        let c = b[i];
        let start = byte(i);
        if c.is_whitespace() {
            i += 1;
        } else if c == '"' || c == '\'' {
            let mut j = i + 1;
            let mut text = String::new();
            while j < b.len() && b[j] != c {
                if b[j] == '\\' && j + 1 < b.len() {
                    j += 1;
                }
                text.push(b[j]);
                j += 1;
            }
            out.push((start, Tok::Str(text, j < b.len())));
            i = j + 1;
        } else if c == '(' {
            out.push((start, Tok::Open));
            i += 1;
        } else if c == ')' {
            out.push((start, Tok::Close));
            i += 1;
        } else if c == '{' {
            let mut j = i + 1;
            while j < b.len() && b[j] != '}' {
                j += 1;
            }
            out.push((start, Tok::Set(j < b.len())));
            i = j + 1;
        } else if "=!<>&|:~".contains(c) {
            let mut j = i;
            while j < b.len() && "=!<>&|:^~".contains(b[j]) {
                j += 1;
            }
            out.push((start, Tok::Op(b[i..j].iter().collect())));
            i = j;
        } else {
            let mut j = i;
            while j < b.len() && !b[j].is_whitespace() && !"\"'(){}=!<>&|:~".contains(b[j]) || (j < b.len() && b[j] == '[' ) {
                if b[j] == '[' {
                    // operator modifiers: CONTAINS[cd]
                    while j < b.len() && b[j] != ']' {
                        j += 1;
                    }
                }
                j += 1;
            }
            let j = j.min(b.len());
            out.push((start, Tok::Word(b[i..j].iter().collect())));
            i = j;
        }
    }
    out
}

const WORD_OPS: &[&str] = &["BEGINSWITH", "CONTAINS", "ENDSWITH", "LIKE", "MATCHES", "IN", "BETWEEN"];
const CONNECTORS: &[&str] = &["AND", "OR", "NOT"];

fn is_word_op(w: &str) -> bool {
    let base = w.split('[').next().unwrap_or(w);
    WORD_OPS.iter().any(|o| o.eq_ignore_ascii_case(base))
}

fn is_connector(t: &Tok) -> bool {
    match t {
        Tok::Word(w) => CONNECTORS.iter().any(|c| c.eq_ignore_ascii_case(w)),
        Tok::Op(o) => matches!(o.as_str(), "&&" | "||" | "!" | "&" | "|"),
        _ => false,
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Expect {
    Key,
    Operator(String),
    Value(String, String), // field, operator
    Connector,
}

/// What the end of the predicate expects, ignoring a partial token being typed.
pub(crate) fn expect(tokens: &[(usize, Tok)]) -> Expect {
    let mut state = Expect::Key;
    for (_, t) in tokens {
        state = match (state, t) {
            (_, t) if is_connector(t) => Expect::Key,
            (Expect::Key, Tok::Open) => Expect::Key,
            (Expect::Key, Tok::Word(w)) if w.eq_ignore_ascii_case("TRUEPREDICATE") || w.eq_ignore_ascii_case("FALSEPREDICATE") => Expect::Connector,
            (Expect::Key, Tok::Word(w)) => Expect::Operator(w.clone()),
            (Expect::Key, Tok::Str(..)) => Expect::Connector, // shorthand: a bare message string
            (Expect::Operator(f), Tok::Op(o)) => Expect::Value(f, o.clone()),
            (Expect::Operator(f), Tok::Word(w)) if is_word_op(w) => Expect::Value(f, w.to_uppercase()),
            (Expect::Value(..), _) => Expect::Connector,
            (Expect::Connector, Tok::Close) => Expect::Connector,
            (s, _) => s,
        };
    }
    state
}

pub(crate) fn quote(v: &str) -> String {
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Seconds between the Unix epoch and NSDate's reference date (2001-01-01 00:00:00 UTC).
const NSDATE_EPOCH: i64 = 978_307_200;

/// A date literal `log` compares correctly: `CAST(seconds since 2001-01-01, "NSDate")`.
/// (Date strings are rejected, and CAST of a date string matches the wrong events.)
pub(crate) fn ns_date(unix: i64) -> String {
    format!("CAST({}, \"NSDate\")", unix - NSDATE_EPOCH)
}

fn local_text(unix: i64) -> String {
    let t = unix as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// `YYYY-MM-DD[ HH:MM[:SS]]` in local time, or `@unixtime`, as an NSDate literal.
pub(crate) fn ns_date_from_text(text: &str) -> Option<String> {
    let t = text.trim().trim_matches('"');
    if let Some(n) = t.strip_prefix('@') {
        return n.parse::<i64>().ok().map(ns_date);
    }
    let c = crate::util::find(crate::re!(r"^(\d{4})-(\d{2})-(\d{2})(?:[ T](\d{2}):(\d{2})(?::(\d{2}))?)?$"), t)?;
    let n = |i: usize| crate::util::group(&c, i).parse::<i32>().unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = n(1) - 1900;
    tm.tm_mon = n(2) - 1;
    tm.tm_mday = n(3);
    tm.tm_hour = n(4);
    tm.tm_min = n(5);
    tm.tm_sec = n(6);
    tm.tm_isdst = -1;
    // `mktime` carries 30 February over into March: a day or time that does not exist is refused.
    let (month, day) = (tm.tm_mon, tm.tm_mday);
    let on_the_clock = tm.tm_hour < 24 && tm.tm_min < 60 && tm.tm_sec < 60;
    let unix = unsafe { libc::mktime(&mut tm) };
    (on_the_clock && unix != -1 && (tm.tm_mon, tm.tm_mday) == (month, day)).then(|| ns_date(unix as i64))
}

/// Date choices: the literal `log` needs, described in local time.
pub(crate) fn date_presets() -> Vec<(String, String)> {
    let now = unsafe { libc::time(std::ptr::null_mut()) } as i64;
    let mut rows = vec![];
    for (secs, what) in [(0, "now"), (300, "5 minutes ago"), (900, "15 minutes ago"), (3600, "1 hour ago"), (6 * 3600, "6 hours ago"), (86400, "24 hours ago")] {
        rows.push((ns_date(now - secs), format!("{} · {what}", local_text(now - secs))));
    }
    for (days, what) in [(0, "start of today"), (1, "start of yesterday")] {
        let day = &local_text(now - days * 86400)[..10];
        if let Some(v) = ns_date_from_text(day) {
            rows.push((v, format!("{day} 00:00:00 · {what}")));
        }
    }
    rows
}

pub(crate) fn now_local(offset_secs: i64) -> String {
    let t = unsafe { libc::time(std::ptr::null_mut()) } + offset_secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

fn boot_uuid() -> Option<String> {
    let out = crate::util::query_stdout(&["/usr/sbin/sysctl".into(), "-n".into(), "kern.bootsessionuuid".into()], Duration::from_millis(200));
    let u = out.trim().to_string();
    (u.len() == 36).then_some(u)
}

fn by_count(m: &BTreeMap<String, u64>) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = m.iter().map(|(k, n)| (k.clone(), *n)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

fn count_desc(what: &str, n: u64) -> String {
    if n == 0 { what.to_string() } else { format!("{what} · {n} events in the last 20 min") }
}

/// The subsystem a predicate (or the words around it) already selects, for category values.
pub(crate) fn selected_subsystem(text: &str) -> Option<String> {
    let toks = tokenize(text);
    for w in toks.windows(3) {
        if let (Tok::Word(k), Tok::Op(_), Tok::Str(v, _)) = (&w[0].1, &w[1].1, &w[2].1) {
            if k.eq_ignore_ascii_case("subsystem") {
                return Some(v.clone());
            }
        }
    }
    let re = crate::re!(r"(?:^|\s)(?:s|subsystem)(?:=|:)([\w.-]+)");
    crate::util::find(re, text).map(|c| crate::util::group(&c, 1).to_string())
}

pub(crate) fn values_for(field: &str, sub: Option<&str>, cat: &Catalog, procs: &[(String, String, String)]) -> Rows {
    let ty = field_type(field).unwrap_or("string");
    if let Some((_, list)) = ENUMS.iter().find(|(t, _)| *t == ty) {
        return list.iter().map(|v| (v.to_string(), ty.to_string())).collect();
    }
    let f = field.to_ascii_lowercase();
    let mut rows: Rows = vec![];
    let mut seen = BTreeSet::new();
    let mut add = |rows: &mut Rows, v: String, d: String| {
        if seen.insert(v.clone()) {
            rows.push((v, d));
        }
    };
    match f.as_str() {
        "subsystem" => {
            for (s, n) in by_count(&cat.subsystems) {
                add(&mut rows, s, count_desc("subsystem", n));
            }
        }
        "category" => {
            if let Some(s) = sub {
                for (c, n) in by_count(cat.categories.get(s).unwrap_or(&BTreeMap::new())) {
                    add(&mut rows, c, count_desc(&format!("category of {s}"), n));
                }
                for c in plist_categories(s) {
                    add(&mut rows, c, format!("category of {s} (logging preferences)"));
                }
            } else {
                let mut all: BTreeMap<String, u64> = BTreeMap::new();
                for m in cat.categories.values() {
                    for (c, n) in m {
                        *all.entry(c.clone()).or_insert(0) += n;
                    }
                }
                for (c, n) in by_count(&all) {
                    add(&mut rows, c, count_desc("category", n));
                }
            }
        }
        "process" => {
            for (_, name, _) in procs {
                add(&mut rows, name.clone(), "running process".into());
            }
            for (p, n) in by_count(&cat.processes) {
                add(&mut rows, p, count_desc("process", n));
            }
        }
        "processimagepath" => {
            for (_, _, path) in procs.iter().filter(|p| p.2.starts_with('/')) {
                add(&mut rows, path.clone(), "running process".into());
            }
            for (p, n) in by_count(&cat.process_paths) {
                add(&mut rows, p, count_desc("process image", n));
            }
        }
        "processidentifier" | "pid" => {
            for (pid, name, _) in procs {
                add(&mut rows, pid.clone(), name.clone());
            }
        }
        "sender" | "library" => {
            for (p, n) in by_count(&cat.senders) {
                add(&mut rows, p, count_desc("sender image", n));
            }
        }
        "senderimagepath" => {
            for (p, n) in by_count(&cat.sender_paths) {
                add(&mut rows, p, count_desc("sender image", n));
            }
        }
        "date" => {
            for (v, d) in date_presets() {
                add(&mut rows, v, d);
            }
        }
        "bootuuid" => {
            if let Some(u) = boot_uuid() {
                add(&mut rows, u, "the current boot".into());
            }
        }
        _ => {}
    }
    rows
}

pub(crate) fn operators(ty: &str) -> Rows {
    let o = |v: &str, d: &str| (v.to_string(), d.to_string());
    match ty {
        "string" => vec![
            o("==", "equals"), o("!=", "differs"), o("CONTAINS", "contains"), o("CONTAINS[c]", "contains, ignoring case"),
            o("CONTAINS[cd]", "contains, ignoring case and diacritics"), o("BEGINSWITH", "starts with"),
            o("ENDSWITH", "ends with"), o("LIKE", "wildcards: ? one character, * any"), o("LIKE[c]", "wildcards, ignoring case"),
            o("MATCHES", "regular expression"), o("IN", "one of { \"a\", \"b\" }"),
        ],
        "integer" | "date" => vec![
            o("==", "equals"), o("!=", "differs"), o("<", "less than"), o(">", "greater than"), o("<=", "at most"),
            o(">=", "at least"), o("BETWEEN", "{ low, high }"), o("IN", "one of { 1, 2 }"),
        ],
        _ => vec![o("==", "equals"), o("!=", "differs"), o("IN", "one of { \"a\", \"b\" }")],
    }
}

/// ~/.logrc predicate aliases: `word 'predicate'` pairs in the predicate: section.
fn logrc_aliases() -> Rows {
    let Ok(text) = std::fs::read_to_string(crate::util::home().join(".logrc")) else { return vec![] };
    let mut rows = vec![];
    let mut section = String::new();
    let mut pending: Option<(String, String)> = None;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(h) = line.strip_suffix(':').filter(|h| !h.contains(' ')) {
            if let Some(p) = pending.take() {
                rows.push(p);
            }
            section = h.to_string();
            continue;
        }
        if section != "predicate" {
            continue;
        }
        let quoted: String = line.split('\'').skip(1).step_by(2).collect();
        let word = line.split_whitespace().next().unwrap_or("");
        if !line.starts_with('\'') && !word.is_empty() {
            if let Some(p) = pending.take() {
                rows.push(p);
            }
            pending = Some((word.to_string(), quoted));
        } else if let Some(p) = pending.as_mut() {
            p.1.push_str(&quoted);
        }
    }
    if let Some(p) = pending {
        rows.push(p);
    }
    rows.into_iter().map(|(w, p)| (w, format!("~/.logrc alias: {p}"))).collect()
}

/// Candidates for the predicate typed so far. Every candidate is the whole predicate: the typed
/// text with its last token completed, plus a separating space where the next token begins.
pub(crate) fn predicate(text: &str, words: &[String]) -> Rows {
    let cat = catalog();
    let procs = processes();
    let _ = words;
    predicate_with(text, &cat, &procs)
}

fn predicate_with(text: &str, cat: &Catalog, procs: &[(String, String, String)]) -> Rows {
    let toks = tokenize(text);
    // The token being typed: the last one, unless the text ends in a space or completes it.
    let ends_open = !text.is_empty() && !text.ends_with(char::is_whitespace);
    let partial = match toks.last() {
        Some((start, Tok::Word(w))) if ends_open => Some((*start, w.clone())),
        Some((start, Tok::Str(s, false))) => Some((*start, format!("\"{s}"))),
        Some((start, Tok::Op(o))) if ends_open && !matches!(o.as_str(), "&&" | "||") => Some((*start, o.clone())),
        _ => None,
    };
    let done = if partial.is_some() { &toks[..toks.len() - 1] } else { &toks[..] };
    let head = match &partial {
        Some((start, _)) => &text[..*start],
        None if text.is_empty() || text.ends_with(char::is_whitespace) || text.ends_with('(') => text,
        None => return vec![(format!("{text} "), String::new())],
    };
    let typed = partial.as_ref().map(|p| p.1.as_str()).unwrap_or("");
    let mut rows: Rows = vec![];
    let push_all = |rows: &mut Rows, cands: Rows, sep: &str| {
        for (v, d) in cands {
            if v.to_lowercase().starts_with(&typed.to_lowercase()) || (typed.starts_with('"') && quote(&v).starts_with(typed)) {
                rows.push((format!("{head}{v}{sep}"), d));
            }
        }
    };

    // Shorthand: key=value with no spaces (s=com.apple.x, p:Safari, type=error, c=net|http).
    if ends_open || text.ends_with('=') {
        let chunk_start = text.rfind(char::is_whitespace).map(|i| i + 1).unwrap_or(0);
        let w = &text[chunk_start..];
        let head = &text[..chunk_start];
        if let Some(c) = crate::util::find(crate::re!(r"^(\w+)(=|!=|<>|:\^|!:|:|<=|>=|~)([^\s]*)$"), w) {
            let (key, op, val) = (crate::util::group(&c, 1), crate::util::group(&c, 2), crate::util::group(&c, 3));
            if let Some((_, field)) = SHORTHAND.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
                let (before, last) = match val.rfind('|') {
                    Some(i) => (&val[..=i], &val[i + 1..]),
                    None => ("", val),
                };
                let cands: Rows = if *field == "type" {
                    SHORTHAND_TYPES.iter().map(|t| (t.to_string(), "shorthand type".to_string())).collect()
                } else {
                    let sub = selected_subsystem(text);
                    values_for(field, sub.as_deref(), cat, procs)
                };
                for (v, d) in cands {
                    if v.starts_with(last) && !v.contains(char::is_whitespace) {
                        rows.push((format!("{head}{key}{op}{before}{v} "), d));
                    }
                }
                return rows;
            }
        }
    }

    match expect(done) {
        Expect::Key => {
            let at_start = done.is_empty();
            if at_start {
                push_all(&mut rows, logrc_aliases(), "");
            }
            let fields: Rows = FIELDS.iter().map(|(f, t, d)| (f.to_string(), format!("{t} · {d}"))).collect();
            push_all(&mut rows, fields, " ");
            push_all(&mut rows, vec![("(".into(), "group clauses".into()), ("NOT".into(), "negate the next clause".into())], " ");
            if at_start && typed.len() <= 4 {
                let short: Rows = SHORTHAND
                    .iter()
                    .filter(|(k, f)| k.len() <= 4 && !FIELDS.iter().any(|(n, _, _)| n == k) || *f == "pid" && *k == "pid")
                    .map(|(k, f)| (format!("{k}="), format!("shorthand · {f}")))
                    .collect();
                push_all(&mut rows, short, "");
            }
            if at_start && typed.is_empty() {
                rows.push(("\"".into(), "shorthand · search the message text".into()));
            }
        }
        Expect::Operator(field) => {
            let ty = field_type(&field).unwrap_or("string");
            push_all(&mut rows, operators(ty), " ");
        }
        Expect::Value(field, op) => {
            let ty = field_type(&field).unwrap_or("string");
            let sub = selected_subsystem(head);
            let vals = values_for(&field, sub.as_deref(), cat, procs);
            let quoted = ty != "integer" && ty != "date";
            let set = matches!(op.as_str(), "IN" | "BETWEEN");
            let cands: Rows = vals
                .into_iter()
                .map(|(v, d)| (if quoted { quote(&v) } else { v }, d))
                .map(|(v, d)| if set { (format!("{{ {v}"), d) } else { (v, d) })
                .collect();
            if cands.is_empty() && typed.is_empty() {
                let hint = match ty {
                    "integer" => "a number",
                    "uuid" => "a UUID in double quotes",
                    "date" => "\"YYYY-MM-DD HH:MM:SS\"",
                    _ => "text in double quotes",
                };
                rows.push((format!("{head}\""), hint.to_string()));
            }
            push_all(&mut rows, cands, if set { ", " } else { " " });
        }
        Expect::Connector => {
            let open = done.iter().filter(|(_, t)| *t == Tok::Open).count() > done.iter().filter(|(_, t)| *t == Tok::Close).count();
            let mut c: Rows = vec![("AND".into(), "both clauses".into()), ("OR".into(), "either clause".into()), ("AND NOT".into(), "exclude".into())];
            if open {
                c.insert(0, (")".into(), "close the group".into()));
            }
            push_all(&mut rows, c, " ");
        }
    }
    rows
}

// ------------------------------------------------------------------ option values

/// True when a predicate's last clause is complete (it could end here).
pub(crate) fn finished(text: &str) -> bool {
    matches!(expect(&tokenize(text.trim_end())), Expect::Connector)
}

/// True when the cursor is in a --predicate or --highlight-predicate value.
pub(crate) fn predicate_slot(words: &[String]) -> bool {
    cfg!(target_os = "macos")
        && words.first().is_some_and(|w| w.rsplit('/').next() == Some("log"))
        && slot(words).is_some_and(|(_, long)| matches!(long.as_str(), "predicate" | "highlight-predicate"))
}

/// The subcommand and the long name of the option whose value is being typed.
fn slot(words: &[String]) -> Option<(String, String)> {
    let sub = words.iter().find(|w| SUBS.contains(&w.as_str()) || *w == "help")?.clone();
    let prev = words.last()?;
    if !prev.starts_with('-') || words.len() < 2 {
        return None;
    }
    let long = if let Some(l) = prev.strip_prefix("--") {
        l.to_string()
    } else {
        short_to_long(&sub, prev.trim_start_matches('-'))?
    };
    Some((sub, long))
}

/// Short options mean different things per subcommand (`show -p` is --process, `stream -P` the
/// predicate): read them from the generated model of the installed `log`, or this table.
fn short_to_long(sub: &str, short: &str) -> Option<String> {
    let json = std::fs::read_to_string(cache_dir("json").join("log.json")).ok();
    if let Some(v) = json.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
        for o in v["subcommands"][sub]["options"].as_array().into_iter().flatten() {
            let shorts = o["shorts"].as_array().cloned().unwrap_or_default();
            if shorts.iter().any(|s| s.as_str() == Some(short)) {
                return o["longs"][0].as_str().map(String::from);
            }
        }
    }
    let table: &[(&str, &str, &str)] = &[
        ("show", "P", "predicate"), ("show", "H", "highlight-predicate"), ("show", "p", "process"), ("show", "S", "start"),
        ("show", "E", "end"), ("show", "Z", "timezone"), ("show", "l", "last"),
        ("stream", "P", "predicate"), ("stream", "p", "process"), ("stream", "u", "user"),
        ("stats", "P", "predicate"), ("stats", "p", "process"), ("stats", "b", "sender"), ("stats", "S", "start"), ("stats", "E", "end"),
        ("collect", "P", "predicate"), ("collect", "S", "start"), ("repack", "P", "predicate"),
        ("config", "S", "subsystem"), ("config", "c", "category"), ("config", "p", "process"), ("config", "m", "mode"),
        ("emit", "S", "subsystem"), ("emit", "c", "category"), ("diagnose", "p", "process"),
    ];
    table.iter().find(|(s, k, _)| *s == sub && *k == short).map(|(_, _, l)| l.to_string())
}

fn option_value(words: &[String], long: &str) -> Option<String> {
    words.windows(2).rev().find(|w| w[0] == format!("--{long}") || (long == "subsystem" && w[0] == "-S")).map(|w| w[1].clone())
}

fn modes(words: &[String], current: &str) -> Rows {
    let scope = if words.iter().any(|w| w == "--category" || w == "-c") {
        "category"
    } else if words.iter().any(|w| w == "--subsystem" || w == "-S") {
        "subsystem"
    } else if words.iter().any(|w| w == "--process" || w == "-p") {
        "process"
    } else {
        "system"
    };
    let keys: &[(&str, &[&str])] = &[
        ("level", &["off", "default", "info", "debug"]),
        ("persist", &["off", "default", "info", "debug"]),
        ("stream", &["live", "default"]),
        ("signpost-persisted", &["off", "on", "default"]),
        ("signpost-enabled", &["off", "on", "default"]),
        ("signpost-backtrace-enabled", &["off", "on", "default"]),
        ("oversize-enabled", &["off", "on", "default"]),
    ];
    let allowed = |k: &str| match scope {
        "system" | "process" => matches!(k, "level" | "persist" | "stream"),
        _ => k != "stream",
    };
    let (before, last) = match current.rfind(',') {
        Some(i) => (&current[..=i], &current[i + 1..]),
        None => ("", current),
    };
    let mut rows = vec![];
    for (k, vals) in keys.iter().filter(|(k, _)| allowed(k)) {
        for v in *vals {
            let item = format!("{k}:{v}");
            if item.starts_with(last) {
                rows.push((format!("{before}{item}"), format!("{scope} mode")));
            }
        }
    }
    rows
}

fn users() -> Rows {
    let out = crate::util::query_stdout(&["/usr/bin/dscl".into(), ".".into(), "-list".into(), "/Users".into(), "UniqueID".into()], Duration::from_millis(400));
    let mut rows = vec![];
    for l in out.lines() {
        let mut it = l.split_whitespace();
        if let (Some(name), Some(uid)) = (it.next(), it.next()) {
            if !name.starts_with('_') || name == "_spotlight" {
                rows.push((name.to_string(), format!("uid {uid}")));
                rows.push((uid.to_string(), name.to_string()));
            }
        }
    }
    rows
}

fn timezones() -> Rows {
    let mut rows = vec![("local".to_string(), "this Mac's time zone".to_string())];
    let root = std::path::Path::new("/usr/share/zoneinfo");
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().into_owned();
            if rel.starts_with(|c: char| c.is_ascii_uppercase()) && !rel.contains('.') {
                if p.is_dir() {
                    stack.push(p);
                } else {
                    rows.push((rel, "time zone".into()));
                }
            }
        }
    }
    rows.sort();
    rows
}

pub(crate) fn candidates(words: &[String], current: &str) -> Rows {
    // `log help <topic>` and subcommands come from the generated model.
    let Some((sub, long)) = slot(words) else { return vec![] };
    let procs = || processes();
    match long.as_str() {
        "predicate" | "highlight-predicate" => predicate(current, words),
        "process" => {
            let mut rows: Rows = vec![];
            let mut seen = BTreeSet::new();
            let ps = procs();
            let numeric = current.chars().next().is_some_and(|c| c.is_ascii_digit());
            for (pid, name, _) in &ps {
                if numeric && sub != "stats" {
                    rows.push((pid.clone(), name.clone()));
                } else if seen.insert(name.clone()) {
                    rows.push((name.clone(), format!("running process · pid {pid}")));
                }
            }
            if !numeric {
                for (p, n) in by_count(&catalog().processes) {
                    if seen.insert(p.clone()) {
                        rows.push((p, count_desc("process", n)));
                    }
                }
            }
            rows
        }
        "subsystem" => values_for("subsystem", None, &catalog(), &[]),
        "category" => {
            let s = option_value(words, "subsystem");
            values_for("category", s.as_deref(), &catalog(), &[])
        }
        "sender" => values_for("sender", None, &catalog(), &[]),
        "user" => users(),
        "mode" => modes(words, current),
        "start" | "end" => vec![
            (now_local(-3600), "an hour ago (Y-M-D H:m:s)".into()),
            (now_local(-86400)[..10].to_string(), "yesterday (Y-M-D)".into()),
            (now_local(0)[..10].to_string(), "today (Y-M-D)".into()),
            (now_local(0), "now".into()),
            (format!("@{}", unsafe { libc::time(std::ptr::null_mut()) } - 3600), "an hour ago (@unixtime)".into()),
        ],
        "timezone" => timezones(),
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Catalog, Vec<(String, String, String)>) {
        let mut cat = Catalog::default();
        cat.subsystems.insert("com.apple.xpc".into(), 40);
        cat.subsystems.insert("com.apple.sharing".into(), 10);
        cat.categories.entry("com.apple.xpc".into()).or_default().insert("connection".into(), 30);
        cat.categories.entry("com.apple.sharing".into()).or_default().insert("SFBLEScanner".into(), 3);
        cat.senders.insert("libxpc.dylib".into(), 7);
        let procs = vec![("90".into(), "sharingd".into(), "/usr/libexec/sharingd".into())];
        (cat, procs)
    }

    fn vals(text: &str) -> Vec<String> {
        let (cat, procs) = fixture();
        predicate_with(text, &cat, &procs).into_iter().map(|r| r.0).collect()
    }

    #[test]
    fn keys_operators_values_and_connectors() {
        assert!(vals("").contains(&"subsystem ".to_string()));
        assert!(vals("sub").contains(&"subsystem ".to_string()));
        assert!(vals("subsystem ").contains(&"subsystem == ".to_string()));
        assert!(vals("subsystem ").contains(&"subsystem CONTAINS[c] ".to_string()));
        assert_eq!(vals("subsystem == ")[0], "subsystem == \"com.apple.xpc\" ");
        assert_eq!(vals("subsystem == \"com.apple.s"), ["subsystem == \"com.apple.sharing\" "]);
        assert!(vals("subsystem == \"com.apple.xpc\" ").contains(&"subsystem == \"com.apple.xpc\" AND ".to_string()));
        assert_eq!(
            vals("subsystem == \"com.apple.xpc\" AND category == ")[0],
            "subsystem == \"com.apple.xpc\" AND category == \"connection\" "
        );
        assert!(!vals("subsystem == \"com.apple.xpc\" AND category == ").iter().any(|v| v.contains("SFBLEScanner")));
        assert!(vals("(subsystem == \"x\" ").contains(&"(subsystem == \"x\" ) ".to_string()));
        assert!(vals("logType == ").contains(&"logType == \"fault\" ".to_string()));
        assert!(vals("processIdentifier ").contains(&"processIdentifier >= ".to_string()));
        assert_eq!(vals("processIdentifier == "), ["processIdentifier == 90 "]);
        assert!(vals("process == \"sh").contains(&"process == \"sharingd\" ".to_string()));
        assert!(vals("sender ENDSWITH ").contains(&"sender ENDSWITH \"libxpc.dylib\" ".to_string()));
        assert!(vals("category IN ").contains(&"category IN { \"connection\", ".to_string()));
        assert_eq!(vals("composedMessage CONTAINS "), ["composedMessage CONTAINS \""]);
        assert!(vals("signpostType == ").contains(&"signpostType == \"begin\" ".to_string()));
    }

    #[test]
    fn shorthand_queries() {
        assert_eq!(vals("s=com.apple.x"), ["s=com.apple.xpc "]);
        assert_eq!(vals("p=shar"), ["p=sharingd "]);
        assert!(vals("type=e").contains(&"type=error ".to_string()));
        assert_eq!(vals("s=com.apple.xpc and c=")[0], "s=com.apple.xpc and c=connection ");
        assert!(vals("p=foo|sh").contains(&"p=foo|sharingd ".to_string()));
        assert!(vals("").contains(&"s=".to_string()));
    }

    #[test]
    fn negatable_switches_split() {
        let t = split_negatable("options:\n    --[no-]debug   Control debug\n    -A, --archive <archive>   x");
        assert!(t.contains("--debug, --no-debug    Control debug"));
        let t = split_negatable("    -l, --last <num>[s|m|h|d] | boot Display recent\n    -l, --level default | info | debug Include events\n    -d, --device                  Collect");
        assert!(t.contains("    -l, --last <last>    Display recent"), "{t}");
        assert!(t.contains("    -l, --level <level>    Include events"), "{t}");
        assert!(t.contains("    -d, --device                  Collect"), "{t}");
    }

    #[test]
    fn modes_follow_the_scope() {
        let w = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(modes(&w(&["log", "config", "--mode"]), "").iter().any(|r| r.0 == "stream:live"));
        assert!(!modes(&w(&["log", "config", "--subsystem", "x", "--mode"]), "").iter().any(|r| r.0.starts_with("stream:")));
        assert_eq!(modes(&w(&["log", "config", "--mode"]), "level:info,persist:d")[0].0, "level:info,persist:default");
    }

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    /// The model is read from this Mac's own `log help` pages.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_installed_log_gives_each_option_the_right_kind_of_value() {
        let cmd = model().expect("/usr/bin/log help");
        let opt = |sub: &str, long: &str| {
            cmd.subcommands[sub].options.iter().find(|o| o.longs.iter().any(|l| l == long)).unwrap_or_else(|| panic!("log {sub} --{long}")).clone()
        };
        let offers = |sub: &str, long: &str| opt(sub, long).values.into_iter().map(|v| v.0).collect::<Vec<_>>();
        assert_eq!(opt("show", "predicate").kind, "value");
        assert!(offers("show", "style").contains(&"ndjson".to_string()));
        assert_eq!(offers("stats", "style"), ["human", "json"]);
        assert!(offers("show", "last").contains(&"boot".to_string()));
        assert!(!offers("collect", "last").contains(&"boot".to_string()));
        // macOS 27 names --archive in its help; an older one may not, and then there is nothing to offer.
        if help(&["help", "show"]).contains("--archive") {
            assert_eq!(opt("show", "archive").kind, "dir");
        }
        for topic in ["show", "predicates", "shorthand"] {
            assert!(cmd.subcommands["help"].subcommands.contains_key(topic), "{topic}");
        }
    }

    #[test]
    fn a_predicate_is_recognised_only_in_a_predicate_value() {
        let mac = cfg!(target_os = "macos");
        assert_eq!(predicate_slot(&words("log show --predicate")), mac);
        assert_eq!(predicate_slot(&words("/usr/bin/log stream --highlight-predicate")), mac);
        assert!(!predicate_slot(&words("log show --last")));
        assert!(!predicate_slot(&words("log --predicate")), "no subcommand");
        assert!(!predicate_slot(&words("log show")));
        assert!(!predicate_slot(&words("mylog show --predicate")));
        assert_eq!(slot(&words("log show --start")), Some(("show".into(), "start".into())));
        assert_eq!(option_value(&words("log show --subsystem a --subsystem b"), "subsystem").as_deref(), Some("b"));
        assert_eq!(option_value(&words("log config -S com.apple.x"), "subsystem").as_deref(), Some("com.apple.x"));
        assert_eq!(option_value(&words("log show --last 1h"), "subsystem"), None);
    }

    #[test]
    fn a_typed_date_is_local_time_and_anything_else_is_refused() {
        assert_eq!(ns_date_from_text("@978307200").as_deref(), Some("CAST(0, \"NSDate\")"));
        let secs = |t: &str| {
            let lit = ns_date_from_text(t).unwrap_or_else(|| panic!("{t}"));
            lit["CAST(".len()..lit.find(',').unwrap()].parse::<i64>().unwrap()
        };
        assert_eq!(secs("2026-03-10 12:00") - secs("2026-03-10 11:00"), 3600);
        assert_eq!(secs("2026-03-10T12:00:30") - secs("2026-03-10 12:00"), 30);
        assert_eq!(secs(" \"2026-03-10\" "), secs("2026-03-10 00:00:00"));
        for t in ["yesterday", "10/03/2026", "2026-3-10", "2026-03-10 12", "@noon", ""] {
            assert_eq!(ns_date_from_text(t), None, "{t:?}");
        }
    }

    #[test]
    fn the_subsystem_already_chosen_narrows_the_categories() {
        assert_eq!(selected_subsystem("subsystem == \"com.apple.xpc\" AND category == ").as_deref(), Some("com.apple.xpc"));
        assert_eq!(selected_subsystem("s=com.apple.xpc and c=").as_deref(), Some("com.apple.xpc"));
        assert_eq!(selected_subsystem("process == \"x\""), None);
        assert!(finished("process == \"x\" "));
        assert!(!finished("process == \"x\" AND "));
        assert!(!finished("process"));
    }

    #[test]
    fn comparisons_fit_the_field_type() {
        let ops = |ty| operators(ty).into_iter().map(|r| r.0).collect::<Vec<_>>();
        assert!(ops("string").contains(&"BEGINSWITH".to_string()));
        assert!(!ops("string").contains(&"<".to_string()));
        for ty in ["integer", "date"] {
            assert!(ops(ty).contains(&"BETWEEN".to_string()), "{ty}");
            assert!(!ops(ty).contains(&"CONTAINS".to_string()), "{ty}");
        }
        assert_eq!(ops("log type"), ["==", "!=", "IN"]);
    }

    #[test]
    fn values_come_from_what_runs_now_and_then_from_the_logs() {
        let (mut cat, mut procs) = fixture();
        cat.processes.insert("sharingd".into(), 9);
        cat.processes.insert("old-daemon".into(), 2);
        cat.process_paths.insert("/usr/libexec/old".into(), 2);
        cat.sender_paths.insert("/usr/lib/system/libxpc.dylib".into(), 5);
        procs.push(("91".into(), "kernel_task".into(), "kernel_task".into()));
        let v = |f: &str| values_for(f, None, &cat, &procs).into_iter().map(|r| r.0).collect::<Vec<_>>();
        // Running processes first, and no name twice.
        assert_eq!(v("process"), ["sharingd", "kernel_task", "old-daemon"]);
        // Only real paths.
        assert_eq!(v("processImagePath"), ["/usr/libexec/sharingd", "/usr/libexec/old"]);
        assert_eq!(v("processIdentifier"), ["90", "91"]);
        assert_eq!(v("sender"), ["libxpc.dylib"]);
        assert_eq!(v("senderImagePath"), ["/usr/lib/system/libxpc.dylib"]);
        assert_eq!(v("category"), ["connection", "SFBLEScanner"]);
        assert_eq!(v("date").len(), date_presets().len());
        assert!(v("threadIdentifier").is_empty());
        #[cfg(target_os = "macos")]
        assert_eq!(v("bootUUID"), [boot_uuid().expect("sysctl")]);
    }

    #[test]
    fn option_values_for_times_zones_and_modes() {
        let c = |line: &str, typed: &str| candidates(&words(line), typed).into_iter().map(|r| r.0).collect::<Vec<_>>();
        let times = c("log show --start", "");
        assert_eq!(times.len(), 5);
        for t in &times {
            assert!(ns_date_from_text(t).is_some(), "a time the builder itself can read: {t}");
        }
        assert_eq!(c("log show --end", "").len(), 5);
        let zones = c("log show --timezone", "");
        assert!(zones.contains(&"local".to_string()));
        assert!(zones.contains(&"Europe/Paris".to_string()), "zones in folders are found");
        assert!(!zones.iter().any(|z| z.contains(".tab")), "tables are not zones");
        assert!(c("log config --mode", "").contains(&"level:debug".to_string()));
        assert!(c("log show --style", "").is_empty(), "fixed lists come from the model");
        assert!(c("log --start", "").is_empty(), "no subcommand");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn users_are_offered_by_name_and_number_without_service_accounts() {
        let rows = candidates(&words("log stream --user"), "");
        assert!(rows.contains(&("root".to_string(), "uid 0".to_string())));
        assert!(rows.contains(&("0".to_string(), "root".to_string())));
        assert!(!rows.iter().any(|r| r.0.starts_with('_') && r.0 != "_spotlight"));
    }

    #[test]
    fn a_day_or_time_that_does_not_exist_is_not_moved_to_another() {
        for t in ["2026-02-30", "2026-02-29", "2026-04-31", "2026-13-01", "2026-00-10", "2026-01-00", "2026-01-01 24:00", "2026-01-01 10:60", "2026-01-01 10:00:60"] {
            assert_eq!(ns_date_from_text(t), None, "{t}");
        }
        for t in ["2028-02-29", "2026-12-31 23:59:59"] {
            assert!(ns_date_from_text(t).is_some(), "{t}");
        }
    }
}
