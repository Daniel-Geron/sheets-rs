//! Google Sheets number format patterns, applied locally so a format change shows at once
//! (Google's own formatted value replaces it when the edit is saved).

/// Days from 1899-12-30 (Sheets' day 0) to a (year, month, day).
fn civil(days: i64) -> (i64, u32, u32) {
    // days since 1970-01-01, then Howard Hinnant's algorithm
    let z = days - 25569 + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Saturday", "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday"];

/// The pattern Google uses for a type when none is given (en-US).
pub fn default_pattern(kind: &str) -> &'static str {
    match kind {
        "CURRENCY" => "\"$\"#,##0.00",
        "PERCENT" => "0.00%",
        "SCIENTIFIC" => "0.00E+00",
        "DATE" => "M/d/yyyy",
        "TIME" => "h:mm:ss am/pm",
        "DATE_TIME" => "M/d/yyyy H:mm:ss",
        "NUMBER" => "#,##0.00",
        _ => "",
    }
}

/// `n` shown with numberFormat `kind` + `pattern`. None for TEXT or a pattern it can't do.
pub fn format(n: f64, kind: &str, pattern: &str) -> Option<String> {
    if kind == "TEXT" {
        return None;
    }
    let pattern = if pattern.is_empty() { default_pattern(kind) } else { pattern };
    if pattern.is_empty() {
        return Some(general(n));
    }
    // sections: positive; negative; zero; text
    let secs = split_sections(pattern);
    let (sec, n, neg_sign) = match secs.len() {
        1 => (secs[0].as_str(), n, n < 0.0),
        2 => if n < 0.0 { (secs[1].as_str(), -n, false) } else { (secs[0].as_str(), n, false) },
        _ => if n < 0.0 { (secs[1].as_str(), -n, false) } else if n == 0.0 { (secs[2].as_str(), n, false) } else { (secs[0].as_str(), n, false) },
    };
    let toks = tokenize(sec);
    let is_date = toks.iter().any(|t| matches!(t, Tok::Date(_)));
    if is_date {
        return Some(date(n, &toks));
    }
    Some(number(n, &toks, neg_sign))
}

/// Automatic: up to 10 significant digits, no separators (like Google's default).
pub fn general(n: f64) -> String {
    if n == n.trunc() && n.abs() < 1e15 {
        return format!("{}", n as i64);
    }
    if n.abs() >= 1e15 || (n != 0.0 && n.abs() < 1e-9) {
        return format!("{n:.2E}").replace("E", "E+").replace("E+-", "E-");
    }
    let s = format!("{:.*}", 10usize.saturating_sub(n.abs().log10().floor().max(0.0) as usize + 1), n);
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" { "0".into() } else { s }
}

fn split_sections(p: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quote = false;
    let mut esc = false;
    for ch in p.chars() {
        if esc {
            out.last_mut().unwrap().push(ch);
            esc = false;
            continue;
        }
        match ch {
            '\\' => {
                esc = true;
                out.last_mut().unwrap().push(ch);
            }
            '"' => {
                quote = !quote;
                out.last_mut().unwrap().push(ch);
            }
            ';' if !quote => out.push(String::new()),
            _ => out.last_mut().unwrap().push(ch),
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Lit(String),
    /// one digit placeholder: 0, # or ?
    Digit(char),
    Point,
    Comma,
    Percent,
    /// E+ / E- with the exponent's digit placeholders
    Exp(bool),
    Date(String),
}

fn tokenize(s: &str) -> Vec<Tok> {
    let ch: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        match c {
            '"' => {
                let mut j = i + 1;
                let mut lit = String::new();
                while j < ch.len() && ch[j] != '"' {
                    lit.push(ch[j]);
                    j += 1;
                }
                out.push(Tok::Lit(lit));
                i = j + 1;
                continue;
            }
            '\\' if i + 1 < ch.len() => {
                out.push(Tok::Lit(ch[i + 1].to_string()));
                i += 2;
                continue;
            }
            '_' if i + 1 < ch.len() => {
                out.push(Tok::Lit(" ".into()));
                i += 2;
                continue;
            }
            '*' if i + 1 < ch.len() => {
                i += 2;
                continue;
            }
            '[' => {
                // [Red], [h], [mm], [ss], [$â‚¬]
                let j = ch[i..].iter().position(|&x| x == ']').map(|p| i + p).unwrap_or(ch.len() - 1);
                let inner: String = ch[i + 1..j].iter().collect();
                let low = inner.to_ascii_lowercase();
                if !low.is_empty() && low.chars().all(|x| matches!(x, 'h' | 'm' | 's')) {
                    out.push(Tok::Date(format!("[{low}]")));
                } else if let Some(sym) = inner.strip_prefix('$') {
                    out.push(Tok::Lit(sym.split('-').next().unwrap_or("").to_string()));
                }
                i = j + 1;
                continue;
            }
            '0' | '#' | '?' => out.push(Tok::Digit(c)),
            '.' => out.push(Tok::Point),
            ',' => out.push(Tok::Comma),
            '%' => out.push(Tok::Percent),
            'E' | 'e' if i + 1 < ch.len() && matches!(ch[i + 1], '+' | '-') => {
                out.push(Tok::Exp(ch[i + 1] == '+'));
                i += 2;
                continue;
            }
            _ if c.is_ascii_alphabetic() => {
                let low = s[s.char_indices().nth(i).unwrap().0..].to_ascii_lowercase();
                if low.starts_with("am/pm") || low.starts_with("a/p") {
                    let n = if low.starts_with("am/pm") { 5 } else { 3 };
                    out.push(Tok::Date("ampm".into()));
                    i += n;
                    continue;
                }
                let lc = c.to_ascii_lowercase();
                if matches!(lc, 'y' | 'm' | 'd' | 'h' | 's') {
                    let mut j = i;
                    while j < ch.len() && ch[j].to_ascii_lowercase() == lc {
                        j += 1;
                    }
                    out.push(Tok::Date(std::iter::repeat_n(lc, j - i).collect()));
                    i = j;
                    continue;
                }
                out.push(Tok::Lit(c.to_string()));
            }
            _ => out.push(Tok::Lit(c.to_string())),
        }
        i += 1;
    }
    out
}

fn number(n: f64, toks: &[Tok], neg_sign: bool) -> String {
    let mut n = n.abs();
    let pct = toks.iter().filter(|t| **t == Tok::Percent).count();
    n *= 100f64.powi(pct as i32);
    let exp_at = toks.iter().position(|t| matches!(t, Tok::Exp(_)));
    let mant_toks = &toks[..exp_at.unwrap_or(toks.len())];
    let point = mant_toks.iter().position(|t| *t == Tok::Point);
    let int_digits: Vec<char> = mant_toks[..point.unwrap_or(mant_toks.len())].iter().filter_map(|t| if let Tok::Digit(d) = t { Some(*d) } else { None }).collect();
    let frac_digits: Vec<char> = point.map(|p| mant_toks[p + 1..].iter().filter_map(|t| if let Tok::Digit(d) = t { Some(*d) } else { None }).collect()).unwrap_or_default();
    // a comma right after the last integer digit scales by 1000 each
    let mut scale = 0;
    let int_end = mant_toks[..point.unwrap_or(mant_toks.len())].iter().rposition(|t| matches!(t, Tok::Digit(_)));
    if let Some(e) = int_end {
        scale = mant_toks[e + 1..point.unwrap_or(mant_toks.len())].iter().take_while(|t| **t == Tok::Comma).count();
    }
    n /= 1000f64.powi(scale as i32);
    let grouping = int_end.is_some_and(|e| mant_toks[..e].contains(&Tok::Comma));
    let mut exp = 0i32;
    if exp_at.is_some() && n != 0.0 {
        let lead = int_digits.len().max(1) as i32;
        exp = n.log10().floor() as i32 - (lead - 1);
        n /= 10f64.powi(exp);
    }
    let fd = frac_digits.len();
    // half away from zero, like Google (format! alone rounds 4.25 to 4.2)
    let m = 10f64.powi(fd as i32);
    let rounded = format!("{:.*}", fd, (n * m).round() / m);
    let (ip, fp) = rounded.split_once('.').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((rounded.clone(), String::new()));
    // integer part: at least as many digits as there are '0's
    let zeros = int_digits.iter().filter(|d| **d == '0').count();
    let mut ip = if ip == "0" && zeros == 0 { String::new() } else { ip };
    while ip.len() < zeros {
        ip.insert(0, '0');
    }
    if grouping {
        let b: Vec<char> = ip.chars().collect();
        let mut g = String::new();
        for (i, c) in b.iter().enumerate() {
            if i > 0 && (b.len() - i).is_multiple_of(3) {
                g.push(',');
            }
            g.push(*c);
        }
        ip = g;
    }
    // fraction part: trailing digits under '#' drop off
    let mut fp: Vec<char> = fp.chars().collect();
    while let (Some(&'0'), Some(&d)) = (fp.last(), frac_digits.get(fp.len().wrapping_sub(1))) {
        if d == '0' {
            break;
        }
        if d == '?' {
            *fp.last_mut().unwrap() = ' ';
            break;
        }
        fp.pop();
    }
    let fp: String = fp.into_iter().collect();
    let mut out = String::new();
    if neg_sign && rounded.chars().any(|c| c.is_ascii_digit() && c != '0') {
        out.push('-');
    }
    let mut int_done = false;
    let mut frac_done = false;
    let mut in_exp = false;
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Lit(s) => out.push_str(s),
            Tok::Percent => out.push('%'),
            Tok::Digit(_) if in_exp => {
                // the exponent: written once, at its first placeholder
                if toks[..i].last().is_some_and(|x| matches!(x, Tok::Exp(_))) {
                    let w = toks[i..].iter().take_while(|x| matches!(x, Tok::Digit(_))).count();
                    out.push_str(&format!("{:0w$}", exp.abs()));
                }
            }
            Tok::Digit(_) if point.is_none_or(|p| i < p) => {
                if !int_done {
                    out.push_str(&ip);
                    int_done = true;
                }
            }
            Tok::Digit(_) => {
                if !frac_done {
                    out.push_str(&fp);
                    frac_done = true;
                }
            }
            Tok::Point => {
                if !int_done {
                    out.push_str(&ip);
                    int_done = true;
                }
                out.push('.');
            }
            Tok::Comma => {}
            Tok::Exp(plus) => {
                if !int_done {
                    out.push_str(&ip);
                    int_done = true;
                }
                out.push('E');
                out.push(if exp < 0 { '-' } else if *plus { '+' } else { '\0' });
                out.retain(|c| c != '\0');
                in_exp = true;
            }
            Tok::Date(_) => {}
        }
    }
    out
}

fn date(n: f64, toks: &[Tok]) -> String {
    let days = n.floor() as i64;
    let secs_total = ((n - n.floor()) * 86400.0).round() as i64;
    let (y, mo, d) = civil(days + secs_total.div_euclid(86400));
    let secs = secs_total.rem_euclid(86400);
    let (h, mi, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
    let ampm = toks.iter().any(|t| *t == Tok::Date("ampm".into()));
    let mut out = String::new();
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Lit(s) => out.push_str(s),
            Tok::Digit(_) | Tok::Point | Tok::Comma | Tok::Percent | Tok::Exp(_) => {
                out.push_str(match t {
                    Tok::Digit(c) => return_char(*c),
                    Tok::Point => ".",
                    Tok::Comma => ",",
                    Tok::Percent => "%",
                    _ => "",
                })
            }
            Tok::Date(k) => {
                // m after h or before s is minutes
                let minutes = k.starts_with('m')
                    && (toks[..i].iter().rev().find_map(|x| if let Tok::Date(p) = x { Some(p.starts_with('h') || p.starts_with("[h")) } else { None }).unwrap_or(false)
                        || toks[i + 1..].iter().find_map(|x| if let Tok::Date(p) = x { Some(p.starts_with('s')) } else { None }).unwrap_or(false));
                let v = match k.as_str() {
                    "ampm" => (if h < 12 { "AM" } else { "PM" }).to_string(),
                    "[h]" | "[hh]" => format!("{}", (n * 24.0).floor() as i64),
                    "[m]" | "[mm]" => format!("{}", (n * 1440.0).floor() as i64),
                    "[s]" | "[ss]" => format!("{}", (n * 86400.0).round() as i64),
                    "yy" => format!("{:02}", y % 100),
                    k if k.starts_with('y') => format!("{y}"),
                    "d" => format!("{d}"),
                    "dd" => format!("{d:02}"),
                    "ddd" => DAYS[(days.rem_euclid(7)) as usize][..3].to_string(),
                    k if k.starts_with("dddd") => DAYS[(days.rem_euclid(7)) as usize].to_string(),
                    "h" | "hh" => {
                        let hh = if ampm { (h + 11) % 12 + 1 } else { h };
                        if k == "hh" { format!("{hh:02}") } else { format!("{hh}") }
                    }
                    "s" => format!("{s}"),
                    "ss" => format!("{s:02}"),
                    "m" if minutes => format!("{mi}"),
                    "mm" if minutes => format!("{mi:02}"),
                    "m" => format!("{mo}"),
                    "mm" => format!("{mo:02}"),
                    "mmm" => MONTHS[mo as usize - 1][..3].to_string(),
                    "mmmmm" => MONTHS[mo as usize - 1][..1].to_string(),
                    k if k.starts_with("mmmm") => MONTHS[mo as usize - 1].to_string(),
                    _ => String::new(),
                };
                out.push_str(&v);
            }
        }
    }
    out
}

fn return_char(c: char) -> &'static str {
    match c {
        '0' => "0",
        '#' => "#",
        _ => "?",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_patterns() {
        let f = |n: f64, k: &str, p: &str| format(n, k, p).unwrap();
        assert_eq!(f(1234.5, "NUMBER", "#,##0.00"), "1,234.50");
        assert_eq!(f(-1234.5, "NUMBER", "#,##0.00"), "-1,234.50");
        assert_eq!(f(1234.5, "CURRENCY", ""), "$1,234.50");
        assert_eq!(f(0.1234, "PERCENT", "0.00%"), "12.34%");
        assert_eq!(f(0.5, "PERCENT", "0%"), "50%");
        assert_eq!(f(1234.0, "SCIENTIFIC", "0.00E+00"), "1.23E+03");
        assert_eq!(f(1000.0, "CURRENCY", "\"$\"#,##0"), "$1,000");
        assert_eq!(f(4.25, "NUMBER", "0.0"), "4.3");
        assert_eq!(f(3.0, "NUMBER", "0.##"), "3.");
        assert_eq!(f(-5.0, "NUMBER", "#,##0.00;(#,##0.00)"), "(5.00)");
        assert_eq!(f(45000.0, "DATE", ""), "3/15/2023");
        assert_eq!(f(45000.75, "DATE_TIME", ""), "3/15/2023 18:00:00");
        assert_eq!(f(0.66597222, "TIME", ""), "3:59:00 PM");
        assert_eq!(f(1.5, "TIME", "[h]:mm:ss"), "36:00:00");
        assert_eq!(f(45000.0, "DATE", "dddd, mmmm d, yyyy"), "Wednesday, March 15, 2023");
        assert_eq!(f(1234.5, "", ""), "1234.5");
        assert!(format(1.0, "TEXT", "").is_none());
    }
}
