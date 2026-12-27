//! Gather help text for a command without letting it do anything.
//!
//! Trust order: man page (pure text) > static script reading > `cmd [sub] --help`. An mdoc
//! page with verbs is read from its source (`mdoc`), so each verb keeps its own options.
//! `--help` runs inside a sandbox:
//! - Linux: bubblewrap. Read-only filesystem, no network, private /tmp and /run (so no
//!   D-Bus, agent or docker sockets), killed with us.
//! - macOS: sandbox-exec (Seatbelt). No network or Unix sockets, no writes except /dev/null
//!   and a private temp dir, no Mach service lookups, no IOKit, no Apple Events, no signals
//!   to other processes. Deny-listed commands and scripts are still never run there.
//!
//! Without a sandbox, binaries get `--help` only if they are not on the deny list, and
//! scripts are read, never run. The target is never run bare, and never with -h or -?.

use crate::model::Command;
use crate::parse::{clean, parse_help};
use crate::re;
use crate::scriptscan;
use crate::util::*;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const NEVER_RUN: &[&str] = &[
    "shutdown", "reboot", "poweroff", "halt", "init", "telinit", "kill", "killall", "pkill", "rm", "dd", "shred",
    "wipefs", "fdisk", "sfdisk", "parted", "mkfs", "mkswap", "sudo", "doas", "su", "pkexec", "login", "passwd",
    "yes", "cat", "tee", "sh", "bash", "zsh", "fish", "python", "python3", "node", "perl", "ruby", "vim", "nvim",
    "emacs", "nano", "less", "more", "top", "htop",
    // macOS: clipboard, firmware variables, sound, screen, scripting, launching, privacy,
    // boot, disks, power.
    "pbcopy", "pbpaste", "nvram", "say", "afplay", "screencapture", "osascript", "open", "tccutil",
    "bless", "systemsetup", "networksetup", "softwareupdate", "kextload", "kextunload", "diskutil",
    "asr", "csrutil", "spctl", "fdesetup", "pmset", "caffeinate",
];
const MAX_SUBCOMMANDS: usize = 80;
const MAX_DEPTH: usize = 3;

pub fn safe_name(name: &str) -> bool {
    is_match(re!(r"^[A-Za-z0-9_][\w.+-]*$"), name)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sandbox {
    Bwrap(Vec<String>),
    Seatbelt(Vec<String>),
}

impl Sandbox {
    pub fn prefix(&self) -> &[String] {
        match self {
            Sandbox::Bwrap(p) | Sandbox::Seatbelt(p) => p,
        }
    }
}

/// Seatbelt profile for `sandbox-exec -p`: everything allowed except what lets a program
/// change the system or reach anything outside it.
pub fn seatbelt_profile(tmp: &Path) -> String {
    let tmp = tmp.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "(version 1)(allow default)\
         (deny network*)\
         (deny file-write*)\
         (allow file-write* (literal \"/dev/null\") (literal \"/dev/dtracehelper\") (subpath \"{tmp}\"))\
         (deny mach-lookup)(deny iokit-open)(deny appleevent-send)\
         (deny signal)(allow signal (target self))"
    )
}

/// The private, writable temp dir handed to sandboxed commands as TMPDIR.
pub fn sandbox_tmp() -> Option<PathBuf> {
    static TMP: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    TMP.get_or_init(|| {
        // SAFETY: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let dir = std::env::temp_dir().join(format!("complete-me-sandbox-{uid}"));
        std::fs::create_dir_all(&dir).ok()?;
        // Seatbelt matches resolved paths (/var → /private/var).
        dir.canonicalize().ok()
    })
    .clone()
}

pub fn sandbox() -> Option<Sandbox> {
    if std::env::var("COMPLETE_ME_SANDBOX").as_deref() == Ok("off") {
        return None;
    }
    if let Some(bwrap) = which("bwrap") {
        let mut v = vec![bwrap.to_string_lossy().into_owned()];
        // Read-only blocks writes but not connect() on Unix sockets, so the socket directories
        // (/run: session D-Bus, systemd, docker.sock, agents; /tmp: X11, tmux) get private tmpfs.
        for a in [
            "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--tmpfs", "/run",
            "--unshare-all", "--die-with-parent", "--new-session", "--",
        ] {
            v.push(a.into());
        }
        return Some(Sandbox::Bwrap(v));
    }
    let seatbelt = Path::new("/usr/bin/sandbox-exec");
    if cfg!(target_os = "macos") && seatbelt.is_file() {
        let profile = seatbelt_profile(&sandbox_tmp()?);
        return Some(Sandbox::Seatbelt(vec![seatbelt.to_string_lossy().into_owned(), "-p".into(), profile]));
    }
    None
}

pub fn sandbox_prefix() -> Option<Vec<String>> {
    sandbox().map(|s| s.prefix().to_vec())
}

/// Run ARGV inside the sandbox, capturing stdout and stderr. None when there is no sandbox.
pub fn run_sandboxed(argv: &[String], secs: f64) -> Option<String> {
    let sandbox = sandbox()?;
    let mut full = sandbox.prefix().to_vec();
    full.extend(argv.iter().cloned());
    Some(run_in(&full, secs, Some(&sandbox)))
}

fn run(argv: &[String], secs: f64) -> String {
    let mut env = help_env();
    if let Ok(tmp) = std::env::var("TMPDIR") {
        if Path::new(&tmp).is_absolute() {
            env.push(("TMPDIR".into(), tmp));
        }
    }
    run_captured(argv, Duration::from_secs_f64(secs), Some(&env))
}

fn run_in(argv: &[String], secs: f64, sandbox: Option<&Sandbox>) -> String {
    let mut env = help_env();
    let tmp = match sandbox {
        Some(Sandbox::Bwrap(_)) => Some(PathBuf::from("/tmp")),
        Some(Sandbox::Seatbelt(_)) => sandbox_tmp(),
        None => None,
    };
    if let Some(tmp) = tmp {
        env.push(("TMPDIR".into(), tmp.to_string_lossy().into_owned()));
    }
    run_captured(argv, Duration::from_secs_f64(secs), Some(&env))
}

pub fn is_script(path: &std::path::Path) -> bool {
    use std::io::Read;
    let mut b = [0u8; 2];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut b)).map(|_| &b == b"#!").unwrap_or(false)
}

pub fn man_text(name: &str) -> String {
    man_text_timeout(name, 4.0)
}

pub fn man_text_timeout(name: &str, secs: f64) -> String {
    if which("man").is_none() || !safe_name(name) {
        return String::new();
    }
    let head = |s: &str| take_chars(s, 200);
    let mut out = run(&["man".into(), "--nh".into(), "--nj".into(), "-P".into(), "cat".into(), name.into()], secs);
    if out.trim().is_empty() || head(&out).contains("No manual entry") || head(&out).contains("unrecognized option") || head(&out).contains("illegal option") {
        out = run(&["man".into(), "-P".into(), "cat".into(), name.into()], secs); // BSD/macOS man
    }
    if head(&out).contains("No manual entry") {
        return String::new();
    }
    clean(&out)
}

/// The source of NAME's man page, as `man -w` finds it: gzip'd pages are unpacked and a
/// `.so` redirect is followed. None when there is no page or it is over 2 MB.
pub fn man_source(name: &str, secs: f64) -> Option<String> {
    if which("man").is_none() || !safe_name(name) {
        return None;
    }
    let out = run(&["man".into(), "-w".into(), name.into()], secs);
    let path = PathBuf::from(out.lines().next()?.trim());
    read_man_file(&path, secs, 0)
}

pub fn read_man_file(path: &Path, secs: f64, depth: usize) -> Option<String> {
    if !path.is_absolute() || std::fs::metadata(path).ok()?.len() > 2_000_000 || !path.is_file() {
        return None;
    }
    let src = if path.extension().is_some_and(|e| e == "gz") {
        which("gzip")?;
        run(&["gzip".into(), "-dc".into(), path.to_string_lossy().into_owned()], secs)
    } else {
        String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned()
    };
    let first = src.lines().find(|l| !l.trim().is_empty() && !l.starts_with(".\\\""))?;
    if let Some(target) = first.strip_prefix(".so ") {
        if depth >= 2 {
            return None;
        }
        let t = Path::new(target.trim());
        // `.so man1/other.1` is relative to the top of the manual tree.
        let next = if t.is_absolute() { t.to_path_buf() } else { path.parent()?.parent()?.join(t) };
        let next = if next.is_file() { next } else { next.with_extension(format!("{}.gz", next.extension()?.to_string_lossy())) };
        return read_man_file(&next, secs, depth + 1);
    }
    Some(src)
}

pub fn help_text(argv: &[String], secs: f64) -> String {
    let mut argv = argv.to_vec();
    argv.push("--help".into());
    guarded(&argv, secs)
}

/// Run a complete help query (`CMD --help`, `CMD help SUB`) under the strongest protection
/// available. Only bubblewrap is trusted with scripts and deny-listed commands.
fn guarded(argv: &[String], secs: f64) -> String {
    let sandbox = sandbox();
    if !matches!(sandbox, Some(Sandbox::Bwrap(_))) {
        let base = Path::new(&argv[0]).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if NEVER_RUN.contains(&base.as_str()) || is_script(Path::new(&argv[0])) {
            return String::new();
        }
    }
    let mut full: Vec<String> = sandbox.as_ref().map(|s| s.prefix().to_vec()).unwrap_or_default();
    full.extend(argv.iter().cloned());
    run_in(&full, secs, sandbox.as_ref())
}

/// Top-level help that advertises `CMD help <subcommand>` (launchctl, security, tmutil…).
pub fn advertises_help_sub(text: &str) -> bool {
    is_match(re!(r"(?im)\bhelp\s+[\[<]?(sub)?(command|cmd|verb|topic)s?[\]>]?"), text)
}

pub fn looks_like_help(text: &str) -> bool {
    is_match(re!(r"(?im)usage|options|commands|^\s+-"), text)
}

/// Many CLIs print the top-level help for `cmd sub --help`; that tells us nothing about sub.
pub fn echoes_parent(child: &Command, parent: &Command) -> bool {
    let ps: BTreeSet<&String> = parent.subcommands.keys().collect();
    let cs: BTreeSet<&String> = child.subcommands.keys().collect();
    if !cs.is_empty() && !ps.is_empty() {
        let common = cs.intersection(&ps).count() as f64;
        if common >= f64::max(2.0, 0.8 * ps.len() as f64) {
            return true;
        }
    }
    let pf: BTreeSet<String> = parent.options.iter().flat_map(|o| o.flags()).collect();
    let cf: BTreeSet<String> = child.options.iter().flat_map(|o| o.flags()).collect();
    !cf.is_empty() && cf.intersection(&pf).count() as f64 >= 0.8 * cf.len() as f64 && cf.len() >= 4 && cs.is_empty()
}

/// git/clevis style: executables named NAME-sub[-subsub] on PATH are subcommands.
pub fn path_dispatch(name: &str, cmd: &mut Command) -> bool {
    let prefix = format!("{name}-");
    let mut names = BTreeSet::new();
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with(&prefix) && safe_name(&n) && is_executable(&e.path()) {
                    names.insert(n[prefix.len()..].to_string());
                }
            }
        }
    }
    let seen = !names.is_empty();
    for rest in names.iter().take(300) {
        let mut node = &mut *cmd;
        for part in rest.split('-') {
            if part.is_empty() {
                break;
            }
            if !node.subcommands.contains_key(part) {
                node.subcommands.insert(part.to_string(), Command::with_source(part, "path"));
            }
            node = node.subcommands.get_mut(part).unwrap();
        }
    }
    if seen && !cmd.sources.iter().any(|s| s == "path") {
        cmd.sources.push("path".into());
    }
    seen
}

/// Which subcommands to run with `--help`, and what to do with what they print.
#[derive(Clone, Copy)]
struct Probe<'a> {
    /// Only these top-level subcommands (None: all of them).
    only: Option<&'a std::collections::HashSet<String>>,
    /// Add options a subcommand lacks even when it already has some (from its man page).
    add_missing: bool,
}

fn probe_level(path: &str, parent: &mut Command, prefix: Vec<String>, parent_text: &str, started: Instant, budget: f64, depth: usize) {
    probe_with(path, parent, prefix, parent_text, started, budget, depth, Probe { only: None, add_missing: false })
}

#[allow(clippy::too_many_arguments)]
fn probe_with(path: &str, parent: &mut Command, prefix: Vec<String>, parent_text: &str, started: Instant, budget: f64, depth: usize, how: Probe) {
    let subs: Vec<String> = parent
        .subcommands
        .keys()
        .filter(|k| depth > 1 || how.only.is_none_or(|only| only.contains(*k)))
        .take(MAX_SUBCOMMANDS)
        .cloned()
        .collect();
    // 8 at a time, like the Python thread pool.
    let mut results: Vec<(String, String)> = vec![];
    for chunk in subs.chunks(8) {
        let handles: Vec<_> = chunk
            .iter()
            .map(|sub| {
                let mut argv = vec![path.to_string()];
                argv.extend(prefix.iter().cloned());
                argv.push(sub.clone());
                let sub = sub.clone();
                let over = started.elapsed().as_secs_f64() > budget;
                let help_sub = advertises_help_sub(parent_text);
                std::thread::spawn(move || {
                    if over {
                        return (sub, String::new());
                    }
                    let mut text = help_text(&argv, 3.0);
                    if help_sub && !looks_like_help(&text) {
                        // `CMD help SUB`, for tools whose subcommands ignore --help.
                        let mut asked = argv.clone();
                        let name = asked.pop().unwrap_or_default();
                        asked.push("help".into());
                        asked.push(name);
                        text = guarded(&asked, 3.0);
                    }
                    (sub, text)
                })
            })
            .collect();
        for h in handles {
            if let Ok(r) = h.join() {
                results.push(r);
            }
        }
    }
    for (sub, text) in results {
        if text.is_empty() || !looks_like_help(&text) || text == parent_text {
            continue;
        }
        let mut parsed = parse_help(&text, &sub, "help");
        parsed.subcommands.shift_remove(&sub);
        if echoes_parent(&parsed, parent) {
            continue;
        }
        let node = parent.subcommands.get_mut(&sub).unwrap();
        if node.options.is_empty() {
            node.options = parsed.options;
        } else if how.add_missing {
            for o in parsed.options {
                if !o.flags().iter().any(|f| node.option(f).is_some()) {
                    node.options.push(o);
                }
            }
        }
        if node.desc.is_empty() {
            node.desc = parsed.desc;
        }
        let parsed_has_subs = !parsed.subcommands.is_empty();
        for (n, s) in parsed.subcommands {
            node.subcommands.entry(n).or_insert(s);
        }
        if parsed_has_subs {
            node.takes_files = parsed.takes_files;
        }
        if !node.subcommands.is_empty() && depth < MAX_DEPTH {
            let mut p = prefix.clone();
            p.push(sub.clone());
            probe_with(path, node, p, &text, started, budget, depth + 1, Probe { only: None, ..how });
        }
    }
}

/// quick: TAB-time pass. Top level only, and the whole thing is held to about a second.
pub fn gather(name: &str, quick: bool) -> Option<Command> {
    if !safe_name(name) {
        return None;
    }
    if let Some(model) = crate::live::agents::model(name) {
        return Some(model);
    }
    let path = which(name)?;
    if name == "log" && crate::live::macos_log::is_macos_log(&path) {
        if let Some(model) = crate::live::macos_log::model() {
            return Some(model);
        }
    }
    if name == "tmux" {
        if let Some(model) = crate::live::gather_tmux() {
            return Some(model);
        }
    }
    gather_at(name, &path, quick, true)
}

/// Gather for the executable at PATH. With `run_help` false nothing is executed: only the
/// man page, a static read of scripts and NAME-sub executables on PATH are used.
pub fn gather_at(name: &str, path: &Path, quick: bool, run_help: bool) -> Option<Command> {
    if !safe_name(name) {
        return None;
    }
    // A spec says it all, so the tool itself is never started, not even for its help.
    if let Some(tool) = crate::specs::lookup(name) {
        return Some(tool);
    }
    let path = path.to_path_buf();
    let path_s = path.to_string_lossy().into_owned();
    let started = Instant::now();
    let mut cmd = Command::new(name);
    let mut found = false;

    if is_script(&path) {
        if let Some(s) = scriptscan::scan(&path, name) {
            cmd.merge(s);
            found = true;
        }
    }
    // Quick mode runs --help and man at the same time so TAB never waits for both in a row.
    let (help_secs, man_secs) = if quick { (1.0, 1.0) } else { (4.0, 4.0) };
    let p2 = path_s.clone();
    let help_thread = std::thread::spawn(move || if run_help { help_text(&[p2], help_secs) } else { String::new() });
    let n2 = name.to_string();
    let man_thread = std::thread::spawn(move || man_text_timeout(&n2, man_secs));
    // An mdoc source with verbs gives each verb its own options; the rendered text cannot
    // tell them apart.
    let n3 = name.to_string();
    let mdoc_thread = std::thread::spawn(move || {
        man_source(&n3, man_secs).and_then(|src| crate::mdoc::parse(&src, &n3)).filter(|m| !m.subcommands.is_empty())
    });
    let h = help_thread.join().unwrap_or_default();
    let m = man_thread.join().unwrap_or_default();
    let verbs = mdoc_thread.join().unwrap_or_default();
    let help = (!h.is_empty() && looks_like_help(&h)).then(|| parse_help(&h, name, "help"));
    let from_mdoc = verbs.is_some();
    // The subcommands the text and --help know: the ones probed before the page was read
    // from its source. Probing only those runs nothing that was not run before.
    let mut known_subs = std::collections::HashSet::new();
    if let Some(mut model) = verbs {
        let text = (!m.is_empty()).then(|| parse_help(&m, name, "man"));
        for c in text.iter().chain(help.iter()) {
            known_subs.extend(c.subcommands.keys().cloned());
        }
        // The page decides where an option belongs: --help and the rendered text only add
        // what it does not mention anywhere.
        if let Some(text) = text {
            crate::mdoc::add_missing(&mut model, text);
        }
        if let Some(help) = help {
            crate::mdoc::add_missing(&mut model, help);
        }
        cmd.merge(model);
        found = true;
    } else {
        if let Some(help) = help {
            cmd.merge(help);
            found = true;
        }
        if !m.is_empty() {
            cmd.merge(parse_help(&m, name, "man"));
            found = true;
        }
    }
    found = path_dispatch(name, &mut cmd) || found;
    if !found {
        return None;
    }
    if run_help && !quick && sandbox().is_some() && !cmd.subcommands.is_empty() {
        if !from_mdoc {
            probe_level(&path_s, &mut cmd, vec![], &h, started, 25.0, 1);
        } else if !known_subs.is_empty() {
            // Verbs only the page names are described there and are not run.
            let how = Probe { only: Some(&known_subs), add_missing: true };
            probe_with(&path_s, &mut cmd, vec![], &h, started, 25.0, 1, how);
        }
    }
    Some(cmd)
}
