//! Fast instant calculator for natural math queries (arithmetic, powers,
//! percentages, functions, constants, hex/bin).

#[derive(Clone, Debug)]
pub struct CalcResult {
    pub expression: String,
    pub formatted: String,
    pub detail: String,
}

pub fn evaluate(input: &str) -> Option<CalcResult> {
    let trimmed = input.trim();
    if trimmed.len() < 2 {
        return None;
    }

    // Handle "X% of Y" natural phrase
    let lower = trimmed.to_ascii_lowercase();
    if let Some((lhs, rhs)) = lower.split_once("% of ") {
        let p = eval_expr(lhs.trim())?;
        let v = eval_expr(rhs.trim())?;
        let res = (p / 100.0) * v;
        if !res.is_finite() {
            return None;
        }
        return Some(CalcResult {
            expression: trimmed.to_string(),
            formatted: format_number(res),
            detail: format!("{}% of {}", format_number(p), format_number(v)),
        });
    }

    // Require at least one operator, function, or radix prefix so bare numbers don't trigger calc
    let has_math_cue = trimmed.contains(['+', '-', '*', '/', '^', '(', '%'])
        || lower.starts_with("0x")
        || lower.starts_with("0b")
        || lower.starts_with("sqrt")
        || lower.starts_with("sin")
        || lower.starts_with("cos")
        || lower.starts_with("tan")
        || lower.starts_with("abs")
        || lower.starts_with("ln")
        || lower.starts_with("log");
    if !has_math_cue {
        return None;
    }

    let val = eval_expr(trimmed)?;
    if !val.is_finite() {
        return None;
    }
    let detail = if lower.starts_with("0x") || lower.starts_with("0b") {
        format!("Decimal ({})", val.round() as i64)
    } else if val.fract().abs() < 1e-10 && val.abs() < 1e15 {
        format!("0x{:X}", val.round() as i64)
    } else {
        "Calculator".into()
    };
    Some(CalcResult {
        expression: trimmed.to_string(),
        formatted: format_number(val),
        detail,
    })
}

fn format_number(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let rounded = if (v - v.round()).abs() < 1e-10 && v.abs() < 1e15 {
        format!("{:.0}", v.round())
    } else {
        let s = format!("{:.8}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    add_commas(&rounded)
}

fn add_commas(s: &str) -> String {
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    if int_part.len() <= 3 || !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 4);
    if neg {
        out.push('-');
    }
    let rem = int_part.len() % 3;
    for (i, ch) in int_part.chars().enumerate() {
        if i > 0 && (i == rem || (i > rem && (i - rem) % 3 == 0)) {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(f) = frac_part {
        out.push('.');
        out.push_str(f);
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    LParen,
    RParen,
}

fn tokenize(s: &str) -> Option<Vec<Tok>> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
            continue;
        }
        if b == b'0' && i + 2 < bytes.len() && matches!(bytes[i + 1], b'x' | b'X') {
            i += 2;
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                i += 1;
            }
            let n = i64::from_str_radix(&s[start..i], 16).ok()? as f64;
            out.push(Tok::Num(n));
            continue;
        }
        if b == b'0' && i + 2 < bytes.len() && matches!(bytes[i + 1], b'b' | b'B') {
            i += 2;
            let start = i;
            while i < bytes.len() && matches!(bytes[i], b'0' | b'1') {
                i += 1;
            }
            let n = i64::from_str_radix(&s[start..i], 2).ok()? as f64;
            out.push(Tok::Num(n));
            continue;
        }
        if b.is_ascii_digit() || b == b'.' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let n: f64 = s[start..i].parse().ok()?;
            out.push(Tok::Num(n));
            continue;
        }
        if b.is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
                i += 1;
            }
            out.push(Tok::Ident(s[start..i].to_ascii_lowercase()));
            continue;
        }
        match b {
            b'+' => out.push(Tok::Plus),
            b'-' => out.push(Tok::Minus),
            b'*' => out.push(Tok::Star),
            b'/' => out.push(Tok::Slash),
            b'%' => out.push(Tok::Percent),
            b'^' => out.push(Tok::Caret),
            b'(' => out.push(Tok::LParen),
            b')' => out.push(Tok::RParen),
            _ => return None,
        }
        i += 1;
    }
    Some(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned()?;
        self.pos += 1;
        Some(t)
    }
    fn expr(&mut self) -> Option<f64> {
        let mut lhs = self.term()?;
        while let Some(tok) = self.peek() {
            match tok {
                Tok::Plus => {
                    self.next();
                    let rhs = self.term()?;
                    lhs += rhs;
                }
                Tok::Minus => {
                    self.next();
                    let rhs = self.term()?;
                    lhs -= rhs;
                }
                _ => break,
            }
        }
        Some(lhs)
    }
    fn term(&mut self) -> Option<f64> {
        let mut lhs = self.power()?;
        while let Some(tok) = self.peek() {
            match tok {
                Tok::Star => {
                    self.next();
                    lhs *= self.power()?;
                }
                Tok::Slash => {
                    self.next();
                    let rhs = self.power()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs /= rhs;
                }
                Tok::Percent => {
                    self.next();
                    if matches!(self.peek(), Some(Tok::Num(_) | Tok::LParen | Tok::Ident(_))) {
                        lhs %= self.power()?;
                    } else {
                        lhs /= 100.0;
                    }
                }
                _ => break,
            }
        }
        Some(lhs)
    }
    fn power(&mut self) -> Option<f64> {
        let base = self.unary()?;
        if matches!(self.peek(), Some(Tok::Caret)) {
            self.next();
            let exp = self.power()?;
            return Some(base.powf(exp));
        }
        Some(base)
    }
    fn unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(Tok::Plus) => {
                self.next();
                self.unary()
            }
            Some(Tok::Minus) => {
                self.next();
                Some(-self.unary()?)
            }
            _ => self.primary(),
        }
    }
    fn primary(&mut self) -> Option<f64> {
        match self.next()? {
            Tok::Num(n) => Some(n),
            Tok::LParen => {
                let v = self.expr()?;
                if self.next() != Some(Tok::RParen) {
                    return None;
                }
                Some(v)
            }
            Tok::Ident(name) => match name.as_str() {
                "pi" => Some(std::f64::consts::PI),
                "e" => Some(std::f64::consts::E),
                "sqrt" | "sin" | "cos" | "tan" | "abs" | "ln" | "log" | "floor" | "ceil" | "round" => {
                    let arg = if matches!(self.peek(), Some(Tok::LParen)) {
                        self.next();
                        let v = self.expr()?;
                        if self.next() != Some(Tok::RParen) {
                            return None;
                        }
                        v
                    } else {
                        self.unary()?
                    };
                    Some(match name.as_str() {
                        "sqrt" => arg.sqrt(),
                        "sin" => arg.sin(),
                        "cos" => arg.cos(),
                        "tan" => arg.tan(),
                        "abs" => arg.abs(),
                        "ln" => arg.ln(),
                        "log" => arg.log10(),
                        "floor" => arg.floor(),
                        "ceil" => arg.ceil(),
                        "round" => arg.round(),
                        _ => return None,
                    })
                }
                _ => None,
            },
            _ => None,
        }
    }
}

fn eval_expr(s: &str) -> Option<f64> {
    let toks = tokenize(s)?;
    if toks.is_empty() {
        return None;
    }
    let mut p = Parser { toks, pos: 0 };
    let val = p.expr()?;
    if p.pos == p.toks.len() { Some(val) } else { None }
}
