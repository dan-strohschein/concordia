//! Godot's shader preprocessor: `#include` (relative or `res://`), object- and function-like
//! `#define`s (with `##`), `#undef`, and `#if`/`#ifdef`/`#ifndef`/`#elif`/`#else`/`#endif`. The
//! result is one token list; every token keeps its own file and line (macro output takes the
//! use's).

use std::collections::BTreeMap;

use super::error::{At, ShaderProblem};
use super::lexer::{Tok, Token, lex_line, strip_comments};

/// How deep `#include`s may nest.
const MAX_INCLUDE_DEPTH: usize = 16;
/// How deep macros may expand inside each other.
const MAX_EXPANSION_DEPTH: usize = 64;
/// The most tokens a shader may expand to (hostile input can't grow without bound).
const MAX_TOKENS: usize = 2_000_000;

/// A preprocessed shader: its files (the shader first, then each include once) and its tokens.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Source {
    /// `res://` paths (or the name given for the shader), by `At::file`.
    pub files: Vec<String>,
    /// The tokens after preprocessing.
    pub tokens: Vec<Token>,
}

/// A macro: its parameters (`None`: object-like) and its body.
#[derive(Debug, Clone, PartialEq)]
struct Macro {
    params: Option<Vec<String>>,
    body: Vec<Token>,
}

/// What the directive pass yields, in order: tokens and macro table changes.
#[derive(Debug, Clone)]
enum Item {
    Tok(Token),
    Define(String, Macro),
    Undef(String),
}

/// Preprocesses `code` (the shader `file`); `load` reads an include by its `res://` path.
pub fn preprocess(
    code: &str,
    file: &str,
    load: &dyn Fn(&str) -> Option<String>,
) -> Result<Source, ShaderProblem> {
    let mut pass = Directives {
        files: vec![file.to_owned()],
        macros: BTreeMap::new(),
        items: Vec::new(),
        load,
    };
    pass.file(code, 0, 0)?;
    let tokens = expand(pass.items)?;
    Ok(Source {
        files: pass.files,
        tokens,
    })
}

/// One conditional block: whether its lines are kept, whether a branch was taken, and whether
/// the enclosing block is active.
#[derive(Debug, Clone, Copy)]
struct Cond {
    active: bool,
    taken: bool,
    parent: bool,
}

struct Directives<'l> {
    files: Vec<String>,
    macros: BTreeMap<String, Macro>,
    items: Vec<Item>,
    load: &'l dyn Fn(&str) -> Option<String>,
}

impl Directives<'_> {
    /// Every line of file `index`.
    fn file(&mut self, code: &str, index: u16, depth: usize) -> Result<(), ShaderProblem> {
        let code = strip_comments(code);
        let mut stack: Vec<Cond> = Vec::new();
        let mut lines = code.split('\n').enumerate().peekable();
        while let Some((n, first)) = lines.next() {
            let line = u32::try_from(n + 1).unwrap_or(u32::MAX);
            let mut text = first.trim_end_matches('\r').to_owned();
            while text.ends_with('\\') {
                text.pop();
                match lines.next() {
                    Some((_, more)) => text.push_str(more.trim_end_matches('\r')),
                    None => break,
                }
            }
            let at = At {
                file: index,
                line,
                col: 1,
            };
            let active = stack.last().is_none_or(|c| c.active);
            match text.trim_start().strip_prefix('#') {
                Some(directive) => self.directive(directive, at, &mut stack, active, depth)?,
                None if active => {
                    for t in lex_line(&text, index, line)? {
                        self.push(Item::Tok(t), at)?;
                    }
                }
                None => {}
            }
        }
        match stack.is_empty() {
            true => Ok(()),
            false => Err(ShaderProblem::new(
                At {
                    file: index,
                    line: u32::try_from(code.lines().count()).unwrap_or(u32::MAX),
                    col: 1,
                },
                "#if without #endif",
            )),
        }
    }

    fn push(&mut self, item: Item, at: At) -> Result<(), ShaderProblem> {
        if self.items.len() >= MAX_TOKENS {
            return Err(ShaderProblem::new(at, "the shader is too long"));
        }
        self.items.push(item);
        Ok(())
    }

    /// One directive (the text after `#`).
    fn directive(
        &mut self,
        text: &str,
        at: At,
        stack: &mut Vec<Cond>,
        active: bool,
        depth: usize,
    ) -> Result<(), ShaderProblem> {
        let text = text.trim_start();
        let name_len = text
            .bytes()
            .position(|b| !b.is_ascii_alphabetic())
            .unwrap_or(text.len());
        let (name, rest) = text.split_at(name_len);
        let rest = rest.trim();
        match name {
            "ifdef" | "ifndef" => {
                let defined = self.macros.contains_key(rest.trim());
                let truth = defined == (name == "ifdef");
                stack.push(Cond {
                    active: active && truth,
                    taken: truth,
                    parent: active,
                });
            }
            "if" => {
                let truth = active && self.condition(rest, at)?;
                stack.push(Cond {
                    active: truth,
                    taken: truth,
                    parent: active,
                });
            }
            "elif" => {
                let top = stack
                    .last()
                    .copied()
                    .ok_or_else(|| ShaderProblem::new(at, "#elif without #if"))?;
                let truth = top.parent && !top.taken && self.condition(rest, at)?;
                if let Some(c) = stack.last_mut() {
                    c.active = truth;
                    c.taken |= truth;
                }
            }
            "else" => {
                let c = stack
                    .last_mut()
                    .ok_or_else(|| ShaderProblem::new(at, "#else without #if"))?;
                c.active = c.parent && !c.taken;
                c.taken = true;
            }
            "endif" => {
                stack
                    .pop()
                    .ok_or_else(|| ShaderProblem::new(at, "#endif without #if"))?;
            }
            _ if !active => {}
            "define" => self.define(rest, at)?,
            "undef" => {
                self.macros.remove(rest);
                self.push(Item::Undef(rest.to_owned()), at)?;
            }
            "include" => self.include(rest, at, depth)?,
            "error" => return Err(ShaderProblem::new(at, format!("#error {rest}"))),
            "pragma" | "" => {}
            other => {
                return Err(ShaderProblem::new(
                    at,
                    format!("unknown preprocessor directive #{other}"),
                ));
            }
        }
        Ok(())
    }

    /// `#define NAME body` or `#define NAME(a, b) body` (no space before the parenthesis).
    fn define(&mut self, rest: &str, at: At) -> Result<(), ShaderProblem> {
        let name_len = rest
            .bytes()
            .position(|b| !(b.is_ascii_alphanumeric() || b == b'_'))
            .unwrap_or(rest.len());
        let (name, after) = rest.split_at(name_len);
        if name.is_empty() || name.as_bytes()[0].is_ascii_digit() {
            return Err(ShaderProblem::new(at, "#define needs a name"));
        }
        let (params, body) = match after.strip_prefix('(') {
            Some(list) => {
                let (list, body) = list
                    .split_once(')')
                    .ok_or_else(|| ShaderProblem::new(at, "#define: unclosed parameter list"))?;
                let params = list
                    .split(',')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned)
                    .collect();
                (Some(params), body)
            }
            None => (None, after),
        };
        let body = lex_line(body, at.file, at.line)?;
        let m = Macro { params, body };
        self.macros.insert(name.to_owned(), m.clone());
        self.push(Item::Define(name.to_owned(), m), at)
    }

    /// `#include "path"`: the file's lines in place, relative to the including file or `res://`.
    fn include(&mut self, rest: &str, at: At, depth: usize) -> Result<(), ShaderProblem> {
        let path = rest
            .trim()
            .strip_prefix('"')
            .and_then(|r| r.strip_suffix('"'))
            .ok_or_else(|| ShaderProblem::new(at, "#include needs a quoted path"))?;
        if depth >= MAX_INCLUDE_DEPTH {
            return Err(ShaderProblem::new(at, "#include nests too deeply"));
        }
        let from = self
            .files
            .get(usize::from(at.file))
            .cloned()
            .unwrap_or_default();
        let resolved = resolve_include(&from, path)
            .ok_or_else(|| ShaderProblem::new(at, format!("#include \"{path}\": bad path")))?;
        let code = (self.load)(&resolved).ok_or_else(|| {
            ShaderProblem::new(at, format!("#include \"{path}\": {resolved} can't be read"))
                .about("include")
        })?;
        let index = u16::try_from(self.files.len())
            .map_err(|_| ShaderProblem::new(at, "too many included files"))?;
        self.files.push(resolved);
        self.file(&code, index, depth + 1)
    }

    /// An `#if` expression's truth: `defined(X)`, integers, macros and C operators.
    fn condition(&self, text: &str, at: At) -> Result<bool, ShaderProblem> {
        let tokens = lex_line(text, at.file, at.line)?;
        let mut resolved = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i].ident() == Some("defined") {
                let (name, used) = defined_operand(&tokens[i + 1..])
                    .ok_or_else(|| ShaderProblem::new(at, "defined needs a name"))?;
                let value = i64::from(self.macros.contains_key(name));
                resolved.push(int_token(value, at));
                i += 1 + used;
                continue;
            }
            resolved.push(tokens[i].clone());
            i += 1;
        }
        let expanded = expand_with(&self.macros, resolved)?;
        let mut eval = CondEval {
            tokens: &expanded,
            pos: 0,
            at,
        };
        let value = eval.or()?;
        match eval.pos == expanded.len() {
            true => Ok(value != 0),
            false => Err(ShaderProblem::new(at, "#if: unexpected tokens")),
        }
    }
}

/// The name `defined` tests (`defined X` or `defined(X)`) and how many tokens it took.
fn defined_operand(rest: &[Token]) -> Option<(&str, usize)> {
    match rest.first()? {
        t if t.is("(") => {
            let name = rest.get(1)?.ident()?;
            rest.get(2).filter(|t| t.is(")"))?;
            Some((name, 3))
        }
        t => Some((t.ident()?, 1)),
    }
}

fn int_token(value: i64, at: At) -> Token {
    Token {
        tok: Tok::Int {
            value,
            unsigned: false,
        },
        at,
    }
}

/// `path` as included from the `res://` file `from`.
pub fn resolve_include(from: &str, path: &str) -> Option<String> {
    let joined = match path.strip_prefix("res://") {
        Some(rest) => rest.to_owned(),
        None => {
            let base = from.strip_prefix("res://").unwrap_or(from);
            let dir = base.rsplit_once('/').map_or("", |(d, _)| d);
            match dir.is_empty() {
                true => path.to_owned(),
                false => format!("{dir}/{path}"),
            }
        }
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| format!("res://{}", parts.join("/")))
}

/// The tokens with every macro expanded, applying definitions in order.
fn expand(items: Vec<Item>) -> Result<Vec<Token>, ShaderProblem> {
    let mut macros = BTreeMap::new();
    let mut out = Vec::new();
    let mut pending: Vec<Token> = Vec::new();
    for item in items {
        match item {
            Item::Tok(t) => pending.push(t),
            Item::Define(name, m) => {
                out.extend(expand_with(&macros, std::mem::take(&mut pending))?);
                macros.insert(name, m);
            }
            Item::Undef(name) => {
                out.extend(expand_with(&macros, std::mem::take(&mut pending))?);
                macros.remove(&name);
            }
        }
    }
    out.extend(expand_with(&macros, pending)?);
    Ok(out)
}

/// `tokens` with `macros` expanded.
fn expand_with(
    macros: &BTreeMap<String, Macro>,
    tokens: Vec<Token>,
) -> Result<Vec<Token>, ShaderProblem> {
    let mut out = Vec::with_capacity(tokens.len());
    Expander {
        macros,
        hidden: Vec::new(),
        produced: 0,
    }
    .run(&tokens, &mut out)?;
    Ok(out)
}

struct Expander<'m> {
    macros: &'m BTreeMap<String, Macro>,
    /// Macros being expanded (not expanded again inside themselves).
    hidden: Vec<String>,
    /// Tokens produced so far, arguments included (bounded by `MAX_TOKENS`).
    produced: usize,
}

impl Expander<'_> {
    fn run(&mut self, tokens: &[Token], out: &mut Vec<Token>) -> Result<(), ShaderProblem> {
        let mut i = 0;
        while i < tokens.len() {
            let t = &tokens[i];
            self.produced += 1;
            if self.produced > MAX_TOKENS {
                return Err(ShaderProblem::new(t.at, "macro expansion is too large"));
            }
            let found = t
                .ident()
                .filter(|n| !self.hidden.iter().any(|h| h == n))
                .and_then(|n| Some((n, self.macros.get(n)?)));
            let Some((name, m)) = found else {
                out.push(t.clone());
                i += 1;
                continue;
            };
            if self.hidden.len() >= MAX_EXPANSION_DEPTH {
                return Err(ShaderProblem::new(t.at, "macro expansion is too large"));
            }
            let body = match &m.params {
                None => {
                    i += 1;
                    m.body.clone()
                }
                Some(params) => {
                    if !tokens.get(i + 1).is_some_and(|n| n.is("(")) {
                        out.push(t.clone());
                        i += 1;
                        continue;
                    }
                    let (args, used) = arguments(&tokens[i + 2..], t.at)?;
                    i += 2 + used;
                    self.substitute(params, &m.body, args, t.at)?
                }
            };
            let body = paste(relocate(body, t.at));
            self.hidden.push(name.to_owned());
            self.run(&body, out)?;
            self.hidden.pop();
        }
        Ok(())
    }

    /// The body with each parameter replaced by its (expanded) argument.
    fn substitute(
        &mut self,
        params: &[String],
        body: &[Token],
        args: Vec<Vec<Token>>,
        at: At,
    ) -> Result<Vec<Token>, ShaderProblem> {
        let args = match (params.len(), args.len()) {
            (0, 1) if args[0].is_empty() => Vec::new(),
            (p, a) if p == a => args,
            (p, a) => {
                return Err(ShaderProblem::new(
                    at,
                    format!("macro takes {p} arguments, given {a}"),
                ));
            }
        };
        let mut expanded = Vec::with_capacity(args.len());
        for arg in args {
            let mut e = Vec::new();
            self.run(&arg, &mut e)?;
            expanded.push(e);
        }
        let mut out = Vec::new();
        for t in body {
            match t.ident().and_then(|n| params.iter().position(|p| p == n)) {
                Some(k) => out.extend(expanded[k].iter().cloned()),
                None => out.push(t.clone()),
            }
        }
        Ok(out)
    }
}

/// A function-like macro's arguments (the tokens after its `(`) and how many tokens they took,
/// the closing parenthesis included.
fn arguments(tokens: &[Token], at: At) -> Result<(Vec<Vec<Token>>, usize), ShaderProblem> {
    let mut args = vec![Vec::new()];
    let mut depth = 0usize;
    for (i, t) in tokens.iter().enumerate() {
        match &t.tok {
            Tok::Punct("(") => depth += 1,
            Tok::Punct(")") if depth == 0 => return Ok((args, i + 1)),
            Tok::Punct(")") => depth -= 1,
            Tok::Punct(",") if depth == 0 => {
                args.push(Vec::new());
                continue;
            }
            _ => {}
        }
        if let Some(last) = args.last_mut() {
            last.push(t.clone());
        }
    }
    Err(ShaderProblem::new(at, "unclosed macro arguments"))
}

/// Tokens moved to the macro's use.
fn relocate(tokens: Vec<Token>, at: At) -> Vec<Token> {
    tokens.into_iter().map(|t| Token { at, ..t }).collect()
}

/// `a ## b` pasted into one identifier or number.
fn paste(tokens: Vec<Token>) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let joins = tokens[i].is("#") && tokens.get(i + 1).is_some_and(|t| t.is("#"));
        if joins && let (Some(left), Some(right)) = (out.pop(), tokens.get(i + 2)) {
            let text = format!("{}{}", spell(&left.tok), spell(&right.tok));
            let tok = lex_line(&text, left.at.file, left.at.line)
                .ok()
                .filter(|v| v.len() == 1)
                .map_or(Tok::Ident(text), |mut v| v.remove(0).tok);
            out.push(Token { tok, at: left.at });
            i += 3;
            continue;
        }
        out.push(tokens[i].clone());
        i += 1;
    }
    out
}

/// A token as text (for pasting).
fn spell(tok: &Tok) -> String {
    match tok {
        Tok::Ident(s) => s.clone(),
        Tok::Float(f) => f.to_string(),
        Tok::Int { value, unsigned } => format!("{value}{}", if *unsigned { "u" } else { "" }),
        Tok::Str(s) => format!("\"{s}\""),
        Tok::Punct(p) => (*p).to_owned(),
    }
}

/// Evaluates an `#if` expression (identifiers left after expansion are 0).
struct CondEval<'t> {
    tokens: &'t [Token],
    pos: usize,
    at: At,
}

impl CondEval<'_> {
    fn peek_is(&self, p: &str) -> bool {
        self.tokens.get(self.pos).is_some_and(|t| t.is(p))
    }

    fn eat(&mut self, p: &str) -> bool {
        let yes = self.peek_is(p);
        self.pos += usize::from(yes);
        yes
    }

    fn or(&mut self) -> Result<i64, ShaderProblem> {
        let mut v = self.and()?;
        while self.eat("||") {
            let r = self.and()?;
            v = i64::from(v != 0 || r != 0);
        }
        Ok(v)
    }

    fn and(&mut self) -> Result<i64, ShaderProblem> {
        let mut v = self.compare()?;
        while self.eat("&&") {
            let r = self.compare()?;
            v = i64::from(v != 0 && r != 0);
        }
        Ok(v)
    }

    fn compare(&mut self) -> Result<i64, ShaderProblem> {
        let mut v = self.sum()?;
        loop {
            let op = ["==", "!=", "<=", ">=", "<", ">"]
                .into_iter()
                .find(|p| self.peek_is(p));
            let Some(op) = op else { return Ok(v) };
            self.pos += 1;
            let r = self.sum()?;
            v = i64::from(match op {
                "==" => v == r,
                "!=" => v != r,
                "<=" => v <= r,
                ">=" => v >= r,
                "<" => v < r,
                _ => v > r,
            });
        }
    }

    fn sum(&mut self) -> Result<i64, ShaderProblem> {
        let mut v = self.product()?;
        loop {
            if self.eat("+") {
                v = v.wrapping_add(self.product()?);
            } else if self.eat("-") {
                v = v.wrapping_sub(self.product()?);
            } else {
                return Ok(v);
            }
        }
    }

    fn product(&mut self) -> Result<i64, ShaderProblem> {
        let mut v = self.unary()?;
        loop {
            if self.eat("*") {
                v = v.wrapping_mul(self.unary()?);
            } else if self.eat("/") {
                let r = self.unary()?;
                v = v.checked_div(r).unwrap_or(0);
            } else if self.eat("%") {
                let r = self.unary()?;
                v = v.checked_rem(r).unwrap_or(0);
            } else {
                return Ok(v);
            }
        }
    }

    fn unary(&mut self) -> Result<i64, ShaderProblem> {
        if self.eat("!") {
            return Ok(i64::from(self.unary()? == 0));
        }
        if self.eat("-") {
            return Ok(self.unary()?.wrapping_neg());
        }
        if self.eat("(") {
            let v = self.or()?;
            return match self.eat(")") {
                true => Ok(v),
                false => Err(ShaderProblem::new(self.at, "#if: missing `)`")),
            };
        }
        let t = self
            .tokens
            .get(self.pos)
            .ok_or_else(|| ShaderProblem::new(self.at, "#if: expression ends early"))?;
        self.pos += 1;
        match &t.tok {
            Tok::Int { value, .. } => Ok(*value),
            Tok::Float(f) => Ok(*f as i64),
            Tok::Ident(n) if n == "true" => Ok(1),
            Tok::Ident(_) => Ok(0),
            _ => Err(ShaderProblem::new(t.at, "#if: unexpected token")),
        }
    }
}
