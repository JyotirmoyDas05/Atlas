//! Non-blocking live data cache for weather (Open-Meteo) and stocks (Yahoo Finance).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use rust_glass::Waker;

use super::currency::{self, CurrencyRateCache};
use super::{CalcKind, CalcLiveTag, CalcPayload, CalcResult, format_number, strip_commas};

const WEATHER_TTL_SECS: u64 = 15 * 60;
const STOCK_TTL_SECS: u64 = 5 * 60;

#[derive(Clone, Debug)]
struct WeatherEntry {
    location: String,
    condition: String,
    temp_c: f64,
    feels_like_c: f64,
    wind_kmh: f64,
    fetched_at: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StockRange {
    #[default]
    Day1,
    Week1,
    Month1,
    Year1,
}

impl StockRange {
    pub const ALL: [Self; 4] = [Self::Day1, Self::Week1, Self::Month1, Self::Year1];

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Day1 => "1D",
            Self::Week1 => "1W",
            Self::Month1 => "1M",
            Self::Year1 => "1Y",
        }
    }

    pub fn tooltip_label(self) -> &'static str {
        match self {
            Self::Day1 => "1 Day",
            Self::Week1 => "1 Week",
            Self::Month1 => "1 Month",
            Self::Year1 => "1 Year",
        }
    }

    fn yahoo_params(self) -> (&'static str, &'static str) {
        match self {
            Self::Day1 => ("5m", "1d"),
            Self::Week1 => ("30m", "5d"),
            Self::Month1 => ("1d", "1mo"),
            Self::Year1 => ("1wk", "1y"),
        }
    }
}

#[derive(Clone, Debug)]
struct StockEntry {
    symbol: String,
    company: String,
    exchange: String,
    price: f64,
    prev_close: f64,
    change_pct: f64,
    currency: String,
    points: Vec<(i64, f64)>,
    fetched_at: u64,
}

#[derive(Default)]
struct LiveState {
    weather: HashMap<String, Result<WeatherEntry, String>>,
    stocks: HashMap<(String, StockRange), Result<StockEntry, String>>,
    in_flight_weather: HashSet<String>,
    in_flight_stocks: HashSet<(String, StockRange)>,
    stock_range: StockRange,
    waker: Option<Waker>,
}

pub struct LiveDataCache {
    state: Arc<Mutex<LiveState>>,
    generation: Arc<AtomicU64>,
}

impl Default for LiveDataCache {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveDataCache {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(LiveState::default())),
            generation: Arc::new(AtomicU64::new(1)),
        }
    }

    pub fn set_waker(&self, waker: Waker) {
        if let Ok(mut st) = self.state.lock() {
            st.waker = Some(waker);
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn clear_cache(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.weather.clear();
            st.stocks.clear();
        }
        self.generation.fetch_add(1, Ordering::Release);
    }

    fn fetch_weather(&self, key: &str, city: &str) {
        let should_spawn = if let Ok(mut st) = self.state.lock() {
            if st.in_flight_weather.contains(key) {
                false
            } else {
                st.in_flight_weather.insert(key.to_string());
                true
            }
        } else {
            false
        };
        if !should_spawn {
            return;
        }
        let state = Arc::clone(&self.state);
        let gen_counter = Arc::clone(&self.generation);
        let key_owned = key.to_string();
        let city_owned = city.to_string();
        thread::spawn(move || {
            let result = fetch_weather_blocking(&city_owned);
            let waker = if let Ok(mut st) = state.lock() {
                st.in_flight_weather.remove(&key_owned);
                st.weather.insert(key_owned, result);
                gen_counter.fetch_add(1, Ordering::Release);
                st.waker.clone()
            } else {
                None
            };
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    pub fn stock_range(&self) -> StockRange {
        self.state
            .lock()
            .map(|st| st.stock_range)
            .unwrap_or(StockRange::Day1)
    }

    pub fn set_stock_range(&self, range: StockRange) {
        let waker = if let Ok(mut st) = self.state.lock() {
            if st.stock_range == range {
                return;
            }
            st.stock_range = range;
            self.generation.fetch_add(1, Ordering::Release);
            st.waker.clone()
        } else {
            None
        };
        if let Some(w) = waker {
            w.wake();
        }
    }

    fn fetch_stock(&self, symbol: &str, range: StockRange) {
        let key = (symbol.to_string(), range);
        let should_spawn = if let Ok(mut st) = self.state.lock() {
            if st.in_flight_stocks.contains(&key) {
                false
            } else {
                st.in_flight_stocks.insert(key.clone());
                true
            }
        } else {
            false
        };
        if !should_spawn {
            return;
        }
        let state = Arc::clone(&self.state);
        let gen_counter = Arc::clone(&self.generation);
        let sym_owned = symbol.to_string();
        thread::spawn(move || {
            let result = fetch_stock_blocking(&sym_owned, range);
            let waker = if let Ok(mut st) = state.lock() {
                st.in_flight_stocks.remove(&key);
                st.stocks.insert(key, result);
                gen_counter.fetch_add(1, Ordering::Release);
                st.waker.clone()
            } else {
                None
            };
            if let Some(w) = waker {
                w.wake();
            }
        });
    }
}

pub fn evaluate_weather(raw: &str, live: &LiveDataCache) -> Option<CalcResult> {
    let city = parse_weather_query(raw)?;
    if city.len() < 3 || !city.chars().any(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let key = city.to_ascii_lowercase();
    let now = now_unix();
    let cached = live
        .state
        .lock()
        .ok()
        .and_then(|st| st.weather.get(&key).cloned());

    match cached {
        Some(Ok(entry)) => {
            if now.saturating_sub(entry.fetched_at) >= WEATHER_TTL_SECS {
                live.fetch_weather(&key, &city);
            }
            let display = format!("{:.0}°C · {}", entry.temp_c.round(), entry.condition);
            let copy = format!(
                "{}: {:.1}°C, {} (feels like {:.1}°C, wind {:.0} km/h)",
                entry.location, entry.temp_c, entry.condition, entry.feels_like_c, entry.wind_kmh
            );
            Some(CalcResult {
                expression: format!("Weather in {}", entry.location),
                source_badge: Some(entry.location.clone()),
                target_badge: Some(entry.condition.clone()),
                payload: CalcPayload::Value {
                    display,
                    copy_text: copy,
                },
                kind: CalcKind::Weather {
                    location: entry.location,
                    condition: entry.condition,
                    temp_c: entry.temp_c,
                    feels_like_c: entry.feels_like_c,
                    wind_kmh: entry.wind_kmh,
                },
                can_chain: false,
                freshness: Some(age_label(now.saturating_sub(entry.fetched_at))),
                live_tag: Some(CalcLiveTag::Weather),
            })
        }
        Some(Err(msg)) => Some(CalcResult {
            expression: format!("weather in {city}"),
            source_badge: Some("Weather".to_string()),
            target_badge: None,
            payload: CalcPayload::Error(msg),
            kind: CalcKind::Weather {
                location: city,
                condition: String::new(),
                temp_c: 0.0,
                feels_like_c: 0.0,
                wind_kmh: 0.0,
            },
            can_chain: false,
            freshness: None,
            live_tag: Some(CalcLiveTag::Weather),
        }),
        None => {
            live.fetch_weather(&key, &city);
            Some(CalcResult {
                expression: format!("weather in {city}"),
                source_badge: Some("Weather".to_string()),
                target_badge: None,
                payload: CalcPayload::Loading(format!("Fetching weather for {city}…")),
                kind: CalcKind::Weather {
                    location: city,
                    condition: String::new(),
                    temp_c: 0.0,
                    feels_like_c: 0.0,
                    wind_kmh: 0.0,
                },
                can_chain: false,
                freshness: None,
                live_tag: Some(CalcLiveTag::Weather),
            })
        }
    }
}

fn parse_weather_query(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let city = if let Some(rest) = lower.strip_prefix("weather in ") {
        &trimmed[trimmed.len() - rest.len()..]
    } else if let Some(rest) = lower.strip_prefix("weather for ") {
        &trimmed[trimmed.len() - rest.len()..]
    } else if let Some(rest) = lower.strip_prefix("weather ") {
        &trimmed[trimmed.len() - rest.len()..]
    } else {
        let rest = lower.strip_suffix(" weather")?;
        trimmed[..rest.len()].trim()
    };
    let clean = city.trim().trim_matches(|c: char| c == ',' || c == '.');
    if clean.is_empty() || clean.len() > 60 {
        return None;
    }
    Some(clean.to_string())
}

pub fn evaluate_stock(
    raw: &str,
    rates: &CurrencyRateCache,
    live: &LiveDataCache,
) -> Option<CalcResult> {
    let (qty, symbol, target_cur) = parse_stock_query(raw)?;
    let now = now_unix();
    let range = live.stock_range();
    let key = (symbol.clone(), range);
    let cached = live
        .state
        .lock()
        .ok()
        .and_then(|st| st.stocks.get(&key).cloned());

    match cached {
        Some(Ok(entry)) => {
            if now.saturating_sub(entry.fetched_at) >= STOCK_TTL_SECS {
                live.fetch_stock(&symbol, range);
            }
            let base_total = qty * entry.price;
            let (total, scale, display_cur, used_cur) = if let Some(dst) = target_cur {
                if dst.eq_ignore_ascii_case(&entry.currency) {
                    (base_total, qty, entry.currency.clone(), false)
                } else if let Some((conv, used_f, used_c)) =
                    rates.convert(base_total, &entry.currency, dst)
                {
                    rates.ensure_fresh_async(used_f, used_c);
                    let factor = if base_total > 0.0 { conv / entry.price } else { qty };
                    (conv, factor, dst.to_string(), true)
                } else {
                    (base_total, qty, entry.currency.clone(), false)
                }
            } else {
                (base_total, qty, entry.currency.clone(), false)
            };
            let scaled_points: Vec<(i64, f64)> = entry
                .points
                .iter()
                .map(|&(ts, p)| (ts, p * scale))
                .collect();
            let scaled_prev = entry.prev_close * scale;
            let arrow = if entry.change_pct >= 0.0 { "+" } else { "" };
            let display = format!(
                "{} {display_cur} ({arrow}{:.2}%)",
                format_number(total, 2),
                entry.change_pct
            );
            let copy = format!("{total:.2}");
            let expr = if (qty - 1.0).abs() < 1e-9 {
                format!("${}", entry.symbol)
            } else {
                format!("{} × ${}", format_number(qty, 4), entry.symbol)
            };
            let freshness = if used_cur {
                format!(
                    "{} · {}",
                    age_label(now.saturating_sub(entry.fetched_at)),
                    rates.freshness_label(true, false)
                )
            } else {
                age_label(now.saturating_sub(entry.fetched_at))
            };
            Some(CalcResult {
                expression: expr,
                source_badge: Some(entry.symbol.clone()),
                target_badge: Some(entry.company.clone()),
                payload: CalcPayload::Value {
                    display,
                    copy_text: copy,
                },
                kind: CalcKind::Stock {
                    symbol: entry.symbol,
                    company: entry.company,
                    exchange: entry.exchange,
                    price: total,
                    prev_close: scaled_prev,
                    change_pct: entry.change_pct,
                    currency: display_cur,
                    range,
                    points: scaled_points,
                },
                can_chain: true,
                freshness: Some(freshness),
                live_tag: Some(CalcLiveTag::Stock),
            })
        }
        Some(Err(msg)) => Some(CalcResult {
            expression: format!("${symbol}"),
            source_badge: Some("Stock".to_string()),
            target_badge: None,
            payload: CalcPayload::Error(msg),
            kind: CalcKind::Stock {
                symbol,
                company: String::new(),
                exchange: String::new(),
                price: 0.0,
                prev_close: 0.0,
                change_pct: 0.0,
                currency: "USD".to_string(),
                range,
                points: Vec::new(),
            },
            can_chain: false,
            freshness: None,
            live_tag: Some(CalcLiveTag::Stock),
        }),
        None => {
            live.fetch_stock(&symbol, range);
            Some(CalcResult {
                expression: format!("${symbol}"),
                source_badge: Some("Stock".to_string()),
                target_badge: None,
                payload: CalcPayload::Loading(format!("Fetching quote for {symbol}…")),
                kind: CalcKind::Stock {
                    symbol,
                    company: String::new(),
                    exchange: String::new(),
                    price: 0.0,
                    prev_close: 0.0,
                    change_pct: 0.0,
                    currency: "USD".to_string(),
                    range,
                    points: Vec::new(),
                },
                can_chain: false,
                freshness: None,
                live_tag: Some(CalcLiveTag::Stock),
            })
        }
    }
}

fn parse_stock_query(raw: &str) -> Option<(f64, String, Option<&'static str>)> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();

    // Optional target currency suffix (`in inr`, `to eur`).
    let (body, target_cur) = {
        let mut found = (trimmed, None);
        for sep in [" to ", " in ", " as "] {
            if let Some(idx) = lower.rfind(sep) {
                let rhs = trimmed[idx + sep.len()..].trim();
                if let Some(code) = currency::resolve_currency_token(rhs) {
                    found = (trimmed[..idx].trim(), Some(code));
                    break;
                }
            }
        }
        found
    };

    let bl = body.to_ascii_lowercase();
    let body_stripped = bl
        .strip_prefix("price of ")
        .or_else(|| bl.strip_prefix("stock price "))
        .or_else(|| bl.strip_prefix("stock "))
        .map(|rest| &body[body.len() - rest.len()..]);

    if let Some(sym_part) = body_stripped {
        let sym = sym_part.trim().trim_start_matches('$');
        if valid_ticker(sym) {
            return Some((1.0, sym.to_ascii_uppercase(), target_cur));
        }
        return None;
    }

    // `$AAPL` or `10 $AAPL` or `5 * $NVDA`
    let parts: Vec<&str> = body.split_whitespace().collect();
    if parts.len() == 1
        && let Some(sym) = parts[0].strip_prefix('$')
        && valid_ticker(sym)
    {
        return Some((1.0, sym.to_ascii_uppercase(), target_cur));
    }
    if parts.len() == 2
        && let Some(sym) = parts[1].strip_prefix('$')
        && valid_ticker(sym)
        && let Ok(qty) = strip_commas(parts[0]).parse::<f64>()
        && qty.is_finite()
        && qty > 0.0
    {
        return Some((qty, sym.to_ascii_uppercase(), target_cur));
    }
    if parts.len() == 3
        && matches!(parts[1], "*" | "x" | "X" | "×")
        && let Some(sym) = parts[2].strip_prefix('$')
        && valid_ticker(sym)
        && let Ok(qty) = strip_commas(parts[0]).parse::<f64>()
        && qty.is_finite()
        && qty > 0.0
    {
        return Some((qty, sym.to_ascii_uppercase(), target_cur));
    }
    None
}

fn valid_ticker(sym: &str) -> bool {
    (1..=6).contains(&sym.len())
        && sym.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
        && sym
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

fn fetch_weather_blocking(city: &str) -> Result<WeatherEntry, String> {
    let enc = url_encode(city);
    let geo_url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={enc}&count=1&language=en&format=json"
    );
    let geo_text = crate::services::opengraph::fetch_http_json_text(&geo_url, 64 * 1024)
        .ok_or_else(|| format!("Weather unavailable for {city}."))?;
    let geo_json: serde_json::Value =
        serde_json::from_str(&geo_text).map_err(|_| "Invalid geocoding response.".to_string())?;
    let first = geo_json
        .get("results")
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
        .ok_or_else(|| format!("City not found: {city}."))?;
    let lat = first
        .get("latitude")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| "Missing latitude.".to_string())?;
    let lon = first
        .get("longitude")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| "Missing longitude.".to_string())?;
    let name = first.get("name").and_then(|v| v.as_str()).unwrap_or(city);
    let country = first.get("country").and_then(|v| v.as_str()).unwrap_or("");
    let location = if country.is_empty() {
        name.to_string()
    } else {
        format!("{name}, {country}")
    };

    let wx_url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m"
    );
    let wx_text = crate::services::opengraph::fetch_http_json_text(&wx_url, 64 * 1024)
        .ok_or_else(|| format!("Forecast unavailable for {name}."))?;
    let wx_json: serde_json::Value =
        serde_json::from_str(&wx_text).map_err(|_| "Invalid forecast response.".to_string())?;
    let cur = wx_json
        .get("current")
        .ok_or_else(|| "Missing current weather.".to_string())?;
    let temp_c = cur.get("temperature_2m").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let feels_like_c = cur
        .get("apparent_temperature")
        .and_then(|v| v.as_f64())
        .unwrap_or(temp_c);
    let wind_kmh = cur.get("wind_speed_10m").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let code = cur.get("weather_code").and_then(|v| v.as_i64()).unwrap_or(0);

    Ok(WeatherEntry {
        location,
        condition: wmo_condition(code).to_string(),
        temp_c,
        feels_like_c,
        wind_kmh,
        fetched_at: now_unix(),
    })
}

fn fetch_stock_blocking(symbol: &str, range: StockRange) -> Result<StockEntry, String> {
    let enc = url_encode(symbol);
    let (interval, rng) = range.yahoo_params();
    let url = format!(
        "https://query1.finance.yahoo.com/v8/finance/chart/{enc}?interval={interval}&range={rng}"
    );
    let text = crate::services::opengraph::fetch_http_json_text(&url, 256 * 1024)
        .ok_or_else(|| format!("Quote unavailable for {symbol}."))?;
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "Invalid quote response.".to_string())?;
    let result0 = json
        .get("chart")
        .and_then(|c| c.get("result"))
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
        .ok_or_else(|| format!("Ticker not found: {symbol}."))?;
    let meta = result0
        .get("meta")
        .ok_or_else(|| format!("Ticker not found: {symbol}."))?;
    let price = meta
        .get("regularMarketPrice")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| format!("Price missing for {symbol}."))?;
    let prev = meta
        .get("chartPreviousClose")
        .or_else(|| meta.get("previousClose"))
        .and_then(|v| v.as_f64())
        .unwrap_or(price);

    let mut raw_points: Vec<(i64, f64)> = Vec::new();
    if let (Some(timestamps), Some(closes)) = (
        result0.get("timestamp").and_then(|t| t.as_array()),
        result0
            .get("indicators")
            .and_then(|i| i.get("quote"))
            .and_then(|q| q.as_array())
            .and_then(|a| a.first())
            .and_then(|q0| q0.get("close"))
            .and_then(|c| c.as_array()),
    ) {
        for (ts_v, cl_v) in timestamps.iter().zip(closes.iter()) {
            if let (Some(ts), Some(cl)) = (ts_v.as_i64(), cl_v.as_f64())
                && cl.is_finite()
                && cl > 0.0
            {
                raw_points.push((ts, cl));
            }
        }
    }
    // Downsample to <= 96 points for crisp, fast GPU line/area rendering
    let points = if raw_points.len() > 96 {
        let mut out = Vec::with_capacity(96);
        let last_idx = raw_points.len() - 1;
        for i in 0..96 {
            let idx = (i * last_idx) / 95;
            out.push(raw_points[idx]);
        }
        out
    } else {
        raw_points
    };

    let baseline = match range {
        StockRange::Day1 => prev,
        _ => points.first().map(|&(_, p)| p).unwrap_or(prev),
    };
    let change_pct = if baseline > 0.0 {
        ((price - baseline) / baseline) * 100.0
    } else {
        0.0
    };
    let currency = meta
        .get("currency")
        .and_then(|v| v.as_str())
        .unwrap_or("USD")
        .to_ascii_uppercase();
    let company = meta
        .get("shortName")
        .or_else(|| meta.get("longName"))
        .and_then(|v| v.as_str())
        .unwrap_or(symbol)
        .to_string();
    let exchange = meta
        .get("exchangeName")
        .or_else(|| meta.get("fullExchangeName"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok(StockEntry {
        symbol: symbol.to_string(),
        company,
        exchange,
        price,
        prev_close: prev,
        change_pct,
        currency,
        points,
        fetched_at: now_unix(),
    })
}

fn wmo_condition(code: i64) -> &'static str {
    match code {
        0 => "Clear sky",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 => "Freezing drizzle",
        61 | 63 | 65 => "Rain",
        66 | 67 => "Freezing rain",
        71 | 73 | 75 | 77 => "Snow",
        80..=82 => "Rain showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm & hail",
        _ => "Cloudy",
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn age_label(age_secs: u64) -> String {
    if age_secs < 60 {
        "Updated less than a minute ago".to_string()
    } else if age_secs < 3600 {
        let m = age_secs / 60;
        if m == 1 {
            "Updated 1 minute ago".to_string()
        } else {
            format!("Updated {m} minutes ago")
        }
    } else {
        let h = age_secs / 3600;
        if h == 1 {
            "Updated 1 hour ago".to_string()
        } else {
            format!("Updated {h} hours ago")
        }
    }
}
