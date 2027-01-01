//! Running and talking to a local Koma server.
//!
//! * [`release`]: the pinned Koma version and its checksums
//! * [`provision`]: download, verify and unpack it
//! * [`server`]: start and stop the process (loopback only, password protected)
//! * [`client`]: typed GraphQL calls (extensions, sources, chapters, downloads)
//!
//! Nothing here knows about the UI or the converter.

pub mod api;
pub mod client;
pub mod error;
#[cfg(feature = "fake")]
pub mod fake;
pub mod provision;
pub mod release;
pub mod server;

pub use api::Catalog;
pub use client::{
    Browse, BrowsePage, Chapter, Extension, KomaClient, Limits, MangaDetails, MangaSummary, Source,
};
pub use error::{CatalogError, Result};
pub use provision::{provision, Install, Progress};
pub use server::{RunningServer, ServerConfig};
