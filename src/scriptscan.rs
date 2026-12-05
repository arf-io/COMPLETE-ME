//! Read shell and Python scripts for their interface without executing them.

use crate::model::{Command, Opt};
use crate::parse::{infer_kind, parse_help};
use crate::re;
use crate::util::*;
use std::path::Path;

pub fn scan(path: &Path, name: &str) -> Option<Command> {
    let bytes = std::fs::read(path).ok()?;
    let src = String::from_utf8_lossy(&bytes[..bytes.len().min(500_000)]).into_owned();
    let first = src.split('\n').next().unwrap_or("");
    if first.contains("python") {
        return scan_python(&src, name);
    }
    if is_match(re!(r"\b(ba|z|k|da)?sh\b"), first) {
        return Some(scan_shell(&src, name));
    }
    None
}

// ---------------------------------------------------------------- shell

fn expanded_width(s: &str) -> usize {
    let mut w = 0;
    for c in s.chars() {
        if c == '\t' {
            w = (w / 8 + 1) * 8;
        } else {
            w += 1;
        }
    }
    w
}

/// Here-documents as (offset of `<<`, body). A linear scan: the equivalent backtracking regex
/// takes minutes on large generated scripts (libtool, tkcon).
fn heredocs(src: &str) -> Vec<(usize, &str)> {
    const MAX_LINES: usize = 5000;
    // Arithmetic shifts such as 1<<2 cannot open a heredoc without a matching
    // terminator. Avoid searching thousands of subsequent lines for each shift.
    let terminators: std::collections::HashSet<_> = src.lines().map(str::trim).collect();
    let bytes = src.as_bytes();
    let mut out = vec![];
    let mut pos = 0;
    while let Some(rel) = src[pos..].find("<<") {
        let start = pos + rel;
        let mut i = start + 2;
        if bytes.get(i) == Some(&b'-') {
            i += 1;
        }
        while bytes.get(i).is_some_and(|b| *b == b' ' || *b == b'\t') {
            i += 1;
        }
        if matches!(bytes.get(i), Some(b'\'' | b'"')) {
            i += 1;
        }
        let tag_len = bytes[i..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
        let Some(nl) = src[i..].find('\n') else { break };
        if tag_len == 0 {
            pos = start + 2;
            continue;
        }
        let tag = &src[i..i + tag_len];
        if !terminators.contains(tag) {
            pos = start + 2;
            continue;
        }
        let body_start = i + nl + 1;
        let mut line_start = body_start;
        let mut end = None;
        for _ in 0..MAX_LINES {
            if line_start > src.len() {
                break;
            }
            let line_end = src[line_start..].find('\n').map_or(src.len(), |e| line_start + e);
            // The terminator ends a line after the body's own newline.
            if line_start > body_start && src[line_start..line_end].trim() == tag {
                end = Some((line_start, line_end));
                break;
            }
            line_start = line_end + 1;
        }
        match end {
            Some((terminator, after)) => {
                // Trailing blank lines before the terminator are not part of the body.
                let region = &src[body_start..terminator];
                let from = region.rfind(|c: char| !c.is_whitespace()).unwrap_or(0);
                let cut = region[from..].find('\n').map_or(region.len(), |k| from + k);
                out.push((start, &region[..cut]));
                pos = after;
            }
            None => pos = start + 2,
        }
    }
    out
}

/// Text of `echo "…usage…"` / `printf '…Usage…'` (with optional -e), escapes untouched.
fn echoed_usage(src: &str) -> Vec<&str> {
    let bytes = src.as_bytes();
    let mut out = vec![];
    let mut pos = 0;
    while pos < src.len() {
        let next = [src[pos..].find("echo").map(|i| (i, 4)), src[pos..].find("printf").map(|i| (i, 6))]
            .into_iter()
            .flatten()
            .min();
        let Some((rel, len)) = next else { break };
        let word = pos + rel;
        pos = word + 1;
        let mut i = word + len;
        let ws = |i: &mut usize| {
            let from = *i;
            while bytes.get(*i).is_some_and(u8::is_ascii_whitespace) {
                *i += 1;
            }
            *i > from
        };
        if !ws(&mut i) {
            continue;
        }
        if src[i..].starts_with("-e") {
            let mut j = i + 2;
            if ws(&mut j) {
                i = j;
            }
        }
        let Some(&quote) = bytes.get(i).filter(|b| matches!(b, b'\'' | b'"')) else { continue };
        let Some(close) = src[i + 1..].find(quote as char).map(|c| i + 1 + c) else { continue };
        let text = &src[i + 1..close];
        if text.contains("Usage") || text.contains("usage") {
            out.push(text);
            pos = close + 1;
        }
    }
    out
}

fn usage_blocks(src: &str, name: &str) -> String {
    let mut texts: Vec<String> = vec![];
    let self_line = fancy_regex::Regex::new(&format!(r"(?m)^\s+{}\s", fancy_regex::escape(name))).ok();
    for (start, body) in heredocs(src) {
        let mut b = start.saturating_sub(120);
        while !src.is_char_boundary(b) {
            b -= 1;
        }
        let before = &src[b..start];
        let self_lines = self_line.as_ref().map(|r| find_all(r, body).len()).unwrap_or(0);
        if is_match(re!(r"(?i)usage|options|commands"), body)
            || is_match(re!(r"(usage|help)\w*\s*\(\)"), before)
            || self_lines >= 2
        {
            texts.push(body.to_string());
        }
    }
    for text in echoed_usage(src) {
        texts.push(text.replace("\\n", "\n"));
    }
    texts.join("\n\n")
}

fn case_arms(src: &str, start: usize, base_indent: usize) -> Vec<(String, String)> {
    let mut arms = vec![];
    let mut depth = 0;
    let mut arm_indent: Option<usize> = None;
    for ln in src[start..].split('\n').skip(1) {
        let s = ln.trim();
        if is_match(re!(r"^case\b"), s) {
            depth += 1;
        }
        if is_match(re!(r"^esac\b"), s) {
            if depth == 0 {
                break;
            }
            depth -= 1;
            continue;
        }
        if depth > 0 {
            continue;
        }
        let Some(m) = find(re!(r#"^([ \t]*)\(?([\w|.*'"-]+(?:\s*\|\s*[\w.*'"-]+)*)\)(.*)$"#), ln) else { continue };
        let ind = expanded_width(group(&m, 1));
        if ind < base_indent {
            continue;
        }
        let ai = *arm_indent.get_or_insert(ind);
        if ind != ai {
            continue;
        }
        let comment = find(re!(r"(?:^|\s)#\s*(.+)$"), group(&m, 3)).map(|c| group(&c, 1).to_string()).unwrap_or_default();
        arms.push((group(&m, 2).to_string(), comment));
    }
    arms
}

pub fn scan_shell(src: &str, name: &str) -> Command {
    let mut cmd = Command::with_source(name, "script");
    let usage = usage_blocks(src, name);
    if !usage.is_empty() {
        cmd.merge(parse_help(&usage, name, "script"));
    }
    for m in find_all(re!(r#"getopts\s+['"]?:?([A-Za-z0-9:]+)['"]?"#), src) {
        let spec: Vec<char> = group(&m, 1).chars().collect();
        for (i, ch) in spec.iter().enumerate() {
            if *ch != ':' && cmd.option(&format!("-{ch}")).is_none() {
                let takes = i + 1 < spec.len() && spec[i + 1] == ':';
                cmd.options.push(Opt { shorts: vec![ch.to_string()], arg: if takes { Some("ARG".into()) } else { None }, ..Default::default() });
            }
        }
    }
    // Dispatchers can test a positional argument directly or save it under a local name.
    let mut positional = std::collections::HashMap::new();
    for m in find_all(re!(r#"(?m)^[ \t]*([A-Za-z_]\w*)="?(?:\$[@*1]|\$\{[@*1]\})"?(?:[ \t]*(?:#.*)?$)"#), src) {
        positional.entry(group(&m, 1).to_owned()).or_insert(m.get(0).unwrap().start());
    }
    let mut dispatch: Vec<(usize, usize)> = find_all(re!(r#"(?m)^(?P<ind>[ \t]*)case\s+"?\$\{?(?P<var>[\w@*#:-]+)\}?"?\s+in\b"#), src)
        .iter()
        .filter(|m| {
            let var = named(m, "var").split(':').next().unwrap_or("");
            ["1", "@", "*", "cmd", "command", "action", "sub", "subcmd", "verb", "op"].contains(&var)
                || positional.get(var).is_some_and(|pos| *pos < m.get(0).unwrap().start())
        })
        .map(|m| (expanded_width(named(m, "ind")), m.get(0).unwrap().start()))
        .collect();
    dispatch.sort_by_key(|d| d.0); // stable, like Python's sort
    if let Some(&(top, _)) = dispatch.first() {
        for (_, start) in dispatch.iter().filter(|d| d.0 == top) {
            for (pattern, comment) in case_arms(src, *start, top) {
                for alt in pattern.split('|').map(|p| p.trim().trim_matches(|c| c == '\'' || c == '"')) {
                    if let Some(flag) = alt.strip_prefix('-') {
                        if is_match(re!(r"^(?:--?[\w-]+)$"), alt) && cmd.option(alt).is_none() {
                            let mut o = Opt::default();
                            if let Some(l) = flag.strip_prefix('-') {
                                o.longs.push(l.into());
                            } else if flag.len() == 1 {
                                o.shorts.push(flag.into());
                            } else {
                                o.olds.push(flag.into());
                            }
                            cmd.options.push(o);
                        }
                    } else if is_match(re!(r"^(?:[A-Za-z0-9][\w.-]*)$"), alt) && !cmd.subcommands.contains_key(alt) {
                        let mut sub = Command::with_source(alt, "script");
                        sub.desc = first_sentence(&comment, 90);
                        cmd.subcommands.insert(alt.to_string(), sub);
                    }
                }
            }
        }
    }
    if !cmd.subcommands.is_empty() && !is_match(re!(r"\b(FILE|PATH)\b|<file"), &usage) {
        cmd.takes_files = false;
    }
    cmd
}

// ---------------------------------------------------------------- python
//
// No Python parser here: a small tokenizer finds `X.add_argument(...)` / `X.add_parser(...)`
// calls, splits their arguments at top level, and reads string / list literals.

#[derive(Debug, Clone)]
enum Lit {
    Str(String),
    List(Vec<Option<String>>),
    Other(String),
}

/// Parse a Python string literal starting at `s[i]` (handles prefixes, '…', "…", triple quotes).
fn read_string(s: &[char], mut i: usize) -> Option<(String, usize)> {
    while i < s.len() && "rRbBuUfF".contains(s[i]) {
        i += 1;
    }
    let q = *s.get(i)?;
    if q != '\'' && q != '"' {
        return None;
    }
    let triple = i + 2 < s.len() && s[i + 1] == q && s[i + 2] == q;
    let mut j = if triple { i + 3 } else { i + 1 };
    let mut out = String::new();
    while j < s.len() {
        if s[j] == '\\' && j + 1 < s.len() {
            let n = s[j + 1];
            out.push(match n {
                'n' => '\n',
                't' => '\t',
                _ => n,
            });
            j += 2;
            continue;
        }
        if triple {
            if j + 2 < s.len() && s[j] == q && s[j + 1] == q && s[j + 2] == q {
                return Some((out, j + 3));
            }
        } else if s[j] == q {
            return Some((out, j + 1));
        }
        out.push(s[j]);
        j += 1;
    }
    None
}

/// Split the argument list of a call whose '(' is at `open`; returns (pieces, index after ')').
fn call_args(s: &[char], open: usize) -> (Vec<String>, usize) {
    let mut depth = 0;
    let mut pieces = vec![];
    let mut cur = String::new();
    let mut i = open;
    while i < s.len() {
        let c = s[i];
        if c == '\'' || c == '"' {
            let start = i;
            let mut k = i;
            while k > 0 && "rRbBuUfF".contains(s[k - 1]) {
                k -= 1;
            }
            let _ = k;
            if let Some((_, end)) = read_string(s, i) {
                cur.extend(&s[start..end]);
                i = end;
                continue;
            }
        }
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                if depth > 1 {
                    cur.push(c);
                }
            }
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    if !cur.trim().is_empty() {
                        pieces.push(cur.trim().to_string());
                    }
                    return (pieces, i + 1);
                }
                cur.push(c);
            }
            ',' if depth == 1 => {
                pieces.push(cur.trim().to_string());
                cur.clear();
            }
            '#' if depth >= 1 => {
                while i < s.len() && s[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            _ => cur.push(c),
        }
        i += 1;
    }
    (pieces, s.len())
}

fn literal(piece: &str) -> Lit {
    let c: Vec<char> = piece.trim().chars().collect();
    if c.is_empty() {
        return Lit::Other(String::new());
    }
    if c[0] == '[' || c[0] == '(' {
        let (items, _) = call_args(&c, 0);
        return Lit::List(items.iter().map(|it| match literal(it) {
            Lit::Str(s) => Some(s),
            Lit::Other(o) if !o.is_empty() => Some(o),
            _ => None,
        }).collect());
    }
    // adjacent string literals concatenate
    let mut i = 0;
    let mut out = String::new();
    let mut any = false;
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        match read_string(&c, i) {
            Some((s, end)) => {
                out += &s;
                any = true;
                i = end;
            }
            None => return Lit::Other(piece.trim().to_string()),
        }
    }
    if any { Lit::Str(out) } else { Lit::Other(piece.trim().to_string()) }
}

fn kwarg(piece: &str) -> Option<(String, Lit)> {
    let m = find(re!(r"^([A-Za-z_]\w*)\s*=(?!=)\s*([\s\S]*)$"), piece)?;
    Some((group(&m, 1).to_string(), literal(group(&m, 2))))
}

struct Call {
    target: String,
    method: String,
    assigned_to: Option<String>,
    pieces: Vec<String>,
}

fn find_calls(src: &str) -> Vec<Call> {
    let chars: Vec<char> = src.chars().collect();
    let text: String = chars.iter().collect();
    let mut calls = vec![];
    // char-index based scan over the regex matches
    for m in find_all(re!(r"(?m)(?:^[ \t]*([A-Za-z_]\w*)\s*=\s*)?\b([A-Za-z_][\w.]*)\.(add_argument|add_parser)\s*\("), &text) {
        let open_byte = m.get(0).unwrap().end() - 1;
        let open = text[..open_byte].chars().count();
        let (pieces, _) = call_args(&chars, open);
        let target = group(&m, 2).rsplit('.').next().unwrap_or("").to_string();
        calls.push(Call {
            target,
            method: group(&m, 3).to_string(),
            assigned_to: m.get(1).map(|g| g.as_str().to_string()),
            pieces,
        });
    }
    calls
}

pub fn scan_python(src: &str, name: &str) -> Option<Command> {
    let mut cmd = Command::with_source(name, "script");
    let calls = find_calls(src);
    let mut parsers: Vec<(String, String)> = vec![]; // variable -> subcommand name

    let parser_entry = |c: &Call| -> Option<(String, String)> {
        let first = c.pieces.first()?;
        let Lit::Str(sub) = literal(first) else { return None };
        let mut help = String::new();
        for p in &c.pieces[1..] {
            if let Some((k, Lit::Str(v))) = kwarg(p) {
                if k == "help" {
                    help = v;
                }
            }
        }
        Some((sub, help))
    };

    // pass 1: assigned add_parser calls (Python: ast.Assign of a Call)
    for c in calls.iter().filter(|c| c.method == "add_parser" && c.assigned_to.is_some()) {
        if let Some((sub, help)) = parser_entry(c) {
            let mut node = Command::with_source(&sub, "script");
            node.desc = first_sentence(&help, 90);
            cmd.subcommands.insert(sub.clone(), node);
            parsers.push((c.assigned_to.clone().unwrap(), sub));
        }
    }
    // pass 2: every call in source order
    for c in &calls {
        if c.method == "add_parser" {
            if let Some((sub, help)) = parser_entry(c) {
                if !cmd.subcommands.contains_key(&sub) {
                    let mut node = Command::with_source(&sub, "script");
                    node.desc = first_sentence(&help, 90);
                    cmd.subcommands.insert(sub, node);
                }
            }
            continue;
        }
        let flags: Vec<String> = c
            .pieces
            .iter()
            .filter(|p| kwarg(p).is_none())
            .filter_map(|p| match literal(p) {
                Lit::Str(s) if s.starts_with('-') => Some(s),
                _ => None,
            })
            .collect();
        if flags.is_empty() {
            continue;
        }
        let mut o = Opt::default();
        for fl in &flags {
            if let Some(l) = fl.strip_prefix("--") {
                o.longs.push(l.into());
            } else if char_len(fl) == 2 {
                o.shorts.push(fl[1..].into());
            } else {
                o.olds.push(fl[1..].into());
            }
        }
        let mut broke = false;
        for p in &c.pieces {
            let Some((k, v)) = kwarg(p) else { continue };
            match (k.as_str(), v) {
                ("help", Lit::Str(h)) => o.desc = first_sentence(&h, 90),
                ("choices", Lit::List(items)) => o.values = items.into_iter().flatten().map(|v| (v, String::new())).collect(),
                ("metavar", Lit::Str(mv)) => o.arg = Some(mv),
                ("action", Lit::Str(a)) if ["store_true", "store_false", "count", "help", "version"].contains(&a.as_str()) => {
                    o.arg = None;
                    broke = true;
                    break;
                }
                _ => {}
            }
        }
        if !broke && o.arg.is_none() {
            o.arg = Some(o.longs.first().map(|l| l.to_uppercase()).unwrap_or_else(|| "ARG".into()));
        }
        o.kind = infer_kind(&o);
        let owner_sub = parsers.iter().find(|(var, _)| *var == c.target).map(|(_, s)| s.clone());
        let owner: &mut Command = match owner_sub {
            Some(s) => cmd.subcommands.get_mut(&s).unwrap(),
            None => &mut cmd,
        };
        let first = o.flags()[0].clone();
        if owner.option(&first).is_none() {
            owner.options.push(o);
        }
    }
    for m in find_all(re!(r#"sys\.argv\[1\]\s*==\s*['"]([\w.-]+)['"]"#), src) {
        let s = group(&m, 1);
        if !cmd.subcommands.contains_key(s) {
            cmd.subcommands.insert(s.to_string(), Command::with_source(s, "script"));
        }
    }
    if cmd.options.is_empty() && cmd.subcommands.is_empty() {
        return None;
    }
    Some(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The regexes the linear scanners replaced, kept as the reference behaviour.
    fn heredocs_regex(src: &str) -> Vec<(usize, String)> {
        find_all(re!(r#"(?sm)<<-?\s*['"]?(\w+)['"]?[^\n]*\n(.*?)\n\s*\1\s*$"#), src)
            .iter()
            .map(|m| (m.get(0).unwrap().start(), group(m, 2).to_string()))
            .collect()
    }

    fn echoed_regex(src: &str) -> Vec<String> {
        find_all(re!(r#"(?s)(?:echo|printf)\s+(?:-e\s+)?(['"])((?:(?!\1).)*[Uu]sage(?:(?!\1).)*)\1"#), src)
            .iter()
            .map(|m| group(m, 2).to_string())
            .collect()
    }

    pub(crate) fn same_as_regex(src: &str) {
        let new: Vec<(usize, String)> = heredocs(src).into_iter().map(|(s, b)| (s, b.to_string())).collect();
        assert_eq!(new, heredocs_regex(src), "heredocs in {src:?}");
        let new: Vec<String> = echoed_usage(src).into_iter().map(str::to_string).collect();
        assert_eq!(new, echoed_regex(src), "echo usage in {src:?}");
    }

    #[test]
    fn linear_scanners_match_the_regexes_they_replaced() {
        for src in [
            "cat <<EOF\nUsage: tool [-a]\n  -a  all\nEOF\n",
            "cat <<-'END'\n\tusage: x\n\tEND\nrest",
            "cat << \"DOC\" > file\nline\n\n\nDOC\n",
            "x <<EOF\nEOF\nmiddle\nEOF\n",
            "x <<EOF\n\nEOF\n",
            "x <<EOF\n   \nEOF\n",
            "y=$((1<<2))\ncat <<A\nbody\n A \nnext <<B\nb\nB",
            "cat <<EOF\nno end",
            "<<\n",
            "echo \"Usage: t [-h]\"\nprintf 'usage: %s\\n' x\necho -e \"Usage:\\n -a\"",
            "echo 'no' ; echo \"usage\" ; necho 'Usage x'",
            "printf -e'Usage'\necho -e  'usage: y'\necho \"unterminated usage",
            "echo \"Usage: first\" 'usage: second'",
            "",
        ] {
            same_as_regex(src);
        }
        for f in ["tests/fixtures/scripts/tool.sh", "tests/fixtures/scripts/tool.py"] {
            same_as_regex(&std::fs::read_to_string(f).unwrap());
        }
    }

    #[test]
    fn large_generated_scripts_scan_quickly() {
        // libtool- and tkcon-sized scripts took minutes with the backtracking regexes.
        let mut src = String::from("#!/bin/sh\n");
        for i in 0..1500 {
            src.push_str(&format!("x=$((1<<{i}))\ncat <<EOF{i}\nline {i}\nEOF{i}\necho \"step {i} 'quoted'\"\n"));
        }
        src.push_str("cat <<NEVER\nunterminated\n");
        let started = std::time::Instant::now();
        let cmd = scan_shell(&src, "tool");
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
        drop(cmd);
    }
}

#[cfg(test)]
mod local_scripts {
    /// Run by hand: CM_SCRIPTS=list-of-paths cargo test --lib local_scripts -- --ignored
    #[test]
    #[ignore]
    fn real_scripts_scan_the_same_as_the_regexes() {
        let Ok(list) = std::env::var("CM_SCRIPTS") else { return };
        let mut n = 0;
        for path in std::fs::read_to_string(list).unwrap().lines() {
            let Ok(bytes) = std::fs::read(path) else { continue };
            super::tests::same_as_regex(&String::from_utf8_lossy(&bytes));
            n += 1;
        }
        eprintln!("compared {n} scripts");
    }
}
