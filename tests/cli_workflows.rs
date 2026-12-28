//! CLI behavior isolated from the user's config, cache, and installed completions.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub(crate) struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let name = std::thread::current().name().unwrap_or("fixture").to_string();
        let dir = std::env::temp_dir().join(format!("cm-cli-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        Self { dir }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_complete-me"));
        cmd.current_dir(&self.dir)
            .env("HOME", &self.dir)
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            .env("XDG_CACHE_HOME", self.dir.join("cache"))
            .env("COMPLETE_ME_SANDBOX", "off")
            .env(
                "PATH",
                format!("{}:{}", self.dir.join("bin").display(), std::env::var("PATH").unwrap()),
            );
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn check(&self, args: &[&str], expected: i32) -> String {
        let output = self.run(args);
        assert_eq!(
            output.status.code(),
            Some(expected),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn executable(&self, name: &str, contents: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = self.dir.join("bin").join(name);
        std::fs::write(&path, contents).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn cache(&self) -> PathBuf {
        self.dir.join("cache/complete-me")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn generated_cache_lifecycle_and_quick_refresh() {
    let f = Fixture::new();
    let tool = "fixture-cmd";
    f.executable(
        tool,
        &format!(
            "{}\nfrom pathlib import Path\nPath('ran-script').write_text('unexpected')\n",
            include_str!("fixtures/scripts/tool.py")
        ),
    );
    f.executable("man", "#!/bin/sh\nexit 1\n");
    assert!(f.check(&["gen", "--quick", tool], 0).contains("options"));
    assert!(!f.dir.join("ran-script").exists());
    let paths = [
        "fish/fixture-cmd.fish",
        "bash/fixture-cmd",
        "zsh/fixture-cmd.zsh",
        "json/fixture-cmd.json",
    ];
    assert!(paths.iter().all(|path| f.cache().join(path).is_file()));
    let fish = f.cache().join(paths[0]);
    assert!(std::fs::read_to_string(&fish).unwrap().contains("--quick pass"));
    assert!(f.check(&["list"], 0).lines().any(|s| s == tool));
    let json: serde_json::Value = serde_json::from_str(&f.check(&["show", "--quick", "--json", tool], 0)).unwrap();
    assert!(json["subcommands"]["run"].is_object());
    assert!(f.check(&["show", tool], 0).contains("fixture-cmd run"));
    assert!(f
        .check(&["explain", "--", tool, "run", "--dry-run"], 0)
        .contains("subcommand"));
    f.check(&["gen", tool], 0);
    assert!(!std::fs::read_to_string(&fish).unwrap().contains("--quick pass"));
    assert_eq!(f.check(&["gen", tool], 0), "");
    f.check(&["forget", tool], 0);
    assert!(paths.iter().all(|path| !f.cache().join(path).exists()));
    assert!(f.check(&["list"], 0).is_empty());
}

#[test]
fn failed_cache_writes_can_be_retried_and_misses_can_be_refreshed() {
    let f = Fixture::new();
    f.executable("fixture-cache", include_str!("fixtures/scripts/tool.sh"));
    f.executable("man", "#!/bin/sh\nexit 1\n");
    let obstruction = f.cache().join("bash/fixture-cache");
    std::fs::create_dir_all(&obstruction).unwrap();
    let first = f.run(&["gen", "fixture-cache"]);
    assert_eq!(first.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&first.stderr).contains("could not write the cache"));
    assert!(f.cache().join("fish/fixture-cache.fish").is_file());
    std::fs::remove_dir(&obstruction).unwrap();
    f.check(&["gen", "fixture-cache"], 0);
    assert!(obstruction.is_file() && f.cache().join("json/fixture-cache.json").is_file());

    f.check(&["gen", "--quiet", "fixture-miss"], 1);
    assert!(f.cache().join("miss/fixture-miss").is_file());
    f.executable("fixture-miss", include_str!("fixtures/scripts/tool.sh"));
    assert!(f.check(&["gen", "fixture-miss"], 0).is_empty());
    f.check(&["gen", "--force", "fixture-miss"], 0);
    assert!(!f.cache().join("miss/fixture-miss").exists());
}

#[test]
fn bad_arguments_and_unavailable_commands_return_expected_status() {
    let f = Fixture::new();
    for (args, status) in [
        (&[][..], 2),
        (&["--version"][..], 0),
        (&["--help"][..], 0),
        (&["unknown"][..], 2),
        (&["gen"][..], 2),
        (&["gen", "invalid/name"][..], 1),
        (&["show"][..], 2),
        (&["show", "fixture-unavailable"][..], 1),
        (&["forget"][..], 2),
        (&["doctor", "--shell", "unknown"][..], 2),
        (&["doctor", "--command", "bad name"][..], 2),
    ] {
        f.check(args, status);
    }
    let file = f.cache().join("bash/fixture-existing");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "generated").unwrap();
    f.check(&["forget", "fixture-existing", "unsafe command name"], 2);
    assert!(file.is_file());
}

#[test]
fn doctor_standalone_inspects_disk_and_live_state() {
    let f = Fixture::new();
    f.executable(
        "systemctl",
        "#!/bin/sh\nprintf '%s\\n' 'demo.service loaded active running'\n",
    );
    let out = f.check(
        &["doctor", "--shell", "bash", "--line", "systemctl status demo", "--json"],
        0,
    );
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["binding"], "unknown");
    assert_eq!(json["command"], "systemctl");
    assert_eq!(json["cache"]["present"], false);
    assert_eq!(json["live"]["matches"], 1);
    assert_eq!(json["live"]["sources"][0]["status"], "success");
    assert!(!f.cache().exists(), "doctor should inspect cache without creating it");
    let human = f.check(&["doctor", "--shell", "fish", "--line", "systemctl status demo"], 0);
    assert!(human.contains("Live lookup   matches") && human.contains("no sandbox"));
    assert!(human.contains("the files only") && !human.contains("unknown"), "{human}");

    let out = f
        .command()
        .env("PATH", &f.dir)
        .args(["live", "--explain", "--json", "--line", "systemctl status "])
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["sources"][0]["status"], "tool-missing");
    assert_eq!(json["status"], "lookup-failed");
}

#[test]
fn generated_shell_files_treat_descriptions_as_data() {
    let f = Fixture::new();
    let mut cmd = complete_me::model::Command::new("fixture-safe");
    let mut sub = complete_me::model::Command::new("start");
    sub.desc =
        "Shows literal substitutions $(printf 'fixture-output') and backticks `printf fixture-output`.".to_string();
    cmd.subcommands.insert("start".to_string(), sub);
    for (shell, source, flag) in [
        ("fish", complete_me::render::fish(&cmd).unwrap(), "--no-config"),
        ("bash", complete_me::render::bash(&cmd).unwrap(), "--norc"),
        ("zsh", complete_me::render::zsh(&cmd).unwrap(), "-f"),
    ] {
        if complete_me::util::which(shell).is_none() {
            continue;
        }
        let path = f.dir.join(format!("fixture.{shell}"));
        std::fs::write(&path, source).unwrap();
        let line = if shell == "zsh" {
            "autoload -Uz compinit; compinit -i -D; source \"$1\""
        } else if shell == "fish" {
            "source $argv[1]"
        } else {
            "source \"$1\""
        };
        let mut process = Command::new(shell);
        process.current_dir(Path::new(&f.dir)).args([flag, "-c", line]);
        if shell != "fish" {
            process.arg("fixture");
        }
        let result = process.arg(&path).output().unwrap();
        assert!(
            result.status.success(),
            "{shell}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            result.stdout.is_empty(),
            "{shell} produced output when sourcing description text"
        );
    }
}

#[test]
fn aliases_preserve_unmanaged_functions_and_round_trip_managed_definitions() {
    let f = Fixture::new();
    let fish = f.dir.join("config/fish/functions");
    std::fs::create_dir_all(&fish).unwrap();
    std::fs::write(fish.join("existing.fish"), "function existing; end").unwrap();
    f.check(&["alias", "existing", "echo"], 1);
    f.check(&["alias", "--rm", "existing"], 0);
    assert_eq!(
        std::fs::read_to_string(fish.join("existing.fish")).unwrap(),
        "function existing; end"
    );
    f.check(&["alias", "--shell", "all", "hello-lab", "printf", "hello"], 0);
    assert!(f.check(&["alias", "--list"], 0).contains("hello-lab"));
    for shell in ["bash", "zsh"] {
        let p = f.dir.join("config/complete-me").join(format!("aliases.{shell}"));
        assert!(std::fs::read_to_string(&p).unwrap().contains("hello-lab"));
    }
    f.check(&["alias", "--rm", "hello-lab"], 0);
    assert!(!fish.join("hello-lab.fish").exists());
    assert!(!f.check(&["alias", "--list"], 0).contains("hello-lab"));
}

#[test]
fn reinstall_updates_a_moved_runtime_and_preserves_other_shell_setup() {
    let f = Fixture::new();
    let bash = f.dir.join(".bashrc");
    let zsh = f.dir.join(".zshrc");
    let other = "source /some/other/plugin  # complete-me";
    std::fs::write(&bash, format!("{other}\n(( BASH_VERSINFO[0] >= 4 )) && [ -f '/moved/shell/bash/complete_me.bash' ] && source '/moved/shell/bash/complete_me.bash'  # complete-me\n")).unwrap();
    std::fs::write(&zsh, format!("{other}\n")).unwrap();
    for _ in 0..2 {
        let out = Command::new("bash").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh"))
            .args(["--yes", "--no-deps", "--shells", "bash,zsh", "--binary", env!("CARGO_BIN_EXE_complete-me")])
            .env("HOME", &f.dir).env("XDG_CONFIG_HOME", f.dir.join("config")).env("XDG_CACHE_HOME", f.dir.join("cache"))
            .output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
    for (rc, name) in [(bash, "bash"), (zsh, "zsh")] {
        let content = std::fs::read_to_string(rc).unwrap();
        let runtime = format!("/shell/{name}/complete_me.{name}");
        assert_eq!(content.lines().filter(|line| line.contains(&runtime)).count(), 1);
        assert!(content.lines().any(|line| line == other));
        assert!(!content.contains("/moved/"));
        if name == "bash" { assert!(content.contains("(( BASH_VERSINFO[0] >= 4 )) && [ -f ")); }
    }
}

/// Generating ahead takes minutes and asks every program for its help, so it is a choice: not made
/// for anybody who did not say so, `--yes` included.
#[test]
fn the_installer_generates_ahead_only_when_asked() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    std::fs::write(f.dir.join(".bashrc"), "").unwrap();
    let stand_in = f.dir.join("stand-in");
    let calls = f.dir.join("calls");
    std::fs::write(&stand_in, format!("#!/bin/sh\necho \"$*\" >>'{}'\ncase $1 in --version) echo 'complete-me 0' ;; gen) exit 1 ;; esac\n", calls.display())).unwrap();
    std::fs::set_permissions(&stand_in, std::fs::Permissions::from_mode(0o755)).unwrap();
    let install = |more: &[&str]| {
        let _ = std::fs::remove_file(&calls);
        let out = Command::new("bash").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh"))
            .args(["--yes", "--no-deps", "--shells", "bash", "--binary", stand_in.to_str().unwrap()]).args(more)
            .env("HOME", &f.dir).env("XDG_CONFIG_HOME", f.dir.join("config")).env("XDG_CACHE_HOME", f.dir.join("cache"))
            .output().unwrap();
        let made: Vec<String> = std::fs::read_to_string(&calls).unwrap_or_default().lines().filter(|l| l.starts_with("gen")).map(String::from).collect();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), made)
    };
    for more in [&[][..], &["--generate", "none"]] {
        let (code, said, made) = install(more);
        assert_eq!((code, made), (Some(0), vec![]), "{more:?}");
        assert!(said.contains("complete-me gen --all-on-path"), "says how to do it later: {said}");
    }
    // The stand-in fails here, and the rest of the installation stands.
    assert_eq!(install(&["--generate", "path"]).2, ["gen --all-on-path --quiet"]);
    let (code, _, made) = install(&["--generate", "all"]);
    assert_eq!((code, made), (Some(0), vec!["gen --all-executables --quiet".to_string()]));
    let (code, said, made) = install(&["--generate", "path", "--dry-run"]);
    assert_eq!((code, made), (Some(0), vec![]));
    assert!(said.contains("gen --all-on-path"), "{said}");
    for more in [&["--generate", "some"][..], &["--generate"]] {
        assert_eq!(install(more).0, Some(2), "{more:?}");
    }
}

/// The shell's own part tells the doctor how Tab is bound. When it does not, that is the finding.
#[test]
fn doctor_says_that_the_shells_part_did_not_answer_and_what_to_do() {
    let f = Fixture::new();
    let ask = |shell: &str, args: &[&str]| {
        let out = f.command().env("SHELL", format!("/bin/{shell}")).arg("doctor").args(args).output().unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };
    let (code, said) = ask("zsh", &[]);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("part for zsh did not answer") && said.contains(".zshrc has no line") && said.contains("install.sh"), "{said}");
    assert!(!said.contains("unknown") && !said.contains("configured"), "{said}");
    // A line that is switched off is no line.
    let line = "[ -f '/x/shell/zsh/complete_me.zsh' ] && source '/x/shell/zsh/complete_me.zsh'  # complete-me";
    std::fs::write(f.dir.join(".zshrc"), format!("# {line}\n")).unwrap();
    assert!(ask("zsh", &[]).1.contains("has no line"));
    std::fs::write(f.dir.join(".zshrc"), format!("alias a=b\n{line}\n")).unwrap();
    let (code, said) = ask("zsh", &[]);
    assert_eq!(code, Some(1));
    assert!(said.contains("Open a new terminal") && said.contains(&format!("    {line}\n")), "{said}");
    std::fs::create_dir_all(f.dir.join("config/fish/conf.d")).unwrap();
    std::fs::write(f.dir.join("config/fish/conf.d/complete_me.fish"), "test -f /x/complete_me.fish; and source /x/complete_me.fish\n").unwrap();
    assert!(ask("fish", &[]).1.contains("    source "));
    assert!(ask("tcsh", &[]).1.contains("fish, Bash and zsh"));
    // What the shell's part sends is reported as before.
    let (code, said) = ask("zsh", &["--shell=zsh", "--binding=complete-me", "--handler=loader"]);
    assert_eq!(code, Some(0));
    assert!(said.contains("Tab binding   complete-me") && said.contains("Shell handler loader") && !said.contains("did not answer"), "{said}");
    let json: serde_json::Value = serde_json::from_str(&ask("zsh", &["--json"]).1).unwrap();
    assert_eq!(json["binding"], "unknown");
    assert!(json["advice"].as_str().unwrap().contains("did not answer"));
}

#[test]
fn a_mistyped_command_gets_a_short_answer() {
    let f = Fixture::new();
    for (typed, meant) in [("docter", Some("`complete-me doctor`")), ("wibble", None)] {
        let out = f.run(&[typed]);
        assert_eq!(out.status.code(), Some(2));
        let said = String::from_utf8(out.stderr).unwrap();
        assert!(said.lines().count() <= 3 && said.contains(typed) && said.contains("--help"), "{said}");
        assert_eq!(said.contains("Did you mean"), meant.is_some(), "{said}");
        assert!(meant.is_none_or(|name| said.contains(name)), "{said}");
    }
}

#[test]
fn aliases_of_bash_and_zsh_are_listed_changed_and_removed_whole() {
    let f = Fixture::new();
    let file = |shell: &str| std::fs::read_to_string(f.dir.join(format!("config/complete-me/aliases.{shell}"))).unwrap();
    for shell in ["bash", "zsh"] {
        f.check(&["alias", "--shell", shell, "one-line", "printf", "hello"], 0);
        f.check(&["alias", "--shell", shell, "--wraps", "git switch", "like-git", "printf"], 0);
        assert!(file(shell).contains("_complete_me_alias_register like-git git switch  # cm:like-git\n"), "{}", file(shell));
        let before = file(shell);
        for body in ["printf one\n\nprintf two", "printf three # said", "printf four &", "find . -exec printf %s {} \\;"] {
            f.check(&["func", "--shell", shell, "many", body], 0);
            let syntax = std::process::Command::new(shell).args(["-n", "-c", &file(shell)]).output();
            if let Ok(syntax) = syntax {
                assert!(syntax.status.success(), "{shell}: {body:?}: {}\n{}", String::from_utf8_lossy(&syntax.stderr), file(shell));
            }
            assert_eq!(file(shell).matches("many() {").count(), 1, "{}", file(shell));
        }
        let listed = f.check(&["alias", "--list"], 0);
        for name in ["one-line", "like-git", "many"] {
            assert!(listed.lines().any(|line| line.starts_with(name) && line.contains(&format!(" {shell} "))), "{shell}: {name}: {listed}");
        }
        f.check(&["alias", "--rm", "many"], 0);
        assert_eq!(file(shell), before);
        f.check(&["alias", "--rm", "one-line", "like-git"], 0);
        assert_eq!(file(shell).lines().count(), 1, "{}", file(shell));
        f.check(&["alias", "--shell", shell, "--abbr", "gst", "git", "status"], 2);
        f.check(&["func", "--shell", shell, "empty", " "], 2);
    }
    assert_eq!(f.check(&["alias", "--list"], 0), "");
}

/// Most of them took `--help` for an argument: an error, a wrong answer, or a picker that opened.
#[test]
fn every_command_answers_help() {
    let f = Fixture::new();
    // A picker that starts would say so, and then the test ends instead of waiting for a key.
    f.executable("fzf", "#!/bin/sh\necho started >&2\nexit 9\n");
    let usage = f.check(&["--help"], 0);
    let mut names: Vec<String> = usage.lines().filter_map(|line| line.strip_prefix("  ")).filter(|line| !line.starts_with([' ', '-']))
        .map(|line| line.split(' ').next().unwrap().to_string()).collect();
    names.dedup();
    names.push("func".into());
    assert!(names.len() > 25, "{names:?}");
    let own = ["alias", "func", "doctor", "calc"];
    let mut asked: Vec<Vec<String>> = names.into_iter().map(|name| vec![name]).collect();
    let mut seen = 0;
    while let Some(path) = asked.pop() {
        for flag in ["--help", "-h"] {
            let args: Vec<&str> = path.iter().map(String::as_str).chain([flag]).collect();
            let out = f.command().args(&args).stdin(std::process::Stdio::null()).output().unwrap();
            let (said, wrong) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && wrong.is_empty(), "{args:?}: {:?}: {wrong}", out.status);
            assert!(said.contains(&format!("complete-me {}", path.join(" "))), "{args:?}: {said}");
            assert!(said.contains("usage:") || said.contains("COMMAND --help"), "{args:?}: {said}");
            if !own.contains(&path[0].as_str()) {
                for row in said.lines().filter(|line| line.starts_with("  --")) {
                    assert!(row.trim_start().split_once("  ").is_some_and(|(_, about)| !about.trim().is_empty()), "{args:?}: nothing said of {row:?}");
                }
            }
            if flag == "--help" && !own.contains(&path[0].as_str()) && said.contains("COMMAND --help") {
                asked.extend(said.lines().filter_map(|line| line.strip_prefix("  ")).map(|line| line.split("  ").next().unwrap().split(' ').map(String::from).collect()));
            }
        }
        seen += 1;
    }
    assert!(seen > 40, "{seen}");
    let add = f.check(&["path", "add", "--help"], 0);
    for part in ["--append", "--move", "--dry-run", "<folder>"] {
        assert!(add.contains(part), "{add}");
    }
    // A word that is not ours keeps its --help.
    f.check(&["alias", "--shell", "bash", "wants-help", "--", "git", "diff", "--help"], 0);
    assert!(f.check(&["alias", "--list"], 0).contains("git diff --help"));
}
