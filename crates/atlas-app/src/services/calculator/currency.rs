//! Currency and crypto conversion with local locale detection and async rate caching.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use rust_glass::Waker;
use serde::{Deserialize, Serialize};

use super::{CalcKind, CalcLiveTag, CalcPayload, CalcResult, format_number, strip_commas, units};

const RATES_TTL_SECS: u64 = 30 * 60;
const RETRY_COOLDOWN_SECS: u64 = 10;
const FIAT_URL_PRIMARY: &str = "https://open.er-api.com/v6/latest/USD";
const FIAT_URL_FALLBACK_1: &str = "https://cdn.jsdelivr.net/npm/@fawazahmed0/currency-api@latest/v1/currencies/usd.json";
const FIAT_URL_FALLBACK_2: &str = "https://api.frankfurter.app/latest?from=USD";
const CRYPTO_URL_PRIMARY: &str = "https://api.coingecko.com/api/v3/simple/price?ids=bitcoin,ethereum,solana,binancecoin,ripple,cardano,dogecoin,polkadot,avalanche-2,polygon-ecosystem-token,chainlink,litecoin,uniswap,the-open-network,tron,tether,usd-coin,monero,stellar,cosmos,near,aptos,sui,shiba-inu,nano&vs_currencies=usd";
const CRYPTO_URL_FALLBACK: &str = "https://api.coinbase.com/v2/exchange-rates?currency=USD";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PersistedRates {
    #[serde(default)]
    fiat_usd_to: HashMap<String, f64>,
    #[serde(default)]
    fiat_updated_at: u64,
    #[serde(default)]
    crypto_usd_price: HashMap<String, f64>,
    #[serde(default)]
    crypto_updated_at: u64,
}

struct RateState {
    data: PersistedRates,
    waker: Option<Waker>,
    last_fiat_attempt: u64,
    last_crypto_attempt: u64,
}

pub struct CurrencyRateCache {
    path: PathBuf,
    local_code: String,
    state: Arc<Mutex<RateState>>,
    generation: Arc<AtomicU64>,
    refreshing_fiat: Arc<AtomicBool>,
    refreshing_crypto: Arc<AtomicBool>,
}

impl CurrencyRateCache {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("calculator_rates.json");
        let mut data: PersistedRates = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        // Seed missing entries from offline defaults so lookups never fail.
        for &(code, _, rate) in FIAT_TABLE {
            data.fiat_usd_to.entry(code.to_string()).or_insert(rate);
        }
        for &(code, _, _, usd_price) in CRYPTO_TABLE {
            data.crypto_usd_price.entry(code.to_string()).or_insert(usd_price);
        }

        Self {
            path,
            local_code: detect_local_currency(),
            state: Arc::new(Mutex::new(RateState {
                data,
                waker: None,
                last_fiat_attempt: 0,
                last_crypto_attempt: 0,
            })),
            generation: Arc::new(AtomicU64::new(1)),
            refreshing_fiat: Arc::new(AtomicBool::new(false)),
            refreshing_crypto: Arc::new(AtomicBool::new(false)),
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

    pub fn local_currency_code(&self) -> &str {
        &self.local_code
    }

    pub fn is_refreshing(&self) -> bool {
        self.refreshing_fiat.load(Ordering::Acquire)
            || self.refreshing_crypto.load(Ordering::Acquire)
    }

    pub fn ensure_fresh_async(&self, need_fiat: bool, need_crypto: bool) {
        let now = now_unix();
        let (do_fiat, do_crypto) = if let Ok(mut st) = self.state.lock() {
            let f = need_fiat
                && now.saturating_sub(st.data.fiat_updated_at) >= RATES_TTL_SECS
                && now.saturating_sub(st.last_fiat_attempt) >= RETRY_COOLDOWN_SECS;
            let c = need_crypto
                && now.saturating_sub(st.data.crypto_updated_at) >= RATES_TTL_SECS
                && now.saturating_sub(st.last_crypto_attempt) >= RETRY_COOLDOWN_SECS;
            if f {
                st.last_fiat_attempt = now;
            }
            if c {
                st.last_crypto_attempt = now;
            }
            (f, c)
        } else {
            (false, false)
        };
        if do_fiat {
            self.spawn_fiat_refresh();
        }
        if do_crypto {
            self.spawn_crypto_refresh();
        }
    }

    pub fn force_refresh_async(&self) {
        let now = now_unix();
        if let Ok(mut st) = self.state.lock() {
            st.last_fiat_attempt = now;
            st.last_crypto_attempt = now;
        }
        self.spawn_fiat_refresh();
        self.spawn_crypto_refresh();
    }

    pub fn freshness_label(&self, need_fiat: bool, need_crypto: bool) -> String {
        let now = now_unix();
        let ts = if let Ok(st) = self.state.lock() {
            match (need_fiat, need_crypto) {
                (true, true) => match (st.data.fiat_updated_at, st.data.crypto_updated_at) {
                    (0, 0) => 0,
                    (0, c) => c,
                    (f, 0) => f,
                    (f, c) => f.min(c),
                },
                (true, false) => st.data.fiat_updated_at,
                (false, true) => st.data.crypto_updated_at,
                (false, false) => st.data.fiat_updated_at.max(st.data.crypto_updated_at),
            }
        } else {
            0
        };
        if ts == 0 {
            let refreshing = (need_fiat && self.refreshing_fiat.load(Ordering::Acquire))
                || (need_crypto && self.refreshing_crypto.load(Ordering::Acquire));
            return if refreshing {
                "Updating live rates…".to_string()
            } else {
                "Offline rates".to_string()
            };
        }
        let age = now.saturating_sub(ts);
        if age < 60 {
            "Updated less than a minute ago".to_string()
        } else if age < 3600 {
            let mins = age / 60;
            if mins == 1 {
                "Updated 1 minute ago".to_string()
            } else {
                format!("Updated {mins} minutes ago")
            }
        } else {
            let hrs = age / 3600;
            if hrs == 1 {
                "Updated 1 hour ago".to_string()
            } else {
                format!("Updated {hrs} hours ago")
            }
        }
    }

    /// Converts `amount` from `from` currency code to `to` currency code.
    /// Returns `(converted_amount, used_fiat, used_crypto)`.
    pub fn convert(&self, amount: f64, from: &str, to: &str) -> Option<(f64, bool, bool)> {
        let (f_usd, f_fiat, f_crypto) = self.usd_per_unit(from)?;
        let (t_usd, t_fiat, t_crypto) = self.usd_per_unit(to)?;
        if t_usd <= 0.0 {
            return None;
        }
        let val = amount * (f_usd / t_usd);
        Some((val, f_fiat || t_fiat, f_crypto || t_crypto))
    }

    /// Returns `(usd_per_unit, used_fiat, used_crypto)`.
    fn usd_per_unit(&self, code: &str) -> Option<(f64, bool, bool)> {
        let upper = code.to_ascii_uppercase();
        if upper == "USD" {
            return Some((1.0, true, false));
        }
        if upper == "SATS" {
            let btc = self.usd_per_unit("BTC")?.0;
            return Some((btc / 100_000_000.0, false, true));
        }
        let st = self.state.lock().ok()?;
        if let Some(&price) = st.data.crypto_usd_price.get(&upper)
            && price > 0.0
        {
            return Some((price, false, true));
        }
        if let Some(&per_usd) = st.data.fiat_usd_to.get(&upper)
            && per_usd > 0.0
        {
            return Some((1.0 / per_usd, true, false));
        }
        None
    }

    fn spawn_fiat_refresh(&self) {
        if self.refreshing_fiat.swap(true, Ordering::AcqRel) {
            return;
        }
        let state = Arc::clone(&self.state);
        let gen_counter = Arc::clone(&self.generation);
        let flag = Arc::clone(&self.refreshing_fiat);
        let path = self.path.clone();
        thread::spawn(move || {
            let parsed = fetch_fiat_rates_blocking();
            let waker = if let Some(rates) = parsed {
                let mut updated = 0usize;
                let w = if let Ok(mut st) = state.lock() {
                    for (k, rate) in rates {
                        if rate.is_finite() && rate > 0.0 {
                            st.data.fiat_usd_to.insert(k, rate);
                            updated += 1;
                        }
                    }
                    if updated > 0 {
                        st.data.fiat_updated_at = now_unix();
                        persist_rates(&path, &st.data);
                        gen_counter.fetch_add(1, Ordering::Release);
                    }
                    st.waker.clone()
                } else {
                    None
                };
                if updated > 0 { w } else { None }
            } else {
                None
            };
            flag.store(false, Ordering::Release);
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    fn spawn_crypto_refresh(&self) {
        if self.refreshing_crypto.swap(true, Ordering::AcqRel) {
            return;
        }
        let state = Arc::clone(&self.state);
        let gen_counter = Arc::clone(&self.generation);
        let flag = Arc::clone(&self.refreshing_crypto);
        let path = self.path.clone();
        thread::spawn(move || {
            let parsed = fetch_crypto_rates_blocking();
            let waker = if let Some(prices) = parsed {
                let mut updated = 0usize;
                let w = if let Ok(mut st) = state.lock() {
                    for (code, price) in prices {
                        if price.is_finite() && price > 0.0 {
                            st.data.crypto_usd_price.insert(code, price);
                            updated += 1;
                        }
                    }
                    if updated > 0 {
                        st.data.crypto_updated_at = now_unix();
                        persist_rates(&path, &st.data);
                        gen_counter.fetch_add(1, Ordering::Release);
                    }
                    st.waker.clone()
                } else {
                    None
                };
                if updated > 0 { w } else { None }
            } else {
                None
            };
            flag.store(false, Ordering::Release);
            if let Some(w) = waker {
                w.wake();
            }
        });
    }
}

fn fetch_fiat_rates_blocking() -> Option<Vec<(String, f64)>> {
    // 1. Primary: open.er-api.com (160+ currencies, no key)
    if let Some(text) =
        crate::services::opengraph::fetch_http_json_text(FIAT_URL_PRIMARY, 256 * 1024)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(rates) = val.get("rates").and_then(|r| r.as_object())
    {
        let out: Vec<(String, f64)> = rates
            .iter()
            .filter_map(|(k, v)| v.as_f64().map(|r| (k.to_ascii_uppercase(), r)))
            .collect();
        if !out.is_empty() {
            return Some(out);
        }
    }
    // 2. Fallback 1: jsDelivr fawazahmed0 currency-api (CDN-backed, 200+ currencies)
    if let Some(text) =
        crate::services::opengraph::fetch_http_json_text(FIAT_URL_FALLBACK_1, 256 * 1024)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(rates) = val.get("usd").and_then(|r| r.as_object())
    {
        let out: Vec<(String, f64)> = rates
            .iter()
            .filter_map(|(k, v)| v.as_f64().map(|r| (k.to_ascii_uppercase(), r)))
            .collect();
        if !out.is_empty() {
            return Some(out);
        }
    }
    // 3. Fallback 2: Frankfurter (ECB rates)
    if let Some(text) =
        crate::services::opengraph::fetch_http_json_text(FIAT_URL_FALLBACK_2, 128 * 1024)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(rates) = val.get("rates").and_then(|r| r.as_object())
    {
        let mut out: Vec<(String, f64)> = rates
            .iter()
            .filter_map(|(k, v)| v.as_f64().map(|r| (k.to_ascii_uppercase(), r)))
            .collect();
        out.push(("USD".to_string(), 1.0));
        if out.len() > 1 {
            return Some(out);
        }
    }
    None
}

fn fetch_crypto_rates_blocking() -> Option<Vec<(String, f64)>> {
    // 1. Primary: CoinGecko simple/price
    if let Some(text) =
        crate::services::opengraph::fetch_http_json_text(CRYPTO_URL_PRIMARY, 128 * 1024)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(obj) = val.as_object()
    {
        let mut out = Vec::new();
        for &(code, _, gecko_id, _) in CRYPTO_TABLE {
            if let Some(price) = obj
                .get(gecko_id)
                .and_then(|e| e.get("usd"))
                .and_then(|u| u.as_f64())
                && price.is_finite()
                && price > 0.0
            {
                out.push((code.to_string(), price));
            }
        }
        if !out.is_empty() {
            return Some(out);
        }
    }
    // 2. Fallback: Coinbase exchange-rates (no key, very high uptime)
    if let Some(text) =
        crate::services::opengraph::fetch_http_json_text(CRYPTO_URL_FALLBACK, 256 * 1024)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(rates) = val
            .get("data")
            .and_then(|d| d.get("rates"))
            .and_then(|r| r.as_object())
    {
        let mut out = Vec::new();
        for &(code, _, _, _) in CRYPTO_TABLE {
            if let Some(per_usd) = rates
                .get(code)
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<f64>().ok())
                && per_usd.is_finite()
                && per_usd > 0.0
            {
                out.push((code.to_string(), 1.0 / per_usd));
            }
        }
        if !out.is_empty() {
            return Some(out);
        }
    }
    None
}

fn persist_rates(path: &Path, data: &PersistedRates) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(data) {
        let _ = fs::write(path, json);
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(windows)]
fn detect_local_currency() -> String {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::PCWSTR;

    fn read_reg(name: &str) -> Option<String> {
        let subkey: Vec<u16> = "Control Panel\\International\0".encode_utf16().collect();
        let val: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let mut buf = [0u16; 64];
        let mut size = (buf.len() * 2) as u32;
        let err = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                PCWSTR(val.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                Some(&mut size),
            )
        };
        if err.0 == 0 {
            let len = (size as usize / 2).min(buf.len());
            let s = String::from_utf16_lossy(&buf[..len]);
            let t = s.trim_end_matches('\0').trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
        None
    }

    if let Some(locale) = read_reg("LocaleName")
        && let Some(region) = locale.rsplit('-').next()
        && let Some(code) = region_to_currency(region)
    {
        return code.to_string();
    }
    if let Some(sym) = read_reg("sCurrency")
        && let Some(code) = resolve_sign(&sym)
    {
        return code.to_string();
    }
    "USD".to_string()
}

#[cfg(not(windows))]
fn detect_local_currency() -> String {
    "USD".to_string()
}

#[cfg(windows)]
fn region_to_currency(region: &str) -> Option<&'static str> {
    match region.to_ascii_uppercase().as_str() {
        "US" | "PR" | "GU" | "EC" | "SV" | "PA" => Some("USD"),
        "IN" => Some("INR"),
        "GB" | "UK" => Some("GBP"),
        "DE" | "FR" | "ES" | "IT" | "NL" | "BE" | "AT" | "IE" | "PT" | "FI" | "GR" | "SK"
        | "SI" | "EE" | "LV" | "LT" | "LU" | "MT" | "CY" | "HR" => Some("EUR"),
        "JP" => Some("JPY"),
        "CN" => Some("CNY"),
        "CA" => Some("CAD"),
        "AU" => Some("AUD"),
        "NZ" => Some("NZD"),
        "CH" | "LI" => Some("CHF"),
        "HK" => Some("HKD"),
        "SG" => Some("SGD"),
        "KR" => Some("KRW"),
        "SE" => Some("SEK"),
        "NO" => Some("NOK"),
        "DK" => Some("DKK"),
        "IS" => Some("ISK"),
        "PL" => Some("PLN"),
        "CZ" => Some("CZK"),
        "HU" => Some("HUF"),
        "RO" => Some("RON"),
        "BG" => Some("BGN"),
        "UA" => Some("UAH"),
        "RU" => Some("RUB"),
        "TR" => Some("TRY"),
        "BR" => Some("BRL"),
        "MX" => Some("MXN"),
        "AR" => Some("ARS"),
        "CL" => Some("CLP"),
        "CO" => Some("COP"),
        "PE" => Some("PEN"),
        "UY" => Some("UYU"),
        "ZA" => Some("ZAR"),
        "AE" => Some("AED"),
        "SA" => Some("SAR"),
        "QA" => Some("QAR"),
        "KW" => Some("KWD"),
        "BH" => Some("BHD"),
        "OM" => Some("OMR"),
        "JO" => Some("JOD"),
        "IL" => Some("ILS"),
        "EG" => Some("EGP"),
        "NG" => Some("NGN"),
        "KE" => Some("KES"),
        "MA" => Some("MAD"),
        "GH" => Some("GHS"),
        "TH" => Some("THB"),
        "ID" => Some("IDR"),
        "MY" => Some("MYR"),
        "PH" => Some("PHP"),
        "VN" => Some("VND"),
        "BD" => Some("BDT"),
        "PK" => Some("PKR"),
        "LK" => Some("LKR"),
        "NP" => Some("NPR"),
        "TW" => Some("TWD"),
        _ => None,
    }
}

#[allow(dead_code)]
pub fn is_currency_code(code: &str) -> bool {
    let u = code.to_ascii_uppercase();
    u == "SATS"
        || FIAT_TABLE.iter().any(|&(c, _, _)| c == u)
        || CRYPTO_TABLE.iter().any(|&(c, _, _, _)| c == u)
}

pub fn currency_name(code: &str) -> &'static str {
    let u = code.to_ascii_uppercase();
    if u == "SATS" {
        return "Satoshis";
    }
    if let Some(&(_, name, _)) = FIAT_TABLE.iter().find(|&&(c, _, _)| c == u) {
        return name;
    }
    if let Some(&(_, name, _, _)) = CRYPTO_TABLE.iter().find(|&&(c, _, _, _)| c == u) {
        return name;
    }
    "Currency"
}

pub fn resolve_currency_token(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    if let Some(code) = resolve_sign(trimmed) {
        return Some(code);
    }
    let lower = trimmed.to_ascii_lowercase();
    let alias = match lower.as_str() {
        "sat" | "sats" | "satoshi" | "satoshis" => return Some("SATS"),
        "dollar" | "dollars" | "usd" | "us$" => "USD",
        "euro" | "euros" | "eur" => "EUR",
        "pound" | "pounds" | "sterling" | "gbp" => "GBP",
        "rupee" | "rupees" | "inr" | "rs" => "INR",
        "yen" | "jpy" => "JPY",
        "yuan" | "rmb" | "renminbi" | "cny" | "cnh" => "CNY",
        "won" | "krw" => "KRW",
        "franc" | "francs" | "chf" => "CHF",
        "peso" | "pesos" | "mxn" => "MXN",
        "real" | "reais" | "brl" => "BRL",
        "taka" | "bdt" => "BDT",
        "ruble" | "rubles" | "rouble" | "roubles" | "rub" => "RUB",
        "lira" | "try" => "TRY",
        "baht" | "thb" => "THB",
        "ringgit" | "myr" => "MYR",
        "rupiah" | "idr" => "IDR",
        "dong" | "vnd" => "VND",
        "shekel" | "shekels" | "ils" => "ILS",
        "dirham" | "dirhams" | "aed" => "AED",
        "riyal" | "riyals" | "sar" => "SAR",
        "naira" | "ngn" => "NGN",
        "rand" | "zar" => "ZAR",
        "zloty" | "pln" => "PLN",
        "forint" | "huf" => "HUF",
        "koruna" | "czk" => "CZK",
        "krona" | "kronor" => return None,
        "ntd" => "TWD",
        "matic" => "POL",
        "bitcoin" | "btc" => "BTC",
        "ether" | "ethereum" | "eth" => "ETH",
        "solana" | "sol" => "SOL",
        "dogecoin" | "doge" => "DOGE",
        "ripple" | "xrp" => "XRP",
        "cardano" | "ada" => "ADA",
        "polkadot" | "dot" => "DOT",
        "avalanche" | "avax" => "AVAX",
        "chainlink" | "link" => "LINK",
        "litecoin" | "ltc" => "LTC",
        "uniswap" | "uni" => "UNI",
        "toncoin" | "ton" => "TON",
        "tron" | "trx" => "TRX",
        "tether" | "usdt" => "USDT",
        "usdc" => "USDC",
        "monero" | "xmr" => "XMR",
        "stellar" | "xlm" => "XLM",
        "cosmos" | "atom" => "ATOM",
        "shib" | "shiba" => "SHIB",
        "nano" | "xno" => "XNO",
        _ => "",
    };
    if !alias.is_empty() {
        return find_static_code(alias);
    }
    let upper = trimmed.to_ascii_uppercase();
    find_static_code(&upper)
}

fn resolve_sign(s: &str) -> Option<&'static str> {
    match s {
        "$" | "US$" => Some("USD"),
        "€" => Some("EUR"),
        "£" => Some("GBP"),
        "¥" => Some("JPY"),
        "₹" => Some("INR"),
        "₩" => Some("KRW"),
        "₿" => Some("BTC"),
        "₽" => Some("RUB"),
        "₺" => Some("TRY"),
        "₫" => Some("VND"),
        "₪" => Some("ILS"),
        "₴" => Some("UAH"),
        "₦" => Some("NGN"),
        "₱" => Some("PHP"),
        "฿" => Some("THB"),
        "৳" => Some("BDT"),
        "CA$" | "C$" => Some("CAD"),
        "A$" | "AU$" => Some("AUD"),
        "NZ$" => Some("NZD"),
        "HK$" => Some("HKD"),
        "S$" => Some("SGD"),
        "NT$" => Some("TWD"),
        "R$" => Some("BRL"),
        _ => None,
    }
}

fn find_static_code(upper: &str) -> Option<&'static str> {
    if upper == "SATS" {
        return Some("SATS");
    }
    if let Some(&(c, _, _)) = FIAT_TABLE.iter().find(|&&(c, _, _)| c == upper) {
        return Some(c);
    }
    if let Some(&(c, _, _, _)) = CRYPTO_TABLE.iter().find(|&&(c, _, _, _)| c == upper) {
        return Some(c);
    }
    None
}

fn default_target(src: &str, local: &str) -> &'static str {
    let local_static = find_static_code(local).unwrap_or("USD");
    if src.eq_ignore_ascii_case(local_static) {
        if src.eq_ignore_ascii_case("USD") {
            "EUR"
        } else {
            "USD"
        }
    } else {
        local_static
    }
}

fn format_currency_amount(amount: f64, code: &str) -> (String, String) {
    let cleaned = if amount.abs() < 1e-12 { 0.0 } else { amount };
    let is_crypto = code == "SATS" || CRYPTO_TABLE.iter().any(|&(c, _, _, _)| c == code);
    let (num_disp, num_copy) = if code == "SATS" {
        if (cleaned - cleaned.round()).abs() < 1e-4 {
            let r = cleaned.round();
            (format_number(r, 0), format!("{r:.0}"))
        } else {
            (format_number(cleaned, 4), trim_f64(cleaned, 4))
        }
    } else if is_crypto {
        if cleaned.abs() < 1.0 && cleaned != 0.0 {
            (format_number(cleaned, 8), trim_f64(cleaned, 8))
        } else if cleaned.abs() < 100.0 {
            (format_number(cleaned, 6), trim_f64(cleaned, 6))
        } else {
            (format_number(cleaned, 2), format!("{cleaned:.2}"))
        }
    } else if matches!(code, "JPY" | "KRW" | "VND" | "IDR" | "CLP") && cleaned.abs() >= 1.0 {
        (format_number(cleaned, 2), format!("{cleaned:.2}"))
    } else if cleaned.abs() > 0.0 && cleaned.abs() < 0.01 {
        (format_number(cleaned, 6), trim_f64(cleaned, 6))
    } else {
        (format_with_min_decimals(cleaned, 2), format!("{cleaned:.2}"))
    };
    let label = if code == "SATS" { "sats" } else { code };
    (format!("{num_disp} {label}"), num_copy)
}

fn format_with_min_decimals(val: f64, dp: usize) -> String {
    let raw = format!("{val:.dp$}");
    let (sign, rest) = match raw.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", raw.as_str()),
    };
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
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

fn trim_f64(v: f64, max_dp: usize) -> String {
    let s = format!("{v:.max_dp$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// Evaluates currency conversions, currency arithmetic, splits, and currency-vs-unit errors.
pub fn evaluate_currency(raw: &str, rates: &CurrencyRateCache) -> Option<CalcResult> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Handle trailing operator preview like `$10 +` or `100 usd -`.
    let trimmed_no_op = trimmed.trim_end();
    if let Some(prefix) = strip_trailing_binary_op(trimmed_no_op)
        && let Some(mut res) = evaluate_currency_inner(prefix, rates)
    {
        res.expression = trimmed_no_op.to_string();
        return Some(res);
    }

    evaluate_currency_inner(trimmed, rates)
}

fn strip_trailing_binary_op(s: &str) -> Option<&str> {
    let last = s.chars().last()?;
    if matches!(last, '+' | '-' | '*' | '/' | '×' | '÷' | '−') {
        let before = s[..s.len() - last.len_utf8()].trim_end();
        if !before.is_empty() {
            return Some(before);
        }
    }
    None
}

fn evaluate_currency_inner(raw: &str, rates: &CurrencyRateCache) -> Option<CalcResult> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();

    // Worded prefixes: `convert 100 usd to eur`, `exchange rate for usd to eur`.
    let body = lower
        .strip_prefix("convert ")
        .or_else(|| lower.strip_prefix("exchange rate for "))
        .or_else(|| lower.strip_prefix("exchange rate "))
        .map(|rest| &trimmed[trimmed.len() - rest.len()..])
        .unwrap_or(trimmed);

    // Split amounts: `$120 split 4`, `split 120 usd between 4`, `120 usd / 4 people`.
    if let Some(res) = try_currency_split(body, rates) {
        return Some(res);
    }

    // Explicit conversion connector (`to`, `in`, `into`, `as`, `->`, `→`).
    if let Some((lhs, rhs)) = split_conversion_connector(body)
        && let Some(target_code) = resolve_currency_token(rhs)
    {
        if let Some((val, src_code, f_used, c_used)) = eval_currency_expr(lhs, rates) {
            let (out, used_f, used_c) = rates.convert(val, src_code, target_code)?;
            let need_f = f_used || used_f;
            let need_c = c_used || used_c;
            rates.ensure_fresh_async(need_f, need_c);
            let (src_disp, _) = format_currency_amount(val, src_code);
            let (dst_disp, dst_copy) = format_currency_amount(out, target_code);
            return Some(build_currency_result(
                src_disp,
                src_code,
                (dst_disp, dst_copy),
                target_code,
                rates,
                (need_f, need_c),
            ));
        }
        // Check unit -> currency mismatch (`10 gb to usd`).
        if let Some(cat) = units::detect_unit_category(lhs) {
            return Some(CalcResult {
                expression: trimmed.to_string(),
                source_badge: Some(cat.to_string()),
                target_badge: Some(currency_name(target_code).to_string()),
                payload: CalcPayload::Error(format!("Cannot convert {cat} to Currency.")),
                kind: CalcKind::Currency {
                    used_fiat: true,
                    used_crypto: false,
                },
                can_chain: false,
                freshness: None,
                live_tag: None,
            });
        }
    }

    // Explicit currency -> incompatible unit error (`1 usd to gb`).
    if let Some((lhs, rhs)) = split_conversion_connector(body)
        && let Some((_val, src_code, _, _)) = eval_currency_expr(lhs, rates)
        && resolve_currency_token(rhs).is_none()
        && let Some(cat) = units::unit_category_for_target(rhs)
    {
        return Some(CalcResult {
            expression: trimmed.to_string(),
            source_badge: Some(currency_name(src_code).to_string()),
            target_badge: Some(cat.to_string()),
            payload: CalcPayload::Error(format!("Cannot convert Currency to {cat}.")),
            kind: CalcKind::Currency {
                used_fiat: true,
                used_crypto: false,
            },
            can_chain: false,
            freshness: None,
            live_tag: None,
        });
    }

    // Connector-less pair after an amount: `100 usd eur`, `20 eur gbp`.
    if let Some(res) = try_connectorless_pair(body, rates) {
        return Some(res);
    }

    // Currency arithmetic without target conversion: `$10 + €5`, `100 usd + 18%`, `$2M / 4`.
    if let Some((val, src_code, f_used, c_used, had_op)) = eval_currency_expr_ext(body, rates) {
        if had_op {
            rates.ensure_fresh_async(f_used, c_used);
            let (dst_disp, dst_copy) = format_currency_amount(val, src_code);
            return Some(CalcResult {
                expression: body.trim().to_string(),
                source_badge: Some(currency_name(src_code).to_string()),
                target_badge: Some(src_code.to_string()),
                payload: CalcPayload::Value {
                    display: dst_disp,
                    copy_text: dst_copy,
                },
                kind: CalcKind::Currency {
                    used_fiat: f_used,
                    used_crypto: c_used,
                },
                can_chain: true,
                freshness: Some(rates.freshness_label(f_used, c_used)),
                live_tag: Some(CalcLiveTag::Currency),
            });
        }
        // Bare currency amount (`1usd`, `$50`, `1 btc`) -> auto-convert to local currency!
        // Avoid triggering on bare currency word alone without an amount (`"try"`, `"all"`, `"usd"`).
        if has_digit(body) {
            let target_code = default_target(src_code, rates.local_currency_code());
            let (out, used_f, used_c) = rates.convert(val, src_code, target_code)?;
            let need_f = f_used || used_f;
            let need_c = c_used || used_c;
            rates.ensure_fresh_async(need_f, need_c);
            let (src_disp, _) = format_currency_amount(val, src_code);
            let (dst_disp, dst_copy) = format_currency_amount(out, target_code);
            return Some(build_currency_result(
                src_disp,
                src_code,
                (dst_disp, dst_copy),
                target_code,
                rates,
                (need_f, need_c),
            ));
        }
    }

    // Bare currency-to-currency pair without amount: `usd eur` stays silent unless connector exists.
    None
}

fn build_currency_result(
    expr: String,
    src_code: &str,
    dst: (String, String),
    target_code: &str,
    rates: &CurrencyRateCache,
    used: (bool, bool),
) -> CalcResult {
    let (dst_disp, dst_copy) = dst;
    let (used_fiat, used_crypto) = used;
    CalcResult {
        expression: expr,
        source_badge: Some(currency_name(src_code).to_string()),
        target_badge: Some(currency_name(target_code).to_string()),
        payload: CalcPayload::Value {
            display: dst_disp,
            copy_text: dst_copy,
        },
        kind: CalcKind::Currency {
            used_fiat,
            used_crypto,
        },
        can_chain: true,
        freshness: Some(rates.freshness_label(used_fiat, used_crypto)),
        live_tag: Some(CalcLiveTag::Currency),
    }
}

fn try_currency_split(s: &str, rates: &CurrencyRateCache) -> Option<CalcResult> {
    let lower = s.to_ascii_lowercase();
    if let Some(idx) = lower.rfind(" split ") {
        let lhs = s[..idx].trim();
        let rhs = lower[idx + 7..].trim();
        let count_str = rhs
            .trim_end_matches(" ways")
            .trim_end_matches(" people")
            .trim_end_matches(" friends")
            .trim_start_matches("between ")
            .trim_start_matches("among ")
            .trim();
        if let Ok(n) = count_str.parse::<u32>()
            && (1..=10_000).contains(&n)
            && let Some((val, code, f_used, c_used)) = eval_currency_expr(lhs, rates)
        {
            let share = val / n as f64;
            rates.ensure_fresh_async(f_used, c_used);
            let (dst_disp, dst_copy) = format_currency_amount(share, code);
            return Some(CalcResult {
                expression: s.trim().to_string(),
                source_badge: Some(currency_name(code).to_string()),
                target_badge: Some("Per Person".to_string()),
                payload: CalcPayload::Value {
                    display: dst_disp,
                    copy_text: dst_copy,
                },
                kind: CalcKind::Currency {
                    used_fiat: f_used,
                    used_crypto: c_used,
                },
                can_chain: true,
                freshness: Some(rates.freshness_label(f_used, c_used)),
                live_tag: Some(CalcLiveTag::Currency),
            });
        }
    }
    None
}

fn try_connectorless_pair(s: &str, rates: &CurrencyRateCache) -> Option<CalcResult> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 2 {
        return None;
    }
    let last = *parts.last()?;
    // Guard against words like "all" or unit targets.
    if last.len() < 2 || !last.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let target_code = resolve_currency_token(last)?;
    let lhs = s[..s.len() - last.len()].trim();
    if !has_digit(lhs) {
        return None;
    }
    let (val, src_code, f_used, c_used) = eval_currency_expr(lhs, rates)?;
    if src_code == target_code {
        return None;
    }
    let (out, used_f, used_c) = rates.convert(val, src_code, target_code)?;
    let need_f = f_used || used_f;
    let need_c = c_used || used_c;
    rates.ensure_fresh_async(need_f, need_c);
    let (src_disp, _) = format_currency_amount(val, src_code);
    let (dst_disp, dst_copy) = format_currency_amount(out, target_code);
    Some(build_currency_result(
        src_disp,
        src_code,
        (dst_disp, dst_copy),
        target_code,
        rates,
        (need_f, need_c),
    ))
}

fn split_conversion_connector(s: &str) -> Option<(&str, &str)> {
    let lower = s.to_ascii_lowercase();
    for sep in [" into ", " to ", " in ", " as ", " -> ", " → "] {
        if let Some(idx) = lower.rfind(sep) {
            let lhs = s[..idx].trim();
            let rhs = s[idx + sep.len()..].trim();
            if !lhs.is_empty() && !rhs.is_empty() {
                return Some((lhs, rhs));
            }
        }
    }
    None
}

fn has_digit(s: &str) -> bool {
    s.bytes().any(|b| b.is_ascii_digit())
}

#[derive(Clone, Copy)]
struct CurVal {
    amount: f64,
    code: Option<&'static str>,
    is_pct: bool,
    fiat: bool,
    crypto: bool,
}

fn eval_currency_expr(s: &str, rates: &CurrencyRateCache) -> Option<(f64, &'static str, bool, bool)> {
    let (v, c, f, cr, _) = eval_currency_expr_ext(s, rates)?;
    Some((v, c, f, cr))
}

fn eval_currency_expr_ext(
    s: &str,
    rates: &CurrencyRateCache,
) -> Option<(f64, &'static str, bool, bool, bool)> {
    let tokens = tokenize_currency(s)?;
    if tokens.is_empty() {
        return None;
    }
    let has_cur = tokens.iter().any(|t| matches!(t, CurTok::Amount(_, Some(_)) | CurTok::Code(_)));
    if !has_cur {
        return None;
    }
    // Single bare currency code (`usd`) implies 1 unit only when used with a connector.
    if tokens.len() == 1
        && let CurTok::Code(code) = tokens[0]
    {
        let (_, f, c) = rates.usd_per_unit(code)?;
        return Some((1.0, code, f, c, false));
    }
    let had_op = tokens.iter().any(|t| matches!(t, CurTok::Op(_)));
    let mut p = CurParser {
        toks: &tokens,
        pos: 0,
        rates,
    };
    let val = p.parse_add()?;
    if p.pos != tokens.len() {
        return None;
    }
    let code = val.code?;
    if !val.amount.is_finite() {
        return None;
    }
    Some((val.amount, code, val.fiat, val.crypto, had_op))
}

#[derive(Clone, Copy, Debug)]
enum CurTok {
    Amount(f64, Option<&'static str>),
    Code(&'static str),
    Pct(f64),
    Op(char),
    LParen,
    RParen,
}

fn tokenize_currency(s: &str) -> Option<Vec<CurTok>> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '(' {
            out.push(CurTok::LParen);
            i += 1;
            continue;
        }
        if ch == ')' {
            out.push(CurTok::RParen);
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
            out.push(CurTok::Op(op));
            i += 1;
            continue;
        }
        // Check multi-char currency signs (`US$`, `CA$`, `AU$`, `NZ$`, `HK$`, `NT$`, `R$`, `S$`, `C$`, `A$`).
        if let Some((sign_code, consumed)) = match_currency_sign(&chars[i..]) {
            i += consumed;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if let Some((num, next_i, is_pct)) = parse_cur_number(&chars, i, true)
                && !is_pct
            {
                out.push(CurTok::Amount(num, Some(sign_code)));
                i = next_i;
                continue;
            }
            out.push(CurTok::Code(sign_code));
            continue;
        }
        // Number (with optional scale suffix, %, or attached currency code/sign).
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit())
        {
            let (mut num, mut next_i, is_pct) = parse_cur_number(&chars, i, false)?;
            if is_pct {
                out.push(CurTok::Pct(num));
                i = next_i;
                continue;
            }
            while next_i < chars.len() && chars[next_i].is_whitespace() {
                next_i += 1;
            }
            // Attached sign after number (`20€`).
            if next_i < chars.len()
                && let Some((sign_code, consumed)) = match_currency_sign(&chars[next_i..])
            {
                out.push(CurTok::Amount(num, Some(sign_code)));
                i = next_i + consumed;
                continue;
            }
            // Word suffix: scale word (`million`/`billion`/`thousand`) or currency code.
            let word_start = next_i;
            while next_i < chars.len() && chars[next_i].is_ascii_alphabetic() {
                next_i += 1;
            }
            if next_i > word_start {
                let word: String = chars[word_start..next_i].iter().collect();
                let wl = word.to_ascii_lowercase();
                if let Some(mult) = scale_word(&wl) {
                    num *= mult;
                    // Look for currency code after scale word (`10 million idr`).
                    let mut k = next_i;
                    while k < chars.len() && chars[k].is_whitespace() {
                        k += 1;
                    }
                    let cw_start = k;
                    while k < chars.len() && chars[k].is_ascii_alphabetic() {
                        k += 1;
                    }
                    if k > cw_start {
                        let cw: String = chars[cw_start..k].iter().collect();
                        if let Some(code) = resolve_currency_token(&cw) {
                            out.push(CurTok::Amount(num, Some(code)));
                            i = k;
                            continue;
                        }
                    }
                    out.push(CurTok::Amount(num, None));
                    i = next_i;
                    continue;
                }
                if let Some(code) = resolve_currency_token(&word) {
                    out.push(CurTok::Amount(num, Some(code)));
                    i = next_i;
                    continue;
                }
                // Check lone `k`/`m`/`b` right after number followed by currency (`10k usd`).
                if matches!(wl.as_str(), "k" | "m" | "b" | "bn" | "t" | "tn") {
                    let mult = match wl.as_str() {
                        "k" => 1e3,
                        "m" => 1e6,
                        "b" | "bn" => 1e9,
                        _ => 1e12,
                    };
                    let mut k = next_i;
                    while k < chars.len() && chars[k].is_whitespace() {
                        k += 1;
                    }
                    let cw_start = k;
                    while k < chars.len() && chars[k].is_ascii_alphabetic() {
                        k += 1;
                    }
                    if k > cw_start {
                        let cw: String = chars[cw_start..k].iter().collect();
                        if let Some(code) = resolve_currency_token(&cw) {
                            out.push(CurTok::Amount(num * mult, Some(code)));
                            i = k;
                            continue;
                        }
                    }
                }
                return None;
            }
            out.push(CurTok::Amount(num, None));
            i = next_i;
            continue;
        }
        // Alphabetic word (`usd 100`, `eur`, `dollars`).
        if ch.is_ascii_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if word.eq_ignore_ascii_case("x") && !out.is_empty() {
                out.push(CurTok::Op('*'));
                continue;
            }
            let code = resolve_currency_token(&word)?;
            let mut k = i;
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            if k < chars.len() && chars[k].is_ascii_digit()
                && let Some((num, next_i, false)) = parse_cur_number(&chars, k, true)
            {
                out.push(CurTok::Amount(num, Some(code)));
                i = next_i;
                continue;
            }
            out.push(CurTok::Code(code));
            continue;
        }
        return None;
    }
    Some(out)
}

fn match_currency_sign(slice: &[char]) -> Option<(&'static str, usize)> {
    let s3: String = slice.iter().take(3).collect();
    for (pat, code) in [
        ("US$", "USD"),
        ("CA$", "CAD"),
        ("AU$", "AUD"),
        ("NZ$", "NZD"),
        ("HK$", "HKD"),
        ("NT$", "TWD"),
    ] {
        if s3.eq_ignore_ascii_case(pat) {
            return Some((code, pat.chars().count()));
        }
    }
    let s2: String = slice.iter().take(2).collect();
    for (pat, code) in [
        ("C$", "CAD"),
        ("A$", "AUD"),
        ("S$", "SGD"),
        ("R$", "BRL"),
    ] {
        if s2.eq_ignore_ascii_case(pat) {
            return Some((code, 2));
        }
    }
    let first = *slice.first()?;
    let mut buf = [0u8; 4];
    let code = resolve_sign(first.encode_utf8(&mut buf))?;
    Some((code, 1))
}

fn parse_cur_number(chars: &[char], start: usize, allow_money_suffix: bool) -> Option<(f64, usize, bool)> {
    let mut i = start;
    let mut seen_dot = false;
    let mut seen_digit = false;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            seen_digit = true;
            i += 1;
        } else if c == ',' && seen_digit && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
            i += 1;
        } else if c == '.' && !seen_dot {
            seen_dot = true;
            i += 1;
        } else {
            break;
        }
    }
    if !seen_digit {
        return None;
    }
    let raw: String = chars[start..i].iter().collect();
    let mut val: f64 = strip_commas(&raw).parse().ok()?;
    if !val.is_finite() {
        return None;
    }
    if i < chars.len() && chars[i] == '%' {
        return Some((val, i + 1, true));
    }
    if allow_money_suffix && i < chars.len() && chars[i].is_ascii_alphabetic() {
        let s_start = i;
        while i < chars.len() && chars[i].is_ascii_alphabetic() {
            i += 1;
        }
        let suf: String = chars[s_start..i].iter().collect();
        match suf.to_ascii_lowercase().as_str() {
            "k" => val *= 1e3,
            "m" => val *= 1e6,
            "b" | "bn" => val *= 1e9,
            "t" | "tn" => val *= 1e12,
            _ => {
                if let Some(mult) = scale_word(&suf.to_ascii_lowercase()) {
                    val *= mult;
                } else {
                    i = s_start;
                }
            }
        }
    }
    Some((val, i, false))
}

fn scale_word(w: &str) -> Option<f64> {
    match w {
        "thousand" => Some(1e3),
        "million" => Some(1e6),
        "billion" => Some(1e9),
        "trillion" => Some(1e12),
        _ => None,
    }
}

struct CurParser<'a> {
    toks: &'a [CurTok],
    pos: usize,
    rates: &'a CurrencyRateCache,
}

impl<'a> CurParser<'a> {
    fn parse_add(&mut self) -> Option<CurVal> {
        let mut lhs = self.parse_mul()?;
        while self.pos < self.toks.len() {
            let op = match self.toks[self.pos] {
                CurTok::Op(c @ ('+' | '-')) => c,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_mul()?;
            lhs = self.combine_add(lhs, rhs, op)?;
        }
        Some(lhs)
    }

    fn combine_add(&self, l: CurVal, r: CurVal, op: char) -> Option<CurVal> {
        let sign = if op == '+' { 1.0 } else { -1.0 };
        if r.is_pct {
            return Some(CurVal {
                amount: l.amount * (1.0 + sign * r.amount / 100.0),
                ..l
            });
        }
        match (l.code, r.code) {
            (Some(lc), Some(rc)) => {
                if lc == rc {
                    Some(CurVal {
                        amount: l.amount + sign * r.amount,
                        code: Some(rc),
                        is_pct: false,
                        fiat: l.fiat || r.fiat,
                        crypto: l.crypto || r.crypto,
                    })
                } else {
                    let (conv, uf, uc) = self.rates.convert(l.amount, lc, rc)?;
                    Some(CurVal {
                        amount: conv + sign * r.amount,
                        code: Some(rc),
                        is_pct: false,
                        fiat: l.fiat || r.fiat || uf,
                        crypto: l.crypto || r.crypto || uc,
                    })
                }
            }
            (Some(_), None) => Some(CurVal {
                amount: l.amount + sign * r.amount,
                ..l
            }),
            (None, Some(_)) => Some(CurVal {
                amount: l.amount + sign * r.amount,
                ..r
            }),
            (None, None) => Some(CurVal {
                amount: l.amount + sign * r.amount,
                code: None,
                is_pct: false,
                fiat: false,
                crypto: false,
            }),
        }
    }

    fn parse_mul(&mut self) -> Option<CurVal> {
        let mut lhs = self.parse_unary()?;
        while self.pos < self.toks.len() {
            let op = match self.toks[self.pos] {
                CurTok::Op(c @ ('*' | '/')) => c,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_unary()?;
            lhs = match op {
                '*' => {
                    let rf = if rhs.is_pct { rhs.amount / 100.0 } else { rhs.amount };
                    let lf = if lhs.is_pct { lhs.amount / 100.0 } else { lhs.amount };
                    match (lhs.code, rhs.code) {
                        (Some(_), None) => CurVal { amount: lf * rf, ..lhs },
                        (None, Some(_)) => CurVal { amount: lf * rf, ..rhs },
                        (None, None) => CurVal {
                            amount: lf * rf,
                            code: None,
                            is_pct: false,
                            fiat: false,
                            crypto: false,
                        },
                        _ => return None,
                    }
                }
                '/' => {
                    let rf = if rhs.is_pct { rhs.amount / 100.0 } else { rhs.amount };
                    if rf == 0.0 {
                        return None;
                    }
                    match (lhs.code, rhs.code) {
                        (Some(_), None) => CurVal { amount: lhs.amount / rf, ..lhs },
                        (Some(lc), Some(rc)) => {
                            let (conv, _, _) = self.rates.convert(lhs.amount, lc, rc)?;
                            CurVal {
                                amount: conv / rf,
                                code: None,
                                is_pct: false,
                                fiat: false,
                                crypto: false,
                            }
                        }
                        (None, None) => CurVal {
                            amount: lhs.amount / rf,
                            code: None,
                            is_pct: false,
                            fiat: false,
                            crypto: false,
                        },
                        _ => return None,
                    }
                }
                _ => return None,
            };
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<CurVal> {
        if let Some(CurTok::Op('-')) = self.toks.get(self.pos) {
            self.pos += 1;
            let mut v = self.parse_unary()?;
            v.amount = -v.amount;
            return Some(v);
        }
        if let Some(CurTok::Op('+')) = self.toks.get(self.pos) {
            self.pos += 1;
            return self.parse_unary();
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Option<CurVal> {
        let tok = *self.toks.get(self.pos)?;
        self.pos += 1;
        match tok {
            CurTok::Amount(amount, code) => {
                let (fiat, crypto) = if let Some(c) = code {
                    let (_, f, cr) = self.rates.usd_per_unit(c)?;
                    (f, cr)
                } else {
                    (false, false)
                };
                Some(CurVal {
                    amount,
                    code,
                    is_pct: false,
                    fiat,
                    crypto,
                })
            }
            CurTok::Code(code) => {
                let (_, fiat, crypto) = self.rates.usd_per_unit(code)?;
                Some(CurVal {
                    amount: 1.0,
                    code: Some(code),
                    is_pct: false,
                    fiat,
                    crypto,
                })
            }
            CurTok::Pct(p) => Some(CurVal {
                amount: p,
                code: None,
                is_pct: true,
                fiat: false,
                crypto: false,
            }),
            CurTok::LParen => {
                let inner = self.parse_add()?;
                if !matches!(self.toks.get(self.pos), Some(CurTok::RParen)) {
                    return None;
                }
                self.pos += 1;
                Some(inner)
            }
            _ => None,
        }
    }
}

// (ISO code, display name, offline fallback units per 1 USD)
const FIAT_TABLE: &[(&str, &str, f64)] = &[
    ("USD", "US Dollar", 1.0),
    ("EUR", "Euro", 0.92),
    ("GBP", "British Pound", 0.79),
    ("INR", "Indian Rupee", 84.5),
    ("JPY", "Japanese Yen", 154.0),
    ("CNY", "Chinese Yuan", 7.25),
    ("CAD", "Canadian Dollar", 1.39),
    ("AUD", "Australian Dollar", 1.54),
    ("CHF", "Swiss Franc", 0.88),
    ("HKD", "Hong Kong Dollar", 7.78),
    ("SGD", "Singapore Dollar", 1.34),
    ("SEK", "Swedish Krona", 10.6),
    ("NOK", "Norwegian Krone", 10.9),
    ("DKK", "Danish Krone", 6.86),
    ("NZD", "New Zealand Dollar", 1.69),
    ("KRW", "South Korean Won", 1390.0),
    ("MXN", "Mexican Peso", 20.1),
    ("BRL", "Brazilian Real", 5.8),
    ("ZAR", "South African Rand", 18.1),
    ("RUB", "Russian Ruble", 98.0),
    ("TRY", "Turkish Lira", 34.5),
    ("PLN", "Polish Zloty", 4.05),
    ("THB", "Thai Baht", 34.5),
    ("IDR", "Indonesian Rupiah", 15800.0),
    ("MYR", "Malaysian Ringgit", 4.45),
    ("PHP", "Philippine Peso", 58.5),
    ("VND", "Vietnamese Dong", 25400.0),
    ("BDT", "Bangladeshi Taka", 119.5),
    ("PKR", "Pakistani Rupee", 278.0),
    ("LKR", "Sri Lankan Rupee", 293.0),
    ("NPR", "Nepalese Rupee", 135.2),
    ("AED", "UAE Dirham", 3.6725),
    ("SAR", "Saudi Riyal", 3.75),
    ("QAR", "Qatari Riyal", 3.64),
    ("KWD", "Kuwaiti Dinar", 0.307),
    ("BHD", "Bahraini Dinar", 0.376),
    ("OMR", "Omani Rial", 0.385),
    ("JOD", "Jordanian Dinar", 0.709),
    ("ILS", "Israeli New Shekel", 3.72),
    ("EGP", "Egyptian Pound", 49.5),
    ("NGN", "Nigerian Naira", 1650.0),
    ("KES", "Kenyan Shilling", 129.0),
    ("ARS", "Argentine Peso", 1000.0),
    ("CLP", "Chilean Peso", 970.0),
    ("COP", "Colombian Peso", 4380.0),
    ("PEN", "Peruvian Sol", 3.77),
    ("TWD", "New Taiwan Dollar", 32.4),
    ("CZK", "Czech Koruna", 23.4),
    ("HUF", "Hungarian Forint", 382.0),
    ("RON", "Romanian Leu", 4.58),
    ("UAH", "Ukrainian Hryvnia", 41.3),
    ("ISK", "Icelandic Krona", 137.0),
    ("BGN", "Bulgarian Lev", 1.80),
    ("RSD", "Serbian Dinar", 108.0),
    ("BAM", "Bosnian Mark", 1.80),
    ("MKD", "Macedonian Denar", 56.6),
    ("ALL", "Albanian Lek", 90.5),
    ("MDL", "Moldovan Leu", 18.0),
    ("GEL", "Georgian Lari", 2.74),
    ("AMD", "Armenian Dram", 390.0),
    ("AZN", "Azerbaijani Manat", 1.70),
    ("KZT", "Kazakhstani Tenge", 495.0),
    ("UZS", "Uzbekistani Som", 12800.0),
    ("MMK", "Myanmar Kyat", 2100.0),
    ("KHR", "Cambodian Riel", 4050.0),
    ("LAK", "Lao Kip", 21900.0),
    ("MNT", "Mongolian Tugrik", 3410.0),
    ("MOP", "Macanese Pataca", 8.01),
    ("BND", "Brunei Dollar", 1.34),
    ("FJD", "Fijian Dollar", 2.26),
    ("PGK", "Papua New Guinean Kina", 4.0),
    ("MUR", "Mauritian Rupee", 46.5),
    ("SCR", "Seychellois Rupee", 14.0),
    ("MAD", "Moroccan Dirham", 9.9),
    ("TND", "Tunisian Dinar", 3.12),
    ("DZD", "Algerian Dinar", 133.5),
    ("GHS", "Ghanaian Cedi", 15.8),
    ("UGX", "Ugandan Shilling", 3680.0),
    ("TZS", "Tanzanian Shilling", 2680.0),
    ("ETB", "Ethiopian Birr", 122.0),
    ("XOF", "West African CFA Franc", 603.0),
    ("XAF", "Central African CFA Franc", 603.0),
    ("BWP", "Botswana Pula", 13.5),
    ("NAD", "Namibian Dollar", 18.1),
    ("ZMW", "Zambian Kwacha", 27.0),
    ("JMD", "Jamaican Dollar", 158.0),
    ("TTD", "Trinidad & Tobago Dollar", 6.78),
    ("DOP", "Dominican Peso", 60.2),
    ("GTQ", "Guatemalan Quetzal", 7.72),
    ("HNL", "Honduran Lempira", 25.1),
    ("NIO", "Nicaraguan Cordoba", 36.8),
    ("CRC", "Costa Rican Colon", 510.0),
    ("PAB", "Panamanian Balboa", 1.0),
    ("UYU", "Uruguayan Peso", 42.5),
    ("PYG", "Paraguayan Guarani", 7800.0),
    ("BOB", "Bolivian Boliviano", 6.91),
    ("LBP", "Lebanese Pound", 89500.0),
    ("IQD", "Iraqi Dinar", 1310.0),
    ("IRR", "Iranian Rial", 42000.0),
    ("AFN", "Afghan Afghani", 68.0),
    ("KGS", "Kyrgyzstani Som", 86.0),
    ("TJS", "Tajikistani Somoni", 10.65),
    ("TMT", "Turkmenistani Manat", 3.5),
    ("XDR", "IMF Special Drawing Right", 0.76),
    ("XAU", "Gold Ounce", 0.00037),
    ("XAG", "Silver Ounce", 0.032),
];

// (ticker, display name, CoinGecko id, offline fallback USD price)
const CRYPTO_TABLE: &[(&str, &str, &str, f64)] = &[
    ("BTC", "Bitcoin", "bitcoin", 95_000.0),
    ("ETH", "Ethereum", "ethereum", 3_300.0),
    ("SOL", "Solana", "solana", 210.0),
    ("BNB", "BNB", "binancecoin", 650.0),
    ("XRP", "XRP", "ripple", 2.40),
    ("ADA", "Cardano", "cardano", 0.95),
    ("DOGE", "Dogecoin", "dogecoin", 0.35),
    ("DOT", "Polkadot", "polkadot", 7.50),
    ("AVAX", "Avalanche", "avalanche-2", 40.0),
    ("POL", "Polygon", "polygon-ecosystem-token", 0.55),
    ("LINK", "Chainlink", "chainlink", 22.0),
    ("LTC", "Litecoin", "litecoin", 105.0),
    ("UNI", "Uniswap", "uniswap", 12.0),
    ("TON", "Toncoin", "the-open-network", 5.50),
    ("TRX", "TRON", "tron", 0.25),
    ("USDT", "Tether", "tether", 1.0),
    ("USDC", "USD Coin", "usd-coin", 1.0),
    ("XMR", "Monero", "monero", 195.0),
    ("XLM", "Stellar", "stellar", 0.42),
    ("ATOM", "Cosmos", "cosmos", 7.0),
    ("NEAR", "NEAR", "near", 6.0),
    ("APT", "Aptos", "aptos", 11.0),
    ("SUI", "Sui", "sui", 4.0),
    ("SHIB", "Shiba Inu", "shiba-inu", 0.000025),
    ("XNO", "Nano", "nano", 0.20),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crypto_table_ids_are_all_requested() {
        let ids = CRYPTO_URL_PRIMARY
            .split_once("ids=")
            .and_then(|(_, rest)| rest.split_once('&'))
            .map(|(ids, _)| ids.split(',').collect::<Vec<_>>())
            .unwrap_or_default();
        for &(code, _, gecko_id, _) in CRYPTO_TABLE {
            assert!(
                ids.contains(&gecko_id),
                "{code} ({gecko_id}) missing from CRYPTO_URL_PRIMARY"
            );
        }
    }

    #[test]
    fn resolves_nano_by_ticker_and_name() {
        assert_eq!(resolve_currency_token("xno"), Some("XNO"));
        assert_eq!(resolve_currency_token("XNO"), Some("XNO"));
        assert_eq!(resolve_currency_token("nano"), Some("XNO"));
        assert_eq!(resolve_currency_token("xmr"), Some("XMR"));
    }
}
