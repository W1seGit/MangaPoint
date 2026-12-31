//! Drive status and transfer help shared by the native and original editors.
use library::OutputFormat;

/// What to tell about the place the reader is expected at.
#[derive(Debug, PartialEq, Eq)]
pub enum UsbStatus {
    /// It is one of the drives plugged in now (the index in the list).
    Found(usize),
    /// A folder or drive chosen by hand that is there, but not a plugged-in drive.
    Elsewhere,
    /// Chosen, but not there: unplugged, or not mounted.
    Gone,
    /// Nothing chosen yet and nothing found.
    Looking,
}

/// `chosen_exists` says whether the chosen place is there; it is looked at
/// away from the UI thread, as a sleeping drive would stall the
/// screen.
pub fn usb_status(
    chosen: Option<&std::path::Path>,
    found: &[pipeline::export::Drive],
    chosen_exists: bool,
) -> UsbStatus {
    match chosen {
        None => UsbStatus::Looking,
        Some(path) => match found.iter().position(|d| d.mount == path) {
            Some(i) => UsbStatus::Found(i),
            None if chosen_exists => UsbStatus::Elsewhere,
            None => UsbStatus::Gone,
        },
    }
}

pub const USB_HELP: &str = "Plug the reader in with USB (drive mode), or put its SD card in this computer. It shows up in the box by itself. With more than one drive, Choose picks the one to use.";
pub const WIFI_HELP: &str = "Switch on the reader's Wi-Fi file transfer, then type the address it shows. Test checks that it answers.";

/// What a format is, shown behind its question mark.
pub fn format_help(output: OutputFormat) -> &'static str {
    match output {
        OutputFormat::Xtc => "Black and white pages, made for the Xteink readers. The smallest files, and the quickest to open and turn. The one to pick if you are not sure.",
        OutputFormat::Xtch => "Four grays instead of two, also for the Xteink readers. Files are twice the size, and the reader is slower and laggier with them, so it is the less recommended choice.",
        OutputFormat::Epub => "An ordinary e-book that nearly every reader opens: Kindle (through Send to Kindle), Kobo, Boox, PocketBook, and the Xteink too. Each page is a picture the size of the reader's screen, made as small as it can be. Long series are cut into parts of 800 pages.",
        OutputFormat::Cbz => "A comic book archive. It carries the series, the author, the genres, the reading direction and a list of chapters, which comic readers show. Kobo, PocketBook, many Boox readers and KOReader open it; Kindle does not. Pages are pictures the size of the reader's screen.",
    }
}

/// What a format of the pages-as-they-are books is.
pub fn original_format_help(format: pipeline::OriginalFormat) -> &'static str {
    match format {
        pipeline::OriginalFormat::Cbz => "A comic book archive of the pages exactly as downloaded, in color, with the series, author, genres, reading direction and chapters. Comic readers on phones and tablets open it.",
        pipeline::OriginalFormat::Pdf => "One PDF of the pages exactly as downloaded, in color, each page the size of its picture, with a list of chapters. Any phone, tablet or computer opens it. JPEG pages go in untouched.",
    }
}
