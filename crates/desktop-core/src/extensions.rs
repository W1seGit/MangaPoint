//! Shared ordering, presentation and filtering for the desktop source store.
use catalog::Extension;
pub const VISIBLE: usize = 60;

/// The catalog orders the results. Only retain indices for the visible
/// part, and count the remainder without cloning the full extension list.
pub fn candidates(all: &[Extension], query: &str, lang: &str, adult: bool) -> (Vec<usize>, usize) {
    let query = query.trim().to_lowercase();
    let mut matches = all
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_installed)
        .filter(|(_, e)| lang.is_empty() || e.lang == lang || e.lang == "all")
        .filter(|(_, e)| adult || !e.is_nsfw)
        .filter(|(_, e)| query.is_empty() || e.name.to_lowercase().contains(&query))
        .map(|(i, _)| i);
    let visible: Vec<_> = matches.by_ref().take(VISIBLE).collect();
    let count = visible.len() + matches.count();
    (visible, count)
}

pub fn languages(all: &[Extension]) -> Vec<String> {
    let mut langs: Vec<_> = all
        .iter()
        .filter(|e| !e.is_installed)
        .map(|e| e.lang.as_str())
        .collect();
    langs.sort_unstable();
    langs.dedup();
    langs.into_iter().map(str::to_string).collect()
}

/// The first letter of a name, for the round badge before it.
pub fn initial_of(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into())
}

/// A language code as its name when it is a common one.
pub fn lang_name(code: &str) -> String {
    let name = match code {
        "all" => "Multiple languages",
        "en" => "English",
        "ja" => "Japanese",
        "ko" => "Korean",
        "zh" | "zh-hans" => "Chinese",
        "zh-hant" => "Chinese (traditional)",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "it" => "Italian",
        "pt" | "pt-br" => "Portuguese",
        "ru" => "Russian",
        "id" => "Indonesian",
        "tr" => "Turkish",
        "ar" => "Arabic",
        "th" => "Thai",
        "vi" => "Vietnamese",
        "pl" => "Polish",
        _ => return code.to_string(),
    };
    format!("{name} ({code})")
}

/// `https://www.example.org/path` as `example.org`.
pub fn host_of(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_end_matches('/')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_and_safety_filters_preserve_order_and_count_more_than_sixty() {
        let entry = |name: &str, lang: &str, adult, installed| Extension {
            name: name.into(),
            lang: lang.into(),
            pkg_name: format!("{lang}.{name}"),
            is_nsfw: adult,
            is_installed: installed,
            has_update: false,
        };
        let mut list = vec![
            entry("Garden", "en", false, true),
            entry("Quiet Garden", "ja", false, false),
            entry("Garden Two", "all", false, false),
            entry("Garden One", "en", false, false),
            entry("Garden After Dark", "en", true, false),
        ];
        list.extend((1..=80).map(|i| entry(&format!("Shelf {i}"), "en", false, false)));
        assert_eq!(languages(&list), ["all", "en", "ja"]);
        assert_eq!(initial_of(" : écho"), "É");
        assert_eq!(host_of("https://www.example.org/path/"), "example.org/path");
        assert_eq!(lang_name("ja"), "Japanese (ja)");
        assert_eq!(candidates(&list, " GArdEN ", "en", false), (vec![2, 3], 2));
        assert_eq!(candidates(&list, "garden", "", true), (vec![1, 2, 3, 4], 4));
        assert_eq!(candidates(&list, "", "en", false).0.len(), 60);
        assert_eq!(candidates(&list, "", "en", false).1, 82);
    }
}
