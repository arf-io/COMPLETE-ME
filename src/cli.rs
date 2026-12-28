//! complete-me command line: dispatch.
use crate::model::Form;
use crate::*;

pub const USAGE: &str = "complete-me — completions for everything, safely

usage: complete-me <command> [args]
       complete-me <command> --help

Completions
  gen CMD…            generate completions (--force --quick --quiet)
  gen --all-on-path   every command on PATH; --all-executables adds system dirs and app bundles
  show CMD            print what complete-me understands (--json --quick)
  list                list commands with generated completions
  forget CMD…         delete generated completions
  specs               list the spec files that say how a tool may be called, yours included

When Tab is not right
  doctor              inspect Tab binding, cache and live lookup (--command CMD, --line LINE, --json)

Understand a line
  explain -- LINE…    explain a command line: find expressions, regexes, flags
  regex …             explain | complete | build | flavor
  find …              explain | values | operators
  path why COMMAND    explain which command PATH resolves and list alternatives
  path list | add     show PATH in search order, or add folders to it in this shell (--append --move --dry-run)
  calc [--receipt] 'EXPRESSION'   evaluate arithmetic; --receipt numbers each step of a chain
  bytes FILE          show local file landmarks and byte offsets
  log-predicate       guided macOS log predicate builder (fzf; alt-P in the shells)

Your own shortcuts and settings
  alias / func        aliases and functions that keep their completions
  recipe …            list | show NAME | expand NAME [VALUE…]
  snippets …          list | phrasebook | fish-abbrs | pick
  bash2fish [CODE]    translate bash to fish with a safety check
  env …               diff FILE|- | apply [--yes] FILE|- | undo

Live values
  live -- WORDS       live candidates for supported commands (--current TOKEN)
  live --explain      report the selected source and lookup outcome (--line LINE, --json)
  live --coverage     list runtime slot families and limits ([PROVIDER], --json)
  ssh-options         ssh -oKey=Value candidates (--current X)
  clip git|url|path|dir      the clipboard, if it fits that slot
  extras --shell S -- LINE   bash/zsh: live values, regex, find, ssh, clipboard and history

Other machines
  proxmox HOST …      run pct, qm, pvesm, zfs or zpool on a configured SSH node
  kube CONTEXT NS …   run kubectl with a selected context and namespace
  cloud …             list Lambda Cloud instances or DreamHost DNS names
  zfs-path DATASET    resolve a mounted local dataset and optional relative path

  --version
";

/// What the commands take that hand the rest to another tool. Their spec only says "arguments".
const FREE: &[(&str, &str)] = &[
    ("proxmox", "HOST [pct|qm|pvesm|vzdump|qmrestore|zfs|zpool ARG…]"),
    ("kube", "CONTEXT NAMESPACE|@all COMMAND …"),
    ("cloud", "lambda instances [ID] | dreamhost records [NAME]"),
    ("zfs-path", "DATASET [RELATIVE-PATH]"),
    ("recipe", "list | show NAME | expand NAME [VALUE…]"),
];

pub(crate) fn usage_of(name: &str) -> String {
    let takes = FREE.iter().find(|(command, _)| *command == name).map_or("", |(_, takes)| takes);
    format!("usage: complete-me {name} {takes}")
}

/// `complete-me COMMAND --help`, from the spec that Tab reads: only where every word before it is a command of ours.
fn help_for(args: &[String]) -> Option<String> {
    let (last, path) = args.split_last()?;
    // These have a page of their own, with examples.
    if !["--help", "-h"].contains(&last.as_str()) || ["alias", "func", "doctor", "calc"].contains(&path.first()?.as_str()) {
        return None;
    }
    let tool = specs::own()?;
    let command = path.iter().try_fold(&tool, |at, word| at.subcommands.get(word))?;
    let name = path.join(" ");
    let mut out = format!("complete-me {name}: {}\n\n", command.desc);
    let rows = |rows: Vec<(String, String)>| {
        let wide = rows.iter().map(|(word, _)| word.chars().count()).max().unwrap_or(0);
        rows.into_iter().map(|(word, says)| format!("  {}\n", format!("{word}{}  {says}", " ".repeat(wide - word.chars().count())).trim_end())).collect::<String>()
    };
    if FREE.iter().any(|(free, _)| *free == name) {
        return Some(out + &usage_of(&name) + "\n");
    }
    if !command.subcommands.is_empty() {
        out += &rows(command.subcommands.iter().map(|(word, sub)| (format!("{name} {word}"), sub.desc.clone())).collect());
        return Some(format!("{out}\ncomplete-me {name} COMMAND --help says more of one.\n"));
    }
    for (i, form) in command.forms.iter().enumerate() {
        out += format!("{} complete-me {name} {}", if i == 0 { "usage:" } else { "      " }, form.usage()).trim_end();
        out += "\n";
        if !form.about.is_empty() {
            out += &format!("           {}\n", form.about);
        }
    }
    let mut says: Vec<(String, String)> = vec![];
    for value in command.forms.iter().flat_map(|form| form.operands.iter().flatten()).map(|operand| &operand.value) {
        let choices = value.choices.iter().map(|(word, about)| if about.is_empty() { word.clone() } else { format!("{word} ({about})") }).collect::<Vec<_>>();
        let about = [value.about.clone(), choices.join(", ")].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(": ");
        let row = (format!("<{}>", value.name), about);
        if !row.1.is_empty() && !says.contains(&row) {
            says.push(row);
        }
    }
    for switch in command.forms.iter().flat_map(Form::switches) {
        let value = switch.value.as_ref().map(|value| format!(" <{}>", value.name)).unwrap_or_default();
        let about = if switch.about.is_empty() { switch.flags.iter().find_map(|flag| command.option(flag)).map(|option| option.desc.clone()).unwrap_or_default() } else { switch.about.clone() };
        let row = (switch.flags.join(", ") + &value, about);
        if !says.contains(&row) {
            says.push(row);
        }
    }
    if !says.is_empty() {
        out += "\n";
        out += &rows(says);
    }
    Some(out)
}

/// The commands of USAGE. `alias / func` stands for two.
fn commands() -> Vec<&'static str> {
    let mut found: Vec<&str> = vec![];
    for line in USAGE.lines().filter_map(|line| line.strip_prefix("  ")).filter(|line| !line.starts_with(['-', ' '])) {
        let mut words = line.split(' ');
        found.extend(words.next());
        if words.next() == Some("/") {
            found.extend(words.next());
        }
    }
    found.dedup();
    found
}

/// How many letters are wrong, missing, too many or in the wrong order.
fn slips(typed: &str, meant: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (typed.chars().collect(), meant.chars().collect());
    let mut rows = vec![(0..=b.len()).collect::<Vec<usize>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let mut least = (rows[i - 1][j] + 1).min(row[j - 1] + 1).min(rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            row.push(least);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

/// The command that TYPED was meant to be: the only one that begins so, or the nearest with one slip for each three letters.
fn meant(typed: &str) -> Option<&'static str> {
    if typed.chars().count() < 2 || typed.chars().count() > 20 {
        return None;
    }
    let all = commands();
    let mut begun = all.iter().filter(|name| name.starts_with(typed));
    if let (Some(name), None) = (begun.next(), begun.next()) {
        return Some(name);
    }
    all.into_iter().map(|name| (slips(typed, name), name)).filter(|(slips, name)| *slips <= (name.len() / 3).max(1)).min().map(|(_, name)| name)
}

pub fn main(args: &[String]) -> i32 {
    let Some(sub) = args.first() else {
        eprint!("{USAGE}");
        return 2;
    };
    let rest = &args[1..];
    if let Some(text) = help_for(args) {
        print!("{text}");
        return 0;
    }
    match sub.as_str() {
        "--version" | "-V" => {
            println!("complete-me {VERSION}");
            0
        }
        "--help" | "-h" | "help" => {
            print!("{USAGE}");
            0
        }
        "gen" => cmd_gen(rest),
        "show" => cmd_show(rest),
        "forget" => cmd_forget(rest),
        "list" => cmd_list(rest),
        "explain" => cmd_explain(rest),
        "regex" => rx::run(rest),
        "find" => findhelp::run(rest),
        "ssh-options" => sshopts::run(rest),
        "alias" => aliases::run(rest, true),
        "func" => aliases::run(rest, false),
        "snippets" => snippets::run(rest),
        "bash2fish" => bashfish::run(rest),
        "extras" => extras::run(rest),
        "live" => live::run(rest),
        "calc" => crate::calc::run(rest),
        "_calc-edit" => crate::calc::edit(rest),
        "_calc-receipt" => crate::calc::receipt(rest),
        "doctor" => doctor::run(rest),
        "env" => env_edit::run(rest),
        "path" => path_why::run(rest),
        "proxmox" => live::proxmox::run(rest),
        "kube" => live::kube::run(rest),
        "cloud" => live::cloud::run(rest),
        "zfs-path" => live::zfs::run_path(rest),
        "bytes" => live::bytes::run(rest),
        "recipe" => recipes::run(rest),
        "specs" => specs::run(rest),
        "_next" => extras::run_next(rest),
        "_resolve" => context::run(rest),
        "_fish-edit" => cursor::fish_edit(rest),
        "_bash-edit" => extras::bash_edit(rest),
        "_effective" => cmdline::run(rest),
        "_gen-one" => bulk::run_one(rest),
        "_log-catalog" => live::macos_log::harvest(rest),
        "_log-pred-preview" => live::log_builder::preview(rest),
        "log-predicate" => live::log_builder::build(rest),
        "clip" => extras::run_clip(rest),
        other => {
            eprintln!("complete-me: unknown command {other:?}");
            if let Some(name) = meant(other) {
                eprintln!("Did you mean `complete-me {name}`?");
            }
            eprintln!("complete-me --help lists every command.");
            2
        }
    }
}

/// True if fish ships or has a completion file for name (excluding man-page guesses and ours).
pub fn fish_has_completions(name: &str) -> bool {
    bulk::fish_has_completions(name)
}

pub fn cmd_gen(args: &[String]) -> i32 {
    if ["--all-on-path", "--all-executables", "--refresh"].iter().any(|f| args.iter().any(|a| a == f)) {
        return bulk::run(args);
    }
    let a = util::Args::parse(args, &[]);
    let (force, quick, quiet) = (a.has("--force"), a.has("--quick"), a.has("--quiet"));
    if a.rest.is_empty() {
        eprintln!("usage: complete-me gen [--force] [--quick] [--quiet] CMD…");
        eprintln!("       complete-me gen --all-on-path | --all-executables | --refresh  (see gen --all-on-path --help)");
        return 2;
    }
    let opts = bulk::GenOpts { force, quick, refresh: false };
    let mut rc = 0;
    for name in &a.rest {
        if !quiet {
            specs::warn(name);
        }
        match bulk::gen_one(name, None, opts, None) {
            bulk::Outcome::Refused => {
                eprintln!("complete-me: refusing unsafe name {name:?}");
                rc = 1;
            }
            bulk::Outcome::Fresh => {}
            bulk::Outcome::Native => {
                if !quiet {
                    eprintln!("{name}: fish already has completions for this; not shadowing them (use --force)");
                }
            }
            bulk::Outcome::Nothing => {
                if !quiet {
                    eprintln!("{name}: nothing found to complete");
                }
                rc = 1;
            }
            bulk::Outcome::Failed | bulk::Outcome::TimedOut => {
                eprintln!("{name}: could not write the cache");
                rc = 1;
            }
            bulk::Outcome::Generated { options, subcommands, sources, target } => {
                if !quiet {
                    println!("{name}: {options} options, {subcommands} subcommands from {sources} -> {}", target.display());
                }
            }
        }
    }
    rc
}

pub fn cmd_show(args: &[String]) -> i32 {
    let a = util::Args::parse(args, &[]);
    let Some(name) = a.rest.first() else {
        eprintln!("usage: complete-me show [--json] [--quick] CMD");
        return 2;
    };
    specs::warn(name);
    let Some(model) = probe::gather(name, a.has("--quick")) else {
        eprintln!("{name}: nothing found");
        return 1;
    };
    if a.has("--json") {
        println!("{}", model.to_json());
        return 0;
    }
    for (path, node) in model.walk() {
        let pad = "  ".repeat(path.len());
        let mut full = vec![model.name.clone()];
        full.extend(path.iter().cloned());
        println!("{pad}{}  {}", full.join(" "), node.desc);
        for f in &node.forms {
            println!("{pad}    {} {}  {}", full.join(" "), f.usage(), f.about);
        }
        for o in &node.options {
            let arg = o.arg.as_ref().map(|a| format!(" {a}")).unwrap_or_default();
            let vals = if o.values.is_empty() {
                String::new()
            } else {
                format!("  [{}]", o.values.iter().map(|(v, _)| v.as_str()).collect::<Vec<_>>().join(", "))
            };
            let kind = if !o.kind.is_empty() && o.kind != "enum" { format!("  ({})", o.kind) } else { String::new() };
            println!("{pad}    {}{arg}{vals}{kind}  {}", o.flags().join(", "), o.desc);
        }
    }
    0
}

pub fn cmd_forget(args: &[String]) -> i32 {
    let args = util::Args::parse(args, &[]);
    if args.rest.is_empty() || args.rest.iter().any(|name| !probe::safe_name(name)) {
        eprintln!("usage: complete-me forget COMMAND…");
        return 2;
    }
    for name in &args.rest {
        for p in [
            util::cache_dir("fish").join(format!("{name}.fish")),
            util::cache_dir("bash").join(name),
            util::cache_dir("zsh").join(format!("{name}.zsh")),
            util::cache_dir("json").join(format!("{name}.json")),
            util::cache_dir("miss").join(name),
        ] {
            let _ = std::fs::remove_file(p);
        }
    }
    0
}

pub fn cmd_list(_args: &[String]) -> i32 {
    let mut names: Vec<String> = std::fs::read_dir(util::cache_dir("fish"))
        .map(|rd| rd.flatten().filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".fish").map(String::from)).collect())
        .unwrap_or_default();
    names.sort();
    for n in names {
        println!("{n}");
    }
    0
}

const RG_ARGOPTS: &[&str] = &["-A", "-B", "-C", "-m", "-d", "-g", "-t", "-T", "-j", "-M", "-r", "-E", "--max-count", "--glob",
    "--iglob", "--type", "--type-not", "--threads", "--max-columns", "--replace", "--max-depth"];
const GREP_ARGOPTS: &[&str] = &["-A", "-B", "-C", "-m", "-d", "-D", "--max-count", "--include", "--exclude", "--exclude-dir"];

fn basename(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

pub fn pattern_of(tokens: &[String]) -> Option<String> {
    let tool = basename(&tokens[0]);
    let mut rest = &tokens[1..];
    if tool == "find" {
        for i in 0..rest.len().saturating_sub(1) {
            if rest[i] == "-regex" || rest[i] == "-iregex" {
                return Some(rest[i + 1].clone());
            }
        }
        return None;
    }
    let argopts: &[&str] = if tool == "string" {
        rest = if rest.is_empty() { rest } else { &rest[1..] };
        &[]
    } else if tool == "rg" {
        RG_ARGOPTS
    } else {
        GREP_ARGOPTS
    };
    let mut skip = false;
    for (i, t) in rest.iter().enumerate() {
        if skip {
            skip = false;
            continue;
        }
        if (t == "-e" || t == "--regexp" || t == "--expression") && i + 1 < rest.len() {
            return Some(rest[i + 1].clone());
        }
        if let Some(v) = t.strip_prefix("--regexp=") {
            return Some(v.to_string());
        }
        if t.starts_with('-') {
            skip = argopts.contains(&t.as_str());
            continue;
        }
        return Some(t.clone());
    }
    None
}

pub fn cmd_explain(args: &[String]) -> i32 {
    if args.first().is_some_and(|arg| arg == "--completion") {
        let mut live_args = vec!["--explain".into()];
        live_args.extend_from_slice(&args[1..]);
        return live::run(&live_args);
    }
    let toks: Vec<String> = match args.iter().position(|a| a == "--") {
        // bash/zsh pass the raw command line: `explain --line "$READLINE_LINE"`
        _ if args.first().map(|s| s.as_str()) == Some("--line") => {
            let l = extras::split_line(&args[1..].join(" "));
            let mut w = l.words;
            if !l.cur.is_empty() {
                w.push(l.cur);
            }
            w
        }
        Some(i) => args[i + 1..].to_vec(),
        None => args.to_vec(),
    };
    if toks.is_empty() {
        return 0;
    }
    let tool = basename(&toks[0]).to_string();
    let color = util::is_tty(1);
    if tool == "find" {
        println!("{}", findhelp::explain(&toks));
        if let Some(p) = pattern_of(&toks) {
            println!();
            println!("{}", rx::render_explain(&p, &rx::detect(&toks).1, color));
        }
        return 0;
    }
    if ["grep", "egrep", "fgrep", "rgrep", "zgrep", "ugrep", "rg", "sed", "gsed", "string", "awk"].contains(&tool.as_str()) {
        if let Some(p) = pattern_of(&toks) {
            println!("{}", rx::render_explain(&p, &rx::detect(&toks).1, color));
            return 0;
        }
    }
    let Some(model) = probe::gather(&tool, true) else {
        println!("{tool}: no help available to explain with");
        return 1;
    };
    let mut node = &model;
    for t in &toks[1..] {
        if t.starts_with('-') {
            let flag = t.split('=').next().unwrap_or(t);
            let o = node.option(flag).or_else(|| model.option(flag));
            if o.is_none() && !t.starts_with("--") && util::char_len(t) > 2 {
                for ch in t.chars().skip(1) {
                    let f = format!("-{ch}");
                    let oo = node.option(&f).or_else(|| model.option(&f));
                    println!("  -{ch:<22} {}", oo.map(|o| o.desc.as_str()).unwrap_or("?"));
                }
                continue;
            }
            let d = o.map(|o| o.desc.as_str()).filter(|d| !d.is_empty()).unwrap_or("?");
            println!("  {t:<23} {d}");
        } else if let Some(sub) = node.subcommands.get(t.as_str()) {
            node = sub;
            println!("  {t:<23} subcommand: {}", node.desc);
        } else {
            println!("  {t:<23} argument");
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_near_miss_names_its_neighbour_and_a_far_one_none() {
        for (typed, name) in [("lst", "list"), ("lsit", "list"), ("docter", "doctor"), ("snip", "snippets"), ("snippet", "snippets"), ("fucn", "func")] {
            assert_eq!(meant(typed), Some(name), "{typed}");
        }
        for typed in ["", "x", "instal", "uninstall", "wibble", "\u{e9}\u{e9}\u{e9}\u{e9}", &"list".repeat(500)] {
            assert_eq!(meant(typed), None, "{typed}");
        }
    }
}
