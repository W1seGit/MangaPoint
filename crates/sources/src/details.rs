//! Fetch series details and covers using the same source ordering on both desktops.
use catalog::Catalog;
use futures_util::stream::FuturesUnordered;
use futures_util::StreamExt;
use std::{collections::HashSet, time::Duration};

/// A source that has not answered after this long is joined by the next one,
/// so the first picture to arrive wins without asking everyone at once.
const HEDGE_AFTER: Duration = Duration::from_millis(1200);

/// What the sources say about a series, from all of them at once: the first
/// answer that has a description is the one used, and anything it lacks (an
/// author, the genres) is taken from the others that came in by then. Also the
/// cover addresses to try, the best first. Nothing when no source answers.
pub async fn details_race(
    client: &impl Catalog,
    chapters: Vec<(String, i64)>,
    sources: Vec<(i64, Option<String>)>,
) -> (Option<catalog::MangaDetails>, Vec<String>) {
    use futures_util::FutureExt;
    type Asked<'a> = futures_util::future::BoxFuture<'a, Option<catalog::MangaDetails>>;
    let mut asking: FuturesUnordered<Asked<'_>> = FuturesUnordered::new();
    // A chapter downloaded from each source (series downloaded before their
    // sources were kept can only be found this way).
    let mut seen = HashSet::new();
    for (source_id, chapter_id) in chapters {
        if !seen.insert(source_id) || seen.len() > 3 {
            continue;
        }
        asking.push(async move { client.manga_of_chapter(chapter_id).await.ok() }.boxed());
    }
    // Where it was found on each source.
    for (manga_id, _) in sources.iter().take(6) {
        let id = *manga_id;
        asking.push(async move { client.manga_details(id).await.ok() }.boxed());
    }
    let blank = |s: &Option<String>| s.as_deref().is_none_or(|s| s.trim().is_empty());
    let mut merged: Option<catalog::MangaDetails> = None;
    let mut thumbnails: Vec<String> = Vec::new();
    let gather = async {
        while let Some(found) = asking.next().await {
            let Some(d) = found else { continue };
            if let Some(path) = &d.thumbnail_url {
                if !thumbnails.contains(path) {
                    thumbnails.push(path.clone());
                }
            }
            match merged.as_mut() {
                None => merged = Some(d),
                Some(m) => {
                    if blank(&m.description) {
                        m.description = d.description;
                    }
                    if blank(&m.author) {
                        m.author = d.author;
                    }
                    if blank(&m.artist) {
                        m.artist = d.artist;
                    }
                    if m.genre.is_empty() {
                        m.genre = d.genre;
                    }
                    if blank(&m.status) {
                        m.status = d.status;
                    }
                }
            }
            if merged.as_ref().is_some_and(|m| !blank(&m.description)) {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(20), gather).await;
    for (_, thumbnail) in &sources {
        if let Some(path) = thumbnail {
            if !thumbnails.contains(path) {
                thumbnails.push(path.clone());
            }
        }
    }
    (merged, thumbnails)
}

/// Ask for these pictures, best first, and take the first that arrives: the
/// next source is added whenever the ones asked have been quiet for a moment,
/// so a slow one does not hold things up and a quick one is not joined by the
/// rest for nothing.
pub async fn first_picture(client: &impl Catalog, paths: Vec<String>) -> Option<Vec<u8>> {
    let ask = |path: String| async move {
        tokio::time::timeout(Duration::from_secs(15), client.get_bytes(&path))
            .await
            .ok()
            .and_then(Result::ok)
            .filter(|b| crate::check::image_kind(b).is_some())
    };
    let mut waiting = paths.into_iter();
    let mut asking = FuturesUnordered::new();
    if let Some(first) = waiting.next() {
        asking.push(ask(first));
    }
    let overall = tokio::time::sleep(Duration::from_secs(30));
    tokio::pin!(overall);
    loop {
        if asking.is_empty() {
            match waiting.next() {
                Some(next) => asking.push(ask(next)),
                None => return None,
            }
        }
        tokio::select! {
            found = asking.next() => {
                if let Some(Some(bytes)) = found {
                    return Some(bytes);
                }
                // That one failed: the next is tried straight away.
                if let Some(next) = waiting.next() {
                    asking.push(ask(next));
                }
            }
            _ = tokio::time::sleep(HEDGE_AFTER), if waiting.len() > 0 => {
                if let Some(next) = waiting.next() {
                    asking.push(ask(next));
                }
            }
            _ = &mut overall => return None,
        }
    }
}
