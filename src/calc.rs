//! Numeric expressions for the CLI and shell editors.
//!
//! A calculation line is a chain: every `=` closes a step, and the number written after it
//! is that step's answer and the first operand of the next step (`2+4=6*6=36-5=31`).
//! `name := expr` assigns, `;` separates statements, and `name=expr;` assigns in a finished
//! statement. Rust never runs a shell: the hooks resolve `$name`, `${name}` and `$(command)`
//! (and backticks) in the user's own shell and pass the values back with `--sub`.
use std::collections::HashMap;

type Result<T> = std::result::Result<T, &'static str>;
type Vars = HashMap<String, f64>;
const MAX_EXPRESSION: usize = 512;
const MAX_LINE: usize = 4096;
const CONSTANTS: &[&str] = &["pi", "tau", "e", "ans"];

fn finite(value: f64) -> Result<f64> {
    value
        .is_finite()
        .then_some(value)
        .ok_or("result is undefined or out of range")
}

fn render(value: f64) -> String {
    if value == 0.0 {
        "0".into()
    } else if (1e-7..1e16).contains(&value.abs()) {
        value.to_string()
    } else {
        format!("{value:e}")
    }
}

/// An answer written as an operand: negative answers are parenthesized so a later power
/// binds to the whole answer.
fn operand(text: &str) -> String {
    if text.starts_with('-') {
        format!("({text})")
    } else {
        text.to_owned()
    }
}

fn is_ident(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

struct Parser<'a> {
    rest: &'a str,
    answer: Option<f64>,
    vars: &'a Vars,
}

impl<'a> Parser<'a> {
    fn take(&mut self, token: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn expression(&mut self, minimum: u8, depth: u8) -> Result<f64> {
        if depth >= 40 {
            return Err("expression is nested too deeply");
        }
        let left = if self.take("+") {
            self.expression(5, depth + 1)?
        } else if self.take("-") {
            -self.expression(5, depth + 1)?
        } else if self.take("(") {
            let value = self.expression(0, depth + 1)?;
            if !self.take(")") {
                return Err("expected closing parenthesis");
            }
            value
        } else {
            self.atom(depth)?
        };
        self.infix(left, minimum, depth)
    }

    /// Operators after a known left operand: also how a chained step continues an answer.
    fn infix(&mut self, mut left: f64, minimum: u8, depth: u8) -> Result<f64> {
        loop {
            self.rest = self.rest.trim_start();
            if minimum <= 9 && self.take("!") {
                left = factorial(left)?;
                continue;
            }
            let (op, lbp, rbp) = match self.rest.as_bytes() {
                [b'*', b'*', ..] => ("**", 7, 6),
                [b'^', ..] => ("^", 7, 6),
                [b'*', ..] => ("*", 3, 4),
                [b'/', ..] => ("/", 3, 4),
                [b'%', ..] => ("%", 3, 4),
                [b'+', ..] => ("+", 1, 2),
                [b'-', ..] => ("-", 1, 2),
                _ => break,
            };
            if lbp < minimum {
                break;
            }
            self.rest = &self.rest[op.len()..];
            let right = self.expression(rbp, depth + 1)?;
            left = finite(match op {
                "+" => left + right,
                "-" => left - right,
                "*" => left * right,
                "/" => left / right,
                "%" => left % right,
                _ => left.powf(right),
            })?;
        }
        Ok(left)
    }

    fn atom(&mut self, depth: u8) -> Result<f64> {
        let starts_name = self
            .rest
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_');
        if !starts_name {
            return self.number();
        }
        let name_len = self
            .rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        let (name, rest) = self.rest.split_at(name_len);
        self.rest = rest;
        if !self.take("(") {
            return match name {
                "pi" => Ok(std::f64::consts::PI),
                "tau" => Ok(std::f64::consts::TAU),
                "e" => Ok(std::f64::consts::E),
                "ans" => self.answer.ok_or("no previous answer"),
                _ => self
                    .vars
                    .get(name)
                    .copied()
                    .ok_or("unknown variable or missing function parentheses"),
            };
        }
        let arg = self.expression(0, depth + 1)?;
        let second = if self.take(",") {
            Some(self.expression(0, depth + 1)?)
        } else {
            None
        };
        if !self.take(")") {
            return Err("expected closing parenthesis after function arguments");
        }
        finite(match (name, second) {
            ("sqrt", None) => arg.sqrt(),
            ("cbrt", None) => arg.cbrt(),
            ("abs", None) => arg.abs(),
            ("sin", None) => arg.sin(),
            ("cos", None) => arg.cos(),
            ("tan", None) => arg.tan(),
            ("asin", None) => arg.asin(),
            ("acos", None) => arg.acos(),
            ("atan", None) => arg.atan(),
            ("atan", Some(x)) => arg.atan2(x),
            ("rad", None) => arg.to_radians(),
            ("deg", None) => arg.to_degrees(),
            ("ln", None) => arg.ln(),
            ("log", None) => arg.log10(),
            ("log", Some(base)) => arg.log(base),
            ("exp", None) => arg.exp(),
            ("floor", None) => arg.floor(),
            ("ceil", None) => arg.ceil(),
            ("round", None) => arg.round(),
            ("min", Some(x)) => arg.min(x),
            ("max", Some(x)) => arg.max(x),
            ("hypot", Some(x)) => arg.hypot(x),
            ("pow", Some(x)) => arg.powf(x),
            ("fact", None) => factorial(arg)?,
            _ => return Err("unknown function or wrong number of arguments"),
        })
    }

    fn number(&mut self) -> Result<f64> {
        let (value, rest) = number_prefix(self.rest).ok_or("expected a number, constant, or function")?;
        self.rest = rest;
        finite(value)
    }
}

/// Unsigned number at the start of `text` (digits, point, exponent) and the rest.
fn number_prefix(text: &str) -> Option<(f64, &str)> {
    let bytes = text.as_bytes();
    let mut end = bytes
        .iter()
        .take_while(|c| c.is_ascii_digit() || **c == b'.')
        .count();
    if end == 0 {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exp = end + 1;
        if matches!(bytes.get(exp), Some(b'+' | b'-')) {
            exp += 1;
        }
        let digits = bytes[exp..].iter().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            end = exp + digits;
        }
    }
    let (number, rest) = text.split_at(end);
    Some((number.parse().ok()?, rest))
}

/// The answer written at the start of a chained step: `(text, value, rest)`.
fn leading_answer(segment: &str) -> Option<(&str, f64, &str)> {
    let trimmed = segment.trim_start();
    let (sign, body) = match trimmed.strip_prefix('-') {
        Some(body) => (-1.0, body),
        None => (1.0, trimmed),
    };
    let (value, rest) = number_prefix(body)?;
    // `6x` or `6_` is not an answer followed by an operator.
    if rest.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    let text = &trimmed[..trimmed.len() - rest.len()];
    Some((text, sign * value, rest))
}

fn factorial(value: f64) -> Result<f64> {
    if !(0.0..=170.0).contains(&value) || value.fract() != 0.0 {
        return Err("factorial requires an integer from 0 to 170");
    }
    Ok((1..=value as u32).fold(1.0, |product, n| product * f64::from(n)))
}

fn evaluate_with(expression: &str, answer: Option<f64>, vars: &Vars) -> Result<f64> {
    if expression.len() > MAX_EXPRESSION || !expression.is_ascii() {
        return Err("expected an ASCII expression of at most 512 bytes");
    }
    let mut parser = Parser {
        rest: expression.trim_start(),
        answer,
        vars,
    };
    let value = parser.expression(0, 0)?;
    if !parser.rest.trim().is_empty() {
        return Err("unexpected text after expression");
    }
    finite(value)
}

fn evaluate(expression: &str, answer: Option<f64>) -> Result<f64> {
    evaluate_with(expression, answer, &Vars::new())
}

fn continue_with(left: f64, rest: &str, answer: Option<f64>, vars: &Vars) -> Result<f64> {
    if rest.len() > MAX_EXPRESSION {
        return Err("expected an ASCII expression of at most 512 bytes");
    }
    let mut parser = Parser { rest, answer, vars };
    let value = parser.infix(left, 0, 0)?;
    if !parser.rest.trim().is_empty() {
        return Err("unexpected text after expression");
    }
    finite(value)
}

fn math_text(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b" \t_+-*/%^!.(),=:;".contains(&byte))
}

// ------------------------------------------------------------------ substitutions

/// A value the shell resolves: a variable read or a command's output.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    Var(String),
    Cmd(String),
}

impl Source {
    fn row(&self) -> String {
        match self {
            Source::Var(name) => format!("var\t{name}"),
            Source::Cmd(text) => format!("cmd\t{text}"),
        }
    }
}

fn placeholder(index: usize) -> String {
    format!("_s{index}_")
}

/// Index of the `)` closing the `(` at `open`, skipping quotes and escapes.
fn closing_paren(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let (mut depth, mut i) = (0usize, open);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'\'' => i += text[i + 1..].find('\'')? + 1,
            b'"' => {
                i += 1;
                while bytes.get(i)? != &b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Replace `$name`, `${name}`, `$(cmd)` and `` `cmd` `` with placeholders, collecting each
/// distinct source once. `$((expr))` is arithmetic and stays as `((expr))`.
fn substitute(raw: &str, sources: &mut Vec<(Source, String)>) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    let mut add = |source: Source, original: &str, out: &mut String| {
        let index = match sources.iter().position(|(s, _)| *s == source) {
            Some(index) => index,
            None => {
                sources.push((source, original.to_owned()));
                sources.len() - 1
            }
        };
        out.push('(');
        out.push_str(&placeholder(index));
        out.push(')');
    };
    while i < raw.len() {
        let rest = &raw[i..];
        if rest.starts_with("$((") {
            i += 1;
        } else if rest.starts_with("$(") {
            let end = closing_paren(raw, i + 1)?;
            let inner = raw[i + 2..end].trim();
            if inner.is_empty() {
                return None;
            }
            add(Source::Cmd(inner.to_owned()), &raw[i..=end], &mut out);
            i = end + 1;
        } else if let Some(body) = rest.strip_prefix("${") {
            let end = body.find('}')?;
            let name = &body[..end];
            if !is_ident(name) {
                return None;
            }
            add(Source::Var(name.to_owned()), &rest[..end + 3], &mut out);
            i += end + 3;
        } else if let Some(body) = rest.strip_prefix('$') {
            let len = body
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            let name = &body[..len];
            if !is_ident(name) {
                return None;
            }
            add(Source::Var(name.to_owned()), &rest[..len + 1], &mut out);
            i += len + 1;
        } else if let Some(body) = rest.strip_prefix('`') {
            let end = body.find('`')?;
            let inner = body[..end].trim();
            if inner.is_empty() {
                return None;
            }
            add(Source::Cmd(inner.to_owned()), &rest[..end + 2], &mut out);
            i += end + 2;
        } else {
            let c = rest.chars().next()?;
            out.push(c);
            i += c.len_utf8();
        }
    }
    Some(out)
}

/// A number from a shell value: the whole text, or else the first number in it, so
/// `wc -l` (`42 file`), `Total: 42 items` and `Size: 1.2 GB` all work.
fn shell_number(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if let Ok(value) = trimmed.parse::<f64>() {
        return finite(value).ok();
    }
    let bytes = trimmed.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'.';
    for i in 0..bytes.len() {
        let starts = bytes[i].is_ascii_digit()
            || (bytes[i] == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit));
        // Skip digits inside a word such as `x86_64` or `v2`.
        if !starts || (i > 0 && word(bytes[i - 1])) {
            continue;
        }
        let (value, _) = number_prefix(&trimmed[i..])?;
        let negative = i > 0 && bytes[i - 1] == b'-' && (i == 1 || !word(bytes[i - 2]));
        return finite(if negative { -value } else { value }).ok();
    }
    None
}

// ------------------------------------------------------------------ lines

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// A statement followed by `;`: `name=expr` assigns.
    Finished,
    /// The statement the cursor is in.
    Active,
    /// The last statement of a line submitted with Enter.
    Last,
}

#[derive(Debug, PartialEq)]
struct Step {
    label: String,
    value: f64,
    /// What the line shows after this step's `=`, when that differs from the value.
    shown: Option<String>,
}

#[derive(Default)]
struct Ctx {
    answer: Option<f64>,
    vars: Vars,
    assigned: Vec<String>,
    steps: Vec<Step>,
}

impl Ctx {
    fn record(&mut self, target: Option<&str>, label: String, value: f64) {
        if let Some(name) = target {
            self.vars.insert(name.to_owned(), value);
            self.assigned.retain(|n| n != name);
            self.assigned.push(name.to_owned());
        }
        let label = match target {
            Some(name) => format!("{name} := {label}"),
            None => label,
        };
        self.answer = Some(value);
        self.steps.push(Step { label, value, shown: None });
    }
}

/// The step the cursor is in, after every `=` before it has been evaluated.
struct Tail<'a> {
    text: &'a str,
    bounded: bool,
}

/// Split on `=` that is not part of `:=`.
fn split_steps(statement: &str) -> Vec<&str> {
    let mut parts = vec![];
    let mut start = 0;
    let bytes = statement.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'=' && (i == 0 || bytes[i - 1] != b':') {
            parts.push(&statement[start..i]);
            start = i + 1;
        }
    }
    parts.push(&statement[start..]);
    parts
}

/// `name := expr` → (Some(name), expr).
fn assignment(segment: &str) -> Result<(Option<&str>, &str)> {
    let trimmed = segment.trim_start();
    let len = trimmed
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    let (name, rest) = trimmed.split_at(len);
    match rest.trim_start().strip_prefix(":=") {
        Some(expr) if is_ident(name) && !CONSTANTS.contains(&name) => Ok((Some(name), expr)),
        Some(_) => Err("only a variable name can be assigned"),
        None if segment.contains(":=") => Err("only a variable name can be assigned"),
        None => Ok((None, segment)),
    }
}

/// A step that starts on its own (not continuing an answer).
fn fresh_step(segment: &str, target: Option<&str>, ctx: &mut Ctx) -> Result<()> {
    let (assigned, expr) = assignment(segment)?;
    if target.is_some() && assigned.is_some() {
        return Err("two assignments in one step");
    }
    let value = evaluate_with(expr, ctx.answer, &ctx.vars)?;
    ctx.record(target.or(assigned), expr.trim().to_owned(), value);
    Ok(())
}

/// A step after an `=`: it opens with the previous answer.
fn chained_step(segment: &str, prev: f64, ctx: &mut Ctx) -> Result<()> {
    let (text, shown, rest) = leading_answer(segment).ok_or("expected the previous answer")?;
    let exact = if text == render(prev) { prev } else { shown };
    if text != render(prev) {
        if let Some(step) = ctx.steps.last_mut() {
            step.shown = Some(text.to_owned());
        }
    }
    let after = rest.trim_start();
    if after.is_empty() {
        // `…=6=`: the answer alone is a step of its own.
        ctx.record(None, text.to_owned(), exact);
        return Ok(());
    }
    if after.starts_with(['+', '-', '*', '/', '%', '^', '!']) {
        let value = continue_with(exact, after, ctx.answer, &ctx.vars)?;
        ctx.record(None, format!("{}{after}", operand(text)), value);
        return Ok(());
    }
    if rest.starts_with([' ', '\t']) {
        return fresh_step(rest, None, ctx);
    }
    Err("expected an operator after the previous answer")
}

/// Evaluate one statement. Active statements leave their last step for the editor.
fn statement<'a>(text: &'a str, ctx: &mut Ctx, mode: Mode) -> Result<Option<Tail<'a>>> {
    let mut steps = split_steps(text);
    let mut target = None;
    let head = steps[0].trim();
    if steps.len() >= 2 && is_ident(head) && !CONSTANTS.contains(&head) {
        // `x=5` is a shell assignment unless a later `=` shows it is a calculation.
        if mode != Mode::Finished && steps.len() < 3 {
            return Err("a shell assignment");
        }
        target = Some(head);
        steps.remove(0);
    }
    let last = steps.len() - 1;
    for (i, step) in steps[..last].iter().enumerate() {
        if step.trim().is_empty() {
            return Err("empty step");
        }
        if i == 0 {
            fresh_step(step, target, ctx)?;
        } else {
            chained_step(step, ctx.answer.ok_or("no previous answer")?, ctx)?;
        }
    }
    let tail = steps[last];
    let bounded = last > 0;
    if mode == Mode::Active {
        if bounded {
            // The answer written after the last `=` is the one Tab inserts.
            if let Some((text, shown, _)) = leading_answer(tail) {
                let prev = ctx.answer.ok_or("no previous answer")?;
                ctx.answer = Some(if text == render(prev) { prev } else { shown });
            }
        }
        return Ok(Some(Tail { text: tail, bounded }));
    }
    if tail.trim().is_empty() {
        return if bounded { Ok(None) } else { Err("empty statement") };
    }
    if bounded {
        let prev = ctx.answer.ok_or("no previous answer")?;
        match leading_answer(tail) {
            Some((text, _, rest)) if rest.trim().is_empty() => {
                if text != render(prev) {
                    if let Some(step) = ctx.steps.last_mut() {
                        step.shown = Some(text.to_owned());
                    }
                }
                Ok(None)
            }
            _ => chained_step(tail, prev, ctx).map(|()| None),
        }
    } else {
        fresh_step(tail, target, ctx).map(|()| None)
    }
}

/// The parsed line with substitutions replaced and their values bound.
struct Prepared {
    left: String,
    right: String,
    sources: Vec<(Source, String)>,
}

fn prepare(left: &str, right: &str) -> Option<Prepared> {
    if left.len() + right.len() > MAX_LINE || left.contains('\n') || right.contains('\n') {
        return None;
    }
    let mut sources = vec![];
    let left = substitute(left, &mut sources)?;
    let right = substitute(right, &mut sources)?;
    (math_text(&left) && math_text(&right)).then_some(Prepared { left, right, sources })
}

fn bind(ctx: &mut Ctx, values: &[f64]) {
    for (i, value) in values.iter().enumerate() {
        ctx.vars.insert(placeholder(i), *value);
    }
}

fn editor_core(p: &Prepared, mut ctx: Ctx) -> Option<(String, String)> {
    let mut statements: Vec<&str> = p.left.trim_start().split(';').collect();
    let active = statements.pop()?;
    for text in &statements {
        statement(text, &mut ctx, Mode::Finished).ok()?;
    }
    let tail = statement(active, &mut ctx, Mode::Active).ok()??;

    if tail.bounded && tail.text.is_empty() {
        if !p.right.trim().is_empty() {
            return None;
        }
        let rendered = render(ctx.steps.last()?.value);
        return Some((rendered.clone(), rendered));
    }
    let entry = tail.text.trim_end();
    let needs_operand = entry.ends_with(['(', '+', '-', '*', '/', '^', '%', ',']);
    let numeric_prefix = entry
        .trim_start_matches(['(', '+', '-'])
        .trim_start()
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_digit() || *b == b'.');
    let empty_slot = p
        .right
        .trim_start()
        .bytes()
        .next()
        .is_none_or(|b| b"+-*/%^!,)=;".contains(&b));
    let chained = tail.bounded || !statements.is_empty();
    if needs_operand && empty_slot && (chained || numeric_prefix) {
        let answer = render(ctx.answer?);
        let suffix = operand(&answer);
        return Some((answer, suffix));
    }
    None
}

/// Values for the sources, or `Err(rows)` naming what the shell must resolve.
fn resolve(p: &Prepared, subs: &[String], check: impl Fn(&[f64]) -> bool) -> std::result::Result<Option<Vec<f64>>, Vec<String>> {
    if p.sources.is_empty() {
        return Ok(Some(vec![]));
    }
    if subs.len() < p.sources.len() {
        // Ask the shell to run anything only when the line is a calculation either way.
        let n = p.sources.len();
        if [1.0, 2.0, 0.5].iter().any(|d| check(&vec![*d; n])) {
            return Err(p.sources.iter().map(|(s, _)| s.row()).collect());
        }
        return Ok(None);
    }
    Ok(subs[..p.sources.len()]
        .iter()
        .map(|s| shell_number(s))
        .collect::<Option<Vec<_>>>())
}

#[derive(Default)]
struct Session {
    answer: Option<f64>,
    vars: Vars,
    subs: Vec<String>,
}

impl Session {
    fn ctx(&self, values: &[f64]) -> Ctx {
        let mut ctx = Ctx {
            answer: self.answer,
            vars: self.vars.clone(),
            ..Ctx::default()
        };
        bind(&mut ctx, values);
        ctx
    }
}

enum Outcome<T> {
    Done(T),
    Need(Vec<String>),
    No,
}

fn editor_edit_session(left: &str, right: &str, s: &Session) -> Outcome<(String, String)> {
    let Some(p) = prepare(left, right) else { return Outcome::No };
    match resolve(&p, &s.subs, |v| editor_core(&p, s.ctx(v)).is_some()) {
        Err(rows) => Outcome::Need(rows),
        Ok(None) => Outcome::No,
        Ok(Some(values)) => match editor_core(&p, s.ctx(&values)) {
            Some(edit) => Outcome::Done(edit),
            None => Outcome::No,
        },
    }
}

#[cfg(test)]
fn editor_edit(left: &str, right: &str, answer: Option<f64>) -> Option<(String, String)> {
    let s = Session { answer, ..Session::default() };
    match editor_edit_session(left, right, &s) {
        Outcome::Done(edit) => Some(edit),
        _ => None,
    }
}

fn receipt_core(p: &Prepared, mut ctx: Ctx) -> Option<Ctx> {
    if !p.left.contains('=') {
        return None;
    }
    let mut statements: Vec<&str> = p.left.trim().split(';').collect();
    if statements.last().is_some_and(|s| s.trim().is_empty()) {
        statements.pop();
    }
    let last = statements.pop()?;
    for text in &statements {
        statement(text, &mut ctx, Mode::Finished).ok()?;
    }
    statement(last, &mut ctx, Mode::Last).ok()?;
    (!ctx.steps.is_empty()).then_some(ctx)
}

/// Restore the shell text for placeholders in a step label.
fn unplace(label: &str, p: &Prepared) -> String {
    let mut label = label.to_owned();
    for (i, (_, original)) in p.sources.iter().enumerate().rev() {
        label = label.replace(&format!("({})", placeholder(i)), original);
    }
    label
}

fn receipt_lines(line: &str, s: &Session) -> Outcome<Vec<String>> {
    let Some(p) = prepare(line, "") else { return Outcome::No };
    let values = match resolve(&p, &s.subs, |v| receipt_core(&p, s.ctx(v)).is_some()) {
        Err(rows) => return Outcome::Need(rows),
        Ok(None) => return Outcome::No,
        Ok(Some(values)) => values,
    };
    let Some(ctx) = receipt_core(&p, s.ctx(&values)) else { return Outcome::No };

    let mut out = vec![];
    if let Some(answer) = ctx.answer {
        out.push(format!("ans\t{}", render(answer)));
    }
    for name in &ctx.assigned {
        out.push(format!("var\t{name}\t{}", render(ctx.vars[name])));
    }
    let labels: Vec<String> = ctx.steps.iter().map(|step| unplace(&step.label, &p)).collect();
    let inputs: Vec<String> = p.sources.iter().map(|(_, original)| original.clone()).collect();
    let width = labels
        .iter()
        .chain(&inputs)
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0);
    let digits = ctx.steps.len().to_string().len().max(2);
    for (original, value) in inputs.iter().zip(&values) {
        out.push(format!("r\t{:>digits$}  {original:<width$}  → {}", "in", render(*value)));
    }
    for (i, (step, label)) in ctx.steps.iter().zip(&labels).enumerate() {
        let mut row = format!("r\t{:>digits$}  {label:<width$}  = {}", i + 1, render(step.value));
        if let Some(shown) = &step.shown {
            row.push_str(&format!("   (line shows {shown})"));
        }
        out.push(row);
    }
    Outcome::Done(out)
}

// ------------------------------------------------------------------ commands

/// `[ANSWER] [--var NAME=VALUE]... [--sub VALUE]...`
fn session(args: &[String]) -> Session {
    let mut s = Session::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--var" => {
                if let Some((name, value)) = args.get(i + 1).and_then(|v| v.split_once('=')) {
                    if let (true, Some(value)) = (is_ident(name), shell_number(value)) {
                        s.vars.insert(name.to_owned(), value);
                    }
                }
                i += 2;
            }
            "--sub" => {
                s.subs.push(args.get(i + 1).cloned().unwrap_or_default());
                i += 2;
            }
            value => {
                if i == 0 {
                    s.answer = value.parse().ok().and_then(|n| finite(n).ok());
                }
                i += 1;
            }
        }
    }
    s
}

/// Tab in a shell editor. Exit 0 prints `ANSWER\tINSERTION`; exit 3 prints the `$…` sources
/// the shell must resolve (`var\tNAME` or `cmd\tTEXT`, one per line) before asking again.
pub(crate) fn edit(args: &[String]) -> i32 {
    let Some((left, right)) = crate::util::editor_input(&mut std::io::stdin().lock()) else {
        return 1;
    };
    match editor_edit_session(&left, &right, &session(args)) {
        Outcome::Done((answer, insertion)) => {
            println!("{answer}\t{insertion}");
            0
        }
        Outcome::Need(rows) => {
            println!("{}", rows.join("\n"));
            3
        }
        Outcome::No => 1,
    }
}

/// Enter in a shell editor: the receipt for a whole calculation line. Exit 0 prints
/// `ans\tVALUE`, `var\tNAME\tVALUE` for each assignment and `r\tTEXT` receipt rows.
pub(crate) fn receipt(args: &[String]) -> i32 {
    let Some((line, _)) = crate::util::editor_input(&mut std::io::stdin().lock()) else {
        return 1;
    };
    match receipt_lines(&line, &session(args)) {
        Outcome::Done(rows) => {
            println!("{}", rows.join("\n"));
            0
        }
        Outcome::Need(rows) => {
            println!("{}", rows.join("\n"));
            3
        }
        Outcome::No => 1,
    }
}

pub(crate) fn run(args: &[String]) -> i32 {
    if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("usage: complete-me calc [--last NUMBER] 'EXPRESSION'");
        println!("       complete-me calc --receipt [--last NUMBER] 'x := 2+4=6*x=36-5=31'");
        return if args.is_empty() { 2 } else { 0 };
    }
    let (show_receipt, args) = match args {
        [flag, rest @ ..] if flag == "--receipt" => (true, rest),
        _ => (false, args),
    };
    let (answer, expression) = match args {
        [flag, previous, rest @ ..] if flag == "--last" => {
            let Some(value) = previous.parse().ok().and_then(|n| finite(n).ok()) else {
                eprintln!("complete-me calc: --last needs a finite number");
                return 2;
            };
            (Some(value), rest)
        }
        [flag, rest @ ..] if flag == "--" => (None, rest),
        _ => (None, args),
    };
    let text = expression.join(" ");
    if show_receipt {
        let s = Session { answer, ..Session::default() };
        return match receipt_lines(&text, &s) {
            Outcome::Done(rows) => {
                for row in rows.iter().filter_map(|r| r.strip_prefix("r\t")) {
                    println!("{row}");
                }
                0
            }
            Outcome::Need(_) => {
                eprintln!("complete-me calc: $variables and $(commands) are resolved by the shell hooks");
                2
            }
            Outcome::No => {
                eprintln!("complete-me calc: not a calculation line");
                2
            }
        };
    }
    match evaluate(&text, answer) {
        Ok(value) => {
            println!("{}", render(value));
            0
        }
        Err(error) => {
            eprintln!("complete-me calc: {error}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_and_scientific_functions() {
        for (expression, value) in [
            ("2*34", 68.0),
            ("2^3**2", 512.0),
            ("-2^2", -4.0),
            ("2^-3", 0.125),
            ("3! + 1e-3*4000", 10.0),
            ("sqrt(144) + log(1000, 10)", 15.0),
            ("hypot(3,4) + round(sin(rad(90)))", 6.0),
        ] {
            assert_eq!(evaluate(expression, None), Ok(value), "{expression}");
        }
        assert_eq!(evaluate("ans % 5", Some(68.0)), Ok(3.0));
    }

    #[test]
    fn every_function_and_constant() {
        let close = |expression: &str, want: f64| {
            let got = evaluate(expression, None).unwrap_or_else(|e| panic!("{expression}: {e}"));
            assert!((got - want).abs() < 1e-12, "{expression}: {got} != {want}");
        };
        close("cbrt(27)", 3.0);
        close("abs(-2.5)", 2.5);
        close("sin(0) + cos(0) + tan(0)", 1.0);
        close("asin(1) - pi/2", 0.0);
        close("acos(1) + atan(0)", 0.0);
        close("atan(1, 1) - pi/4", 0.0);
        close("deg(pi) + rad(180) - pi", 180.0);
        close("ln(e) + log(100) + exp(0)", 4.0);
        close("floor(2.7) + ceil(2.1) + round(2.5)", 8.0);
        close("min(3, 4) + max(3, 4) + pow(2, 10)", 1031.0);
        close("fact(5) + 4!", 144.0);
        close("tau - 2*pi", 0.0);
        close("+3 - -2 + .5 + 1.5e2 + 2E-1", 155.7);
        for bad in ["sqrt(4", "min(1)", "sin(1, 2)", "fact(2.5)", "(-1)!", "1e", "pi(2)"] {
            assert!(evaluate(bad, None).is_err(), "{bad}");
        }
        assert_eq!(evaluate("ans", None), Err("no previous answer"));
    }

    #[test]
    fn numbers_render_compactly() {
        assert_eq!(render(0.0), "0");
        assert_eq!(render(-0.0), "0");
        assert_eq!(render(68.0), "68");
        assert_eq!(render(1e20), "1e20");
        assert_eq!(render(1.5e-9), "1.5e-9");
        assert_eq!(operand("-3"), "(-3)");
        assert_eq!(operand("3"), "3");
    }

    #[test]
    fn line_shapes_that_are_not_calculations() {
        let s = Session::default();
        for line in ["x:=", "2 := 3=", "pi:=3=", "a:=b:=1=", "1+1=2 x:=3 y:=4=", "1=;", ";=", "`unterminated=", "$(=", "${bad name}=", "$=", "${}="] {
            assert!(!matches!(editor_edit_session(line, "", &s), Outcome::Done(_)), "{line}");
        }
        // A line longer than the limit, or spanning lines, is never a calculation.
        assert!(matches!(editor_edit_session(&format!("{}=", "1+".repeat(3000) + "1"), "", &s), Outcome::No));
        assert!(matches!(editor_edit_session("1+1\n=", "", &s), Outcome::No));
        // Text to the right of the cursor must not be part of an expression.
        assert!(matches!(editor_edit_session("2+4=", "7", &s), Outcome::No));
        assert!(matches!(editor_edit_session("2+4=6*", "foo", &s), Outcome::No));
        // `…=6=` repeats the answer as a step of its own.
        assert_eq!(rows("2+4=6=", &s)[0], "ans\t6");
        // A finished statement can be a chain too.
        assert_eq!(rows("2+4=6; ans*2=", &s)[0], "ans\t12");
    }

    #[test]
    fn rejects_errors_without_any_shell_semantics() {
        for expression in [
            "",
            "2 3",
            "1/0",
            "sqrt(-1)",
            "171!",
            "1e999",
            "4 + foo(3)",
            "1 + (2",
            "5 + name",
        ] {
            assert!(evaluate(expression, None).is_err(), "{expression}");
        }
        assert!(evaluate(&"(".repeat(51), None).is_err());
        assert!(evaluate(&"2".repeat(513), None).is_err());
    }

    #[test]
    fn inserts_results_and_chains_answers_only_in_math_slots() {
        assert_eq!(
            editor_edit("2*34=", "", None),
            Some(("68".into(), "68".into()))
        );
        assert_eq!(
            editor_edit("2*34=68 (", "/3)^2=", None),
            Some(("68".into(), "68".into()))
        );
        assert_eq!(
            editor_edit("2*34=68 (68/3)^", "=", None),
            Some(("68".into(), "68".into()))
        );
        assert_eq!(
            editor_edit("2*34=68 (68/3)^2=", "", None).unwrap().0,
            render((68.0_f64 / 3.0).powf(2.0))
        );
        assert_eq!(editor_edit("ans+3=", "", Some(4.0)).unwrap().0, "7");
        assert_eq!(editor_edit("2^", "", Some(-3.0)).unwrap().1, "(-3)");
        // The answer written after the last `=` is what Tab inserts.
        assert_eq!(editor_edit("2*34=69 (", "", None).unwrap().0, "69");
        for line in ["git config value=", "echo 2*34=", "(", "1/0=", "FOO=", "x=5*", "a == b="] {
            assert!(editor_edit(line, "", Some(68.0)).is_none(), "{line}");
        }
    }

    /// Type `text`, pressing Tab at each `⇥`, the way the shells drive `_calc-edit`.
    fn type_line(keys: &str) -> (String, Vec<String>) {
        let mut line = String::new();
        let mut tabs = vec![];
        for (i, part) in keys.split('⇥').enumerate() {
            if i > 0 {
                let (answer, insertion) = editor_edit(&line, "", None).unwrap_or_else(|| panic!("Tab at {line:?}"));
                tabs.push(answer);
                line.push_str(&insertion);
            }
            line.push_str(part);
        }
        (line, tabs)
    }

    #[test]
    fn tab_after_every_equals_and_operator_chains_without_limit() {
        assert_eq!(
            type_line("2+4=⇥*⇥=⇥-5=⇥"),
            ("2+4=6*6=36-5=31".into(), vec!["6".into(), "6".into(), "36".into(), "31".into()])
        );
        assert_eq!(type_line("5+5=⇥+⇥=⇥").0, "5+5=10+10=20");
        // A negative answer is one operand: (-3)^2, not -(3^2).
        assert_eq!(type_line("2-5=⇥^2=⇥").0, "2-5=-3^2=9");
        assert_eq!(type_line("2-5=⇥*⇥=⇥").0, "2-5=-3*(-3)=9");
        // Precision is kept between steps, not re-read from the printed digits.
        let (_, tabs) = type_line("1/3=⇥*3=⇥");
        assert_eq!(tabs[1], "1");
    }

    #[test]
    fn variables_assign_and_read_inside_the_chain() {
        assert_eq!(type_line("x:=2+4=⇥*x=⇥").0, "x:=2+4=6*x=36");
        assert_eq!(type_line("rate=0.5; 10*rate=⇥").0, "rate=0.5; 10*rate=5");
        assert_eq!(type_line("x=2+4=⇥*x=⇥").0, "x=2+4=6*x=36");
        let s = Session {
            vars: Vars::from([("tax".into(), 0.25)]),
            ..Session::default()
        };
        match editor_edit_session("100*tax=", "", &s) {
            Outcome::Done((answer, _)) => assert_eq!(answer, "25"),
            _ => panic!("stored variable"),
        }
    }

    #[test]
    fn shell_values_are_requested_only_for_calculation_lines() {
        let s = Session::default();
        match editor_edit_session("$(wc -l < f)*2=", "", &s) {
            Outcome::Need(rows) => assert_eq!(rows, ["cmd\twc -l < f"]),
            _ => panic!("expected a request"),
        }
        match editor_edit_session("${n}+$n*$(echo 'a)b')=", "", &s) {
            Outcome::Need(rows) => assert_eq!(rows, ["var\tn", "cmd\techo 'a)b'"]),
            _ => panic!("expected a request"),
        }
        let with = Session { subs: vec!["  42 f\n".into()], ..Session::default() };
        match editor_edit_session("$(wc -l < f)*2=", "", &with) {
            Outcome::Done((answer, _)) => assert_eq!(answer, "84"),
            _ => panic!("expected an answer"),
        }
        // Never run anything for a line that is not a calculation.
        for line in ["echo $(rm -rf x)=", "git commit -m $(date)=", "x=$(cat f)", "$(make)", "`id` foo="] {
            assert!(
                matches!(editor_edit_session(line, "", &s), Outcome::No),
                "{line}"
            );
        }
        assert!(matches!(editor_edit_session("$((2+3))*2=", "", &s), Outcome::Done(_)));
        for (output, value) in [("Total: 42 items", 42.0), ("Size: 1.2 GB", 1.2), ("x86_64 -3 left", -3.0), ("  7\n", 7.0)] {
            assert_eq!(shell_number(output), Some(value), "{output}");
        }
        let bad = Session { subs: vec!["hello".into()], ..Session::default() };
        assert!(matches!(editor_edit_session("$x+1=", "", &bad), Outcome::No));
    }

    fn rows(line: &str, s: &Session) -> Vec<String> {
        match receipt_lines(line, s) {
            Outcome::Done(rows) => rows,
            _ => panic!("no receipt for {line}"),
        }
    }

    #[test]
    fn receipt_numbers_every_step_and_keeps_assignments() {
        let s = Session::default();
        assert_eq!(
            rows("2+4=6*6=36-5=31", &s),
            [
                "ans\t31",
                "r\t 1  2+4   = 6",
                "r\t 2  6*6   = 36",
                "r\t 3  36-5  = 31",
            ]
        );
        let r = rows("x:=2+4=6*x=36", &s);
        assert!(r.contains(&"var\tx\t6".to_owned()), "{r:?}");
        assert!(r.contains(&"r\t 1  x := 2+4  = 6".to_owned()), "{r:?}");
        // An answer edited by hand is flagged, and the chain continues from what is shown.
        let r = rows("2+4=7*2=", &s);
        assert!(r[1].ends_with("= 6   (line shows 7)"), "{r:?}");
        assert_eq!(r[0], "ans\t14");
        // An unfinished last step is still worked out.
        assert_eq!(rows("2+4=6*6", &s)[0], "ans\t36");
        let with = Session { subs: vec!["42".into()], ..Session::default() };
        let r = rows("$(wc -l < f)*2=84", &with);
        assert_eq!(r[1], "r\tin  $(wc -l < f)    → 42");
        assert_eq!(r[2], "r\t 1  $(wc -l < f)*2  = 84");
    }

    #[test]
    fn enter_leaves_ordinary_commands_alone() {
        let s = Session {
            vars: Vars::from([("x".into(), 1.0)]),
            ..Session::default()
        };
        for line in [
            "x=5",
            "FOO=1 cmd",
            "git config a=b",
            "2+2",
            "export A=1",
            "[ 1 = 1 ]",
            "a == b",
            "make -j8=",
            "x=$(cat f)",
            "",
        ] {
            assert!(matches!(receipt_lines(line, &s), Outcome::No), "{line}");
        }
        assert!(matches!(receipt_lines("x:=5", &s), Outcome::Done(_)));
    }
}
