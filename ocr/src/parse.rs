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

/// Normalize OCR noise common on Capital.com headers (O/0, spaces, hyphens).
fn normalize_instrument_ocr(text: &str) -> String {
    let mut s = text.to_uppercase();
    s = s.replace('\u{00a0}', " ");
    // Common Tesseract confusions near US100.
    s = s.replace('O', "0").replace('О', "0"); // Latin O / Cyrillic O
    s = s.replace('|', "1").replace('I', "1").replace('L', "1");
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Detect US100 (Nasdaq-100 CFD) under Capital.com naming variants.
/// Returns canonical `"US100"` when matched — never invents other instruments.
pub fn detect_instrument(text: &str) -> Option<String> {
    let upper = text.to_uppercase();
    let norm = normalize_instrument_ocr(text);

    // Direct / alias tokens (Capital.com often shows "US100", "US Tech 100", "NAS100").
    let needles = [
        "US100",
        "US 100",
        "US1 00",
        "U S100",
        "NAS100",
        "NAS 100",
        "USTEC",
        "US TEC",
        "US TECH 100",
        "USTECH100",
        "US TECH100",
        "NASDAQ 100",
        "NASDAQ100",
        "NASDAQ-100",
        "NDX",
        "US100 CASH",
        "US 100 CASH",
        "TECH 100",
    ];
    for candidate in needles {
        let c = candidate.replace('-', " ");
        if upper.contains(candidate)
            || upper.replace('-', " ").contains(&c)
            || norm.contains(&c.replace(' ', ""))
            || norm.contains(&c)
        {
            return Some("US100".to_string());
        }
    }

    // Fuzzy: US + 100 nearby after OCR normalization (e.g. "US1OO" → "US100").
    if norm.contains("US100") || norm.contains("US 100") {
        return Some("US100".to_string());
    }
    if let Some(idx) = norm.find("US") {
        let tail = &norm[idx..];
        if tail.contains("100") && tail.len() <= 24 {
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
        assert_eq!(detect_instrument("US Tech 100"), Some("US100".into()));
        assert_eq!(detect_instrument("NASDAQ-100 Cash"), Some("US100".into()));
        assert_eq!(detect_instrument("US1OO"), Some("US100".into())); // OCR O→0
        assert_eq!(detect_instrument("EURUSD"), None);
        assert_eq!(detect_timeframe_seconds("5s"), Some(5));
    }
}
