//! Text as search compares it: case, accents and Unicode spelling folded away.

use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};
use icu_properties::props::{Diacritic, GeneralCategory, GeneralCategoryGroup};
use icu_properties::{CodePointMapData, CodePointSetData};

fn category(c: char) -> GeneralCategory {
    CodePointMapData::<GeneralCategory>::new().get(c)
}

fn is(group: GeneralCategoryGroup, c: char) -> bool {
    group.contains(category(c))
}

pub fn is_letter(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphabetic() } else { is(GeneralCategoryGroup::Letter, c) }
}

pub fn is_number(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_digit() } else { is(GeneralCategoryGroup::Number, c) }
}

pub fn is_alphanumeric(c: char) -> bool {
    is_letter(c) || is_number(c)
}

pub fn is_decimal(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_digit() } else { category(c) == GeneralCategory::DecimalNumber }
}

pub fn is_mark(c: char) -> bool {
    !c.is_ascii() && is(GeneralCategoryGroup::Mark, c)
}

/// `$`, `€`, `₹` and the rest.
pub fn is_currency(c: char) -> bool {
    if c.is_ascii() { c == '$' } else { category(c) == GeneralCategory::CurrencySymbol }
}

/// Emoji and other signs that people search for.
pub fn is_symbol(c: char) -> bool {
    !c.is_ascii() && category(c) == GeneralCategory::OtherSymbol
}

pub fn opens_bracket(c: char) -> bool {
    if c.is_ascii() { "([{".contains(c) } else { category(c) == GeneralCategory::OpenPunctuation }
}

pub fn closes_bracket(c: char) -> bool {
    if c.is_ascii() { ")]}".contains(c) } else { category(c) == GeneralCategory::ClosePunctuation }
}

/// Full-width and Arabic-script marks, which end a word without a space after them.
pub fn is_script_punctuation(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ffef}' | '،' | '؛' | '؟' | '۔')
        && (is(GeneralCategoryGroup::Punctuation, c) || is(GeneralCategoryGroup::Symbol, c))
}

pub fn nfc(text: &str) -> String {
    if text.is_ascii() {
        return text.to_owned();
    }
    ComposingNormalizerBorrowed::new_nfc().normalize(text).into_owned()
}

/// Lower case in one spelling, accents kept. Lowercasing can leave decomposed text, so composing
/// comes last.
pub fn lower(text: &str) -> String {
    nfc(&text.to_lowercase())
}

fn decompose(text: &str) -> String {
    DecomposingNormalizerBorrowed::new_nfkd().normalize(text).into_owned()
}

/// Lower case without accents. Vowel signs stay, since they tell words apart.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let accents = CodePointSetData::new::<Diacritic>();
    let plain: String =
        decompose(text).chars().filter(|c| !(is_mark(*c) && accents.contains(*c))).collect();
    // A kana voicing mark that was not an accent goes back onto its letter.
    nfc(&plain.to_lowercase().replace('ς', "σ"))
}

/// `c` in lower case and without its accent, or `c` itself when that is not one character.
pub fn fold_char(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let plain: String = decompose(c.encode_utf8(&mut [0; 4]))
        .chars()
        .filter(|c| !is_mark(*c))
        .flat_map(char::to_lowercase)
        .collect();
    let mut chars = plain.chars();
    match (chars.next(), chars.next()) {
        (Some(only), None) => match only {
            'ς' => 'σ',
            '‘' | '’' => '\'',
            'ł' => 'l',
            'ø' => 'o',
            'đ' | 'ð' => 'd',
            'ħ' => 'h',
            'ı' => 'i',
            other => other,
        },
        _ => c,
    }
}

/// The words of a typed query, folded as names are, with one space between them. Straight or
/// curly quotes around the whole of it are dropped.
pub fn query_words(query: &str) -> String {
    let quote = |c: char| c.is_whitespace() || "\"“”„‟«»'‘’`".contains(c);
    let folded: String = nfc(query.trim_matches(quote)).chars().map(fold_char).collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}
