//! Reader matching and creation rules for both desktop renderers and the web.
use device_profiles::Firmware;
use device_profiles::{DeviceError, DeviceProfile};
use library::ReaderSetup;

/// How a reader starts out: the file types it opens and the firmware it runs,
/// from what is known of it. A reader of your own opens what MangaPoint makes
/// and runs its own firmware until you say otherwise.
pub(super) fn default_setup_for(id: &str) -> ReaderSetup {
    match device_profiles::known_info(id) {
        Some(info) => ReaderSetup {
            formats: info.formats.iter().map(|f| f.to_string()).collect(),
            firmware: if info.crosspoint {
                Firmware::CrossPoint
            } else {
                Firmware::Stock
            },
            ..ReaderSetup::default()
        },
        None => ReaderSetup {
            firmware: Firmware::Stock,
            ..ReaderSetup::default()
        },
    }
}

/// Add a known reader to the user's own and choose it. One already added is
/// just chosen.
pub(super) fn add_known(
    settings: &mut library::Settings,
    known: DeviceProfile,
) -> Result<String, DeviceError> {
    let others = settings.devices();
    if !others.iter().any(|d| d.id == known.id) {
        let mut reader = known.clone();
        reader.builtin = false;
        reader.validate(&others)?;
        settings.custom_devices.push(reader);
        settings
            .reader_setups
            .insert(known.id.clone(), default_setup_for(&known.id));
    }
    settings.device = known.id.clone();
    Ok(known.id)
}

/// Make a reader of the user's own, with a size to be set afterwards, and
/// choose it.
pub(super) fn add_custom(
    settings: &mut library::Settings,
    name: &str,
) -> Result<String, DeviceError> {
    let reader = DeviceProfile::custom(&settings.devices(), name, 480, 800)?;
    let id = reader.id.clone();
    settings.custom_devices.push(reader);
    settings
        .reader_setups
        .insert(id.clone(), default_setup_for(&id));
    settings.device = id.clone();
    Ok(id)
}

/// What the typed text points at: the known readers not yet added that answer
/// it, the closest first.
pub(super) fn known_matches(query: &str, have: &[DeviceProfile]) -> Vec<DeviceProfile> {
    let mut found: Vec<(usize, DeviceProfile)> = device_profiles::builtin()
        .into_iter()
        .filter(|k| !have.iter().any(|d| d.id == k.id))
        .filter_map(|k| {
            // The maker counts too: "kindle", "amazon" and "boox" all find theirs.
            let named = format!("{} {}", k.maker, k.name);
            device_profiles::match_rank(query, &named).map(|r| (r, k))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, k)| k).collect()
}
