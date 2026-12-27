//! `complete-me log-predicate`: a guided, step-by-step builder for macOS `log` predicates.
//!
//! Each step is one fzf screen with a header saying where you are (1 field › 2 comparison ›
//! 3 value › 4 next), an explanation beside every choice and a preview pane. Values come from
//! this Mac (subsystems, categories, processes, senders), most active first; you can always type
//! your own. The last step test-runs the predicate against the last minute of logs.
use super::macos_log::{self as ml, Expect, Tok};
use super::Rows;
use crate::util::{run_captured_status, shquote, QueryStatus};
use std::time::Duration;

const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const CYAN: &str = "\x1b[36m";
const RESET: &str = "\x1b[0m";

/// Fields in the order most people need them.
const COMMON_FIRST: &[&str] = &[
    "subsystem", "category", "process", "messageType", "eventMessage", "composedMessage", "sender", "processImagePath",
    "senderImagePath", "processIdentifier", "logType", "eventType", "type", "date",
];

fn ordered_fields() -> Rows {
    let mut rows: Rows = vec![];
    for f in COMMON_FIRST.iter().copied().chain(ml::FIELDS.iter().map(|(f, _, _)| *f)) {
        if rows.iter().any(|(v, _)| v == f) {
            continue;
        }
        if let Some((_, t, d)) = ml::FIELDS.iter().find(|(n, _, _)| *n == f) {
            rows.push((f.to_string(), format!("{d}  [{t}]")));
        }
    }
    rows
}

/// One fzf screen. Returns the chosen values, or the typed query when `free` and nothing was
/// chosen. None when cancelled.
fn pick(rows: &Rows, prompt: &str, header: &str, preview: &str, free: bool, multi: bool) -> Option<Vec<String>> {
    use std::io::Write;
    // Search only the value (so `com.apple.xpc` beats `com.apple.xpc.alarm`); the explanation
    // sits in its own column, aligned with a tab stop.
    let width = rows.iter().map(|(v, _)| v.chars().count()).max().unwrap_or(0).clamp(8, 46) + 2;
    let input: String = rows.iter().map(|(v, d)| format!("{v}\t{BOLD}{v}{RESET}\t{DIM}{d}{RESET}\n")).collect();
    let mut args: Vec<String> = [
        "--ansi", "--delimiter", "\t", "--with-nth", "2,3", "--tiebreak", "chunk,index", "--height", "85%",
        "--layout", "reverse", "--border", "rounded", "--info", "inline-right", "--preview-window", "down,40%,wrap,border-top",
        "--header-first",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.extend(["--tabstop".into(), width.to_string()]);
    // Values are searched by themselves; date presets also by their names ("1 hour ago").
    let by_name = rows.iter().any(|(v, _)| v.starts_with("CAST("));
    args.extend(["--nth".into(), if by_name { "1,2".into() } else { "1".into() }]);
    args.extend(["--prompt".into(), prompt.into(), "--header".into(), header.into()]);
    if !preview.is_empty() {
        args.extend(["--preview".into(), preview.into()]);
    }
    if free {
        args.push("--print-query".into());
    }
    if multi {
        args.extend(["--multi".into(), "--bind".into(), "tab:toggle+down".into()]);
    }
    let mut cmd = std::process::Command::new("fzf");
    cmd.args(&args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::inherit());
    cmd.env_remove("FZF_DEFAULT_OPTS");
    let mut child = cmd.spawn().ok()?;
    let _ = child.stdin.take()?.write_all(input.as_bytes());
    let out = child.wait_with_output().ok()?;
    let code = out.status.code().unwrap_or(130);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines: Vec<&str> = text.lines().collect();
    let query = if free && !lines.is_empty() { lines.remove(0).to_string() } else { String::new() };
    let picked: Vec<String> = lines.iter().filter_map(|l| l.split('\t').next()).filter(|s| !s.is_empty()).map(String::from).collect();
    match code {
        0 if !picked.is_empty() => Some(picked),
        0 | 1 if free && !query.is_empty() => Some(vec![query]),
        _ => None,
    }
}

fn steps_line(step: usize) -> String {
    ["field", "comparison", "value", "next"]
        .iter()
        .enumerate()
        .map(|(i, n)| if i + 1 == step { format!("{BOLD}{CYAN}{} {n}{RESET}", i + 1) } else { format!("{DIM}{} {n}{RESET}", i + 1) })
        .collect::<Vec<_>>()
        .join(&format!("{DIM} › {RESET}"))
}

/// `complete-me _log-pred-preview STEP PREDICATE [ITEM]`: the builder's preview pane.
pub fn preview(args: &[String]) -> i32 {
    preview_to(args, &mut std::io::stdout())
}

fn preview_to(args: &[String], w: &mut dyn std::io::Write) -> i32 {
    let step = args.first().map(String::as_str).unwrap_or("");
    let pred = args.get(1).cloned().unwrap_or_default();
    let item = args.get(2).cloned().unwrap_or_default();
    let so_far = if pred.trim().is_empty() { format!("{DIM}(empty){RESET}") } else { format!("{BOLD}{pred}{RESET}") };
    let _ = writeln!(w, "predicate so far: {so_far}");
    match step {
        "field" => {
            if let Some((f, t, d)) = ml::FIELDS.iter().find(|(f, _, _)| *f == item) {
                let _ = writeln!(w, "\n{BOLD}{f}{RESET}  ({t})\n{d}");
                let example = match *t {
                    "string" => format!("{f} == \"…\"   ·   {f} CONTAINS[c] \"…\"   ·   {f} BEGINSWITH \"…\""),
                    "integer" => format!("{f} == 123   ·   {f} >= 100"),
                    "date" => format!("{f} >= \"{}\"", ml::now_local(-3600)),
                    _ => format!("{f} == \"{}\"", ml::ENUMS.iter().find(|(n, _)| n == t).map(|(_, v)| v[0]).unwrap_or("…")),
                };
                let _ = writeln!(w, "\nexamples:  {example}");
            } else if item == "(" {
                let _ = writeln!(w, "\nStart a group, as in (A OR B) AND C.");
            } else if item == "NOT" {
                let _ = writeln!(w, "\nExclude what the next condition matches.");
            }
        }
        "next" if item == "done" => {
            if pred.trim().is_empty() {
                return 0;
            }
            let _ = writeln!(w, "\n{DIM}testing against the last minute of logs…{RESET}");
            let argv: Vec<String> = ["/usr/bin/log", "show", "--last", "1m", "--info", "--style", "compact", "--predicate", pred.as_str()]
                .iter()
                .map(|s| s.to_string())
                .collect();
            let (out, status) = run_captured_status(&argv, Duration::from_secs(8));
            let lines: Vec<&str> = out.lines().filter(|l| !l.starts_with("Timestamp") && !l.trim().is_empty()).collect();
            // `log` exits non-zero when it refuses a predicate. Its words for that vary, and a
            // matching event may well say "error".
            if matches!(status, QueryStatus::Failed(_)) {
                let _ = writeln!(w, "{BOLD}log rejected the predicate:{RESET}\n{out}");
            } else {
                let _ = writeln!(w, "{BOLD}{} matching events{RESET} in the last minute (newest last):\n", lines.len());
                for l in lines.iter().rev().take(30).rev() {
                    let _ = writeln!(w, "{l}");
                }
            }
        }
        "next" => {
            let what = match item.as_str() {
                "AND" => "Add a condition that must also match.",
                "OR" => "Add an alternative: either condition may match.",
                "AND NOT" => "Exclude events that match the next condition.",
                ")" => "Close the open group.",
                _ => "",
            };
            let _ = writeln!(w, "\n{what}");
        }
        _ => {}
    }
    0
}

/// `complete-me log-predicate [--shell S] [--line LEFT]`: build a predicate and print
/// `replace<TAB>TOKEN` (the predicate being typed) or `insert<TAB>TEXT`.
pub fn build(args: &[String]) -> i32 {
    if crate::util::which("fzf").is_none() {
        eprintln!("complete-me: the log predicate builder needs fzf (brew install fzf)");
        return 1;
    }
    build_steps(args).unwrap_or(130)
}

/// Date presets: (literal log needs, "local time · what"), newest first.
fn dates() -> Rows {
    ml::date_presets()
}

/// The text to put in the predicate for a chosen or typed value of a field of type `ty`.
fn literal(ty: &str, v: &str) -> String {
    match ty {
        "integer" => v.to_string(),
        "date" if v.starts_with("CAST(") => v.to_string(),
        "date" => ml::ns_date_from_text(v).unwrap_or_else(|| ml::quote(v)),
        _ => ml::quote(v),
    }
}

fn build_steps(args: &[String]) -> Option<i32> {
    let a = crate::util::Args::parse(args, &["--shell", "--line", "--current"]);
    let shell = a.value("--shell").unwrap_or_else(|| "fish".into());
    let left = a.value("--line").unwrap_or_default();
    let line = crate::extras::split_line(&left);
    let in_slot = ml::predicate_slot(&line.words);
    let mut pred = if in_slot { line.cur.clone() } else { a.value("--current").unwrap_or_default() };
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "complete-me".into());
    let cat = ml::catalog();
    let procs = ml::processes();
    loop {
        let trimmed = pred.trim_end().to_string();
        let toks = ml::tokenize(&trimmed);
        let pv = |step: &str| format!("{} _log-pred-preview {step} {} {{1}}", shquote(&exe), shquote(&trimmed));
        let chosen = match ml::expect(&toks) {
            Expect::Key => {
                let mut rows = ordered_fields();
                rows.push(("(".into(), "start a group of conditions".into()));
                rows.push(("NOT".into(), "exclude the next condition".into()));
                let header = format!("{}\nWhat should the events match? Pick a field.  {DIM}ESC cancels{RESET}", steps_line(1));
                let p = pick(&rows, "field › ", &header, &pv("field"), false, false)?;
                format!("{} ", p[0])
            }
            Expect::Operator(f) => {
                let ty = ml::field_type(&f).unwrap_or("string");
                let header = format!("{}\nHow should {BOLD}{f}{RESET} ({ty}) compare?", steps_line(2));
                let p = pick(&ml::operators(ty), "compare › ", &header, "", false, false)?;
                format!("{} ", p[0])
            }
            Expect::Value(f, op) => {
                let ty = ml::field_type(&f).unwrap_or("string");
                let sub = ml::selected_subsystem(&trimmed);
                let vals = if ty == "date" { dates() } else { ml::values_for(&f, sub.as_deref(), &cat, &procs) };
                let set = op == "IN";
                if op == "BETWEEN" {
                    // A range: pick (or type) the low end, then the high end.
                    let q = |v: &str| literal(ty, v);
                    let h1 = format!("{}\n{BOLD}{f}{RESET} BETWEEN … : the {BOLD}start{RESET} of the range. Pick or type, then Enter.", steps_line(3));
                    let lo = pick(&vals, "from › ", &h1, "", true, false)?;
                    let h2 = format!("{}\n{BOLD}{f}{RESET} BETWEEN {} … : the {BOLD}end{RESET} of the range.", steps_line(3), q(&lo[0]));
                    let hi = pick(&vals, "to › ", &h2, "", true, false)?;
                    let chosen = format!("{{ {}, {} }} ", q(&lo[0]), q(&hi[0]));
                    if !pred.is_empty() && !pred.ends_with(char::is_whitespace) {
                        pred.push(' ');
                    }
                    pred.push_str(&chosen);
                    continue;
                }
                let header = if vals.is_empty() {
                    format!("{}\nType the {f} to match ({ty}) and press Enter.", steps_line(3))
                } else {
                    format!(
                        "{}\nWhich {BOLD}{f}{RESET}? {} on this Mac, most active first. Type to filter, or type your own and press Enter.{}",
                        steps_line(3),
                        vals.len(),
                        if set { "  TAB marks several." } else { "" }
                    )
                };
                let p = pick(&vals, &format!("{f} › "), &header, "", true, set)?;
                let q = |v: &str| literal(ty, v);
                if set {
                    format!("{{ {} }} ", p.iter().map(|v| q(v)).collect::<Vec<_>>().join(", "))
                } else if op == "BETWEEN" {
                    format!("{{ {} }} ", p[0])
                } else {
                    format!("{} ", q(&p[0]))
                }
            }
            Expect::Connector => {
                let open = toks.iter().filter(|(_, t)| *t == Tok::Open).count() > toks.iter().filter(|(_, t)| *t == Tok::Close).count();
                let mut rows: Rows = vec![
                    ("done".into(), "✓ finished: put this predicate on the command line".into()),
                    ("AND".into(), "add a condition that must also match".into()),
                    ("OR".into(), "add an alternative".into()),
                    ("AND NOT".into(), "exclude what the next condition matches".into()),
                ];
                if open {
                    rows.insert(0, (")".into(), "close the group".into()));
                }
                let header = format!("{}\nDone, or add another condition?  {DIM}the preview test-runs it on the last minute{RESET}", steps_line(4));
                let p = pick(&rows, "next › ", &header, &pv("next"), false, false)?;
                if p[0] == "done" {
                    break;
                }
                format!("{} ", p[0])
            }
        };
        if !pred.is_empty() && !pred.ends_with(char::is_whitespace) && !pred.ends_with('(') {
            pred.push(' ');
        }
        pred.push_str(&chosen);
    }
    let pred = pred.trim().to_string();
    let quoted = crate::rx::quote_for(&shell, &pred);
    if in_slot {
        println!("replace\t{quoted}");
    } else if line.words.first().is_some_and(|w| w.rsplit('/').next() == Some("log")) {
        println!("insert\t--predicate {quoted} ");
    } else if line.words.is_empty() {
        println!("insert\tlog show --last 1h --info --predicate {quoted}");
    } else {
        println!("insert\t{quoted} ");
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text without its colour codes, as a person reads it.
    fn plain(s: &str) -> String {
        s.replace(DIM, "").replace(BOLD, "").replace(CYAN, "").replace(RESET, "")
    }

    fn shown(args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut out = vec![];
        assert_eq!(preview_to(&args, &mut out), 0, "the pane never fails: {args:?}");
        plain(&String::from_utf8(out).unwrap())
    }

    #[test]
    fn the_field_screen_lists_the_usual_fields_first_and_each_field_once() {
        let names: Vec<String> = ordered_fields().into_iter().map(|r| r.0).collect();
        // A misspelt name in COMMON_FIRST would silently drop out of the list.
        assert_eq!(names[..COMMON_FIRST.len()], *COMMON_FIRST);
        assert_eq!(names[..3], ["subsystem", "category", "process"]);
        let mut sorted = names.clone();
        sorted.sort();
        let mut all: Vec<&str> = ml::FIELDS.iter().map(|f| f.0).collect();
        all.sort();
        assert_eq!(sorted, all);
        let rows = ordered_fields();
        let pid = rows.iter().find(|r| r.0 == "processIdentifier").unwrap();
        assert_eq!(pid.1, "pid of the originating process  [integer]");
    }

    #[test]
    fn every_enumerated_field_type_has_values_to_offer() {
        for (field, ty, _) in ml::FIELDS {
            if !["string", "integer", "date", "uuid"].contains(ty) {
                assert!(ml::ENUMS.iter().any(|(t, v)| t == ty && !v.is_empty()), "{field}: no values for {ty}");
            }
        }
    }

    #[test]
    fn the_step_line_names_the_four_steps_and_marks_the_current_one() {
        let names = ["1 field", "2 comparison", "3 value", "4 next"];
        for step in 1..=4 {
            let line = steps_line(step);
            assert_eq!(plain(&line), "1 field › 2 comparison › 3 value › 4 next");
            for (i, name) in names.iter().enumerate() {
                assert_eq!(line.contains(&format!("{BOLD}{CYAN}{name}{RESET}")), i + 1 == step, "step {step}: {name}");
                assert_eq!(line.contains(&format!("{DIM}{name}{RESET}")), i + 1 != step, "step {step}: {name}");
            }
        }
    }

    #[test]
    fn a_value_is_written_the_way_its_field_type_needs() {
        assert_eq!(literal("integer", "90"), "90");
        assert_eq!(literal("string", "90"), "\"90\"");
        assert_eq!(literal("string", r#"say "hi" \ bye"#), r#""say \"hi\" \\ bye""#);
        assert_eq!(literal("log type", "error"), "\"error\"");
        // Dates: a chosen preset stays, a typed date is turned into the form `log` accepts.
        assert_eq!(literal("date", "CAST(5, \"NSDate\")"), "CAST(5, \"NSDate\")");
        assert_eq!(literal("date", "@978307260"), "CAST(60, \"NSDate\")");
        assert!(literal("date", "2026-12-24 10:30").starts_with("CAST("));
        assert_eq!(literal("date", "yesterday"), "\"yesterday\"");
        // Only a date field takes CAST(…) as it is: elsewhere it is text to look for.
        assert_eq!(literal("string", "CAST(x"), "\"CAST(x\"");
    }

    #[test]
    fn date_choices_go_back_in_time_and_are_used_unchanged() {
        let rows = dates();
        let what: Vec<&str> = rows.iter().map(|r| r.1.split(" · ").nth(1).unwrap()).collect();
        assert_eq!(
            what,
            ["now", "5 minutes ago", "15 minutes ago", "1 hour ago", "6 hours ago", "24 hours ago", "start of today", "start of yesterday"]
        );
        let at: Vec<i64> = rows
            .iter()
            .map(|(v, _)| v.strip_prefix("CAST(").and_then(|v| v.strip_suffix(", \"NSDate\")")).unwrap().parse().unwrap())
            .collect();
        for (i, gap) in [300, 600, 2700, 18000, 64800].into_iter().enumerate() {
            assert_eq!(at[i] - at[i + 1], gap, "{}", what[i + 1]);
        }
        // Two midnights, a day apart (an hour more or less when the clocks change).
        assert!((at[6] - at[7] - 86400).abs() <= 3600);
        assert!(at[6] <= at[0] && at[0] - at[6] <= 90000);
        for (v, d) in &rows {
            assert_eq!(literal("date", v), *v, "{d}");
        }
    }

    #[test]
    fn the_preview_without_arguments_shows_an_empty_predicate_and_nothing_else() {
        assert_eq!(shown(&[]), "predicate so far: (empty)\n");
        assert_eq!(shown(&["no-such-step", "a == 1", "x"]), "predicate so far: a == 1\n");
        assert_eq!(shown(&["field", "  "]), "predicate so far: (empty)\n");
        assert_eq!(shown(&["field", "", "no-such-field"]), "predicate so far: (empty)\n");
    }

    #[test]
    fn the_field_preview_explains_the_field_with_an_example_of_its_type() {
        let s = shown(&["field", "", "process"]);
        assert!(s.contains("process  (string)\nname of the process that originated the event\n"), "{s}");
        assert!(s.contains(r#"process BEGINSWITH "…""#), "{s}");
        assert!(shown(&["field", "", "size"]).contains("size == 123   ·   size >= 100"));
        assert!(shown(&["field", "", "logType"]).contains(r#"logType == "default""#));
        assert!(shown(&["field", "", "signpostScope"]).contains(r#"signpostScope == "thread""#));
        let s = shown(&["field", "", "date"]);
        let example = s.split("date >= \"").nth(1).unwrap().split('"').next().unwrap();
        assert!(ml::ns_date_from_text(example).is_some(), "the example date is one the builder takes: {example}");
        assert!(shown(&["field", "", "("]).contains("Start a group"));
        assert!(shown(&["field", "", "NOT"]).contains("Exclude what the next condition matches"));
    }

    #[test]
    fn the_next_preview_says_what_each_connector_does() {
        for (item, says) in [
            ("AND", "must also match"),
            ("OR", "either condition may match"),
            ("AND NOT", "Exclude events"),
            (")", "Close the open group"),
        ] {
            let s = shown(&["next", "a == 1", item]);
            assert!(s.contains(says), "{item}: {s}");
        }
        // Nothing to test-run yet: `log` is not started.
        assert_eq!(shown(&["next", " ", "done"]), "predicate so far: (empty)\n");
    }

    /// Real `/usr/bin/log`: it names no "error" when it refuses these.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_predicate_log_refuses_is_reported_as_rejected_not_as_matches() {
        for bad in ["subsystem ==", "nosuchfield == \"x\"", "date >= \"yesterday\""] {
            let s = shown(&["next", bad, "done"]);
            assert!(s.contains("log rejected the predicate:\n"), "{bad}: {s}");
            assert!(!s.contains("matching events"), "{bad}: {s}");
        }
    }

    /// A real event that mentions "error", as the only match.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_match_that_mentions_an_error_is_not_a_rejected_predicate() {
        let token = format!("complete-me-error-test-{}", std::process::id());
        assert!(std::process::Command::new("/usr/bin/logger").arg(&token).status().unwrap().success());
        let pred = format!("process == \"logger\" AND eventMessage == \"{token}\"");
        // The log store takes a moment to show a new event.
        let mut s = String::new();
        for _ in 0..10 {
            s = shown(&["next", &pred, "done"]);
            if !s.contains("0 matching events") {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        assert!(s.contains("1 matching events"), "{s}");
        assert!(!s.contains("rejected"), "{s}");
    }
}
