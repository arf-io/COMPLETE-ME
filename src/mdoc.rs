//! mdoc(7) man page sources, read directly rather than rendered.
//!
//! A rendered page loses its structure: every verb's option list comes out as one indented
//! run, so reading the text gives the top-level command the options of every verb (`tmutil`,
//! `hdiutil`, `launchctl`, `diskutil`). The source says which `.It` names a verb and which
//! `.Bl` lists hang beneath it, so each verb gets its own options.
//!
//! Pure text processing: finding and reading the source is `probe::man_source`.

use crate::model::{Command, Opt};
use crate::parse;
use crate::re;
use crate::util::*;
use std::collections::HashSet;

/// mdoc macros that can appear on a line (callable or not). A word in this list is a
/// macro, not text, when it appears as an argument of another macro.
const MACROS: &[&str] = &[
    "Ac", "Ad", "An", "Ao", "Ap", "Aq", "Ar", "At", "Bc", "Bd", "Bf", "Bk", "Bl", "Bo", "Bq", "Brc", "Bro",
    "Brq", "Bsx", "Bt", "Bx", "Cd", "Cm", "D1", "Db", "Dc", "Dd", "Do", "Dq", "Dl", "Dt", "Dv", "Dx", "Ec",
    "Ed", "Ef", "Ek", "El", "Em", "En", "Eo", "Er", "Es", "Ev", "Ex", "Fa", "Fc", "Fd", "Fl", "Fn", "Fo",
    "Fr", "Ft", "Fx", "Hf", "Ic", "In", "It", "Lb", "Li", "Lk", "Lp", "Ms", "Mt", "Nd", "Nm", "No", "Ns",
    "Nx", "Oc", "Oo", "Op", "Os", "Ot", "Ox", "Pa", "Pc", "Pf", "Po", "Pp", "Pq", "Qc", "Ql", "Qo", "Qq",
    "Re", "Rs", "Rv", "Sc", "Sh", "Sm", "So", "Sq", "Ss", "St", "Sx", "Sy", "Ta", "Tn", "Ud", "Ux", "Va",
    "Vt", "Xc", "Xo", "Xr",
];

fn is_macro(w: &str) -> bool {
    MACROS.contains(&w)
}

/// Is this an mdoc page (not a man(7) page)?
pub fn is_mdoc(src: &str) -> bool {
    let mut mdoc = false;
    for line in src.lines() {
        if line.starts_with(".TH ") || line.starts_with(".TH\t") {
            return false;
        }
        if line.starts_with(".Dd") || line.starts_with(".Sh ") {
            mdoc = true;
        }
    }
    mdoc
}

// ---------------------------------------------------------------- lexing

#[derive(Debug, Clone, PartialEq)]
enum Line {
    Macro(String, Vec<String>),
    Text(String),
}

/// Cut a roff comment (`\"`) off a line, keeping escaped backslashes.
fn strip_comment(line: &str) -> &str {
    let b = line.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'\\' {
            if b[i + 1] == b'"' {
                return &line[..i];
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    line
}

fn named_char(name: &str) -> &'static str {
    match name {
        "em" => "—",
        "en" => "–",
        "lq" | "rq" | "Lq" | "Rq" | "dq" => "\"",
        "aq" | "oq" | "cq" | "fm" => "'",
        "ga" => "`",
        "ti" | "ap" => "~",
        "ha" | "a^" => "^",
        "mi" | "hy" | "-" => "-",
        "pl" => "+",
        "bu" => "•",
        "co" => "©",
        "rg" => "®",
        "tm" => "™",
        "de" => "°",
        "<=" => "≤",
        ">=" => "≥",
        "->" => "→",
        "<-" => "←",
        "ba" | "or" => "|",
        "rs" | "e" => "\\",
        "sl" => "/",
        "sq" => "□",
        "mu" => "×",
        "di" => "÷",
        _ => "",
    }
}

/// Replace roff escapes with the text they print.
pub fn unescape(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    // `\(xx`, `\[name]`, or a single character: the name and the index after it.
    let name_at = |i: usize| -> (String, usize) {
        match c.get(i) {
            Some('(') => (c.iter().skip(i + 1).take(2).collect(), (i + 3).min(c.len())),
            Some('[') => {
                let end = c.iter().skip(i).position(|&x| x == ']').map(|p| i + p).unwrap_or(c.len());
                (c[(i + 1).min(end)..end].iter().collect(), (end + 1).min(c.len()))
            }
            Some(&x) => (x.to_string(), i + 1),
            None => (String::new(), i),
        }
    };
    while i < c.len() {
        if c[i] != '\\' {
            out.push(c[i]);
            i += 1;
            continue;
        }
        let Some(&e) = c.get(i + 1) else { break };
        i += 2;
        match e {
            '-' => out.push('-'),
            'e' | '\\' => out.push('\\'),
            '.' => out.push('.'),
            ' ' | '~' | '0' => out.push(' '),
            '&' | '|' | '^' | ')' | ',' | '/' | ':' | '%' | 'c' | 'd' | 'u' | 'p' | 'r' | 'a' | 't' => {}
            '\'' => out.push('\''),
            '`' => out.push('`'),
            'f' | 'F' | 'm' | 'M' | 'n' | 'g' | 'k' | 'z' | 'Y' => i = name_at(i).1,
            '*' => {
                let (n, j) = name_at(i);
                out.push_str(match n.as_str() {
                    "Lq" | "Rq" | "q" => "\"",
                    "Ba" => "|",
                    "Le" => "≤",
                    "Ge" => "≥",
                    _ => "",
                });
                i = j;
            }
            '(' | '[' => {
                let (n, j) = name_at(i - 1);
                out.push_str(named_char(&n));
                i = j;
            }
            's' => {
                if matches!(c.get(i), Some('+' | '-')) {
                    i += 1;
                }
                while c.get(i).is_some_and(|x| x.is_ascii_digit()) {
                    i += 1;
                }
            }
            'N' | 'h' | 'v' | 'w' | 'o' | 'x' | 'l' | 'L' | 'b' | 'D' | 'X' | 'A' | 'B' | 'C' | 'R' | 'S' | 'Z' => {
                // Escapes with a quoted argument: \N'34', \h'1n' ...
                if let Some(&q) = c.get(i) {
                    if !q.is_alphanumeric() {
                        let end = c.iter().skip(i + 1).position(|&x| x == q).map(|p| i + 1 + p).unwrap_or(c.len());
                        let arg: String = c[(i + 1).min(end)..end].iter().collect();
                        if e == 'N' {
                            if let Some(ch) = arg.parse::<u32>().ok().and_then(char::from_u32) {
                                out.push(ch);
                            }
                        }
                        i = (end + 1).min(c.len());
                    }
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Split macro arguments: whitespace separates, double quotes group (`""` is a quote),
/// escapes (`\ `) never split.
fn split_args(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    let mut had = false;
    let mut it = s.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '\\' => {
                cur.push(ch);
                if let Some(n) = it.next() {
                    cur.push(n);
                }
                had = true;
            }
            '"' if quoted => {
                if it.peek() == Some(&'"') {
                    it.next();
                    cur.push('"');
                } else {
                    quoted = false;
                }
            }
            '"' if !had => {
                quoted = true;
                had = true;
            }
            c if c.is_whitespace() && !quoted => {
                if had {
                    out.push(unescape(&cur));
                    cur.clear();
                    had = false;
                }
            }
            c => {
                cur.push(c);
                had = true;
            }
        }
    }
    if had {
        out.push(unescape(&cur));
    }
    out
}

fn lex(src: &str) -> Vec<Line> {
    let mut out = vec![];
    let mut pending = String::new();
    for raw in src.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        // A line ending in an unescaped backslash continues on the next one.
        let trailing = raw.len() - raw.trim_end_matches('\\').len();
        if trailing % 2 == 1 {
            pending.push_str(&raw[..raw.len() - 1]);
            continue;
        }
        let joined = std::mem::take(&mut pending) + raw;
        let line = strip_comment(&joined);
        if let Some(rest) = line.strip_prefix('.').or_else(|| line.strip_prefix('\'')) {
            let rest = rest.trim_start();
            if rest.is_empty() {
                continue;
            }
            let (name, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            out.push(Line::Macro(name.to_string(), split_args(args)));
        } else if !line.trim().is_empty() {
            out.push(Line::Text(unescape(line)));
        }
    }
    out
}

// ---------------------------------------------------------------- items

/// One word of an `.It` head with the macro that marks it ("" for plain text) and whether
/// it sits inside `Op`/`Oo` brackets.
#[derive(Debug, Clone, PartialEq)]
struct Word {
    mac: String,
    text: String,
    // Index of the first word in the enclosing optional group; None outside brackets.
    group: Option<usize>,
    nested_optional: bool,
}

fn head_words(args: &[String], into: &mut Vec<Word>, in_oo: &mut bool) {
    let mut mac = String::new();
    let mut group = if *in_oo { into.last().and_then(|w| w.group) } else { None };
    let mut nested_optional = false;
    // `Fl` with no word of its own prints a lone dash, unless a font macro carries the word
    // (`Fl Sy a`).
    let mut fl_empty = false;
    let mut join = false;
    for a in args {
        if is_macro(a) {
            match a.as_str() {
                "Ns" => {
                    join = true;
                    continue;
                }
                "Op" => {
                    nested_optional = group.is_some();
                    group.get_or_insert(into.len());
                    continue;
                }
                "Oo" => {
                    group.get_or_insert(into.len());
                    *in_oo = true;
                    continue;
                }
                "Oc" => {
                    group = None;
                    nested_optional = false;
                    *in_oo = false;
                    continue;
                }
                "Xo" | "Xc" | "Pf" | "Ta" | "Ek" | "Bk" => continue,
                // `Fl Ar h` and `Fl Sy a` are `-h` and `-a`.
                _ if fl_empty && a != "Fl" => continue,
                _ => {}
            }
            if fl_empty {
                into.push(Word { mac: "Fl".into(), text: String::new(), group, nested_optional });
            }
            fl_empty = a == "Fl";
            mac = a.clone();
            continue;
        }
        let m = if fl_empty { "Fl".to_string() } else { mac.clone() };
        fl_empty = false;
        if std::mem::take(&mut join) {
            if let Some(last) = into.last_mut() {
                last.text.push_str(a);
                continue;
            }
        }
        into.push(Word { mac: m, text: a.clone(), group, nested_optional });
    }
    if fl_empty {
        into.push(Word { mac: "Fl".into(), text: String::new(), group, nested_optional });
    }
}

/// Text a macro line prints, roughly: enough for descriptions and value lists.
fn render(args: &[String], name: &str) -> String {
    let mut out = String::new();
    let mut fl = false;
    let mut nospace = false;
    let mut nm = false;
    let mut xr: Option<String> = None;
    let push = |out: &mut String, w: &str, nospace: &mut bool| {
        let close = matches!(w, "." | "," | ";" | ":" | "?" | "!" | ")" | "]");
        if !out.is_empty() && !*nospace && !close && !out.ends_with(['(', '[']) {
            out.push(' ');
        }
        out.push_str(w);
        *nospace = false;
    };
    for a in args {
        if is_macro(a) {
            if nm {
                push(&mut out, name, &mut nospace);
                nm = false;
            }
            match a.as_str() {
                "Fl" => {
                    if fl {
                        push(&mut out, "-", &mut nospace);
                    }
                    fl = true;
                }
                "Ns" => nospace = true,
                "Nm" => nm = true,
                "Xr" => xr = Some(String::new()),
                _ => {}
            }
            continue;
        }
        nm = false;
        if let Some(x) = xr.as_mut() {
            if x.is_empty() {
                *x = a.clone();
                continue;
            }
            let w = format!("{x}({a})");
            xr = None;
            push(&mut out, &w, &mut nospace);
            continue;
        }
        if fl {
            fl = false;
            let w = format!("-{a}");
            push(&mut out, &w, &mut nospace);
        } else {
            push(&mut out, a, &mut nospace);
        }
    }
    if fl {
        push(&mut out, "-", &mut nospace);
    }
    if nm {
        push(&mut out, name, &mut nospace);
    }
    if let Some(x) = xr {
        if !x.is_empty() {
            push(&mut out, &x, &mut nospace);
        }
    }
    out
}

/// Flags a macro line mentions (`.Fl a`, `.Fl Sy a`).
fn mentions(args: &[String], into: &mut Vec<String>) {
    let mut fl = false;
    for a in args {
        if a == "Fl" {
            fl = true;
        } else if is_macro(a) {
        } else if fl {
            into.push(format!("-{a}"));
            fl = false;
        }
    }
}

#[derive(Debug, Default)]
struct Item {
    section: String,
    depth: usize,
    /// The nearest enclosing item whose head starts with a word (a verb, if accepted).
    owner: Option<usize>,
    head: Vec<Word>,
    verb_like: bool,
    /// Body text before any nested list.
    body: String,
    body_closed: bool,
    mentions: Vec<String>,
}

#[derive(Debug)]
struct List {
    headed: bool,
    owner: Option<usize>,
    current: Option<usize>,
}

fn verb_name(w: &str) -> bool {
    w.len() <= 40 && is_match(re!(r"^[A-Za-z][\w.:+-]*$"), w) && !w.ends_with([':', '.'])
}

fn starts_verb(head: &[Word]) -> bool {
    head.first().is_some_and(|w| {
        matches!(w.mac.as_str(), "Sy" | "Cm" | "Nm" | "Ar" | "Li" | "Ic" | "") && w.group.is_none() && verb_name(&w.text)
    })
}

struct Page {
    items: Vec<Item>,
    synopsis: HashSet<String>,
    /// Placeholders of the synopsis (`Ar verb`).
    placeholders: HashSet<String>,
    /// The programs the page documents (`.Nm` in NAME): never verbs of themselves.
    programs: HashSet<String>,
    desc: String,
}

fn scan(src: &str, name: &str) -> Page {
    let lines = lex(src);
    let mut items: Vec<Item> = vec![];
    let mut stack: Vec<List> = vec![];
    let mut section = String::new();
    let mut synopsis = HashSet::new();
    let mut placeholders = HashSet::new();
    let mut programs: HashSet<String> = [name.to_string()].into();
    let mut desc = String::new();
    let mut xo: Option<usize> = None;
    let mut oo = false;
    // Head words on the lines after `.It`, kept until a `.br` says they belong to the head.
    let mut cont: Option<(usize, Vec<Vec<String>>)> = None;

    fn body_target(stack: &[List]) -> Option<usize> {
        stack.iter().rev().find_map(|l| l.current)
    }
    fn add_body(items: &mut [Item], stack: &[List], text: &str, args: Option<&[String]>) {
        let Some(t) = body_target(stack) else { return };
        if let Some(a) = args {
            mentions(a, &mut items[t].mentions);
        }
        // A nested list's text belongs to its own item; the parent's description stops.
        let item = &mut items[t];
        if !item.body_closed && !text.is_empty() {
            if !item.body.is_empty() {
                item.body.push(' ');
            }
            item.body.push_str(text);
        }
    }

    let mut lines = lines.iter().peekable();
    while let Some(line) = lines.next() {
        if let Some(target) = xo {
            match line {
                Line::Macro(m, args) => {
                    let mut all = vec![m.clone()];
                    all.extend(args.iter().cloned());
                    let end = all.iter().position(|a| a == "Xc");
                    let upto = end.unwrap_or(all.len());
                    head_words(&all[..upto], &mut items[target].head, &mut oo);
                    if end.is_some() {
                        xo = None;
                    }
                }
                Line::Text(t) => {
                    let words: Vec<String> = t.split_whitespace().map(String::from).collect();
                    head_words(&words, &mut items[target].head, &mut oo);
                }
            }
            continue;
        }
        if let Some((target, buf)) = cont.as_mut() {
            let target = *target;
            match line {
                Line::Macro(m, args) if matches!(m.as_str(), "Ar" | "Op" | "Oo" | "Oc" | "Fl" | "Cm" | "Sy" | "Pa" | "Li" | "Ns") => {
                    let mut all = vec![m.clone()];
                    all.extend(args.iter().cloned());
                    buf.push(all);
                    continue;
                }
                Line::Macro(m, _) if m == "br" => {
                    let buf = std::mem::take(buf);
                    for words in buf {
                        head_words(&words, &mut items[target].head, &mut oo);
                    }
                    cont = None;
                    continue;
                }
                _ => {
                    let buf = std::mem::take(buf);
                    cont = None;
                    for words in buf {
                        let text = render(&words, name);
                        add_body(&mut items, &stack, &text, Some(&words));
                    }
                }
            }
        }
        match line {
            Line::Macro(m, args) => match m.as_str() {
                "Sh" => {
                    section = args.join(" ").to_lowercase();
                    stack.clear();
                }
                "Nd" => desc = render(args, name),
                "Bl" => {
                    let headed = !args.iter().any(|a| {
                        matches!(a.as_str(), "-column" | "-bullet" | "-dash" | "-hyphen" | "-enum" | "-item")
                    });
                    let parent = stack.last().and_then(|l| l.current);
                    let parent_owner = stack.last().and_then(|l| l.owner);
                    let owner = match parent {
                        Some(p) if items[p].verb_like => Some(p),
                        _ => parent_owner,
                    };
                    if let Some(p) = parent {
                        items[p].body_closed = true;
                    }
                    stack.push(List { headed, owner, current: None });
                }
                "El" => {
                    stack.pop();
                }
                "It" => {
                    if is_synopsis(&section) {
                        // tailspin(1) lays its synopsis out as a list.
                        collect_synopsis(args, &mut synopsis, &mut placeholders, &programs);
                    }
                    let depth = stack.len();
                    let Some(list) = stack.last() else { continue };
                    let mut item = Item { section: section.clone(), depth, owner: list.owner, ..Default::default() };
                    oo = false;
                    let open_xo = args.iter().any(|a| a == "Xo") && !args.iter().any(|a| a == "Xc");
                    if list.headed {
                        head_words(args, &mut item.head, &mut oo);
                    } else {
                        // Some manuals put each command's signature after an empty .It in
                        // a plain list. Its nested lists still belong to that command.
                        let Some(Line::Macro(m, names)) = lines.peek() else { continue };
                        if depth != 1 || !args.is_empty() || !commandish(&section)
                            || !matches!(m.as_str(), "Nm" | "Cm") || !names.first().is_some_and(|n| verb_name(n))
                        {
                            continue;
                        }
                        head_words(&[std::slice::from_ref(m), names.as_slice()].concat(), &mut item.head, &mut oo);
                        lines.next();
                        while let Some(Line::Macro(m, args)) = lines.peek() {
                            if !matches!(m.as_str(), "Op" | "Ar" | "Pa" | "Oo" | "Oc" | "Fl") {
                                break;
                            }
                            head_words(&[std::slice::from_ref(m), args.as_slice()].concat(), &mut item.head, &mut oo);
                            lines.next();
                        }
                    }
                    item.verb_like = starts_verb(&item.head);
                    let idx = items.len();
                    items.push(item);
                    stack.last_mut().unwrap().current = Some(idx);
                    if open_xo {
                        xo = Some(idx);
                    } else {
                        cont = Some((idx, vec![]));
                    }
                }
                "Pp" | "Lp" | "br" | "sp" => {
                    if let Some(t) = body_target(&stack) {
                        if !items[t].body.is_empty() && !items[t].body.ends_with("\n\n") {
                            items[t].body.push_str("\n\n");
                        }
                    }
                }
                _ => {
                    let mut all = vec![m.clone()];
                    all.extend(args.iter().cloned());
                    if is_synopsis(&section) {
                        collect_synopsis(&all, &mut synopsis, &mut placeholders, &programs);
                    }
                    if section == "name" && m == "Nm" {
                        programs.extend(args.iter().map(|a| a.trim_end_matches(',').to_string()));
                    }
                    let text = render(&all, name);
                    add_body(&mut items, &stack, &text, Some(&all));
                }
            },
            Line::Text(t) => {
                if is_synopsis(&section) {
                    synopsis.extend(t.split_whitespace().filter(|w| !programs.contains(*w)).map(String::from));
                }
                add_body(&mut items, &stack, t, None);
            }
        }
    }
    Page { items, synopsis, placeholders, programs, desc }
}

fn is_synopsis(section: &str) -> bool {
    matches!(section, "synopsis" | "synopsys")
}

/// Literal words of the synopsis: what a user types, not placeholders (`Ar`, `Pa`, `Va`).
fn collect_synopsis(args: &[String], into: &mut HashSet<String>, placeholders: &mut HashSet<String>, programs: &HashSet<String>) {
    let mut mac = "";
    for a in args {
        if is_macro(a) {
            if !matches!(a.as_str(), "Op" | "Oo" | "Oc" | "Ns") {
                mac = a;
            }
            continue;
        }
        let w = a.trim_matches(|c| "<>[]".contains(c)).to_string();
        if mac == "Ar" {
            placeholders.insert(w.to_lowercase());
        } else if !matches!(mac, "Pa" | "Va" | "Fa" | "Ev" | "Fl") && !programs.contains(&w) {
            into.insert(w);
        }
    }
}

// ---------------------------------------------------------------- the model

fn expand_flag(f: &str) -> Vec<String> {
    let f = f.trim_end_matches([',', '.', ';', ':']);
    let mut forms = vec![f.to_string()];
    if let Some(c) = find(re!(r"^(.*?)\[(\w+)\](.*)$"), f) {
        let (pre, inner, post) = (group(&c, 1), group(&c, 2), group(&c, 3));
        forms = vec![format!("{pre}{post}"), format!("{pre}{inner}{post}")];
    }
    forms.into_iter().filter(|x| is_match(re!(r"^--?[A-Za-z0-9?@#][\w.#+?@:-]*$"), x)).collect()
}

fn push_flag(opt: &mut Opt, flag: &str) {
    if let Some(l) = flag.strip_prefix("--") {
        if !opt.longs.iter().any(|x| x == l) {
            opt.longs.push(l.to_string());
        }
    } else if let Some(s) = flag.strip_prefix('-') {
        let v = if char_len(s) == 1 { &mut opt.shorts } else { &mut opt.olds };
        if !v.iter().any(|x| x == s) {
            v.push(s.to_string());
        }
    }
}

/// An option from head words: every dash word is one of its flags (`Fl` adds the dash to
/// each of its words), the first placeholder after them is its argument.
fn build_opt(words: &[Word]) -> Opt {
    let mut opt = Opt::default();
    let mut after_bar = false;
    for w in words {
        // `Cm "--help, -h"` carries several flags in one word.
        // xscertadmin(8) writes `Fl x/--xml`.
        let text = w.text.replace("/-", " -");
        for (k, piece) in text.split([',', ' ']).filter(|p| !p.is_empty()).enumerate() {
            if piece == "|" {
                after_bar = true;
                continue;
            }
            // `Fl` adds a dash to its word (`Fl -auto` is `--auto`), not to the spellings
            // after it in the same word (`x/--xml`, `"-v, --verbose"`).
            let flag = if w.mac == "Fl" && !(k > 0 && piece.starts_with('-')) { format!("-{piece}") } else { piece.to_string() };
            if flag.starts_with('-') {
                let (f, arg) = match flag.split_once('=') {
                    Some((f, a)) => (f.trim_end_matches('['), Some(a.trim_end_matches(']'))),
                    None => (flag.as_str(), None),
                };
                for x in expand_flag(f) {
                    push_flag(&mut opt, &x);
                }
                if let Some(a) = arg.filter(|a| !a.is_empty()) {
                    if opt.arg.is_none() {
                        opt.arg = Some(a.to_string());
                        opt.arg_optional = flag.contains("[=");
                    }
                }
            } else if !after_bar && !opt.is_empty() && opt.arg.is_none() && matches!(w.mac.as_str(), "Ar" | "Pa" | "Va" | "") {
                // Only a placeholder is an argument: `Op Nm -plist Op Nm internal` is two words.
                let bracketed = piece.starts_with('[') && piece.ends_with(']');
                let arg = piece.trim_start_matches('[').trim_end_matches(']');
                if !arg.is_empty() {
                    opt.arg = Some(arg.to_string());
                    opt.arg_optional = bracketed || w.nested_optional || (w.group.is_some() && w.group != words[0].group);
                }
            }
            after_bar = false;
        }
    }
    opt
}

/// Can a verb's arguments be files? Yes when one is named like a file (`image`, `path1`,
/// `FILE`) or says nothing about what it is (`item`); no when every one names something else
/// (`domain`, `dest_id`, `count`) or there are none.
fn args_take_files(args: &[&str]) -> bool {
    args.iter().any(|a| {
        let w = a.trim_matches(|c: char| "<>[]{}.,()".contains(c)).trim_end_matches(|c: char| c.is_ascii_digit());
        if w.is_empty() || w.chars().all(|c| !c.is_alphanumeric()) {
            return false;
        }
        let kind = |x: &str| parse::infer_kind(&Opt { arg: Some(x.to_string()), ..Default::default() });
        // `dev_name` is a name, `dest_id` an id: the last part says what it is.
        let mut k = kind(w);
        if k.is_empty() {
            k = kind(w.rsplit(['_', '-']).next().unwrap_or(w));
        }
        matches!(k.as_str(), "file" | "dir" | "") || parse::usage_file_match(w)
    })
}

fn finish_opt(mut opt: Opt, body: &str) -> Opt {
    let first_par = body.split("\n\n").next().unwrap_or("");
    opt.desc = first_sentence(first_par, 90);
    opt.values = parse::extract_values(&opt, body);
    if opt.values.is_empty() {
        if let Some(arg) = opt.arg.clone() {
            opt.values = parse::values_from_placeholder(&arg, body);
        }
    }
    opt.kind = parse::infer_kind(&opt);
    opt
}

fn add_opt(node: &mut Command, opt: Opt) {
    if opt.is_empty() {
        return;
    }
    let mut c = Command::new(&node.name);
    c.options.push(opt);
    c.takes_files = node.takes_files;
    node.merge(c);
}

/// A verb head's own flags (`.It Sy compare Op Fl @acdefg`). `Fl a | -auto` is one option
/// with two spellings; a placeholder in the same brackets is its argument, one outside them
/// is the verb's. A cluster of letters (`Op Fl ap`) is one flag when the page defines that word
/// as a flag (`-force`); otherwise it is split when some of its letters are flags elsewhere, or
/// when the page has no multi-letter flags at all (BSD style).
fn head_flags(words: &[Word], verb_known: &HashSet<String>, page_known: &HashSet<String>) -> Vec<Opt> {
    let is_flag = |w: &Word| (w.mac == "Fl" || w.text.starts_with('-')) && !w.text.is_empty() && w.text != "|";
    let mut out = vec![];
    let mut i = 0;
    while i < words.len() {
        let w = &words[i];
        if !is_flag(w) {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j + 1 < words.len() && words[j].text == "|" && is_flag(&words[j + 1]) {
            j += 2;
        }
        let aliased = j > i + 1;
        if j < words.len() && !is_flag(&words[j]) && words[j].text != "|" && words[j].group == w.group && w.group.is_some() {
            j += 1;
        }
        let text = w.text.trim_start_matches('-');
        let letters = w.mac == "Fl"
            && !aliased
            && !w.text.starts_with('-')
            && char_len(text) > 1
            && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '@');
        let known = |c: char| format!("-{c}");
        let olds = page_known.iter().any(|f| !f.starts_with("--") && char_len(f) > 2);
        let cluster = letters
            && !page_known.contains(&format!("-{text}"))
            && (text.chars().any(|c| verb_known.contains(&known(c)) || page_known.contains(&known(c))) || !olds);
        if cluster {
            for c in text.chars() {
                let mut o = Opt::default();
                o.shorts.push(c.to_string());
                out.push(o);
            }
        } else {
            let o = build_opt(&words[i..j]);
            if !o.is_empty() {
                out.push(o);
            }
        }
        i = j;
    }
    out
}

fn commandish(section: &str) -> bool {
    parse::is_command_header(section) || is_match(re!(r"\bverbs?\b"), section)
}

fn never_verbs(section: &str) -> bool {
    matches!(section, "name" | "synopsis" | "options" | "description of options" | "global options")
        || section.ends_with(" options")
        || parse::NON_OPTION_SECTIONS.iter().any(|s| section.starts_with(s))
}

/// Parse an mdoc source into a model. Verbs come from `.It` heads that start with a word in a
/// command section (or, anywhere else, when three or more of them are literal words of the
/// synopsis); each gets the options of the lists nested under it.
pub fn parse(src: &str, name: &str) -> Option<Command> {
    if !is_mdoc(src) {
        return None;
    }
    let page = scan(src, name);
    let items = &page.items;

    // Which verb-like items are verbs.
    let mut accepted = vec![false; items.len()];
    let mut sections: Vec<&str> = items.iter().map(|i| i.section.as_str()).collect();
    sections.dedup();
    for sec in sections {
        if never_verbs(sec) {
            continue;
        }
        let cands: Vec<usize> = (0..items.len())
            .filter(|&i| {
                items[i].section == sec
                    && items[i].depth == 1
                    && items[i].verb_like
                    && !page.programs.contains(&items[i].head[0].text)
            })
            .collect();
        // Verbs named in the synopsis as words a user types (`defaults read`).
        let literal = cands.iter().filter(|&&i| items[i].head[0].mac != "Ar" && page.synopsis.contains(&items[i].head[0].text)).count();
        // gktool(1) writes its verbs as placeholders (`.Nm .Ar scan .Ar path`), xprotect(1) as
        // `.Ar <subcommand>`.
        let named = cands.iter().any(|&i| {
            let v = &items[i].head[0].text;
            page.synopsis.contains(v) || page.placeholders.contains(&v.to_lowercase())
        });
        // A COMMANDS section lists verbs only when the synopsis takes one; otherwise it is
        // the commands typed at the program's own prompt (ed, sftp, tftp, mg).
        let takes_verb =
            named || page.placeholders.iter().any(|p| is_match(re!(r"^(sub-?)?(commands?|cmds?|verbs?|operations?)$"), p));
        if !((commandish(sec) && takes_verb && !sec.contains("interactive")) || literal >= 3) {
            continue;
        }
        {
            for i in cands {
                accepted[i] = true;
            }
        }
    }
    let verb_names = |i: usize| -> Vec<String> {
        let h = &items[i].head;
        let mut names = vec![h[0].text.clone()];
        let mut k = 1;
        while k + 1 < h.len() && h[k].text == "|" && verb_name(&h[k + 1].text) && h[k + 1].mac == h[0].mac {
            names.push(h[k + 1].text.clone());
            k += 2;
        }
        names
    };
    let owner_of = |mut i: usize| -> Option<usize> {
        while let Some(o) = items[i].owner {
            if accepted[o] {
                return Some(o);
            }
            i = o;
        }
        None
    };

    // Flags the page defines as items or mentions anywhere.
    let mut page_known: HashSet<String> = HashSet::new();
    for item in items {
        page_known.extend(item.mentions.iter().cloned());
        if !item.verb_like {
            page_known.extend(build_opt(&item.head).flags());
        }
    }
    let mut cmd = Command::with_source(name, "man");
    cmd.desc = first_sentence(&page.desc, 90);
    // Verbs first, so options can find them. A verb head's own flags go in last: the lists
    // under it describe them better.
    let mut head_opts: Vec<(String, Opt)> = vec![];
    for (i, item) in items.iter().enumerate() {
        if !accepted[i] {
            continue;
        }
        let names = verb_names(i);
        let rest = &item.head[2 * names.len() - 1..];
        let args: Vec<&str> =
            rest.iter().filter(|w| w.mac != "Fl" && !w.text.starts_with('-') && w.text != "|").map(|w| w.text.as_str()).collect();
        let mut known: HashSet<String> = item.mentions.iter().cloned().collect();
        for (j, other) in items.iter().enumerate() {
            if owner_of(j) == Some(i) && !other.verb_like {
                known.extend(build_opt(&other.head).flags());
            }
        }
        let flags = head_flags(rest, &known, &page_known);
        for n in &names {
            if !cmd.subcommands.contains_key(n) {
                let mut sub = Command::with_source(n, "man");
                sub.takes_files = false;
                cmd.subcommands.insert(n.clone(), sub);
            }
            let sub = cmd.subcommands.get_mut(n).unwrap();
            if sub.desc.is_empty() {
                sub.desc = first_sentence(item.body.split("\n\n").next().unwrap_or(""), 90);
            }
            // A verb documented twice (`read`, `read domain`) takes files if any form does.
            sub.takes_files = sub.takes_files || args_take_files(&args);
            for f in &flags {
                head_opts.push((n.clone(), finish_opt(f.clone(), "")));
            }
        }
    }
    // Then options, each under the verb whose list it sits in.
    for (i, item) in items.iter().enumerate() {
        if item.verb_like || item.head.is_empty() || parse::NON_OPTION_SECTIONS.iter().any(|s| item.section.starts_with(s)) {
            continue;
        }
        let first = &item.head[0];
        if !(first.mac == "Fl" || first.text.starts_with('-')) {
            continue;
        }
        let opt = build_opt(&item.head);
        if opt.is_empty() {
            continue;
        }
        let opt = finish_opt(opt, &item.body);
        // fm(1): "RESPOND OPTIONS" lists the options of the respond verb.
        let section_verb = item.section.strip_suffix(" options").filter(|v| cmd.subcommands.contains_key(*v));
        if let (None, Some(v)) = (owner_of(i), section_verb) {
            add_opt(cmd.subcommands.get_mut(v).unwrap(), opt);
            continue;
        }
        match owner_of(i) {
            Some(v) => {
                for n in verb_names(v) {
                    add_opt(cmd.subcommands.get_mut(&n).unwrap(), opt.clone());
                }
            }
            None => add_opt(&mut cmd, opt),
        }
    }
    for (n, o) in head_opts {
        add_opt(cmd.subcommands.get_mut(&n).unwrap(), o);
    }
    if cmd.options.is_empty() && cmd.subcommands.is_empty() {
        return None;
    }
    if !cmd.subcommands.is_empty() {
        cmd.takes_files = false;
    }
    Some(cmd)
}

/// Every flag anywhere in the model.
pub fn all_flags(cmd: &Command) -> HashSet<String> {
    cmd.walk().iter().flat_map(|(_, c)| c.options.iter().flat_map(|o| o.flags())).collect()
}

/// Fold another parse (the rendered page, `--help`) into an mdoc model without undoing it.
/// A top-level option whose flag the model has at the top merges there; one the model files
/// only under verbs is dropped (the rendered page and tmutil's `--help` list every verb's
/// flags in one run); one the page never mentions is added. A subcommand's options stay with
/// that subcommand.
pub fn add_missing(base: &mut Command, other: Command) {
    let known = all_flags(base);
    if base.desc.is_empty() {
        base.desc = other.desc.clone();
    }
    for o in other.options {
        let fl = o.flags();
        if let Some(flag) = fl.iter().find(|f| base.option(f).is_some()) {
            // A verb can reuse a global switch with a different argument. Keep the
            // global signature from the structured page when merging flattened text.
            let global = base.option_mut(flag).unwrap();
            for alias in fl.iter().filter(|f| !known.contains(*f)) {
                push_flag(global, alias);
            }
            if global.desc.is_empty() {
                global.desc = o.desc;
            }
        } else if !fl.iter().any(|f| known.contains(f)) {
            base.options.push(o);
        }
    }
    for (n, s) in other.subcommands {
        if let Some(mine) = base.subcommands.get_mut(&n) {
            mine.merge(s);
        } else if !base.subcommands.values().any(|x| x.aliases.contains(&n)) {
            base.subcommands.insert(n, s);
        }
    }
    for s in other.sources {
        if !base.sources.contains(&s) {
            base.sources.push(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(c: &Command) -> Vec<String> {
        c.options.iter().flat_map(|o| o.flags()).collect()
    }

    /// Shaped like tmutil(8): verbs in a -hang list, a verb's options nested under it, a
    /// head cluster, a head continued on the next line, an info table that is not options.
    const TM: &str = r#".Dd 2026
.Dt TOOL 8
.Sh NAME
.Nm tool
.Nd back up \(em and restore
.Sh SYNOPSIS
.Nm
.Ar verb
.Op Ar options
.Sh DESCRIPTION
.Bl -tag
.It Fl q
Be quiet.
.El
.Sh VERBS
.Bl -hang
.\" - - - setdest - - -
.It Sy setdest Op Fl ap
.Ar arg
.br
Configure a destination.
.Pp
When the
.Fl Sy a
option is provided, add it.
.It Sy info Op Fl X
.br
Print information.
.Bl -hang -offset 4n -compact
.It Name
The name.
.It Kind
The kind.
.El
.It Sy start
Begin a backup.
.Bl -hang -offset 4n -compact
.It Fl -auto
Run like a scheduled backup.
.It Fl -destination Ar id
Use the destination with this ID.
.El
.It Sy compare Op Fl @acd
Compare things.
.Bl -hang -compact
.It Fl a
Compare all.
.It Fl D Ar depth
Limit the depth.
.El
.El
.Sh SEE ALSO
.Bl -tag
.It Fl z
Not an option of this page.
.El
"#;

    #[test]
    fn verbs_get_their_own_options() {
        let c = parse(TM, "tool").expect("model");
        assert_eq!(c.desc, "back up — and restore");
        assert_eq!(flags(&c), vec!["-q"]);
        assert_eq!(c.subcommands.keys().collect::<Vec<_>>(), vec!["setdest", "info", "start", "compare"]);
        let s = &c.subcommands["setdest"];
        assert_eq!(flags(s), vec!["-a", "-p"]);
        assert_eq!(s.desc, "Configure a destination");
        assert_eq!(flags(&c.subcommands["info"]), vec!["-X"]);
        let start = &c.subcommands["start"];
        assert_eq!(flags(start), vec!["--auto", "--destination"]);
        assert_eq!(start.options[1].arg.as_deref(), Some("id"));
        assert_eq!(start.options[0].desc, "Run like a scheduled backup");
        let cmp = &c.subcommands["compare"];
        assert_eq!(flags(cmp), vec!["-a", "-D", "-@", "-c", "-d"]);
        assert_eq!(cmp.option("-a").unwrap().desc, "Compare all");
        assert_eq!(cmp.option("-D").unwrap().arg.as_deref(), Some("depth"));
        assert_eq!(cmp.option("-D").unwrap().kind, "number");
        assert!(!c.takes_files);
    }

    /// Shaped like hdiutil(1): single-word old-style flags, `[no]` prefixes, value lists,
    /// a column table that is not a list of verbs, common options at the top.
    const HD: &str = r#".Dd 2026
.Sh NAME
.Nm img
.Nd images
.Sh SYNOPSIS
.Nm
.Ar verb
.Sh DEPRECATION NOTICE
.Bl -column "a" "b"
.It Sy "img verb" Ta Sy "replacement"
.It Li "attach" Ta Li "other attach"
.El
.Sh COMMON OPTIONS
.Bl -hang
.It Fl verbose
be verbose
.It Fl encryption Op Ar AES-128|AES-256
specify an encryption
.El
.Sh VERBS
.Bl -hang
.It Sy attach Ar image Op Ar options
attach an image file.
.Bl -hang -compact
.It Fl mount Ar required|optional|suppressed
how to mount
.It Fl [no]verify
verify the image
.It Fl mountroot Ar path
mount under path
.El
.It Sy detach Ar dev_name Op Fl force
detach a device.
.Bl -hang -compact
.It Fl force
ignore open files
.El
.It Sy info | information
show information.
.El
"#;

    #[test]
    fn old_style_flags_prefixes_and_values() {
        let c = parse(HD, "img").expect("model");
        assert_eq!(flags(&c), vec!["-verbose", "-encryption"]);
        let enc = c.option("-encryption").unwrap();
        assert_eq!(enc.arg.as_deref(), Some("AES-128|AES-256"));
        assert!(enc.arg_optional);
        assert_eq!(enc.values.iter().map(|v| v.0.as_str()).collect::<Vec<_>>(), vec!["AES-128", "AES-256"]);
        assert_eq!(c.subcommands.keys().collect::<Vec<_>>(), vec!["attach", "detach", "info", "information"]);
        let attach = &c.subcommands["attach"];
        assert_eq!(flags(attach), vec!["-mount", "-verify", "-noverify", "-mountroot"]);
        assert_eq!(attach.option("-mount").unwrap().kind, "enum");
        assert_eq!(attach.option("-mountroot").unwrap().kind, "file");
        assert!(attach.takes_files, "image");
        // The head's `Op Fl force` and the nested `.It Fl force` are one option.
        assert_eq!(flags(&c.subcommands["detach"]), vec!["-force"]);
        assert_eq!(c.subcommands["detach"].options[0].desc, "ignore open files");
        // `dev_name` is a name, not a file.
        assert!(!c.subcommands["detach"].takes_files);
        assert!(!c.subcommands["info"].takes_files, "no arguments");
        assert!(args_take_files(&["item", "..."]) && args_take_files(&["<file2>"]));
        assert!(!args_take_files(&["domain", "dest_id", "count", "|", "..."]));
        assert_eq!(c.subcommands["information"].desc, "show information");
    }

    /// Shaped like launchctl(1) and defaults(1): `Xo` heads over several lines, `Ar` verbs
    /// with alternatives, options written as `Ar --flag`, verbs under DESCRIPTION found
    /// through the synopsis, the same verb documented twice.
    const LC: &str = r#".Dd 2026
.Sh NAME
.Nm ctl
.Nd control
.Sh SYNOPSIS
.Nm
read
.Ar domain
.Nm ctl
.Ar <subcommand>
.Nm
write
.Nm
delete
.Sh DESCRIPTION
.Bl -tag -width indent
.It Sy read
Print everything.
.It Sy read Ar domain
Print a domain.
.It Sy write Ar domain key
Write a key.
.It Sy delete Ar domain
Delete a domain.
.El
.Sh OPTIONS
.Bl -tag
.It Ar domain
A domain name.
.It Fl g | globalDomain
The global domain.
.It Fl int[eger]
An integer.
.El
.Sh SUBCOMMANDS
.Bl -tag -width -indent
.It Xo Ar system/[service-name]
.Xc
The system domain.
.It Xo Ar bootstrap | bootout Ar domain-target
.Op Ar service-path
.Xc
Bootstraps or removes a service.
.It Xo Ar debug Ar service-target
.Op Fl -program Ar program-path
.Xc
Configures the next run.
.Bl -tag
.It Ar --program <program-path>
Run this program.
.It Ar --stdin [stdin-path]
Read stdin from a file.
.El
.El
"#;

    #[test]
    fn xo_heads_alternatives_and_synopsis_verbs() {
        let c = parse(LC, "ctl").expect("model");
        let subs: Vec<&String> = c.subcommands.keys().collect();
        assert_eq!(subs, vec!["read", "write", "delete", "bootstrap", "bootout", "debug"]);
        assert_eq!(c.subcommands["read"].desc, "Print everything");
        // `Fl` puts a dash on each of its words: `Fl g | globalDomain` is `-g | -globalDomain`.
        assert_eq!(flags(&c), vec!["-g", "-globalDomain", "-int", "-integer"]);
        let dbg = &c.subcommands["debug"];
        assert_eq!(flags(dbg), vec!["--program", "--stdin"]);
        assert_eq!(dbg.option("--program").unwrap().arg.as_deref(), Some("<program-path>"));
        let stdin = dbg.option("--stdin").unwrap();
        assert_eq!((stdin.arg.as_deref(), stdin.arg_optional), (Some("stdin-path"), true));
        assert_eq!(c.subcommands["bootout"].desc, "Bootstraps or removes a service");
        assert!(c.subcommands["bootstrap"].options.is_empty());
    }

    /// Shaped like fm(1) and tailspin(1): a synopsis laid out as a list, "VERB OPTIONS"
    /// sections, `Oo … Oc` and plain text inside an `Xo` head, a head line not followed by
    /// `.br` (so it is description), and lists nested under items that are not verbs.
    const FM: &str = r#".Dd x
.Sh NAME
.Nm fmx
.Sh SYNOPSIS
.Bl -hang -compact
.It Nm Cm chat
.It Nm Cm respond Oo Fl t Ar n Oc
.El
.Sh DESCRIPTION
.Bl -tag
.It Sy mode
Not a verb: the synopsis never names it.
.Bl -tag
.It Fl z
A top-level option after all.
.El
.El
.Sh COMMANDS
.Bl -tag
.It Cm chat
Talk.
.It Xo Cm respond
with words
.Oo Fl x Ar level Oc Fl
.Xc
Answer a prompt.
.Bl -tag
.It Em Notes
.Bl -tag
.It Fl n
Under a note, still the verb's.
.El
.El
.It Cm serve
.Ar port
Serve on a port.
.El
.Sh RESPOND OPTIONS
.Bl -tag
.It Fl t Ar n
Temperature.
.El
"#;

    #[test]
    fn synopsis_lists_option_sections_and_nesting() {
        let c = parse(FM, "fmx").expect("model");
        assert_eq!(c.subcommands.keys().collect::<Vec<_>>(), vec!["chat", "respond", "serve"]);
        assert_eq!(flags(&c), vec!["-z"]);
        let r = &c.subcommands["respond"];
        assert_eq!(flags(r), vec!["-n", "-t", "-x"]);
        let x = r.option("-x").unwrap();
        // [-x level] makes the switch optional. Supplying -x requires the level.
        assert_eq!((x.arg.as_deref(), x.arg_optional), (Some("level"), false));
        assert_eq!(r.option("-t").unwrap().desc, "Temperature");
        assert_eq!(r.desc, "Answer a prompt");
        // `.Ar port` with no `.br` after it is the start of the description.
        assert_eq!(c.subcommands["serve"].desc, "port Serve on a port");
        assert!(!c.subcommands["chat"].takes_files);

        let mut bare = Command::new("fmx");
        let mut other = Command::new("fmx");
        other.desc = "from help".into();
        add_missing(&mut bare, other);
        assert_eq!(bare.desc, "from help");
    }

    #[test]
    fn flags_in_one_word_and_with_equals() {
        let src = ".Dd x\n.Sh NAME\n.Nm pk\n.Sh OPTIONS\n.Bl -tag\n.It Cm \"--help, -h\"\nHelp.\n.It Cm --pkgs=REGEXP\nList.\n.It Cm --color[=WHEN]\nColour.\n.El\n";
        let c = parse(src, "pk").unwrap();
        assert_eq!(flags(&c), vec!["-h", "--help", "--pkgs", "--color"]);
        assert_eq!(c.option("--pkgs").unwrap().arg.as_deref(), Some("REGEXP"));
        let color = c.option("--color").unwrap();
        assert_eq!((color.arg.as_deref(), color.arg_optional), (Some("WHEN"), true));
        // No subcommands: verbs are only looked for outside option sections.
        assert!(c.subcommands.is_empty());
    }

    #[test]
    fn not_mdoc_or_nothing_to_offer() {
        assert!(parse(".TH LS 1\n.SH NAME\nls\n", "ls").is_none());
        assert!(parse(".Dd x\n.Sh NAME\n.Nm a\n.Nd nothing\n", "a").is_none());
        assert!(!is_mdoc("plain text"));
        assert!(is_mdoc(".Dd today\n"));
    }

    #[test]
    fn lexing_comments_quotes_and_escapes() {
        assert_eq!(strip_comment(r#".It Fl a \" comment"#), ".It Fl a ");
        assert_eq!(strip_comment(r#"a \\" b"#), r#"a \\" b"#);
        assert_eq!(split_args(r#"Cm "a b" c\ d """x""" "#), vec!["Cm", "a b", "c d", "\"x\""]);
        assert_eq!(unescape(r"\-\-x \(em \[en] \fBbold\fR \f(CWc\fP \*(Lqq\*(Rq \e \&. \s-1s\s0 \N'65'"), "--x — – bold c \"q\" \\ . s A");
        assert_eq!(unescape(r"\(lqok\(rq \(aa\(xx \[unknown] \%a\:b \~ \ x"), "\"ok\"   ab    x");
        let l = lex(".Bl -tag \\\n-width x\n'It Fl a\n.\n\nText \\(em more\n.\\\" all comment\n");
        assert_eq!(
            l,
            vec![
                Line::Macro("Bl".into(), vec!["-tag".into(), "-width".into(), "x".into()]),
                Line::Macro("It".into(), vec!["Fl".into(), "a".into()]),
                Line::Text("Text — more".into()),
            ]
        );
    }

    #[test]
    fn rendering_macro_lines_for_descriptions() {
        let r = |s: &str| render(&split_args(s), "tool");
        assert_eq!(r("Fl a Ar file ."), "-a file.");
        assert_eq!(r("Nm"), "tool");
        assert_eq!(r("Nm other Fl"), "other -");
        assert_eq!(r("Xr ls 1 ,"), "ls(1),");
        assert_eq!(r("Fl Sy x Ns Ar y"), "-xy");
        assert_eq!(r("Pq Fl v"), "-v");
        assert_eq!(r("Xr ls"), "ls");
        let mut m = vec![];
        mentions(&split_args("Fl Sy a option and Fl b Ar x"), &mut m);
        assert_eq!(m, vec!["-a", "-b"]);
    }

    #[test]
    fn flag_forms() {
        assert_eq!(expand_flag("-[no]verify"), vec!["-verify", "-noverify"]);
        assert_eq!(expand_flag("--x,"), vec!["--x"]);
        assert!(expand_flag("-a b").is_empty());
        let w = |m: &str, t: &str| Word { mac: m.into(), text: t.into(), group: None, nested_optional: false };
        let o = build_opt(&[w("Fl", "x/--xml"), w("Fl", "d/--debug"), w("Ar", "level")]);
        assert_eq!((o.flags(), o.arg.as_deref()), (vec!["-x".into(), "-d".into(), "--xml".into(), "--debug".into()], Some("level")));
        let o = build_opt(&[w("Fl", "o"), w("Ar", "on|off")]);
        assert_eq!((o.flags(), o.arg.as_deref()), (vec!["-o".to_string()], Some("on|off")));
        assert!(build_opt(&[w("Fl", "")]).is_empty());
        assert!(build_opt(&[w("Ar", "word")]).is_empty());
        assert_eq!(build_opt(&[w("Nm", "-plist"), w("Nm", "internal")]).arg, None);
        // A cluster is split only when the page uses its letters on their own.
        let known: HashSet<String> = ["-k".to_string()].into();
        let none = HashSet::new();
        let f: Vec<Vec<String>> = head_flags(&[w("Fl", "ksx")], &known, &none).iter().map(|o| o.flags()).collect();
        assert_eq!(f, vec![vec!["-k"], vec!["-s"], vec!["-x"]]);
        let split = |words: &[Word], verb: &HashSet<String>, page: &HashSet<String>| -> Vec<Vec<String>> {
            head_flags(words, verb, page).iter().map(|o| o.flags()).collect()
        };
        // A word the page defines as a flag stays whole, even when its letters are flags too.
        let page: HashSet<String> = ["-force".to_string(), "-f".to_string()].into();
        assert_eq!(split(&[w("Fl", "force"), w("Ar", "x")], &known, &page), vec![vec!["-force"]]);
        // A page with multi-letter flags and none of these letters: one flag.
        let page: HashSet<String> = ["-verbose".to_string()].into();
        assert_eq!(split(&[w("Fl", "plist")], &none, &page), vec![vec!["-plist"]]);
        // Some letters used elsewhere on the page: split.
        let page: HashSet<String> = ["-p".to_string(), "-verbose".to_string()].into();
        assert_eq!(split(&[w("Fl", "pv"), w("Ar", "item")], &none, &page), vec![vec!["-p"], vec!["-v"]]);
        // A page of single-letter flags only (BSD): split.
        assert_eq!(split(&[w("Fl", "xy")], &none, &none), vec![vec!["-x"], vec!["-y"]]);
        // `Op Fl d | -destination Ar id`: two spellings and an argument in the same brackets;
        // the verb's own placeholder after the brackets is not the flag's.
        let o = |m: &str, t: &str| Word { mac: m.into(), text: t.into(), group: Some(0), nested_optional: false };
        let f = head_flags(&[o("Fl", "d"), o("Fl", "|"), o("Fl", "-destination"), o("Ar", "id"), w("Ar", "item")], &none, &none);
        assert_eq!((f[0].flags(), f[0].arg.as_deref()), (vec!["-d".to_string(), "--destination".to_string()], Some("id")));
        let f = head_flags(&[o("Fl", "X"), w("Ar", "item")], &none, &none);
        assert_eq!((f.len(), f[0].arg.as_deref()), (1, None));
    }

    #[test]
    fn add_missing_keeps_options_where_the_man_page_put_them() {
        let mut base = parse(TM, "tool").unwrap();
        let mut help = Command::with_source("tool", "help");
        for f in ["a", "p", "v"] {
            let mut o = Opt::default();
            o.shorts.push(f.into());
            help.options.push(o);
        }
        let mut extra = Command::new("restore");
        extra.desc = "Restore".into();
        help.subcommands.insert("restore".into(), extra);
        let mut cmp = Command::new("compare");
        let mut o = Opt::default();
        o.shorts.push("t".into());
        cmp.options.push(o);
        help.subcommands.insert("compare".into(), cmp);
        let mut described = Opt::default();
        described.longs.push("auto".into());
        described.desc = "In the rendered page, under startbackup".into();
        help.options.push(described);
        let mut quiet = Opt::default();
        quiet.longs.push("quiet".into());
        quiet.shorts.push("q".into());
        help.options.push(quiet);
        add_missing(&mut base, help);
        // -a, -p and --auto are flags the page files under verbs; -v is unknown to the page;
        // --quiet joins the page's -q.
        assert_eq!(flags(&base), vec!["-q", "--quiet", "-v"]);
        assert!(base.subcommands.contains_key("restore"));
        assert!(base.subcommands["compare"].option("-t").is_some());
        assert_eq!(base.sources, vec!["man", "help"]);
    }
}

/// Host check: every mdoc page in the system manual sections. Run with
/// `cargo test --lib mdoc::host -- --ignored --nocapture`.
#[cfg(test)]
mod host {
    use super::*;

    /// `CM_MDOC_PAGE=/usr/share/man/man8/diskutil.8 cargo test --lib mdoc::host::dump -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn dump() {
        let Ok(p) = std::env::var("CM_MDOC_PAGE") else { return };
        let src = std::fs::read_to_string(&p).unwrap();
        let name = std::path::Path::new(&p).file_stem().unwrap().to_string_lossy().into_owned();
        match parse(&src, &name) {
            Some(c) => print!("{}", c.dump()),
            None => println!("nothing"),
        }
    }

    #[test]
    #[ignore]
    fn system_pages_lose_no_flags_and_split_verbs() {
        let dirs = std::env::var("CM_MAN_DIRS").unwrap_or_else(|_| "/usr/share/man/man1:/usr/share/man/man8".into());
        let mut pages = 0;
        let mut with_verbs = 0;
        let mut moved = 0;
        let mut fallback = 0;
        for dir in dirs.split(':') {
            let Ok(rd) = std::fs::read_dir(dir) else { continue };
            let mut paths: Vec<_> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
            paths.sort();
            for p in paths {
                let Ok(src) = std::fs::read_to_string(&p) else { continue };
                if !is_mdoc(&src) {
                    continue;
                }
                pages += 1;
                let name = p.file_stem().unwrap().to_string_lossy().into_owned();
                let started = std::time::Instant::now();
                let md = parse(&src, &name);
                assert!(started.elapsed().as_secs_f64() < 1.0, "{name} took {:?}", started.elapsed());
                let Some(mut md) = md.filter(|m| !m.subcommands.is_empty()) else { continue };
                with_verbs += 1;
                println!("  verbs: {:?}", md.subcommands.keys().take(12).collect::<Vec<_>>());
                let rendered = run_captured(
                    &["/usr/bin/mandoc".into(), "-Tascii".into(), p.display().to_string()],
                    std::time::Duration::from_secs(10),
                    None,
                );
                // Without the rendered page there is nothing to compare with, and nothing would be lost.
                assert!(!rendered.trim().is_empty(), "{name}: mandoc printed nothing");
                let text = parse::parse_help(&parse::clean(&rendered), &name, "man");
                let before = all_flags(&md);
                let top_before: HashSet<String> = text.options.iter().flat_map(|o| o.flags()).collect();
                let lost: Vec<&String> = top_before.iter().filter(|f| !before.contains(*f)).collect();
                let relocated = top_before.iter().filter(|f| before.contains(*f) && md.option(f).is_none()).count();
                moved += relocated;
                fallback += lost.len();
                let text_subs: Vec<String> = text.subcommands.keys().cloned().collect();
                let text_flags = all_flags(&text);
                add_missing(&mut md, text);
                let after = all_flags(&md);
                for f in &text_flags {
                    assert!(after.contains(f), "{name}: {f} lost");
                }
                for s in &text_subs {
                    assert!(md.subcommands.contains_key(s), "{name}: subcommand {s} lost");
                }
                println!(
                    "{name}: {} verbs, {relocated} options moved under verbs, {} kept from the text: {lost:?}",
                    md.subcommands.len(),
                    lost.len()
                );
            }
        }
        println!("{pages} mdoc pages, {with_verbs} with verbs, {moved} options moved under verbs, {fallback} from the text");
        assert!(pages > 0 && with_verbs > 0, "no mdoc page with verbs in {dirs}: nothing was tested");
    }
}
