//! The operations the rest of the app needs from a manga catalog.
//!
//! [`KomaClient`] is the real implementation. Everything above this
//! crate (sources, search, pipeline) talks to the trait, which keeps that
//! logic testable without a server and lets another backend be added later.

use crate::client::{Browse, BrowsePage, Chapter, Extension, KomaClient, MangaDetails, Source};
use crate::error::Result;
use async_trait::async_trait;

#[async_trait]
pub trait Catalog: Send + Sync {
    /// Refresh and list the extensions offered by the configured stores.
    async fn fetch_extensions(&self) -> Result<Vec<Extension>>;
    async fn install_extension(&self, pkg_name: &str) -> Result<()>;
    async fn uninstall_extension(&self, pkg_name: &str) -> Result<()>;
    async fn add_extension_store(&self, index_url: &str) -> Result<()>;
    /// Sources provided by the installed extensions.
    async fn list_sources(&self) -> Result<Vec<Source>>;
    async fn browse(&self, source_id: &str, kind: &Browse, page: u32) -> Result<BrowsePage>;
    async fn fetch_chapters(&self, manga_id: i64) -> Result<Vec<Chapter>>;
    /// The series a chapter belongs to, with its description and cover.
    async fn manga_of_chapter(&self, chapter_id: i64) -> Result<MangaDetails>;
    /// A series by its id, with its description and cover.
    async fn manga_details(&self, manga_id: i64) -> Result<MangaDetails>;
    /// Paths of the page images of a chapter, usable with [`Catalog::get_bytes`].
    async fn chapter_pages(&self, chapter_id: i64) -> Result<Vec<String>>;
    /// Fetch a page image or cover by the path the catalog gave out.
    async fn get_bytes(&self, path: &str) -> Result<Vec<u8>>;
}

#[async_trait]
impl Catalog for KomaClient {
    async fn fetch_extensions(&self) -> Result<Vec<Extension>> {
        KomaClient::fetch_extensions(self).await
    }
    async fn install_extension(&self, pkg_name: &str) -> Result<()> {
        KomaClient::install_extension(self, pkg_name).await
    }
    async fn uninstall_extension(&self, pkg_name: &str) -> Result<()> {
        KomaClient::uninstall_extension(self, pkg_name).await
    }
    async fn add_extension_store(&self, index_url: &str) -> Result<()> {
        KomaClient::add_extension_store(self, index_url).await
    }
    async fn list_sources(&self) -> Result<Vec<Source>> {
        KomaClient::list_sources(self).await
    }
    async fn browse(&self, source_id: &str, kind: &Browse, page: u32) -> Result<BrowsePage> {
        KomaClient::browse(self, source_id, kind, page).await
    }
    async fn fetch_chapters(&self, manga_id: i64) -> Result<Vec<Chapter>> {
        KomaClient::fetch_chapters(self, manga_id).await
    }
    async fn manga_of_chapter(&self, chapter_id: i64) -> Result<MangaDetails> {
        KomaClient::manga_of_chapter(self, chapter_id).await
    }
    async fn manga_details(&self, manga_id: i64) -> Result<MangaDetails> {
        KomaClient::manga_details(self, manga_id).await
    }
    async fn chapter_pages(&self, chapter_id: i64) -> Result<Vec<String>> {
        KomaClient::chapter_pages(self, chapter_id).await
    }
    async fn get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        KomaClient::get_bytes(self, path).await
    }
}
