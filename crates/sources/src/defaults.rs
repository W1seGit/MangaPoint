//! The sources offered on first run.
//!
//! The built-in store offers signed WebAssembly packages for Koma.
//! Custom stores can also supply APKs via Koma's optional Java bridge.

/// Third-party extension store. Users choose which sources to install.
pub const WASM_INDEX: &str = "https://wasm-sources.github.io/extensions/index.json";

/// Every Mihon extension package starts with this.
pub const EXTENSION_PREFIX: &str = "eu.kanade.tachiyomi.extension.";

/// Shown whenever the user adds a store or installs an extension by hand.
pub const EXTENSION_TRUST_WARNING: &str = "Extensions are programs written by third parties. \
Only add stores and install extensions from people you trust.";

#[derive(Debug, PartialEq, Eq)]
pub struct DefaultSource {
    /// Extension id without the common prefix, e.g. `en.mangapill`.
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// The website it reads from.
    pub site: &'static str,
    /// A title this source is known to carry, used by the test as an extra
    /// check that search returns sensible results.
    pub reference_title: Option<&'static str>,
}

impl DefaultSource {
    /// The full extension package name Koma knows it by.
    pub fn pkg_name(&self) -> String {
        format!("{EXTENSION_PREFIX}{}", self.id)
    }
}

pub const DEFAULTS: &[DefaultSource] = &[
    DefaultSource {
        id: "all.mangadex",
        site: "https://mangadex.org",
        name: "MangaDex",
        description: "Huge community catalog. Licensed series often have only a few chapters.",
        reference_title: Some("One Piece"),
    },
    DefaultSource {
        id: "all.mangafire",
        site: "https://mangafire.to",
        name: "MangaFire",
        description: "Very large catalog with complete chapter lists for popular series.",
        reference_title: Some("One Piece"),
    },
    DefaultSource {
        id: "en.mangapill",
        site: "https://mangapill.com",
        name: "MangaPill",
        description: "Large catalog, fast to search and download.",
        reference_title: Some("One Piece"),
    },
    DefaultSource {
        id: "en.mangabuddy",
        site: "https://mangabuddy.com",
        name: "MangaK",
        description: "Large catalog (MangaBuddy). Fast.",
        reference_title: Some("One Piece"),
    },
    DefaultSource {
        id: "en.mangakatana",
        site: "https://mangakatana.com",
        name: "MangaKatana",
        description: "Large catalog. Works, but downloads can be slow.",
        reference_title: Some("One Piece"),
    },
    DefaultSource {
        id: "en.asurascans",
        site: "https://asuracomic.net",
        name: "Asura Scans",
        description: "Popular action and fantasy manhwa.",
        reference_title: None,
    },
    DefaultSource {
        id: "en.flamecomics",
        site: "https://flamecomics.xyz",
        name: "Flame Comics",
        description: "Manhwa and webcomics.",
        reference_title: None,
    },
    DefaultSource {
        id: "all.mangaplus",
        site: "https://mangaplus.shueisha.co.jp",
        name: "MANGA Plus by SHUEISHA",
        description: "Official Shueisha releases. Only the newest chapters of each series.",
        reference_title: Some("One Piece"),
    },
    DefaultSource {
        id: "all.webtoons",
        site: "https://www.webtoons.com",
        name: "Webtoons.com",
        description: "Official webcomics.",
        reference_title: None,
    },
];

pub fn find(id: &str) -> Option<&'static DefaultSource> {
    DEFAULTS.iter().find(|d| d.id == id)
}

/// The default whose extension package is `pkg_name`.
pub fn find_by_pkg(pkg_name: &str) -> Option<&'static DefaultSource> {
    pkg_name.strip_prefix(EXTENSION_PREFIX).and_then(find)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_names_are_filled_in() {
        for (i, a) in DEFAULTS.iter().enumerate() {
            assert!(!a.name.is_empty() && !a.description.is_empty());
            for b in &DEFAULTS[i + 1..] {
                assert_ne!(a.id, b.id);
            }
        }
    }

    #[test]
    fn package_names_round_trip() {
        let d = find("en.mangapill").unwrap();
        assert_eq!(d.pkg_name(), "eu.kanade.tachiyomi.extension.en.mangapill");
        assert_eq!(find_by_pkg(&d.pkg_name()), Some(d));
        assert_eq!(find_by_pkg("com.other.extension"), None);
    }
}
