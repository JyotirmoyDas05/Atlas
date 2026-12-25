//! Precedence-climbing math, percentage, base conversion, finance, and spoken math engine.

use std::f64::consts::{E, PI, TAU};

use super::{CalcKind, CalcPayload, CalcResult, format_number, strip_commas};

const PHI: f64 = 1.618_033_988_749_895;

pub fn evaluate_math(raw: &str) -> Option<CalcResult> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Base conversion (`255 in hex`, `255 to binary`, `0xff in dec`, `42 to oct`, `255 to base 7`).
    if let Some(res) = try_base_conversion(trimmed) {
        return Some(res);
    }

    // 2. Spoken math & finance forms.
    if let Some(res) = try_spoken_math(trimmed) {
        return Some(res);
    }

    // 3. Natural-language percentages (`20% off 150`, `15% tip on 80`, `45 is what % of 200`, etc.).
    if let Some(res) = try_percent_phrases(trimmed) {
        return Some(res);
    }

    // 4. Shared split (`120 split 4`).
    if let Some(res) = try_split(trimmed) {
        return Some(res);
    }

    // 5. Trailing operator graceful preview (`112 /` -> left `112`, right `112`).
    if let Some((prefix, _op)) = strip_trailing_operator(trimmed)
        && let Some(val) = eval_expr_value(prefix)
    {
        let (disp, copy) = format_val(val);
        return Some(CalcResult {
            expression: disp.clone(),
            source_badge: Some("Expression".to_string()),
            target_badge: Some("Result".to_string()),
            payload: CalcPayload::Value {
                display: disp,
                copy_text: copy,
            },
            kind: CalcKind::Standard,
            can_chain: true,
            freshness: None,
            live_tag: None,
        });
    }

    // 6. Standard expression evaluation (precedence-climbing parser).
    let normalized = normalize_spoken(trimmed);
    let tokens = tokenize(&normalized)?;
    if tokens.is_empty() {
        return None;
    }

    // Reject bare plain number (`112`, `-5`, `3.14`) and bare single identifier (`code`, `pi`?).
    if tokens.len() == 1 {
        match &tokens[0] {
            Tok::Num(_, is_shorthand) => {
                if !*is_shorthand {
                    return None;
                }
            }
            _ => return None,
        }
    }

    let mut parser = Parser { toks: &tokens, pos: 0 };
    let val = parser.parse_compare()?;
    if parser.pos != tokens.len() {
        return None;
    }

    let (disp, copy) = format_val(val);
    let expr_pretty = pretty_expression(&normalized);
    let src_badge = if is_hex_bin_oct_literal(trimmed) {
        if trimmed.to_ascii_lowercase().starts_with("0x") {
            "Hexadecimal"
        } else if trimmed.to_ascii_lowercase().starts_with("0b") {
            "Binary"
        } else {
            "Octal"
        }
    } else {
        "Expression"
    };
    let dst_badge = match val {
        Val::Bool(_) => "Boolean",
        Val::Num(_) => "Result",
    };
    Some(CalcResult {
        expression: expr_pretty,
        source_badge: Some(src_badge.to_string()),
        target_badge: Some(dst_badge.to_string()),
        payload: CalcPayload::Value {
            display: disp,
            copy_text: copy,
        },
        kind: CalcKind::Standard,
        can_chain: matches!(val, Val::Num(_)),
        freshness: None,
        live_tag: None,
    })
}

fn is_hex_bin_oct_literal(s: &str) -> bool {
    let l = s.trim().to_ascii_lowercase();
    l.starts_with("0x") || l.starts_with("0b") || l.starts_with("0o")
}

fn strip_trailing_operator(s: &str) -> Option<(&str, char)> {
    let t = s.trim_end();
    let last = t.chars().last()?;
    if matches!(last, '+' | '-' | '−' | '*' | '×' | '/' | '÷' | '^') {
        let before = t[..t.len() - last.len_utf8()].trim_end();
        if !before.is_empty() {
            return Some((before, last));
        }
    }
    None
}

fn eval_expr_value(s: &str) -> Option<Val> {
    let norm = normalize_spoken(s);
    let toks = tokenize(&norm)?;
    if toks.is_empty() {
        return None;
    }
    let mut p = Parser { toks: &toks, pos: 0 };
    let v = p.parse_compare()?;
    if p.pos != toks.len() {
        return None;
    }
    Some(v)
}

fn eval_scalar(s: &str) -> Option<f64> {
    match eval_expr_value(s)? {
        Val::Num(n) if n.is_finite() => Some(n),
        _ => None,
    }
}

fn format_val(v: Val) -> (String, String) {
    match v {
        Val::Bool(b) => {
            let s = if b { "true" } else { "false" };
            (s.to_string(), s.to_string())
        }
        Val::Num(n) => {
            let disp = format_number(n, 10);
            let copy = strip_commas(&disp);
            (disp, copy)
        }
    }
}

fn pretty_expression(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '*' => out.push('×'),
            '/' => out.push('÷'),
            _ => out.push(ch),
        }
    }
    out
}

fn try_base_conversion(raw: &str) -> Option<CalcResult> {
    let lower = raw.to_ascii_lowercase();
    for sep in [" into ", " to ", " in ", " as ", " -> ", " → "] {
        if let Some(idx) = lower.rfind(sep) {
            let lhs = raw[..idx].trim();
            let rhs = lower[idx + sep.len()..].trim();
            let (radix, label, prefix) = match rhs {
                "hex" | "hexadecimal" | "base 16" | "base16" => (16u32, "Hexadecimal", "0x"),
                "bin" | "binary" | "base 2" | "base2" => (2, "Binary", "0b"),
                "oct" | "octal" | "base 8" | "base8" => (8, "Octal", "0o"),
                "dec" | "decimal" | "base 10" | "base10" => (10, "Decimal", ""),
                _ => {
                    if let Some(b_str) = rhs.strip_prefix("base ").or_else(|| rhs.strip_prefix("base"))
                        && let Ok(b) = b_str.trim().parse::<u32>()
                        && (2..=36).contains(&b)
                    {
                        (b, "Base", "")
                    } else {
                        continue;
                    }
                }
            };
            let n = eval_scalar(lhs)?;
            if !n.is_finite() || (n - n.round()).abs() > 1e-9 || n.abs() > 9.0e15 {
                return None;
            }
            let int = n.round() as i64;
            let sign = if int < 0 { "-" } else { "" };
            let mag = int.unsigned_abs();
            let encoded = format_radix(mag, radix);
            let out = if radix == 16 {
                format!("{sign}{prefix}{}", encoded.to_ascii_uppercase())
            } else {
                format!("{sign}{prefix}{encoded}")
            };
            let dst_badge = if label == "Base" {
                format!("Base {radix}")
            } else {
                label.to_string()
            };
            return Some(CalcResult {
                expression: lhs.to_string(),
                source_badge: Some(if is_hex_bin_oct_literal(lhs) {
                    "Radix".to_string()
                } else {
                    "Decimal".to_string()
                }),
                target_badge: Some(dst_badge),
                payload: CalcPayload::Value {
                    display: out.clone(),
                    copy_text: out,
                },
                kind: CalcKind::Standard,
                can_chain: radix == 10,
                freshness: None,
                live_tag: None,
            });
        }
    }
    None
}

fn format_radix(mut n: u64, radix: u32) -> String {
    if n == 0 {
        return "0".to_string();
    }
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut buf = Vec::new();
    while n > 0 {
        buf.push(digits[(n % radix as u64) as usize] as char);
        n /= radix as u64;
    }
    buf.into_iter().rev().collect()
}

fn try_spoken_math(raw: &str) -> Option<CalcResult> {
    let lower = raw.to_ascii_lowercase();

    // `is 97 prime`
    if let Some(rest) = lower.strip_prefix("is ")
        && let Some(num_s) = rest.strip_suffix(" prime").or_else(|| rest.strip_suffix(" a prime"))
    {
        let n = eval_scalar(num_s.trim())?;
        if n < 0.0 || (n - n.round()).abs() > 1e-9 || n > 9.0e15 {
            return None;
        }
        let u = n.round() as u64;
        let prime = is_prime(u);
        let disp = if prime { "Yes (prime)" } else { "No (composite)" };
        return Some(make_std(
            raw.to_string(),
            "Number",
            disp.to_string(),
            if prime { "true" } else { "false" }.to_string(),
            "Prime Check",
            false,
        ));
    }

    // `factors of 360`
    if let Some(rest) = lower.strip_prefix("factors of ") {
        let n = eval_scalar(rest.trim())?;
        if n < 1.0 || (n - n.round()).abs() > 1e-9 || n > 1_000_000.0 {
            return None;
        }
        let u = n.round() as u64;
        let mut divs = Vec::new();
        let mut i = 1u64;
        while i * i <= u {
            if u.is_multiple_of(i) {
                divs.push(i);
                if i != u / i {
                    divs.push(u / i);
                }
            }
            i += 1;
        }
        divs.sort_unstable();
        let s = divs
            .iter()
            .map(|d| d.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Some(make_std(
            format!("Factors of {u}"),
            "Integer",
            s.clone(),
            s,
            "Factors",
            false,
        ));
    }

    // `5 choose 3`
    if let Some(idx) = lower.find(" choose ") {
        let a = eval_scalar(lower[..idx].trim())?;
        let b = eval_scalar(lower[idx + 8..].trim())?;
        let val = ncr(a, b)?;
        let (d, c) = format_val(Val::Num(val));
        return Some(make_std(raw.to_string(), "Combinatorics", d, c, "Combinations", true));
    }

    // List statistics: `average of 10, 20, 30`, `median of 3, 1, 2`, `sum of 10, 20, 30`.
    for (prefix, badge, mode) in [
        ("average of ", "Average", "avg"),
        ("mean of ", "Average", "avg"),
        ("median of ", "Median", "median"),
        ("sum of ", "Sum", "sum"),
        ("min of ", "Minimum", "min"),
        ("max of ", "Maximum", "max"),
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let nums: Vec<f64> = rest
                .split([','])
                .flat_map(|p| p.split(" and "))
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .filter_map(eval_scalar)
                .collect();
            if nums.len() >= 2 {
                let val = match mode {
                    "avg" => nums.iter().sum::<f64>() / nums.len() as f64,
                    "sum" => nums.iter().sum::<f64>(),
                    "min" => nums.iter().copied().fold(f64::INFINITY, f64::min),
                    "max" => nums.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    "median" => compute_median(&nums),
                    _ => return None,
                };
                let (d, c) = format_val(Val::Num(val));
                return Some(make_std(raw.to_string(), "List", d, c, badge, true));
            }
        }
    }

    // `0.75 as fraction` / `0.75 to frac`
    for sep in [" as fraction", " to fraction", " in fraction", " as frac", " to frac"] {
        if let Some(lhs) = lower.strip_suffix(sep) {
            let x = eval_scalar(lhs.trim())?;
            let (num, den) = to_fraction(x, 10_000)?;
            let out = if den == 1 {
                format!("{num}")
            } else {
                format!("{num}/{den}")
            };
            return Some(make_std(lhs.trim().to_string(), "Decimal", out.clone(), out, "Fraction", false));
        }
    }

    // Compound interest: `1000 after 5 years at 7%`
    if let Some(after_idx) = lower.find(" after ")
        && let Some(at_idx) = lower.find(" at ")
        && at_idx > after_idx
    {
        let p_str = raw[..after_idx].trim().trim_start_matches('$').trim();
        let term_str = lower[after_idx + 7..at_idx].trim();
        let rate_str = lower[at_idx + 4..].trim().trim_end_matches('%').trim();
        let term_parts: Vec<&str> = term_str.split_whitespace().collect();
        if term_parts.len() == 2
            && matches!(term_parts[1], "yr" | "yrs" | "year" | "years")
            && let (Some(p), Ok(years), Some(rate_pct)) = (
                eval_scalar(p_str),
                term_parts[0].parse::<f64>(),
                eval_scalar(rate_str),
            )
            && p > 0.0
            && years >= 0.0
            && rate_pct.is_finite()
        {
            let fv = p * (1.0 + rate_pct / 100.0).powf(years);
            let (d, c) = format_val(Val::Num(fv));
            return Some(make_std(
                raw.to_string(),
                "Compound",
                d,
                c,
                "Future Value",
                true,
            ));
        }
    }

    None
}

fn try_percent_phrases(raw: &str) -> Option<CalcResult> {
    let lower = raw.to_ascii_lowercase();

    // `20% off 150`
    if let Some(idx) = lower.find("% off ")
        && let (Some(pct), Some(base)) = (
            eval_scalar(lower[..idx].trim()),
            eval_scalar(lower[idx + 6..].trim()),
        )
    {
        let val = base * (1.0 - pct / 100.0);
        let (d, c) = format_val(Val::Num(val));
        return Some(make_std(raw.to_string(), "Discount", d, c, "Discounted", true));
    }

    // `15% tip on 80`
    if let Some(idx) = lower.find("% tip on ")
        && let (Some(pct), Some(base)) = (
            eval_scalar(lower[..idx].trim()),
            eval_scalar(lower[idx + 9..].trim()),
        )
    {
        let val = base * (pct / 100.0);
        let (d, c) = format_val(Val::Num(val));
        return Some(make_std(raw.to_string(), "Tip", d, c, "Tip", true));
    }

    // `20% of 500`
    if let Some(idx) = lower.find("% of ")
        && let (Some(pct), Some(base)) = (
            eval_scalar(lower[..idx].trim()),
            eval_scalar(lower[idx + 5..].trim()),
        )
    {
        let val = base * (pct / 100.0);
        let (d, c) = format_val(Val::Num(val));
        return Some(make_std(raw.to_string(), "Percent", d, c, "Result", true));
    }

    // `10% tax on 100`
    if let Some(idx) = lower.find("% tax on ")
        && let (Some(pct), Some(base)) = (
            eval_scalar(lower[..idx].trim()),
            eval_scalar(lower[idx + 9..].trim()),
        )
    {
        let val = base * (1.0 + pct / 100.0);
        let (d, c) = format_val(Val::Num(val));
        return Some(make_std(raw.to_string(), "Tax", d, c, "Total", true));
    }

    // `45 is what % of 200` / `45 as % of 200`
    for sep in [" is what % of ", " is what percent of ", " as % of ", " as percent of "] {
        if let Some(idx) = lower.find(sep) {
            let part = eval_scalar(lower[..idx].trim())?;
            let whole = eval_scalar(lower[idx + sep.len()..].trim())?;
            if whole == 0.0 {
                return None;
            }
            let pct = (part / whole) * 100.0;
            let num = format_number(pct, 6);
            return Some(make_std(
                raw.to_string(),
                "Percent",
                format!("{num}%"),
                format!("{}%", strip_commas(&num)),
                "Percentage",
                true,
            ));
        }
    }

    // `what % of 200 is 45`
    if let Some(rest) = lower
        .strip_prefix("what % of ")
        .or_else(|| lower.strip_prefix("what percent of "))
        && let Some(idx) = rest.find(" is ")
    {
        let whole = eval_scalar(rest[..idx].trim())?;
        let part = eval_scalar(rest[idx + 4..].trim())?;
        if whole == 0.0 {
            return None;
        }
        let pct = (part / whole) * 100.0;
        let num = format_number(pct, 6);
        return Some(make_std(
            raw.to_string(),
            "Percent",
            format!("{num}%"),
            format!("{}%", strip_commas(&num)),
            "Percentage",
            true,
        ));
    }

    // `% change from 80 to 100`
    for pref in ["% change from ", "percent change from ", "percentage change from "] {
        if let Some(rest) = lower.strip_prefix(pref)
            && let Some(idx) = rest.find(" to ")
        {
            let a = eval_scalar(rest[..idx].trim())?;
            let b = eval_scalar(rest[idx + 4..].trim())?;
            if a == 0.0 {
                return None;
            }
            let pct = ((b - a) / a) * 100.0;
            let num = format_number(pct, 6);
            let sign = if pct > 0.0 { "+" } else { "" };
            return Some(make_std(
                raw.to_string(),
                "Change",
                format!("{sign}{num}%"),
                format!("{sign}{}%", strip_commas(&num)),
                "Percent Change",
                true,
            ));
        }
    }

    // `increase 80 by 25%` / `decrease 80 by 25%`
    for (pref, sign, badge) in [
        ("increase ", 1.0, "Increased"),
        ("decrease ", -1.0, "Decreased"),
    ] {
        if let Some(rest) = lower.strip_prefix(pref)
            && let Some(idx) = rest.find(" by ")
        {
            let base = eval_scalar(rest[..idx].trim())?;
            let pct = eval_scalar(rest[idx + 4..].trim().trim_end_matches('%'))?;
            let val = base * (1.0 + sign * pct / 100.0);
            let (d, c) = format_val(Val::Num(val));
            return Some(make_std(raw.to_string(), "Percent", d, c, badge, true));
        }
    }

    None
}

fn try_split(raw: &str) -> Option<CalcResult> {
    let lower = raw.to_ascii_lowercase();
    if let Some(idx) = lower.rfind(" split ") {
        let lhs = raw[..idx].trim();
        let rhs = lower[idx + 7..]
            .trim()
            .trim_end_matches(" ways")
            .trim_end_matches(" people")
            .trim_end_matches(" friends")
            .trim();
        let n: u32 = rhs.parse().ok()?;
        if !(1..=10_000).contains(&n) {
            return None;
        }
        let amt = eval_scalar(lhs)?;
        let (d, c) = format_val(Val::Num(amt / n as f64));
        return Some(make_std(raw.to_string(), "Split", d, c, "Per Person", true));
    }
    None
}

fn make_std(
    expr: String,
    src_badge: &str,
    display: String,
    copy: String,
    dst_badge: &str,
    can_chain: bool,
) -> CalcResult {
    CalcResult {
        expression: expr,
        source_badge: Some(src_badge.to_string()),
        target_badge: Some(dst_badge.to_string()),
        payload: CalcPayload::Value {
            display,
            copy_text: copy,
        },
        kind: CalcKind::Standard,
        can_chain,
        freshness: None,
        live_tag: None,
    }
}

fn normalize_spoken(s: &str) -> String {
    let mut out = s
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-")
        .replace('π', "pi");
    let replacements = [
        ("multiplied by", "*"),
        ("divided by", "/"),
        ("to the power of", "^"),
        ("raised to", "^"),
        ("square root of", "sqrt "),
        ("cube root of", "cbrt "),
        ("half of", "0.5 *"),
        ("quarter of", "0.25 *"),
        ("double ", "2 * "),
        ("triple ", "3 * "),
        (" plus ", " + "),
        (" minus ", " - "),
        (" times ", " * "),
        (" over ", " / "),
        (" mod ", " mod "),
        (" squared", "^2"),
        (" cubed", "^3"),
    ];
    let lower = out.to_ascii_lowercase();
    for (pat, rep) in replacements {
        if lower.contains(pat) {
            out = replace_ci(&out, pat, rep);
        }
    }
    out
}

fn replace_ci(s: &str, pat: &str, rep: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let mut result = String::with_capacity(s.len());
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find(pat) {
        let idx = pos + rel;
        result.push_str(&s[pos..idx]);
        result.push_str(rep);
        pos = idx + pat.len();
    }
    result.push_str(&s[pos..]);
    result
}

#[derive(Clone, Copy, Debug)]
enum Val {
    Num(f64),
    Bool(bool),
}

impl Val {
    fn as_num(self) -> Option<f64> {
        match self {
            Self::Num(n) if n.is_finite() => Some(n),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
enum Tok {
    Num(f64, bool),
    Pct,
    Bang,
    Ident(String),
    Op(String),
    LParen,
    RParen,
    Comma,
}

fn tokenize(s: &str) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            '%' => {
                out.push(Tok::Pct);
                i += 1;
            }
            '!' => {
                if chars.get(i + 1) == Some(&'=') {
                    out.push(Tok::Op("!=".to_string()));
                    i += 2;
                } else {
                    out.push(Tok::Bang);
                    i += 1;
                }
            }
            '+' | '-' | '*' | '/' | '^' | '&' | '|' => {
                let mut op = c.to_string();
                if c == '*' && chars.get(i + 1) == Some(&'*') {
                    op = "^".to_string();
                    i += 2;
                } else {
                    i += 1;
                }
                out.push(Tok::Op(op));
            }
            '=' if chars.get(i + 1) == Some(&'=') => {
                out.push(Tok::Op("==".to_string()));
                i += 2;
            }
            '=' => return None,
            '<' | '>' => {
                let next = chars.get(i + 1).copied();
                if next == Some('=') {
                    out.push(Tok::Op(format!("{c}=")));
                    i += 2;
                } else if next == Some(c) {
                    out.push(Tok::Op(format!("{c}{c}")));
                    i += 2;
                } else {
                    out.push(Tok::Op(c.to_string()));
                    i += 1;
                }
            }
            '0' if matches!(chars.get(i + 1), Some('x' | 'X' | 'b' | 'B' | 'o' | 'O')) => {
                let kind = chars[i + 1].to_ascii_lowercase();
                let radix = match kind {
                    'x' => 16,
                    'b' => 2,
                    _ => 8,
                };
                i += 2;
                let start = i;
                while i < chars.len() && (chars[i].is_digit(radix) || chars[i] == '_') {
                    i += 1;
                }
                if i == start {
                    return None;
                }
                let digits: String = chars[start..i].iter().filter(|&&ch| ch != '_').collect();
                let parsed = u64::from_str_radix(&digits, radix).ok()?;
                out.push(Tok::Num(parsed as f64, true));
            }
            '0'..='9' | '.' => {
                let start = i;
                let mut seen_dot = false;
                let mut seen_digit = false;
                let mut is_shorthand = false;
                while i < chars.len() {
                    let ch = chars[i];
                    if ch.is_ascii_digit() {
                        seen_digit = true;
                        i += 1;
                    } else if ch == ','
                        && seen_digit
                        && !seen_dot
                        && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit())
                    {
                        i += 1;
                    } else if ch == '.' && !seen_dot {
                        seen_dot = true;
                        i += 1;
                    } else {
                        break;
                    }
                }
                if !seen_digit {
                    return None;
                }
                // Scientific notation (`1e5`, `2.5e-3`).
                if matches!(chars.get(i), Some('e' | 'E')) {
                    let n1 = chars.get(i + 1).copied();
                    let n2 = chars.get(i + 2).copied();
                    if n1.is_some_and(|d| d.is_ascii_digit())
                        || (matches!(n1, Some('+' | '-')) && n2.is_some_and(|d| d.is_ascii_digit()))
                    {
                        is_shorthand = true;
                        i += 1;
                        if matches!(chars.get(i), Some('+' | '-')) {
                            i += 1;
                        }
                        while i < chars.len() && chars[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                }
                let raw: String = chars[start..i].iter().collect();
                let mut val: f64 = strip_commas(&raw).parse().ok()?;
                if !val.is_finite() {
                    return None;
                }
                // Scale suffixes: `10k`, `2.5m`, `1.2b`, `thousand`, `million`, `billion`, `trillion`.
                if i < chars.len() && chars[i].is_ascii_alphabetic() {
                    let w_start = i;
                    while i < chars.len() && chars[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word: String = chars[w_start..i].iter().collect();
                    match word.to_ascii_lowercase().as_str() {
                        "k" | "thousand" => {
                            val *= 1e3;
                            is_shorthand = true;
                        }
                        "m" | "million" => {
                            val *= 1e6;
                            is_shorthand = true;
                        }
                        "b" | "bn" | "billion" => {
                            val *= 1e9;
                            is_shorthand = true;
                        }
                        "t" | "tn" | "trillion" => {
                            val *= 1e12;
                            is_shorthand = true;
                        }
                        _ => i = w_start,
                    }
                }
                out.push(Tok::Num(val, is_shorthand));
            }
            _ if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let ident: String = chars[start..i].iter().collect();
                let low = ident.to_ascii_lowercase();
                if low == "mod" {
                    out.push(Tok::Op("mod".to_string()));
                } else if low == "xor" {
                    out.push(Tok::Op("xor".to_string()));
                } else if low == "x" && !out.is_empty() && can_precede_mul(out.last()) {
                    out.push(Tok::Op("*".to_string()));
                } else {
                    out.push(Tok::Ident(low));
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

fn can_precede_mul(tok: Option<&Tok>) -> bool {
    matches!(tok, Some(Tok::Num(_, _) | Tok::RParen | Tok::Bang | Tok::Pct | Tok::Ident(_)))
}

struct Parser<'a> {
    toks: &'a [Tok],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn parse_compare(&mut self) -> Option<Val> {
        let mut lhs = self.parse_bitwise()?;
        if let Some(Tok::Op(op)) = self.peek()
            && matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=")
        {
            let op = op.clone();
            self.pos += 1;
            let rhs = self.parse_bitwise()?;
            let a = lhs.as_num()?;
            let b = rhs.as_num()?;
            lhs = Val::Bool(match op.as_str() {
                "==" => (a - b).abs() < 1e-12,
                "!=" => (a - b).abs() >= 1e-12,
                "<" => a < b,
                "<=" => a <= b,
                ">" => a > b,
                ">=" => a >= b,
                _ => return None,
            });
        }
        Some(lhs)
    }

    fn parse_bitwise(&mut self) -> Option<Val> {
        let mut lhs = self.parse_shift()?;
        while let Some(Tok::Op(op)) = self.peek() {
            if !matches!(op.as_str(), "&" | "|" | "xor") {
                break;
            }
            let op = op.clone();
            self.pos += 1;
            let rhs = self.parse_shift()?;
            let a = lhs.as_num()?.round() as i64;
            let b = rhs.as_num()?.round() as i64;
            lhs = Val::Num(match op.as_str() {
                "&" => (a & b) as f64,
                "|" => (a | b) as f64,
                "xor" => (a ^ b) as f64,
                _ => return None,
            });
        }
        Some(lhs)
    }

    fn parse_shift(&mut self) -> Option<Val> {
        let mut lhs = self.parse_add()?;
        while let Some(Tok::Op(op)) = self.peek() {
            if !matches!(op.as_str(), "<<" | ">>") {
                break;
            }
            let op = op.clone();
            self.pos += 1;
            let rhs = self.parse_add()?;
            let a = lhs.as_num()?.round() as i64;
            let b = rhs.as_num()?.round() as i64;
            if !(0..64).contains(&b) {
                return None;
            }
            lhs = Val::Num(match op.as_str() {
                "<<" => (a.wrapping_shl(b as u32)) as f64,
                ">>" => (a.wrapping_shr(b as u32)) as f64,
                _ => return None,
            });
        }
        Some(lhs)
    }

    fn parse_add(&mut self) -> Option<Val> {
        let mut lhs = self.parse_mul()?;
        while let Some(Tok::Op(op)) = self.peek() {
            if !matches!(op.as_str(), "+" | "-") {
                break;
            }
            let op = op.clone();
            self.pos += 1;
            // Handle relative percentage: `500 + 18%`, `500 - 20%`.
            let mark = self.pos;
            if let Some(Tok::Num(pct_n, _)) = self.toks.get(mark)
                && matches!(self.toks.get(mark + 1), Some(Tok::Pct))
            {
                let a = lhs.as_num()?;
                let sign = if op == "+" { 1.0 } else { -1.0 };
                lhs = Val::Num(a * (1.0 + sign * pct_n / 100.0));
                self.pos = mark + 2;
                continue;
            }
            let rhs = self.parse_mul()?;
            let a = lhs.as_num()?;
            let b = rhs.as_num()?;
            lhs = Val::Num(if op == "+" { a + b } else { a - b });
        }
        Some(lhs)
    }

    fn parse_mul(&mut self) -> Option<Val> {
        let mut lhs = self.parse_unary()?;
        loop {
            if let Some(Tok::Op(op)) = self.peek()
                && matches!(op.as_str(), "*" | "/" | "mod")
            {
                let op = op.clone();
                self.pos += 1;
                let rhs = self.parse_unary()?;
                let a = lhs.as_num()?;
                let b = rhs.as_num()?;
                lhs = Val::Num(match op.as_str() {
                    "*" => a * b,
                    "/" => {
                        if b == 0.0 {
                            return None;
                        }
                        a / b
                    }
                    "mod" => {
                        if b == 0.0 {
                            return None;
                        }
                        a % b
                    }
                    _ => return None,
                });
                continue;
            }
            // Modulo operator `%` when followed by an operand (`12 % 5`).
            if matches!(self.peek(), Some(Tok::Pct))
                && matches!(self.toks.get(self.pos + 1), Some(Tok::Num(_, _) | Tok::LParen | Tok::Ident(_)))
            {
                self.pos += 1;
                let rhs = self.parse_unary()?;
                let a = lhs.as_num()?;
                let b = rhs.as_num()?;
                if b == 0.0 {
                    return None;
                }
                lhs = Val::Num(a % b);
                continue;
            }
            // Implicit multiplication: `2pi`, `5(3+1)`, `2sqrt(9)`.
            if matches!(self.peek(), Some(Tok::LParen | Tok::Ident(_))) {
                let rhs = self.parse_unary()?;
                lhs = Val::Num(lhs.as_num()? * rhs.as_num()?);
                continue;
            }
            break;
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<Val> {
        if let Some(Tok::Op(op)) = self.peek() {
            if op == "-" {
                self.pos += 1;
                return Some(Val::Num(-self.parse_unary()?.as_num()?));
            }
            if op == "+" {
                self.pos += 1;
                return self.parse_unary();
            }
        }
        self.parse_pow()
    }

    fn parse_pow(&mut self) -> Option<Val> {
        let base = self.parse_postfix()?;
        if let Some(Tok::Op(op)) = self.peek()
            && op == "^"
        {
            self.pos += 1;
            let exp = self.parse_unary()?;
            let res = base.as_num()?.powf(exp.as_num()?);
            if !res.is_finite() {
                return None;
            }
            return Some(Val::Num(res));
        }
        Some(base)
    }

    fn parse_postfix(&mut self) -> Option<Val> {
        let mut val = self.parse_primary()?;
        loop {
            match self.peek() {
                Some(Tok::Bang) => {
                    self.pos += 1;
                    val = Val::Num(factorial(val.as_num()?)?);
                }
                Some(Tok::Pct) => {
                    // Only consume as postfix `/100` when NOT acting as binary modulo.
                    if matches!(self.toks.get(self.pos + 1), Some(Tok::Num(_, _) | Tok::LParen | Tok::Ident(_))) {
                        break;
                    }
                    self.pos += 1;
                    val = Val::Num(val.as_num()? / 100.0);
                }
                _ => break,
            }
        }
        Some(val)
    }

    fn parse_primary(&mut self) -> Option<Val> {
        let tok = self.peek()?.clone();
        match tok {
            Tok::Num(n, _) => {
                self.pos += 1;
                Some(Val::Num(n))
            }
            Tok::LParen => {
                self.pos += 1;
                let inner = self.parse_compare()?;
                if !matches!(self.peek(), Some(Tok::RParen)) {
                    return None;
                }
                self.pos += 1;
                Some(inner)
            }
            Tok::Ident(name) => {
                self.pos += 1;
                // Constants
                if !matches!(self.peek(), Some(Tok::LParen)) {
                    return match name.as_str() {
                        "pi" => Some(Val::Num(PI)),
                        "e" => Some(Val::Num(E)),
                        "tau" => Some(Val::Num(TAU)),
                        "phi" => Some(Val::Num(PHI)),
                        _ => {
                            // Allow spoken unary call without parens: `sqrt 16`, `cbrt 27`.
                            if matches!(name.as_str(), "sqrt" | "cbrt" | "abs" | "ln" | "log" | "log2" | "log10" | "sin" | "cos" | "tan") {
                                let arg = self.parse_pow()?.as_num()?;
                                return eval_func(&name, &[arg]).map(Val::Num);
                            }
                            None
                        }
                    };
                }
                // Function call: `name(arg1, arg2, ...)`
                self.pos += 1; // skip '('
                let mut args = Vec::new();
                if !matches!(self.peek(), Some(Tok::RParen)) {
                    loop {
                        args.push(self.parse_compare()?.as_num()?);
                        if matches!(self.peek(), Some(Tok::Comma)) {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                }
                if !matches!(self.peek(), Some(Tok::RParen)) {
                    return None;
                }
                self.pos += 1;
                eval_func(&name, &args).map(Val::Num)
            }
            _ => None,
        }
    }
}

fn eval_func(name: &str, args: &[f64]) -> Option<f64> {
    let res = match (name, args) {
        ("sqrt", &[x]) => x.sqrt(),
        ("cbrt", &[x]) => x.cbrt(),
        ("abs", &[x]) => x.abs(),
        ("sin", &[x]) => x.sin(),
        ("cos", &[x]) => x.cos(),
        ("tan", &[x]) => x.tan(),
        ("asin" | "arcsin", &[x]) => x.asin(),
        ("acos" | "arccos", &[x]) => x.acos(),
        ("atan" | "arctan", &[x]) => x.atan(),
        ("atan2", &[y, x]) => y.atan2(x),
        ("sinh", &[x]) => x.sinh(),
        ("cosh", &[x]) => x.cosh(),
        ("tanh", &[x]) => x.tanh(),
        ("cot", &[x]) => 1.0 / x.tan(),
        ("sec", &[x]) => 1.0 / x.cos(),
        ("csc", &[x]) => 1.0 / x.sin(),
        ("ln", &[x]) => x.ln(),
        ("log" | "log10", &[x]) => x.log10(),
        ("log", &[x, base]) => x.log(base),
        ("log2", &[x]) => x.log2(),
        ("exp", &[x]) => x.exp(),
        ("floor", &[x]) => x.floor(),
        ("ceil", &[x]) => x.ceil(),
        ("round", &[x]) => x.round(),
        ("round", &[x, dp]) => {
            let f = 10f64.powf(dp.clamp(0.0, 12.0));
            (x * f).round() / f
        }
        ("trunc", &[x]) => x.trunc(),
        ("sign", &[x]) => {
            if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        ("pow", &[a, b]) => a.powf(b),
        ("hypot", &[a, b]) => a.hypot(b),
        ("gcd", &[a, b]) => gcd_u64(a.abs().round() as u64, b.abs().round() as u64) as f64,
        ("lcm", &[a, b]) => {
            let x = a.abs().round() as u64;
            let y = b.abs().round() as u64;
            if x == 0 || y == 0 {
                0.0
            } else {
                ((x / gcd_u64(x, y)) * y) as f64
            }
        }
        ("choose" | "ncr", &[n, k]) => ncr(n, k)?,
        ("npr", &[n, k]) => npr(n, k)?,
        ("min", xs) if !xs.is_empty() => xs.iter().copied().fold(f64::INFINITY, f64::min),
        ("max", xs) if !xs.is_empty() => xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        ("sum", xs) if !xs.is_empty() => xs.iter().sum(),
        ("avg" | "mean" | "average", xs) if !xs.is_empty() => xs.iter().sum::<f64>() / xs.len() as f64,
        ("median", xs) if !xs.is_empty() => compute_median(xs),
        ("count", xs) => xs.len() as f64,
        ("stddev", xs) if xs.len() >= 2 => {
            let mean = xs.iter().sum::<f64>() / xs.len() as f64;
            let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (xs.len() - 1) as f64;
            var.sqrt()
        }
        _ => return None,
    };
    if res.is_finite() { Some(res) } else { None }
}

fn factorial(x: f64) -> Option<f64> {
    if !(0.0..=170.0).contains(&x) || (x - x.round()).abs() > 1e-9 {
        return None;
    }
    let n = x.round() as u64;
    let mut acc = 1.0f64;
    for i in 2..=n {
        acc *= i as f64;
    }
    if acc.is_finite() { Some(acc) } else { None }
}

fn ncr(n: f64, k: f64) -> Option<f64> {
    if n < 0.0 || k < 0.0 || k > n || (n - n.round()).abs() > 1e-9 || (k - k.round()).abs() > 1e-9 {
        return None;
    }
    let nn = n.round() as u64;
    let kk = (k.round() as u64).min(nn - k.round() as u64);
    let mut acc = 1.0f64;
    for i in 1..=kk {
        acc = acc * (nn - kk + i) as f64 / i as f64;
    }
    if acc.is_finite() { Some(acc.round()) } else { None }
}

fn npr(n: f64, k: f64) -> Option<f64> {
    if n < 0.0 || k < 0.0 || k > n || (n - n.round()).abs() > 1e-9 || (k - k.round()).abs() > 1e-9 {
        return None;
    }
    let nn = n.round() as u64;
    let kk = k.round() as u64;
    let mut acc = 1.0f64;
    for i in 0..kk {
        acc *= (nn - i) as f64;
    }
    if acc.is_finite() { Some(acc.round()) } else { None }
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

fn is_prime(n: u64) -> bool {
    if n < 2 {
        return false;
    }
    if n == 2 || n == 3 {
        return true;
    }
    if n.is_multiple_of(2) || n.is_multiple_of(3) {
        return false;
    }
    let mut i = 5u64;
    while i * i <= n {
        if n.is_multiple_of(i) || n.is_multiple_of(i + 2) {
            return false;
        }
        i += 6;
    }
    true
}

fn compute_median(xs: &[f64]) -> f64 {
    let mut sorted = xs.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) * 0.5
    } else {
        sorted[mid]
    }
}

fn to_fraction(x: f64, max_den: i64) -> Option<(i64, i64)> {
    if !x.is_finite() {
        return None;
    }
    let sign = if x < 0.0 { -1 } else { 1 };
    let val = x.abs();
    let mut best_num = val.round() as i64;
    let mut best_den = 1i64;
    let mut best_err = (val - best_num as f64).abs();
    for den in 1..=max_den {
        let num = (val * den as f64).round() as i64;
        let err = (val - num as f64 / den as f64).abs();
        if err < best_err {
            best_err = err;
            best_num = num;
            best_den = den;
            if best_err < 1e-9 {
                break;
            }
        }
    }
    if best_err > 1e-6 {
        return None;
    }
    let g = gcd_u64(best_num.unsigned_abs(), best_den.unsigned_abs()) as i64;
    Some((sign * best_num / g, best_den / g))
}
