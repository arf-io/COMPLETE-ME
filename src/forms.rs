//! What may come next on the line of a tool whose forms are known.
//!
//! The typed words rule forms out; what the remaining ones still need or allow is the answer.
//! The three shells ask this one resolver, through `extras` (bash, zsh) and `_next` (fish).
use crate::model::{Command, Form, Switch, Value};

pub type Rows = Vec<(String, String)>;

#[derive(Debug, Default, PartialEq)]
pub struct Next {
    /// Operands and subcommands first, then switches.
    pub rows: Rows,
    /// "files" or "dirs": the shell lists them best itself.
    pub paths: Option<&'static str>,
    /// Values that can be named but not listed: a hint, and history.
    pub wants: Vec<Value>,
    /// Lists to ask for what is there now.
    pub live: Vec<String>,
    /// The start of the word that belongs to the switch (`-o` in `-oout.txt`).
    pub attached: String,
}

impl Next {
    pub fn hint(&self) -> Option<String> {
        let one = |v: &Value| if v.about.is_empty() { v.name.clone() } else { format!("{}: {}", v.name, v.about) };
        (!self.wants.is_empty()).then(|| self.wants.iter().map(one).collect::<Vec<_>>().join(" / "))
    }

    fn add_value(&mut self, value: &Value, cur: &str) {
        if let Some(list) = value.live.as_ref().filter(|list| !self.live.contains(list)) {
            self.live.push(list.clone());
        }
        match value.kind.as_str() {
            "file" => self.paths = Some("files"),
            "dir" => self.paths = self.paths.or(Some("dirs")),
            _ if !value.choices.is_empty() => {
                for (word, about) in &value.choices {
                    if word.starts_with(cur) && !self.rows.iter().any(|(w, _)| w[self.attached.len()..] == *word) {
                        self.rows.push((format!("{}{word}", self.attached), about.clone()));
                    }
                }
            }
            _ if !self.wants.iter().any(|w| w.name == value.name) => self.wants.push(value.clone()),
            _ => {}
        }
    }
}

/// Where a typed value stood: after a switch, or as the nth operand.
enum Slot {
    Switch(String),
    Operand(usize),
}

struct Read<'a> {
    node: &'a Command,
    /// The forms that still fit.
    forms: Vec<&'a Form>,
    used: Vec<String>,
    values: Vec<(Slot, String)>,
    operands: usize,
    /// A switch that waits for its value in the next word.
    pending: Option<String>,
    /// Switches can still be typed.
    switches: bool,
    /// Nothing typed at this node yet.
    fresh: bool,
}

impl<'a> Read<'a> {
    fn at(node: &'a Command) -> Self {
        Read {
            node,
            forms: node.forms.iter().collect(),
            used: vec![],
            values: vec![],
            operands: 0,
            pending: None,
            switches: true,
            fresh: true,
        }
    }

    fn words(tool: &'a Command, words: &[String]) -> Self {
        let mut read = Read::at(tool);
        for word in words {
            read.word(word);
        }
        read
    }

    fn word(&mut self, word: &str) {
        if let Some(flag) = self.pending.take() {
            self.values.push((Slot::Switch(flag), word.to_string()));
            return;
        }
        let fresh = std::mem::replace(&mut self.fresh, false);
        if fresh && self.node.action_first {
            self.forms.retain(|f| f.needs.first().is_some_and(|s| s.has(word)));
        }
        if self.switches && word == "--" {
            self.switches = false;
        } else if self.switches && word.starts_with('-') && word.len() > 1 {
            if let Some((flag, value)) = self.switch_word(word) {
                match value {
                    Some(value) => self.values.push((Slot::Switch(flag), value.to_string())),
                    None => self.pending = Some(flag),
                }
            }
        } else if let Some(sub) = self.subcommand(word) {
            *self = Read::at(sub);
        } else {
            self.values.push((Slot::Operand(self.operands), word.to_string()));
            self.operands += 1;
            self.switches &= !self.node.switches_first;
            let typed = self.operands;
            self.forms.retain(|f| f.operands.as_ref().is_none_or(|list| {
                typed <= list.len() || list.last().is_some_and(|last| last.repeat)
            }));
        }
    }

    fn subcommand(&self, word: &str) -> Option<&'a Command> {
        if self.operands > 0 {
            return None;
        }
        let subs = &self.node.subcommands;
        subs.get(word).or_else(|| subs.values().find(|s| s.aliases.iter().any(|a| a == word)))
    }

    fn known(&self, flag: &str) -> Option<&'a Switch> {
        self.forms.iter().copied().chain(&self.node.forms).find_map(|f| f.switch(flag))
    }

    /// Rule out the forms without this switch. One that no form knows (from a newer version of
    /// the tool) rules out nothing.
    fn uses(&mut self, flag: &str) {
        if self.known(flag).is_some() {
            self.forms.retain(|f| f.switch(flag).is_some());
            self.used.push(flag.to_string());
        }
    }

    /// Read `--long=value`, `-name`, or a cluster such as `-Sbk path`. Gives back the switch
    /// that takes a value, with the value when it is in the same word.
    fn switch_word<'w>(&mut self, word: &'w str) -> Option<(String, Option<&'w str>)> {
        let takes = |read: &Self, flag: &str| read.known(flag).is_some_and(|s| s.value.is_some());
        if word.starts_with("--") {
            let (flag, value) = word.split_once('=').map_or((word, None), |(f, v)| (f, Some(v)));
            self.uses(flag);
            return takes(self, flag).then(|| (flag.to_string(), value));
        }
        if self.known(word).is_some() {
            self.uses(word);
            return takes(self, word).then(|| (word.to_string(), None));
        }
        for (i, c) in word.char_indices().skip(1) {
            let flag = format!("-{c}");
            self.uses(&flag);
            if takes(self, &flag) {
                let rest = &word[i + c.len_utf8()..];
                return Some((flag, (!rest.is_empty()).then_some(rest)));
            }
        }
        None
    }

    /// The line as typed means the forms that have all they need: `-D -i` is a passkey, and a
    /// fingerprint only with `-e`. Without such a form every meaning of the letter stays open.
    fn whole_first(&mut self, flag: &str) {
        let whole: Vec<&Form> = self.forms.iter().copied().filter(|f| f.switch(flag).is_some() && self.has_needs(f)).collect();
        if !whole.is_empty() {
            self.forms = whole;
        }
    }

    fn values_of(&self, flag: &str) -> Vec<&'a Value> {
        let mut out: Vec<&Value> = vec![];
        for value in self.forms.iter().filter_map(|f| f.switch(flag)?.value.as_ref()) {
            if !out.contains(&value) {
                out.push(value);
            }
        }
        out
    }

    /// The operands that can stand at the cursor, from the forms that have all they need.
    fn next_operands(&self) -> (Vec<&'a Value>, bool) {
        let (mut out, mut unknown): (Vec<&Value>, bool) = (vec![], false);
        for form in self.forms.iter().filter(|f| self.has_needs(f)) {
            let Some(list) = &form.operands else {
                unknown = true;
                continue;
            };
            // Behind the last one there is room only when that one repeats.
            let repeats = list.last().is_some_and(|last| last.repeat);
            let at = if self.operands >= list.len() && repeats { list.len() - 1 } else { self.operands.min(list.len()) };
            for operand in &list[at..] {
                if !out.contains(&&operand.value) {
                    out.push(&operand.value);
                }
                if !operand.optional {
                    break;
                }
            }
        }
        (out, unknown)
    }

    fn has_needs(&self, form: &Form) -> bool {
        form.needs.iter().all(|s| self.typed(s))
    }

    fn typed(&self, switch: &Switch) -> bool {
        self.used.iter().any(|flag| switch.has(flag))
    }

    /// Switches of the forms that still fit: needed ones first, in the order of the spec.
    fn switch_rows(&self, cur: &str, needed_only: bool) -> Rows {
        let mut open: Vec<&Switch> = vec![];
        let action = self.fresh && self.node.action_first;
        for form in &self.forms {
            open.extend(form.needs.iter().filter(|s| !self.typed(s) || s.repeat && !needed_only).take(if action { 1 } else { usize::MAX }));
        }
        if !needed_only && !action {
            for form in &self.forms {
                open.extend(form.allows.iter().filter(|s| !self.typed(s) || s.repeat));
            }
        }
        let mut rows: Rows = vec![];
        for flag in open.iter().flat_map(|s| &s.flags) {
            if flag.starts_with(cur) && !rows.iter().any(|(f, _)| f == flag) {
                rows.push((flag.clone(), self.describe(flag)));
            }
        }
        rows
    }

    /// The line beside a switch: what the remaining forms agree on, or the general one.
    fn describe(&self, flag: &str) -> String {
        let mut abouts: Vec<&str> = self.forms.iter().filter_map(|f| f.switch(flag)).map(|s| s.about.as_str()).collect();
        abouts.dedup();
        let general = || self.node.option(flag).map(|o| o.desc.as_str()).unwrap_or_default();
        let about = match abouts[..] {
            [one] if !one.is_empty() => one,
            _ => general(),
        };
        let mut names: Vec<&str> = vec![];
        for value in self.values_of(flag) {
            if !names.contains(&value.name.as_str()) {
                names.push(&value.name);
            }
        }
        if names.is_empty() { about.to_string() } else { format!("{about} ‹{}›", names.join("|")).trim_start().to_string() }
    }
}

/// What may stand at the cursor. WORDS are the finished words after the tool's name, CUR the
/// one being typed. FOLLOW: show switches behind the operands when nothing is typed yet.
pub fn next(tool: &Command, words: &[String], cur: &str, follow: bool) -> Next {
    let mut read = Read::words(tool, words);
    let mut out = Next::default();
    if let Some(flag) = read.pending.take() {
        read.whole_first(&flag);
        read.values_of(&flag).into_iter().for_each(|v| out.add_value(v, cur));
        return out;
    }
    if read.switches && cur.starts_with('-') {
        let mut with_cur = Read::words(tool, words);
        if let Some((flag, Some(value))) = with_cur.switch_word(cur) {
            out.attached = cur[..cur.len() - value.len()].to_string();
            with_cur.whole_first(&flag);
            with_cur.values_of(&flag).into_iter().for_each(|v| out.add_value(v, value));
        } else {
            out.rows = read.switch_rows(cur, false);
        }
        return out;
    }
    if read.operands == 0 {
        for (name, sub) in &read.node.subcommands {
            for word in std::iter::once(name).chain(&sub.aliases).filter(|w| w.starts_with(cur)) {
                out.rows.push((word.clone(), sub.desc.clone()));
            }
        }
    }
    let (operands, unknown) = read.next_operands();
    operands.into_iter().for_each(|v| out.add_value(v, cur));
    if unknown {
        out.paths = Some("files");
    }
    if cur.is_empty() && read.switches {
        let alone = out.rows.is_empty() && out.paths.is_none() && out.wants.is_empty();
        if follow || alone {
            out.rows.extend(read.switch_rows("", !follow));
        }
    }
    out
}

/// Values given before to the slots in WANTS, most recent first. Old lines are read by the same
/// forms, so a letter that means two things never mixes them.
pub fn history(tool: &Command, lines: &[String], wants: &[Value], cur: &str) -> Rows {
    let mut seen: Vec<String> = vec![];
    for line in lines {
        let line = crate::extras::split_line(line);
        let mut words = line.words;
        if !line.cur.is_empty() {
            words.push(line.cur);
        }
        if words.first().is_none_or(|w| w.rsplit('/').next() != Some(tool.name.as_str())) {
            continue;
        }
        let mut read = Read::words(tool, &words[1..]);
        // A finished line has all that its form needs.
        let whole: Vec<&Form> = read.forms.iter().copied().filter(|f| read.has_needs(f)).collect();
        read.forms = whole;
        for (slot, value) in &read.values {
            let names: Vec<&str> = match slot {
                Slot::Switch(flag) => read.values_of(flag).iter().map(|v| v.name.as_str()).collect(),
                Slot::Operand(n) => read.forms.iter()
                    .filter_map(|f| f.operands.as_ref().and_then(|list| list.get(*n).or(list.last())))
                    .map(|o| o.value.name.as_str()).collect(),
            };
            // One meaning only, and the one that is asked for.
            // What a live list offers is there now; an old one may be gone.
            let wants = wants.iter().filter(|w| w.live.is_none()).collect::<Vec<_>>();
            let fits = names.first().is_some_and(|first| names.iter().all(|n| n == first) && wants.iter().any(|w| w.name == *first));
            if fits && !value.is_empty() && value.starts_with(cur) && !seen.contains(value) {
                seen.push(value.clone());
            }
        }
        if seen.len() >= 20 {
            break;
        }
    }
    seen.into_iter().map(|v| (v, "used here before".to_string())).collect()
}

/// Switches follow the operands on an empty word unless the user turned that off.
pub fn switches_follow() -> bool {
    std::env::var_os("COMPLETE_ME_NO_SWITCHES_ON_SPACE").is_none_or(|v| v.is_empty() || v == "0")
}
