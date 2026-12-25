//! Comprehensive unit conversion, composite quantity, and arithmetic engine.

use super::{CalcConfig, CalcKind, CalcPayload, CalcResult, format_number, strip_commas};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitCat {
    Length,
    Weight,
    Volume,
    Area,
    Temp,
    Speed,
    Pace,
    Time,
    Data,
    DataRate,
    Energy,
    Power,
    Pressure,
    Frequency,
    Angle,
    FuelEcon,
    FuelCons,
    Css,
}

impl UnitCat {
    pub fn name(self) -> &'static str {
        match self {
            Self::Length => "Length",
            Self::Weight => "Weight",
            Self::Volume => "Volume",
            Self::Area => "Area",
            Self::Temp => "Temperature",
            Self::Speed => "Speed",
            Self::Pace => "Pace",
            Self::Time => "Time",
            Self::Data => "Digital Storage",
            Self::DataRate => "Data Rate",
            Self::Energy => "Energy",
            Self::Power => "Power",
            Self::Pressure => "Pressure",
            Self::Frequency => "Frequency",
            Self::Angle => "Angle",
            Self::FuelEcon => "Fuel Economy",
            Self::FuelCons => "Fuel Consumption",
            Self::Css => "CSS Size",
        }
    }

    fn compatible(self, other: Self) -> bool {
        self == other
            || matches!(
                (self, other),
                (Self::Speed, Self::Pace)
                    | (Self::Pace, Self::Speed)
                    | (Self::FuelEcon, Self::FuelCons)
                    | (Self::FuelCons, Self::FuelEcon)
            )
    }
}

#[derive(Clone, Copy, Debug)]
struct UnitDef {
    symbol: &'static str,
    label: &'static str,
    cat: UnitCat,
    /// Factor to multiply value by to reach category base unit (ignored for Temp/reciprocal special cases).
    to_base: f64,
    /// Default auto-conversion target symbol for bare quantities.
    auto_target: &'static str,
    /// Zero-space CSS copy formatting (`32px`, `1.5rem`).
    css_tight_copy: bool,
}

/// Returns category name if `raw` parses as a unit target word (used for mismatch errors).
pub fn unit_category_for_target(raw: &str) -> Option<&'static str> {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("timespan") || t.eq_ignore_ascii_case("duration") {
        return Some("Time");
    }
    lookup_unit(t).map(|u| u.cat.name())
}

/// Returns category name if `raw` parses as a quantity with a unit (used for mismatch errors).
pub fn detect_unit_category(raw: &str) -> Option<&'static str> {
    parse_quantity_expr(raw, 16.0).map(|(q, _)| q.unit.cat.name())
}

pub fn evaluate_units(raw: &str, config: &CalcConfig) -> Option<CalcResult> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Trailing operator preview (`10kg +`).
    if let Some(prefix) = strip_trailing_op(trimmed)
        && let Some(mut res) = evaluate_units_inner(prefix, config)
    {
        res.expression = trimmed.to_string();
        return Some(res);
    }

    evaluate_units_inner(trimmed, config)
}

fn strip_trailing_op(s: &str) -> Option<&str> {
    let last = s.chars().last()?;
    if matches!(last, '+' | '-' | '−' | '*' | '×' | '/' | '÷') {
        let before = s[..s.len() - last.len_utf8()].trim_end();
        if !before.is_empty() {
            return Some(before);
        }
    }
    None
}

fn evaluate_units_inner(raw: &str, config: &CalcConfig) -> Option<CalcResult> {
    let rem_base = config.rem_base_px.max(1.0) as f64;
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();

    // 1. Worded conversions: `how many bytes in 4gb`, `how many feet in a mile`, `seconds in 3 days`, `convert 14 inches to cm`, `14 inches is how many cm`.
    if let Some((src_s, dst_s)) = parse_worded_conversion(trimmed, &lower) {
        return convert_pair(src_s, dst_s, rem_base, trimmed);
    }

    // 2. Explicit connector conversion: `<expr> to/in/into/as/-> <target>`.
    if let Some((lhs, rhs)) = split_last_connector(trimmed, &lower) {
        // Guard against bare `10k in` or `100` where rhs isn't a unit/mixed/timespan target.
        let rl = rhs.trim().to_ascii_lowercase();
        if rl == "timespan" || rl == "duration" {
            let (q, _) = parse_quantity_expr(lhs, rem_base)?;
            if q.unit.cat != UnitCat::Time {
                return Some(mismatch_error(
                    trimmed,
                    q.unit.cat.name(),
                    "Time",
                    format!("Cannot convert {} to Time.", q.unit.cat.name()),
                ));
            }
            let secs = to_base_val(q.value, q.unit, rem_base);
            let disp = format_timespan(secs);
            return Some(CalcResult {
                expression: format!("{} {}", format_number(q.value, 6), q.unit.symbol),
                source_badge: Some(q.unit.label.to_string()),
                target_badge: Some("Duration".to_string()),
                payload: CalcPayload::Value {
                    display: disp.clone(),
                    copy_text: disp,
                },
                kind: CalcKind::Unit,
                can_chain: false,
                freshness: None,
                live_tag: None,
            });
        }
        // Mixed targets: `1.75 m to feet and inches`, `2.5 kg to lb and oz`, `2.75 hours in hours and minutes`.
        if let Some((u_big, u_small)) = parse_mixed_target(rhs) {
            let (q, _) = parse_quantity_expr(lhs, rem_base)?;
            if !q.unit.cat.compatible(u_big.cat) || !u_big.cat.compatible(u_small.cat) {
                return Some(mismatch_error(
                    trimmed,
                    q.unit.cat.name(),
                    u_big.cat.name(),
                    format!("Cannot convert {} to {}.", q.unit.cat.name(), u_big.cat.name()),
                ));
            }
            let disp = format_mixed(q.value, q.unit, u_big, u_small, rem_base)?;
            return Some(CalcResult {
                expression: format!("{} {}", format_number(q.value, 6), q.unit.symbol),
                source_badge: Some(q.unit.label.to_string()),
                target_badge: Some(format!("{} & {}", u_big.label, u_small.label)),
                payload: CalcPayload::Value {
                    display: disp.clone(),
                    copy_text: disp,
                },
                kind: CalcKind::Unit,
                can_chain: false,
                freshness: None,
                live_tag: None,
            });
        }
        if let Some(res) = convert_pair(lhs, rhs, rem_base, trimmed) {
            return Some(res);
        }
    }

    // 3. Unit arithmetic / composite quantities without target (`10kg + 500g`, `5ft 10in`, `5'10"`, `1hr 30min`).
    if let Some((q, had_op_or_composite)) = parse_quantity_expr_checked(trimmed, rem_base) {
        if let Err(err_res) = q {
            return Some(err_res);
        }
        let q = q.ok()?;
        if had_op_or_composite {
            let (disp, copy) = fmt_unit_val(q.value, q.unit);
            return Some(CalcResult {
                expression: trimmed.to_string(),
                source_badge: Some(q.unit.label.to_string()),
                target_badge: Some(q.unit.label.to_string()),
                payload: CalcPayload::Value {
                    display: disp,
                    copy_text: copy,
                },
                kind: CalcKind::Unit,
                can_chain: true,
                freshness: None,
                live_tag: None,
            });
        }

        // 4. Bare-unit auto-conversion (`14inch`, `1m`, `100kg`, `72f`, `30c`, `10km`, `1hr`, `1u`, `24px`, `2rem`).
        // Guard: lowercase attached `10k` is thousands suffix (handled by math.rs), NOT Kelvin!
        if q.unit.symbol == "K" && is_lowercase_k_attached(trimmed) {
            return None;
        }
        // Require a digit so bare unit words like `"in"`, `"m"`, `"cup"`, `"min"` don't trigger as apps search.
        if !trimmed.bytes().any(|b| b.is_ascii_digit()) {
            return None;
        }
        // Special bare `1m` -> `3 ft 3.37 in`!
        if q.unit.symbol == "m" && q.value >= 0.5 && q.value < 100.0 {
            let ft = lookup_unit("ft")?;
            let inch = lookup_unit("in")?;
            let disp = format_mixed(q.value, q.unit, ft, inch, rem_base)?;
            return Some(CalcResult {
                expression: format!("{} {}", format_number(q.value, 6), q.unit.symbol),
                source_badge: Some(q.unit.label.to_string()),
                target_badge: Some("Feet & Inches".to_string()),
                payload: CalcPayload::Value {
                    display: disp.clone(),
                    copy_text: disp,
                },
                kind: CalcKind::Unit,
                can_chain: true,
                freshness: None,
                live_tag: None,
            });
        }
        let target = lookup_unit(q.unit.auto_target)?;
        let out_val = convert_value(q.value, q.unit, target, rem_base)?;
        let (disp, copy) = fmt_unit_val(out_val, target);
        return Some(CalcResult {
            expression: format!("{} {}", format_number(q.value, 6), q.unit.symbol),
            source_badge: Some(q.unit.label.to_string()),
            target_badge: Some(target.label.to_string()),
            payload: CalcPayload::Value {
                display: disp,
                copy_text: copy,
            },
            kind: CalcKind::Unit,
            can_chain: true,
            freshness: None,
            live_tag: None,
        });
    }

    None
}

fn is_lowercase_k_attached(s: &str) -> bool {
    let t = s.trim();
    t.ends_with('k')
        && t.len() >= 2
        && t.as_bytes()[t.len() - 2].is_ascii_digit()
}

fn convert_pair(src_s: &str, dst_s: &str, rem_base: f64, orig: &str) -> Option<CalcResult> {
    let target = lookup_unit(dst_s.trim())?;
    let q_res = parse_quantity_expr_checked(src_s, rem_base)?;
    let (q, _) = match q_res {
        (Ok(q), flag) => (q, flag),
        (Err(err_res), _) => return Some(err_res),
    };
    if !q.unit.cat.compatible(target.cat) {
        return Some(mismatch_error(
            orig,
            q.unit.cat.name(),
            target.cat.name(),
            format!("Cannot convert {} to {}.", q.unit.cat.name(), target.cat.name()),
        ));
    }
    let out_val = convert_value(q.value, q.unit, target, rem_base)?;
    let (disp, copy) = fmt_unit_val(out_val, target);
    Some(CalcResult {
        expression: if src_s.contains(' ') && (src_s.contains('+') || src_s.contains('-') || src_s.contains('\'')) {
            src_s.trim().to_string()
        } else {
            format!("{} {}", format_number(q.value, 6), q.unit.symbol)
        },
        source_badge: Some(q.unit.label.to_string()),
        target_badge: Some(target.label.to_string()),
        payload: CalcPayload::Value {
            display: disp,
            copy_text: copy,
        },
        kind: CalcKind::Unit,
        can_chain: true,
        freshness: None,
        live_tag: None,
    })
}

fn mismatch_error(expr: &str, src: &str, dst: &str, msg: String) -> CalcResult {
    CalcResult {
        expression: expr.to_string(),
        source_badge: Some(src.to_string()),
        target_badge: Some(dst.to_string()),
        payload: CalcPayload::Error(msg),
        kind: CalcKind::Unit,
        can_chain: false,
        freshness: None,
        live_tag: None,
    }
}

fn parse_worded_conversion<'a>(orig: &'a str, lower: &str) -> Option<(&'a str, &'a str)> {
    // `convert <src> to/in/into/as <dst>`
    if let Some(rest) = lower.strip_prefix("convert ") {
        let slice = &orig[orig.len() - rest.len()..];
        let sl = slice.to_ascii_lowercase();
        if let Some((a, b)) = split_last_connector(slice, &sl) {
            return Some((a, b));
        }
    }
    // `how many <dst> in/are in <src>`
    if let Some(rest) = lower.strip_prefix("how many ") {
        let slice = &orig[orig.len() - rest.len()..];
        let sl = slice.to_ascii_lowercase();
        for sep in [" are in ", " in ", " are there in "] {
            if let Some(idx) = sl.find(sep) {
                let dst = slice[..idx].trim();
                let mut src = slice[idx + sep.len()..].trim();
                if let Some(s) = src.strip_prefix("a ").or_else(|| src.strip_prefix("an ")) {
                    // Rewrite `a mile` -> `1 mile` handled via static check below
                    let u = lookup_unit(s.trim())?;
                    return Some((u.symbol, dst));
                }
                if !src.is_empty() && !dst.is_empty() {
                    if lookup_unit(src).is_some() {
                        // Guard: `"how many feet in mile"` -> treat as 1 mile.
                        src = src.trim();
                    }
                    return Some((src, dst));
                }
            }
        }
    }
    // `<src> is how many <dst>` / `<src> is what in <dst>`
    for sep in [" is how many ", " is what in ", " equals how many "] {
        if let Some(idx) = lower.find(sep) {
            let src = orig[..idx].trim();
            let dst = orig[idx + sep.len()..].trim();
            if !src.is_empty() && !dst.is_empty() {
                return Some((src, dst));
            }
        }
    }
    // `<dst> in <src>` only when `<dst>` is plural/known unit and `<src>` has a digit (`seconds in 3 days`).
    if let Some(idx) = lower.find(" in ") {
        let left = orig[..idx].trim();
        let right = orig[idx + 4..].trim();
        if lookup_unit(left).is_some()
            && !left.bytes().any(|b| b.is_ascii_digit())
            && right.bytes().any(|b| b.is_ascii_digit())
            && lookup_unit(right).is_none()
        {
            return Some((right, left));
        }
    }
    None
}

fn split_last_connector<'a>(orig: &'a str, lower: &str) -> Option<(&'a str, &'a str)> {
    for sep in [" into ", " to ", " in ", " as ", " -> ", " → "] {
        if let Some(idx) = lower.rfind(sep) {
            let lhs = orig[..idx].trim();
            let rhs = orig[idx + sep.len()..].trim();
            if !lhs.is_empty() && !rhs.is_empty() {
                return Some((lhs, rhs));
            }
        }
    }
    None
}

fn parse_mixed_target(rhs: &str) -> Option<(UnitDef, UnitDef)> {
    let lower = rhs.trim().to_ascii_lowercase();
    for sep in [" and ", " & "] {
        if let Some(idx) = lower.find(sep) {
            let a = lookup_unit(lower[..idx].trim())?;
            let b = lookup_unit(lower[idx + sep.len()..].trim())?;
            if a.cat == b.cat && !matches!(a.cat, UnitCat::Temp | UnitCat::FuelEcon | UnitCat::FuelCons | UnitCat::Pace) {
                return Some(if a.to_base >= b.to_base { (a, b) } else { (b, a) });
            }
        }
    }
    None
}

fn format_mixed(val: f64, from: UnitDef, big: UnitDef, small: UnitDef, rem_base: f64) -> Option<String> {
    let total_small = convert_value(val, from, small, rem_base)?;
    let ratio = to_base_val(1.0, big, rem_base) / to_base_val(1.0, small, rem_base);
    if ratio <= 0.0 || !ratio.is_finite() {
        return None;
    }
    let sign = if total_small < 0.0 { "-" } else { "" };
    let abs_small = total_small.abs();
    let whole_big = (abs_small / ratio).floor();
    let rem_small = abs_small - whole_big * ratio;
    let rem_str = if big.cat == UnitCat::Time && (rem_small - rem_small.round()).abs() < 1e-6 {
        format_number(rem_small.round(), 0)
    } else {
        format_number(rem_small, 2)
    };
    if whole_big == 0.0 {
        return Some(format!("{sign}{rem_str} {}", small.symbol));
    }
    if rem_small < 1e-6 {
        return Some(format!("{sign}{} {}", format_number(whole_big, 0), big.symbol));
    }
    Some(format!(
        "{sign}{} {} {rem_str} {}",
        format_number(whole_big, 0),
        big.symbol,
        small.symbol
    ))
}

fn format_timespan(total_secs: f64) -> String {
    let sign = if total_secs < 0.0 { "-" } else { "" };
    let mut rem = total_secs.abs().round() as u64;
    if rem == 0 {
        return "0 s".to_string();
    }
    let units = [
        (7 * 86_400, "wk"),
        (86_400, "day"),
        (3600, "hr"),
        (60, "min"),
        (1, "s"),
    ];
    let mut parts = Vec::new();
    for (div, lbl) in units {
        if rem >= div {
            let n = rem / div;
            rem %= div;
            parts.push(format!("{n} {lbl}"));
        }
    }
    format!("{sign}{}", parts.join(" "))
}

fn to_base_val(val: f64, u: UnitDef, rem_base: f64) -> f64 {
    match u.cat {
        UnitCat::Temp => match u.symbol {
            "°C" => val,
            "°F" => (val - 32.0) * 5.0 / 9.0,
            "K" => val - 273.15,
            _ => val,
        },
        UnitCat::Css => match u.symbol {
            "px" => val,
            "rem" | "em" => val * rem_base,
            _ => val * u.to_base,
        },
        _ => val * u.to_base,
    }
}

fn from_base_val(base: f64, u: UnitDef, rem_base: f64) -> f64 {
    match u.cat {
        UnitCat::Temp => match u.symbol {
            "°C" => base,
            "°F" => base * 9.0 / 5.0 + 32.0,
            "K" => base + 273.15,
            _ => base,
        },
        UnitCat::Css => match u.symbol {
            "px" => base,
            "rem" | "em" => base / rem_base,
            _ => base / u.to_base,
        },
        _ => base / u.to_base,
    }
}

fn convert_value(val: f64, from: UnitDef, to: UnitDef, rem_base: f64) -> Option<f64> {
    if from.symbol == to.symbol {
        return Some(val);
    }
    // Reciprocal conversions: Speed <-> Pace, FuelEcon <-> FuelCons.
    if (from.cat == UnitCat::Speed && to.cat == UnitCat::Pace)
        || (from.cat == UnitCat::Pace && to.cat == UnitCat::Speed)
    {
        if val == 0.0 {
            return None;
        }
        let base_from = val * from.to_base;
        let base_to = 1.0 / base_from;
        return Some(base_to / to.to_base);
    }
    if (from.cat == UnitCat::FuelEcon && to.cat == UnitCat::FuelCons)
        || (from.cat == UnitCat::FuelCons && to.cat == UnitCat::FuelEcon)
    {
        if val == 0.0 {
            return None;
        }
        // FuelEcon base = km/L; FuelCons base = L/100km -> reciprocal is 100.0 / x.
        let base_from = val * from.to_base;
        let base_to = 100.0 / base_from;
        return Some(base_to / to.to_base);
    }
    if from.cat != to.cat {
        return None;
    }
    let base = to_base_val(val, from, rem_base);
    let out = from_base_val(base, to, rem_base);
    if out.is_finite() { Some(out) } else { None }
}

fn fmt_unit_val(val: f64, u: UnitDef) -> (String, String) {
    let cleaned = if val.abs() < 1e-12 { 0.0 } else { val };
    let dp = match u.cat {
        UnitCat::Temp | UnitCat::Css => 4,
        UnitCat::Data if u.symbol == "B" || u.symbol == "bit" => 2,
        _ => 6,
    };
    let num_disp = format_number(cleaned, dp);
    let num_copy = strip_commas(&num_disp);
    if u.css_tight_copy {
        (format!("{num_disp} {}", u.symbol), format!("{num_copy}{}", u.symbol))
    } else {
        (format!("{num_disp} {}", u.symbol), num_copy)
    }
}

#[derive(Clone, Copy, Debug)]
struct Qty {
    value: f64,
    unit: UnitDef,
}

fn parse_quantity_expr(raw: &str, rem_base: f64) -> Option<(Qty, bool)> {
    let (res, flag) = parse_quantity_expr_checked(raw, rem_base)?;
    Some((res.ok()?, flag))
}

fn parse_quantity_expr_checked(raw: &str, rem_base: f64) -> Option<(Result<Qty, CalcResult>, bool)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }

    // Handle prime shorthand `5'10"`, `5' 10"`, `5′10″`, `5'`.
    if let Some(q) = try_feet_inches_prime(s, rem_base) {
        return Some((Ok(q), true));
    }

    // Handle single bare unit alias (e.g., from `how many feet in mile` -> `mile` implies 1).
    if let Some(u) = lookup_unit(s) {
        return Some((Ok(Qty { value: 1.0, unit: u }), false));
    }

    // Tokenize into quantities and binary ops `+ - * /`.
    let items = tokenize_qty_expr(s)?;
    if items.is_empty() {
        return None;
    }
    let has_unit = items.iter().any(|it| matches!(it, QItem::Qty(_, Some(_))));
    if !has_unit {
        return None;
    }
    let has_op = items.iter().any(|it| matches!(it, QItem::Op(_)));
    let has_composite = items.windows(2).any(|w| {
        matches!(w[0], QItem::Qty(_, Some(_))) && matches!(w[1], QItem::Qty(_, Some(_)))
    });

    // Reject single bare word or malformed trailing op.
    if matches!(items.last(), Some(QItem::Op(_))) {
        return None;
    }

    // Evaluate composite adjacent pairs first (`5ft 10in`, `1hr 30min`), keeping leading unit.
    let mut reduced: Vec<QItem> = Vec::with_capacity(items.len());
    for it in items {
        if let (Some(QItem::Qty(lv, Some(lu))), QItem::Qty(rv, Some(ru))) = (reduced.last().copied(), it) {
            if !lu.cat.compatible(ru.cat) || lu.cat == UnitCat::Temp {
                return Some((
                    Err(mismatch_error(
                        s,
                        lu.cat.name(),
                        ru.cat.name(),
                        format!("Cannot combine {} and {}.", lu.cat.name(), ru.cat.name()),
                    )),
                    true,
                ));
            }
            let r_in_l = convert_value(rv, ru, lu, rem_base)?;
            let last = reduced.last_mut()?;
            *last = QItem::Qty(lv + r_in_l, Some(lu));
        } else {
            reduced.push(it);
        }
    }

    // Simple left-to-right precedence: handle `*` `/` first, then `+` `-`.
    let mut after_mul: Vec<QItem> = Vec::new();
    let mut i = 0;
    while i < reduced.len() {
        match reduced[i] {
            QItem::Op(op @ ('*' | '/')) => {
                let lhs = match after_mul.pop()? {
                    QItem::Qty(v, u) => (v, u),
                    QItem::Op(_) => return None,
                };
                i += 1;
                let rhs = match *reduced.get(i)? {
                    QItem::Qty(v, u) => (v, u),
                    QItem::Op(_) => return None,
                };
                match (op, lhs.1, rhs.1) {
                    ('*', Some(u), None) | ('*', None, Some(u)) => {
                        after_mul.push(QItem::Qty(lhs.0 * rhs.0, Some(u)));
                    }
                    ('/', Some(u), None) => {
                        if rhs.0 == 0.0 {
                            return None;
                        }
                        after_mul.push(QItem::Qty(lhs.0 / rhs.0, Some(u)));
                    }
                    _ => return None,
                }
                i += 1;
            }
            other => {
                after_mul.push(other);
                i += 1;
            }
        }
    }

    // `+` and `-`: convert left into RIGHT's unit (last unit typed wins).
    let mut acc = match *after_mul.first()? {
        QItem::Qty(v, Some(u)) => Qty { value: v, unit: u },
        _ => return None,
    };
    let mut j = 1;
    while j < after_mul.len() {
        let op = match after_mul[j] {
            QItem::Op(c @ ('+' | '-')) => c,
            _ => return None,
        };
        j += 1;
        let (rv, ru_opt) = match *after_mul.get(j)? {
            QItem::Qty(v, u) => (v, u),
            _ => return None,
        };
        let sign = if op == '+' { 1.0 } else { -1.0 };
        if let Some(ru) = ru_opt {
            if acc.unit.cat != ru.cat {
                return Some((
                    Err(mismatch_error(
                        s,
                        acc.unit.cat.name(),
                        ru.cat.name(),
                        format!("Cannot add {} and {}.", acc.unit.cat.name(), ru.cat.name()),
                    )),
                    true,
                ));
            }
            if acc.unit.cat == UnitCat::Temp && acc.unit.symbol != ru.symbol {
                return Some((
                    Err(mismatch_error(
                        s,
                        acc.unit.label,
                        ru.label,
                        "Cannot add different temperature scales directly.".to_string(),
                    )),
                    true,
                ));
            }
            let l_in_r = convert_value(acc.value, acc.unit, ru, rem_base)?;
            acc = Qty {
                value: l_in_r + sign * rv,
                unit: ru,
            };
        } else {
            acc.value += sign * rv;
        }
        j += 1;
    }

    Some((Ok(acc), has_op || has_composite))
}

fn try_feet_inches_prime(s: &str, rem_base: f64) -> Option<Qty> {
    let t = s.trim().replace(['′', '’'], "'").replace(['″', '”'], "\"");
    let (ft_str, rest) = t.split_once('\'')?;
    let ft_val: f64 = strip_commas(ft_str.trim()).parse().ok()?;
    let inch_clean = rest.trim().trim_end_matches('"').trim();
    let in_val: f64 = if inch_clean.is_empty() {
        0.0
    } else {
        strip_commas(inch_clean).parse().ok()?
    };
    let ft = lookup_unit("ft")?;
    let inch = lookup_unit("in")?;
    let total_ft = ft_val + convert_value(in_val, inch, ft, rem_base)?;
    Some(Qty {
        value: total_ft,
        unit: ft,
    })
}

#[derive(Clone, Copy)]
enum QItem {
    Qty(f64, Option<UnitDef>),
    Op(char),
}

fn tokenize_qty_expr(s: &str) -> Option<Vec<QItem>> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if matches!(ch, '+' | '-' | '−' | '*' | '×' | '/' | '÷') {
            let op = match ch {
                '−' => '-',
                '×' => '*',
                '÷' => '/',
                _ => ch,
            };
            // Unary minus at start or after op.
            if op == '-' && (out.is_empty() || matches!(out.last(), Some(QItem::Op(_)))) {
                let (val, next_i) = parse_qty_number(&chars, i + 1)?;
                let (unit, after_u) = read_attached_unit(&chars, next_i);
                out.push(QItem::Qty(-val, unit));
                i = after_u;
                continue;
            }
            out.push(QItem::Op(op));
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit())
        {
            let (val, next_i) = parse_qty_number(&chars, i)?;
            let mut k = next_i;
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            let (unit, after_u) = read_attached_unit(&chars, k);
            // If non-whitespace non-op junk follows a number without matching a unit, bail out.
            if unit.is_none() && k < chars.len() && !matches!(chars[k], '+' | '-' | '−' | '*' | '×' | '/' | '÷') {
                return None;
            }
            out.push(QItem::Qty(val, unit));
            i = if unit.is_some() { after_u } else { next_i };
            continue;
        }
        return None;
    }
    Some(out)
}

fn parse_qty_number(chars: &[char], start: usize) -> Option<(f64, usize)> {
    let mut i = start;
    let mut seen_dot = false;
    let mut seen_digit = false;
    let mut seen_exp = false;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            seen_digit = true;
            i += 1;
        } else if c == ',' && seen_digit && !seen_dot && !seen_exp && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
            i += 1;
        } else if c == '.' && !seen_dot && !seen_exp {
            seen_dot = true;
            i += 1;
        } else if (c == 'e' || c == 'E') && seen_digit && !seen_exp {
            // Only treat as exponent if followed by digits (or sign + digits), NOT `2em`/`2ev`!
            let next = chars.get(i + 1).copied();
            let after = chars.get(i + 2).copied();
            if next.is_some_and(|n| n.is_ascii_digit())
                || (matches!(next, Some('+' | '-')) && after.is_some_and(|a| a.is_ascii_digit()))
            {
                seen_exp = true;
                i += 1;
                if matches!(chars.get(i), Some('+' | '-')) {
                    i += 1;
                }
            } else {
                break;
            }
        } else {
            break;
        }
    }
    if !seen_digit {
        return None;
    }
    let raw: String = chars[start..i].iter().collect();
    let v: f64 = strip_commas(&raw).parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    Some((v, i))
}

fn read_attached_unit(chars: &[char], start: usize) -> (Option<UnitDef>, usize) {
    if start >= chars.len() {
        return (None, start);
    }
    // Check quote marks (`"`, `'`, `″`, `′`, `°`).
    if matches!(chars[start], '"' | '″' | '”') {
        return (lookup_unit("in"), start + 1);
    }
    if matches!(chars[start], '\'' | '′' | '’') {
        return (lookup_unit("ft"), start + 1);
    }

    // Try longest multi-token compound unit (e.g. `l/100km`, `fl oz`, `km/h`, `m/s`, `MiB/s`, `min/km`).
    let mut end = start;
    while end < chars.len() {
        let c = chars[end];
        if c.is_ascii_alphanumeric() || matches!(c, '°' | 'º' | '²' | '³' | 'Ω' | 'µ' | 'μ' | '/') {
            end += 1;
        } else {
            break;
        }
    }
    // Also check one spaced continuation like `fl oz`, `sq ft`, `cu ft`.
    let mut end2 = end;
    while end2 < chars.len() && chars[end2].is_whitespace() {
        end2 += 1;
    }
    if end2 > end && end2 < chars.len() && chars[end2].is_ascii_alphabetic() {
        let mut end3 = end2;
        while end3 < chars.len() && chars[end3].is_ascii_alphanumeric() {
            end3 += 1;
        }
        let cand2: String = chars[start..end3].iter().collect();
        if let Some(u) = lookup_unit(&cand2) {
            return (Some(u), end3);
        }
    }
    if end > start {
        let cand: String = chars[start..end].iter().collect();
        if let Some(u) = lookup_unit(&cand) {
            return (Some(u), end);
        }
        // Handle tight division like `100km/2` where `km/2` is not a compound unit.
        if let Some(slash_rel) = cand.find('/')
            && slash_rel > 0
            && let Some(u) = lookup_unit(&cand[..slash_rel])
        {
            return (Some(u), start + slash_rel);
        }
    }
    (None, start)
}

fn lookup_unit(raw: &str) -> Option<UnitDef> {
    let t = raw
        .trim()
        .replace('º', "°")
        .replace('μ', "µ")
        .replace('″', "\"")
        .replace('′', "'");
    if t.is_empty() {
        return None;
    }
    // Exact case pass first (distinguishes `B` vs `b`, `MW` vs `mW`, `K` vs `k`, `L` vs `l`).
    if let Some(u) = lookup_exact(&t) {
        return Some(u);
    }
    let lower = t.to_ascii_lowercase();
    lookup_lower(&lower)
}

fn lookup_exact(s: &str) -> Option<UnitDef> {
    match s {
        "B" => Some(u("B", "Bytes", UnitCat::Data, 1.0, "KB", false)),
        "bit" | "bits" => Some(u("bit", "Bits", UnitCat::Data, 0.125, "B", false)),
        "KB" => Some(u("KB", "Kilobytes", UnitCat::Data, 1e3, "KiB", false)),
        "MB" => Some(u("MB", "Megabytes", UnitCat::Data, 1e6, "MiB", false)),
        "GB" => Some(u("GB", "Gigabytes", UnitCat::Data, 1e9, "GiB", false)),
        "TB" => Some(u("TB", "Terabytes", UnitCat::Data, 1e12, "TiB", false)),
        "PB" => Some(u("PB", "Petabytes", UnitCat::Data, 1e15, "TB", false)),
        "KiB" => Some(u("KiB", "Kibibytes", UnitCat::Data, 1024.0, "KB", false)),
        "MiB" => Some(u("MiB", "Mebibytes", UnitCat::Data, 1024.0_f64.powi(2), "MB", false)),
        "GiB" => Some(u("GiB", "Gibibytes", UnitCat::Data, 1024.0_f64.powi(3), "GB", false)),
        "TiB" => Some(u("TiB", "Tebibytes", UnitCat::Data, 1024.0_f64.powi(4), "TB", false)),
        "PiB" => Some(u("PiB", "Pebibytes", UnitCat::Data, 1024.0_f64.powi(5), "PB", false)),
        "B/s" | "Bps" => Some(u("B/s", "Bytes/s", UnitCat::DataRate, 8.0, "Mbps", false)),
        "KB/s" | "KBps" => Some(u("KB/s", "Kilobytes/s", UnitCat::DataRate, 8e3, "Mbps", false)),
        "MB/s" | "MBps" => Some(u("MB/s", "Megabytes/s", UnitCat::DataRate, 8e6, "Mbps", false)),
        "GB/s" | "GBps" => Some(u("GB/s", "Gigabytes/s", UnitCat::DataRate, 8e9, "Gbps", false)),
        "KiB/s" => Some(u("KiB/s", "Kibibytes/s", UnitCat::DataRate, 8.0 * 1024.0, "Mbps", false)),
        "MiB/s" => Some(u("MiB/s", "Mebibytes/s", UnitCat::DataRate, 8.0 * 1024.0_f64.powi(2), "Mbps", false)),
        "GiB/s" => Some(u("GiB/s", "Gibibytes/s", UnitCat::DataRate, 8.0 * 1024.0_f64.powi(3), "Gbps", false)),
        "mW" => Some(u("mW", "Milliwatts", UnitCat::Power, 1e-3, "W", false)),
        "MW" => Some(u("MW", "Megawatts", UnitCat::Power, 1e6, "kW", false)),
        "GW" => Some(u("GW", "Gigawatts", UnitCat::Power, 1e9, "MW", false)),
        "MJ" => Some(u("MJ", "Megajoules", UnitCat::Energy, 1e6, "kWh", false)),
        "GJ" => Some(u("GJ", "Gigajoules", UnitCat::Energy, 1e9, "kWh", false)),
        "MWh" => Some(u("MWh", "Megawatt-hours", UnitCat::Energy, 3.6e9, "kWh", false)),
        "MHz" => Some(u("MHz", "Megahertz", UnitCat::Frequency, 1e6, "GHz", false)),
        "GHz" => Some(u("GHz", "Gigahertz", UnitCat::Frequency, 1e9, "MHz", false)),
        "THz" => Some(u("THz", "Terahertz", UnitCat::Frequency, 1e12, "GHz", false)),
        "MPa" => Some(u("MPa", "Megapascals", UnitCat::Pressure, 1e6, "bar", false)),
        "L" => Some(u("L", "Liters", UnitCat::Volume, 1.0, "gal", false)),
        "Da" => Some(u("Da", "Daltons", UnitCat::Weight, 1.660_539_066_60e-27, "Da", false)),
        "K" => Some(u("K", "Kelvin", UnitCat::Temp, 1.0, "°C", false)),
        "C" | "°C" => Some(u("°C", "Celsius", UnitCat::Temp, 1.0, "°F", false)),
        "F" | "°F" => Some(u("°F", "Fahrenheit", UnitCat::Temp, 1.0, "°C", false)),
        "\"" => Some(u("in", "Inches", UnitCat::Length, 0.0254, "cm", false)),
        "'" => Some(u("ft", "Feet", UnitCat::Length, 0.3048, "cm", false)),
        "°" => Some(u("°", "Degrees", UnitCat::Angle, 1.0, "rad", false)),
        _ => None,
    }
}

fn lookup_lower(s: &str) -> Option<UnitDef> {
    match s {
        // Length
        "nm" | "nanometer" | "nanometers" | "nanometre" | "nanometres" => Some(u("nm", "Nanometers", UnitCat::Length, 1e-9, "µm", false)),
        "um" | "µm" | "micrometer" | "micrometers" | "micron" | "microns" => Some(u("µm", "Micrometers", UnitCat::Length, 1e-6, "mm", false)),
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => Some(u("mm", "Millimeters", UnitCat::Length, 1e-3, "in", false)),
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => Some(u("cm", "Centimeters", UnitCat::Length, 1e-2, "in", false)),
        "m" | "meter" | "meters" | "metre" | "metres" => Some(u("m", "Meters", UnitCat::Length, 1.0, "ft", false)),
        "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => Some(u("km", "Kilometers", UnitCat::Length, 1000.0, "mi", false)),
        "in" | "inch" | "inches" => Some(u("in", "Inches", UnitCat::Length, 0.0254, "cm", false)),
        "ft" | "foot" | "feet" => Some(u("ft", "Feet", UnitCat::Length, 0.3048, "cm", false)),
        "yd" | "yard" | "yards" => Some(u("yd", "Yards", UnitCat::Length, 0.9144, "m", false)),
        "mi" | "mile" | "miles" => Some(u("mi", "Miles", UnitCat::Length, 1609.344, "km", false)),
        "nmi" | "nmile" | "nautical mile" | "nautical miles" => Some(u("nmi", "Nautical Miles", UnitCat::Length, 1852.0, "km", false)),
        "ly" | "lightyear" | "lightyears" | "light year" | "light years" => Some(u("ly", "Light Years", UnitCat::Length, 9.460_730_472_580_8e15, "km", false)),
        "au" | "astronomical unit" | "astronomical units" => Some(u("AU", "Astronomical Units", UnitCat::Length, 1.495_978_707e11, "km", false)),
        "pc" | "parsec" | "parsecs" => Some(u("pc", "Parsecs", UnitCat::Length, 3.085_677_581_491_367e16, "ly", false)),

        // Weight / Mass (base = kg)
        "mg" | "milligram" | "milligrams" => Some(u("mg", "Milligrams", UnitCat::Weight, 1e-6, "oz", false)),
        "g" | "gram" | "grams" => Some(u("g", "Grams", UnitCat::Weight, 1e-3, "oz", false)),
        "kg" | "kilogram" | "kilograms" | "kilo" | "kilos" => Some(u("kg", "Kilograms", UnitCat::Weight, 1.0, "lb", false)),
        "t" | "tonne" | "tonnes" | "metric ton" | "metric tons" => Some(u("t", "Tonnes", UnitCat::Weight, 1000.0, "lb", false)),
        "oz" | "ounce" | "ounces" => Some(u("oz", "Ounces", UnitCat::Weight, 0.028_349_523_125, "g", false)),
        "lb" | "lbs" | "pound" | "pounds" => Some(u("lb", "Pounds", UnitCat::Weight, 0.453_592_37, "kg", false)),
        "st" | "stone" | "stones" => Some(u("st", "Stone", UnitCat::Weight, 6.350_293_18, "kg", false)),
        "ct" | "carat" | "carats" => Some(u("ct", "Carats", UnitCat::Weight, 0.0002, "g", false)),
        "ozt" | "troy ounce" | "troy ounces" => Some(u("ozt", "Troy Ounces", UnitCat::Weight, 0.031_103_476_8, "g", false)),
        "da" | "dalton" | "daltons" | "u" | "amu" => Some(u("Da", "Daltons", UnitCat::Weight, 1.660_539_066_60e-27, "Da", false)),

        // Volume (base = L)
        "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" | "cm3" | "cm³" | "cc" => Some(u("mL", "Milliliters", UnitCat::Volume, 1e-3, "fl oz", false)),
        "mm3" | "mm³" => Some(u("mm³", "Cubic Millimeters", UnitCat::Volume, 1e-6, "mL", false)),
        "cl" | "centiliter" | "centiliters" | "centilitre" => Some(u("cL", "Centiliters", UnitCat::Volume, 1e-2, "fl oz", false)),
        "dl" | "deciliter" | "deciliters" | "decilitre" => Some(u("dL", "Deciliters", UnitCat::Volume, 0.1, "cup", false)),
        "l" | "liter" | "liters" | "litre" | "litres" => Some(u("L", "Liters", UnitCat::Volume, 1.0, "gal", false)),
        "kl" | "kiloliter" | "kiloliters" | "m3" | "m³" | "cu m" | "cubic meter" | "cubic meters" => Some(u("m³", "Cubic Meters", UnitCat::Volume, 1000.0, "L", false)),
        "in3" | "in³" | "cu in" | "cubic inch" | "cubic inches" => Some(u("in³", "Cubic Inches", UnitCat::Volume, 0.016_387_064, "mL", false)),
        "ft3" | "ft³" | "cu ft" | "cubic foot" | "cubic feet" => Some(u("ft³", "Cubic Feet", UnitCat::Volume, 28.316_846_592, "L", false)),
        "tsp" | "teaspoon" | "teaspoons" => Some(u("tsp", "Teaspoons", UnitCat::Volume, 0.004_928_921_593_75, "mL", false)),
        "tbsp" | "tablespoon" | "tablespoons" => Some(u("tbsp", "Tablespoons", UnitCat::Volume, 0.014_786_764_781_25, "mL", false)),
        "floz" | "fl oz" | "fl. oz" | "fluid ounce" | "fluid ounces" => Some(u("fl oz", "Fluid Ounces", UnitCat::Volume, 0.029_573_529_562_5, "mL", false)),
        "cup" | "cups" => Some(u("cup", "Cups", UnitCat::Volume, 0.236_588_236_5, "mL", false)),
        "pt" | "pint" | "pints" => Some(u("pt", "Pints", UnitCat::Volume, 0.473_176_473, "mL", false)),
        "qt" | "quart" | "quarts" => Some(u("qt", "Quarts", UnitCat::Volume, 0.946_352_946, "L", false)),
        "gal" | "gallon" | "gallons" => Some(u("gal", "Gallons", UnitCat::Volume, 3.785_411_784, "L", false)),
        "ukgal" | "imp gal" | "imperial gallon" | "imperial gallons" => Some(u("uk gal", "UK Gallons", UnitCat::Volume, 4.546_09, "L", false)),
        "bbl" | "barrel" | "barrels" => Some(u("bbl", "Barrels", UnitCat::Volume, 158.987_294_928, "L", false)),

        // Area (base = m²)
        "mm2" | "mm²" => Some(u("mm²", "Square Millimeters", UnitCat::Area, 1e-6, "in²", false)),
        "cm2" | "cm²" => Some(u("cm²", "Square Centimeters", UnitCat::Area, 1e-4, "in²", false)),
        "m2" | "m²" | "sqm" | "sq m" | "square meter" | "square meters" => Some(u("m²", "Square Meters", UnitCat::Area, 1.0, "ft²", false)),
        "km2" | "km²" | "sqkm" | "sq km" => Some(u("km²", "Square Kilometers", UnitCat::Area, 1e6, "mi²", false)),
        "in2" | "in²" | "sqin" | "sq in" => Some(u("in²", "Square Inches", UnitCat::Area, 0.000_645_16, "cm²", false)),
        "ft2" | "ft²" | "sqft" | "sq ft" | "square foot" | "square feet" => Some(u("ft²", "Square Feet", UnitCat::Area, 0.092_903_04, "m²", false)),
        "yd2" | "yd²" | "sqyd" | "sq yd" => Some(u("yd²", "Square Yards", UnitCat::Area, 0.836_127_36, "m²", false)),
        "mi2" | "mi²" | "sqmi" | "sq mi" => Some(u("mi²", "Square Miles", UnitCat::Area, 2_589_988.110_336, "km²", false)),
        "acre" | "acres" => Some(u("ac", "Acres", UnitCat::Area, 4_046.856_422_4, "ha", false)),
        "ha" | "hectare" | "hectares" => Some(u("ha", "Hectares", UnitCat::Area, 10_000.0, "acre", false)),

        // Temperature
        "c" | "°c" | "celsius" | "centigrade" => Some(u("°C", "Celsius", UnitCat::Temp, 1.0, "°F", false)),
        "f" | "°f" | "fahrenheit" => Some(u("°F", "Fahrenheit", UnitCat::Temp, 1.0, "°C", false)),
        "k" | "kelvin" => Some(u("K", "Kelvin", UnitCat::Temp, 1.0, "°C", false)),

        // Speed (base = m/s)
        "m/s" | "mps" => Some(u("m/s", "Meters/s", UnitCat::Speed, 1.0, "km/h", false)),
        "km/h" | "kmh" | "kph" => Some(u("km/h", "km/h", UnitCat::Speed, 1.0 / 3.6, "mph", false)),
        "mph" | "mi/h" => Some(u("mph", "mph", UnitCat::Speed, 0.447_04, "km/h", false)),
        "ft/s" | "fps" => Some(u("ft/s", "Feet/s", UnitCat::Speed, 0.3048, "m/s", false)),
        "kn" | "kt" | "kts" | "knot" | "knots" => Some(u("kn", "Knots", UnitCat::Speed, 1852.0 / 3600.0, "km/h", false)),
        "mach" => Some(u("Mach", "Mach", UnitCat::Speed, 343.0, "km/h", false)),

        // Pace (base = s/m)
        "min/km" => Some(u("min/km", "min/km", UnitCat::Pace, 60.0 / 1000.0, "min/mi", false)),
        "min/mi" => Some(u("min/mi", "min/mi", UnitCat::Pace, 60.0 / 1609.344, "min/km", false)),

        // Time (base = s)
        "ns" | "nanosecond" | "nanoseconds" => Some(u("ns", "Nanoseconds", UnitCat::Time, 1e-9, "µs", false)),
        "us" | "µs" | "microsecond" | "microseconds" => Some(u("µs", "Microseconds", UnitCat::Time, 1e-6, "ms", false)),
        "ms" | "millisecond" | "milliseconds" => Some(u("ms", "Milliseconds", UnitCat::Time, 1e-3, "s", false)),
        "s" | "sec" | "secs" | "second" | "seconds" => Some(u("s", "Seconds", UnitCat::Time, 1.0, "ms", false)),
        "min" | "mins" | "minute" | "minutes" => Some(u("min", "Minutes", UnitCat::Time, 60.0, "s", false)),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(u("hr", "Hours", UnitCat::Time, 3600.0, "min", false)),
        "d" | "day" | "days" => Some(u("day", "Days", UnitCat::Time, 86_400.0, "hr", false)),
        "wk" | "wks" | "week" | "weeks" => Some(u("wk", "Weeks", UnitCat::Time, 7.0 * 86_400.0, "day", false)),
        "mo" | "month" | "months" => Some(u("mo", "Months", UnitCat::Time, 30.436_875 * 86_400.0, "day", false)),
        "yr" | "yrs" | "year" | "years" => Some(u("yr", "Years", UnitCat::Time, 365.2425 * 86_400.0, "day", false)),
        "workday" | "workdays" => Some(u("workday", "Workdays", UnitCat::Time, 8.0 * 3600.0, "hr", false)),
        "decade" | "decades" => Some(u("decade", "Decades", UnitCat::Time, 10.0 * 365.2425 * 86_400.0, "yr", false)),

        // Digital Storage (base = byte)
        "bit" | "bits" => Some(u("bit", "Bits", UnitCat::Data, 0.125, "B", false)),
        "kbit" | "kilobit" | "kilobits" => Some(u("kbit", "Kilobits", UnitCat::Data, 125.0, "KB", false)),
        "mbit" | "megabit" | "megabits" => Some(u("Mbit", "Megabits", UnitCat::Data, 125_000.0, "MB", false)),
        "gbit" | "gigabit" | "gigabits" => Some(u("Gbit", "Gigabits", UnitCat::Data, 125_000_000.0, "GB", false)),
        "tbit" | "terabit" | "terabits" => Some(u("Tbit", "Terabits", UnitCat::Data, 125_000_000_000.0, "TB", false)),
        "byte" | "bytes" => Some(u("B", "Bytes", UnitCat::Data, 1.0, "KB", false)),
        "kb" | "kilobyte" | "kilobytes" => Some(u("KB", "Kilobytes", UnitCat::Data, 1e3, "KiB", false)),
        "mb" | "megabyte" | "megabytes" => Some(u("MB", "Megabytes", UnitCat::Data, 1e6, "MiB", false)),
        "gb" | "gigabyte" | "gigabytes" => Some(u("GB", "Gigabytes", UnitCat::Data, 1e9, "GiB", false)),
        "tb" | "terabyte" | "terabytes" => Some(u("TB", "Terabytes", UnitCat::Data, 1e12, "TiB", false)),
        "pb" | "petabyte" | "petabytes" => Some(u("PB", "Petabytes", UnitCat::Data, 1e15, "TB", false)),
        "kib" | "kibibyte" | "kibibytes" => Some(u("KiB", "Kibibytes", UnitCat::Data, 1024.0, "KB", false)),
        "mib" | "mebibyte" | "mebibytes" => Some(u("MiB", "Mebibytes", UnitCat::Data, 1024.0_f64.powi(2), "MB", false)),
        "gib" | "gibibyte" | "gibibytes" => Some(u("GiB", "Gibibytes", UnitCat::Data, 1024.0_f64.powi(3), "GB", false)),
        "tib" | "tebibyte" | "tebibytes" => Some(u("TiB", "Tebibytes", UnitCat::Data, 1024.0_f64.powi(4), "TB", false)),
        "pib" | "pebibyte" | "pebibytes" => Some(u("PiB", "Pebibytes", UnitCat::Data, 1024.0_f64.powi(5), "PB", false)),

        // Data Transfer Rate (base = bps)
        "bps" => Some(u("bps", "Bits/s", UnitCat::DataRate, 1.0, "B/s", false)),
        "kbps" => Some(u("kbps", "Kilobits/s", UnitCat::DataRate, 1e3, "KB/s", false)),
        "mbps" => Some(u("Mbps", "Megabits/s", UnitCat::DataRate, 1e6, "MB/s", false)),
        "gbps" => Some(u("Gbps", "Gigabits/s", UnitCat::DataRate, 1e9, "MB/s", false)),
        "b/s" => Some(u("B/s", "Bytes/s", UnitCat::DataRate, 8.0, "Mbps", false)),
        "kb/s" => Some(u("KB/s", "Kilobytes/s", UnitCat::DataRate, 8e3, "Mbps", false)),
        "mb/s" => Some(u("MB/s", "Megabytes/s", UnitCat::DataRate, 8e6, "Mbps", false)),
        "gb/s" => Some(u("GB/s", "Gigabytes/s", UnitCat::DataRate, 8e9, "Gbps", false)),
        "mib/s" => Some(u("MiB/s", "Mebibytes/s", UnitCat::DataRate, 8.0 * 1024.0_f64.powi(2), "Mbps", false)),
        "gib/s" => Some(u("GiB/s", "Gibibytes/s", UnitCat::DataRate, 8.0 * 1024.0_f64.powi(3), "Gbps", false)),

        // Energy (base = J)
        "j" | "joule" | "joules" => Some(u("J", "Joules", UnitCat::Energy, 1.0, "cal", false)),
        "kj" | "kilojoule" | "kilojoules" => Some(u("kJ", "Kilojoules", UnitCat::Energy, 1e3, "kcal", false)),
        "mj" | "megajoule" | "megajoules" => Some(u("MJ", "Megajoules", UnitCat::Energy, 1e6, "kWh", false)),
        "cal" | "calorie" | "calories" => Some(u("cal", "Calories", UnitCat::Energy, 4.184, "J", false)),
        "kcal" | "kilocalorie" | "kilocalories" => Some(u("kcal", "Kilocalories", UnitCat::Energy, 4184.0, "kJ", false)),
        "wh" | "watt-hour" | "watthour" => Some(u("Wh", "Watt-hours", UnitCat::Energy, 3600.0, "kJ", false)),
        "kwh" | "kilowatt-hour" | "kilowatthour" => Some(u("kWh", "Kilowatt-hours", UnitCat::Energy, 3.6e6, "MJ", false)),
        "mwh" => Some(u("MWh", "Megawatt-hours", UnitCat::Energy, 3.6e9, "kWh", false)),
        "btu" => Some(u("BTU", "BTU", UnitCat::Energy, 1_055.055_852_62, "kJ", false)),
        "ev" | "electronvolt" | "electronvolts" => Some(u("eV", "Electronvolts", UnitCat::Energy, 1.602_176_634e-19, "J", false)),

        // Power (base = W)
        "w" | "watt" | "watts" => Some(u("W", "Watts", UnitCat::Power, 1.0, "hp", false)),
        "kw" | "kilowatt" | "kilowatts" => Some(u("kW", "Kilowatts", UnitCat::Power, 1000.0, "hp", false)),
        "mw" | "megawatt" | "megawatts" => Some(u("MW", "Megawatts", UnitCat::Power, 1e6, "kW", false)),
        "gw" | "gigawatt" | "gigawatts" => Some(u("GW", "Gigawatts", UnitCat::Power, 1e9, "MW", false)),
        "hp" | "horsepower" => Some(u("hp", "Horsepower", UnitCat::Power, 745.699_871_582_270_2, "kW", false)),

        // Pressure (base = Pa)
        "pa" | "pascal" | "pascals" => Some(u("Pa", "Pascals", UnitCat::Pressure, 1.0, "kPa", false)),
        "kpa" | "kilopascal" | "kilopascals" => Some(u("kPa", "Kilopascals", UnitCat::Pressure, 1000.0, "psi", false)),
        "mpa" => Some(u("MPa", "Megapascals", UnitCat::Pressure, 1e6, "bar", false)),
        "bar" | "bars" => Some(u("bar", "Bar", UnitCat::Pressure, 1e5, "psi", false)),
        "mbar" | "hpa" => Some(u("mbar", "Millibar", UnitCat::Pressure, 100.0, "psi", false)),
        "psi" => Some(u("psi", "PSI", UnitCat::Pressure, 6_894.757_293_168_361, "bar", false)),
        "atm" | "atmosphere" | "atmospheres" => Some(u("atm", "Atmospheres", UnitCat::Pressure, 101_325.0, "kPa", false)),
        "mmhg" => Some(u("mmHg", "mmHg", UnitCat::Pressure, 133.322_387_415, "kPa", false)),
        "torr" => Some(u("torr", "Torr", UnitCat::Pressure, 101_325.0 / 760.0, "kPa", false)),
        "inhg" => Some(u("inHg", "inHg", UnitCat::Pressure, 3386.389, "kPa", false)),

        // Frequency (base = Hz)
        "hz" | "hertz" => Some(u("Hz", "Hertz", UnitCat::Frequency, 1.0, "kHz", false)),
        "khz" => Some(u("kHz", "Kilohertz", UnitCat::Frequency, 1e3, "MHz", false)),
        "mhz" => Some(u("MHz", "Megahertz", UnitCat::Frequency, 1e6, "GHz", false)),
        "ghz" => Some(u("GHz", "Gigahertz", UnitCat::Frequency, 1e9, "MHz", false)),
        "thz" => Some(u("THz", "Terahertz", UnitCat::Frequency, 1e12, "GHz", false)),
        "rpm" => Some(u("rpm", "RPM", UnitCat::Frequency, 1.0 / 60.0, "Hz", false)),

        // Angle (base = deg)
        "deg" | "degree" | "degrees" => Some(u("°", "Degrees", UnitCat::Angle, 1.0, "rad", false)),
        "rad" | "radian" | "radians" => Some(u("rad", "Radians", UnitCat::Angle, 180.0 / std::f64::consts::PI, "°", false)),
        "grad" | "gradian" | "gradians" => Some(u("grad", "Gradians", UnitCat::Angle, 0.9, "°", false)),
        "turn" | "turns" => Some(u("turn", "Turns", UnitCat::Angle, 360.0, "°", false)),

        // Fuel Economy & Consumption
        "mpg" => Some(u("mpg", "mpg (US)", UnitCat::FuelEcon, 1.609_344 / 3.785_411_784, "L/100km", false)),
        "ukmpg" => Some(u("uk mpg", "mpg (UK)", UnitCat::FuelEcon, 1.609_344 / 4.546_09, "L/100km", false)),
        "km/l" | "kml" => Some(u("km/L", "km/L", UnitCat::FuelEcon, 1.0, "mpg", false)),
        "l/100km" => Some(u("L/100km", "L/100km", UnitCat::FuelCons, 1.0, "mpg", false)),

        // CSS / Typography
        "px" | "pixel" | "pixels" => Some(u("px", "Pixels", UnitCat::Css, 1.0, "rem", true)),
        "rem" => Some(u("rem", "rem", UnitCat::Css, 16.0, "px", true)),
        "em" => Some(u("em", "em", UnitCat::Css, 16.0, "px", true)),

        _ => None,
    }
}

const fn u(
    symbol: &'static str,
    label: &'static str,
    cat: UnitCat,
    to_base: f64,
    auto_target: &'static str,
    css_tight_copy: bool,
) -> UnitDef {
    UnitDef {
        symbol,
        label,
        cat,
        to_base,
        auto_target,
        css_tight_copy,
    }
}
