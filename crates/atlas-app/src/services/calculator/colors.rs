//! Color parsing and conversion (`HEX`, `RGB`, `HSL`, `OKLCH`) for Root Search Calculator.

use super::{CalcKind, CalcPayload, CalcResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorFmt {
    Hex,
    Rgb,
    Hsl,
    Oklch,
}

impl ColorFmt {
    fn from_target(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "hex" | "hexa" | "hexadecimal" => Some(Self::Hex),
            "rgb" | "rgba" => Some(Self::Rgb),
            "hsl" | "hsla" => Some(Self::Hsl),
            "oklch" => Some(Self::Oklch),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsl => "HSL",
            Self::Oklch => "OKLCH",
        }
    }
}

pub fn evaluate_color(raw: &str) -> Option<CalcResult> {
    let trimmed = raw.trim();
    if trimmed.len() < 4 || trimmed.len() > 80 {
        return None;
    }

    // Check explicit conversion: `<color> to/in/as/-> <fmt>`
    let lower = trimmed.to_ascii_lowercase();
    for sep in [" to ", " in ", " as ", " -> ", " → "] {
        if let Some(idx) = lower.rfind(sep) {
            let lhs = trimmed[..idx].trim();
            let rhs = trimmed[idx + sep.len()..].trim();
            if let Some(target_fmt) = ColorFmt::from_target(rhs)
                && let Some((rgba, src_fmt)) = parse_color(lhs)
            {
                let src_text = format_color(rgba, src_fmt);
                let dst_text = format_color(rgba, target_fmt);
                return Some(build_color_result(
                    src_text,
                    src_fmt.label(),
                    dst_text,
                    target_fmt.label(),
                    rgba,
                    false,
                ));
            }
        }
    }

    // Standalone color literal -> Tinycast/Raycast color swatch card
    let (rgba, src_fmt) = parse_color(trimmed)?;
    let primary_text = format_color(rgba, src_fmt);
    let secondary_fmt = match src_fmt {
        ColorFmt::Hex => ColorFmt::Rgb,
        ColorFmt::Rgb => ColorFmt::Hex,
        ColorFmt::Hsl => ColorFmt::Hex,
        ColorFmt::Oklch => ColorFmt::Hex,
    };
    let secondary_text = format_color(rgba, secondary_fmt);
    Some(build_color_result(
        primary_text.clone(),
        src_fmt.label(),
        secondary_text,
        secondary_fmt.label(),
        rgba,
        true,
    ))
}

fn build_color_result(
    expr: String,
    src_badge: &str,
    answer: String,
    dst_badge: &str,
    rgba: [u8; 4],
    swatch_card: bool,
) -> CalcResult {
    let formats = vec![
        ("HEX".into(), format_color(rgba, ColorFmt::Hex)),
        ("RGB".into(), format_color(rgba, ColorFmt::Rgb)),
        ("HSL".into(), format_color(rgba, ColorFmt::Hsl)),
        ("OKLCH".into(), format_color(rgba, ColorFmt::Oklch)),
    ];
    let copy_text = if swatch_card { expr.clone() } else { answer.clone() };
    CalcResult {
        expression: expr,
        source_badge: Some(src_badge.into()),
        target_badge: Some(dst_badge.into()),
        payload: CalcPayload::Value {
            display: answer,
            copy_text,
        },
        kind: CalcKind::Color {
            rgba,
            swatch_card,
            formats,
        },
        can_chain: false,
        freshness: None,
        live_tag: None,
    }
}

fn parse_color(s: &str) -> Option<([u8; 4], ColorFmt)> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix('#') {
        let bytes = hex.as_bytes();
        if !bytes.iter().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let rgba = match bytes.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                [r, g, b, 255]
            }
            4 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
                [r, g, b, a]
            }
            6 => [
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
                255,
            ],
            8 => [
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
                u8::from_str_radix(&hex[6..8], 16).ok()?,
            ],
            _ => return None,
        };
        return Some((rgba, ColorFmt::Hex));
    }

    let lower = t.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts = split_color_args(inner);
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let r = parse_channel_255(parts[0])?;
        let g = parse_channel_255(parts[1])?;
        let b = parse_channel_255(parts[2])?;
        let a = if parts.len() == 4 {
            parse_alpha(parts[3])?
        } else {
            255
        };
        return Some(([r, g, b, a], ColorFmt::Rgb));
    }

    if let Some(inner) = lower
        .strip_prefix("hsla(")
        .or_else(|| lower.strip_prefix("hsl("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts = split_color_args(inner);
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let h: f64 = parts[0].trim_end_matches("deg").parse().ok()?;
        let s: f64 = parts[1].trim_end_matches('%').parse().ok()?;
        let l: f64 = parts[2].trim_end_matches('%').parse().ok()?;
        if !(0.0..=100.0).contains(&s) || !(0.0..=100.0).contains(&l) {
            return None;
        }
        let a = if parts.len() == 4 {
            parse_alpha(parts[3])?
        } else {
            255
        };
        let (r, g, b) = hsl_to_rgb(h, s / 100.0, l / 100.0);
        return Some(([r, g, b, a], ColorFmt::Hsl));
    }

    if let Some(inner) = lower
        .strip_prefix("oklch(")
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts = split_color_args(inner);
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let l_raw = parts[0];
        let l = if let Some(p) = l_raw.strip_suffix('%') {
            p.parse::<f64>().ok()? / 100.0
        } else {
            l_raw.parse::<f64>().ok()?
        };
        let c: f64 = parts[1].parse().ok()?;
        let h: f64 = parts[2].trim_end_matches("deg").parse().ok()?;
        let a = if parts.len() == 4 {
            parse_alpha(parts[3])?
        } else {
            255
        };
        let (r, g, b) = oklch_to_rgb(l, c, h);
        return Some(([r, g, b, a], ColorFmt::Oklch));
    }

    None
}

fn split_color_args(inner: &str) -> Vec<&str> {
    if inner.contains(',') {
        inner
            .split(',')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect()
    } else {
        inner
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect()
    }
}

fn parse_channel_255(s: &str) -> Option<u8> {
    if let Some(pct) = s.strip_suffix('%') {
        let v: f64 = pct.parse().ok()?;
        if !(0.0..=100.0).contains(&v) {
            return None;
        }
        return Some((v * 2.55).round().clamp(0.0, 255.0) as u8);
    }
    let v: f64 = s.parse().ok()?;
    if !(0.0..=255.0).contains(&v) {
        return None;
    }
    Some(v.round() as u8)
}

fn parse_alpha(s: &str) -> Option<u8> {
    if let Some(pct) = s.strip_suffix('%') {
        let v: f64 = pct.parse().ok()?;
        if !(0.0..=100.0).contains(&v) {
            return None;
        }
        return Some((v * 2.55).round().clamp(0.0, 255.0) as u8);
    }
    let v: f64 = s.parse().ok()?;
    if !(0.0..=1.0).contains(&v) {
        return None;
    }
    Some((v * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn format_color(rgba: [u8; 4], fmt: ColorFmt) -> String {
    let [r, g, b, a] = rgba;
    match fmt {
        ColorFmt::Hex => {
            if a == 255 {
                format!("#{r:02X}{g:02X}{b:02X}")
            } else {
                format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
            }
        }
        ColorFmt::Rgb => {
            if a == 255 {
                format!("rgb({r}, {g}, {b})")
            } else {
                format!("rgba({r}, {g}, {b}, {:.2})", a as f64 / 255.0)
            }
        }
        ColorFmt::Hsl => {
            let (h, s, l) = rgb_to_hsl(r, g, b);
            if a == 255 {
                format!("hsl({h:.0}, {s:.0}%, {l:.0}%)")
            } else {
                format!("hsla({h:.0}, {s:.0}%, {l:.0}%, {:.2})", a as f64 / 255.0)
            }
        }
        ColorFmt::Oklch => {
            let (l, c, h) = rgb_to_oklch(r, g, b);
            if a == 255 {
                format!("oklch({:.1}% {:.3} {:.1})", l * 100.0, c, h)
            } else {
                format!(
                    "oklch({:.1}% {:.3} {:.1} / {:.2})",
                    l * 100.0,
                    c,
                    h,
                    a as f64 / 255.0
                )
            }
        }
    }
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    if (max - min).abs() < 1e-9 {
        return (0.0, 0.0, l * 100.0);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - rf).abs() < 1e-9 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-9 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h *= 60.0;
    (h, s * 100.0, l * 100.0)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r, g, b) = match h as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn srgb_to_linear(u: f64) -> f64 {
    if u <= 0.04045 {
        u / 12.92
    } else {
        ((u + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    if u <= 0.0031308 {
        u * 12.92
    } else {
        1.055 * u.powf(1.0 / 2.4) - 0.055
    }
}

fn rgb_to_oklch(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let rl = srgb_to_linear(r as f64 / 255.0);
    let gl = srgb_to_linear(g as f64 / 255.0);
    let bl = srgb_to_linear(b as f64 / 255.0);
    let l = (0.4122214708 * rl + 0.5363325363 * gl + 0.0514459929 * bl).cbrt();
    let m = (0.2119034982 * rl + 0.6806995451 * gl + 0.1073969566 * bl).cbrt();
    let s = (0.0883024619 * rl + 0.2817188376 * gl + 0.6299787005 * bl).cbrt();
    let ok_l = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let ok_a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let ok_b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    let c = (ok_a * ok_a + ok_b * ok_b).sqrt();
    let mut h = ok_b.atan2(ok_a).to_degrees();
    if h < 0.0 {
        h += 360.0;
    }
    (ok_l.clamp(0.0, 1.0), c, if c < 1e-5 { 0.0 } else { h })
}

fn oklch_to_rgb(ok_l: f64, c: f64, h_deg: f64) -> (u8, u8, u8) {
    let h = h_deg.to_radians();
    let ok_a = c * h.cos();
    let ok_b = c * h.sin();
    let l_ = ok_l + 0.3963377774 * ok_a + 0.2158037573 * ok_b;
    let m_ = ok_l - 0.1055613458 * ok_a - 0.0638541728 * ok_b;
    let s_ = ok_l - 0.0894841775 * ok_a - 1.2914855480 * ok_b;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    let rl = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
    let gl = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
    let bl = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;
    (
        (linear_to_srgb(rl) * 255.0).round().clamp(0.0, 255.0) as u8,
        (linear_to_srgb(gl) * 255.0).round().clamp(0.0, 255.0) as u8,
        (linear_to_srgb(bl) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}
