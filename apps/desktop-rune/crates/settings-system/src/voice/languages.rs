//! Names of the languages speech models know.

const NAMES: &str = "af Afrikaans|am Amharic|ar Arabic|as Assamese|az Azerbaijani|ba Bashkir|be Belarusian|bg Bulgarian|bn Bangla|bo Tibetan|br Breton|bs Bosnian|ca Catalan|cs Czech|cy Welsh|da Danish|de German|el Greek|en English|es Spanish|et Estonian|eu Basque|fa Persian|fi Finnish|fil Filipino|fo Faroese|fr French|ga Irish|gl Galician|gu Gujarati|ha Hausa|haw Hawaiian|he Hebrew|hi Hindi|hr Croatian|ht Haitian Creole|hu Hungarian|hy Armenian|id Indonesian|is Icelandic|it Italian|ja Japanese|jv Javanese|jw Javanese|ka Georgian|kk Kazakh|km Khmer|kn Kannada|ko Korean|la Latin|lb Luxembourgish|ln Lingala|lo Lao|lt Lithuanian|lv Latvian|mg Malagasy|mi Māori|mk Macedonian|ml Malayalam|mn Mongolian|mr Marathi|ms Malay|mt Maltese|my Burmese|nb Norwegian Bokmål|ne Nepali|nl Dutch|nn Norwegian Nynorsk|no Norwegian|oc Occitan|pa Punjabi|pl Polish|ps Pashto|pt Portuguese|ro Romanian|ru Russian|sa Sanskrit|sd Sindhi|si Sinhala|sk Slovak|sl Slovenian|sn Shona|so Somali|sq Albanian|sr Serbian|su Sundanese|sv Swedish|sw Swahili|ta Tamil|te Telugu|tg Tajik|th Thai|tk Turkmen|tl Filipino|tr Turkish|tt Tatar|uk Ukrainian|ur Urdu|uz Uzbek|vi Vietnamese|yi Yiddish|yo Yoruba|yue Cantonese|zh Chinese|en-US American English|en-GB British English|en-us American English|en-gb British English|pt-BR Brazilian Portuguese|pt-br Brazilian Portuguese|cmn Mandarin Chinese|fr-fr French";

/// The name in English, or the code itself for one not listed.
pub fn name(code: &str) -> &str {
    let entries = NAMES.split('|').filter_map(|entry| entry.split_once(' '));
    entries.into_iter().find(|(known, _)| *known == code).map_or(code, |(_, name)| name)
}

/// What the person reads, most wanted first, from the system's locale.
pub fn preferred() -> Vec<String> {
    let locales = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"].map(std::env::var);
    let mut languages: Vec<String> = Vec::new();
    for locale in locales.iter().flatten().flat_map(|value| value.split(':')) {
        let language = locale.split(['_', '-', '.', '@']).next().unwrap_or_default().to_lowercase();
        let named = !language.is_empty() && language != "c" && language != "posix";
        if named && !languages.contains(&language) {
            languages.push(language);
        }
    }
    languages
}
