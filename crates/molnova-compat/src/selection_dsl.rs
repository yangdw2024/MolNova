//! Selection DSL Parser and Evaluator (F7-01)
//!
//! 支持类似 VMD / PyMOL 风格的高效分子选择表达式：
//! - 基础原子特征选择：`all`, `none`, `name CA`, `elem C`, `resname ALA`, `resid 10`, `resid 1:50`
//! - 空间几何比较：`x > 5.0`, `z <= 12.5`
//! - 邻近空间包围扩展：`within 5.0 of resname ALA`
//! - 逻辑运算符：`and`, `or`, `not`, 嵌套圆括号 `(...)`
//! - 防御性安全边界：严格深度限制（最大 32 层递归）、长度限制、非法字符与不平衡括号安全拒绝

use molnova_core::atom::AtomId;
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SelectionError {
    #[error("Empty selection expression")]
    EmptyExpression,

    #[error("Expression length {0} exceeds safety limit (10000 characters)")]
    LengthLimitExceeded(usize),

    #[error("AST recursion depth exceeds safety limit (maximum 32 levels)")]
    DepthLimitExceeded,

    #[error("Syntax error at position {pos}: {message}")]
    SyntaxError { pos: usize, message: String },

    #[error("Unclosed parenthesis in expression")]
    UnclosedParenthesis,

    #[error("Invalid number format at token '{0}'")]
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

/// 解析选择表达式为抽象语法树 AST（F7-01 契约公开函数）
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
        let (tok, pos) = &parser.tokens[parser.cursor];
        return Err(SelectionError::SyntaxError {
            pos: *pos,
            message: format!("Unexpected trailing token '{}'", tok),
        });
    }

    Ok(ast)
}

/// 对分子评估执行选择 AST，返回结果 SelectionSet
pub fn evaluate_selection(ast: &SelectionAst, mol: &Molecule) -> SelectionSet {
    let mut sel = SelectionSet::new();
    let n = mol.atoms.elements.len();
    if n == 0 {
        return sel;
    }

    // 若包含 within，需预先评估目标集合坐标
    let within_points = if let SelectionAst::Within {
        distance: _,
        target,
    } = ast
    {
        let target_sel = evaluate_selection(target, mol);
        let mut pts = Vec::with_capacity(target_sel.len());
        for id in target_sel.iter() {
            let idx = id.as_usize();
            if idx < n {
                pts.push([
                    mol.atoms.positions[idx * 3],
                    mol.atoms.positions[idx * 3 + 1],
                    mol.atoms.positions[idx * 3 + 2],
                ]);
            }
        }
        Some(pts)
    } else {
        None
    };

    for i in 0..n {
        let id = AtomId(i as u32);
        if evaluate_atom(ast, mol, i, within_points.as_deref()) {
            sel.set(id, true);
        }
    }

    sel
}

fn evaluate_atom(
    ast: &SelectionAst,
    mol: &Molecule,
    idx: usize,
    within_pts: Option<&[[f64; 3]]>,
) -> bool {
    match ast {
        SelectionAst::All => true,
        SelectionAst::None => false,
        SelectionAst::AtomName(pattern) => {
            let name_idx = mol.atoms.name_indices[idx];
            let name_str = mol.atom_names.get(name_idx).unwrap_or("");
            match_wildcard(pattern, name_str)
        }
        SelectionAst::Element(z) => mol.atoms.elements[idx].0 == *z,
        SelectionAst::ResidueName(pattern) => {
            let res_idx = mol.atoms.residue_indices[idx];
            let res_name = mol
                .residues
                .get(res_idx)
                .map(|r| r.res_name.as_str())
                .unwrap_or("");
            match_wildcard(pattern, res_name)
        }
        SelectionAst::ResidueSeqExact(expected_seq) => {
            let res_idx = mol.atoms.residue_indices[idx];
            mol.residues
                .get(res_idx)
                .map(|r| r.res_seq == *expected_seq)
                .unwrap_or(false)
        }
        SelectionAst::ResidueSeqRange(start, end) => {
            let res_idx = mol.atoms.residue_indices[idx];
            mol.residues
                .get(res_idx)
                .map(|r| r.res_seq >= *start && r.res_seq <= *end)
                .unwrap_or(false)
        }
        SelectionAst::CoordCompare { axis, op, val } => {
            let coord = match axis {
                Axis::X => mol.atoms.positions[idx * 3],
                Axis::Y => mol.atoms.positions[idx * 3 + 1],
                Axis::Z => mol.atoms.positions[idx * 3 + 2],
            };
            match op {
                CompOp::Gt => coord > *val,
                CompOp::Gte => coord >= *val,
                CompOp::Lt => coord < *val,
                CompOp::Lte => coord <= *val,
                CompOp::Eq => (coord - *val).abs() < 1e-4,
            }
        }
        SelectionAst::Not(sub) => !evaluate_atom(sub, mol, idx, within_pts),
        SelectionAst::And(left, right) => {
            evaluate_atom(left, mol, idx, within_pts) && evaluate_atom(right, mol, idx, within_pts)
        }
        SelectionAst::Or(left, right) => {
            evaluate_atom(left, mol, idx, within_pts) || evaluate_atom(right, mol, idx, within_pts)
        }
        SelectionAst::Within {
            distance,
            target: _,
        } => {
            if let Some(pts) = within_pts {
                let p = [
                    mol.atoms.positions[idx * 3],
                    mol.atoms.positions[idx * 3 + 1],
                    mol.atoms.positions[idx * 3 + 2],
                ];
                let dist_sq = distance * distance;
                pts.iter().any(|&tp| {
                    let dx = p[0] - tp[0];
                    let dy = p[1] - tp[1];
                    let dz = p[2] - tp[2];
                    dx * dx + dy * dy + dz * dz <= dist_sq
                })
            } else {
                false
            }
        }
    }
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

// ---------------- Tokenizer & Parser ----------------

fn tokenize(expr: &str) -> Result<Vec<(String, usize)>, SelectionError> {
    let mut tokens = Vec::new();
    let chars: Vec<(usize, char)> = expr.char_indices().collect();
    let mut i = 0;

    while i < chars.len() {
        let (pos, c) = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }

        if c == '(' || c == ')' {
            tokens.push((c.to_string(), pos));
            i += 1;
            continue;
        }

        // 双引号字符串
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
                });
            }
            tokens.push((s, start));
            continue;
        }

        // 标点符号比较符: >=, <=, ==, !=, >, <
        if c == '>' || c == '<' || c == '=' || c == '!' {
            let mut op = c.to_string();
            if i + 1 < chars.len() && chars[i + 1].1 == '=' {
                op.push('=');
                i += 2;
            } else {
                i += 1;
            }
            tokens.push((op, pos));
            continue;
        }

        // 标识符或数字
        let start = pos;
        let mut s = String::new();
        while i < chars.len() {
            let (_, ch) = chars[i];
            if ch.is_whitespace() || ch == '(' || ch == ')' || ch == '>' || ch == '<' || ch == '=' {
                break;
            }
            s.push(ch);
            i += 1;
        }
        tokens.push((s, start));
    }

    Ok(tokens)
}

struct Parser {
    tokens: Vec<(String, usize)>,
    cursor: usize,
    depth: usize,
}

impl Parser {
    fn parse_or(&mut self) -> Result<SelectionAst, SelectionError> {
        let mut left = self.parse_and()?;
        while self.cursor < self.tokens.len() {
            let (t, _) = &self.tokens[self.cursor];
            if t.eq_ignore_ascii_case("or") || t == "||" {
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
            let (t, _) = &self.tokens[self.cursor];
            if t.eq_ignore_ascii_case("and") || t == "&&" {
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
                pos: 0,
                message: "Unexpected end of expression".to_string(),
            });
        }
        let (t, _) = &self.tokens[self.cursor];
        if t.eq_ignore_ascii_case("not") || t == "!" {
            self.cursor += 1;
            let sub = self.parse_not()?;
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
                pos: 0,
                message: "Expected token, found end of input".to_string(),
            });
        }

        let (t, pos) = self.tokens[self.cursor].clone();

        // 括号分组
        if t == "(" {
            self.cursor += 1;
            self.depth += 1;
            let expr = self.parse_or()?;
            self.depth -= 1;
            if self.cursor >= self.tokens.len() || self.tokens[self.cursor].0 != ")" {
                return Err(SelectionError::UnclosedParenthesis);
            }
            self.cursor += 1;
            return Ok(expr);
        }

        self.cursor += 1;
        let lower = t.to_ascii_lowercase();

        if lower == "all" || lower == "*" {
            return Ok(SelectionAst::All);
        }
        if lower == "none" {
            return Ok(SelectionAst::None);
        }

        // within <DIST> of <EXPR>
        if lower == "within" {
            let dist_token = self.next_token("distance value after 'within'")?;
            let dist: f64 = dist_token
                .parse()
                .map_err(|_| SelectionError::InvalidNumber(dist_token))?;
            let of_token = self.next_token("'of' after within distance")?;
            if !of_token.eq_ignore_ascii_case("of") {
                return Err(SelectionError::SyntaxError {
                    pos,
                    message: format!("Expected 'of' after within distance, found '{}'", of_token),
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

        // name <PATTERN>
        if lower == "name" {
            let pat = self.next_token("pattern after 'name'")?;
            return Ok(SelectionAst::AtomName(pat));
        }

        // element <ELEM> or elem <ELEM>
        if lower == "element" || lower == "elem" {
            let sym = self.next_token("element symbol after 'element'")?;
            let mut elem_num = 0u8;
            if let Ok(num) = sym.parse::<u8>() {
                elem_num = num;
            } else {
                for (i, el) in ELEMENTS.iter().enumerate() {
                    if el.symbol.eq_ignore_ascii_case(&sym) {
                        elem_num = i as u8;
                        break;
                    }
                }
            }
            return Ok(SelectionAst::Element(elem_num));
        }

        // resname <RES>
        if lower == "resname" || lower == "resn" {
            let pat = self.next_token("residue name after 'resname'")?;
            return Ok(SelectionAst::ResidueName(pat));
        }

        // resid <ID> or resid <START>:<END>
        if lower == "resid" || lower == "resi" {
            let id_token = self.next_token("residue seq after 'resid'")?;
            if let Some((start_str, end_str)) = id_token.split_once(':') {
                let start: i32 = start_str
                    .parse()
                    .map_err(|_| SelectionError::InvalidNumber(start_str.to_string()))?;
                let end: i32 = end_str
                    .parse()
                    .map_err(|_| SelectionError::InvalidNumber(end_str.to_string()))?;
                return Ok(SelectionAst::ResidueSeqRange(start, end));
            } else {
                let seq: i32 = id_token
                    .parse()
                    .map_err(|_| SelectionError::InvalidNumber(id_token))?;
                return Ok(SelectionAst::ResidueSeqExact(seq));
            }
        }

        // 坐标条件: x > 5.0, y <= 0.0, z == 1.2
        if lower == "x" || lower == "y" || lower == "z" {
            let axis = match lower.as_str() {
                "x" => Axis::X,
                "y" => Axis::Y,
                _ => Axis::Z,
            };
            let op_token = self.next_token("comparison operator (>, >=, <, <=, ==)")?;
            let op = match op_token.as_str() {
                ">" => CompOp::Gt,
                ">=" => CompOp::Gte,
                "<" => CompOp::Lt,
                "<=" => CompOp::Lte,
                "==" | "=" => CompOp::Eq,
                _ => {
                    return Err(SelectionError::SyntaxError {
                        pos,
                        message: format!("Invalid comparison operator '{}'", op_token),
                    });
                }
            };
            let val_token = self.next_token("coordinate comparison number")?;
            let val: f64 = val_token
                .parse()
                .map_err(|_| SelectionError::InvalidNumber(val_token))?;
            return Ok(SelectionAst::CoordCompare { axis, op, val });
        }

        Err(SelectionError::SyntaxError {
            pos,
            message: format!("Unknown selection keyword or unexpected token '{}'", t),
        })
    }

    fn next_token(&mut self, context: &str) -> Result<String, SelectionError> {
        if self.cursor < self.tokens.len() {
            let tok = self.tokens[self.cursor].0.clone();
            self.cursor += 1;
            Ok(tok)
        } else {
            Err(SelectionError::SyntaxError {
                pos: 0,
                message: format!("Expected {}, found end of expression", context),
            })
        }
    }
}
