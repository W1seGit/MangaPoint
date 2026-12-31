/// The other edge of a screen when one edge is typed and the shape is kept.
fn keep_shape(typed: f64, old_typed: f64, old_other: f64) -> f64 {
    if old_typed <= 0.0 {
        return old_other;
    }
    typed * old_other / old_typed
}

/// A size in inches as typed text: up to three decimals, no trailing zeros.
fn inches_text(pixels: u32, ppi: u32) -> String {
    let text = format!("{:.3}", f64::from(pixels) / f64::from(ppi.max(1)));
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The pixels a typed size in inches comes to at `ppi`; 0 if it is not a number.
fn pixels_from(inches: &str, ppi: u32) -> u32 {
    let inches = inches.trim().parse::<f64>().unwrap_or(0.0);
    (inches * f64::from(ppi)).round().clamp(0.0, 1_000_000.0) as u32
}

/// What the reader form holds before it is saved.
#[derive(Clone, PartialEq, Debug)]
struct ReaderDraft {
    name: String,
    width: u32,
    height: u32,
    /// Pixels per inch: pages are made at the screen's size in inches times this.
    ppi: u32,
    /// The screen shows colour: an EPUB or CBZ can then be made in colour.
    color: bool,
    /// How the reader receives files, the file types it opens, and its firmware.
    setup: ReaderSetup,
}

/// Save a draft over the chosen reader. Nothing changes if the result is not
/// allowed.
fn apply_reader(settings: &mut library::Settings, draft: &ReaderDraft) -> Result<(), DeviceError> {
    let others = settings.devices();
    let base = settings.device_profile();
    let mut updated = base.clone();
    updated.name = draft.name.trim().to_string();
    updated.width = draft.width;
    updated.height = draft.height;
    updated.ppi = draft.ppi;
    updated.color = draft.color;
    updated.validate(&others)?;
    if let Some(slot) = settings.custom_devices.iter_mut().find(|d| d.id == base.id) {
        *slot = updated;
    }
    settings.reader_setups.insert(base.id, draft.setup.clone());
    Ok(())
}
