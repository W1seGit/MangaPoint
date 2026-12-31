//! Starting positions and Library labels shared by both desktop readers.
use library::{DownloadedChapter, DownloadedSeries, ReadProgress};

// ---- Where to start ---------------------------------------------------------

/// The chapters being read: key and number of pages, in reading order.
pub type ChapterList<'a> = [(&'a str, usize)];

/// Where reading starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub chapter: usize,
    pub page: usize,
    pub scroll: f32,
}

/// Where to start reading. With `wanted` (a chapter the user picked) that
/// chapter, resumed where they left it if that was the last one read;
/// otherwise where they left off, moving on to the next chapter when the last
/// one was finished; otherwise the first chapter that has not been read; a
/// series never read starts at its beginning. Progress for chapters that are
/// not there is ignored. `None` only when there are no chapters.
pub fn start_place(chapters: &ChapterList<'_>, progress: Option<&ReadProgress>, wanted: Option<&str>) -> Option<Start> {
    if chapters.is_empty() {
        return None;
    }
    let index_of = |key: &str| chapters.iter().position(|(k, _)| *k == key);
    let begin = |chapter: usize| Start { chapter, page: 0, scroll: 0.0 };
    let resume = |chapter: usize, p: &ReadProgress| Start {
        chapter,
        page: p.page.min(chapters[chapter].1.saturating_sub(1)),
        scroll: if p.scroll.is_finite() { p.scroll.clamp(0.0, 1.0) } else { 0.0 },
    };
    if let Some(key) = wanted {
        let at = index_of(key)?;
        return Some(match progress {
            Some(p) if p.chapter.as_deref() == Some(key) => resume(at, p),
            _ => begin(at),
        });
    }
    let Some(p) = progress else {
        return Some(begin(0));
    };
    if let Some(at) = p.chapter.as_deref().and_then(index_of) {
        let last = chapters[at].1.saturating_sub(1);
        let finished = p.is_read(chapters[at].0) && p.page >= last;
        if !finished {
            return Some(resume(at, p));
        }
        // That chapter is done: carry on with the next, if there is one.
        return Some(match (at + 1 < chapters.len()).then_some(at + 1) {
            Some(next) => begin(next),
            None => resume(at, p),
        });
    }
    let first_unread = chapters.iter().position(|(k, _)| !p.is_read(k)).unwrap_or(0);
    Some(begin(first_unread))
}

/// What a series card in the Library offers.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadButton {
    /// "Read", or "Continue · Ch. 12".
    pub label: String,
    /// How much of the series is read, 0.0 to 1.0, for the thin bar; `None`
    /// when nothing has been read.
    pub fraction: Option<f32>,
    /// The chapter to open.
    pub chapter: String,
}

/// "Ch. 12" for a numbered chapter, its name otherwise.
pub fn chapter_label(chapter: &DownloadedChapter) -> String {
    match chapter.number {
        Some(n) if n.fract().abs() < 0.0005 => format!("Ch. {}", n.round() as i64),
        Some(n) => format!("Ch. {}", format!("{n:.3}").trim_end_matches('0').trim_end_matches('.')),
        None if !chapter.name.trim().is_empty() => chapter.name.trim().to_string(),
        None => chapter.key.clone(),
    }
}

/// The reading button of a series' card: `None` for a series with nothing
/// downloaded.
pub fn read_button(series: &DownloadedSeries, progress: Option<&ReadProgress>) -> Option<ReadButton> {
    let first = series.chapters.first()?;
    let list: Vec<(&str, usize)> = series.chapters.iter().map(|c| (c.key.as_str(), c.pages)).collect();
    let started = progress.is_some_and(|p| p.last_read_at > 0 || !p.chapters.is_empty());
    if !started {
        return Some(ReadButton { label: "Read".into(), fraction: None, chapter: first.key.clone() });
    }
    let start = start_place(&list, progress, None)?;
    let chapter = &series.chapters[start.chapter];
    Some(ReadButton {
        label: format!("Continue · {}", chapter_label(chapter)),
        fraction: Some(read_fraction(series, progress)),
        chapter: chapter.key.clone(),
    })
}

/// How much of a series has been read: whole chapters count one each, the
/// chapter in progress by how far into it the reader is.
pub fn read_fraction(series: &DownloadedSeries, progress: Option<&ReadProgress>) -> f32 {
    let Some(p) = progress else { return 0.0 };
    if series.chapters.is_empty() {
        return 0.0;
    }
    let mut done = 0.0f32;
    for c in &series.chapters {
        if p.is_read(&c.key) {
            done += 1.0;
        } else if p.chapter.as_deref() == Some(c.key.as_str()) && c.pages > 0 {
            done += ((p.page + 1) as f32 / c.pages as f32).min(1.0) * 0.99;
        }
    }
    (done / series.chapters.len() as f32).clamp(0.0, 1.0)
}
