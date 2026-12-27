//! Natural-language calculator engine for Atlas Root Search.

pub mod colors;
pub mod currency;
pub mod datetime;
pub mod history;
pub mod live_data;
pub mod math;
pub mod units;

pub use currency::CurrencyRateCache;
pub use history::{CalcHistoryEntry, CalculatorHistoryStore};
pub use live_data::{LiveDataCache, StockRange};

#[derive(Clone, Debug, PartialEq)]
pub struct CalcConfig {
    pub color_conversion: bool,
    pub weather_enabled: bool,
    pub stocks_enabled: bool,
    pub rem_base_px: f32,
}

impl Default for CalcConfig {
    fn default() -> Self {
        Self {
            color_conversion: true,
            weather_enabled: true,
            stocks_enabled: true,
            rem_base_px: 16.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CalcPayload {
    Value { display: String, copy_text: String },
    Error(String),
    Loading(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum CalcKind {
    Standard,
    Unit,
    Currency { used_fiat: bool, used_crypto: bool },
    DateTime,
    Color {
        rgba: [u8; 4],
        swatch_card: bool,
        formats: Vec<(String, String)>,
    },
    Weather {
        location: String,
        condition: String,
        temp_c: f64,
        feels_like_c: f64,
        wind_kmh: f64,
    },
    Stock {
        symbol: String,
        company: String,
        exchange: String,
        price: f64,
        prev_close: f64,
        change_pct: f64,
        currency: String,
        range: StockRange,
        points: Vec<(i64, f64)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalcLiveTag {
    Currency,
    Weather,
    Stock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalcTokenKind {
    Primary,
    Number,
    Operator,
    Keyword,
    Unit,
    Function,
    Paren,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalcTokenSpan {
    pub text: String,
    pub kind: CalcTokenKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CalcResult {
    pub expression: String,
    pub source_badge: Option<String>,
    pub target_badge: Option<String>,
    pub payload: CalcPayload,
    pub kind: CalcKind,
    pub can_chain: bool,
    pub freshness: Option<String>,
    pub live_tag: Option<CalcLiveTag>,
}

impl CalcResult {
    pub fn is_actionable(&self) -> bool {
        matches!(self.payload, CalcPayload::Value { .. })
    }

    pub fn display_text(&self) -> &str {
        match &self.payload {
            CalcPayload::Value { display, .. } => display,
            CalcPayload::Error(m) | CalcPayload::Loading(m) => m,
        }
    }

    pub fn copy_text(&self) -> &str {
        match &self.payload {
            CalcPayload::Value { copy_text, .. } => copy_text,
            _ => "",
        }
    }
}

pub fn evaluate(
    input: &str,
    config: &CalcConfig,
    rates: &CurrencyRateCache,
    live: &LiveDataCache,
) -> Option<CalcResult> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 200 || trimmed.contains(['\n', '\r']) {
        return None;
    }

    // Bare single ASCII words stay app searches except the 5 moment words.
    if trimmed.bytes().all(|b| b.is_ascii_alphabetic()) {
        return match trimmed.to_ascii_lowercase().as_str() {
            "time" | "now" | "today" | "tomorrow" | "yesterday" => datetime::evaluate_datetime(trimmed),
            _ => None,
        };
    }

    // Strip trailing '?' and optional question prefix; fall back to full trimmed query.
    let no_q = trimmed.trim_end_matches('?').trim();
    if let Some(stripped) = strip_question_prefix(no_q)
        && let Some(res) = evaluate_pipeline(stripped, config, rates, live)
    {
        return Some(res);
    }
    evaluate_pipeline(no_q, config, rates, live)
}

fn evaluate_pipeline(
    q: &str,
    config: &CalcConfig,
    rates: &CurrencyRateCache,
    live: &LiveDataCache,
) -> Option<CalcResult> {
    if q.is_empty() {
        return None;
    }

    if config.color_conversion
        && let Some(res) = colors::evaluate_color(q)
    {
        return Some(res);
    }

    if config.stocks_enabled
        && let Some(res) = live_data::evaluate_stock(q, rates, live)
    {
        return Some(res);
    }

    if config.weather_enabled
        && let Some(res) = live_data::evaluate_weather(q, live)
    {
        return Some(res);
    }

    if let Some(res) = datetime::evaluate_datetime(q) {
        return Some(res);
    }

    if let Some(res) = currency::evaluate_currency(q, rates) {
        return Some(res);
    }

    if let Some(res) = units::evaluate_units(q, config) {
        return Some(res);
    }

    math::evaluate_math(q)
}

fn strip_question_prefix(s: &str) -> Option<&str> {
    let lower = s.to_ascii_lowercase();
    for pref in [
        "what is the ",
        "what is ",
        "what's the ",
        "what's ",
        "whats the ",
        "whats ",
        "how much is ",
        "calculate ",
        "compute ",
        "evaluate ",
        "tell me ",
    ] {
        if let Some(rest) = lower.strip_prefix(pref) {
            let trimmed = s[s.len() - rest.len()..].trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

pub fn highlight_spans(text: &str) -> Vec<CalcTokenSpan> {
    let mut spans = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            let start = i;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            spans.push(CalcTokenSpan {
                text: s,
                kind: CalcTokenKind::Primary,
            });
            continue;
        }
        if matches!(c, '(' | ')' | '[' | ']') {
            spans.push(CalcTokenSpan {
                text: c.to_string(),
                kind: CalcTokenKind::Paren,
            });
            i += 1;
            continue;
        }
        if matches!(c, '+' | '-' | '−' | '*' | '×' | '/' | '÷' | '^' | '=' | '→' | '%') {
            spans.push(CalcTokenSpan {
                text: c.to_string(),
                kind: CalcTokenKind::Operator,
            });
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit())) {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_digit()
                    || chars[i] == '.'
                    || chars[i] == ','
                    || chars[i] == ':')
            {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            spans.push(CalcTokenSpan {
                text: s,
                kind: CalcTokenKind::Number,
            });
            continue;
        }
        if c.is_ascii_alphabetic() || matches!(c, '°' | 'µ' | 'π' | '$' | '€' | '£' | '¥' | '₹' | '₿' | '#') {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric()
                    || matches!(chars[i], '°' | 'µ' | 'π' | '$' | '€' | '£' | '¥' | '₹' | '₿' | '_' | '#'))
            {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let low = word.to_ascii_lowercase();
            let kind = if is_keyword(&low) {
                CalcTokenKind::Keyword
            } else if is_function(&low) {
                CalcTokenKind::Function
            } else if word.starts_with('#')
                || word.starts_with('$')
                || word.starts_with('€')
                || word.starts_with('£')
                || word.starts_with('¥')
                || word.starts_with('₹')
                || word.starts_with('₿')
            {
                CalcTokenKind::Primary
            } else if units::unit_category_for_target(&word).is_some()
                || currency::resolve_currency_token(&word).is_some()
            {
                CalcTokenKind::Unit
            } else {
                CalcTokenKind::Primary
            };
            spans.push(CalcTokenSpan { text: word, kind });
            continue;
        }
        spans.push(CalcTokenSpan {
            text: c.to_string(),
            kind: CalcTokenKind::Primary,
        });
        i += 1;
    }

    spans
}

fn is_keyword(low: &str) -> bool {
    matches!(
        low,
        "in" | "to"
            | "into"
            | "as"
            | "of"
            | "until"
            | "till"
            | "since"
            | "from"
            | "ago"
            | "at"
            | "and"
            | "between"
            | "per"
            | "after"
            | "before"
            | "tip"
            | "off"
            | "on"
            | "split"
            | "by"
            | "tax"
            | "how"
            | "many"
            | "what"
            | "is"
            | "are"
            | "for"
            | "choose"
            | "mod"
            | "xor"
    )
}

fn is_function(low: &str) -> bool {
    matches!(
        low,
        "sqrt"
            | "cbrt"
            | "abs"
            | "sin"
            | "cos"
            | "tan"
            | "asin"
            | "acos"
            | "atan"
            | "atan2"
            | "sinh"
            | "cosh"
            | "tanh"
            | "cot"
            | "sec"
            | "csc"
            | "ln"
            | "log"
            | "log2"
            | "log10"
            | "exp"
            | "floor"
            | "ceil"
            | "round"
            | "trunc"
            | "sign"
            | "min"
            | "max"
            | "sum"
            | "avg"
            | "mean"
            | "average"
            | "median"
            | "pow"
            | "hypot"
            | "gcd"
            | "lcm"
            | "ncr"
            | "npr"
            | "stddev"
            | "count"
    )
}

pub(crate) fn strip_commas(s: &str) -> String {
    s.replace(',', "")
}

/// Formats finite numbers with thousands separators and trimmed trailing fractional zeros.
pub(crate) fn format_number(val: f64, max_dp: usize) -> String {
    if !val.is_finite() {
        return "0".to_string();
    }
    let cleaned = if val.abs() < 1e-12 { 0.0 } else { val };
    if cleaned != 0.0 && (cleaned.abs() >= 1e15 || cleaned.abs() < 1e-8) {
        let sci = format!("{cleaned:.6e}");
        if let Some((mant, exp)) = sci.split_once('e') {
            let m = mant.trim_end_matches('0').trim_end_matches('.');
            return format!("{m}e{exp}");
        }
        return sci;
    }
    let raw = format!("{cleaned:.max_dp$}");
    let (sign, rest) = match raw.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", raw.as_str()),
    };
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => {
            let trimmed = f.trim_end_matches('0');
            if trimmed.is_empty() {
                (i, None)
            } else {
                (i, Some(trimmed))
            }
        }
        None => (rest, None),
    };
    let mut out = String::with_capacity(raw.len() + int_part.len() / 3);
    out.push_str(sign);
    for (i, ch) in int_part.chars().enumerate() {
        if i > 0 && (int_part.len() - i).is_multiple_of(3) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn test_ctx() -> (CalcConfig, CurrencyRateCache, LiveDataCache) {
        (
            CalcConfig::default(),
            CurrencyRateCache::load(Path::new("__nonexistent_calc_test_dir__")),
            LiveDataCache::new(),
        )
    }

    #[test]
    fn suppresses_plain_words_and_numbers() {
        let (cfg, rates, live) = test_ctx();
        assert!(evaluate("code", &cfg, &rates, &live).is_none());
        assert!(evaluate("chrome", &cfg, &rates, &live).is_none());
        assert!(evaluate("112", &cfg, &rates, &live).is_none());
        assert!(evaluate("1", &cfg, &rates, &live).is_none());
    }

    #[test]
    fn math_arithmetic_and_trailing_operator() {
        let (cfg, rates, live) = test_ctx();
        let r = evaluate("112 / 11", &cfg, &rates, &live).unwrap();
        assert_eq!(r.expression, "112 ÷ 11");
        assert!(r.display_text().starts_with("10.1818"));

        let trail = evaluate("112 /", &cfg, &rates, &live).unwrap();
        assert_eq!(trail.expression, "112");
        assert_eq!(trail.display_text(), "112");

        assert_eq!(evaluate("2pi", &cfg, &rates, &live).unwrap().copy_text(), "6.2831853072");
        assert_eq!(evaluate("5!", &cfg, &rates, &live).unwrap().display_text(), "120");
        assert_eq!(evaluate("10k", &cfg, &rates, &live).unwrap().display_text(), "10,000");
        assert_eq!(evaluate("1e5", &cfg, &rates, &live).unwrap().display_text(), "100,000");
    }

    #[test]
    fn percentages_and_bases() {
        let (cfg, rates, live) = test_ctx();
        assert_eq!(evaluate("20% of 500", &cfg, &rates, &live).unwrap().display_text(), "100");
        assert_eq!(evaluate("500 + 18%", &cfg, &rates, &live).unwrap().display_text(), "590");
        assert_eq!(evaluate("20% off 150", &cfg, &rates, &live).unwrap().display_text(), "120");
        assert_eq!(evaluate("15% tip on 80", &cfg, &rates, &live).unwrap().display_text(), "12");
        assert_eq!(evaluate("45 is what % of 200", &cfg, &rates, &live).unwrap().display_text(), "22.5%");
        assert_eq!(evaluate("% change from 80 to 100", &cfg, &rates, &live).unwrap().display_text(), "+25%");

        assert_eq!(evaluate("255 in hex", &cfg, &rates, &live).unwrap().display_text(), "0xFF");
        assert_eq!(evaluate("255 to binary", &cfg, &rates, &live).unwrap().display_text(), "0b11111111");
        assert_eq!(evaluate("0xff in dec", &cfg, &rates, &live).unwrap().display_text(), "255");
        assert_eq!(evaluate("42 to oct", &cfg, &rates, &live).unwrap().display_text(), "0o52");
        assert_eq!(evaluate("255 to base 7", &cfg, &rates, &live).unwrap().display_text(), "513");
    }

    #[test]
    fn spoken_math_and_finance() {
        let (cfg, rates, live) = test_ctx();
        assert_eq!(evaluate("is 97 prime", &cfg, &rates, &live).unwrap().copy_text(), "true");
        assert_eq!(evaluate("5 choose 3", &cfg, &rates, &live).unwrap().display_text(), "10");
        assert_eq!(evaluate("average of 10, 20, 30", &cfg, &rates, &live).unwrap().display_text(), "20");
        assert_eq!(evaluate("median of 3, 1, 2", &cfg, &rates, &live).unwrap().display_text(), "2");
        assert_eq!(evaluate("0.75 as fraction", &cfg, &rates, &live).unwrap().display_text(), "3/4");
        assert_eq!(evaluate("120 split 4", &cfg, &rates, &live).unwrap().display_text(), "30");
        assert!(evaluate("1000 after 5 years at 7%", &cfg, &rates, &live).unwrap().display_text().starts_with("1,402.55"));
    }

    #[test]
    fn unit_conversions_and_errors() {
        let (cfg, rates, live) = test_ctx();
        let b = evaluate("how many bytes in 4gb", &cfg, &rates, &live).unwrap();
        assert_eq!(b.display_text(), "4,000,000,000 B");

        let inch = evaluate("14inch", &cfg, &rates, &live).unwrap();
        assert_eq!(inch.display_text(), "35.56 cm");

        let m = evaluate("14inch in meters", &cfg, &rates, &live).unwrap();
        assert_eq!(m.display_text(), "0.3556 m");

        let ht = evaluate("5'10\" in cm", &cfg, &rates, &live).unwrap();
        assert_eq!(ht.display_text(), "177.8 cm");

        let px = evaluate("2rem in px", &cfg, &rates, &live).unwrap();
        assert_eq!(px.display_text(), "32 px");
        assert_eq!(px.copy_text(), "32px");

        let rem = evaluate("24px in rem", &cfg, &rates, &live).unwrap();
        assert_eq!(rem.display_text(), "1.5 rem");
        assert_eq!(rem.copy_text(), "1.5rem");

        let fuel = evaluate("30 mpg to l/100km", &cfg, &rates, &live).unwrap();
        assert!(fuel.display_text().starts_with("7.8404"));

        let err = evaluate("1 usd to gb", &cfg, &rates, &live).unwrap();
        assert!(matches!(err.payload, CalcPayload::Error(ref s) if s == "Cannot convert Currency to Digital Storage."));

        let err2 = evaluate("10 kg to meters", &cfg, &rates, &live).unwrap();
        assert!(matches!(err2.payload, CalcPayload::Error(ref s) if s == "Cannot convert Weight to Length."));

        let mix = evaluate("2.75 hours in hours and minutes", &cfg, &rates, &live).unwrap();
        assert_eq!(mix.display_text(), "2 hr 45 min");

        let da = evaluate("1u", &cfg, &rates, &live).unwrap();
        assert_eq!(da.display_text(), "1 Da");
    }

    #[test]
    fn currency_conversions() {
        let (cfg, rates, live) = test_ctx();
        let auto = evaluate("1usd", &cfg, &rates, &live).unwrap();
        assert!(matches!(auto.kind, CalcKind::Currency { used_fiat: true, .. }));
        assert!(auto.is_actionable());

        let eur = evaluate("100 usd in eur", &cfg, &rates, &live).unwrap();
        assert!(eur.display_text().ends_with("EUR"));

        let sats = evaluate("1 btc to sats", &cfg, &rates, &live).unwrap();
        assert_eq!(sats.display_text(), "100,000,000 sats");
        assert_eq!(sats.copy_text(), "100000000");

        let split = evaluate("$120 split 4", &cfg, &rates, &live).unwrap();
        assert_eq!(split.display_text(), "30.00 USD");
    }

    #[test]
    fn datetime_queries() {
        // 2026-12-25 19:45:58 IST (UTC+5:30 = +19800s) -> unix 1798208158
        let fixed_unix = 1_798_208_158i64;
        let ist = 19_800i64;

        let hrs = datetime::evaluate_datetime_fixed("hours until midnight", fixed_unix, ist).unwrap();
        assert_eq!(hrs.source_badge.as_deref(), Some("7:45 pm"));
        assert_eq!(hrs.target_badge.as_deref(), Some("12:00 am"));
        assert!(hrs.display_text().contains("hours"));

        let jan1 = datetime::evaluate_datetime_fixed("how many days until 1st jan", fixed_unix, ist).unwrap();
        assert_eq!(jan1.display_text(), "7 days");

        let xmas = datetime::evaluate_datetime_fixed("days until christmas", fixed_unix, ist).unwrap();
        assert_eq!(xmas.display_text(), "0 days");

        let add = datetime::evaluate_datetime_fixed("today + 3 weeks", fixed_unix, ist).unwrap();
        assert_eq!(add.display_text(), "15 January 2027");

        let tokyo = datetime::evaluate_datetime_fixed("time in tokyo", fixed_unix, ist).unwrap();
        assert_eq!(tokyo.target_badge.as_deref(), Some("Tokyo"));

        let conv = datetime::evaluate_datetime_fixed("5pm est in ist", fixed_unix, ist).unwrap();
        assert_eq!(conv.display_text(), "3:30 AM (tomorrow)");

        let unix = datetime::evaluate_datetime_fixed("now to unix", fixed_unix, ist).unwrap();
        assert_eq!(unix.copy_text(), fixed_unix.to_string());
    }

    #[test]
    fn color_conversions_and_highlighting() {
        let (cfg, rates, live) = test_ctx();
        let hex = evaluate("#ff5733", &cfg, &rates, &live).unwrap();
        assert!(matches!(hex.kind, CalcKind::Color { swatch_card: true, .. }));

        let hsl = evaluate("#3b82f6 to hsl", &cfg, &rates, &live).unwrap();
        assert!(hsl.display_text().starts_with("hsl("));

        let spans = highlight_spans("10kg + 500g to lb");
        assert!(spans.iter().any(|s| s.kind == CalcTokenKind::Operator && s.text == "+"));
        assert!(spans.iter().any(|s| s.kind == CalcTokenKind::Keyword && s.text == "to"));
        assert!(spans.iter().any(|s| s.kind == CalcTokenKind::Number));
    }
}
