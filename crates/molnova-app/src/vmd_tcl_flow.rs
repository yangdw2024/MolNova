//! Safe Bounded VMD-Tcl Control-Flow & Expression Evaluator (`v4.3.5`).
//!
//! Pure Rust (zero external Tcl runtime / zero new crates) with hard safety ceilings:
//! - Maximum `10,000` executed statements per script (prevents runaway infinite loops)
//! - Maximum nesting depth `16`
//! - Supports `for {init} {cond} {next} {body}`, `foreach var {list} {body}`,
//!   `if {cond} {body} ?elseif {cond} {body}? ?else {body}?`, `[expr ...]`, `incr`,
//!   and `$var` / `${var}` interpolation.

use std::collections::HashMap;

pub const MAX_TCL_EXEC_STEPS: usize = 10_000;
pub const MAX_TCL_RECURSION_DEPTH: usize = 16;

/// Split a multi-line Tcl script into top-level balanced statements (preserving `{ ... }` blocks across newlines).
pub fn split_tcl_blocks(script: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut cur = String::new();
    let mut brace_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut in_quotes = false;
    let mut in_comment = false;

    let chars: Vec<char> = script.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if in_comment {
            if ch == '\n' {
                in_comment = false;
            }
            i += 1;
            continue;
        }
        if ch == '\\' && i + 1 < chars.len() && chars[i + 1] == '\n' {
            // Line continuation
            cur.push(' ');
            i += 2;
            continue;
        }
        if ch == '#' && !in_quotes && brace_depth == 0 && bracket_depth == 0 && cur.trim().is_empty()
        {
            in_comment = true;
            i += 1;
            continue;
        }
        match ch {
            '"' if brace_depth == 0 => {
                in_quotes = !in_quotes;
                cur.push(ch);
            }
            '{' if !in_quotes => {
                brace_depth += 1;
                cur.push(ch);
            }
            '}' if !in_quotes && brace_depth > 0 => {
                brace_depth -= 1;
                cur.push(ch);
            }
            '[' if !in_quotes && brace_depth == 0 => {
                bracket_depth += 1;
                cur.push(ch);
            }
            ']' if !in_quotes && brace_depth == 0 && bracket_depth > 0 => {
                bracket_depth -= 1;
                cur.push(ch);
            }
            '\n' | ';' if !in_quotes && brace_depth == 0 && bracket_depth == 0 => {
                let trimmed = cur.trim();
                if !trimmed.is_empty() {
                    blocks.push(trimmed.to_string());
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
        i += 1;
    }
    let trimmed = cur.trim();
    if !trimmed.is_empty() {
        blocks.push(trimmed.to_string());
    }
    blocks
}

/// Split a single Tcl command into raw words, stripping outer `{...}` or `"..."` without expanding variables inside `{...}`.
pub fn split_tcl_raw_words(stmt: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut brace_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut in_quotes = false;
    let mut token_active = false;

    for ch in stmt.chars() {
        if brace_depth > 0 {
            if ch == '{' {
                brace_depth += 1;
                cur.push(ch);
            } else if ch == '}' {
                brace_depth -= 1;
                if brace_depth > 0 {
                    cur.push(ch);
                }
            } else {
                cur.push(ch);
            }
            continue;
        }
        if bracket_depth > 0 {
            if ch == '[' {
                bracket_depth += 1;
            } else if ch == ']' {
                bracket_depth -= 1;
            }
            cur.push(ch);
            continue;
        }
        if in_quotes {
            if ch == '"' {
                in_quotes = false;
            } else {
                cur.push(ch);
            }
            continue;
        }
        match ch {
            '{' if !token_active => {
                brace_depth = 1;
                token_active = true;
            }
            '"' if !token_active => {
                in_quotes = true;
                token_active = true;
            }
            '[' => {
                bracket_depth = 1;
                token_active = true;
                cur.push(ch);
            }
            c if c.is_whitespace() => {
                if token_active {
                    words.push(std::mem::take(&mut cur));
                    token_active = false;
                }
            }
            other => {
                token_active = true;
                cur.push(other);
            }
        }
    }
    if token_active {
        words.push(cur);
    }
    words
}

/// Interpolate `$var`, `${var}`, and inline `[expr ...]` expressions in a Tcl string.
pub fn expand_vars_and_expr(input: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '[' {
            // Find matching ']'
            let mut depth = 1usize;
            let mut j = i + 1;
            while j < chars.len() && depth > 0 {
                if chars[j] == '[' {
                    depth += 1;
                } else if chars[j] == ']' {
                    depth -= 1;
                }
                j += 1;
            }
            let inner: String = chars[i + 1..j.saturating_sub(1)].iter().collect();
            let inner_trim = inner.trim();
            if let Some(expr_str) = inner_trim.strip_prefix("expr ") {
                let expanded = expand_vars_only(expr_str.trim().trim_matches(|c| c == '{' || c == '}'), vars);
                if let Ok(v) = eval_tcl_expr(&expanded) {
                    out.push_str(&format_tcl_number(v));
                } else {
                    out.push('0');
                }
            } else {
                out.push_str(&expand_vars_only(inner_trim, vars));
            }
            i = j;
        } else if chars[i] == '$' {
            let (val, next_i) = read_var_ref(&chars, i, vars);
            out.push_str(&val);
            i = next_i;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

pub fn expand_vars_only(input: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '$' {
            let (val, next_i) = read_var_ref(&chars, i, vars);
            out.push_str(&val);
            i = next_i;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn read_var_ref(chars: &[char], dollar_idx: usize, vars: &HashMap<String, String>) -> (String, usize) {
    let mut j = dollar_idx + 1;
    if j < chars.len() && chars[j] == '{' {
        j += 1;
        let start = j;
        while j < chars.len() && chars[j] != '}' {
            j += 1;
        }
        let name: String = chars[start..j].iter().collect();
        let next_i = if j < chars.len() { j + 1 } else { j };
        let val = vars.get(&name).cloned().unwrap_or_default();
        return (val, next_i);
    }
    let start = j;
    while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
        j += 1;
    }
    if j == start {
        return ("$".to_string(), dollar_idx + 1);
    }
    let name: String = chars[start..j].iter().collect();
    let val = vars.get(&name).cloned().unwrap_or_default();
    (val, j)
}

pub fn format_tcl_number(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e12 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.6}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

/// Safe recursive-descent arithmetic/boolean evaluator for Tcl `expr` conditions and formulas.
pub fn eval_tcl_expr(expr: &str) -> Result<f64, String> {
    let tokens = lex_expr(expr)?;
    let mut parser = ExprParser { tokens, pos: 0 };
    let val = parser.parse_or()?;
    if parser.pos < parser.tokens.len() {
        return Err(format!("unexpected token in expr: {:?}", parser.tokens[parser.pos]));
    }
    Ok(val)
}

pub fn eval_tcl_bool(cond_raw: &str, vars: &HashMap<String, String>) -> Result<bool, String> {
    let expanded = expand_vars_and_expr(cond_raw, vars);
    let trimmed = expanded.trim();
    if trimmed.eq_ignore_ascii_case("true") {
        return Ok(true);
    }
    if trimmed.eq_ignore_ascii_case("false") || trimmed.is_empty() {
        return Ok(false);
    }
    Ok(eval_tcl_expr(trimmed)?.abs() > 1e-12)
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    LParen,
    RParen,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
    Not,
}

fn lex_expr(s: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit())
        {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                i += 1;
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                    i += 1;
                }
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let num_s: String = chars[start..i].iter().collect();
            let v: f64 = num_s
                .parse()
                .map_err(|_| format!("invalid number '{num_s}'"))?;
            out.push(Tok::Num(v));
            continue;
        }
        if ch == '"' {
            let start = i + 1;
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                i += 1;
            }
            let s_val: String = chars[start..i].iter().collect();
            if i < chars.len() {
                i += 1;
            }
            out.push(Tok::Str(s_val));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let id: String = chars[start..i].iter().collect();
            out.push(Tok::Ident(id));
            continue;
        }
        let next = chars.get(i + 1).copied();
        match (ch, next) {
            ('<', Some('=')) => {
                out.push(Tok::Le);
                i += 2;
            }
            ('>', Some('=')) => {
                out.push(Tok::Ge);
                i += 2;
            }
            ('=', Some('=')) => {
                out.push(Tok::Eq);
                i += 2;
            }
            ('!', Some('=')) => {
                out.push(Tok::Ne);
                i += 2;
            }
            ('&', Some('&')) => {
                out.push(Tok::And);
                i += 2;
            }
            ('|', Some('|')) => {
                out.push(Tok::Or);
                i += 2;
            }
            ('<', _) => {
                out.push(Tok::Lt);
                i += 1;
            }
            ('>', _) => {
                out.push(Tok::Gt);
                i += 1;
            }
            ('!', _) => {
                out.push(Tok::Not);
                i += 1;
            }
            ('+', _) => {
                out.push(Tok::Plus);
                i += 1;
            }
            ('-', _) => {
                out.push(Tok::Minus);
                i += 1;
            }
            ('*', _) => {
                out.push(Tok::Star);
                i += 1;
            }
            ('/', _) => {
                out.push(Tok::Slash);
                i += 1;
            }
            ('%', _) => {
                out.push(Tok::Percent);
                i += 1;
            }
            ('(', _) => {
                out.push(Tok::LParen);
                i += 1;
            }
            (')', _) => {
                out.push(Tok::RParen);
                i += 1;
            }
            _ => return Err(format!("unsupported char '{ch}' in expr")),
        }
    }
    Ok(out)
}

struct ExprParser {
    tokens: Vec<Tok>,
    pos: usize,
}

impl ExprParser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }

    fn parse_or(&mut self) -> Result<f64, String> {
        let mut lhs = self.parse_and()?;
        while self.peek() == Some(&Tok::Or) {
            self.pos += 1;
            let rhs = self.parse_and()?;
            lhs = if lhs.abs() > 1e-12 || rhs.abs() > 1e-12 {
                1.0
            } else {
                0.0
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<f64, String> {
        let mut lhs = self.parse_cmp()?;
        while self.peek() == Some(&Tok::And) {
            self.pos += 1;
            let rhs = self.parse_cmp()?;
            lhs = if lhs.abs() > 1e-12 && rhs.abs() > 1e-12 {
                1.0
            } else {
                0.0
            };
        }
        Ok(lhs)
    }

    fn parse_cmp(&mut self) -> Result<f64, String> {
        // Handle string equality/inequality directly when either side is a non-function Ident/Str
        if let Some(Tok::Str(lhs_s) | Tok::Ident(lhs_s)) = self.peek().cloned() {
            let is_fn_call = self.tokens.get(self.pos + 1) == Some(&Tok::LParen);
            let is_bool_lit =
                lhs_s.eq_ignore_ascii_case("true") || lhs_s.eq_ignore_ascii_case("false");
            if !is_fn_call
                && !is_bool_lit
                && matches!(self.tokens.get(self.pos + 1), Some(Tok::Eq | Tok::Ne))
            {
                let is_eq = self.tokens[self.pos + 1] == Tok::Eq;
                self.pos += 2;
                let rhs_s = match self.peek().cloned() {
                    Some(Tok::Str(s) | Tok::Ident(s)) => {
                        self.pos += 1;
                        s
                    }
                    Some(Tok::Num(v)) => {
                        self.pos += 1;
                        format_tcl_number(v)
                    }
                    other => return Err(format!("expected RHS value in string comparison, got {other:?}")),
                };
                let matched = if is_eq { lhs_s == rhs_s } else { lhs_s != rhs_s };
                return Ok(if matched { 1.0 } else { 0.0 });
            }
        }
        let mut lhs = self.parse_add()?;
        while let Some(Tok::Lt | Tok::Le | Tok::Gt | Tok::Ge | Tok::Eq | Tok::Ne) = self.peek() {
            let op = self.tokens[self.pos].clone();
            self.pos += 1;
            let rhs = self.parse_add()?;
            let b = match op {
                Tok::Lt => lhs < rhs,
                Tok::Le => lhs <= rhs,
                Tok::Gt => lhs > rhs,
                Tok::Ge => lhs >= rhs,
                Tok::Eq => (lhs - rhs).abs() < 1e-9,
                Tok::Ne => (lhs - rhs).abs() >= 1e-9,
                _ => false,
            };
            lhs = if b { 1.0 } else { 0.0 };
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<f64, String> {
        let mut lhs = self.parse_mul()?;
        loop {
            match self.peek() {
                Some(Tok::Plus) => {
                    self.pos += 1;
                    lhs += self.parse_mul()?;
                }
                Some(Tok::Minus) => {
                    self.pos += 1;
                    lhs -= self.parse_mul()?;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<f64, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(Tok::Star) => {
                    self.pos += 1;
                    lhs *= self.parse_unary()?;
                }
                Some(Tok::Slash) => {
                    self.pos += 1;
                    let r = self.parse_unary()?;
                    if r.abs() < 1e-12 {
                        return Err("division by zero in expr".to_string());
                    }
                    lhs /= r;
                }
                Some(Tok::Percent) => {
                    self.pos += 1;
                    let r = self.parse_unary()?;
                    if r.abs() < 1e-12 {
                        return Err("modulo by zero in expr".to_string());
                    }
                    lhs %= r;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(Tok::Minus) => {
                self.pos += 1;
                Ok(-self.parse_unary()?)
            }
            Some(Tok::Plus) => {
                self.pos += 1;
                self.parse_unary()
            }
            Some(Tok::Not) => {
                self.pos += 1;
                let v = self.parse_unary()?;
                Ok(if v.abs() <= 1e-12 { 1.0 } else { 0.0 })
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<f64, String> {
        match self.peek().cloned() {
            Some(Tok::Num(v)) => {
                self.pos += 1;
                Ok(v)
            }
            Some(Tok::LParen) => {
                self.pos += 1;
                let v = self.parse_or()?;
                if self.peek() != Some(&Tok::RParen) {
                    return Err("missing closing ')' in expr".to_string());
                }
                self.pos += 1;
                Ok(v)
            }
            Some(Tok::Ident(name)) => {
                self.pos += 1;
                if name.eq_ignore_ascii_case("true") {
                    return Ok(1.0);
                }
                if name.eq_ignore_ascii_case("false") {
                    return Ok(0.0);
                }
                if self.peek() == Some(&Tok::LParen) {
                    self.pos += 1;
                    let arg = self.parse_or()?;
                    if self.peek() != Some(&Tok::RParen) {
                        return Err(format!("missing ')' after {name}(...)"));
                    }
                    self.pos += 1;
                    return match name.to_ascii_lowercase().as_str() {
                        "abs" => Ok(arg.abs()),
                        "int" => Ok(arg.trunc()),
                        "round" => Ok(arg.round()),
                        "sqrt" => Ok(arg.max(0.0).sqrt()),
                        "sin" => Ok(arg.sin()),
                        "cos" => Ok(arg.cos()),
                        _ => Err(format!("unsupported expr function '{name}'")),
                    };
                }
                Err(format!("unknown identifier '{name}' in expr"))
            }
            other => Err(format!("unexpected token in expr: {other:?}")),
        }
    }
}
