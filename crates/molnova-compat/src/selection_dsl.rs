//! Selection DSL Safe Parser and Vectorized Bitset Evaluator (F7-01 / P6-10)
//!
//! 安全分子选择语言 DSL（绝不执行外部代码或 shell）：
//! - 完整语法：`all`, `none`, `element C` / `elem C`, `name CA` / `name "CA 1"`,
//!   `resname ALA`, `resid -5:10` / `resid -3`, `chain A`, `x > 5.0`, `within 5.0 of ...`,
//!   `and`, `or`, `not`, 圆括号 `(...)`
//! - 严格词法安全校验：一切 shell/脚本注入字符 (`$`, `;`, `` ` ``, `{`, `}`, `[`, `]`, `\`, etc.)
//!   直接报带精确列位置与修复提示的 `SyntaxError`
//! - 向量化 `Vec<u64>` 位集求值器 ([`SelectionBitset`], [`evaluate_selection_bitset`])：
//!   先编译字典索引，再以 64-bit 位运算执行 `and`/`or`/`not`，无逐原子动态解释器递归调用

use molnova_core::atom::AtomId;
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use serde::{Deserialize, Serialize};
use thiserror::Error;

const DSL_GRAMMAR_HINT: &str = "Allowed syntax: element <SYM>, name <PAT|\"PAT\">, resname <PAT>, resid <N|A:B>, chain <ID>, x|y|z <op> <val>, within <d> of <expr>, and/or/not, (...)";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SelectionError {
    #[error("Empty selection expression. {DSL_GRAMMAR_HINT}")]
    EmptyExpression,

    #[error("Expression length {0} exceeds safety limit (10000 characters)")]
    LengthLimitExceeded(usize),

    #[error("AST recursion depth exceeds safety limit (maximum 32 levels)")]
    DepthLimitExceeded,

    #[error("Syntax error at column {pos}: {message}. Hint: {hint}")]
    SyntaxError {
        pos: usize,
        message: String,
        hint: String,
    },

    #[error("Unclosed parenthesis in expression. Hint: ensure every '(' has a matching ')'")]
    UnclosedParenthesis,

    #[error(
        "Invalid number format at token '{0}'. Hint: expected integer or floating-point literal (e.g. -5 or 1:10)"
    )]
    InvalidNumber(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompOp {
    Gt,
    Gte,
    Lt,
    Lte,
    Eq,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SelectionAst {
    All,
    None,
    AtomName(String),
    Element(u8),
    Chain(String),
    ResidueName(String),
    ResidueSeqExact(i32),
    ResidueSeqRange(i32, i32),
    CoordCompare {
        axis: Axis,
        op: CompOp,
        val: f64,
    },
    Not(Box<SelectionAst>),
    And(Box<SelectionAst>, Box<SelectionAst>),
    Or(Box<SelectionAst>, Box<SelectionAst>),
    Within {
        distance: f64,
        target: Box<SelectionAst>,
    },
}

/// 百万原子级 64-bit 位集查询结果（所有逻辑组合以字级位运算执行，无逐原子 AST 递归）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionBitset {
    pub words: Vec<u64>,
    pub atom_count: usize,
}

impl SelectionBitset {
    pub fn empty(atom_count: usize) -> Self {
        Self {
            words: vec![0u64; atom_count.div_ceil(64)],
            atom_count,
        }
    }

    pub fn full(atom_count: usize) -> Self {
        let mut bs = Self {
            words: vec![u64::MAX; atom_count.div_ceil(64)],
            atom_count,
        };
        bs.mask_tail();
        bs
    }

    #[inline]
    fn mask_tail(&mut self) {
        let rem = self.atom_count % 64;
        if rem != 0
            && let Some(last) = self.words.last_mut()
        {
            *last &= (1u64 << rem) - 1;
        }
    }

    #[inline]
    pub fn set(&mut self, idx: usize) {
        self.words[idx >> 6] |= 1u64 << (idx & 63);
    }

    #[inline]
    pub fn contains(&self, idx: usize) -> bool {
        if idx >= self.atom_count {
            return false;
        }
        (self.words[idx >> 6] & (1u64 << (idx & 63))) != 0
    }

    pub fn count_ones(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn bit_and_assign(&mut self, other: &Self) {
        for (a, &b) in self.words.iter_mut().zip(other.words.iter()) {
            *a &= b;
        }
    }

    pub fn bit_or_assign(&mut self, other: &Self) {
        for (a, &b) in self.words.iter_mut().zip(other.words.iter()) {
            *a |= b;
        }
    }

    pub fn bit_not_inplace(&mut self) {
        for w in &mut self.words {
            *w = !*w;
        }
        self.mask_tail();
    }

    /// 转换为 `SelectionSet`
    pub fn to_selection_set(&self) -> SelectionSet {
        let mut sel = SelectionSet::new();
        for (word_idx, &word) in self.words.iter().enumerate() {
            let mut w = word;
            while w != 0 {
                let tz = w.trailing_zeros() as usize;
                let atom_idx = (word_idx << 6) + tz;
                if atom_idx < self.atom_count {
                    sel.set(AtomId(atom_idx as u32), true);
                }
                w &= w - 1;
            }
        }
        sel
    }
}

/// 解析选择表达式为抽象语法树 AST（F7-01 / P6-10 契约公开函数）
pub fn parse_selection_expr(expr: &str) -> Result<SelectionAst, SelectionError> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(SelectionError::EmptyExpression);
    }
    if trimmed.len() > 10_000 {
        return Err(SelectionError::LengthLimitExceeded(trimmed.len()));
    }

    let tokens = tokenize(trimmed)?;
    if tokens.is_empty() {
        return Err(SelectionError::EmptyExpression);
    }

    let mut parser = Parser {
        tokens,
        cursor: 0,
        depth: 0,
    };

    let ast = parser.parse_or()?;
    if parser.cursor < parser.tokens.len() {
        let tok = &parser.tokens[parser.cursor];
        return Err(SelectionError::SyntaxError {
            pos: tok.pos,
            message: format!("Unexpected trailing token '{}'", tok.text),
            hint: "Check missing logical operator ('and' / 'or') or extra closing parenthesis"
                .to_string(),
        });
    }

    Ok(ast)
}

/// 使用 64-bit 位集向量化求值选择 AST（P6-10 契约：百万原子无逐原子动态解释器调用）
pub fn evaluate_selection_bitset(ast: &SelectionAst, mol: &Molecule) -> SelectionBitset {
    let n = mol.atoms.elements.len();
    if n == 0 {
        return SelectionBitset::empty(0);
    }

    match ast {
        SelectionAst::All => SelectionBitset::full(n),
        SelectionAst::None => SelectionBitset::empty(n),
        SelectionAst::Element(z) => {
            let mut bs = SelectionBitset::empty(n);
            let target_z = *z;
            for (i, el) in mol.atoms.elements.iter().enumerate() {
                if el.0 == target_z {
                    bs.set(i);
                }
            }
            bs
        }
        SelectionAst::AtomName(pattern) => {
            let mut matching_names = vec![false; mol.atom_names.len()];
            for (idx, flag) in matching_names.iter_mut().enumerate() {
                if let Some(nm) = mol.atom_names.get(idx as u32) {
                    *flag = match_wildcard(pattern, nm);
                }
            }
            let mut bs = SelectionBitset::empty(n);
            for (i, &name_idx) in mol.atoms.name_indices.iter().enumerate() {
                if matching_names
                    .get(name_idx as usize)
                    .copied()
                    .unwrap_or(false)
                {
                    bs.set(i);
                }
            }
            bs
        }
        SelectionAst::Chain(pattern) => {
            let mut matching_chains = vec![false; mol.chains.len()];
            for (idx, flag) in matching_chains.iter_mut().enumerate() {
                if let Some(ch) = mol.chains.get(idx as i8) {
                    *flag = match_wildcard(pattern, ch);
                }
            }
            let mut bs = SelectionBitset::empty(n);
            for (i, &ch_idx) in mol.atoms.chain_indices.iter().enumerate() {
                if ch_idx >= 0
                    && matching_chains
                        .get(ch_idx as usize)
                        .copied()
                        .unwrap_or(false)
                {
                    bs.set(i);
                }
            }
            bs
        }
        SelectionAst::ResidueName(pattern) => {
            let mut matching_res = vec![false; mol.residues.len()];
            for (idx, flag) in matching_res.iter_mut().enumerate() {
                if let Some(r) = mol.residues.get(idx as i32) {
                    *flag = match_wildcard(pattern, &r.res_name);
                }
            }
            let mut bs = SelectionBitset::empty(n);
            for (i, &res_idx) in mol.atoms.residue_indices.iter().enumerate() {
                if res_idx >= 0 && matching_res.get(res_idx as usize).copied().unwrap_or(false) {
                    bs.set(i);
                }
            }
            bs
        }
        SelectionAst::ResidueSeqExact(expected) => {
            let mut matching_res = vec![false; mol.residues.len()];
            for (idx, flag) in matching_res.iter_mut().enumerate() {
                if let Some(r) = mol.residues.get(idx as i32) {
                    *flag = r.res_seq == *expected;
                }
            }
            let mut bs = SelectionBitset::empty(n);
            for (i, &res_idx) in mol.atoms.residue_indices.iter().enumerate() {
                if res_idx >= 0 && matching_res.get(res_idx as usize).copied().unwrap_or(false) {
                    bs.set(i);
                }
            }
            bs
        }
        SelectionAst::ResidueSeqRange(start, end) => {
            let (lo, hi) = if start <= end {
                (*start, *end)
            } else {
                (*end, *start)
            };
            let mut matching_res = vec![false; mol.residues.len()];
            for (idx, flag) in matching_res.iter_mut().enumerate() {
                if let Some(r) = mol.residues.get(idx as i32) {
                    *flag = r.res_seq >= lo && r.res_seq <= hi;
                }
            }
            let mut bs = SelectionBitset::empty(n);
            for (i, &res_idx) in mol.atoms.residue_indices.iter().enumerate() {
                if res_idx >= 0 && matching_res.get(res_idx as usize).copied().unwrap_or(false) {
                    bs.set(i);
                }
            }
            bs
        }
        SelectionAst::CoordCompare { axis, op, val } => {
            let offset = match axis {
                Axis::X => 0usize,
                Axis::Y => 1usize,
                Axis::Z => 2usize,
            };
            let v = *val;
            let mut bs = SelectionBitset::empty(n);
            for (i, chunk) in mol.atoms.positions.as_chunks::<3>().0.iter().enumerate() {
                let c = chunk[offset];
                let hit = match op {
                    CompOp::Gt => c > v,
                    CompOp::Gte => c >= v,
                    CompOp::Lt => c < v,
                    CompOp::Lte => c <= v,
                    CompOp::Eq => (c - v).abs() < 1e-4,
                };
                if hit {
                    bs.set(i);
                }
            }
            bs
        }
        SelectionAst::Not(sub) => {
            let mut bs = evaluate_selection_bitset(sub, mol);
            bs.bit_not_inplace();
            bs
        }
        SelectionAst::And(left, right) => {
            let mut lhs = evaluate_selection_bitset(left, mol);
            let rhs = evaluate_selection_bitset(right, mol);
            lhs.bit_and_assign(&rhs);
            lhs
        }
        SelectionAst::Or(left, right) => {
            let mut lhs = evaluate_selection_bitset(left, mol);
            let rhs = evaluate_selection_bitset(right, mol);
            lhs.bit_or_assign(&rhs);
            lhs
        }
        SelectionAst::Within { distance, target } => {
            let target_bs = evaluate_selection_bitset(target, mol);
            let mut pts = Vec::new();
            for (word_idx, &word) in target_bs.words.iter().enumerate() {
                let mut w = word;
                while w != 0 {
                    let tz = w.trailing_zeros() as usize;
                    let idx = (word_idx << 6) + tz;
                    if idx < n {
                        pts.push([
                            mol.atoms.positions[idx * 3],
                            mol.atoms.positions[idx * 3 + 1],
                            mol.atoms.positions[idx * 3 + 2],
                        ]);
                    }
                    w &= w - 1;
                }
            }
            let mut bs = SelectionBitset::empty(n);
            if pts.is_empty() || *distance < 0.0 {
                return bs;
            }
            let dist_sq = distance * distance;
            for (i, chunk) in mol.atoms.positions.as_chunks::<3>().0.iter().enumerate() {
                if pts.iter().any(|tp| {
                    let dx = chunk[0] - tp[0];
                    let dy = chunk[1] - tp[1];
                    let dz = chunk[2] - tp[2];
                    dx * dx + dy * dy + dz * dz <= dist_sq
                }) {
                    bs.set(i);
                }
            }
            bs
        }
    }
}

/// 对分子评估执行选择 AST，返回结果 `SelectionSet`（底层调用位集求值器）
pub fn evaluate_selection(ast: &SelectionAst, mol: &Molecule) -> SelectionSet {
    evaluate_selection_bitset(ast, mol).to_selection_set()
}

fn match_wildcard(pattern: &str, text: &str) -> bool {
    let p = pattern.trim().to_ascii_uppercase();
    let t = text.trim().to_ascii_uppercase();
    if p == "*" || p == t {
        return true;
    }
    if let Some(prefix) = p.strip_suffix('*') {
        return t.starts_with(prefix);
    }
    p == t
}

// ---------------- Safe Tokenizer & Parser ----------------

#[derive(Debug, Clone)]
struct Token {
    text: String,
    pos: usize,
    quoted: bool,
}

fn is_forbidden_injection_char(c: char) -> bool {
    matches!(
        c,
        '$' | ';' | '`' | '\\' | '{' | '}' | '[' | ']' | '@' | '#' | '%' | '^' | '~' | ','
    )
}

fn tokenize(expr: &str) -> Result<Vec<Token>, SelectionError> {
    let mut tokens = Vec::new();
    let chars: Vec<(usize, char)> = expr.char_indices().collect();
    let mut i = 0;

    while i < chars.len() {
        let (pos, c) = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }

        // Strict shell / code injection guard
        if is_forbidden_injection_char(c) {
            return Err(SelectionError::SyntaxError {
                pos,
                message: format!(
                    "Disallowed character '{c}' (external code/shell execution is forbidden)"
                ),
                hint: DSL_GRAMMAR_HINT.to_string(),
            });
        }

        if c == '(' || c == ')' {
            tokens.push(Token {
                text: c.to_string(),
                pos,
                quoted: false,
            });
            i += 1;
            continue;
        }

        // Quoted string literal (for atom names with spaces or negative resid ranges)
        if c == '"' || c == '\'' {
            let quote = c;
            let start = pos;
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < chars.len() {
                let (_, ch) = chars[i];
                if ch == quote {
                    closed = true;
                    i += 1;
                    break;
                }
                s.push(ch);
                i += 1;
            }
            if !closed {
                return Err(SelectionError::SyntaxError {
                    pos: start,
                    message: "Unclosed string literal".to_string(),
                    hint: format!("Close the string literal with matching {quote}"),
                });
            }
            tokens.push(Token {
                text: s,
                pos: start,
                quoted: true,
            });
            continue;
        }

        // Comparison & logical punctuation: >=, <=, ==, !=, &&, ||, >, <, =, !
        if matches!(c, '>' | '<' | '=' | '!') {
            let mut op = c.to_string();
            if i + 1 < chars.len() && chars[i + 1].1 == '=' {
                op.push('=');
                i += 2;
            } else {
                i += 1;
            }
            tokens.push(Token {
                text: op,
                pos,
                quoted: false,
            });
            continue;
        }
        if c == '&' || c == '|' {
            if i + 1 < chars.len() && chars[i + 1].1 == c {
                tokens.push(Token {
                    text: format!("{c}{c}"),
                    pos,
                    quoted: false,
                });
                i += 2;
                continue;
            }
            return Err(SelectionError::SyntaxError {
                pos,
                message: format!(
                    "Unexpected single '{c}' (shell pipe/background operators are forbidden)"
                ),
                hint: "Use 'and' / 'or' (or '&&' / '||') for logical combination".to_string(),
            });
        }

        // Identifier, wildcard, signed integer/float, or range (-5:10)
        let start = pos;
        let mut s = String::new();
        while i < chars.len() {
            let (ch_pos, ch) = chars[i];
            if ch.is_whitespace()
                || matches!(
                    ch,
                    '(' | ')' | '>' | '<' | '=' | '!' | '&' | '|' | '"' | '\''
                )
            {
                break;
            }
            if is_forbidden_injection_char(ch) {
                return Err(SelectionError::SyntaxError {
                    pos: ch_pos,
                    message: format!(
                        "Disallowed character '{ch}' (external code/shell execution is forbidden)"
                    ),
                    hint: DSL_GRAMMAR_HINT.to_string(),
                });
            }
            s.push(ch);
            i += 1;
        }
        tokens.push(Token {
            text: s,
            pos: start,
            quoted: false,
        });
    }

    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
    depth: usize,
}

impl Parser {
    fn parse_or(&mut self) -> Result<SelectionAst, SelectionError> {
        let mut left = self.parse_and()?;
        while self.cursor < self.tokens.len() {
            let tok = &self.tokens[self.cursor];
            if !tok.quoted && (tok.text.eq_ignore_ascii_case("or") || tok.text == "||") {
                self.cursor += 1;
                let right = self.parse_and()?;
                left = SelectionAst::Or(Box::new(left), Box::new(right));
            } else {
                break;
            }
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<SelectionAst, SelectionError> {
        let mut left = self.parse_not()?;
        while self.cursor < self.tokens.len() {
            let tok = &self.tokens[self.cursor];
            if !tok.quoted && (tok.text.eq_ignore_ascii_case("and") || tok.text == "&&") {
                self.cursor += 1;
                let right = self.parse_not()?;
                left = SelectionAst::And(Box::new(left), Box::new(right));
            } else {
                break;
            }
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> Result<SelectionAst, SelectionError> {
        if self.cursor >= self.tokens.len() {
            return Err(SelectionError::SyntaxError {
                pos: self.eof_pos(),
                message: "Unexpected end of expression".to_string(),
                hint: DSL_GRAMMAR_HINT.to_string(),
            });
        }
        let tok = &self.tokens[self.cursor];
        if !tok.quoted && (tok.text.eq_ignore_ascii_case("not") || tok.text == "!") {
            self.cursor += 1;
            self.depth += 1;
            if self.depth > 32 {
                return Err(SelectionError::DepthLimitExceeded);
            }
            let sub = self.parse_not()?;
            self.depth -= 1;
            Ok(SelectionAst::Not(Box::new(sub)))
        } else {
            self.parse_atom_primary()
        }
    }

    fn parse_atom_primary(&mut self) -> Result<SelectionAst, SelectionError> {
        if self.depth > 32 {
            return Err(SelectionError::DepthLimitExceeded);
        }

        if self.cursor >= self.tokens.len() {
            return Err(SelectionError::SyntaxError {
                pos: self.eof_pos(),
                message: "Expected selection clause, found end of input".to_string(),
                hint: DSL_GRAMMAR_HINT.to_string(),
            });
        }

        let tok = self.tokens[self.cursor].clone();
        let pos = tok.pos;

        if !tok.quoted && tok.text == "(" {
            self.cursor += 1;
            self.depth += 1;
            let expr = self.parse_or()?;
            self.depth -= 1;
            if self.cursor >= self.tokens.len()
                || self.tokens[self.cursor].quoted
                || self.tokens[self.cursor].text != ")"
            {
                return Err(SelectionError::UnclosedParenthesis);
            }
            self.cursor += 1;
            return Ok(expr);
        }

        if tok.quoted {
            return Err(SelectionError::SyntaxError {
                pos,
                message: format!("Unexpected standalone quoted string '{}'", tok.text),
                hint: "Quoted literals must follow a selector keyword such as name, chain, resname, or resid".to_string(),
            });
        }

        self.cursor += 1;
        let lower = tok.text.to_ascii_lowercase();

        if lower == "all" || lower == "*" {
            return Ok(SelectionAst::All);
        }
        if lower == "none" {
            return Ok(SelectionAst::None);
        }

        if lower == "within" {
            let dist_tok = self.next_token("distance value after 'within'")?;
            let dist: f64 = dist_tok
                .text
                .parse()
                .map_err(|_| SelectionError::InvalidNumber(dist_tok.text))?;
            let of_tok = self.next_token("'of' after within distance")?;
            if !of_tok.text.eq_ignore_ascii_case("of") {
                return Err(SelectionError::SyntaxError {
                    pos: of_tok.pos,
                    message: format!(
                        "Expected 'of' after within distance, found '{}'",
                        of_tok.text
                    ),
                    hint: "Example: within 5.0 of resname ALA".to_string(),
                });
            }
            self.depth += 1;
            let target = self.parse_not()?;
            self.depth -= 1;
            return Ok(SelectionAst::Within {
                distance: dist,
                target: Box::new(target),
            });
        }

        if lower == "name" {
            let pat = self.next_token("atom name pattern after 'name'")?;
            return Ok(SelectionAst::AtomName(pat.text));
        }

        if lower == "chain" || lower == "chainid" {
            let pat = self.next_token("chain identifier after 'chain'")?;
            return Ok(SelectionAst::Chain(pat.text));
        }

        if lower == "element" || lower == "elem" {
            let sym_tok = self.next_token("element symbol after 'element'")?;
            let mut elem_num: Option<u8> = None;
            if let Ok(num) = sym_tok.text.parse::<u8>() {
                if (1..=118).contains(&num) {
                    elem_num = Some(num);
                }
            } else {
                for (i, el) in ELEMENTS.iter().enumerate().skip(1) {
                    if el.symbol.eq_ignore_ascii_case(&sym_tok.text) {
                        elem_num = Some(i as u8);
                        break;
                    }
                }
            }
            let z = elem_num.ok_or_else(|| SelectionError::SyntaxError {
                pos: sym_tok.pos,
                message: format!("Unknown chemical element '{}'", sym_tok.text),
                hint: "Use IUPAC symbol (e.g. C, N, O, Fe) or atomic number 1..=118".to_string(),
            })?;
            return Ok(SelectionAst::Element(z));
        }

        if lower == "resname" || lower == "resn" {
            let pat = self.next_token("residue name after 'resname'")?;
            return Ok(SelectionAst::ResidueName(pat.text));
        }

        if lower == "resid" || lower == "resi" {
            let id_tok = self.next_token("residue id or range after 'resid'")?;
            if let Some((start_str, end_str)) = id_tok.text.split_once(':') {
                let start: i32 = start_str
                    .trim()
                    .parse()
                    .map_err(|_| SelectionError::InvalidNumber(start_str.to_string()))?;
                let end: i32 = end_str
                    .trim()
                    .parse()
                    .map_err(|_| SelectionError::InvalidNumber(end_str.to_string()))?;
                return Ok(SelectionAst::ResidueSeqRange(start, end));
            } else {
                let seq: i32 = id_tok
                    .text
                    .trim()
                    .parse()
                    .map_err(|_| SelectionError::InvalidNumber(id_tok.text))?;
                return Ok(SelectionAst::ResidueSeqExact(seq));
            }
        }

        if lower == "x" || lower == "y" || lower == "z" {
            let axis = match lower.as_str() {
                "x" => Axis::X,
                "y" => Axis::Y,
                _ => Axis::Z,
            };
            let op_tok = self.next_token("comparison operator (>, >=, <, <=, ==)")?;
            let op = match op_tok.text.as_str() {
                ">" => CompOp::Gt,
                ">=" => CompOp::Gte,
                "<" => CompOp::Lt,
                "<=" => CompOp::Lte,
                "==" | "=" => CompOp::Eq,
                _ => {
                    return Err(SelectionError::SyntaxError {
                        pos: op_tok.pos,
                        message: format!("Invalid comparison operator '{}'", op_tok.text),
                        hint: "Use one of >, >=, <, <=, ==".to_string(),
                    });
                }
            };
            let val_tok = self.next_token("coordinate comparison number")?;
            let val: f64 = val_tok
                .text
                .parse()
                .map_err(|_| SelectionError::InvalidNumber(val_tok.text))?;
            return Ok(SelectionAst::CoordCompare { axis, op, val });
        }

        Err(SelectionError::SyntaxError {
            pos,
            message: format!(
                "Unknown selection keyword or unexpected token '{}'",
                tok.text
            ),
            hint: DSL_GRAMMAR_HINT.to_string(),
        })
    }

    fn next_token(&mut self, context: &str) -> Result<Token, SelectionError> {
        if self.cursor < self.tokens.len() {
            let tok = self.tokens[self.cursor].clone();
            self.cursor += 1;
            Ok(tok)
        } else {
            Err(SelectionError::SyntaxError {
                pos: self.eof_pos(),
                message: format!("Expected {context}, found end of expression"),
                hint: DSL_GRAMMAR_HINT.to_string(),
            })
        }
    }

    fn eof_pos(&self) -> usize {
        self.tokens
            .last()
            .map(|t| t.pos + t.text.len())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};

    fn fixture_molecule() -> Molecule {
        let mut mol = Molecule::new();
        let chain_a = mol.chains.intern("A");
        let chain_b = mol.chains.intern("B");
        let ala = mol.residues.intern(chain_a, 1, ' ', "ALA");
        let gly = mol.residues.intern(chain_b, 2, ' ', "GLY");
        let ca = mol.atom_names.intern("CA");
        let o = mol.atom_names.intern("O");
        let n = mol.atom_names.intern("N");
        let cb = mol.atom_names.intern("CB");

        let mut atoms = AtomBuffer::new(4);
        atoms
            .push(PositionAngstrom([0.0, 0.0, 0.0]), ElementIndex(6), ca, ala, chain_a)
            .unwrap();
        atoms
            .push(PositionAngstrom([1.0, 0.0, 0.0]), ElementIndex(8), o, ala, chain_a)
            .unwrap();
        atoms
            .push(PositionAngstrom([3.0, 0.0, 0.0]), ElementIndex(7), n, gly, chain_b)
            .unwrap();
        atoms
            .push(PositionAngstrom([5.0, 0.0, 0.0]), ElementIndex(6), cb, gly, chain_b)
            .unwrap();
        mol.atoms = atoms;
        mol
    }

    fn selected(expr: &str) -> Vec<usize> {
        let mol = fixture_molecule();
        let ast = parse_selection_expr(expr).unwrap();
        (0..mol.atoms.len())
            .filter(|&idx| evaluate_selection_bitset(&ast, &mol).contains(idx))
            .collect()
    }

    #[test]
    fn parser_operator_precedence_and_parentheses() {
        let ast = parse_selection_expr("element C or element N and not chain B").unwrap();
        assert_eq!(
            ast,
            SelectionAst::Or(
                Box::new(SelectionAst::Element(6)),
                Box::new(SelectionAst::And(
                    Box::new(SelectionAst::Element(7)),
                    Box::new(SelectionAst::Not(Box::new(SelectionAst::Chain("B".into())))),
                )),
            )
        );

        let grouped = parse_selection_expr("(element C or element N) and not chain B").unwrap();
        assert_eq!(
            grouped,
            SelectionAst::And(
                Box::new(SelectionAst::Or(
                    Box::new(SelectionAst::Element(6)),
                    Box::new(SelectionAst::Element(7)),
                )),
                Box::new(SelectionAst::Not(Box::new(SelectionAst::Chain("B".into())))),
            )
        );
        assert_eq!(selected("(element C or element N) and not chain B"), vec![0]);
    }

    #[test]
    fn recursion_depth_limit_is_enforced() {
        let nested_not = format!("{}all", "not ".repeat(33));
        assert_eq!(
            parse_selection_expr(&nested_not),
            Err(SelectionError::DepthLimitExceeded)
        );

        let nested_parentheses = format!("{}all{}", "(".repeat(33), ")".repeat(33));
        assert_eq!(
            parse_selection_expr(&nested_parentheses),
            Err(SelectionError::DepthLimitExceeded)
        );
    }

    #[test]
    fn predicates_cover_element_residue_name_chain_index_and_distance() {
        assert_eq!(selected("element C"), vec![0, 3]);
        assert_eq!(selected("resname ALA"), vec![0, 1]);
        assert_eq!(selected("name C*"), vec![0, 3]);
        assert_eq!(selected("chain B"), vec![2, 3]);
        assert_eq!(selected("resid 2"), vec![2, 3]);
        assert_eq!(selected("resid 2:1"), vec![0, 1, 2, 3]);
        assert_eq!(selected("x >= 3 and x < 5"), vec![2]);
        assert_eq!(selected("within 1.1 of name CA"), vec![0, 1]);

        // There is currently no index AST/predicate; preserve the explicit rejection until one is added.
        assert!(matches!(
            parse_selection_expr("index 2"),
            Err(SelectionError::SyntaxError { .. })
        ));
    }

    #[test]
    fn boolean_combinators_evaluate_as_expected() {
        assert_eq!(selected("element C and not chain B"), vec![0]);
        assert_eq!(selected("element O or element N"), vec![1, 2]);
        assert_eq!(selected("not resname ALA"), vec![2, 3]);
        assert_eq!(selected("none"), Vec::<usize>::new());
        assert_eq!(selected("all"), vec![0, 1, 2, 3]);
    }

    #[test]
    fn empty_whitespace_and_malformed_expressions_return_errors() {
        assert_eq!(parse_selection_expr(""), Err(SelectionError::EmptyExpression));
        assert_eq!(
            parse_selection_expr(" \t\r\n "),
            Err(SelectionError::EmptyExpression)
        );
        assert!(matches!(
            parse_selection_expr("(element C"),
            Err(SelectionError::UnclosedParenthesis)
        ));
        assert!(matches!(
            parse_selection_expr("element Xx"),
            Err(SelectionError::SyntaxError { .. })
        ));
        assert!(matches!(
            parse_selection_expr("resid nope"),
            Err(SelectionError::InvalidNumber(_))
        ));
        assert!(matches!(
            parse_selection_expr("element C element N"),
            Err(SelectionError::SyntaxError { .. })
        ));
        assert!(matches!(
            parse_selection_expr("name CA; rm -rf"),
            Err(SelectionError::SyntaxError { .. })
        ));
    }
}
