//! The pinned Koma release and the checksums we accept for it.
//!
//! The digests below were taken from GitHub's release metadata for the tag
//! and cross-checked against the project's own `SHA256SUMS.txt`. Upgrading
//! Koma means changing this file deliberately, never following "latest".

use crate::error::{CatalogError, Result};

pub const VERSION_TAG: &str = "v0.4.0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    TarGz,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub sha256: &'static str,
    pub size: u64,
    pub kind: ArchiveKind,
}

impl Asset {
    pub fn url(&self) -> String {
        format!(
            "https://github.com/koma-reader/koma-server/releases/download/{VERSION_TAG}/{}",
            self.name
        )
    }
}

struct Entry {
    os: &'static str,
    arch: &'static str,
    platform: &'static str,
    ext: &'static str,
    kind: ArchiveKind,
    sha256: &'static str,
    size: u64,
}

const TABLE: &[Entry] = &[
    Entry {
        os: "macos",
        arch: "aarch64",
        platform: "aarch64-apple-darwin",
        ext: "tar.gz",
        kind: ArchiveKind::TarGz,
        sha256: "72bff1fc11261946a9f428aa8b18df57edea2ea403b7770c6c032e921d99874c",
        size: 23_522_427,
    },
    Entry {
        os: "windows",
        arch: "aarch64",
        platform: "aarch64-pc-windows-msvc",
        ext: "zip",
        kind: ArchiveKind::Zip,
        sha256: "f392e8644b0010d5fe34e3c5b4f8c1c73d13dab222793546655b5ee02db2488c",
        size: 25_041_001,
    },
    Entry {
        os: "linux",
        arch: "aarch64",
        platform: "aarch64-unknown-linux-gnu",
        ext: "tar.gz",
        kind: ArchiveKind::TarGz,
        sha256: "a3d4212f9dacb2216d5e9dca9028afe1746d6476b5e6097443d830ec1c95c65a",
        size: 24_133_955,
    },
    Entry {
        os: "macos",
        arch: "x86_64",
        platform: "x86_64-apple-darwin",
        ext: "tar.gz",
        kind: ArchiveKind::TarGz,
        sha256: "efaa7650419c481ce2dfd753cfdfda1b35d0b152e83f37702efe6ad30ccc7548",
        size: 26_020_781,
    },
    Entry {
        os: "windows",
        arch: "x86_64",
        platform: "x86_64-pc-windows-msvc",
        ext: "zip",
        kind: ArchiveKind::Zip,
        sha256: "9e44b8a8f7a9c11cbbc30141328bc7bf3467cf25196ba454644ce7b0d77ecff0",
        size: 27_375_804,
    },
    Entry {
        os: "linux",
        arch: "x86_64",
        platform: "x86_64-unknown-linux-gnu",
        ext: "tar.gz",
        kind: ArchiveKind::TarGz,
        sha256: "87744cd2817d0ca5e1137ac21b593bd4fda18476534364c2fe9e8fd0d7b274fe",
        size: 26_442_853,
    },
];

/// The release archive for a platform, using Rust's `OS` / `ARCH` names.
pub fn asset_for(os: &str, arch: &str) -> Result<Asset> {
    TABLE
        .iter()
        .find(|e| e.os == os && e.arch == arch)
        .map(|e| Asset {
            name: format!("koma-server-{VERSION_TAG}-{}.{}", e.platform, e.ext),
            sha256: e.sha256,
            size: e.size,
            kind: e.kind,
        })
        .ok_or_else(|| CatalogError::UnsupportedPlatform(format!("{os}/{arch}")))
}

/// The archive for the machine we are running on.
pub fn current_asset() -> Result<Asset> {
    asset_for(std::env::consts::OS, std::env::consts::ARCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_asset_matches_the_published_name_and_url() {
        let a = asset_for("windows", "x86_64").unwrap();
        assert_eq!(a.name, "koma-server-v0.4.0-x86_64-pc-windows-msvc.zip");
        assert_eq!(a.kind, ArchiveKind::Zip);
        assert_eq!(
            a.url(),
            "https://github.com/koma-reader/koma-server/releases/download/v0.4.0/koma-server-v0.4.0-x86_64-pc-windows-msvc.zip"
        );
    }

    #[test]
    fn every_digest_is_64_lowercase_hex_chars() {
        for e in TABLE {
            assert_eq!(e.sha256.len(), 64);
            assert!(e
                .sha256
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
        }
    }

    #[test]
    fn unknown_platforms_are_reported() {
        assert!(matches!(
            asset_for("linux", "riscv64"),
            Err(CatalogError::UnsupportedPlatform(_))
        ));
    }
}
