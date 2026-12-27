//! Tab after a space in real shells, for tools whose forms are known.
use complete_me::util::{fq, which};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Home {
    tmp: PathBuf,
}

impl Home {
    fn new(tag: &str) -> Home {
        // Tests run side by side in one process, and two of them may use the same tag.
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!("cm-forms-{tag}-{}-{count}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        for dir in ["bin", "work/folder", "config/complete-me/specs", "data/fish"] {
            std::fs::create_dir_all(tmp.join(dir)).unwrap();
        }
        std::fs::write(tmp.join("work/some file.key"), "").unwrap();
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_complete-me"), tmp.join("bin/complete-me")).unwrap();
        let home = Home { tmp };
        // A stand-in that writes down every call.
        home.program("keybox", "echo \"usage: keybox --wrong\"");
        home.spec("keybox", include_str!("fixtures/specs/keybox.yaml"));
        home
    }
    fn program(&self, name: &str, body: &str) {
        let path = self.tmp.join("bin").join(name);
        std::fs::write(&path, format!("#!/bin/sh\necho \"{name} $*\" >>'{}'\n{body}\n", self.tmp.join("calls").display())).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn spec(&self, name: &str, text: &str) {
        std::fs::write(self.tmp.join(format!("config/complete-me/specs/{name}.yaml")), text).unwrap();
    }
    fn history(&self, lines: &[&str]) {
        std::fs::write(self.tmp.join("histfile"), lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let fish: String = lines.iter().map(|l| format!("- cmd: {l}\n  when: 1790000000\n")).collect();
        std::fs::write(self.tmp.join("data/fish/fish_history"), fish).unwrap();
    }
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.tmp.join("calls")).unwrap_or_default().lines().map(String::from).collect()
    }
    fn cmd(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        let utf8 = if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" };
        c.current_dir(self.tmp.join("work"))
            .env("PATH", format!("{}:{}", self.tmp.join("bin").display(), std::env::var("PATH").unwrap()))
            .env("HOME", &self.tmp)
            .env("XDG_CACHE_HOME", self.tmp.join("cache"))
            .env("XDG_CONFIG_HOME", self.tmp.join("config"))
            .env("XDG_DATA_HOME", self.tmp.join("data"))
            .env("HISTFILE", self.tmp.join("histfile"))
            .env("COMPLETE_ME_CLIPBOARD", "")
            .env("COMPLETE_ME_NO_PREGEN", "1")
            .env("CM_NO_BASH_COMPLETION", "1")
            .env("complete_me_force", "1")
            .env("LC_ALL", utf8).env("LANG", utf8);
        c
    }
    fn me(&self, args: &[&str]) -> Output {
        self.cmd("complete-me").args(args).output().unwrap()
    }
    /// What SHELL offers on LINE, from the cache as it is: the first Tab generates.
    fn tab(&self, shell: &str, line: &str, setup: &dyn Fn(&mut Command)) -> Vec<String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let runtime = root.join(format!("shell/{shell}/complete_me.{shell}"));
        let tool = line.split(' ').next().unwrap();
        let mut c = self.cmd(shell);
        match shell {
            // What the Tab key does: generate on a miss, load, complete.
            "fish" => c.args(["--no-config", "-c", &format!(
                "set -g fish_history fish; source {}; if __complete_me_wants {tool}; complete-me gen --quick --quiet -- {tool}; end; test -e $__complete_me_gen/{tool}.fish; and source $__complete_me_gen/{tool}.fish; complete -C {}",
                fq(runtime.to_str().unwrap()), fq(line))]),
            "bash" => c.args(["--norc", "--noprofile"]).arg(root.join("tests/harness/bash_capture.bash")).arg(&runtime).arg(line),
            _ => c.arg("-f").arg(root.join("tests/harness/zsh_capture.zsh")).arg(&runtime).arg(line),
        };
        setup(&mut c);
        let out = c.output().unwrap();
        // Bash without a terminal says this about any key binding.
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        let said: Vec<_> = said.lines().filter(|l| !l.ends_with("bind: warning: line editing not enabled")).collect();
        assert!(said.is_empty(), "{shell}: {line:?}: {said:?}");
        String::from_utf8_lossy(&out.stdout).lines().filter(|l| !l.is_empty())
            .map(|l| if shell == "zsh" { l.split_once('\t').map_or(l, |(_, w)| w) } else { l.split('\t').next().unwrap() }.to_string())
            .collect()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

fn shells() -> impl Iterator<Item = &'static str> {
    ["fish", "bash", "zsh"].into_iter().filter(|shell| {
        let there = which(shell).is_some();
        assert!(there || std::env::var_os("COMPLETE_ME_REQUIRE_TEST_TOOLS").is_none(), "{shell} is missing");
        there
    })
}

#[test]
fn two_homes_with_one_tag_do_not_share_a_folder() {
    let first = Home::new("same");
    let second = Home::new("same");
    first.history(&["keybox -A"]);
    assert!(!second.tmp.join("histfile").exists());
    drop(second);
    assert!(first.tmp.join("histfile").exists());
}

#[test]
fn tab_after_a_space_offers_what_comes_next() {
    for shell in shells() {
        let home = Home::new(shell);
        home.history(&["keybox -A -b -k wrong.key -v z.box", "keybox -A -k ann old.box"]);
        let tab = |line: &str| home.tab(shell, line, &|_| {});
        assert_eq!(tab("keybox ")[..5], ["-A", "-k", "-b", "-i", "-W"], "{shell}");
        // The operand first (from history), then the switch.
        let mut next = tab("keybox -W ");
        assert_eq!(next.pop().unwrap(), "-v", "{shell}");
        next.sort();
        assert_eq!(next, ["old.box", "z.box"], "{shell}");
        assert_eq!(tab("keybox -W -"), ["-v"], "{shell}");
        assert_eq!(tab("keybox -A -k me --shape "), ["round", "square"], "{shell}");
        // A named value without history: no file name, nothing invented.
        assert!(tab("keybox -A -i ").is_empty(), "{shell}");
        // Files only where a file belongs, folders only where a folder does.
        let files = tab("keybox -A -b -k ");
        assert!(files.iter().any(|f| f.contains("some") && f.contains("file.key")), "{shell}: {files:?}");
        assert!(!files.iter().any(|f| f.starts_with('-') || f == "wrong.key"), "{shell}: {files:?}");
        let dirs = tab("keybox -X -o ");
        assert!(dirs.iter().any(|d| d.trim_end_matches('/') == "folder"), "{shell}: {dirs:?}");
        assert!(!dirs.iter().any(|d| d.contains("file.key")), "{shell}: {dirs:?}");
        // The setting.
        let off = home.tab(shell, "keybox -W ", &|c| { c.env("COMPLETE_ME_NO_SWITCHES_ON_SPACE", "1"); });
        assert!(off.contains(&"old.box".to_string()) && !off.contains(&"-v".to_string()), "{shell}: {off:?}");
        assert_eq!(home.calls(), Vec::<String>::new(), "{shell}: a tool with a spec is never started");
    }
}

// Readline only lists on the second Tab (COMP_TYPE 63), so the lines can stand beside the words.
#[test]
fn bash_says_more_on_the_second_tab() {
    if which("bash").is_none() {
        return;
    }
    let home = Home::new("second");
    let second = |line: &str| home.tab("bash", line, &|c| { c.env("COMP_TYPE", "63"); });
    assert_eq!(second("keybox -A -i "), ["<entry id>", " "]);
    assert!(second("keybox ").contains(&"-W              -- Wipe the box".to_string()));
    let first = |kind: &'static str| home.tab("bash", "keybox -W ", &move |c| { c.env("COMP_TYPE", kind); });
    assert_eq!(first("9"), ["<box: path of the box>", "-v"], "two words without a common start insert nothing");
    assert_eq!(first("37"), ["-v"], "menu-complete would insert the name");
    assert!(home.tab("bash", "keybox ", &|_| {}).contains(&"-W".to_string()), "the first Tab inserts plain words");
}

#[test]
fn a_bad_spec_is_named_and_breaks_no_tab() {
    let home = Home::new("bad");
    home.spec("keybox", "tool: keybox\nforms:\n  - {needs: [-A nothing]}\n");
    home.program("keybox", "printf 'usage: keybox [options]\\n\\nOptions:\\n  --from-help  read from the help\\n'");
    for args in [&["specs"][..], &["show", "keybox"], &["gen", "keybox"]] {
        let out = home.me(args);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.contains("not used") && err.contains("keybox.yaml") && err.contains("no value named \"nothing\""), "{args:?}: {err}");
    }
    assert_eq!(home.me(&["specs"]).status.code(), Some(1));
    for shell in shells() {
        home.tab(shell, "keybox ", &|_| {}); // asserts that nothing is printed to the terminal
    }
}

#[test]
fn a_new_spec_replaces_what_was_generated_before_it() {
    let home = Home::new("stale");
    let spec = home.tmp.join("config/complete-me/specs/keybox.yaml");
    std::fs::remove_file(&spec).unwrap();
    let man = home.tmp.join("cache/complete-me");
    for (file, text) in [("fish/keybox.fish", format!("# Generated by complete-me {} from: help.\n", complete_me::VERSION)), ("bash/keybox", "old".into()), ("zsh/keybox.zsh", "old".into()), ("json/keybox.json", "{}".into())] {
        std::fs::create_dir_all(man.join(file).parent().unwrap()).unwrap();
        std::fs::write(man.join(file), text).unwrap();
    }
    home.spec("keybox", include_str!("fixtures/specs/keybox.yaml"));
    assert!(home.me(&["gen", "keybox"]).status.success());
    assert!(std::fs::read_to_string(man.join("fish/keybox.fish")).unwrap().contains("__complete_me_next keybox"));
}

#[test]
fn the_coverage_table_tells_unknown_from_none() {
    let home = Home::new("coverage");
    home.spec("loose", "tool: loose\nforms:\n  - {needs: [-a], operands: unknown}\n");
    let out = home.me(&["live", "--coverage"]);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("keybox\t6 forms, yours\toperands known"), "{text}");
    assert!(text.contains("loose\t1 forms, yours\toperands unknown"), "{text}");
    let json: serde_json::Value = serde_json::from_slice(&home.me(&["live", "--coverage", "--json", "keybox"]).stdout).unwrap();
    assert_eq!(json["forms"][0]["operands"], "known");
}

/// The three tools as stand-ins. What the real one would print for two keys that do not exist.
fn fido(tag: &str) -> Home {
    let home = Home::new(tag);
    for tool in ["fido2-token", "fido2-cred", "fido2-assert"] {
        home.program(tool, "echo 'ioreg://4242: vendor=0x1111, product=0x2222 (Example Corp Blue Key)'\necho '/dev/my key: vendor=0x3333, product=0x4444 (Sample Red Key)'");
    }
    home
}

#[test]
fn fido2_tabs_after_a_space_and_only_the_plain_list_is_ever_run() {
    for shell in shells() {
        // The cache is empty: the first Tab also generates.
        let home = fido(shell);
        home.history(&["fido2-token -D -e -i FINGER= ioreg://1", "fido2-token -D -i PASSKEY= ioreg://1", "fido2-token -L -k example.com ioreg://1"]);
        let tab = |line: &str| home.tab(shell, line, &|_| {});
        let has = |line: &str, word: &str| tab(line).iter().any(|w| w.replace('\\', "") == word);
        let first = tab("fido2-token ");
        for action in ["-L", "-I", "-S", "-C", "-G", "-D", "-R", "-V"] {
            assert!(first.contains(&action.to_string()), "{shell}: {first:?}");
        }
        assert!(home.calls().is_empty(), "{shell}: {:?}", home.calls());
        let change: Vec<String> = tab("fido2-token -C ").iter().map(|w| w.replace('\\', "")).collect();
        assert_eq!(change, ["ioreg://4242", "/dev/my key", "-d"], "{shell}");
        assert_eq!(tab("fido2-token -D -i "), ["PASSKEY="], "{shell}");
        assert_eq!(tab("fido2-token -D -e -i "), ["FINGER="], "{shell}");
        assert_eq!(tab("fido2-token -L -k "), ["example.com"], "{shell}");
        assert!(!has("fido2-token -R -", "-b"), "{shell}");
        assert!(has("fido2-cred ", "-M") && has("fido2-cred -M ", "ioreg://4242") && has("fido2-cred -V ", "es256"), "{shell}");
        assert!(has("fido2-assert ", "-G") && has("fido2-assert -G ", "/dev/my key"), "{shell}");
        let files = tab("fido2-assert -V ");
        assert!(files.iter().any(|f| f.contains("file.key")) && !files.iter().any(|f| f.contains("ioreg")), "{shell}: {files:?}");
        for line in ["fido2-token -L ", "fido2-token -L -b ", "fido2-token -L -r -", "fido2-token -S -b -n x -i ", "fido2-token -I -k a -i ", "fido2-cred -M -t ", "fido2-token -R "] {
            tab(line);
        }
        let calls = home.calls();
        assert!(!calls.is_empty() && calls.iter().all(|call| call == "fido2-token -L"), "{shell}: {calls:?}");
    }
}

#[test]
fn fido2_reading_and_generating_run_nothing_else_either() {
    let home = fido("generate");
    for tool in ["fido2-token", "fido2-cred", "fido2-assert"] {
        for args in [&["gen", "--force", tool][..], &["show", tool], &["show", "--json", tool], &["explain", "--", tool, "-V"]] {
            assert!(home.me(args).status.success(), "{args:?}");
        }
    }
    assert_eq!(home.calls(), Vec::<String>::new());
    let out = home.me(&["live", "--explain", "--json", "--line", "sudo fido2-cred -M "]);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((report["status"].as_str(), report["matches"].as_u64()), (Some("matches"), Some(2)));
    assert_eq!(home.calls(), ["fido2-token -L"]);
}

#[test]
fn a_path_with_a_colon_goes_on_where_bash_cut_the_word() {
    if which("bash").is_none() {
        return;
    }
    let home = fido("colon");
    let mut c = home.cmd("bash");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    c.args(["--norc", "--noprofile"]).arg(root.join("tests/harness/bash_capture.bash")).arg(root.join("shell/bash/complete_me.bash"))
        .args(["fido2-token -C ioreg:", "fido2-token", "-C", "ioreg", ":"]);
    assert_eq!(String::from_utf8_lossy(&c.output().unwrap().stdout).trim(), "//4242");
}

#[test]
fn a_slow_key_does_not_hold_up_the_tab() {
    let home = fido("slow");
    home.program("fido2-token", "exec sleep 5");
    let start = std::time::Instant::now();
    let out = home.me(&["live", "--line", "fido2-token -C "]);
    assert!(out.stdout.is_empty() && start.elapsed() < std::time::Duration::from_secs(3));
}

/// complete-me had completions for everybody's commands and none for its own.
#[test]
fn complete_me_completes_its_own_commands() {
    for shell in shells() {
        let home = Home::new(&format!("own-{shell}"));
        std::fs::create_dir_all(home.tmp.join("cache/complete-me/fish")).unwrap();
        std::fs::write(home.tmp.join("cache/complete-me/fish/keybox.fish"), "").unwrap();
        let tab = |line: &str| home.tab(shell, line, &|_| {});
        let bulk = tab("complete-me gen --");
        for flag in ["--all-on-path", "--all-executables", "--refresh", "--force"] {
            assert!(bulk.iter().any(|w| w == flag), "{shell}: {flag}: {bulk:?}");
        }
        assert_eq!(tab("complete-me gen --all-on-path --li"), ["--list", "--limit"], "{shell}");
        assert_eq!(tab("complete-me gen --all-on-path --refr"), [""; 0], "{shell}: one or the other");
        // Command names where one belongs, and only the generated ones to forget.
        assert_eq!(tab("complete-me gen keyb"), ["keybox"], "{shell}");
        // zsh generates for complete-me itself at its first Tab, so that one may be there too.
        let made: Vec<_> = tab("complete-me forget ").into_iter().filter(|w| w != "complete-me").collect();
        assert_eq!(made, ["keybox"], "{shell}");
        assert_eq!(tab("complete-me doctor --shell z"), ["zsh"], "{shell}");
        assert!(tab("complete-me sn").contains(&"snippets".to_string()), "{shell}");
        assert!(home.calls().is_empty(), "{shell}: {:?}", home.calls());
    }
}

/// These were completed by providers before complete-me had a spec, and still are.
#[test]
fn commands_with_a_provider_keep_it() {
    let home = Home::new("providers");
    std::fs::create_dir_all(home.tmp.join("work/.complete-me")).unwrap();
    std::fs::write(home.tmp.join("work/.complete-me/recipes.json"), r#"{"logs": ["printf", "%s", "{message}"]}"#).unwrap();
    std::fs::create_dir_all(home.tmp.join("config/complete-me")).unwrap();
    std::fs::write(home.tmp.join("config/complete-me/proxmox-hosts"), "alpha-node\n").unwrap();
    for shell in shells() {
        let tab = |line: &str| home.tab(shell, line, &|_| {});
        assert!(tab("complete-me recipe ex").iter().any(|w| w.trim() == "expand"), "{shell}: {:?}", tab("complete-me recipe ex"));
        assert!(tab("complete-me recipe show lo").iter().any(|w| w.trim() == "logs"), "{shell}: {:?}", tab("complete-me recipe show lo"));
        assert!(tab("complete-me proxmox alp").iter().any(|w| w.trim() == "alpha-node"), "{shell}: {:?}", tab("complete-me proxmox alp"));
        assert!(tab("complete-me cloud la").iter().any(|w| w.trim() == "lambda"), "{shell}: {:?}", tab("complete-me cloud la"));
    }
}

/// `complete-me alias` promises an alias that keeps its completions. zsh took the alias for the tool.
#[test]
fn an_alias_completes_like_what_it_stands_for() {
    for shell in shells().filter(|shell| *shell != "fish") {   // fish has it from --wraps, see the shortcuts below
        let home = Home::new(&format!("alias-{shell}"));
        let make = |name: &str, body: &[&str]| assert!(home.me(&[&["alias", "--shell", shell, name], body].concat()).status.success());
        make("kb", &["keybox"]);
        make("open-kb", &["keybox", "-A", "-k", "me"]);
        make("skb", &["sudo", "keybox"]);
        make("kbb", &["kb"]);
        let tab = |line: &str| home.tab(shell, line, &|_| {});
        for (short, long) in [("kb ", "keybox "), ("kb -W -", "keybox -W -"), ("open-kb --shape ", "keybox -A -k me --shape "),
            ("skb -W -", "sudo keybox -W -"), ("kbb -W -", "keybox -W -"), ("true; kb -W -", "true; keybox -W -")] {
            // bash_capture.bash takes the first word for the command.
            if shell == "bash" && short.starts_with("true") { continue; }
            let expected = tab(long);
            assert!(!expected.is_empty(), "{shell}: {long:?}");
            assert_eq!(tab(short), expected, "{shell}: {short:?}");
        }
        assert!(home.calls().iter().all(|call| !call.starts_with("keybox -")), "{shell}: {:?}", home.calls());
    }
}

/// An alias may have the name of what it stands for. Bash called itself without an end.
#[test]
fn an_alias_named_like_its_command_ends() {
    for shell in shells().filter(|shell| *shell != "fish") {
        let home = Home::new(&format!("self-{shell}"));
        assert!(home.me(&["alias", "--shell", shell, "keybox", "keybox", "-A"]).status.success());
        assert_eq!(home.tab(shell, "keybox -k me --shape ", &|c| { c.env("FUNCNEST", "60"); }), ["round", "square"], "{shell}");
    }
}

/// zsh users have aliases of their own, and files that an older complete-me wrote.
#[test]
fn zsh_knows_plain_aliases_and_those_of_an_older_file() {
    if !shells().any(|shell| shell == "zsh") { return; }
    let home = Home::new("older");
    std::fs::write(home.tmp.join("config/complete-me/aliases.zsh"), "# Created by complete-me: aliases and functions. Sourced from your rc file.\n\
        open-kb() { keybox -A -k me \"$@\"; }  # cm:open-kb\ncompdef open-kb=keybox 2>/dev/null  # cm:open-kb\n\
        alias plain='keybox -A' two='plain -k me' piped='true | keybox'\n").unwrap();
    let tab = |line: &str| home.tab("zsh", line, &|_| {});
    assert_eq!(tab("open-kb --shape "), ["round", "square"]);
    assert_eq!(tab("two --shape "), ["round", "square"]);
    // More than one command: nothing is made up for it, and nothing hangs.
    assert!(!tab("piped -W ").contains(&"-v".to_string()));
}

#[test]
fn the_shortcuts_complete_like_the_long_form() {
    for shell in shells() {
        let home = Home::new(&format!("short-{shell}"));
        let tab = |line: &str| home.tab(shell, line, &|_| {});
        for (short, long) in [("cm-gen --all", "complete-me gen --all"), ("cm-doctor --shell z", "complete-me doctor --shell z"),
            ("cm-env u", "complete-me env u"), ("path-why keyb", "complete-me path why keyb")] {
            let expected = tab(long);
            assert!(!expected.is_empty(), "{shell}: {long:?}");
            assert_eq!(tab(short), expected, "{shell}: {short:?}");
        }
    }
}

#[test]
fn coverage_answers_for_every_tool_it_offers() {
    let home = Home::new("providers-named");
    let json = |tool: &str| -> serde_json::Value {
        let out = home.me(&["live", "--coverage", "--json", tool]);
        assert!(out.status.success(), "{tool}: {}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert_eq!(json("tmux")["slots"][0]["tool"], "tmux");
    assert_eq!(json("qm")["slots"][0]["tool"], "proxmox");
    assert_eq!(json("codex")["slots"][0]["tool"], "agents");
    let unknown = home.me(&["live", "--coverage", "keybox-2"]);
    assert_eq!(unknown.status.code(), Some(2));
    let told = String::from_utf8(unknown.stderr).unwrap();
    let names: Vec<&str> = told.lines().last().unwrap().split(' ').skip(1).collect();
    assert!(names.len() > 40, "{names:?}");
    for name in names {
        assert_ne!(json(name)["slots"], serde_json::json!([]), "{name}");
    }
    for shell in shells() {
        assert_eq!(home.tab(shell, "complete-me live --coverage journ", &|_| {}), ["journalctl"], "{shell}");
    }
}
