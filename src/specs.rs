//! Forms from spec files: YAML data that says how a tool may be called. No spec can run anything.
//!
//! Specs of public tools are built in; `complete-me/specs/TOOL.yaml` below the user's
//! configuration folder adds more, or replaces a built-in one. docs/completion.md has the format.
use crate::model::{Command, Form, Opt, Operand, Switch, Value};
use crate::render::{clean_desc, token_ok};
use crate::util::config_home;
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use yaml_rust2::{Yaml, YamlLoader};

const BUILT_IN: &[(&str, &str)] = &[
    ("complete-me", include_str!("../specs/complete-me.yaml")),
    ("fido2-token", include_str!("../specs/fido2-token.yaml")),
    ("fido2-cred", include_str!("../specs/fido2-cred.yaml")),
    ("fido2-assert", include_str!("../specs/fido2-assert.yaml")),
];
const KINDS: &[&str] = &["file", "dir", "choice", "number", "text"];
const MAX_BYTES: u64 = 256 * 1024;

type Entries<'a> = Vec<(String, &'a Yaml)>;

pub fn folder() -> PathBuf {
    config_home().join("complete-me/specs")
}

/// The user's own spec for NAME: None when there is none, an error when it cannot be used.
pub fn local(name: &str) -> Option<Result<Command, String>> {
    if !crate::probe::safe_name(name) {
        return None;
    }
    let path = folder().join(format!("{name}.yaml"));
    std::fs::symlink_metadata(&path).ok()?;
    let mut text = String::new();
    let read = crate::util::open_regular(&path).and_then(|f| f.take(MAX_BYTES + 1).read_to_string(&mut text));
    Some(match read {
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(n) if n as u64 > MAX_BYTES => Err(format!("{}: larger than {} KB", path.display(), MAX_BYTES / 1024)),
        Ok(_) => parse(&text, name).map_err(|e| format!("{}: {e}", path.display())),
    })
}

/// The forms of NAME, if any are known. A bad local file never breaks a Tab: the built-in spec
/// or the ordinary way is used, and `gen`, `show` and `specs` say what is wrong.
pub fn lookup(name: &str) -> Option<Command> {
    if let Some(Ok(tool)) = local(name) {
        return Some(tool);
    }
    let (_, text) = BUILT_IN.iter().find(|(tool, _)| *tool == name)?;
    parse(text, name).ok()
}

/// The built-in spec of complete-me itself, whatever the user's folder has.
pub(crate) fn own() -> Option<Command> {
    let (name, text) = BUILT_IN[0];
    parse(text, name).ok()
}

/// Tell the user about a bad local file, where a message can be read.
pub fn warn(name: &str) {
    if let Some(Err(e)) = local(name) {
        eprintln!("complete-me: spec not used: {e}");
    }
}

fn entries<'a>(node: &'a Yaml, at: &str) -> Result<Entries<'a>, String> {
    match node {
        Yaml::BadValue | Yaml::Null => Ok(vec![]),
        Yaml::Hash(map) => map.iter().map(|(k, v)| Ok((text(k, at)?, v))).collect(),
        _ => Err(format!("{at}: expected \"key: value\" lines")),
    }
}

fn text(node: &Yaml, at: &str) -> Result<String, String> {
    match node {
        Yaml::String(s) | Yaml::Real(s) => Ok(s.clone()),
        Yaml::Integer(n) => Ok(n.to_string()),
        Yaml::Boolean(b) => Ok(b.to_string()),
        Yaml::Null | Yaml::BadValue => Ok(String::new()),
        _ => Err(format!("{at}: expected text")),
    }
}

fn truth(node: &Yaml, at: &str) -> Result<bool, String> {
    node.as_bool().ok_or_else(|| format!("{at}: expected true or false"))
}

fn list(node: &Yaml, at: &str) -> Result<Vec<String>, String> {
    match node {
        Yaml::Null | Yaml::BadValue => Ok(vec![]),
        Yaml::Array(items) => items.iter().map(|i| text(i, at)).collect(),
        _ => Err(format!("{at}: expected a list")),
    }
}

fn value(key: &str, node: &Yaml) -> Result<Value, String> {
    let at = format!("values: {key}");
    let mut out = Value { name: key.replace('-', " "), kind: "text".into(), ..Value::default() };
    for (field, v) in entries(node, &at)? {
        match field.as_str() {
            "name" => out.name = clean_desc(&text(v, &at)?),
            "about" => out.about = clean_desc(&text(v, &at)?),
            "kind" => out.kind = text(v, &at)?,
            "live" => {
                let list = text(v, &at)?;
                if !crate::live::LISTS.contains(&list.as_str()) {
                    return Err(format!("{at}: no live list named {list:?} (there is {})", crate::live::LISTS.join(", ")));
                }
                out.live = Some(list);
            }
            "choices" => {
                for (word, about) in entries(v, &at)? {
                    if !token_ok(&word) {
                        return Err(format!("{at}: choice {word:?} is not a plain word"));
                    }
                    out.choices.push((word, clean_desc(&text(about, &at)?)));
                }
            }
            other => return Err(format!("{at}: unknown key {other:?}")),
        }
    }
    if !KINDS.contains(&out.kind.as_str()) {
        return Err(format!("{at}: unknown kind {:?} (use {})", out.kind, KINDS.join(", ")));
    }
    if (out.kind == "choice") == out.choices.is_empty() {
        return Err(format!("{at}: \"kind: choice\" and \"choices\" go together"));
    }
    Ok(out)
}

struct Reader<'a> {
    values: &'a HashMap<String, Value>,
}

impl Reader<'_> {
    fn named(&self, key: &str, at: &str) -> Result<Value, String> {
        self.values.get(key).cloned().ok_or_else(|| format!("{at}: no value named {key:?} under \"values\""))
    }

    /// `-o`, `-o|--output file`, `-t option...`
    fn switch(&self, item: &str, says: &HashMap<String, String>, at: &str) -> Result<Switch, String> {
        let (item, repeat) = item.strip_suffix("...").map_or((item, false), |s| (s, true));
        let mut words = item.split_whitespace();
        let flags: Vec<String> = words.next().unwrap_or_default().split('|').map(String::from).collect();
        for flag in &flags {
            if !flag.starts_with('-') || !token_ok(flag.trim_start_matches('-')) || flag.contains('=') {
                return Err(format!("{at}: {flag:?} is not a switch"));
            }
        }
        let value = words.next().map(|key| self.named(key, at)).transpose()?;
        if words.next().is_some() {
            return Err(format!("{at}: {item:?} has more than a switch and one value"));
        }
        let about = flags.iter().find_map(|f| says.get(f)).cloned().unwrap_or_default();
        Ok(Switch { flags, value, repeat, about })
    }

    /// `device`, `[type]`, `file...`, `[file...]`
    fn operand(&self, item: &str, at: &str) -> Result<Operand, String> {
        let (item, optional) = item.strip_prefix('[').and_then(|s| s.strip_suffix(']')).map_or((item, false), |s| (s, true));
        let (key, repeat) = item.strip_suffix("...").map_or((item, false), |s| (s, true));
        Ok(Operand { value: self.named(key, at)?, optional, repeat })
    }

    fn form(&self, node: &Yaml, at: &str) -> Result<Form, String> {
        let fields = entries(node, at)?;
        let mut says = HashMap::new();
        for (_, v) in fields.iter().filter(|(k, _)| k == "says") {
            for (flag, about) in entries(v, at)? {
                says.insert(flag, clean_desc(&text(about, at)?));
            }
        }
        let mut form = Form::default();
        for (field, v) in fields {
            match field.as_str() {
                "about" => form.about = clean_desc(&text(v, at)?),
                "needs" => form.needs = list(v, at)?.iter().map(|s| self.switch(s, &says, at)).collect::<Result<_, _>>()?,
                "allows" => form.allows = list(v, at)?.iter().map(|s| self.switch(s, &says, at)).collect::<Result<_, _>>()?,
                "operands" if v.as_str() == Some("unknown") => {}
                "operands" => form.operands = Some(list(v, at)?.iter().map(|s| self.operand(s, at)).collect::<Result<_, _>>()?),
                "says" => {}
                other => return Err(format!("{at}: unknown key {other:?}")),
            }
        }
        if let Some(flag) = says.keys().find(|flag| form.switch(flag).is_none()) {
            return Err(format!("{at}: \"says\" names {flag:?}, which this form does not have"));
        }
        Ok(form)
    }

    fn node(&self, name: &str, node: &Yaml, at: &str, depth: usize) -> Result<Command, String> {
        if depth > 8 {
            return Err(format!("{at}: commands nested too deeply"));
        }
        let mut cmd = Command::with_source(name, "spec");
        cmd.takes_files = false;
        let fields = entries(node, at)?;
        let mut abouts = vec![];
        for (field, v) in &fields {
            match field.as_str() {
                "about" => cmd.desc = clean_desc(&text(v, at)?),
                "aliases" => cmd.aliases = list(v, at)?,
                "switches-first" => cmd.switches_first = truth(v, &format!("{at}{field}"))?,
                "action-first" => cmd.action_first = truth(v, &format!("{at}{field}"))?,
                "switches" => abouts = entries(v, &format!("{at}switches"))?,
                "forms" => {
                    let items = v.as_vec().ok_or_else(|| format!("{at}forms: expected a list"))?;
                    for (i, item) in items.iter().enumerate() {
                        cmd.forms.push(self.form(item, &format!("{at}forms: number {}", i + 1))?);
                    }
                }
                "commands" => {
                    for (sub, v) in entries(v, &format!("{at}commands"))? {
                        if !token_ok(&sub) || sub.contains('/') {
                            return Err(format!("{at}commands: {sub:?} is not a plain word"));
                        }
                        let child = self.node(&sub, v, &format!("{at}{sub}: "), depth + 1)?;
                        cmd.subcommands.insert(sub, child);
                    }
                }
                "tool" | "values" | "read-from" if depth == 0 => {}
                other => return Err(format!("{at}unknown key {other:?}")),
            }
        }
        if let Some(alias) = cmd.aliases.iter().find(|a| !token_ok(a) || a.contains('/')) {
            return Err(format!("{at}aliases: {alias:?} is not a plain word"));
        }
        if cmd.forms.is_empty() && cmd.subcommands.is_empty() {
            return Err(format!("{at}no forms and no commands"));
        }
        let mut general = HashMap::new();
        for (flag, about) in abouts {
            if !cmd.forms.iter().any(|f| f.switch(&flag).is_some()) {
                return Err(format!("{at}switches: no form has {flag:?}"));
            }
            general.insert(flag, clean_desc(&text(about, at)?));
        }
        cmd.options = options(&cmd.forms, &general);
        Ok(cmd)
    }
}

/// The flat list for `show` and `explain`: one option for each switch, whatever the form.
fn options(forms: &[Form], general: &HashMap<String, String>) -> Vec<Opt> {
    let mut out: Vec<Opt> = vec![];
    for switch in forms.iter().flat_map(Form::switches) {
        if switch.flags.iter().any(|f| out.iter().any(|o| o.has_flag(f))) {
            continue;
        }
        let alike: Vec<&Switch> = forms.iter().filter_map(|f| f.switch(&switch.flags[0])).collect();
        let mut names: Vec<&str> = vec![];
        let mut abouts: Vec<&str> = vec![];
        for s in &alike {
            names.extend(s.value.iter().map(|v| v.name.as_str()).filter(|n| !names.contains(n)).collect::<Vec<_>>());
            if !s.about.is_empty() && !abouts.contains(&s.about.as_str()) {
                abouts.push(&s.about);
            }
        }
        let mut opt = Opt {
            arg: (!names.is_empty()).then(|| names.join("|")),
            desc: switch.flags.iter().find_map(|f| general.get(f)).cloned().unwrap_or_else(|| abouts.join(" / ")),
            ..Opt::default()
        };
        if let (Some(v), 1) = (&switch.value, names.len()) {
            opt.kind = if v.kind == "choice" { "enum".into() } else { v.kind.clone() };
            opt.values = v.choices.clone();
        }
        for flag in &switch.flags {
            match flag.strip_prefix("--") {
                Some(long) => opt.longs.push(long.into()),
                None if flag.chars().count() == 2 => opt.shorts.push(flag[1..].into()),
                None => opt.olds.push(flag[1..].into()),
            }
        }
        out.push(opt);
    }
    out
}

pub fn parse(source: &str, name: &str) -> Result<Command, String> {
    let docs = YamlLoader::load_from_str(source).map_err(|e| format!("not YAML: {e}"))?;
    let [doc] = &docs[..] else { return Err("expected one YAML document".into()) };
    let tool = text(&doc["tool"], "tool")?;
    if tool != name {
        return Err(format!("\"tool\" is {tool:?}, expected {name:?}"));
    }
    let mut values = HashMap::new();
    for (key, v) in entries(&doc["values"], "values")? {
        values.insert(key.clone(), value(&key, v)?);
    }
    Reader { values: &values }.node(name, doc, "", 0)
}

/// Names of the user's spec files, sorted.
fn local_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder()).map(|dir| {
        dir.flatten().filter_map(|e| e.file_name().to_str()?.strip_suffix(".yaml").map(String::from)).collect()
    }).unwrap_or_default();
    names.sort();
    names
}

/// (tool, where from, the tool or what is wrong with its file)
pub fn all() -> Vec<(String, &'static str, Result<Command, String>)> {
    let own = local_names();
    let mut out: Vec<_> = BUILT_IN.iter().filter(|(tool, _)| !own.iter().any(|n| n == tool))
        .map(|(tool, text)| (tool.to_string(), "built in", parse(text, tool))).collect();
    out.extend(own.into_iter().map(|name| {
        let read = local(&name).unwrap_or_else(|| Err(format!("{name:?} is not a command name")));
        (name, "yours", read)
    }));
    out
}

/// `complete-me specs`: every spec, how many forms it has, and what is wrong with a bad one.
pub fn run(args: &[String]) -> i32 {
    if !args.is_empty() {
        eprintln!("usage: complete-me specs   (your own go in {})", folder().display());
        return 2;
    }
    let mut rc = 0;
    for (name, origin, tool) in all() {
        match tool {
            Ok(tool) => println!("{name}\t{origin}\t{} forms", tool.walk().iter().map(|(_, c)| c.forms.len()).sum::<usize>()),
            Err(e) => {
                eprintln!("{name}\t{origin}\tnot used: {e}");
                rc = 1;
            }
        }
    }
    rc
}
