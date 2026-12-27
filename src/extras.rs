//! The fish-only extras, for bash and zsh: one engine both shells ask on TAB.
//!
//!   complete-me extras --shell bash|zsh [--history] -- LINE-LEFT-OF-CURSOR
//!
//! With --history, recent history lines (most recent first) arrive on stdin. Output: a first line
//! `replace` (use these candidates), `add` (combine with the shell's candidates), or `block`
//! (a protected value slot), plus a TAB and the word under the cursor as typed, then
//! `group<TAB>word<TAB>description` lines. Words are complete, already quoted for the shell where
//! quoting matters (regex patterns), and filtered by what has been typed so far.
use crate::util::{sq, Args};
use crate::{findhelp, re, rx, sshopts};
use std::time::Duration;

#[derive(Debug, Default, PartialEq)]
pub struct Line {
    /// Words of the current simple command before the cursor word (unquoted), wrappers removed.
    pub words: Vec<String>,
    /// The word under the cursor exactly as typed (quotes included).
    pub raw: String,
    /// The same word unquoted.
    pub cur: String,
    pub(crate) scope: crate::scope::Scope,
}

/// Split the text left of the cursor into the current command's words. Lenient: an unterminated
/// quote is the word being typed; `|`, `;`, `&&`, `||`, `&`, `(` start a new command.
pub fn split_line(s: &str) -> Line {
    split_line_with(s, &[])
}

/// Put what an alias stands for in its place: ALIASES are NAME=WORDS, as the shell has them. Each is used
/// once, for `ls` may stand for `ls -l`. One that is more than a simple command stays as it is.
fn expand_aliases(words: &mut Vec<String>, aliases: &[String]) {
    let mut left: Vec<_> = aliases.iter().filter_map(|alias| alias.split_once('=')).collect();
    let at = words.iter().take_while(|word| crate::cmdline::assignment(word)).count();
    while let Some(i) = words.get(at).and_then(|word| left.iter().position(|(name, _)| name == word)) {
        let (_, body) = left.swap_remove(i);
        if body.contains(['|', ';', '&', '(', '<', '>', '`', '$', '\n']) {
            return;
        }
        words.splice(at..=at, crate::util::shell_words(body));
    }
}

fn split_line_with(s: &str, aliases: &[String]) -> Line {
    let mut words: Vec<String> = vec![];
    let (mut cur, mut raw) = (String::new(), String::new());
    let mut have = false;
    let mut chars = s.chars().peekable();
    let flush = |words: &mut Vec<String>, cur: &mut String, raw: &mut String, have: &mut bool| {
        if *have {
            words.push(std::mem::take(cur));
        }
        raw.clear();
        *have = false;
    };
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                have = true;
                raw.push(c);
                for n in chars.by_ref() {
                    raw.push(n);
                    if n == '\'' {
                        break;
                    }
                    cur.push(n);
                }
            }
            '"' => {
                have = true;
                raw.push(c);
                while let Some(n) = chars.next() {
                    raw.push(n);
                    match n {
                        '"' => break,
                        '\\' => match chars.peek() {
                            Some(&q) if "\\\"$`".contains(q) => {
                                raw.push(q);
                                cur.push(q);
                                chars.next();
                            }
                            _ => cur.push('\\'),
                        },
                        n => cur.push(n),
                    }
                }
            }
            '\\' => {
                have = true;
                raw.push(c);
                if let Some(n) = chars.next() {
                    raw.push(n);
                    cur.push(n);
                }
            }
            '|' | ';' | '&' | '(' | '\n' => {
                flush(&mut words, &mut cur, &mut raw, &mut have);
                words.clear();
            }
            c if c.is_whitespace() => flush(&mut words, &mut cur, &mut raw, &mut have),
            c => {
                have = true;
                raw.push(c);
                cur.push(c);
            }
        }
    }
    expand_aliases(&mut words, aliases);
    let (words, scope) = crate::scope::normalize(words);
    Line { words, raw, cur, scope }
}

fn basename(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

// ------------------------------------------------------------ slots

const REGEX_TOOLS: &[&str] = &["grep", "egrep", "rgrep", "zgrep", "ugrep", "rg", "sed", "gsed"];

/// True when the cursor is where the pattern goes (mirrors the fish runtime's rule).
pub fn regex_slot(words: &[String]) -> bool {
    let Some(tool) = words.first().map(|w| basename(w)) else { return false };
    let prev = words.last().map(|s| s.as_str()).unwrap_or("");
    if tool == "find" {
        return prev == "-regex" || prev == "-iregex";
    }
    if !REGEX_TOOLS.contains(&tool) {
        return false;
    }
    let argopts: &[&str] = match tool {
        "rg" => &["-A", "-B", "-C", "-m", "-d", "-g", "-t", "-T", "-j", "-M", "-r", "-E", "--max-count", "--glob", "--iglob",
            "--type", "--type-not", "--threads", "--max-columns", "--replace", "--max-depth", "--encoding", "--sort", "--sortr",
            "--pre", "--pre-glob", "--colors"],
        "sed" | "gsed" => &["-l"],
        _ => &["-A", "-B", "-C", "-m", "-d", "-D", "--max-count", "--include", "--exclude", "--exclude-dir", "--label",
            "--group-separator"],
    };
    if ["-e", "--regexp", "--expression"].contains(&prev) {
        return true;
    }
    let mut skip = false;
    for t in &words[1..] {
        if skip {
            skip = false;
            continue;
        }
        match t.as_str() {
            "-e" | "--regexp" | "-f" | "--file" | "--expression" => return false,
            t if t.starts_with('-') => skip = argopts.contains(&t),
            _ => return false,
        }
    }
    true
}

/// `Some(block)` when the cursor is inside an open `find … -exec CMD …` (words after -exec).
pub fn find_exec_block(words: &[String]) -> Option<Vec<String>> {
    let mut idx = None;
    for (i, t) in words.iter().enumerate() {
        match t.as_str() {
            "-exec" | "-execdir" | "-ok" | "-okdir" => idx = Some(i),
            ";" => idx = None,
            "+" if i > 0 && words[i - 1] == "{}" => idx = None,
            _ => {}
        }
    }
    idx.map(|i| words[i + 1..].to_vec())
}

const FIND_VALUED: &[&str] = &["-type", "-xtype", "-size", "-mtime", "-atime", "-ctime", "-mmin", "-amin", "-cmin", "-perm",
    "-name", "-iname", "-lname", "-ilname", "-path", "-ipath", "-wholename", "-maxdepth", "-mindepth", "-regextype", "-printf",
    "-newermt", "-newerct", "-newerat"];

// ------------------------------------------------------------ clipboard

fn read_stdout(argv: &[&str], timeout: Duration) -> String {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let Ok(mut child) = Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::piped())
        .stderr(Stdio::null()).process_group(0).spawn() else { return String::new() };
    let pid = child.id() as i32;
    let mut so = child.stdout.take().unwrap();
    let t = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = so.by_ref().take(8192).read_to_end(&mut b);
        b
    });
    let start = std::time::Instant::now();
    while let Ok(None) = child.try_wait() {
        if start.elapsed() > timeout {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    unsafe { libc::kill(-pid, libc::SIGKILL) };
    let _ = child.wait();
    String::from_utf8_lossy(&t.join().unwrap_or_default()).into_owned()
}

pub fn clipboard_text() -> String {
    if let Ok(t) = std::env::var("COMPLETE_ME_CLIPBOARD") {
        return t;
    }
    let set = |v: &str| std::env::var_os(v).is_some_and(|x| !x.is_empty());
    let have = |c: &str| crate::util::which(c).is_some();
    let t = Duration::from_millis(400);
    if set("WAYLAND_DISPLAY") && have("wl-paste") {
        read_stdout(&["wl-paste", "-n", "-t", "text"], t)
    } else if set("DISPLAY") && have("xclip") {
        read_stdout(&["xclip", "-o", "-selection", "clipboard"], t)
    } else if set("DISPLAY") && have("xsel") {
        read_stdout(&["xsel", "-ob"], t)
    } else if have("pbpaste") {
        read_stdout(&["pbpaste"], t)
    } else {
        String::new()
    }
}

fn url_unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The clipboard as a candidate, only when it is ONE line that fits the slot (want: git|url|path|dir).
/// Passwords, prose and code never qualify.
pub fn clip(text: &str, want: &str) -> Option<(String, String)> {
    let text: String = text.chars().take(4096).collect();
    let lines: Vec<&str> = text.trim().lines().collect();
    if lines.len() != 1 {
        return None;
    }
    let mut c = lines[0].trim().to_string();
    if c.is_empty() {
        return None;
    }
    let exists = |p: &str| std::path::Path::new(p).exists();
    if c.contains(' ') && !c.starts_with("file://") && !exists(&c) {
        return None;
    }
    if let Some(r) = c.strip_prefix("file://") {
        c = url_unescape(r.strip_prefix("localhost").unwrap_or(r));
    }
    let home = crate::util::home().to_string_lossy().into_owned();
    let expand = |p: &str| if let Some(r) = p.strip_prefix('~') { format!("{home}{r}") } else { p.to_string() };
    match want {
        "git" => {
            let shape = re!(r"^(git@[\w.-]+:[\w./~-]+|(ssh|git|https?)://[\w.@:-]+/[\w./~-]+)$");
            let gitty = re!(r"\.git/?$|^git@|^ssh://|^git://|github\.com|gitlab|bitbucket|codeberg|sr\.ht|gitea|forgejo|//git\.");
            if crate::util::is_match(shape, &c) && crate::util::is_match(gitty, &c) {
                return Some((c.trim_end_matches('/').to_string(), "git URL from clipboard".into()));
            }
            None
        }
        "url" => crate::util::is_match(re!(r"^(https?|ftp)://\S+$"), &c).then(|| (c.clone(), "URL from clipboard".into())),
        _ => {
            let p = expand(&c);
            let md = std::fs::metadata(&p).ok()?;
            if md.is_dir() {
                Some((format!("{}/", c.trim_end_matches('/')), "directory from clipboard".into()))
            } else if want == "path" {
                Some((c, "file from clipboard".into()))
            } else {
                None
            }
        }
    }
}

const URL_CMDS: &[&str] = &["curl", "wget", "xh", "http", "https", "aria2c", "yt-dlp", "mpv", "xdg-open", "open", "firefox",
    "chromium", "links", "lynx", "w3m"];
const PATH_CMDS: &[&str] = &["cat", "less", "more", "bat", "vim", "nvim", "vi", "nano", "hx", "code", "subl", "cp", "mv", "ln",
    "tar", "unzip", "file", "stat", "du", "ls", "head", "tail", "diff", "source", ".", "rsync", "scp", "chmod", "chown", "wc",
    "sha256sum", "md5sum"];

/// Which clipboard shape fits here, if any.
pub fn clip_want(words: &[String]) -> Option<&'static str> {
    let cmd = basename(words.first()?);
    let has = |w: &str| words.iter().skip(1).any(|x| x == w);
    match cmd {
        "git" if has("clone") || has("remote") && (has("add") || has("set-url")) || has("submodule") && has("add") => Some("git"),
        "cd" | "pushd" => Some("dir"),
        c if URL_CMDS.contains(&c) => Some("url"),
        c if PATH_CMDS.contains(&c) => Some("path"),
        _ => None,
    }
}

// ------------------------------------------------------------ history

/// Options of `cmd` that take a value, from its generated model (`-p`, `--port`, `-name`).
pub fn valued_opts(cmd: &str) -> Vec<String> {
    let Ok(json) = std::fs::read_to_string(crate::util::cache_dir("json").join(format!("{cmd}.json"))) else { return vec![] };
    let mut out = vec![];
    let r = re!(r#"\{"shorts":\[([^\]]*)\],"longs":\[([^\]]*)\],"olds":\[([^\]]*)\],"arg":""#);
    for c in crate::util::find_all(r, &json) {
        for (i, dash) in [(1, "-"), (2, "--"), (3, "-")] {
            for n in crate::util::group(&c, i).split(',').map(|s| s.trim_matches('"')).filter(|s| !s.is_empty()) {
                out.push(format!("{dash}{n}"));
            }
        }
    }
    out
}

/// The positional words: options dropped, and so are their values (known from the model, or a
/// bare number after a short option, as in `-p 2222`).
fn positional(ws: &[String], valued: &[String]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < ws.len() {
        let w = &ws[i];
        if w.starts_with('-') && w.len() > 1 {
            let next_is_value = ws.get(i + 1).is_some_and(|n| {
                !n.starts_with('-') && (valued.contains(w) || w.len() == 2 && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            });
            i += if next_is_value && !w.contains('=') { 2 } else { 1 };
            continue;
        }
        out.push(w.clone());
        i += 1;
    }
    out
}

/// Arguments used before at this position: history lines whose positional words start with the
/// ones typed so far contribute the positional words that followed. Most recent first, max 25.
pub fn history_args(history: &[String], words: &[String], cur: &str) -> Vec<(String, String)> {
    let valued = valued_opts(basename(&words[0]));
    let want = positional(words, &valued);
    let mut seen: Vec<String> = vec![];
    for line in history {
        let l = split_line(line);
        if l.words.is_empty() && l.cur.is_empty() {
            continue;
        }
        if crate::live::restore_password_slot(&l.words, &l.cur) { continue; }
        let mut ws = l.words;
        if !l.cur.is_empty() {
            ws.push(l.cur);
        }
        let pos = positional(&ws, &valued);
        if pos.len() <= want.len() || pos[1..want.len()] != want[1..] || basename(&pos[0]) != basename(&want[0]) {
            continue;
        }
        for t in &pos[want.len()..] {
            if t.starts_with(cur) && !t.is_empty() && !seen.contains(t) {
                seen.push(t.clone());
            }
        }
        if seen.len() >= 25 {
            break;
        }
    }
    seen.into_iter()
        .map(|t| {
            let md = std::fs::metadata(&t);
            match md {
                Ok(m) if m.is_dir() => (format!("{}/", t.trim_end_matches('/')), "directory you used here before".into()),
                Ok(_) => (t, "file you used here before".into()),
                Err(_) => (t, "used here before".into()),
            }
        })
        .collect()
}

/// Values given to option `flag` of `cmd` before (`--flag v` and `--flag=v`), most recent first, max 20.
pub fn history_optvals(history: &[String], cmd: &str, flag: &str, cur: &str) -> Vec<(String, String)> {
    let mut seen: Vec<String> = vec![];
    let eq = format!("{flag}=");
    for line in history {
        let l = split_line(line);
        if crate::live::restore_password_slot(&l.words, &l.cur) { continue; }
        let mut ws = l.words;
        if !l.cur.is_empty() {
            ws.push(l.cur);
        }
        if ws.first().map(|w| basename(w)) != Some(basename(cmd)) {
            continue;
        }
        for i in 1..ws.len() {
            let v = if ws[i] == flag && i + 1 < ws.len() && !ws[i + 1].starts_with('-') {
                ws[i + 1].clone()
            } else if let Some(v) = ws[i].strip_prefix(&eq) {
                v.to_string()
            } else {
                continue;
            };
            if v.starts_with(cur) && !v.is_empty() && !seen.contains(&v) {
                seen.push(v);
            }
        }
        if seen.len() >= 20 {
            break;
        }
    }
    seen.into_iter().map(|v| (v, format!("given to {flag} before"))).collect()
}

// ------------------------------------------------------------ the engine

pub struct Out {
    pub replace: bool,
    block_native: bool,
    /// "files" or "dirs": nothing but those fits here, and the shell lists them itself.
    paths: Option<&'static str>,
    pub rows: Vec<(&'static str, String, String)>,
}

fn starts(rows: Vec<(String, String)>, cur: &str) -> Vec<(String, String)> {
    rows.into_iter().filter(|(v, _)| v.starts_with(cur)).collect()
}

/// The answer for a tool whose forms are known. Nothing else is asked: a file name or an old
/// argument from another slot would be a wrong suggestion. "hint" and "attached" rows are for
/// the shell, not candidates.
pub(crate) fn next_out(tool: &crate::model::Command, line: &Line, history: &[String], follow: bool) -> Out {
    let mut next = crate::forms::next(tool, &line.words[1..], &line.cur, follow);
    let mut out = Out { replace: true, block_native: false, paths: next.paths, rows: vec![] };
    let live = crate::live::listed(&tool.name, &next.live, &line.cur[next.attached.len()..], &line.scope);
    if !live.is_empty() {
        next.wants.retain(|w| w.live.is_none());
    }
    if let Some(hint) = next.hint() {
        out.rows.push(("hint", hint, String::new()));
    }
    if !next.attached.is_empty() {
        out.rows.push(("attached", next.attached.clone(), String::new()));
    }
    let typed = &line.cur[next.attached.len()..];
    // What was given to this very slot before comes first, then switches.
    let old = crate::forms::history(tool, history, &next.wants, typed);
    out.rows.extend(old.into_iter().map(|(v, d)| ("hist", format!("{}{v}", next.attached), d)));
    out.rows.extend(live.into_iter().map(|(v, d)| ("next", format!("{}{v}", next.attached), d)));
    out.rows.extend(next.rows.into_iter().map(|(v, d)| ("next", v, d)));
    out
}

/// The commands of complete-me that a provider of their own completes. Its spec only names them.
fn own_provider(words: &[String]) -> bool {
    matches!(words, [tool, sub, ..] if basename(tool) == "complete-me"
        && matches!(sub.as_str(), "recipe" | "proxmox" | "kube" | "cloud" | "zfs-path"))
}

/// `complete-me _next`: the same answer for fish, which hands over its history lines.
pub fn run_next(args: &[String]) -> i32 {
    use std::io::Read;
    let a = Args::parse(args, &["--tool"]);
    let mut input = std::io::stdin().lock();
    let Some((left, _)) = crate::util::editor_input(&mut input) else { return 2 };
    let mut old = String::new();
    let _ = input.take(4_000_000).read_to_string(&mut old);
    let line = split_line(&left);
    let Some(first) = line.words.first() else { return 0 };
    if own_provider(&line.words) {
        return 0;
    }
    let name = a.value("--tool").unwrap_or_else(|| basename(first).to_string());
    let Some(tool) = crate::specs::lookup(&name) else { return 0 };
    let history: Vec<String> = old.lines().map(String::from).collect();
    let out = next_out(&tool, &line, &history, crate::forms::switches_follow());
    let attached = out.rows.iter().find(|r| r.0 == "attached").map(|r| r.1.as_str()).unwrap_or_default();
    println!("{}\t{}", out.paths.unwrap_or("words"), attached.chars().count());
    for (_, v, d) in out.rows.iter().filter(|r| matches!(r.0, "hist" | "next") && !r.1.contains(['\t', '\n', '\r'])) {
        println!("{v}\t{d}");
    }
    0
}

pub fn compute(line: &Line, history: &[String], want_clip: bool) -> Out {
    compute_with_right(line, "", history, want_clip)
}

fn compute_with_right(line: &Line, right: &str, history: &[String], want_clip: bool) -> Out {
    let mut out = Out { replace: false, block_native: false, paths: None, rows: vec![] };
    let words = &line.words;
    let cur = line.cur.as_str();
    let Some(first) = words.first() else { return out };
    let cmd = basename(first);
    let prev = words.last().map(|s| s.as_str()).unwrap_or("");
    let push = |out: &mut Out, g: &'static str, rows: Vec<(String, String)>| {
        out.rows.extend(rows.into_iter().map(|(v, d)| (g, v, d)));
    };
    if crate::live::restore_password_slot(words, cur) {
        out.block_native = true;
        return out;
    }

    if let Some(tool) = crate::specs::lookup(cmd).filter(|_| !own_provider(words)) {
        return next_out(&tool, line, history, crate::forms::switches_follow());
    }

    if cmd == "cm-recipe" || (cmd == "complete-me" && words.get(1).is_some_and(|word| word == "recipe")) {
        if line.scope.blocker("complete-me").is_none() {
            push(&mut out, "live", crate::recipes::candidates(words, cur));
        }
        out.replace = true;
        return out;
    }

    if cmd == "hexdump" && prev == "-s" && line.scope.blocker(cmd).is_none() {
        let rows = crate::live::bytes::hexdump_candidates(right, cur, false);
        if !rows.is_empty() {
            push(&mut out, "live", rows);
            out.replace = true;
            return out;
        }
    }

    // macOS log predicates: the whole predicate so far with its next piece, single-quoted.
    if cmd == "log" && crate::live::macos_log::predicate_slot(words) && line.scope.blocker("log").is_none() {
        let rows = crate::live::macos_log::predicate(cur, words).into_iter().map(|(v, d)| (sq(&v), d)).collect();
        push(&mut out, "pred", rows);
        out.replace = true;
        return out;
    }
    // Regex patterns: only these make sense in the pattern slot. Quoted, so they paste safely.
    // A word starting with - is an option (rg --colo…) unless it follows -e/--regexp.
    let after_e = words.last().is_some_and(|p| ["-e", "--regexp", "--expression"].contains(&p.as_str()));
    if regex_slot(words) && (after_e || !cur.starts_with('-')) {
        let rows = rx::candidates(words, &line.raw).into_iter().map(|(v, d)| (sq(&v), d)).collect();
        push(&mut out, "regex", rows);
        out.replace = true;
        return out;
    }
    if cmd == "find" {
        if let Some(block) = find_exec_block(words) {
            if block.is_empty() {
                return out; // the command after -exec: the shell completes commands
            }
            let mut rows = vec![];
            if !block.iter().any(|w| w == "{}") {
                rows.push(("{}".to_string(), "the path of each file find found".to_string()));
            } else {
                rows.push(("\\;".to_string(), "end -exec: run the command once per file".to_string()));
                if block.last().map(|s| s.as_str()) == Some("{}") {
                    rows.push(("+".to_string(), "end -exec: one run with many files (faster)".to_string()));
                }
            }
            push(&mut out, "find", starts(rows, cur));
            return out;
        }
        if FIND_VALUED.contains(&prev) {
            push(&mut out, "find", starts(findhelp::values_for(prev), cur));
            out.replace = !out.rows.is_empty();
            if out.replace {
                return out;
            }
        } else if words.iter().skip(1).any(|w| w.starts_with('-')) && (cur.is_empty() || cur.starts_with('-') || "()!".contains(cur)) {
            let ops = findhelp::operators().into_iter().map(|(v, d)| (if v == "(" || v == ")" { format!("\\{v}") } else { v }, d));
            push(&mut out, "find", starts(ops.collect(), cur));
        }
    }
    if ["ssh", "scp", "sftp"].contains(&cmd) {
        if prev == "-o" {
            push(&mut out, "ssh", sshopts::candidates(cur, false));
            out.replace = true;
            return out;
        }
        if let Some(rest) = cur.strip_prefix("-o") {
            let rows = sshopts::candidates(rest, false).into_iter().map(|(v, d)| (format!("-o{v}"), d)).collect();
            push(&mut out, "ssh", rows);
            out.replace = true;
            return out;
        }
    }
    let rows = crate::live::scoped_candidates_with_right(words, cur, &line.scope, right, false);
    if crate::live::aws_object_slot(words, cur) {
        out.replace = !rows.is_empty();
        out.block_native = rows.is_empty();
        push(&mut out, "live", rows);
        return out;
    }
    if let Some(config) = crate::live::git_config_words(words) {
        out.replace = !rows.is_empty();
        out.block_native = rows.is_empty() && crate::live::git_config_value_slot(config, cur);
        push(&mut out, "live", rows);
        return out;
    }
    if !rows.is_empty() {
        push(&mut out, "live", rows);
        let file_or_container = matches!(cmd, "docker" | "podman" | "docker-compose") && words.iter().any(|word| word == "cp");
        let keeps_native = matches!(cmd, "git" | "brew" | "npm" | "pnpm" | "yarn" | "bun" | "gh" | "just" | "task" | "aws" | "vultr-cli" | "hf" | "huggingface-cli") || crate::live::agents::known(cmd);
        out.replace = !keeps_native && !file_or_container;
        if out.replace {
            return out;
        }
    }
    if cur.starts_with('-') {
        return out;
    }
    if want_clip {
        if let Some(w) = clip_want(words) {
            if let Some((v, d)) = clip(&clipboard_text(), w) {
                if v.starts_with(cur) {
                    push(&mut out, "clip", vec![(v, d)]);
                }
            }
        }
    }
    if !history.is_empty() {
        if prev.starts_with('-') && !prev.contains('=') && prev.len() > 1 {
            push(&mut out, "histopt", history_optvals(history, first, prev, cur));
        }
        push(&mut out, "hist", history_args(history, words, cur));
    }
    out
}

// ------------------------------------------------------------ bash: what readline actually replaces

/// The unquoted value of a row (regex rows arrive single-quoted, find's `\;` and `\(` escaped).
fn bare(g: &str, v: &str) -> String {
    match g {
        "regex" | "pred" if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') => v[1..v.len() - 1].replace("'\\''", "'"),
        "find" if v.starts_with('\\') => v[1..].to_string(),
        _ => v.to_string(),
    }
}

/// Inside double quotes, `\`, `$`, `` ` `` and `"` need a backslash.
fn dq_escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if "\\$`\"".contains(c) {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// What bash should put in COMPREPLY for a row. Readline replaces only part of the word: after an
/// opening quote (and then word breaks inside the quote don't count), or else after the last
/// COMP_WORDBREAKS character (`=`, `:` …). So the word is rewritten to continue from there.
pub fn bash_word(raw: &str, g: &str, v: &str, breaks: &str) -> String {
    bash_replacement(raw, g, v, breaks, None).unwrap_or_default()
}

fn bash_replacement(raw: &str, g: &str, v: &str, breaks: &str, token: Option<&crate::cursor::Token>) -> Option<String> {
    let bare = bare(g, v);
    let b = if let Some(token) = token { token.matching_prefix(&bare)? } else { &bare };
    let quote = crate::cursor::token(raw, "", false).quote;
    let (open, b) = if let Some((quote, pos)) = quote {
        let left = split_line(&raw[..pos]).cur;
        (Some(quote), b.strip_prefix(&left).unwrap_or(b))
    } else {
        (None, b)
    };
    // A log predicate grows clause by clause inside one quote: never close it.
    let more_to_type = token.is_some() || b.ends_with(['/', '=']) || (g == "live" && b.ends_with(':')) || g == "pred";
    // Bash history expansion can rewrite an exclamation point inside double quotes.
    if open == Some('"') && b.contains('!') && matches!(g, "live" | "next") { return None; }
    Some(match open {
        Some('\'') => format!("{}{}", b.replace('\'', "'\\''"), if more_to_type { "" } else { "'" }),
        Some(_) => format!("{}{}", dq_escape(b), if more_to_type { "" } else { "\"" }),
        None => {
            let cut = raw.char_indices()
                .rfind(|(_, c)| breaks.contains(*c) && !c.is_whitespace() && *c != '\'' && *c != '"')
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            let part = b.strip_prefix(&raw[..cut]).unwrap_or(b);
            if token.is_none() && cut == 0 && g == "pred" {
                format!("'{}", b.replace('\'', "'\\''"))
            } else if token.is_none() && cut == 0 && matches!(g, "regex" | "find") {
                v.to_string()
            } else if matches!(g, "ssh" | "live" | "next") {
                // Keep the typed prefix visible to Readline, including ~ in ssh paths.
                // Escape the replacement fragment, including spaces in names.
                let mut escaped = String::new();
                for c in part.chars() {
                    if !(c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c) || (g == "ssh" && c == '~')) {
                        escaped.push('\\');
                    }
                    escaped.push(c);
                }
                escaped
            } else if part.is_empty() {
                String::new()
            } else {
                crate::util::shquote(part)
            }
        }
    })
}

/// `complete-me clip git|url|path|dir`: the clipboard as one `value<TAB>description` line, if it fits.
pub fn run_clip(args: &[String]) -> i32 {
    let Some(want) = args.first() else {
        eprintln!("usage: complete-me clip git|url|path|dir");
        return 2;
    };
    match clip(&clipboard_text(), want) {
        Some((v, d)) => {
            println!("{v}\t{d}");
            0
        }
        None => 1,
    }
}

pub(crate) fn bash_edit(args: &[String]) -> i32 {
    use std::io::BufRead;
    let a = Args::parse(args, &["--left", "--right", "--breaks"]);
    let mut input = std::io::stdin().lock();
    let (left, right, rows) = if a.has("--editor-input") {
        let Some((left, right)) = crate::util::editor_input(&mut input) else { return 2 };
        (left, right, input.lines().map_while(Result::ok).take(1000).collect())
    } else {
        (a.value("--left").unwrap_or_default(), a.value("--right").unwrap_or_default(), a.rest.clone())
    };
    let l = split_line(&left);
    let token = crate::cursor::token(&l.raw, &right, false);
    let breaks = a.value("--breaks").unwrap_or_default();
    if token.right_len == 0 {
        return 1;
    }
    for row in rows {
        if row.chars().any(char::is_control) { continue; }
        let candidate = if let Some((name, value)) = l.cur.split_once('=') {
            if !row.starts_with(&l.cur) && value.len() <= row.len() {
                format!("{name}={row}")
            } else { row }
        } else { row };
        if let Some(replacement) = bash_replacement(&l.raw, "live", &candidate, &breaks, Some(&token)) {
            println!("{replacement}");
        }
    }
    0
}

pub fn run(args: &[String]) -> i32 {
    use std::io::Read;
    let a = Args::parse(args, &["--shell", "--breaks", "--right", "--alias"]);
    let mut input = std::io::stdin().lock();
    let (text, right) = if a.has("--editor-input") {
        let Some(fields) = crate::util::editor_input(&mut input) else { return 2 };
        fields
    } else {
        (a.rest.join(" "), a.value("--right").unwrap_or_default())
    };
    let history: Vec<String> = if a.has("--history") {
        let mut s = String::new();
        let _ = input.take(4_000_000).read_to_string(&mut s);
        // bash/zsh `fc -ln` indents entries; keep the 500 most recent non-empty lines.
        s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).take(500).collect()
    } else {
        vec![]
    };
    let line = split_line_with(&text, &a.values("--alias"));
    let token = crate::cursor::token(&line.raw, &right, false);
    let suffix = right.get(token.right_len..).unwrap_or_default();
    let out = compute_with_right(&line, suffix, &history, !a.has("--no-clipboard"));
    let has_tail = token.right_len > 0;
    // The header carries the word under the cursor as typed. For bash, rows are already rewritten
    // to replace exactly what readline replaces (see bash_word).
    let mode = if let Some(paths) = out.paths { paths } else if out.block_native { "block" } else if out.replace { "replace" } else { "add" };
    let raw = if crate::live::restore_password_slot(&line.words, &line.cur) { "" } else { &line.raw };
    let mut s = format!("{mode}{}\t{raw}\n", if has_tail { "-in-word" } else { "" });
    let bash = a.value("--shell").as_deref() == Some("bash");
    let breaks = a.value("--breaks").unwrap_or_else(|| "\"'><=;|&(:".to_string());
    for (g, v, d) in out.rows {
        if matches!(g, "hint" | "attached") {
            s.push_str(&format!("{g}\t{v}\t\n"));
            continue;
        }
        let v = if g == "live" && has_tail { token.with_mount_tail(&v).into_owned() } else { v };
        let v = if bash {
            let Some(v) = bash_replacement(&line.raw, g, &v, &breaks, has_tail.then_some(&token)) else { continue };
            v
        } else {
            if has_tail && token.matching_prefix(&bare(g, &v)).is_none() { continue; }
            if has_tail && !token.suffix.is_empty() && !bare(g, &v).ends_with(&token.suffix) {
                // When completing an option name, carry its existing assignment.
                let (_, value) = token.suffix.split_once('=').unwrap_or(("", ""));
                format!("{}={value}", v.trim_end_matches('='))
            } else { v }
        };
        if v.contains(['\t', '\n', '\r']) { continue; }
        s.push_str(&format!("{g}\t{v}\t{}\n", d.replace(['\t', '\n'], " ")));
    }
    print!("{s}");
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    fn w(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn splits_the_current_command() {
        let l = split_line("ls | sudo FOO=1 grep -i 'ab\\d");
        assert_eq!(l.words, w(&["grep", "-i"]));
        assert_eq!(l.raw, "'ab\\d");
        assert_eq!(l.cur, "ab\\d");
        let l = split_line("git clone ");
        assert_eq!(l.words, w(&["git", "clone"]));
        assert_eq!(l.cur, "");
    }

    #[test]
    fn an_alias_is_what_it_stands_for() {
        let words = |line: &str, aliases: &[&str]| split_line_with(line, &w(aliases)).words;
        assert_eq!(words("x | A=1 k get ", &["k=kubectl -n 'my space'"]), w(&["kubectl", "-n", "my space", "get"]));
        assert_eq!(words("kk ", &["k=kubectl", "kk=k get"]), w(&["kubectl", "get"]));
        assert_eq!(words("ls ", &["ls=ls -l"]), w(&["ls", "-l"]));
        assert_eq!(words("a ", &["a=b", "b=a"]), w(&["a"]));
        assert_eq!(words("sk ", &["sk=sudo k9"]), w(&["k9"]));
        // Only the command is an alias, and only a simple command takes its place.
        assert_eq!(words("echo k ", &["k=kubectl"]), w(&["echo", "k"]));
        assert_eq!(words("p ", &["p=ls | wc"]), w(&["p"]));
        assert_eq!(words("k", &["k=kubectl"]), w(&[]));
    }

    #[test]
    fn slots() {
        assert!(regex_slot(&w(&["grep", "-i"])));
        assert!(regex_slot(&w(&["rg", "-g", "*.rs"])));
        assert!(!regex_slot(&w(&["grep", "foo"])));
        assert!(regex_slot(&w(&["find", ".", "-regex"])));
        assert_eq!(find_exec_block(&w(&["find", ".", "-exec", "rm"])), Some(w(&["rm"])));
        assert_eq!(find_exec_block(&w(&["find", ".", "-exec", "rm", "{}", ";"])), None);
        assert_eq!(clip_want(&w(&["git", "clone"])), Some("git"));
        assert_eq!(clip_want(&w(&["git", "log"])), None);
    }

    #[test]
    fn clipboard_only_fits_the_slot() {
        assert_eq!(clip("git@github.com:arf-io/COMPLETE-ME.git\n", "git").unwrap().0, "git@github.com:arf-io/COMPLETE-ME.git");
        assert!(clip("hunter2", "git").is_none());
        assert!(clip("two\nlines", "url").is_none());
        assert!(clip("https://example.com/x", "git").is_none());
        assert_eq!(clip("https://example.com/x", "url").unwrap().0, "https://example.com/x");
        assert_eq!(clip("/", "dir").unwrap().0, "/");
        assert!(clip("/definitely/not/here", "path").is_none());
    }

    #[test]
    fn history_ranks_most_recent_first() {
        let h = w(&["ssh -p 2222 beta", "ssh alpha", "ssh -p 22 alpha", "scp x y"]);
        let got: Vec<String> = history_args(&h, &w(&["ssh"]), "").into_iter().map(|r| r.0).collect();
        assert_eq!(got, w(&["beta", "alpha"]));
        let got: Vec<String> = history_optvals(&h, "ssh", "-p", "").into_iter().map(|r| r.0).collect();
        assert_eq!(got, w(&["2222", "22"]));
        let got: Vec<String> = history_args(&h, &w(&["ssh"]), "a").into_iter().map(|r| r.0).collect();
        assert_eq!(got, w(&["alpha"]));
    }

    #[test]
    fn bash_words_continue_what_readline_replaces() {
        let br = "\"'><=;|&(:";
        // inside an open quote: bare, then close the quote; ':' inside the quote is not a break
        assert_eq!(bash_word("'\\d[[:sp", "regex", "'\\d[[:space:]]'", br), "\\d[[:space:]]'");
        assert_eq!(bash_word("\"\\d", "regex", "'\\d$'", br), "\\\\d\\$\"");
        // unquoted: the whole quoted word, unless readline only replaces after a break
        assert_eq!(bash_word("", "regex", "'\\d+'", br), "'\\d+'");
        assert_eq!(bash_word("-oPasswordAuthentication=", "ssh", "-oPasswordAuthentication=yes", br), "yes");
        assert_eq!(bash_word("git@github.com:a", "clip", "git@github.com:arf-io/x.git", br), "arf-io/x.git");
        assert_eq!(bash_word("", "hist", "my file", br), "'my file'");
        assert_eq!(bash_word("'my", "hist", "my file", br), "my file'");
        assert_eq!(bash_word("", "hist", "/tmp/", br), "/tmp/");
        assert_eq!(bash_word("", "find", "\\;", br), "\\;");
        assert_eq!(bash_word("\"s3://archive/log", "live", "s3://archive/log!old", br), "");
    }

    #[test]
    fn restore_password_is_never_suggested_from_history() {
        let words = w(&["pct", "restore", "300"]);
        let history = w(&["pct restore 300 local:backup/archive --password example"]);
        assert!(history_args(&history, &words, "").is_empty());
        assert!(history_optvals(&history, "pct", "--password", "").is_empty());
        let out = compute(&split_line("pct restore 300 local:backup/archive --password="), &history, false);
        assert!(out.block_native && out.rows.is_empty());
    }

    #[test]
    fn engine_modes() {
        let o = compute(&split_line("grep -E "), &[], false);
        assert!(o.replace && o.rows.iter().all(|r| r.0 == "regex" && r.1.starts_with('\'')));
        // An option being typed is left to the command's own completions…
        let o = compute(&split_line("rg --colo"), &[], false);
        assert!(!o.replace && o.rows.iter().all(|r| r.0 != "regex"), "{:?}", o.rows);
        // …but after -e a leading dash is part of the pattern.
        let o = compute(&split_line("rg -e -fo"), &[], false);
        assert!(o.replace && o.rows.iter().all(|r| r.0 == "regex"));
        let o = compute(&split_line("find . -type "), &[], false);
        assert!(o.replace && o.rows.iter().any(|r| r.1 == "f"));
        let o = compute(&split_line("find . -name x -exec rm {} "), &[], false);
        assert_eq!(o.rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), vec!["\\;", "+"]);
        let o = compute(&split_line("ls -"), &w(&["ls /tmp"]), false);
        assert!(o.rows.is_empty());
    }
}
