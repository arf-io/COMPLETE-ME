//! The help sandbox: what a probed program can and cannot do.
use complete_me::probe::{self, Sandbox};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("cm-sandbox-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn sh(script: &str) -> Vec<String> {
    vec!["/bin/sh".into(), "-c".into(), script.into()]
}

fn exe(path: &Path, body: &[u8]) {
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn seatbelt_profile_quotes_the_temp_path() {
    let p = probe::seatbelt_profile(Path::new("/tmp/a \"b\"\\c"));
    assert!(p.contains(r#"(subpath "/tmp/a \"b\"\\c")"#), "{p}");
    for rule in ["(deny network*)", "(deny file-write*)", "(deny mach-lookup)", "(deny signal)", "(deny appleevent-send)"] {
        assert!(p.contains(rule), "{rule}");
    }
}

#[test]
fn macos_uses_seatbelt_unless_turned_off() {
    if !cfg!(target_os = "macos") || complete_me::util::which("bwrap").is_some() {
        return;
    }
    assert!(matches!(probe::sandbox(), Some(Sandbox::Seatbelt(_))));
}

#[test]
fn sandboxed_programs_cannot_write_reach_the_network_or_signal() {
    if probe::sandbox().is_none() {
        return;
    }
    let d = tmp("confine");

    // Writes outside the private temp dir fail; inside it they work.
    let target = d.join("written");
    // Control: the same command outside the sandbox does write.
    let control = d.join("control");
    std::process::Command::new("/bin/sh").args(["-c", &format!("echo x > '{}'", control.display())]).status().unwrap();
    assert!(control.exists());
    probe::run_sandboxed(&sh(&format!("echo x > '{}'", target.display())), 5.0).unwrap();
    assert!(!target.exists(), "a sandboxed program wrote outside its temp dir");
    let out = probe::run_sandboxed(&sh(r#"echo ok > "$TMPDIR/cm-probe" && cat "$TMPDIR/cm-probe""#), 5.0).unwrap();
    assert!(out.contains("ok"), "{out}");

    // No TCP connection reaches a local listener.
    let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    tcp.set_nonblocking(true).unwrap();
    let port = tcp.local_addr().unwrap().port();
    // Control: unconfined, the probe does connect.
    let _ = std::process::Command::new("/usr/bin/curl").args(["-s", "-m", "2", &format!("http://127.0.0.1:{port}/")]).spawn().map(|mut c| {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let _ = c.kill();
        let _ = c.wait();
    });
    let accepted = tcp.accept();
    assert!(accepted.is_ok(), "control connection did not arrive");
    drop(accepted);
    probe::run_sandboxed(&sh(&format!("exec 3<>/dev/tcp/127.0.0.1/{port} 2>/dev/null; /usr/bin/curl -s -m 2 http://127.0.0.1:{port}/ ; true")), 6.0).unwrap();
    assert!(tcp.accept().is_err(), "a sandboxed program connected over TCP");

    // No Unix socket either (agents, docker.sock, tmux).
    let sock_path = d.join("s.sock");
    let unix = std::os::unix::net::UnixListener::bind(&sock_path).unwrap();
    unix.set_nonblocking(true).unwrap();
    probe::run_sandboxed(&["/usr/bin/nc".into(), "-U".into(), sock_path.display().to_string()], 3.0).unwrap();
    assert!(unix.accept().is_err(), "a sandboxed program connected to a Unix socket");

    // Other processes cannot be signalled.
    let mut victim = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
    probe::run_sandboxed(&["/bin/kill".into(), victim.id().to_string()], 5.0).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let alive = victim.try_wait().unwrap().is_none();
    let _ = victim.kill();
    let _ = victim.wait();
    assert!(alive, "a sandboxed program killed another process");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn help_probes_run_binaries_but_never_scripts_or_denied_names() {
    let d = tmp("guard");
    // A binary runs (echo prints its argument).
    // (A symlink: a copied macOS system binary is killed at launch.)
    let echo = d.join("echoer");
    std::os::unix::fs::symlink("/bin/echo", &echo).unwrap();
    assert!(probe::help_text(&[echo.display().to_string()], 5.0).contains("--help"));

    // A script is read by scriptscan, never run, unless bubblewrap is there.
    let marker = d.join("ran");
    let script = d.join("script");
    exe(&script, format!("#!/bin/sh\ntouch '{}'\necho usage: script\n", marker.display()).as_bytes());
    let out = probe::help_text(&[script.display().to_string()], 5.0);
    assert!(!marker.exists(), "the script was executed: {out}");

    // A deny-listed name is not run, whatever its contents.
    if !matches!(probe::sandbox(), Some(Sandbox::Bwrap(_))) {
        let denied = d.join("pbcopy");
        std::os::unix::fs::symlink("/bin/echo", &denied).unwrap();
        assert_eq!(probe::help_text(&[denied.display().to_string()], 5.0), "");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn help_sub_is_recognised_in_top_level_help() {
    for text in [
        "Usage: launchctl <subcommand> ... | help [subcommand]",
        "  help <command>   show help for a command",
        "Type 'tool help <topic>' for more",
        "security help verb",
    ] {
        assert!(probe::advertises_help_sub(text), "{text}");
    }
    for text in ["usage: ls [-l]", "  -h, --help  show this help and exit"] {
        assert!(!probe::advertises_help_sub(text), "{text}");
    }
}

/// launchctl's subcommands ignore --help; `launchctl help SUB` describes them.
#[test]
fn help_sub_probing_reaches_subcommand_options() {
    if !cfg!(target_os = "macos") || probe::sandbox().is_none() || complete_me::util::which("launchctl").is_none() {
        return;
    }
    let model = probe::gather("launchctl", false).expect("launchctl model");
    let kickstart = model.subcommands.get("kickstart").expect("kickstart");
    let flags: Vec<String> = kickstart.options.iter().flat_map(|o| o.flags()).collect();
    assert!(flags.contains(&"-k".to_string()) && flags.contains(&"-p".to_string()), "{flags:?}");
}

#[test]
fn gather_at_without_running_uses_only_static_sources() {
    let d = tmp("static");
    let prog = d.join("envy");
    std::os::unix::fs::symlink("/usr/bin/env", &prog).unwrap();
    // Run (sandboxed or deny-list checked): the binary's usage gives options.
    assert!(probe::gather_at("envy", &prog, false, true).is_some_and(|m| !m.options.is_empty()));
    // Not run: no man page and not a script, so nothing.
    assert!(probe::gather_at("envy", &prog, false, false).is_none());
    // A script is read without running it.
    let script = d.join("tool");
    exe(&script, b"#!/bin/sh\nwhile getopts 'xy:' o; do :; done\n");
    let model = probe::gather_at("tool", &script, false, false).expect("script model");
    assert!(model.options.iter().any(|o| o.flags().contains(&"-y".to_string())));
    assert!(probe::gather_at("bad/name", &script, false, false).is_none());
    let _ = std::fs::remove_dir_all(&d);
}
