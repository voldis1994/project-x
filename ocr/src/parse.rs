use once_cell::sync::Lazy;
use regex::Regex;

static NUM_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)([+-]?(?:\d{1,3}(?:[ ,]\d{3})+|\d+)(?:[.,]\d+)?)").unwrap());

/// Parse a numeric token from OCR text. Returns None when no reliable number exists.
pub fn parse_number(text: &str) -> Option<f64> {
    let cleaned = text.replace('\u{00a0}', " ").trim().to_string();
    if cleaned.is_empty() {
        return None;
    }
    // Prefer the longest numeric candidate (prices like 21450.5 over tiny fragments).
    let mut best: Option<String> = None;
    for caps in NUM_RE.captures_iter(&cleaned) {
        let raw = caps.get(1)?.as_str().to_string();
        if best.as_ref().map(|b| raw.len() > b.len()).unwrap_or(true) {
            best = Some(raw);
        }
    }
    normalize_number(&best?)
}

pub fn parse_signed_number(text: &str) -> Option<f64> {
    parse_number(text)
}

fn normalize_number(raw: &str) -> Option<f64> {
    let mut s = raw.replace([' ', ','], "");
    // European style 10.025,50 -> 10025.50
    if let Some(idx) = s.rfind(',') {
        if s.find('.').is_some() {
            s = s.replace('.', "");
            s.replace_range(idx..=idx, ".");
        } else {
            s = s.replace(',', ".");
        }
    }
    // Handle multiple dots as thousand separators: 21.450.5 unlikely; 21.450,5 handled above.
    if s.matches('.').count() > 1 {
        let parts: Vec<&str> = s.split('.').collect();
        if let Some(last) = parts.last() {
            if last.len() <= 2 {
                let head = &parts[..parts.len() - 1].join("");
                s = format!("{head}.{last}");
            } else {
                s = parts.join("");
            }
        }
    }
    s.parse().ok()
}

pub fn detect_instrument(text: &str) -> Option<String> {
    let upper = text.to_uppercase();
    for candidate in ["US100", "US 100", "NAS100", "USTEC", "NDX"] {
        if upper.contains(candidate) {
            return Some("US100".to_string());
        }
    }
    None
}

pub fn detect_timeframe_seconds(text: &str) -> Option<u32> {
    let t = text.to_lowercase().replace(' ', "");
    if t.contains("5s") || t.contains("5sec") || t == "5" {
        return Some(5);
    }
    if let Some(stripped) = t.strip_suffix('s') {
        if let Ok(v) = stripped.parse::<u32>() {
            return Some(v);
        }
    }
    if let Some(stripped) = t.strip_suffix('m') {
        if let Ok(v) = stripped.parse::<u32>() {
            return Some(v.saturating_mul(60));
        }
    }
    None
}

pub fn detect_account_mode(text: &str) -> Option<&'static str> {
    let u = text.to_uppercase();
    if u.contains("DEMO") {
        Some("demo")
    } else if u.contains("LIVE") || u.contains("REAL") {
        Some("live")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_price_formats() {
        assert_eq!(parse_number("21450.5"), Some(21450.5));
        assert_eq!(parse_number("PNL +25.50"), Some(25.50));
        assert_eq!(parse_number("BAL 10000.00"), Some(10000.0));
        assert_eq!(parse_number(""), None);
        assert_eq!(detect_instrument("chart US100 5s"), Some("US100".into()));
        assert_eq!(detect_timeframe_seconds("5s"), Some(5));
    }
}
