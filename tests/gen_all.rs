//! `complete-me gen --all-on-path / --all-executables / --refresh` against fixture
//! directories: what is found, what runs, what is skipped, and resuming.
use std::collections::BTreeMap;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

struct Fx {
    root: PathBuf,
    path: String,
}

fn exe(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn link(target: &str, at: &Path) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    symlink(target, at).unwrap();
}

const GETOPTS: &str = "#!/bin/sh\n# usage: tool [-a] [-b VALUE]\nwhile getopts 'ab:' o; do :; done\n";

impl Fx {
    /// a/ and b/ are PATH; sys/ is a system dir; apps/ holds a bundle.
    fn new(tag: &str) -> Fx {
        let root = std::env::temp_dir().join(format!("cm-genall-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let (a, b) = (root.join("a"), root.join("b"));
        // A real binary that answers --help (inside the sandbox). Symlinked: copied macOS
        // system binaries are killed at launch.
        link("/usr/bin/env", &a.join("alpha"));
        exe(&a.join("beta"), GETOPTS);
        exe(&b.join("beta"), GETOPTS);
        exe(&a.join("gamma"), "#!/bin/sh\necho hi\n");
        exe(&a.join("bad name"), "#!/bin/sh\n");
        let mut dirs = vec![a.display().to_string(), b.display().to_string()];
        if let Some(fish) = complete_me::util::which("fish") {
            link(&fish.display().to_string(), &root.join("tools/fish"));
            dirs.push(root.join("tools").display().to_string());
        }
        link("/usr/bin/env", &root.join("sys/sysonly"));
        // Bundle programs are never run: the binary would answer --help if it were.
        let app = root.join("apps/Demo.app/Contents");
        link("/usr/bin/env", &app.join("MacOS/demoapp"));
        exe(&app.join("Resources/bin/democli"), GETOPTS);
        Fx { root, path: dirs.join(":") }
    }

    fn cmd(&self, args: &[&str]) -> std::process::Output {
        self.cmd_with(args, &[])
    }

    fn cmd_with(&self, args: &[&str], extra: &[(&str, &str)]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_complete-me"))
            .args(args)
            .envs(extra.iter().copied())
            .env("PATH", &self.path)
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("COMPLETE_ME_SYSTEM_DIRS", self.root.join("sys"))
            .env("COMPLETE_ME_APP_DIRS", self.root.join("apps"))
            .output()
            .unwrap()
    }

    fn cache(&self, rel: &str) -> PathBuf {
        self.root.join("cache/complete-me").join(rel)
    }

    /// name → outcome from the last report.
    fn report(&self) -> BTreeMap<String, String> {
        std::fs::read_to_string(self.cache("log/gen-all.tsv"))
            .unwrap()
            .lines()
            .skip(1)
            .map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                (f[0].to_owned(), f[2].to_owned())
            })
            .collect()
    }
}

fn has_fish() -> bool {
    complete_me::util::which("fish").is_some()
}

#[test]
fn list_shows_every_source_once_with_its_origin() {
    let fx = Fx::new("list");
    let out = fx.cmd(&["gen", "--all-executables", "--list"]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let rows: Vec<(String, String)> = stdout
        .lines()
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f[0].to_owned(), f[1].to_owned())
        })
        .collect();
    let mut want = vec![("path", "alpha"), ("path", "beta"), ("path", "gamma")];
    if has_fish() {
        want.push(("path", "fish"));
    }
    want.extend([("system", "sysonly"), ("bundle", "demoapp"), ("bundle", "democli")]);
    let want: Vec<(String, String)> = want.into_iter().map(|(a, b)| (a.to_owned(), b.to_owned())).collect();
    assert_eq!(rows, want);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("1 hidden by an earlier name, 1 with unusable names"), "{stderr}");
    // --list writes nothing.
    assert!(!fx.cache("fish").exists() || std::fs::read_dir(fx.cache("fish")).unwrap().next().is_none());

    // --all-on-path stops at PATH.
    let out = fx.cmd(&["gen", "--all-on-path", "--list"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.lines().all(|l| l.starts_with("path\t")), "{stdout}");
    let _ = std::fs::remove_dir_all(&fx.root);
}

#[test]
fn bulk_generation_runs_resumes_refreshes_and_never_runs_bundles() {
    let fx = Fx::new("run");
    let out = fx.cmd(&["gen", "--all-executables", "--quiet", "--jobs", "3"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}{}", String::from_utf8_lossy(&out.stderr));
    let report = fx.report();
    let mut want: BTreeMap<String, String> = [
        ("alpha", "generated"),     // --help in the sandbox
        ("beta", "generated"),      // read statically
        ("gamma", "nothing-found"), // a script with no interface
        ("sysonly", "generated"),
        ("demoapp", "nothing-found"), // a binary, but in a bundle: never run
        ("democli", "generated"),     // a script in a bundle: read
    ]
    .into_iter()
    .map(|(a, b)| (a.to_owned(), b.to_owned()))
    .collect();
    if has_fish() {
        want.insert("fish".into(), "native".into()); // fish completes itself
    }
    assert_eq!(report, want, "{stdout}");
    let generated = 4;
    let native = usize::from(has_fish());
    assert!(
        stdout.contains(&format!("{} commands in ", 6 + native))
            && stdout.contains(&format!("{generated} generated, 0 up to date, {native} already completed by fish, 2 with nothing to complete, 0 refused, 0 failed")),
        "{stdout}"
    );
    for name in ["alpha", "beta", "sysonly", "democli"] {
        assert!(fx.cache(&format!("fish/{name}.fish")).is_file(), "{name}");
        assert!(fx.cache(&format!("bash/{name}")).is_file(), "{name}");
        assert!(fx.cache(&format!("zsh/{name}.zsh")).is_file(), "{name}");
    }
    let beta = std::fs::read_to_string(fx.cache("fish/beta.fish")).unwrap();
    assert!(beta.contains("-s 'b'") && beta.contains("-s 'a'"), "{beta}");
    if has_fish() {
        assert!(!fx.cache("fish/fish.fish").exists(), "a native completion was shadowed");
    }
    assert!(fx.cache("miss/demoapp").exists() && fx.cache("miss/gamma").exists());
    assert!(!fx.cache("log/gen-all.lock").exists(), "the lock outlived the run");

    // A second run resumes: nothing is redone.
    let out = fx.cmd(&["gen", "--all-executables", "--quiet"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(&format!("0 generated, 6 up to date, {native} already completed by fish")), "{stdout}");

    // Results from another version are not fresh: an older one may have read the same
    // sources worse. Misses written before they carried a version are retried too.
    let beta = fx.cache("fish/beta.fish");
    let ours = format!("complete-me {} from", complete_me::VERSION);
    let text = std::fs::read_to_string(&beta).unwrap();
    assert!(text.contains(&ours), "{text}");
    std::fs::write(&beta, text.replacen(&ours, "complete-me 0.0.1 from", 1)).unwrap();
    std::fs::write(fx.cache("miss/gamma"), "").unwrap();
    let out = fx.cmd(&["gen", "--all-executables", "--quiet"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(&format!("1 generated, 4 up to date, {native} already completed by fish, 1 with nothing to complete")),
        "{stdout}"
    );
    assert!(std::fs::read_to_string(&beta).unwrap().contains(&ours));
    assert!(std::fs::read_to_string(fx.cache("miss/gamma")).unwrap().contains(complete_me::VERSION));

    // --refresh regenerates what complete-me made for commands on PATH.
    let out = fx.cmd(&["gen", "--refresh", "--quiet"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.starts_with("2 commands in ") && stdout.contains("2 generated"), "{stdout}");

    // --limit samples, and one bulk run at a time.
    let out = fx.cmd(&["gen", "--all-on-path", "--force", "--limit", "1", "--quiet"]);
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("1 commands in "));
    std::fs::write(fx.cache("log/gen-all.lock"), "1").unwrap();
    let out = fx.cmd(&["gen", "--all-on-path", "--quiet"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("another bulk run is in progress"));
    let _ = std::fs::remove_dir_all(&fx.root);
}

#[test]
fn bad_numbers_and_help_are_reported() {
    let fx = Fx::new("args");
    let out = fx.cmd(&["gen", "--all-on-path", "--jobs", "x"]);
    assert_eq!(out.status.code(), Some(2));
    let out = fx.cmd(&["gen", "--all-on-path", "--help"]);
    assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("--all-executables"));
    // The single-command form is unchanged.
    let out = fx.cmd(&["gen", "--quiet", "beta"]);
    assert!(out.status.success());
    assert!(fx.cache("fish/beta.fish").is_file());
    let out = fx.cmd(&["gen", "bad/name"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("refusing unsafe name"));
    let _ = std::fs::remove_dir_all(&fx.root);
}

#[test]
fn a_command_over_the_time_limit_is_skipped_and_remembered() {
    let fx = Fx::new("timeout");
    let started = std::time::Instant::now();
    let out = fx.cmd_with(&["gen", "--all-on-path", "--quiet"], &[("COMPLETE_ME_GEN_TIMEOUT", "0")]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "{stdout}");
    let report = fx.report();
    let timed_out: Vec<&String> = report.iter().filter(|(_, o)| *o == "timed-out").map(|(n, _)| n).collect();
    // Everything not settled before any work (fish's own completions) ran out of time.
    assert!(report.iter().all(|(_, o)| o == "timed-out" || o == "native"), "{report:?}");
    assert!(timed_out.len() >= 3, "{report:?}");
    assert!(stdout.contains("took longer than 0s and were skipped"), "{stdout}");
    for name in &timed_out {
        assert!(fx.cache(&format!("miss/{name}")).exists(), "{name}");
    }
    assert!(!fx.cache("log/gen-all.lock").exists());
    // The next run does not wait on them again.
    let out = fx.cmd(&["gen", "--all-on-path", "--quiet"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(&format!("0 generated, {} up to date", timed_out.len())), "{stdout}");
    let _ = std::fs::remove_dir_all(&fx.root);
}

#[test]
fn executable_links_generate_under_each_invoked_name() {
    let fx = Fx::new("links");
    let bin = fx.root.join("a");
    link("beta", &bin.join("beta-sym"));
    std::fs::hard_link(bin.join("beta"), bin.join("beta-hard")).unwrap();
    link("missing", &bin.join("beta-dangling"));
    link("beta-loop", &bin.join("beta-loop"));
    let out = fx.cmd(&["gen", "--all-on-path", "--force", "--quick"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let report = fx.report();
    for name in ["beta", "beta-sym", "beta-hard"] {
        assert_eq!(report[name], "generated");
        let model: serde_json::Value = serde_json::from_slice(&std::fs::read(fx.cache(&format!("json/{name}.json"))).unwrap()).unwrap();
        assert_eq!(model["name"], name);
        assert!(model["options"].as_array().unwrap().iter().any(|o| o["shorts"] == serde_json::json!(["b"])));
    }
    assert!(!report.contains_key("beta-dangling"));
    assert!(!report.contains_key("beta-loop"));
}

/// A completion the user, another package or fish itself installed is left alone. `fish --no-config`
/// has no search path, so these folders have to be found without the user's configuration.
#[test]
fn installed_fish_completions_are_found_without_the_users_configuration() {
    if !has_fish() {
        eprintln!("fish not installed; skipping");
        return;
    }
    let fx = Fx::new("installed");
    let install = |dir: PathBuf, name: &str| {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{name}.fish")), format!("complete -c {name} -l mine\n")).unwrap();
    };
    install(fx.root.join("config/fish/completions"), "alpha");
    install(fx.root.join("data/fish/vendor_completions.d"), "beta");
    install(fx.root.join("shared/fish/vendor_completions.d"), "sysonly");
    let shared = fx.root.join("shared").display().to_string();
    let out = fx.cmd_with(&["gen", "--all-executables", "--quiet"], &[("XDG_DATA_DIRS", &shared)]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let report = fx.report();
    for name in ["alpha", "beta", "sysonly"] {
        assert_eq!(report[name], "native", "{name}: {report:?}");
        assert!(!fx.cache(&format!("fish/{name}.fish")).exists(), "{name}");
    }
    // Nothing is installed for this one.
    assert_eq!(report["democli"], "generated", "{report:?}");
    let _ = std::fs::remove_dir_all(&fx.root);
}

/// Ctrl-C ends a run before it can take its lock away. Going on later is what such a run is for.
#[test]
fn a_stopped_run_does_not_keep_the_next_one_out() {
    let fx = Fx::new("stopped");
    let lock = fx.cache("log/gen-all.lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    // The number of a process that has ended and was waited for.
    let mut gone = std::process::Command::new("true").spawn().unwrap();
    gone.wait().unwrap();
    std::fs::write(&lock, gone.id().to_string()).unwrap();
    let out = fx.cmd(&["gen", "--all-on-path", "--limit", "1", "--quiet"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!lock.exists());
    // One that is there keeps its lock, and so does one that has not written its number yet.
    for held in [std::process::id().to_string(), String::new()] {
        std::fs::write(&lock, &held).unwrap();
        let out = fx.cmd(&["gen", "--all-on-path", "--limit", "1", "--quiet"]);
        assert_eq!(out.status.code(), Some(1), "{held:?}");
        assert_eq!(std::fs::read_to_string(&lock).unwrap(), held);
    }
}
