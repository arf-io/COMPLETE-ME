//! The resolver and the spec reader, within the process.
use complete_me::forms::{history, next, Next};
use complete_me::model::{Command, Value};
use complete_me::{render, specs};

const KEYBOX: &str = include_str!("fixtures/specs/keybox.yaml");

fn keybox() -> Command {
    specs::parse(KEYBOX, "keybox").unwrap()
}
fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
}
fn at(line: &str, cur: &str) -> Next {
    next(&keybox(), &words(line), cur, true)
}
fn rows(line: &str, cur: &str) -> Vec<String> {
    at(line, cur).rows.into_iter().map(|(v, _)| v).collect()
}
fn wants(line: &str, cur: &str) -> Vec<String> {
    at(line, cur).wants.into_iter().map(|v| v.name).collect()
}

#[test]
fn actions_come_next_until_one_is_chosen() {
    let first = at("", "");
    assert_eq!(first.rows[0], ("-A".into(), "Add something".into()));
    let names: Vec<_> = first.rows.iter().map(|(v, _)| v.as_str()).collect();
    assert_eq!(names, ["-A", "-k", "-b", "-i", "-W", "-X", "-V", "-v", "-s", "--shape", "-t", "-o"]);
    assert!(first.paths.is_none() && first.wants.is_empty(), "no operand before the action");
}

#[test]
fn a_switch_of_another_action_is_refused() {
    assert_eq!(rows("-W", "-"), ["-v"]);
    assert_eq!(rows("-V", "-"), Vec::<String>::new());
    assert_eq!(rows("-A -b", "-"), ["-k", "-v"]);
    // Two actions fit no form: nothing is offered, files neither.
    assert_eq!(at("-W -A", ""), Next::default());
}

#[test]
fn operands_wait_for_the_needed_switches_and_stand_before_the_others() {
    assert!(wants("-A", "").is_empty());
    assert_eq!(wants("-W", ""), ["box"]);
    assert_eq!(rows("-W", ""), ["-v"]);
    // The tool reads no switch behind an operand.
    assert_eq!(rows("-W a.box", "-"), Vec::<String>::new());
    assert_eq!(rows("-A -b -k f a.box", ""), ["round", "square"]);
    assert_eq!(at("-A -b -k f a.box round", ""), Next::default());
    assert_eq!(at("-X one", "").paths, Some("files"));
    assert_eq!(at("-X one two", "").paths, Some("files"));
    assert_eq!(at("-V", ""), Next::default());
}

#[test]
fn one_letter_means_what_its_form_says() {
    assert_eq!(at("-A -b -k", "").paths, Some("files"));
    // As typed this is an entry of an owner; the key file would need -b.
    assert_eq!((wants("-A -k", ""), at("-A -k", "").paths), (vec!["owner".to_string()], None));
    assert_eq!(wants("-Abk", ""), Vec::<String>::new());
    assert_eq!(at("-Abk", "").paths, Some("files"));
    assert!(at("-A", "").rows.iter().any(|(v, d)| v == "-k" && d == "‹owner|key file›"));
    assert!(at("-A -b", "").rows.iter().any(|(v, d)| v == "-k" && d == "‹key file›"));
}

#[test]
fn attached_and_long_values() {
    let short = at("-A -k me", "-sro");
    assert_eq!((short.attached.as_str(), short.rows[0].0.as_str()), ("-s", "-sround"));
    assert_eq!(rows("-A -k me", "--shape="), ["--shape=round", "--shape=square"]);
    assert_eq!(rows("-A -k me --shape", "sq"), ["square"]);
    assert_eq!(at("-X", "-odir/").attached, "-o");
    assert_eq!(at("-X", "-odir/").paths, Some("dirs"));
    // Used up, repeated, unknown to every form, and behind --.
    assert!(!rows("-A -k me --shape=round", "-").contains(&"-s".to_string()));
    assert!(rows("-A -i x -t round", "-").contains(&"-t".to_string()));
    assert_eq!(wants("-W -z", ""), ["box"]);
    assert_eq!(wants("-W --", ""), ["box"]);
    assert!(rows("-W --", "").is_empty());
}

#[test]
fn switches_on_the_empty_word_are_a_setting() {
    let off = |line: &str| next(&keybox(), &words(line), "", false).rows.into_iter().map(|r| r.0).collect::<Vec<_>>();
    assert!(off("-W").is_empty());
    // Where nothing else can come next they stay, but only the needed ones.
    assert_eq!(off(""), ["-A", "-k", "-b", "-i", "-W", "-X", "-V"]);
}

#[test]
fn hints_name_a_value_and_never_invent_one() {
    let slot = at("-A -i", "");
    assert_eq!(slot.hint().unwrap(), "entry id");
    assert!(slot.rows.is_empty() && slot.paths.is_none());
    assert_eq!(at("-W", "").hint().unwrap(), "box: path of the box");
}

#[test]
fn history_is_read_by_meaning_not_by_letter() {
    let old: Vec<String> = ["keybox -A -b -k secret.key old.box", "keybox -A -k ann -v new.box", "other -A -k zed x", "keybox -A -k bob -s round a.box"]
        .iter().map(|s| s.to_string()).collect();
    let want = |name: &str| vec![Value { name: name.into(), ..Value::default() }];
    let get = |name: &str, cur: &str| history(&keybox(), &old, &want(name), cur).into_iter().map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(get("owner", ""), ["ann", "bob"]);
    assert_eq!(get("owner", "b"), ["bob"]);
    assert_eq!(get("box", ""), ["old.box", "new.box", "a.box"]);
    assert!(get("entry id", "").is_empty());
}

#[test]
fn subcommands_have_forms_of_their_own() {
    let tool = specs::parse(
        "tool: t\nvalues: {f: {kind: file}, n: {}}\nforms:\n  - {allows: [-q], operands: unknown}\ncommands:\n  put: {about: Store, aliases: [p], forms: [{needs: [-n n], operands: [f]}]}\n",
        "t",
    ).unwrap();
    let ask = |line: &str| next(&tool, &words(line), "", true);
    assert_eq!(ask("").rows[..2], [("put".to_string(), "Store".to_string()), ("p".to_string(), "Store".to_string())]);
    assert_eq!(ask("").paths, Some("files"), "unknown operands are not no operands");
    assert_eq!(ask("-q p").rows[0].0, "-n");
    assert_eq!(ask("put -n 1").paths, Some("files"));
    assert!(!tool.operands_known() && tool.subcommands["put"].operands_known());
    assert!(!Command::new("x").operands_known());
    assert!(tool.to_json().contains("\"operands\":\"unknown\""));
    serde_json::from_str::<serde_json::Value>(&tool.to_json()).unwrap();
}

#[test]
fn action_first_wants_the_action_alone_and_first() {
    let tool = specs::parse("tool: t\naction-first: true\nforms:\n  - {needs: [-M], allows: [-b], operands: []}\n  - {needs: [-V], operands: []}\n", "t").unwrap();
    let ask = |line: &str, cur: &str| next(&tool, &words(line), cur, true).rows.into_iter().map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(ask("", ""), ["-M", "-V"]);
    assert_eq!(ask("", "-"), ["-M", "-V"]);
    assert_eq!(ask("-M", ""), ["-b"]);
    assert!(ask("-b", "").is_empty() && ask("-Mb", "").is_empty());
}

#[test]
fn bad_specs_are_refused_with_the_place() {
    for (text, says) in [
        ("a: [", "not YAML"),
        ("tool: other\nforms: []", "expected \"t\""),
        ("tool: t", "no forms"),
        ("tool: t\nform: []", "unknown key \"form\""),
        ("tool: t\nforms: {}", "forms: expected a list"),
        ("tool: t\nforms:\n  - {needs: [-a nope]}", "forms: number 1: no value named \"nope\""),
        ("tool: t\nforms:\n  - {needs: [\"$(x)\"]}", "is not a switch"),
        ("tool: t\nforms:\n  - {needs: [\"-a;b\"]}", "is not a switch"),
        ("tool: t\nvalues: {v: {}}\nforms:\n  - {needs: [-a v v]}", "more than a switch"),
        ("tool: t\nvalues: {v: {kind: run}}\nforms: [{}]", "unknown kind \"run\""),
        ("tool: t\nvalues: {v: {live: \"rm -rf\"}}\nforms: [{}]", "no live list named"),
        ("tool: t\nvalues: {v: {kind: choice}}\nforms: [{}]", "go together"),
        ("tool: t\nvalues: {v: {kind: choice, choices: {\"a b\": x}}}\nforms: [{}]", "not a plain word"),
        ("tool: t\nswitches: {-z: x}\nforms:\n  - {needs: [-a]}", "no form has \"-z\""),
        ("tool: t\nforms:\n  - {needs: [-a], says: {-z: x}}", "does not have"),
        ("tool: t\nswitches-first: 3\nforms:\n  - {needs: [-a]}", "expected true or false"),
        ("tool: t\ncommands: {\"a;b\": {forms: [{}]}}", "not a plain word"),
    ] {
        let error = specs::parse(text, "t").expect_err(text);
        assert!(error.contains(says), "{text:?}: {error}");
    }
}

#[test]
fn files_for_the_shells_ask_the_resolver() {
    let tool = keybox();
    let fish = render::fish(&tool).unwrap();
    assert!(fish.starts_with("# Generated by complete-me") && fish.contains(render::FROM_SPEC));
    assert!(fish.contains("complete -c keybox -f -k -a '(__complete_me_next keybox)'"));
    let bash = render::bash(&tool).unwrap();
    assert!(!bash.contains("-o default") && bash.contains("complete -F _complete_me_keybox keybox"));
    assert!(render::zsh(&tool).unwrap().contains("compdef _complete_me_keybox keybox"));
    assert_eq!(tool.option("-k").unwrap().arg.as_deref(), Some("owner|key file"));
    assert!(tool.dump().contains("FORM\t\t-A -b -k <key file> [-v] <box> [<shape>]\tAdd a key\n"));
    // A model without forms is drawn as before.
    assert!(render::bash(&Command::new("plain")).unwrap().contains("complete -o bashdefault -o default"));
}

#[test]
fn every_built_in_spec_can_be_read() {
    for (name, origin, tool) in specs::all() {
        if origin == "built in" {
            assert!(tool.unwrap_or_else(|e| panic!("{name}: {e}")).operands_known(), "{name}");
        }
    }
}

/// The commands of `complete-me --help` and those of its spec are the same.
#[test]
fn the_spec_of_complete_me_has_every_command_of_its_help() {
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_complete-me")).arg("--help").output().unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    let mut told: Vec<&str> = vec![];
    for line in help.lines().filter(|l| l.starts_with("  ") && !l.starts_with("   ") && !l.starts_with("  -")) {
        // `alias / func` stands for two.
        let (names, _) = line.trim_start().split_once("  ").unwrap();
        let words: Vec<&str> = names.split_whitespace().collect();
        told.push(words[0]);
        if words.get(1) == Some(&"/") {
            told.push(words[2]);
        }
    }
    told.sort();
    told.dedup();
    let (_, _, tool) = specs::all().into_iter().find(|(name, _, _)| name == "complete-me").expect("no spec of its own");
    let mut known: Vec<String> = tool.unwrap().subcommands.keys().cloned().collect();
    known.sort();
    assert_eq!(known, told);
}

fn fido(tool: &str, line: &str, cur: &str) -> Next {
    let (_, _, spec) = specs::all().into_iter().find(|(name, _, _)| name == tool).unwrap();
    next(&spec.unwrap(), &words(line), cur, true)
}
fn token(line: &str) -> Vec<String> {
    fido("fido2-token", line, "-").rows.into_iter().map(|r| r.0).collect()
}

#[test]
fn fido2_token_offers_the_switches_of_the_chosen_action() {
    for (line, offered) in [
        ("-R", &["-d"][..]),
        ("-V", &[]),
        ("-L", &["-b", "-e", "-r", "-k", "-d"]),
        ("-I", &["-c", "-k", "-i", "-d", "-t"]),
        ("-I -c", &["-d"]),
        ("-D", &["-i", "-b", "-k", "-n", "-e", "-u", "-d"]),
        ("-D -i x", &["-b", "-n", "-e", "-d"]),
        ("-Db", &["-k", "-n", "-d", "-i"]),
        ("-G -t f", &["-d"]),
        ("-S -c -i x -k y", &["-n", "-p", "-d"]),
        ("-S -e -i x", &["-n", "-d"]),
        ("-S -l 6", &["-d"]),
    ] {
        assert_eq!(token(line), offered, "{line}");
    }
    let first = fido("fido2-token", "", "");
    for action in ["-L", "-I", "-S", "-C", "-G", "-D", "-R", "-V"] {
        assert!(first.rows.iter().any(|(v, d)| v == action && !d.is_empty()), "{action}");
    }
    assert!(first.live.is_empty(), "no device before the action");
    let wipe = &first.rows.iter().find(|r| r.0 == "-R").unwrap().1;
    assert!(wipe.contains("WIPES") && wipe.contains("does not ask"), "{wipe}");
}

#[test]
fn fido2_letters_mean_what_their_form_says() {
    let names = |line: &str| fido("fido2-token", line, "").wants.into_iter().map(|v| v.name).collect::<Vec<_>>();
    let paths = |line: &str| fido("fido2-token", line, "").paths;
    assert_eq!(paths("-S -b -k"), Some("files"));
    assert_eq!((names("-L -k"), paths("-L -k")), (vec!["relying party".to_string()], None));
    assert_eq!(names("-S -c -k"), ["user id"]);
    assert_eq!(names("-D -i"), ["credential id"]);
    assert_eq!(names("-D -e -i"), ["fingerprint id"]);
    assert_eq!(names("-S -i"), ["fingerprint id", "credential id"], "open until -e, -b or -c");
    assert_eq!(names("-S -e -i x -n"), ["fingerprint name"]);
    assert_eq!(names("-G -b -n"), ["relying party"]);
    assert_eq!(paths("-G -b -n site"), Some("files"), "the blob file before the device");
    assert_eq!(fido("fido2-token", "-G -b -n site out", "").live, ["fido2-devices"]);
}

// Without -e, 1.17.0 ignores -i and -n and goes on to set a PIN, whatever the synopsis says.
#[test]
fn a_fingerprint_is_never_renamed_without_e() {
    assert!(fido("fido2-token", "-S -i x -n y", "").live.is_empty());
    assert_eq!(fido("fido2-token", "-S -i x -n y", "").rows[0].0, "-e");
    assert_eq!(fido("fido2-token", "-S -e -i x -n y", "").live, ["fido2-devices"]);
}

#[test]
fn fido2_cred_and_assert_keep_making_and_checking_apart() {
    let rows = |tool: &str, line: &str, cur: &str| fido(tool, line, cur).rows.into_iter().map(|r| r.0).collect::<Vec<_>>();
    let types = ["es256", "es384", "rs256", "eddsa"];
    assert_eq!(rows("fido2-cred", "", ""), ["-M", "-V"]);
    assert_eq!(rows("fido2-assert", "", ""), ["-G", "-V"]);
    assert_eq!(rows("fido2-cred", "-V", "-"), ["-i", "-o", "-v", "-c", "-h", "-d"]);
    assert_eq!(rows("fido2-assert", "-V", "-"), ["-i", "-p", "-v", "-h", "-d"]);
    assert_eq!(rows("fido2-cred", "-V", "e"), ["es256", "es384", "eddsa"]);
    assert_eq!(rows("fido2-cred", "-M /dev/key", ""), types);
    assert_eq!(rows("fido2-assert", "-V key.pem", ""), types);
    assert_eq!(fido("fido2-assert", "-V", "").paths, Some("files"));
    assert!(rows("fido2-assert", "-G -t", "").contains(&"up=true".to_string()));
    assert!(!rows("fido2-cred", "-M -t", "").contains(&"up=true".to_string()));
    assert_eq!(fido("fido2-assert", "-G", "").live, ["fido2-devices"]);
    assert!(fido("fido2-assert", "-G /dev/key", "") == Next::default());
}
