//! Commands documented by an mdoc man page with verbs: each verb gets its own options, and
//! neither the rendered page nor `--help` puts them back on the top-level command.
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

const PAGE: &str = r#".Dd November 26, 2026
.Dt VERBTOOL 8
.Os
.Sh NAME
.Nm verbtool
.Nd back up and compare
.Sh SYNOPSIS
.Nm
.Ar verb
.Op Ar options
.Sh DESCRIPTION
.Bl -tag -width indent
.It Fl q
Be quiet.
.El
.Sh VERBS
.Bl -hang
.It Sy setdest Op Fl ap
.Ar arg
.br
Configure a destination.
.It Sy startbackup
.Op Fl b | -block
.Op Fl d | -destination Ar dest_id
.br
Begin a backup.
.Bl -hang -offset 4n -compact
.It Fl -block
Wait until the backup is finished.
.It Fl -destination
Back up to the destination with this ID.
.El
.It Sy compare Op Fl @acd
.Ar path1 path2
.br
Compare two backups.
.Bl -hang -compact
.It Fl a
Compare all metadata.
.It Fl D Ar depth
Limit the depth.
.El
.It Sy enable
Turn on automatic backups.
.El
.Sh SEE ALSO
.Xr tmutil 8
"#;

struct Fx {
    root: PathBuf,
}

impl Fx {
    fn new(tag: &str, program: Option<&str>) -> Fx {
        let root = std::env::temp_dir().join(format!("cm-mdoc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let man = root.join("share/man/man8");
        std::fs::create_dir_all(&man).unwrap();
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let root = root.canonicalize().unwrap();
        // The page gzip'd, as Linux distributions ship them, and a second name that is only a
        // `.so` redirect to it.
        std::fs::write(root.join("share/man/man8/verbtool.8"), PAGE).unwrap();
        assert!(Command::new("gzip").arg(root.join("share/man/man8/verbtool.8")).status().unwrap().success());
        std::fs::write(root.join("share/man/man8/verbalias.8"), ".so man8/verbtool.8\n").unwrap();
        // Symlinks: a copied macOS system binary is killed at launch.
        let inert = root.join("inert");
        let program = program.map(Path::new).unwrap_or_else(|| {
            // GNU true prints its own manual for --help. As a shebang interpreter
            // it receives the script path first and exits silently on both platforms.
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&inert, "#!/usr/bin/true\n").unwrap();
            std::fs::set_permissions(&inert, std::fs::Permissions::from_mode(0o755)).unwrap();
            &inert
        });
        symlink(program, root.join("bin/verbtool")).unwrap();
        symlink(program, root.join("bin/verbalias")).unwrap();
        Fx { root }
    }

    fn cmd(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_complete-me"))
            .args(args)
            .env("PATH", format!("{}:/usr/bin:/bin", self.root.join("bin").display()))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .output()
            .unwrap()
    }

    fn model(&self, name: &str) -> serde_json::Value {
        let out = self.cmd(&["show", "--json", name]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn flags(node: &serde_json::Value) -> Vec<String> {
    let mut out = vec![];
    for o in node["options"].as_array().unwrap() {
        for (key, dash) in [("shorts", "-"), ("longs", "--"), ("olds", "-")] {
            for f in o[key].as_array().unwrap() {
                out.push(format!("{dash}{}", f.as_str().unwrap()));
            }
        }
    }
    out
}

fn sub<'a>(model: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    model["subcommands"].get(name).unwrap_or_else(|| panic!("no {name}: {model}"))
}

fn has_man() -> bool {
    complete_me::util::which("man").is_some() && complete_me::util::which("gzip").is_some()
}

fn check(model: &serde_json::Value) {
    // (serde_json sorts the keys.)
    let names: Vec<&String> = model["subcommands"].as_object().unwrap().keys().collect();
    assert_eq!(names, vec!["compare", "enable", "setdest", "startbackup"], "{model}");
    assert_eq!(model["desc"], "back up and compare");
    let top = flags(model);
    for f in ["-a", "-p", "-b", "--block", "-d", "-D", "-@"] {
        assert!(!top.contains(&f.to_string()), "{f} is a verb's option, not the command's: {top:?}");
    }
    assert!(top.contains(&"-q".to_string()), "{top:?}");
    assert_eq!(flags(sub(model, "setdest")), vec!["-a", "-p"]);
    assert_eq!(flags(sub(model, "startbackup")), vec!["-b", "--block", "-d", "--destination"]);
    let compare = sub(model, "compare");
    assert_eq!(flags(compare), vec!["-a", "-D", "-@", "-c", "-d"]);
    assert_eq!(compare["options"][0]["desc"], "Compare all metadata");
    assert_eq!(compare["takes_files"], true);
    assert_eq!(sub(model, "enable")["takes_files"], false);
    assert!(flags(sub(model, "enable")).is_empty());
}

#[test]
fn verbs_in_an_mdoc_page_get_their_own_options() {
    if !has_man() {
        return;
    }
    let fx = Fx::new("plain", None);
    let model = fx.model("verbtool");
    check(&model);
    assert_eq!(model["sources"], serde_json::json!(["man"]));
    // The same page reached through a `.so` redirect.
    check(&fx.model("verbalias"));
    // `gen` writes completions that offer a verb's options only after that verb.
    let out = fx.cmd(&["gen", "--quiet", "verbtool"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let fish = std::fs::read_to_string(fx.root.join("cache/complete-me/fish/verbtool.fish")).unwrap();
    let line = fish.lines().find(|l| l.contains("-l 'block'")).expect(&fish);
    assert!(line.contains("startbackup"), "{line}");
}

/// tmutil's own --help lists every verb's flags in usage lines; the page keeps them apart.
#[test]
fn help_output_does_not_flatten_what_the_page_separates() {
    if !has_man() || !Path::new("/usr/bin/tmutil").exists() || complete_me::probe::sandbox().is_none() {
        return;
    }
    let fx = Fx::new("help", Some("/usr/bin/tmutil"));
    let model = fx.model("verbtool");
    check(&model);
    let sources = model["sources"].as_array().unwrap();
    assert!(sources.contains(&serde_json::json!("man")), "{model}");
}

/// Subcommands that `--help` lists (security's) are still asked `SUB --help`, as before the
/// page was read from its source; the page's own verbs keep the page's options.
#[test]
fn subcommands_known_from_help_are_still_probed() {
    if !has_man() || !Path::new("/usr/bin/security").exists() || complete_me::probe::sandbox().is_none() {
        return;
    }
    let fx = Fx::new("probe", Some("/usr/bin/security"));
    let model = fx.model("verbtool");
    let lk = flags(sub(&model, "list-keychains"));
    assert!(lk.contains(&"-d".to_string()) && lk.contains(&"-s".to_string()), "{lk:?}");
    assert_eq!(flags(sub(&model, "compare")), vec!["-a", "-D", "-@", "-c", "-d"]);
    assert!(flags(&model).contains(&"-q".to_string()));
}

#[test]
fn plain_list_command_signatures_own_their_nested_flags() {
    let page = r#".Dd December 5, 2026
.Sh NAME
.Nm settings
.Sh SYNOPSIS
.Nm
.Op Ar command
.Sh OPTIONS
.Bl -tag
.It Fl h
Show help.
.El
.Sh "SETTINGS COMMANDS"
.Bl -item
.It
.Nm list-items
.Op Fl d Ar user Ns | Ns Ar system
.Bl -item
.It
.Bl -tag
.It Fl d Ar user Ns | Ns Ar system
Choose a domain.
.El
.El
.It
.Nm show-item
.Op Fl h Ar level
.Op Fl Z
.Op Ar keychain
.Op Fl p Ar password
.Bl -item
.It
.Bl -tag
.It Fl h Ar level
Choose detail level.
.El
.El
.El
"#;
    let mut m = complete_me::mdoc::parse(page, "settings").unwrap();
    let flat = complete_me::parse::parse_help("Options:\n  -h LEVEL  Detail\n  -d DOMAIN  Domain\n", "settings", "man");
    complete_me::mdoc::add_missing(&mut m, flat);
    assert_eq!(m.options.len(), 1);
    assert_eq!(m.option("-h").unwrap().arg, None);
    assert_eq!(m.subcommands["list-items"].option("-d").unwrap().values.len(), 2);
    assert_eq!(m.subcommands["show-item"].option("-h").unwrap().arg.as_deref(), Some("level"));
    let show = &m.subcommands["show-item"];
    assert!(show.option("-d").is_none());
    assert!(show.option("-Z").unwrap().arg.is_none());
    assert!(!show.option("-p").unwrap().arg_optional);
}

#[cfg(target_os = "macos")]
#[test]
fn installed_apple_commands_expose_scoped_options_and_events() {
    // Not the quick way: that gives `man` one second, and a busy machine needs more.
    let model = complete_me::probe::gather("security", false).unwrap();
    assert!(model.option("-d").is_none());
    assert_eq!(model.option("-h").unwrap().arg, None);
    let domains = &model.subcommands["list-keychains"].option("-d").unwrap().values;
    assert!(domains.iter().any(|(v, _)| v == "system"));
    assert!(model.subcommands["find-certificate"].option("-c").is_some());

    let logger = complete_me::probe::gather("eslogger", false).unwrap();
    assert!(logger.option("--list-events").is_some());
    assert!(logger.option("--format").unwrap().arg.is_some());
    if let Some(select) = logger.option("--select") {
        assert_eq!(select.kind, "file");
    }
    let events = complete_me::live::candidates(&["/usr/bin/eslogger".into()], "ex");
    assert!(events.iter().any(|(v, _)| v == "exec"), "{events:?}");
}

#[test]
fn file_only_synopsis_generates_completions_while_an_operand_free_command_does_not() {
    if !has_man() { return; }
    let fx = Fx::new("file-operand", None);
    let man = fx.root.join("share/man/man8");
    for (name, argument, generated) in [("audioinfo", ".Ar audiofile", true), ("patchfiles", ".Ar oldfile newfile patchfile", true), ("profiletool", ".Ar profile", false), ("path2", "", false)] {
        std::fs::write(man.join(format!("{name}.8")), format!(".Dd December 5, 2026\n.Dt {} 8\n.Os\n.Sh NAME\n.Nm {name}\n.Nd Inspect input\n.Sh SYNOPSIS\n.Nm\n{argument}\n", name.to_uppercase())).unwrap();
        symlink(fx.root.join("inert"), fx.root.join("bin").join(name)).unwrap();
        let out = fx.cmd(&["gen", "--force", name]);
        assert_eq!(out.status.success(), generated, "{name}: {}", String::from_utf8_lossy(&out.stderr));
        for (shell, ext) in [("fish", ".fish"), ("bash", ""), ("zsh", ".zsh")] {
            assert_eq!(fx.root.join(format!("cache/complete-me/{shell}/{name}{ext}")).is_file(), generated);
        }
    }
}

#[test]
fn synopsis_only_single_dash_words_keep_their_spelling() {
    use complete_me::parse::parse_help;
    let text = "SYNOPSIS\n     devtool\n     devtool [-status] [-enable] [-disable] [-verbose]\n\nDESCRIPTION\n     Changes the policy.\n";
    let cmd = parse_help(text, "devtool", "man");
    assert_eq!(cmd.options.len(), 4);
    assert_eq!(cmd.option("-status").unwrap().olds, ["status"]);
    assert!(cmd.option("-s").is_none());

    let text = "SYNOPSIS\n     shorttool [-abc]\n\nOPTIONS\n     -a  All\n     -b  Brief\n     -c  Count\n";
    let cmd = parse_help(text, "shorttool", "man");
    assert!(cmd.option("-abc").is_none());
    assert_eq!(cmd.options.len(), 3);
}

#[test]
fn shell_dispatch_reads_saved_arguments_and_unindented_arms() {
    let src = r#"#!/bin/sh
ARGV="$@"
other=fixed
case $other in
noise) : ;;
esac
case "$ARGV" in
start|restart) : ;;
-status) : ;;
stop) case "$other" in
    hidden) : ;;
    esac ;;
*) : ;;
esac
"#;
    let cmd = complete_me::scriptscan::scan_shell(src, "servicectl");
    assert!(cmd.subcommands.contains_key("start") && cmd.subcommands.contains_key("restart"));
    assert!(!cmd.subcommands.contains_key("noise") && !cmd.subcommands.contains_key("hidden"));
    assert_eq!(cmd.option("-status").unwrap().olds, ["status"]);
}

#[test]
fn installed_man_receives_the_selected_temporary_directory() {
    use std::os::unix::fs::PermissionsExt;
    let fx = Fx::new("man-tmpdir", None);
    let scratch = fx.root.join("scratch");
    std::fs::create_dir(&scratch).unwrap();
    let man = fx.root.join("bin/man");
    std::fs::write(&man, "#!/bin/sh\n[ -d \"$TMPDIR\" ] && [ -f \"$TMPDIR/manual-marker\" ] || exit 1\nprintf 'OPTIONS\\n  --manual-flag  Documented flag\\n'\n").unwrap();
    std::fs::set_permissions(&man, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(scratch.join("manual-marker"), "").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_complete-me")).args(["show", "--quick", "--json", "verbtool"])
        .env("PATH", format!("{}:/usr/bin:/bin", fx.root.join("bin").display()))
        .env("TMPDIR", scratch).output().unwrap();
    assert!(out.status.success());
    let model: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(model["options"].as_array().unwrap().iter().any(|o| o["longs"][0] == "manual-flag"));
}

/// Tab waits for `man` for one second and no longer. Without --quick the same slow page is read, so a test
/// of what a page says must not ask the quick way: on a busy machine it would find no page at all.
#[test]
fn only_the_quick_way_gives_up_on_a_slow_man() {
    use std::os::unix::fs::PermissionsExt;
    let fx = Fx::new("slow-man", None);
    let man = fx.root.join("bin/man");
    std::fs::write(&man, "#!/bin/sh\nsleep 1.5\nprintf 'OPTIONS\\n  --manual-flag  Documented flag\\n'\n").unwrap();
    std::fs::set_permissions(&man, std::fs::Permissions::from_mode(0o755)).unwrap();
    let quick = fx.cmd(&["show", "--quick", "--json", "verbtool"]);
    assert!(!String::from_utf8_lossy(&quick.stdout).contains("manual-flag"), "{quick:?}");
    assert_eq!(flags(&fx.model("verbtool")), ["--manual-flag"]);
}

#[cfg(target_os = "macos")]
#[test]
fn apple_synopses_and_service_scripts_generate_without_running_the_programs() {
    for (name, path, flags, verbs) in [
        ("DevToolsSecurity", "/usr/sbin/DevToolsSecurity", &["-status", "-enable"][..], &[][..]),
        ("apachectl", "/usr/sbin/apachectl", &[][..], &["start", "configtest"][..]),
    ] {
        let model = complete_me::probe::gather_at(name, Path::new(path), false, false).unwrap_or_else(|| panic!("{name}: nothing found"));
        for flag in flags {
            assert!(model.option(flag).is_some(), "{name} {flag}");
        }
        for verb in verbs {
            assert!(model.subcommands.contains_key(*verb), "{name} {verb}");
        }
    }
}
