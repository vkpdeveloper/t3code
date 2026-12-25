//! Numbers and dates written the way a spreadsheet's format codes ask for.

use rune::Color;

#[derive(Debug, Default, PartialEq)]
pub struct Written {
    pub text: String,
    pub ink: Option<Color>,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Text(String),
    /// `0`, `#` or `?`.
    Digit(char),
    Dot,
    Comma,
    Percent,
    /// `E+` or `E-`; whether a plus is written.
    Exponent(bool),
    Slash,
    General,
    /// Where text goes.
    Words,
    /// A run of `y`, `m`, `d`, `h` or `s`.
    Date(char, usize),
    /// `[h]`, `[m]` or `[s]`: all of them, not what is left over.
    Elapsed(char, usize),
    /// `AM/PM`, or `A/P` when short.
    Half(bool),
}

struct Section {
    tokens: Vec<Token>,
    ink: Option<Color>,
}

pub struct Format {
    sections: Vec<Section>,
    old: bool,
}

impl Format {
    /// `old` workbooks count days from 1904.
    pub fn new(code: &str, old: bool) -> Self {
        Self { sections: split(code).into_iter().map(section).collect(), old }
    }

    pub fn text<'a>(&self, text: &'a str) -> std::borrow::Cow<'a, str> {
        let words = |section: &&Section| section.tokens.contains(&Token::Words);
        let Some(section) = self.sections.last().filter(words) else {
            return text.into();
        };
        let part = |token: &Token| match token {
            Token::Words => text.to_owned(),
            Token::Text(literal) => literal.clone(),
            _ => String::new(),
        };
        section.tokens.iter().map(part).collect::<String>().into()
    }

    pub fn number(&self, value: f64) -> Written {
        let count = self.sections.len();
        // A section of its own for negatives says how to mark them; otherwise a minus does.
        let (section, value, minus) = match count {
            2.. if value < 0.0 => (&self.sections[1], -value, false),
            3.. if value == 0.0 => (&self.sections[2], value, false),
            0 => return Written { text: general(value), ink: None },
            _ => (&self.sections[0], value.abs(), value < 0.0),
        };
        let dated =
            |token: &Token| matches!(token, Token::Date(..) | Token::Elapsed(..) | Token::Half(_));
        let mut text = if section.tokens.iter().any(dated) {
            if minus { "########".to_owned() } else { date(&section.tokens, value, self.old) }
        } else {
            digits(&section.tokens, value)
        };
        if minus && text.contains(|c: char| c.is_ascii_digit() && c != '0') {
            text.insert(0, '-');
        }
        Written { text, ink: section.ink }
    }
}

fn split(code: &str) -> Vec<&str> {
    let mut sections = Vec::new();
    let (mut start, mut quoted, mut escaped, mut bracket) = (0, false, false, false);
    for (at, c) in code.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '"' => quoted = !quoted,
            '\\' if !quoted => escaped = true,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            ';' if !quoted && !bracket => {
                sections.push(&code[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    sections.push(&code[start..]);
    sections
}

fn section(code: &str) -> Section {
    let mut tokens = Vec::new();
    let mut ink = None;
    let mut rest = code;
    let literal = |tokens: &mut Vec<Token>, text: &str| match tokens.last_mut() {
        Some(Token::Text(last)) => last.push_str(text),
        _ => tokens.push(Token::Text(text.to_owned())),
    };
    let starts = |rest: &str, word: &str| {
        rest.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word))
    };
    while let Some(c) = rest.chars().next() {
        let mut used = c.len_utf8();
        let next = rest[used..].chars().next();
        match c {
            _ if starts(rest, "General") => {
                tokens.push(Token::General);
                used = 7;
            }
            _ if starts(rest, "AM/PM") => {
                tokens.push(Token::Half(false));
                used = 5;
            }
            _ if starts(rest, "A/P") => {
                tokens.push(Token::Half(true));
                used = 3;
            }
            '"' => {
                let inside = &rest[1..];
                let end = inside.find('"').unwrap_or(inside.len());
                literal(&mut tokens, &inside[..end]);
                used = (end + 2).min(rest.len());
            }
            '\\' => {
                if let Some(next) = next {
                    literal(&mut tokens, next.encode_utf8(&mut [0; 4]));
                    used += next.len_utf8();
                }
            }
            // Room the width of a character; a plain space is close enough.
            '_' => {
                literal(&mut tokens, " ");
                used += next.map_or(0, char::len_utf8);
            }
            // A character repeated to fill the cell.
            '*' => used += next.map_or(0, char::len_utf8),
            '[' => {
                let end = rest.find(']').unwrap_or(rest.len());
                let inside = &rest[1..end.max(1)];
                used = (end + 1).min(rest.len());
                let lower = inside.to_ascii_lowercase();
                if let Some(symbol) = inside.strip_prefix('$') {
                    literal(&mut tokens, symbol.split('-').next().unwrap_or_default());
                } else if let Some(unit @ ('h' | 'm' | 's')) = lower.chars().next()
                    && lower.chars().all(|c| c == unit)
                {
                    tokens.push(Token::Elapsed(unit, lower.len()));
                } else {
                    ink = color(&lower).or(ink);
                }
            }
            '0' | '#' | '?' => tokens.push(Token::Digit(c)),
            '.' => tokens.push(Token::Dot),
            ',' => tokens.push(Token::Comma),
            '%' => tokens.push(Token::Percent),
            '/' => tokens.push(Token::Slash),
            '@' => tokens.push(Token::Words),
            'E' | 'e' if matches!(next, Some('+' | '-')) => {
                tokens.push(Token::Exponent(next == Some('+')));
                used = 2;
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let run = rest.chars().take_while(|other| other.eq_ignore_ascii_case(&c)).count();
                tokens.push(Token::Date(c.to_ascii_lowercase(), run));
                used = run;
            }
            _ => literal(&mut tokens, &rest[..used]),
        }
        rest = &rest[used..];
    }
    Section { tokens, ink }
}

fn color(name: &str) -> Option<Color> {
    let hex = match name {
        "red" => 0xff0000,
        "blue" => 0x0000ff,
        "green" => 0x008000,
        "black" => 0x000000,
        "magenta" => 0xff00ff,
        "cyan" => 0x008b8b,
        "yellow" => 0xb8860b,
        _ => return None,
    };
    Some(t3_ui::rgb(hex))
}

/// A number with no format of its own, at most eleven figures wide.
pub fn general(value: f64) -> String {
    let size = value.abs();
    if value == 0.0 {
        return "0".into();
    }
    if !(1e-9..1e11).contains(&size) {
        let text = format!("{value:.5E}");
        let (digits, power) = text.split_once('E').unwrap_or((&text, "0"));
        let digits = digits.trim_end_matches('0').trim_end_matches('.');
        let power: i32 = power.parse().unwrap_or(0);
        let sign = if power < 0 { '-' } else { '+' };
        return format!("{digits}E{sign}{:02}", power.abs());
    }
    let whole = if size >= 1.0 { size.log10().floor() as usize + 1 } else { 1 };
    let text = format!("{value:.*}", 10_usize.saturating_sub(whole).min(9));
    if text.contains('.') {
        return text.trim_end_matches('0').trim_end_matches('.').to_owned();
    }
    text
}

fn digits(tokens: &[Token], value: f64) -> String {
    if tokens.contains(&Token::General) {
        let part = |token: &Token| match token {
            Token::General => general(value),
            Token::Text(text) => text.clone(),
            _ => String::new(),
        };
        return tokens.iter().map(part).collect();
    }
    let is_digit = |token: &Token| matches!(token, Token::Digit(_));
    let Some(first) = tokens.iter().position(is_digit) else {
        let part = |token: &Token| match token {
            Token::Text(text) => text.clone(),
            Token::Percent => "%".into(),
            _ => String::new(),
        };
        return tokens.iter().map(part).collect();
    };
    if tokens.contains(&Token::Slash) {
        return fraction(tokens, first, value);
    }
    let power = tokens.iter().position(|token| matches!(token, Token::Exponent(_)));
    let dot = tokens.iter().position(|token| *token == Token::Dot);
    let end = power.unwrap_or(tokens.len());
    let whole_end = dot.unwrap_or(end).min(end);
    let last = tokens[..end].iter().rposition(is_digit).unwrap_or(first);
    let last_whole = tokens[..whole_end].iter().rposition(is_digit).unwrap_or(first);
    let grouped = tokens[first..=last_whole].contains(&Token::Comma);
    // Commas after the last digit each divide by a thousand.
    let thousands =
        tokens[last + 1..end].iter().take_while(|token| **token == Token::Comma).count();
    let percents = tokens.iter().filter(|token| **token == Token::Percent).count();
    let mut value = value * 100_f64.powi(percents as i32) / 1000_f64.powi(thousands as i32);
    let places = match dot {
        Some(dot) if dot < end => tokens[dot..end].iter().filter(|token| is_digit(token)).count(),
        _ => 0,
    };
    let mut exponent = 0;
    if power.is_some() && value != 0.0 {
        let wide = tokens[first..whole_end].iter().filter(|token| is_digit(token)).count().max(1);
        exponent = value.log10().floor() as i32 - (wide as i32 - 1);
        value /= 10_f64.powi(exponent);
    }
    let text = format!("{value:.*}", places.min(30));
    let (whole, decimals) = text.split_once('.').unwrap_or((&text, ""));
    let whole = if whole == "0" { "" } else { whole };

    // The whole part fills its places from the right, the first place taking all that is left.
    let mut out: Vec<String> = Vec::new();
    let mut left = whole.as_bytes();
    let mut written = 0;
    for (at, token) in tokens[..whole_end].iter().enumerate().rev() {
        match token {
            Token::Digit(kind) => {
                let take = if at == first { left.len().max(1) } else { 1 };
                for _ in 0..take {
                    let digit = match left.split_last() {
                        Some((digit, rest)) => {
                            left = rest;
                            Some(*digit as char)
                        }
                        None if *kind == '0' => Some('0'),
                        None if *kind == '?' => Some('\u{2007}'),
                        None => None,
                    };
                    if let Some(digit) = digit {
                        if grouped && written > 0 && written % 3 == 0 && digit != '\u{2007}' {
                            out.push(",".into());
                        }
                        out.push(digit.into());
                        written += 1;
                    }
                }
            }
            Token::Text(text) => out.push(text.clone()),
            Token::Percent => out.push("%".into()),
            _ => {}
        }
    }
    let mut text: String = out.into_iter().rev().collect();
    if let Some(dot) = dot.filter(|dot| *dot < end) {
        let mut decimals = decimals.bytes().peekable();
        let mut part = String::from(".");
        for (at, token) in tokens[dot + 1..end].iter().enumerate() {
            match token {
                Token::Digit(kind) => {
                    let digit = decimals.next().unwrap_or(b'0') as char;
                    let rest = &tokens[dot + 1 + at..end];
                    let optional = rest.iter().all(|token| *token != Token::Digit('0'));
                    let blank = digit == '0' && decimals.clone().all(|digit| digit == b'0');
                    if !(optional && blank && *kind != '0') {
                        part.push(digit);
                    }
                }
                Token::Text(text) => part.push_str(text),
                Token::Percent => part.push('%'),
                _ => {}
            }
        }
        text.push_str(&part);
    }
    if let Some(at) = power {
        let sign = match (exponent < 0, &tokens[at]) {
            (true, _) => "-",
            (false, Token::Exponent(true)) => "+",
            _ => "",
        };
        let places = tokens[at..].iter().filter(|token| is_digit(token)).count();
        text.push_str(&format!("E{sign}{:0places$}", exponent.abs()));
        for token in &tokens[at..] {
            if let Token::Text(literal) = token {
                text.push_str(literal);
            }
        }
    }
    text
}

/// `# ?/?`, and halves or eighths when the format names the lower part.
fn fraction(tokens: &[Token], first: usize, value: f64) -> String {
    let slash = tokens.iter().position(|token| *token == Token::Slash).unwrap_or(first);
    let named: String = tokens[slash + 1..]
        .iter()
        .map_while(|token| match token {
            Token::Text(text) => Some(text.trim()),
            Token::Digit('0') => Some("0"),
            _ => None,
        })
        .collect();
    let places =
        tokens[slash + 1..].iter().filter(|token| matches!(token, Token::Digit(_))).count();
    let mixed = tokens[first..slash].iter().any(|token| matches!(token, Token::Text(_)));
    let whole = if mixed { value.trunc() } else { 0.0 };
    let part = value - whole;
    let lowers = match named.parse::<u32>() {
        Ok(lower @ 1..) => lower..=lower,
        _ => 1..=10_u32.pow(places.clamp(1, 3) as u32) - 1,
    };
    let near = |lower: u32| (part * f64::from(lower)).round() / f64::from(lower);
    let best = lowers.min_by(|a, b| (near(*a) - part).abs().total_cmp(&(near(*b) - part).abs()));
    let lower = best.unwrap_or(1);
    let upper = (part * f64::from(lower)).round();
    if upper == 0.0 {
        return format!("{whole}");
    }
    if upper == f64::from(lower) && mixed {
        return format!("{}", whole + 1.0);
    }
    if whole == 0.0 { format!("{upper}/{lower}") } else { format!("{whole} {upper}/{lower}") }
}

/// Year, month, day and weekday (Sunday is 0) of a day counted from 1970.
fn civil(days: i64) -> (i64, usize, i64, usize) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day = shifted.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let date = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    (year, month as usize, date, (days + 4).rem_euclid(7) as usize)
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] =
    ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

fn date(tokens: &[Token], value: f64, old: bool) -> String {
    let finest = tokens.iter().skip_while(|token| **token != Token::Dot).skip(1);
    let places = finest.take_while(|token| matches!(token, Token::Digit(_))).count().min(3) as u32;
    let unit = 10_i64.pow(places);
    // Working in the smallest unit shown keeps 59.9996 seconds from reading as 60.
    let ticks = (value.min(3e6) * 86_400.0 * unit as f64).round() as i64;
    let seconds = ticks / unit;
    let serial = seconds.div_euclid(86_400);
    // Spreadsheets have a 29 February 1900 that never was.
    let days = match serial {
        _ if old => serial - 24_107,
        60.. => serial - 25_569,
        _ => serial - 25_568,
    };
    let (year, month, day, weekday) = civil(days);
    let second = seconds.rem_euclid(86_400);
    let (hour, minute) = (second / 3600, second / 60 % 60);
    let half = tokens.iter().any(|token| matches!(token, Token::Half(_)));
    let clock = |token: &&Token| matches!(token, Token::Date(..) | Token::Elapsed(..));
    let is = |token: Option<&Token>, unit: char| matches!(token, Some(Token::Date(c, _) | Token::Elapsed(c, _)) if *c == unit);
    let mut text = String::new();
    let pad = |value: i64, width: usize| format!("{value:0width$}");
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Date('y', 1..=2) => text.push_str(&pad(year % 100, 2)),
            Token::Date('y', _) => text.push_str(&pad(year, 4)),
            Token::Date('m', count) => {
                let timed = is(tokens[..at].iter().rev().find(clock), 'h')
                    || is(tokens[at + 1..].iter().find(clock), 's');
                match count {
                    1 | 2 if timed => text.push_str(&pad(minute, *count)),
                    1 | 2 => text.push_str(&pad(month as i64, *count)),
                    3 => text.push_str(&MONTHS[month - 1][..3]),
                    5 => text.push_str(&MONTHS[month - 1][..1]),
                    _ => text.push_str(MONTHS[month - 1]),
                }
            }
            Token::Date('d', count) => match count {
                1 | 2 => text.push_str(&pad(day, *count)),
                3 => text.push_str(&DAYS[weekday][..3]),
                _ => text.push_str(DAYS[weekday]),
            },
            Token::Date('h', count) => {
                let hour = if half { (hour + 11) % 12 + 1 } else { hour };
                text.push_str(&pad(hour, (*count).min(2)));
            }
            Token::Date(_, count) => text.push_str(&pad(second % 60, (*count).min(2))),
            Token::Elapsed(unit, count) => {
                let whole = match unit {
                    'h' => seconds / 3600,
                    'm' => seconds / 60,
                    _ => seconds,
                };
                text.push_str(&pad(whole, *count));
            }
            Token::Half(short) => {
                let mark = if hour < 12 { "AM" } else { "PM" };
                text.push_str(if *short { &mark[..1] } else { mark });
            }
            Token::Dot if places > 0 => {
                text.push('.');
                text.push_str(&pad(ticks % unit, places as usize));
            }
            Token::Dot => text.push('.'),
            Token::Comma => text.push(','),
            Token::Slash => text.push('/'),
            Token::Text(literal) => text.push_str(literal),
            _ => {}
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(code: &str, value: f64) -> String {
        Format::new(code, false).number(value).text
    }

    #[test]
    fn writes_numbers() {
        assert_eq!(write("General", 1234.5), "1234.5");
        assert_eq!(write("General", 0.1 + 0.2), "0.3");
        assert_eq!(write("General", 1.5e20), "1.5E+20");
        assert_eq!(write("#,##0.00", 1_234_567.891), "1,234,567.89");
        assert_eq!(write("#,##0", 12.0), "12");
        assert_eq!(write("0.0%", 0.1234), "12.3%");
        assert_eq!(write("0.00E+00", 12_345.0), "1.23E+04");
        assert_eq!(write("#.##", 0.5), ".5");
        assert_eq!(write("000-0000", 5_551_234.0), "555-1234");
        assert_eq!(write("0.0,,\"M\"", 12_300_000.0), "12.3M");
        assert_eq!(write("# ?/?", 2.5), "2 1/2");
        assert_eq!(write("0", -0.2), "0");
    }

    #[test]
    fn picks_the_section_for_the_sign() {
        let code = "[$$-409]#,##0.00_);[Red]([$$-409]#,##0.00);\"-\"";
        let format = Format::new(code, false);
        assert_eq!(format.number(5.0).text, "$5.00 ");
        assert_eq!(
            format.number(-1500.0),
            Written { text: "($1,500.00)".into(), ink: Some(t3_ui::rgb(0xff0000)) }
        );
        assert_eq!(format.number(0.0).text, "-");
        assert_eq!(write("0.0", -2.25), "-2.2");
    }

    #[test]
    fn writes_dates() {
        assert_eq!(write("yyyy-mm-dd", 45_292.0), "2024-01-01");
        assert_eq!(write("d mmm yy", 60.0 + 1.0), "1 Mar 00");
        assert_eq!(write("dddd, mmmm d", 46_381.0), "Friday, December 25");
        assert_eq!(write("h:mm AM/PM", 0.75), "6:00 PM");
        assert_eq!(write("hh:mm:ss.000", 0.5 + 0.0015 / 86.4), "12:00:01.500");
        assert_eq!(write("[h]:mm", 1.5), "36:00");
        assert_eq!(Format::new("yyyy", true).number(0.0).text, "1904");
    }
}
