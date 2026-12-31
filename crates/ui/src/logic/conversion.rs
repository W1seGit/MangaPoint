//! Page conversion decisions shared across the desktop and web renderers.
use converter::process::{CropMode, Layout, PageZoom, SpreadMode, StripCut, ZoomMode};
use converter::xtc::ReadDirection;
use converter::Dither;
use library::{ConversionSettings, Orientation};

/// What the zoom box can hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ZoomPick {
    /// The whole page.
    Fit,
    /// As wide as the space allows.
    Width,
    Percent(u16),
}

impl ZoomPick {
    /// What the box shows.
    pub fn label(self) -> String {
        match self {
            ZoomPick::Fit => "Fit page".to_string(),
            ZoomPick::Width => "Fit width".to_string(),
            ZoomPick::Percent(percent) => format!("{percent}%"),
        }
    }

    /// What was typed in the box: "125", "125%", "fit", "fit width", held to
    /// `min..=max` percent. `None` when it is not a zoom.
    pub fn parse(text: &str, min: u16, max: u16) -> Option<ZoomPick> {
        let text = text.trim().to_lowercase();
        if text.contains("width") {
            return Some(ZoomPick::Width);
        }
        if text.starts_with("fit") {
            return Some(ZoomPick::Fit);
        }
        let number: u32 = text.trim_end_matches('%').trim().parse().ok()?;
        Some(ZoomPick::Percent(
            number.clamp(u32::from(min), u32::from(max)) as u16,
        ))
    }
}

/// The converter's zoom as the zoom menu shows it, and back.
pub fn zoom_pick(zoom: PageZoom) -> ZoomPick {
    match zoom.clamped() {
        PageZoom::Fit => ZoomPick::Fit,
        PageZoom::Width => ZoomPick::Width,
        PageZoom::Percent(p) => ZoomPick::Percent(p),
    }
}

pub fn layout_summary(c: &ConversionSettings) -> String {
    let layout = match c.layout {
        Layout::Auto => "Automatic",
        Layout::Manga => "Manga pages",
        Layout::Webtoon => "Long strip",
    };
    let way = if c.orientation == Orientation::Landscape {
        "Landscape"
    } else {
        "Portrait"
    };
    let direction = if c.direction == ReadDirection::RightToLeft {
        "Right to left"
    } else {
        "Left to right"
    };
    format!("{layout} · {way} · {direction}")
}

pub fn spreads_summary(c: &ConversionSettings) -> String {
    let spread = match c.spread {
        SpreadMode::Split => "Split",
        SpreadMode::Rotate => "Rotate",
        SpreadMode::Fit => "Fit",
    };
    let mut text = format!("{spread} · {}", zoom_pick(c.zoom).label());
    if !c.zoom.is_fit() && c.zoom_mode == ZoomMode::Crop {
        text.push_str(" cropped");
    }
    if c.guide_arrows {
        text.push_str(" · arrows");
    }
    text
}

pub fn crop_summary(c: &ConversionSettings, manual: bool) -> String {
    if manual {
        "Manual crop"
    } else if c.crop == CropMode::Margins {
        "Trim margins"
    } else {
        "Keep whole"
    }
    .to_string()
}

pub fn look_summary(c: &ConversionSettings) -> String {
    let shading = match c.dither {
        Dither::FloydSteinberg => "Smooth",
        Dither::Atkinson => "High contrast",
        Dither::Ordered => "Patterned",
        Dither::Threshold => "No shading",
    };
    format!("Contrast {} · {shading}", c.contrast)
}

/// Title, hint, illustration name and selection for one page choice.
pub type Tile = (&'static str, &'static str, &'static str, bool);

pub fn layout_tiles(c: &ConversionSettings) -> [Tile; 3] {
    [
        (
            "Automatic",
            "Detect each image",
            "auto",
            c.layout == Layout::Auto,
        ),
        (
            "Manga pages",
            "One image per page",
            "pages",
            c.layout == Layout::Manga,
        ),
        (
            "Long strip",
            "Screen-sized slices",
            "strip",
            c.layout == Layout::Webtoon,
        ),
    ]
}
pub fn select_layout(s: &mut ConversionSettings, v: &str) {
    s.layout = match v {
        "pages" => Layout::Manga,
        "strip" => Layout::Webtoon,
        _ => Layout::Auto,
    }
}

pub fn cut_tiles(c: &ConversionSettings) -> [Tile; 2] {
    [
        (
            "Repeat rows",
            "Nothing is cut off",
            "cutrepeat",
            c.strip_cut == StripCut::Overlap,
        ),
        (
            "Quiet spot",
            "Cut where little is drawn",
            "cutquiet",
            c.strip_cut == StripCut::Quiet,
        ),
    ]
}
pub fn select_cut(s: &mut ConversionSettings, v: &str) {
    s.strip_cut = if v == "cutrepeat" {
        StripCut::Overlap
    } else {
        StripCut::Quiet
    }
}

pub fn spread_tiles(c: &ConversionSettings) -> [Tile; 3] {
    [
        (
            "Split",
            "Two reader pages",
            "split",
            c.spread == SpreadMode::Split,
        ),
        (
            "Rotate",
            "Turn sideways",
            "rotate",
            c.spread == SpreadMode::Rotate,
        ),
        (
            "Fit",
            "Keep spread together",
            "fit",
            c.spread == SpreadMode::Fit,
        ),
    ]
}
pub fn select_spread(s: &mut ConversionSettings, v: &str) {
    s.spread = match v {
        "rotate" => SpreadMode::Rotate,
        "fit" => SpreadMode::Fit,
        _ => SpreadMode::Split,
    }
}

pub fn direction_tiles(c: &ConversionSettings) -> [Tile; 2] {
    [
        (
            "Right to left",
            "Manga",
            "rtl",
            c.direction == ReadDirection::RightToLeft,
        ),
        (
            "Left to right",
            "Comics / manhwa",
            "ltr",
            c.direction == ReadDirection::LeftToRight,
        ),
    ]
}
pub fn select_direction(s: &mut ConversionSettings, v: &str) {
    s.direction = if v == "ltr" {
        ReadDirection::LeftToRight
    } else {
        ReadDirection::RightToLeft
    }
}

pub fn orientation_tiles(c: &ConversionSettings) -> [Tile; 2] {
    [
        (
            "Portrait",
            "Reader held upright",
            "portrait",
            c.orientation == Orientation::Portrait,
        ),
        (
            "Landscape",
            "Reader held sideways",
            "landscape",
            c.orientation == Orientation::Landscape,
        ),
    ]
}
pub fn select_orientation(s: &mut ConversionSettings, v: &str) {
    s.orientation = if v == "landscape" {
        Orientation::Landscape
    } else {
        Orientation::Portrait
    };
    // A wide page already fits a sideways screen, so cutting a
    // spread in two is rarely wanted there. Only the choice made
    // here; the spread setting can still be changed afterwards.
    if s.orientation == Orientation::Landscape && s.spread == SpreadMode::Split {
        s.spread = SpreadMode::Fit;
    }
}

pub fn shade_tiles(c: &ConversionSettings) -> [Tile; 4] {
    [
        (
            "Smooth",
            "Floyd-Steinberg",
            "smooth",
            c.dither == Dither::FloydSteinberg,
        ),
        (
            "High contrast",
            "Atkinson",
            "atkinson",
            c.dither == Dither::Atkinson,
        ),
        (
            "Patterned",
            "Ordered",
            "ordered",
            c.dither == Dither::Ordered,
        ),
        (
            "None",
            "Crisp line art",
            "none",
            c.dither == Dither::Threshold,
        ),
    ]
}
pub fn select_shade(s: &mut ConversionSettings, v: &str) {
    s.dither = match v {
        "atkinson" => Dither::Atkinson,
        "ordered" => Dither::Ordered,
        "none" => Dither::Threshold,
        _ => Dither::FloydSteinberg,
    }
}

/// Help shown alongside each converter option.
pub mod help {
    pub const QUIET: &str = "Each page ends at the quietest row near its bottom: a gap, a panel edge or a flat area. No row is shown twice, but a page can end a little early and cut a drawing off.";
    pub const REPEAT: &str = "Each page ends at the full screen height, and its last rows repeat at the top of the next page, so nothing is cut off.";
    pub const OVERLAP: &str = "How much of the last screen repeats at the top of the next, so you don't lose your place.";
    pub const LANDSCAPE: &str = "Pages are made wide, for a reader held sideways. For XTC and XTCH, turn the reader counter-clockwise so the top of the page is on its right. An EPUB or CBZ has wide pictures, and the reader's own rotation shows them.";
    pub const PORTRAIT: &str = "Pages are made tall, for a reader held upright.";
    pub const ZOOM: &str = "Fit page shows the whole page. Fit width fills the screen width, so a tall page takes several screens. Or choose or type a percentage from 100 to 300 to zoom in. Cut into pieces shows the zoomed page as several screens in reading order, so nothing is lost. Crop to centre shows one screen from the middle and cuts the edges off. Long strips always fit the screen width.";
    pub const ARROWS: &str = "Draws a small arrow in the bottom corner of a page that carries on onto the next one: the first half of a split double page, or a screen of a zoomed page. It points the way the next page lies, so it is clear how the page was cut. The last page of each has none.";
    pub const CROP: &str = "Manual cuts the edges: with percentages, or with handles on the page in the editor, for one page, a chapter or the whole series.";
    pub const SENSITIVITY: &str = "Higher notices fainter marks, so it trims less. Lower trims harder.";
    pub const BORDER: &str = "Space left around the art after trimming.";
    pub const MARGINS: &str = "Removes the same strip from every page before trimming. Handy for watermarks and site banners.";
    pub const CONTRAST: &str = "50 leaves the page as it is. A little higher (55) usually looks better on e-paper.";
    pub const SHADING: &str = "How grays are drawn with the few shades the reader has. The smoother the shading, the bigger the file, most of all in an EPUB: 'None' makes the smallest EPUB (about a third of Smooth), 'Smooth' the biggest.";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_group_says_what_is_chosen_inside_it() {
        let mut c = ConversionSettings::default();
        assert_eq!(layout_summary(&c), "Automatic · Portrait · Right to left");
        c.layout = Layout::Webtoon;
        c.orientation = Orientation::Landscape;
        c.direction = ReadDirection::LeftToRight;
        assert_eq!(layout_summary(&c), "Long strip · Landscape · Left to right");
        assert_eq!(spreads_summary(&c), "Split · Fit page");
        c.zoom = PageZoom::Percent(150);
        c.zoom_mode = ZoomMode::Crop;
        c.guide_arrows = true;
        assert_eq!(spreads_summary(&c), "Split · 150% cropped · arrows");
        c.crop = CropMode::Margins;
        assert_eq!(crop_summary(&c, false), "Trim margins");
        assert_eq!(crop_summary(&c, true), "Manual crop");
        c.crop = CropMode::Full;
        assert_eq!(crop_summary(&c, false), "Keep whole");
        assert_eq!(look_summary(&c), "Contrast 55 · Smooth");
    }

    #[test]
    fn typed_zooms_are_understood() {
        assert_eq!(
            ZoomPick::parse("125", 25, 400),
            Some(ZoomPick::Percent(125))
        );
        assert_eq!(
            ZoomPick::parse(" 90 % ", 25, 400),
            Some(ZoomPick::Percent(90))
        );
        assert_eq!(ZoomPick::parse("Fit page", 25, 400), Some(ZoomPick::Fit));
        assert_eq!(ZoomPick::parse("fit width", 25, 400), Some(ZoomPick::Width));
        assert_eq!(ZoomPick::parse("1", 25, 400), Some(ZoomPick::Percent(25)));
        assert_eq!(
            ZoomPick::parse("99999", 25, 400),
            Some(ZoomPick::Percent(400))
        );
        assert_eq!(ZoomPick::parse("big", 25, 400), None);
        assert_eq!(
            ZoomPick::parse("150", 100, 300),
            Some(ZoomPick::Percent(150))
        );
        assert_eq!(
            ZoomPick::parse("20", 100, 300),
            Some(ZoomPick::Percent(100))
        );
        assert_eq!(ZoomPick::Width.label(), "Fit width");
        assert_eq!(ZoomPick::Percent(150).label(), "150%");
    }
}
