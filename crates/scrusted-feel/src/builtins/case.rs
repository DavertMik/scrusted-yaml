//! The case functions and `slug`, written to give exactly the results of `change-case` 5 and
//! `@sindresorhus/slugify` with `decamelize: false`, which scripted-yaml uses (SPEC 3.6).

use std::collections::HashMap;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

use super::slug_table::TABLE;

fn is_lower(c: char) -> bool {
    c.is_lowercase() && !c.is_uppercase()
}

fn is_upper(c: char) -> bool {
    c.is_uppercase()
}

fn is_letter(c: char) -> bool {
    c.is_alphabetic() && !c.is_numeric()
}

/// `change-case`'s `split`: words at lower→upper and UPPER→Upper lower changes and at anything
/// that is not a letter or an ASCII digit.
pub fn split_words(input: &str) -> Vec<String> {
    let chars: Vec<char> = input.trim().chars().collect();
    // SPLIT_LOWER_UPPER_RE: ([\p{Ll}\d])(\p{Lu}) → $1\0$2, non-overlapping, left to right
    let mut first: Vec<char> = Vec::with_capacity(chars.len() + 4);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if i + 1 < chars.len() && (is_lower(c) || c.is_ascii_digit()) && is_upper(chars[i + 1]) {
            first.push(c);
            first.push('\0');
            first.push(chars[i + 1]);
            i += 2;
            continue;
        }
        first.push(c);
        i += 1;
    }
    // SPLIT_UPPER_UPPER_RE: (\p{Lu})([\p{Lu}][\p{Ll}]) → $1\0$2
    let mut second: Vec<char> = Vec::with_capacity(first.len() + 4);
    let mut i = 0;
    while i < first.len() {
        let c = first[i];
        if i + 2 < first.len() && is_upper(c) && is_upper(first[i + 1]) && is_lower(first[i + 2]) {
            second.push(c);
            second.push('\0');
            second.push(first[i + 1]);
            second.push(first[i + 2]);
            i += 3;
            continue;
        }
        second.push(c);
        i += 1;
    }
    // DEFAULT_STRIP_REGEXP: [^\p{L}\d]+ → \0
    let mut out = String::new();
    let mut in_strip = false;
    for c in second {
        let keep = is_letter(c) || c.is_ascii_digit();
        if keep {
            out.push(c);
            in_strip = false;
        } else if !in_strip {
            out.push('\0');
            in_strip = true;
        }
    }
    let trimmed = out.trim_matches('\0');
    if trimmed.is_empty() {
        return Vec::new();
    }
    trimmed.split('\0').map(str::to_string).collect()
}

fn upper_first(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
        None => String::new(),
    }
}

fn pascal_word(word: &str, index: usize) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) if index > 0 && c.is_ascii_digit() => format!("_{c}{}", chars.as_str().to_lowercase()),
        Some(c) => c.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
        None => String::new(),
    }
}

/// `snakeCase`: `order_line_items`.
pub fn snake_case(input: &str) -> String {
    split_words(input).iter().map(|w| w.to_lowercase()).collect::<Vec<_>>().join("_")
}

/// `kebabCase`: `order-line-items`.
pub fn kebab_case(input: &str) -> String {
    split_words(input).iter().map(|w| w.to_lowercase()).collect::<Vec<_>>().join("-")
}

/// `camelCase`: `orderLineItems`.
pub fn camel_case(input: &str) -> String {
    split_words(input).iter().enumerate().map(|(i, w)| if i == 0 { w.to_lowercase() } else { pascal_word(w, i) }).collect()
}

/// `pascalCase`: `OrderLineItems`.
pub fn pascal_case(input: &str) -> String {
    split_words(input).iter().enumerate().map(|(i, w)| pascal_word(w, i)).collect()
}

/// `capitalCase`: `Order Line Items`.
pub fn capital_case(input: &str) -> String {
    split_words(input).iter().map(|w| upper_first(w)).collect::<Vec<_>>().join(" ")
}

struct Transliteration {
    map: HashMap<&'static str, &'static str>,
    longest: usize,
}

fn transliteration() -> &'static Transliteration {
    static TABLE_MAP: OnceLock<Transliteration> = OnceLock::new();
    TABLE_MAP.get_or_init(|| {
        let mut map = HashMap::with_capacity(TABLE.len());
        let mut longest = 1;
        for (from, to) in TABLE {
            longest = longest.max(from.chars().count());
            map.insert(*from, *to);
        }
        Transliteration { map, longest }
    })
}

fn transliterate(text: &str) -> String {
    if text.is_ascii() {
        return text.to_string();
    }
    let table = transliteration();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'outer: while i < chars.len() {
        for n in (1..=table.longest.min(chars.len() - i)).rev() {
            let start = chars[i].0;
            let end = if i + n < chars.len() { chars[i + n].0 } else { text.len() };
            if let Some(to) = table.map.get(&text[start..end]) {
                out.push_str(to);
                i += n;
                continue 'outer;
            }
        }
        out.push(chars[i].1);
        i += 1;
    }
    out
}

/// `slugify(text, { decamelize: false })`: `summer-sale-50-off`.
pub fn slug(input: &str) -> String {
    let mut text: String = input.nfc().collect();
    for (from, to) in [("&", " and "), ("🦄", " unicorn "), ("♥", " love ")] {
        text = text.replace(from, to);
    }
    let text: String = text.nfc().collect();
    let text = transliterate(&text).to_lowercase();
    // contractions: (?<word>[\da-z])['’](?<ending>[st])(?![\da-z]) → word + ending
    let chars: Vec<char> = text.chars().collect();
    let mut kept = String::with_capacity(text.len());
    let alnum = |c: char| c.is_ascii_digit() || c.is_ascii_lowercase();
    for (i, c) in chars.iter().enumerate() {
        if (*c == '\'' || *c == '\u{2019}')
            && i > 0
            && alnum(chars[i - 1])
            && matches!(chars.get(i + 1), Some('s' | 't'))
            && !chars.get(i + 2).is_some_and(|n| alnum(*n))
        {
            continue;
        }
        kept.push(*c);
    }
    let mut out = String::with_capacity(kept.len());
    let mut last_dash = false;
    for c in kept.chars() {
        if alnum(c) {
            out.push(c);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}
