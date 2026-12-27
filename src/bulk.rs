//! Generate completions for one command, or for every command on PATH, in the standard
//! system directories and inside application bundles.
//!
//! Bulk runs are resumable: a command whose completions are fresh, or that recently had
//! nothing to complete, is skipped, so running again continues where a run stopped.
//! Executables inside application bundles are never run: only their man page and a static
//! read of scripts are used.
use crate::{probe, render, util};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

pub const MISS_TTL: u64 = 7 * 86400;
const SYSTEM_DIRS: &[&str] = &[
    "/bin", "/sbin", "/usr/bin", "/usr/sbin", "/usr/local/bin", "/usr/local/sbin", "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
];
const TOOL_DIRS: &[&str] = &["MacOS", "bin", "sbin", "Helpers", "libexec"];
const SKIP_DIRS: &[&str] = &["Frameworks", "_CodeSignature", "PlugIns", "Extensions", "XPCServices", "Library", "node_modules", "site-packages"];
const MAX_TOOLS_PER_BUNDLE: usize = 3000;

fn age_secs(p: &Path) -> Option<u64> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(std::time::SystemTime::now().duration_since(m).map(|d| d.as_secs()).unwrap_or(0))
}

// ---------------------------------------------------------------- targets

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// First on PATH: completions apply when the name is typed.
    Path,
    /// A standard system directory that is not on PATH.
    System,
    /// Inside an application bundle. Never executed.
    Bundle,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Origin::Path => "path",
            Origin::System => "system",
            Origin::Bundle => "bundle",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub path: PathBuf,
    pub origin: Origin,
}

#[derive(Default, Debug, PartialEq)]
pub struct Collected {
    pub targets: Vec<Target>,
    /// Executables skipped because their name cannot be a completion file name.
    pub unsafe_names: usize,
    /// Executables hidden by an earlier one with the same name.
    pub shadowed: usize,
}

fn executable_file(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.is_file()).unwrap_or(false) && util::is_executable(path)
}

/// Mach-O, ELF or a `#!` script: worth reading. Data files with an x bit are not.
fn program_file(path: &Path) -> bool {
    let mut b = [0u8; 4];
    if std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut b)).is_err() {
        return false;
    }
    matches!(
        b,
        [0xcf, 0xfa, 0xed, 0xfe] | [0xce, 0xfa, 0xed, 0xfe] | [0xfe, 0xed, 0xfa, 0xcf] | [0xfe, 0xed, 0xfa, 0xce]
            | [0xca, 0xfe, 0xba, 0xbe] | [0x7f, b'E', b'L', b'F']
    ) || b[..2] == *b"#!"
}

fn dir_entries(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<(String, PathBuf)> = rd
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    out.sort();
    out
}

/// `.app` bundles under ROOT: at its top, one folder down (/Applications/Utilities) and
/// nested inside other bundles' Contents (helper apps).
pub fn app_bundles(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        for (name, path) in dir_entries(dir) {
            if !path.is_dir() {
                continue;
            }
            if name.ends_with(".app") {
                out.push(path.clone());
                if depth < 4 {
                    walk(&path.join("Contents"), depth + 1, out);
                }
            } else if depth < 2 && !name.starts_with('.') {
                walk(&path, depth + 1, out);
            }
        }
    }
    let mut out = vec![];
    walk(root, 0, &mut out);
    out
}

/// Programs a bundle ships in MacOS/, bin/, sbin/, Helpers/ and libexec/ folders.
pub fn bundle_tools(app: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > 6 || out.len() >= MAX_TOOLS_PER_BUNDLE {
            return;
        }
        let in_tool_dir = dir.file_name().is_some_and(|n| TOOL_DIRS.contains(&n.to_string_lossy().as_ref()));
        for (name, path) in dir_entries(dir) {
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.is_dir() {
                if !name.ends_with(".app") && !name.ends_with(".lproj") && !SKIP_DIRS.contains(&name.as_str()) {
                    walk(&path, depth + 1, out);
                }
            } else if in_tool_dir && executable_file(&path) && program_file(&path) {
                out.push(path);
            }
        }
    }
    let mut out = vec![];
    walk(&app.join("Contents"), 0, &mut out);
    out
}

/// The name as the cache's filesystem sees it. macOS volumes ignore case, so `Mail` (the
/// app) and `mail` (the command) would share one completion file.
fn cache_key(name: &str) -> String {
    if cfg!(target_os = "macos") {
        name.to_lowercase()
    } else {
        name.to_owned()
    }
}

/// Every command to generate for, in priority order: PATH (first wins), then system
/// directories not on PATH, then application bundles. One target per name.
pub fn collect(path_dirs: &[PathBuf], system_dirs: &[PathBuf], app_roots: &[PathBuf]) -> Collected {
    let mut c = Collected::default();
    let mut names: HashSet<String> = HashSet::new();
    let mut dirs_seen: HashSet<PathBuf> = HashSet::new();
    let mut add = |name: String, path: PathBuf, origin: Origin, c: &mut Collected| {
        if !probe::safe_name(&name) {
            c.unsafe_names += 1;
        } else if names.insert(cache_key(&name)) {
            c.targets.push(Target { name, path, origin });
        } else {
            c.shadowed += 1;
        }
    };
    for (dirs, origin) in [(path_dirs, Origin::Path), (system_dirs, Origin::System)] {
        for dir in dirs {
            let key = dir.canonicalize().unwrap_or_else(|_| dir.clone());
            if !dirs_seen.insert(key) {
                continue;
            }
            for (name, path) in dir_entries(dir) {
                if executable_file(&path) {
                    add(name, path, origin, &mut c);
                }
            }
        }
    }
    for root in app_roots {
        for app in app_bundles(root) {
            for tool in bundle_tools(&app) {
                let name = tool.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                add(name, tool, Origin::Bundle, &mut c);
            }
        }
    }
    c
}

fn env_dirs(var: &str, default: Vec<PathBuf>) -> Vec<PathBuf> {
    match std::env::var_os(var) {
        Some(v) => std::env::split_paths(&v).filter(|p| !p.as_os_str().is_empty()).collect(),
        None => default,
    }
}

pub fn default_system_dirs() -> Vec<PathBuf> {
    env_dirs("COMPLETE_ME_SYSTEM_DIRS", SYSTEM_DIRS.iter().map(PathBuf::from).collect())
}

pub fn default_app_roots() -> Vec<PathBuf> {
    let mut roots = vec![];
    if cfg!(target_os = "macos") {
        roots.push(PathBuf::from("/Applications"));
        roots.push(PathBuf::from("/System/Applications"));
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join("Applications"));
        }
    }
    env_dirs("COMPLETE_ME_APP_DIRS", roots)
}

pub fn path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default()
}

// ---------------------------------------------------------------- native completions

/// `--no-config` skips the user's configuration and with it the search path fish builds there, so
/// the folders are named here. fish before 4.1 keeps its own completions in the data folder; later
/// versions carry them inside and answer `status get-file`.
const FISH_NATIVE: &str = "set -l dirs $fish_complete_path
if not set -q dirs[1]
    set -l data $HOME/.local/share
    test -n \"$XDG_DATA_HOME\"; and set data $XDG_DATA_HOME
    set -l shared /usr/local/share /usr/share
    test -n \"$XDG_DATA_DIRS\"; and set shared (string split -n : -- \"$XDG_DATA_DIRS\")
    set -l prefix (status fish-path | path resolve | path dirname | path dirname)
    set dirs $__fish_config_dir/completions $__fish_sysconf_dir/completions \\
        $data/fish/vendor_completions.d $shared/fish/vendor_completions.d $prefix/share/fish/vendor_completions.d
    test -n \"$__fish_data_dir\"; and set -a dirs $__fish_data_dir/completions
end
for n in $argv
    if status get-file completions/$n.fish >/dev/null 2>&1
        echo $n; continue
    end
    for d in $dirs
        string match -q -- '*/generated_completions' $d; and continue
        string match -q -- '*/complete-me/fish' $d; and continue
        if test -e $d/$n.fish
            echo $n; break
        end
    end
end";

/// Names fish already completes (shipped or installed, not man-page guesses or ours).
/// One fish process per 1000 names instead of one per name.
pub fn fish_native(names: &[String]) -> HashSet<String> {
    let mut out = HashSet::new();
    if util::which("fish").is_none() {
        return out;
    }
    for chunk in names.chunks(1000) {
        let Ok(o) = std::process::Command::new("fish")
            .args(["--no-config", "-c", FISH_NATIVE])
            .args(chunk)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        else {
            continue;
        };
        out.extend(String::from_utf8_lossy(&o.stdout).lines().map(str::to_owned));
    }
    out
}

pub fn fish_has_completions(name: &str) -> bool {
    fish_native(&[name.to_owned()]).contains(name)
}

// ---------------------------------------------------------------- one command

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Generated { options: usize, subcommands: usize, sources: String, target: PathBuf },
    /// Completions are recent, or the command recently had nothing to complete.
    Fresh,
    /// Fish already completes it; generating would shadow that.
    Native,
    Nothing,
    Refused,
    Failed,
    /// Did not finish within the per-command limit; skipped like "nothing found".
    TimedOut,
}

impl Outcome {
    pub fn label(&self) -> &'static str {
        match self {
            Outcome::Generated { .. } => "generated",
            Outcome::Fresh => "up-to-date",
            Outcome::Native => "native",
            Outcome::Nothing => "nothing-found",
            Outcome::Refused => "refused",
            Outcome::Failed => "failed",
            Outcome::TimedOut => "timed-out",
        }
    }

    /// One line, for a worker process to report to the bulk run.
    pub fn encode(&self) -> String {
        match self {
            Outcome::Generated { options, subcommands, sources, target } => {
                format!("generated\t{options}\t{subcommands}\t{sources}\t{}", target.display())
            }
            other => other.label().to_owned(),
        }
    }

    pub fn decode(line: &str) -> Option<Outcome> {
        let f: Vec<&str> = line.trim_end_matches('\n').split('\t').collect();
        Some(match f[0] {
            "generated" if f.len() == 5 => Outcome::Generated {
                options: f[1].parse().ok()?,
                subcommands: f[2].parse().ok()?,
                sources: f[3].to_owned(),
                target: PathBuf::from(f[4]),
            },
            "up-to-date" => Outcome::Fresh,
            "native" => Outcome::Native,
            "nothing-found" => Outcome::Nothing,
            "refused" => Outcome::Refused,
            "failed" => Outcome::Failed,
            "timed-out" => Outcome::TimedOut,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct GenOpts {
    pub force: bool,
    pub quick: bool,
    /// Regenerate even when fresh (still never over native completions).
    pub refresh: bool,
}

/// Generate completions for NAME. TARGET gives the executable when it is not simply the
/// first NAME on PATH; NATIVE is a precomputed answer to "does fish complete this already".
/// A miss marker records the version that found nothing, so a newer one tries again.
fn miss_marker(why: &str) -> String {
    format!("{why} {}\n", crate::VERSION).trim_start().to_string()
}

fn miss_is_fresh(miss: &std::path::Path) -> bool {
    let by_us = std::fs::read_to_string(miss).is_ok_and(|s| s.split_whitespace().any(|w| w == crate::VERSION));
    by_us && age_secs(miss).unwrap_or(u64::MAX) < MISS_TTL
}

pub fn gen_one(name: &str, target: Option<&Target>, opts: GenOpts, native: Option<bool>) -> Outcome {
    if !probe::safe_name(name) {
        return Outcome::Refused;
    }
    let miss = util::cache_dir("miss").join(name);
    let fish = util::cache_dir("fish").join(format!("{name}.fish"));
    let bash = util::cache_dir("bash").join(name);
    let zsh = util::cache_dir("zsh").join(format!("{name}.zsh"));
    let json = util::cache_dir("json").join(format!("{name}.json"));
    if !opts.force {
        if !opts.refresh {
            if [&fish, &bash, &zsh, &json].iter().all(|file| file.is_file()) && !opts.quick {
                let head: String = std::fs::read_to_string(&fish).unwrap_or_default().chars().take(300).collect();
                // Made by this version: an older one may have read the same sources worse.
                let ours = head.contains(&format!("complete-me {} from", crate::VERSION));
                // Made before the tool had a spec, or after its spec went away.
                let ours = ours && head.contains(render::FROM_SPEC) == crate::specs::lookup(name).is_some();
                if ours && age_secs(&fish).unwrap_or(u64::MAX) < MISS_TTL && !head.contains("--quick") {
                    return Outcome::Fresh;
                }
            }
            if miss_is_fresh(&miss) {
                return Outcome::Fresh;
            }
        }
        // The user's own spec is a wish; a built-in one does not shadow what fish ships.
        let own = matches!(crate::specs::local(name), Some(Ok(_)));
        if !own && native.unwrap_or_else(|| fish_has_completions(name)) {
            return Outcome::Native;
        }
    }
    let gathered = match target {
        Some(t) if t.origin != Origin::Path => probe::gather_at(name, &t.path, opts.quick, t.origin != Origin::Bundle),
        _ => probe::gather(name, opts.quick),
    };
    let model = match gathered {
        Some(m) if !m.options.is_empty() || !m.subcommands.is_empty() || m.documented_file_operand => m,
        _ => {
            let _ = std::fs::write(&miss, miss_marker(""));
            return Outcome::Nothing;
        }
    };
    let _ = std::fs::remove_file(&miss);
    let (Ok(mut fishs), Ok(bashs), Ok(zshs)) = (render::fish(&model), render::bash(&model), render::zsh(&model)) else {
        return Outcome::Failed;
    };
    if opts.quick {
        fishs = fishs.replacen("# Regenerate:", "# --quick pass; full pass pending. Regenerate:", 1);
    }
    let ok = util::atomic_write(&fish, &fishs).is_ok()
        && util::atomic_write(&bash, &bashs).is_ok()
        && util::atomic_write(&zsh, &zshs).is_ok()
        && util::atomic_write(&json, &model.to_json()).is_ok();
    if !ok {
        return Outcome::Failed;
    }
    let walk = model.walk();
    Outcome::Generated {
        options: walk.iter().map(|(_, c)| c.options.len()).sum(),
        subcommands: walk.iter().filter(|(p, _)| !p.is_empty()).count(),
        sources: model.sources.join(", "),
        target: fish,
    }
}

/// Run `gen_one` for TARGET in a child process, killed after TIMEOUT: one command that
/// hangs (a pathological script, a tool ignoring its limits) cannot stall a bulk run.
pub fn gen_isolated(t: &Target, opts: GenOpts, native: bool, timeout: std::time::Duration) -> Outcome {
    let Ok(exe) = std::env::current_exe() else { return Outcome::Failed };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["_gen-one", "--origin", t.origin.label(), "--native", if native { "1" } else { "0" }]);
    for (on, flag) in [(opts.force, "--force"), (opts.quick, "--quick"), (opts.refresh, "--refresh")] {
        if on {
            cmd.arg(flag);
        }
    }
    cmd.arg("--path").arg(&t.path).arg("--").arg(&t.name);
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let Ok(mut child) = cmd.spawn() else { return Outcome::Failed };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                // Remembered like "nothing found", so the next run does not wait again.
                let _ = std::fs::write(util::cache_dir("miss").join(&t.name), miss_marker("timed out"));
                return Outcome::TimedOut;
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(_) => return Outcome::Failed,
        }
    }
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut out);
    }
    Outcome::decode(out.lines().next().unwrap_or("")).unwrap_or(Outcome::Failed)
}

/// `complete-me _gen-one --origin O --native 0|1 [--force] [--quick] [--refresh] --path P -- NAME`
pub fn run_one(args: &[String]) -> i32 {
    let a = util::Args::parse(args, &["--origin", "--native", "--path"]);
    let (Some(name), Some(path)) = (a.rest.first(), a.value("--path")) else { return 2 };
    let origin = match a.value("--origin").as_deref() {
        Some("system") => Origin::System,
        Some("bundle") => Origin::Bundle,
        _ => Origin::Path,
    };
    let target = Target { name: name.clone(), path: PathBuf::from(path), origin };
    let opts = GenOpts { force: a.has("--force"), quick: a.has("--quick"), refresh: a.has("--refresh") };
    let outcome = gen_one(name, Some(&target), opts, Some(a.value("--native").as_deref() == Some("1")));
    println!("{}", outcome.encode());
    0
}

fn gen_timeout() -> std::time::Duration {
    let secs = std::env::var("COMPLETE_ME_GEN_TIMEOUT").ok().and_then(|v| v.parse::<f64>().ok()).filter(|s| s.is_finite() && *s >= 0.0);
    std::time::Duration::from_secs_f64(secs.unwrap_or(120.0))
}

// ---------------------------------------------------------------- bulk

/// Commands complete-me has generated before, for `--refresh`.
pub fn generated_names() -> Vec<String> {
    let mut names: Vec<String> = dir_entries(&util::cache_dir("fish"))
        .into_iter()
        .filter_map(|(n, _)| n.strip_suffix(".fish").map(str::to_owned))
        .collect();
    names.sort();
    names
}

/// Whether there is a process with this number, whoever's it is.
fn running(pid: libc::pid_t) -> bool {
    // Signal 0 is not sent; only the answer counts.
    pid > 0 && (unsafe { libc::kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH))
}

struct Lock(PathBuf);

impl Lock {
    /// One bulk run at a time per cache. A lock is stale when its run is gone (Ctrl-C leaves it
    /// behind) or when it is older than six hours.
    fn take() -> Option<Lock> {
        let path = util::cache_dir("log").join("gen-all.lock");
        let gone = std::fs::read_to_string(&path).ok().and_then(|pid| pid.trim().parse().ok()).is_some_and(|pid| !running(pid));
        if gone || age_secs(&path).is_some_and(|age| age > 6 * 3600) {
            let _ = std::fs::remove_file(&path);
        }
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).ok()?;
        use std::io::Write;
        let _ = write!(f, "{}", std::process::id());
        Some(Lock(path))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub fn summary(results: &[(Target, Outcome)]) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::new();
    for (_, outcome) in results {
        *counts.entry(outcome.label()).or_insert(0) += 1;
    }
    counts
}

pub const BULK_USAGE: &str = "usage: complete-me gen --all-on-path | --all-executables | --refresh
           [--list] [--jobs N] [--limit N] [--force] [--quick] [--quiet]

  --all-on-path      every command on PATH (the first of each name)
  --all-executables  also /bin, /sbin, /usr/bin, /usr/sbin, /usr/local/*, /opt/homebrew/*
                     and the programs inside /Applications/**.app bundles (never run)
  --refresh          regenerate the commands complete-me generated before
  --list             print what would be generated (origin, name, path) and stop
  --jobs N           commands at a time (default: half the CPUs, at most 8)
  --limit N          stop after N commands (a sample)
Each command gets two minutes (COMPLETE_ME_GEN_TIMEOUT=SECONDS to change).
Runs are resumable: fresh results are skipped. A report is written to
~/.cache/complete-me/log/gen-all.tsv.";

pub fn run(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{BULK_USAGE}");
        return 0;
    }
    let a = util::Args::parse(args, &["--jobs", "--limit"]);
    let num = |flag: &str| a.value(flag).map(|v| v.parse::<usize>().ok());
    let (Some(jobs), Some(limit)) = (num("--jobs").unwrap_or(Some(0)), num("--limit").unwrap_or(Some(usize::MAX))) else {
        eprintln!("{BULK_USAGE}");
        return 2;
    };
    let opts = GenOpts { force: a.has("--force"), quick: a.has("--quick"), refresh: a.has("--refresh") };
    let quiet = a.has("--quiet");

    let collected = if opts.refresh {
        let mut c = Collected::default();
        for name in generated_names() {
            if let Some(path) = util::which(&name) {
                c.targets.push(Target { name, path, origin: Origin::Path });
            }
        }
        c
    } else if a.has("--all-executables") {
        collect(&path_dirs(), &default_system_dirs(), &default_app_roots())
    } else {
        collect(&path_dirs(), &[], &[])
    };
    let mut targets = collected.targets;
    targets.truncate(limit);

    if a.has("--list") {
        for t in &targets {
            println!("{}\t{}\t{}", t.origin.label(), t.name, t.path.display());
        }
        let by_origin = |o: Origin| targets.iter().filter(|t| t.origin == o).count();
        eprintln!(
            "{} commands: {} on PATH, {} in system directories, {} in application bundles; {} hidden by an earlier name, {} with unusable names",
            targets.len(), by_origin(Origin::Path), by_origin(Origin::System), by_origin(Origin::Bundle),
            collected.shadowed, collected.unsafe_names
        );
        return 0;
    }
    let Some(_lock) = Lock::take() else {
        eprintln!("complete-me gen: another bulk run is in progress ({})", util::cache_dir("log").join("gen-all.lock").display());
        return 1;
    };

    let started = Instant::now();
    let names: Vec<String> = targets.iter().map(|t| t.name.clone()).collect();
    let native = if opts.force { HashSet::new() } else { fish_native(&names) };
    let jobs = if jobs > 0 {
        jobs
    } else {
        (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2) / 2).clamp(1, 8)
    };
    let timeout = gen_timeout();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Target, Outcome)>> = Mutex::new(vec![]);
    let total = targets.len();
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(total.max(1)) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(t) = targets.get(i) else { break };
                let outcome = gen_isolated(t, opts, native.contains(&t.name), timeout);
                let n = done.fetch_add(1, Ordering::SeqCst) + 1;
                if !quiet {
                    eprintln!("[{n}/{total}] {}: {}", t.name, outcome.label());
                }
                results.lock().unwrap().push((i, t.clone(), outcome));
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(i, _, _)| *i);
    let results: Vec<(Target, Outcome)> = results.into_iter().map(|(_, t, o)| (t, o)).collect();

    let report = util::cache_dir("log").join("gen-all.tsv");
    let mut tsv = String::from("name\torigin\toutcome\toptions\tsubcommands\tsources\tpath\n");
    for (t, o) in &results {
        let (opts_n, subs_n, sources) = match o {
            Outcome::Generated { options, subcommands, sources, .. } => (options.to_string(), subcommands.to_string(), sources.clone()),
            _ => (String::new(), String::new(), String::new()),
        };
        tsv.push_str(&format!("{}\t{}\t{}\t{opts_n}\t{subs_n}\t{sources}\t{}\n", t.name, t.origin.label(), o.label(), t.path.display()));
    }
    let _ = util::atomic_write(&report, &tsv);

    let counts = summary(&results);
    let get = |k: &str| counts.get(k).copied().unwrap_or(0);
    println!(
        "{total} commands in {:.0}s: {} generated, {} up to date, {} already completed by fish, {} with nothing to complete, {} refused, {} failed",
        started.elapsed().as_secs_f64(),
        get("generated"), get("up-to-date"), get("native"), get("nothing-found"), get("refused"), get("failed"),
    );
    if get("timed-out") > 0 {
        println!("{} took longer than {}s and were skipped (they are retried after a week, or with --force)", get("timed-out"), timeout.as_secs_f64());
    }
    println!("report: {}", report.display());
    if get("failed") > 0 { 1 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cm-bulk-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn exe(path: &Path, body: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn collect_dedupes_by_name_in_priority_order() {
        let d = tmp("collect");
        let (a, b, sys) = (d.join("a"), d.join("b"), d.join("sys"));
        exe(&a.join("tool"), b"#!/bin/sh\n");
        exe(&b.join("tool"), b"#!/bin/sh\n");
        exe(&b.join("other"), b"#!/bin/sh\n");
        exe(&sys.join("other"), b"#!/bin/sh\n");
        exe(&sys.join("sysonly"), b"#!/bin/sh\n");
        exe(&a.join("bad name"), b"#!/bin/sh\n");
        std::fs::write(a.join("notexec"), "x").unwrap();
        std::fs::create_dir_all(a.join("subdir")).unwrap();
        let app = d.join("apps/Demo.app/Contents");
        exe(&app.join("MacOS/demo"), b"\xcf\xfa\xed\xfe....");
        exe(&app.join("Resources/bin/democli"), b"#!/bin/sh\n");
        exe(&app.join("Resources/bin/tool"), b"#!/bin/sh\n");
        exe(&app.join("Resources/notes.txt"), b"not a program");
        exe(&app.join("MacOS/data.bin"), b"plain data");
        exe(&app.join("Frameworks/X.framework/bin/hidden"), b"#!/bin/sh\n");
        exe(&d.join("apps/Utilities/Util.app/Contents/MacOS/util"), b"#!/bin/sh\n");
        exe(&app.join("Helpers/Helper.app/Contents/MacOS/helper"), b"#!/bin/sh\n");
        // The app `Other` and the command `other`: one file on a case-insensitive macOS volume.
        exe(&d.join("apps/Other.app/Contents/MacOS/Other"), b"#!/bin/sh\n");

        // The same directory twice on PATH is read once.
        let c = collect(&[a.clone(), b.clone(), a.clone()], &[sys.clone(), b.clone()], &[d.join("apps")]);
        let got: Vec<(&str, Origin)> = c.targets.iter().map(|t| (t.name.as_str(), t.origin)).collect();
        let mut want = vec![
            ("tool", Origin::Path),
            ("other", Origin::Path),
            ("sysonly", Origin::System),
            ("demo", Origin::Bundle),
            ("democli", Origin::Bundle),
            ("helper", Origin::Bundle),
        ];
        if !cfg!(target_os = "macos") {
            want.push(("Other", Origin::Bundle));
        }
        want.push(("util", Origin::Bundle));
        assert_eq!(got, want);
        assert_eq!(c.targets[0].path, a.join("tool"));
        // b/tool, sys/other and the bundle's tool are hidden by earlier names (and on macOS,
        // the app Other by the command other).
        assert_eq!(c.shadowed, if cfg!(target_os = "macos") { 4 } else { 3 });
        assert_eq!(c.unsafe_names, 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn program_files_are_recognised_by_their_header() {
        let d = tmp("magic");
        for (name, body, ok) in [
            ("macho", &b"\xcf\xfa\xed\xfe\x07"[..], true),
            ("fat", &b"\xca\xfe\xba\xbe"[..], true),
            ("elf", &b"\x7fELF\x02"[..], true),
            ("script", &b"#!/usr/bin/env python3\n"[..], true),
            ("text", &b"hello world"[..], false),
            ("short", &b"#"[..], false),
        ] {
            exe(&d.join(name), body);
            assert_eq!(program_file(&d.join(name)), ok, "{name}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn outcomes_round_trip_through_a_worker_line() {
        for o in [
            Outcome::Generated { options: 3, subcommands: 1, sources: "help, man".into(), target: "/c/fish/x.fish".into() },
            Outcome::Fresh,
            Outcome::Native,
            Outcome::Nothing,
            Outcome::Refused,
            Outcome::Failed,
            Outcome::TimedOut,
        ] {
            assert_eq!(Outcome::decode(&o.encode()), Some(o.clone()), "{o:?}");
        }
        assert_eq!(Outcome::decode(""), None);
        assert_eq!(Outcome::decode("generated\tx\t1\ts\t/p"), None);
    }

    #[test]
    fn summary_counts_each_outcome() {
        let t = Target { name: "x".into(), path: "/x".into(), origin: Origin::Path };
        let results = vec![
            (t.clone(), Outcome::Fresh),
            (t.clone(), Outcome::Fresh),
            (t.clone(), Outcome::Native),
            (t.clone(), Outcome::Generated { options: 1, subcommands: 0, sources: "man".into(), target: "/f".into() }),
        ];
        let s = summary(&results);
        assert_eq!(s["up-to-date"], 2);
        assert_eq!(s["native"], 1);
        assert_eq!(s["generated"], 1);
    }

    #[test]
    fn fish_native_batches_and_finds_shipped_completions() {
        if util::which("fish").is_none() {
            return;
        }
        let names: Vec<String> = ["git", "ls", "definitely-not-a-command-cm"].iter().map(|s| s.to_string()).collect();
        let found = fish_native(&names);
        assert!(found.contains("git") && found.contains("ls"), "{found:?}");
        assert!(!found.contains("definitely-not-a-command-cm"));
    }
}
