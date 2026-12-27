//! Find the command that the cursor's arguments belong to, through pipelines, lists,
//! subshells, keywords and wrappers such as `sudo`, `env`, `nice`, `xargs` or `timeout`.
//!
//!   complete-me _effective [--all] [--editor-input | --line LINE]
//!
//! Without --all it describes the cursor (the end of LINE), one tab-separated line:
//!   `args NAME OFFSET`     the cursor is in NAME's arguments; NAME's words start at char OFFSET
//!   `command OFFSET`       the cursor is where a command name goes (after `sudo `, `| `, …)
//!   `wrapper NAME OFFSET`  the cursor is in a wrapper's own options or option values
//! With --all it prints the effective command of every simple command in LINE, one per line
//! (what the pre-generation hooks learn after a command runs).
//! Nothing here evaluates shell code: expansions stay literal text.

/// One word of a simple command, with the char offset where it starts in the line.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub start: usize,
    /// The word with quotes removed.
    pub text: String,
}

/// A wrapper runs the command that follows its own options: `sudo -u root CMD …`.
struct Wrapper {
    names: &'static [&'static str],
    /// Short options that take a value (attached `-uroot` or separate `-u root`).
    shorts: &'static str,
    /// Long options that take a value (`--user root` or `--user=root`).
    longs: &'static [&'static str],
    /// Single-dash words that are whole options taking a value (arch's `-arch NAME`).
    olds: &'static [&'static str],
    /// Single-dash words are whole options, never clusters (arch's `-arm64`).
    old_style: bool,
    /// Operands before the command (timeout's DURATION, chroot's NEWROOT).
    operands: usize,
    /// NAME=value words may precede the command.
    assignments: bool,
}

const WRAPPERS: &[Wrapper] = &[
    Wrapper {
        names: &["sudo"],
        shorts: "ughpCDrtTUR",
        longs: &["user", "group", "host", "prompt", "close-from", "chdir", "role", "type", "command-timeout", "other-user", "chroot"],
        olds: &[],
        old_style: false,
        operands: 0,
        assignments: true,
    },
    Wrapper { names: &["doas"], shorts: "uC", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["pkexec"], shorts: "", longs: &["user"], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper {
        names: &["env", "genv"],
        shorts: "uSCP",
        longs: &["unset", "chdir", "split-string", "block-signal", "default-signal", "ignore-signal"],
        olds: &[],
        old_style: false,
        operands: 0,
        assignments: true,
    },
    Wrapper { names: &["nice", "gnice"], shorts: "n", longs: &["adjustment"], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["nohup", "gnohup", "setsid", "unbuffer", "ccache", "caffeinate-run", "rlwrap", "entr", "torsocks"], shorts: "", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["time", "gtime"], shorts: "fo", longs: &["format", "output"], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["timeout", "gtimeout"], shorts: "sk", longs: &["signal", "kill-after"], olds: &[], old_style: false, operands: 1, assignments: false },
    Wrapper { names: &["caffeinate"], shorts: "tw", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper {
        names: &["xargs", "gxargs"],
        shorts: "EIJLnPRSsad",
        longs: &["arg-file", "delimiter", "eof", "replace", "max-lines", "max-args", "max-procs", "max-chars", "process-slot-var"],
        olds: &[],
        old_style: false,
        operands: 0,
        assignments: false,
    },
    Wrapper { names: &["command"], shorts: "", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["exec"], shorts: "a", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["builtin", "noglob", "nocorrect", "-"], shorts: "", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["arch"], shorts: "", longs: &[], olds: &["arch", "e", "d"], old_style: true, operands: 0, assignments: false },
    Wrapper { names: &["sandbox-exec"], shorts: "fnpD", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["taskpolicy"], shorts: "ctldgp", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["stdbuf", "gstdbuf"], shorts: "ioe", longs: &["input", "output", "error"], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["watch"], shorts: "nq", longs: &["interval", "equexit", "errexit"], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["chroot", "gchroot"], shorts: "ugG", longs: &["userspec", "groups"], olds: &[], old_style: false, operands: 1, assignments: false },
    Wrapper { names: &["flock"], shorts: "wE", longs: &["timeout", "conflict-exit-code"], olds: &[], old_style: false, operands: 1, assignments: false },
    Wrapper { names: &["ionice"], shorts: "cn", longs: &["class", "classdata"], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["xcrun"], shorts: "", longs: &["sdk", "toolchain"], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["dtruss"], shorts: "t", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["strace", "ltrace"], shorts: "abeEIoOpPsSuUX", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
    Wrapper { names: &["proxychains", "proxychains4"], shorts: "f", longs: &[], olds: &[], old_style: false, operands: 0, assignments: false },
];

/// Words that start a command in the position before it, in bash, zsh and fish.
const KEYWORDS: &[&str] = &["!", "if", "then", "elif", "else", "do", "while", "until", "and", "or", "not", "begin", "{", "time"];

fn wrapper(name: &str) -> Option<&'static Wrapper> {
    let base = name.rsplit('/').next().unwrap_or(name);
    WRAPPERS.iter().find(|w| w.names.contains(&base))
}

/// Every wrapper name COMPLETE-ME understands.
pub fn wrapper_names() -> impl Iterator<Item = &'static str> {
    WRAPPERS.iter().flat_map(|w| w.names.iter().copied()).filter(|n| *n != "-")
}

pub fn is_wrapper(name: &str) -> bool {
    wrapper(name).is_some()
}

pub(crate) fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        let mut b = name.bytes();
        b.next().is_some_and(|c| c.is_ascii_alphabetic() || c == b'_') && b.all(|c| c.is_ascii_alphanumeric() || c == b'_')
    })
}

fn redirection(word: &str) -> bool {
    let w = word.trim_start_matches(|c: char| c.is_ascii_digit());
    w.starts_with('>') || w.starts_with('<') || w.starts_with("&>")
}

/// Split the text into the words of each simple command. Lenient: an unterminated quote is a
/// word being typed. `|`, `|&`, `||`, `&&`, `;`, `&`, newline, `(`, `)`, `$(`, `` ` ``, `{`, `}`
/// separate commands; the `&` of a redirection (`2>&1`, `&>`, `>&`) does not.
pub fn commands(line: &str) -> Vec<Vec<Word>> {
    let chars: Vec<char> = line.chars().collect();
    let mut out: Vec<Vec<Word>> = vec![vec![]];
    let mut cur = String::new();
    let mut start = 0;
    let mut have = false;
    let mut i = 0;
    let flush = |out: &mut Vec<Vec<Word>>, cur: &mut String, have: &mut bool, start: usize| {
        if *have {
            out.last_mut().unwrap().push(Word { start, text: std::mem::take(cur) });
        }
        *have = false;
    };
    let split = |out: &mut Vec<Vec<Word>>| {
        if !out.last().unwrap().is_empty() {
            out.push(vec![]);
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if !have && !c.is_whitespace() {
            start = i;
        }
        match c {
            '\'' => {
                have = true;
                i += 1;
                while i < chars.len() && chars[i] != '\'' {
                    cur.push(chars[i]);
                    i += 1;
                }
            }
            '"' => {
                have = true;
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' && i + 1 < chars.len() && "\\\"$`".contains(chars[i + 1]) {
                        i += 1;
                    }
                    cur.push(chars[i]);
                    i += 1;
                }
            }
            '\\' => {
                have = true;
                if i + 1 < chars.len() {
                    i += 1;
                    if chars[i] != '\n' {
                        cur.push(chars[i]);
                    }
                }
            }
            '&' if have && (cur.ends_with('>') || cur.ends_with('<')) => cur.push(c),
            '&' if chars.get(i + 1) == Some(&'>') => {
                have = true;
                cur.push(c);
            }
            '$' if chars.get(i + 1) == Some(&'(') => {
                flush(&mut out, &mut cur, &mut have, start);
                split(&mut out);
                i += 1;
            }
            '|' | ';' | '&' | '(' | ')' | '`' | '\n' => {
                flush(&mut out, &mut cur, &mut have, start);
                split(&mut out);
            }
            '{' | '}' if !have && chars.get(i + 1).is_none_or(|n| n.is_whitespace()) => {
                split(&mut out);
            }
            c if c.is_whitespace() => flush(&mut out, &mut cur, &mut have, start),
            c => {
                have = true;
                cur.push(c);
            }
        }
        i += 1;
    }
    flush(&mut out, &mut cur, &mut have, start);
    out
}

/// Where the cursor is, relative to the effective command of its simple command.
#[derive(Debug, PartialEq)]
pub enum Slot {
    /// The command's name is `words[index]`; the cursor is in its arguments.
    Args { index: usize },
    /// The cursor word (or the next word) is a command name.
    Command,
    /// The cursor is in the options of the wrapper at `words[index]`.
    Wrapper { index: usize },
}

/// Walk keywords, assignments, redirections and wrappers. `words` are the words before the
/// cursor word; `cur` is the cursor word as typed so far.
pub fn slot(words: &[Word], cur: &str) -> Slot {
    let mut i = 0;
    let mut wrapper_at: Option<usize> = None;
    let mut assignments_ok = true;
    'outer: loop {
        // keywords, assignments and redirections before a command name
        while let Some(w) = words.get(i) {
            let t = w.text.as_str();
            if KEYWORDS.contains(&t) && wrapper_at.is_none() || (assignments_ok && assignment(t)) {
                i += 1;
            } else if redirection(t) {
                let attached = t.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['<', '>', '&', '|']);
                i += if attached.is_empty() { 2 } else { 1 };
            } else if t == "-p" && i > 0 && words[i - 1].text == "time" {
                i += 1;
            } else {
                break;
            }
        }
        let Some(name) = words.get(i) else { return Slot::Command };
        let Some(spec) = wrapper(&name.text) else { return Slot::Args { index: i } };
        let at = i;
        wrapper_at = Some(at);
        i += 1;
        // the wrapper's options
        let mut pending = false;
        let mut ended = false;
        while let Some(w) = words.get(i) {
            let t = w.text.as_str();
            if pending {
                pending = false;
                i += 1;
                continue;
            }
            if t == "--" {
                i += 1;
                ended = true;
                break;
            }
            if !t.starts_with('-') || t == "-" {
                break;
            }
            i += 1;
            if let Some(long) = t.strip_prefix("--") {
                pending = !long.contains('=') && spec.longs.contains(&long);
            } else if spec.old_style || spec.olds.contains(&&t[1..]) {
                pending = spec.olds.contains(&&t[1..]);
            } else {
                // a cluster: -Eu root, -uroot, -n5
                for (k, ch) in t[1..].char_indices() {
                    if spec.shorts.contains(ch) {
                        pending = k + ch.len_utf8() == t.len() - 1;
                        break;
                    }
                }
            }
        }
        if pending {
            return Slot::Wrapper { index: at };
        }
        // operands (timeout's DURATION, chroot's NEWROOT), then assignments for sudo/env
        for _ in 0..spec.operands {
            if words.get(i).is_none() {
                return Slot::Wrapper { index: at };
            }
            i += 1;
        }
        assignments_ok = spec.assignments;
        if words.get(i).is_none() {
            // right after the wrapper and its options: an option, or the command name
            if cur.starts_with('-') && !ended && spec.operands == 0 {
                return Slot::Wrapper { index: at };
            }
            return Slot::Command;
        }
        continue 'outer;
    }
}

/// The index of the effective command in already-split words of one simple command (all
/// complete), or `words.len()` when there is none yet.
pub fn command_start(words: &[String]) -> usize {
    let w: Vec<Word> = words.iter().map(|t| Word { start: 0, text: t.clone() }).collect();
    match slot(&w, "") {
        Slot::Args { index } => index,
        _ => words.len(),
    }
}

/// The current simple command for the text left of the cursor: its words before the cursor
/// word, and the cursor word's start offset.
pub fn current(line: &str) -> (Vec<Word>, Word) {
    let mut cmds = commands(line);
    let mut words = cmds.pop().unwrap_or_default();
    let total = line.chars().count();
    let ends_in_space = line.chars().last().is_none_or(|c| c.is_whitespace() || "|;&()`{}".contains(c));
    let cursor = if ends_in_space { None } else { words.pop() };
    (words, cursor.unwrap_or(Word { start: total, text: String::new() }))
}

pub fn describe(line: &str) -> Option<String> {
    let (words, cur) = current(line);
    let cursor = cur.start;
    Some(match slot(&words, &cur.text) {
        Slot::Args { index } => {
            let w = &words[index];
            format!("args\t{}\t{}", w.text.rsplit('/').next().unwrap_or(&w.text), w.start)
        }
        Slot::Command => format!("command\t{cursor}"),
        Slot::Wrapper { index } => {
            let w = &words[index];
            format!("wrapper\t{}\t{}", w.text.rsplit('/').next().unwrap_or(&w.text), w.start)
        }
    })
}

/// The effective command of every simple command in a full line.
pub fn all(line: &str) -> Vec<String> {
    let mut out = vec![];
    for mut words in commands(line) {
        // treat the line end as a space so the last word counts as complete
        words.push(Word { start: usize::MAX, text: String::new() });
        let n = words.len() - 1;
        let mut names = vec![];
        if let Slot::Args { index } = slot(&words[..n], "") {
            names.push(index);
        }
        // the wrappers themselves are learned too
        for (k, w) in words[..n].iter().enumerate() {
            if is_wrapper(&w.text) && !names.contains(&k) && w.text != "-" && k <= names.first().copied().unwrap_or(n) {
                names.push(k);
            }
        }
        for k in names {
            let t = &words[k].text;
            let base = t.rsplit('/').next().unwrap_or(t).to_string();
            if !base.is_empty() && !out.contains(&base) {
                out.push(base);
            }
        }
    }
    out
}

pub fn run(args: &[String]) -> i32 {
    let a = crate::util::Args::parse(args, &["--line"]);
    let line = if a.has("--editor-input") {
        let Some((left, _right)) = crate::util::editor_input(&mut std::io::stdin().lock()) else { return 2 };
        left
    } else if let Some(line) = a.value("--line") {
        line
    } else {
        a.rest.join(" ")
    };
    if a.has("--wrappers") {
        for n in wrapper_names() {
            println!("{n}");
        }
        return 0;
    }
    if a.has("--words") {
        // Already-split words (zsh's $words up to the cursor word, which comes last): print the
        // word index instead of a char offset.
        let mut words: Vec<Word> = a
            .rest
            .iter()
            .enumerate()
            .map(|(k, raw)| Word { start: k, text: commands(raw).concat().into_iter().map(|w| w.text).collect::<Vec<_>>().join(" ") })
            .collect();
        let Some(cur) = words.pop() else { return 0 };
        let base = |t: &str| t.rsplit('/').next().unwrap_or(t).to_string();
        match slot(&words, &cur.text) {
            Slot::Args { index } => println!("args\t{}\t{index}", base(&words[index].text)),
            Slot::Command => println!("command\t{}", cur.start),
            Slot::Wrapper { index } => println!("wrapper\t{}\t{index}", base(&words[index].text)),
        }
        return 0;
    }
    if a.has("--all") {
        for name in all(&line) {
            println!("{name}");
        }
        return 0;
    }
    if let Some(d) = describe(&line) {
        println!("{d}");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(line: &str) -> String {
        describe(line).unwrap()
    }

    #[test]
    fn wrappers_and_their_options() {
        assert_eq!(d("sudo log s"), "args\tlog\t5");
        assert_eq!(d("sudo log "), "args\tlog\t5");
        assert_eq!(d("sudo -u root log s"), "args\tlog\t13");
        assert_eq!(d("sudo -uroot log s"), "args\tlog\t12");
        assert_eq!(d("sudo -Eu root log "), "args\tlog\t14");
        assert_eq!(d("sudo -C 5 log "), "args\tlog\t10");
        assert_eq!(d("sudo --user=root log "), "args\tlog\t17");
        assert_eq!(d("sudo -u "), "wrapper\tsudo\t0");
        assert_eq!(d("sudo -"), "wrapper\tsudo\t0");
        assert_eq!(d("sudo -E -"), "wrapper\tsudo\t0");
        assert_eq!(d("sudo "), "command\t5");
        assert_eq!(d("sudo -E "), "command\t8");
        assert_eq!(d("sudo lo"), "command\t5");
        assert_eq!(d("sudo FOO=1 log "), "args\tlog\t11");
        assert_eq!(d("env -u X FOO=1 nice -n 5 log show "), "args\tlog\t25");
        assert_eq!(d("nice -n 5 log s"), "args\tlog\t10");
        assert_eq!(d("timeout 5 log "), "args\tlog\t10");
        assert_eq!(d("timeout -s KILL 5 log "), "args\tlog\t18");
        assert_eq!(d("timeout "), "wrapper\ttimeout\t0");
        assert_eq!(d("arch -arm64 log "), "args\tlog\t12");
        assert_eq!(d("arch -arch x86_64 log "), "args\tlog\t18");
        assert_eq!(d("caffeinate -i -t 60 log "), "args\tlog\t20");
        assert_eq!(d("find . -print0 | xargs -0 -n 1 log "), "args\tlog\t31");
        assert_eq!(d("/usr/bin/sudo /usr/bin/log "), "args\tlog\t14");
        assert_eq!(d("sudo sudo -u x log "), "args\tlog\t15");
        assert_eq!(d("time -p log "), "args\tlog\t8");
        assert_eq!(d("sudo -- log "), "args\tlog\t8");
    }

    #[test]
    fn separators_keywords_and_redirections() {
        assert_eq!(d("echo x | log s"), "args\tlog\t9");
        assert_eq!(d("echo x |& log s"), "args\tlog\t10");
        assert_eq!(d("true && sudo log "), "args\tlog\t13");
        assert_eq!(d("a || log "), "args\tlog\t5");
        assert_eq!(d("a; log "), "args\tlog\t3");
        assert_eq!(d("a & log "), "args\tlog\t4");
        assert_eq!(d("make 2>&1 | log "), "args\tlog\t12");
        assert_eq!(d("ls 2>&1 "), "args\tls\t0");
        assert_eq!(d("ls &>/dev/null "), "args\tls\t0");
        assert_eq!(d("echo $(log "), "args\tlog\t7");
        assert_eq!(d("echo `log "), "args\tlog\t6");
        assert_eq!(d("(cd x && log "), "args\tlog\t9");
        assert_eq!(d("if log "), "args\tlog\t3");
        assert_eq!(d("while true; do log "), "args\tlog\t15");
        assert_eq!(d("! log "), "args\tlog\t2");
        assert_eq!(d("not log "), "args\tlog\t4");
        assert_eq!(d("{ log "), "args\tlog\t2");
        assert_eq!(d("FOO=1 BAR=2 log "), "args\tlog\t12");
        assert_eq!(d("echo 'a|b' log"), "args\techo\t0");
        assert_eq!(d("echo x |"), "command\t8");
        assert_eq!(d("echo x | "), "command\t9");
        assert_eq!(d(""), "command\t0");
    }

    #[test]
    fn every_command_of_a_line() {
        assert_eq!(all("sudo -u root log show | rg -i foo && FOO=1 nice -n 5 jq ."), ["log", "sudo", "rg", "jq", "nice"]);
        assert_eq!(all("make 2>&1 | tee build.log"), ["make", "tee"]);
        assert_eq!(all("sudo"), ["sudo"]);
    }
}
