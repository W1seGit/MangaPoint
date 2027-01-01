//! Live end-to-end check against a real Koma (needs network).
//!
//!   cargo run -p catalog --example smoke -- <work-dir> [--engine-only | <source-suffix>]
//!
//! Provisions Koma into `<work-dir>/koma`, starts it with data in
//! `<work-dir>/data`, installs the starter sources and, for each, runs the
//! checks a source needs to pass: popular list, search, chapter list, page
//! list, and fetching one real page image.

use catalog::release::current_asset;
use catalog::{provision, Browse, CatalogError, Progress, RunningServer, ServerConfig};
use std::path::PathBuf;
use std::time::Instant;

/// Signed WebAssembly store used by the desktop apps.
const STORE: &str = "https://wasm-sources.github.io/extensions/index.json";

/// (display name, extension package suffix)
const STARTERS: &[(&str, &str)] = &[
    ("MangaDex", "all.mangadex"),
    ("MangaFire", "all.mangafire"),
    ("MangaPlus", "all.mangaplus"),
    ("Webtoons", "all.webtoons"),
    ("MangaPill", "en.mangapill"),
    ("MangaBuddy", "en.mangabuddy"),
    ("MangaKatana", "en.mangakatana"),
    ("Asura Scans", "en.asurascans"),
    ("Flame Comics", "en.flamecomics"),
];

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("\nFAILED: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let work: PathBuf = args
        .next()
        .ok_or("usage: smoke <work-dir> [--engine-only | <source-suffix>]")?
        .into();

    let only = args.next();
    let work = std::path::absolute(work)?;
    println!("== provisioning Koma");
    let asset = current_asset()?;
    let mut last_pct = 101;
    let install = provision(&work.join("koma"), &asset, |p| match p {
        Progress::Downloading {
            done,
            total: Some(t),
        } => {
            let pct = (done * 100 / t) as i32;
            if pct / 10 != last_pct / 10 {
                println!("   downloading {pct}%");
                last_pct = pct;
            }
        }
        Progress::Verifying => println!("   verifying checksum"),
        Progress::Extracting => println!("   extracting"),
        _ => {}
    })
    .await?;
    println!("   binary: {}", install.executable.display());

    println!("== starting server");
    let config = ServerConfig {
        install,
        data_dir: work.join("data"),
    };
    let t = Instant::now();
    let server = RunningServer::start(&config).await?;
    let info = server.client.about().await?;
    println!(
        "   {} {} on 127.0.0.1:{} ready in {:.1}s",
        info.name,
        info.version,
        server.port,
        t.elapsed().as_secs_f32()
    );

    assert_eq!(info.name, "Koma-Server");
    assert_eq!(info.version, catalog::release::VERSION_TAG);
    let settings: serde_json::Value = server
        .client
        .query("{ settings { kcefEnabled } }")
        .await?;
    assert_eq!(settings["settings"]["kcefEnabled"], false);
    println!("== security checks");
    let anon = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{}/api/graphql", server.port))
        .json(&serde_json::json!({"query": "{ aboutServer { name } }"}))
        .send()
        .await?;
    println!("   request without password -> HTTP {}", anon.status());
    assert_eq!(
        anon.status().as_u16(),
        401,
        "server must reject unauthenticated requests"
    );
    println!("== extensions");
    server.client.add_extension_store(STORE).await?;
    let extensions = server.client.fetch_extensions().await?;
    println!("   {} extensions available from the repo", extensions.len());
    // Koma reports a repo it cannot read as an empty list, not an error.
    assert!(
        extensions.len() > 100,
        "the extension repo did not load; see the server log"
    );
    for (name, suffix) in STARTERS {
        if only.as_deref().is_some_and(|s| s != *suffix) {
            continue;
        }
        let pkg = format!("eu.kanade.tachiyomi.extension.{suffix}");
        if extensions.iter().any(|e| e.pkg_name == pkg) {
            server.client.install_extension(&pkg).await?;
        } else {
            println!("   {name}: NOT IN REPO ({pkg})");
        }
    }
    let sources = server.client.list_sources().await?;

    if only.as_deref() == Some("--engine-only") {
        server.stop().await?;
        return Ok(());
    }
    println!("== per-source check (popular -> search -> chapters -> pages -> image)");
    let mut passed = 0;
    for (name, suffix) in STARTERS {
        if only.as_deref().is_some_and(|s| s != *suffix) {
            continue;
        }
        // Match the source by its extension: sources are named after it.
        let pkg_name = extensions
            .iter()
            .find(|e| e.pkg_name.ends_with(suffix))
            .map(|e| e.name.clone());
        let Some(pkg_name) = pkg_name else { continue };
        let Some(source) = sources
            .iter()
            .find(|s| s.name == pkg_name && (s.lang == "en" || s.lang == "all"))
        else {
            println!("{name:<14} no matching source after install");
            continue;
        };
        match check_source(&server, &source.id).await {
            Ok(summary) => {
                passed += 1;
                println!("{name:<14} PASS  {summary}");
            }
            Err(e) => println!("{name:<14} FAIL  {}", describe(&e)),
        }
    }
    println!("\n{passed} sources passed");
    server.stop().await?;
    if passed == 0 {
        return Err("No sources passed".into());
    }

    Ok(())
}

async fn check_source(server: &RunningServer, source_id: &str) -> Result<String, CatalogError> {
    let c = &server.client;
    let t = Instant::now();
    let popular = c.browse(source_id, &Browse::Popular, 1).await?;
    let first = popular
        .mangas
        .first()
        .ok_or_else(|| CatalogError::BadResponse("popular list is empty".into()))?;
    let found = c
        .browse(source_id, &Browse::Search(first.title.clone()), 1)
        .await?;
    if !found.mangas.iter().any(|m| m.title == first.title) {
        return Err(CatalogError::BadResponse(format!(
            "search did not return '{}'",
            first.title
        )));
    }
    // Prefer a series with several chapters so the page check is meaningful.
    let mut chapters = Vec::new();
    let mut chosen = first;
    for m in popular.mangas.iter().take(5) {
        let ch = c.fetch_chapters(m.id).await?;
        if ch.len() > chapters.len() {
            chapters = ch;
            chosen = m;
        }
        if chapters.len() >= 5 {
            break;
        }
    }
    let chapter = chapters
        .last()
        .ok_or_else(|| CatalogError::BadResponse("no chapters".into()))?;
    let pages = c.chapter_pages(chapter.id).await?;
    let first_page = pages
        .first()
        .ok_or_else(|| CatalogError::BadResponse("chapter has no pages".into()))?;
    let bytes = c.get_bytes(first_page).await?;
    let kind = image_kind(&bytes).ok_or_else(|| {
        CatalogError::BadResponse(format!(
            "first page is not an image ({} bytes)",
            bytes.len()
        ))
    })?;
    Ok(format!(
        "{} popular, '{}' {} chapters, {} pages, page 1 = {} {} KB  ({:.1}s)",
        popular.mangas.len(),
        chosen.title.chars().take(24).collect::<String>(),
        chapters.len(),
        pages.len(),
        kind,
        bytes.len() / 1024,
        t.elapsed().as_secs_f32()
    ))
}

fn describe(e: &CatalogError) -> String {
    match e {
        CatalogError::UnsupportedWebView => "incompatible WebView source".into(),
        CatalogError::NeedsFlareSolverr => "needs FlareSolverr (as designed)".into(),
        other => other.to_string(),
    }
}

fn image_kind(b: &[u8]) -> Option<&'static str> {
    match b {
        [0xFF, 0xD8, 0xFF, ..] => Some("JPEG"),
        [0x89, b'P', b'N', b'G', ..] => Some("PNG"),
        [b'G', b'I', b'F', ..] => Some("GIF"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("WebP"),
        _ => None,
    }
}
