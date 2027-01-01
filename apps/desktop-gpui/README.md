# MangaPoint native desktop

Run from the repository root with `cargo run --locked -p mangapoint-gpui`. The original desktop app remains available with `cargo run -p mangapoint`. The native binary uses GPUI 0.3 and the original Rust engine crates. It has no WebView dependency.

On Linux the build enables both Wayland and X11. This build was tested on Wayland. GPUI's low-power frame interval is disabled for this window so active animations can follow the display. Thermal and inactive-window limits remain. For timing diagnostics use `MANGAPOINT_FRAME_LOG=1 cargo run --locked -p mangapoint-gpui`. The log measures render calls during the opening animation. It cannot count presented frames.

## Data

The native build has its own profile next to the original app's profile. On Linux it defaults to `~/.local/share/mangapoint-gpui` or the equivalent under XDG_DATA_HOME. MANGAPOINT_HOME overrides this directory. Use a fresh directory for experiments. Do not point both apps at one live profile. The native app uses the original desktop queue format in `queue.json`. If this file is absent, the app reads `native-queue.json` from earlier GPUI builds and migrates it on the next queue save. It skips chapters already saved before an interruption, except for explicit replacement downloads.

Before exporting, the worker writes the selected chapters, grouping, destination and removable-drive identity to `export_job.json`. An interrupted export returns paused in Tasks. Resume checks a known drive again before writing. Removing one item preserves the other series. The conversion and download queues have independent pause controls.

## Catalog engine

Koma runs on loopback with a fresh password per launch and its WebUI disabled.
The default [WASM Sources store](https://github.com/wasm-sources/extensions) supplies signed WebAssembly builds. The first APK installed from another store can cause Koma to download a Java runtime and compatibility bridge. Sources that need a WebView are unsupported.

On upgrade, leave the previous installation in place. Koma reads `server-data/database.mv.db` with the existing H2 driver and Java runtime once and creates `server-data/database.turso.db`. MangaPoint leaves the original database, old binaries and any old Chromium files on disk. Your downloaded books, reading positions and queues stay in the same profile.

Run `cargo run --locked -p catalog --example smoke -- /tmp/koma-check --engine-only` to verify provisioning, authentication and the real store without installing sources. Use an empty directory for a fresh check.

## Using this build

On a fresh profile, setup walks through engine installation, optional sources and reader selection. Installation starts only when you click Install the engine. The Koma Server download is about 26 MB. Completed profiles automatically repair a missing engine on startup. Once installed, the engine starts in the background and local books stay available. If it exits, the supervisor allows three automatic restarts in ten minutes before offering a manual retry. Reopen setup with `cargo run --locked -p mangapoint-gpui -- --onboarding`.

- In Library, choose files or a folder, or drop them onto the library. Review titles, covers and chapters, combine books, then confirm the import. To add to an imported series, open it and choose Add pages. A matching chapter number starts out skipped. You can append, replace or keep both copies.
- The reader scrolls through a chapter continuously. Use Page Up and Page Down for larger steps, Home and End for the chapter boundaries and the bracket keys to change chapters. Use + and − to zoom, 0 to reset, H to toggle controls, F11 for fullscreen and Escape to close a panel or go back. Settings → Preferences can save or load reading progress for imported books in the website’s `.mpstate` format.
- In Settings → Sources, retest installed sources and add recommended extensions or a custom HTTPS store. The engine runs third-party extension code. Install only extensions you trust. Search uses the configured language and your source exclusions. Filter or sort results, save a title for later or select chapters to download. Tasks shows active transfers and export history. Pause at the top prevents the next download from starting. Pause on a batch sets aside its unsaved chapters. A finished batch lists skipped chapters under Details and can retry just those chapters.
- Adaptive downloads compare sources by chapter coverage and probe speed when coverage is similar. Choosing one source shows how many selected chapters it lacks. The count excludes chapters already downloaded or queued. Deleting selected downloads keeps the series and its exported files.
- In Settings → Your reader, add a known reader or type a custom name. Edit the dimensions in inches and the screen density, supported formats, firmware and transfer methods. Save commits those changes to the selected reader.
- Export restores your current batch or shows sample pages until you choose a series. Opening a book to read it leaves the batch alone. In Series, click Add to choose a downloaded title. The picker closes after each choice and omits titles already included. A new download joins the batch with the other checked chapters. Removing the last download brings the sample pages back. Use New preset to save the current settings. Select the name to rename it, or use the save and trash icons to update or delete it. Changes to a preset flow to linked books except for their individual overrides. Select chapters for each series, choose a preset and an output format, and group files by series, chapter or every N chapters. The editor stays open during export. Progress and completed exports appear in Tasks. Drag the boundaries between panels and columns to resize them. The app stores the sizes in `export-layout.json` in the native profile. At widths below 1080 logical pixels, switch between Preview, Edit and Send to using the tabs at the top.
- In the Chapters panel, click a row to preview it. Its checkbox controls inclusion in the export. A range such as `1-12, 15, 20-` selects the matching chapters.
- For e-reader output, scroll the preview or use the page field, thumbnail rail and Overview. Preview and export use the same converter plan. Compare starts on and shows the source beside the reader result. Split pages share the original artwork. The highlighted region follows the selected page, and manual cropping uses only the selected piece. Use Edit → Crop → Manual to apply a crop to a page, chapter or series. Page overrides take precedence. The advanced controls include strip overlap, trim sensitivity, border padding and fixed edge cuts.
- In Send to, choose a folder on this computer or a connected reader. The Export button uses the displayed destination. USB mode checks for removable drives every two seconds. If the saved location is missing, the app selects the first drive it finds. Check the displayed path before transferring files.
- Choose Phone or tablet in Send to for a CBZ or PDF of the saved pages. This bypasses e-ink conversion. The preview shows the source images, and your conversion settings stay available when you switch back to an e-reader.
- The fonts are decompressed versions of the Inter and Pixelify Sans subsets under [crates/ui/assets/fonts](../../crates/ui/assets/fonts). Retain both OFL licenses when packaging.

## Verification

Run the normal suite from the workspace root.

```sh
cargo test --locked -p mangapoint-gpui
```

The debug suite includes GPUI interaction tests for setup, reader selection, editing and discarding reader changes, dock navigation and label bounds, typing and submitting a search, turning pages with the mouse and keyboard, selecting series and navigating export previews. GPUI routes simulated input to its in-process test windows. No display server, GPU, live profile, or source setup is needed for these tests. Use the filter `ui_tests` to run only the UI tests.

### Optional offscreen screenshots on Linux

```sh
cargo test --locked -p mangapoint-gpui offscreen_screenshots -- --ignored --nocapture
```

This uses GPUI's headless wgpu renderer and the app's fonts. It needs a compatible graphics adapter and drivers. The temporary directory printed by the test contains setup, search, results, library, import review, reader, series, export, task and settings captures at 840 × 900 and 1440 × 900. Search also runs at 150% scaling. The test checks dimensions, nonblank output and preview readiness. Review the PNGs to assess appearance. These tests use a sample library and reduced motion.

### Optional Linux integration walkthrough

To exercise the real application process, compositor and import worker with a temporary profile, use the private Wayland display. The first command uses 1440 × 900 and the second uses 840 × 900.

```sh
python3 apps/desktop-gpui/headless.py
python3 apps/desktop-gpui/headless.py 840x900
```

The runner needs Python 3, Sway, grim, GNU timeout and a render device supported by the compositor and GPUI. It looks for Sway on PATH, then under `~/.cache/mangapoint-gpui/headless/usr`. It runs the Rust tests and builds the debug binary. It launches a private headless Wayland compositor with its own runtime directory and temporary MangaPoint profile. If setup fails, it stops without falling back to the user's display.

It checks the screen sequence, scans a sample, accepts the import review, opens the reader and waits for an export preview. The printed capture directory contains nine PNGs and the compositor log. Review images for visual discrepancies. The walkthrough does not click every control or measure physical display smoothness.

### Compare both Linux desktop applications

```sh
python3 apps/desktop-gpui/headless.py --compare
python3 apps/desktop-gpui/headless.py --dock
python3 apps/desktop-gpui/headless.py --catalog
python3 apps/desktop-gpui/headless.py --keyboard
python3 apps/desktop-gpui/headless.py --filters
python3 apps/desktop-gpui/headless.py --library
python3 apps/desktop-gpui/headless.py --tasks
python3 apps/desktop-gpui/headless.py --reader
python3 apps/desktop-gpui/headless.py --chapters
python3 apps/desktop-gpui/headless.py --workflow
python3 apps/desktop-gpui/headless.py --planner
python3 apps/desktop-gpui/headless.py --review
python3 apps/desktop-gpui/headless.py --imported
python3 apps/desktop-gpui/headless.py --export
python3 apps/desktop-gpui/headless.py --presets
python3 apps/desktop-gpui/headless.py --preview
python3 apps/desktop-gpui/headless.py --editor
python3 apps/desktop-gpui/headless.py --original
python3 apps/desktop-gpui/headless.py --onboarding
python3 apps/desktop-gpui/headless.py --sources
python3 apps/desktop-gpui/headless.py --devices
python3 apps/desktop-gpui/headless.py --settings
python3 apps/desktop-gpui/headless.py --files
python3 apps/desktop-gpui/headless.py --updates
```

This needs the [original desktop build dependencies](../../README.md) as well as the tools above. The original binary links to libxdo. If you already have a local copy, the runner also checks `~/.cache/mangapoint-gpui/headless/libxdo/` for the linker name and its versioned library. The GPUI executable does not use libxdo.

The comparison starts each real binary on the private 1440 × 900 output. Each gets its own temporary profile at reader selection. A test-only Wayland client receives a connected socket from the runner through standard input. It clicks Finish and the Library, Tasks, Settings and Export buttons. The runner samples each active dock button to check navigation and saves six PNGs per app. The test stops if the compositor, virtual pointer or expected selection is missing. It never connects to the session display.

The runner uses `swaymsg` on the private compositor socket to give both apps the full content area. Compare the `dioxus-*.png` and `native-*.png` files in the printed directory. The active-tab check does not assert pixel equality or animation timing.

Use `--dock` to compare both apps at 100% and 150% display scale. It captures all five buttons at rest, on hover and after selection, holds Library down to check the pressed state, then measures the icon movement, selected circles, label bounds and letter coverage. All input stays on the private compositor.

Use `--keyboard` to search by typing after launch, open and close Filters, traverse the dock with Shift+Tab, open Library with Space and return with `/`. It checks the visible focus outlines and verifies that Ctrl+K selects the existing query before typing a replacement. In a series it measures the chapter outlines after moving between the first and last rows and checks Space selection and Escape navigation.

Use `--filters` to scroll the filters before searching, narrow and clear the results, dismiss the source panel over a poster, then change and save the enabled sources. The fixture checks the query and the source IDs it receives, including a rerun while the search box holds an unsubmitted draft.

Use `--library` to measure poster lift and press, inspect the menu and information sheet, and filter a mixed selection. It cancels and confirms removal in two temporary libraries, verifies the downloaded files and cached cover are gone, and checks every imported page and the cover again after restart.

Use `--tasks` to reorder, pause, retry and cancel batches from a saved queue. The test clears history, copies a preset from an export, and removes missing and present files from a temporary folder. It verifies that the downloaded pages survive. It then restarts both apps, pauses a real transfer from the offline catalog, checks the dock and progress bar, and compares the files after resuming the unfinished chapter.

Use `--chapters` to hold a slow chapter request open and exercise empty filters, invalid ranges, gaps, a missing source and the offline list. Both apps use a disposable saved series. The check also cancels deletion and verifies the chapter keys and file sizes on disk.

Use `--reader` to retry a damaged page, navigate past a missing chapter, check the controls fade or stay pinned over artwork, switch chapters and try preset and typed zoom values. It compares the visible pages on resume, reopens the app and checks the saved position and completed chapters against the original.

Use `--workflow` to also select a chapter, choose a source, verify the selection and return to Adaptive, download the five fixture pages, open them in the reader, upgrade to original quality and return with Escape. It checks both profiles for the same chapter key across the replacement and verifies that the last page was saved. The fixture and the downloaded files stay inside the temporary profiles.

Use `--review` to exercise a broken archive, resizable fields, chapter exclusion, folding, status selection and combining two CBZ files. It checks all four duplicate choices, compares the saved series, covers and page bytes after each operation, then reopens both profiles. The comparison ignores write times and temporary profile paths. Debug builds of both apps only watch an import inbox if `MANGAPOINT_IMPORT_WATCH` points to one. The runner supplies a private inbox so it can exercise the real scan and save workers without a system file dialog.

Use `--imported` to edit chapter names and numbers, cancel a deletion, rename a local book and make the first page its cover. The runner compares the JPEGs written by both apps byte for byte, then reopens each profile and checks the displayed art. The native details form has the same fields in a wider column so the title and tags stay legible.

Use `--onboarding` to check the engine consent screen, reopen with the offline engine, install sources individually and as a group, choose a reader with the keyboard and revisit the earlier steps. It compares the settings files and source choices and verifies that the next launch goes to Search.

Use `--sources` to retest installed sources, install a recommendation, scroll to the store limit, add an offline store, change language and adult filters, install a custom source and confirm removal. It compares the test steps, verdicts and saved choices and checks how many filtered entries are visible. The fixture serves metadata only and executes no extension code.

Use `--devices` to edit linked dimensions, color, formats, transfer methods, and the destination folder. It saves the draft on a reader change, switches firmware, adds a Kobo, cancels removal and compares the saved profiles. This does not send files to a device.

Use `--files` to compare the file chooser requests through a private session bus. This check needs `dbus-daemon` and Python with PyGObject (Gio and GLib). A test portal returns paths inside the temporary profile or cancels. It checks import, cover, folder and reading-state dialogs, including their titles, file filters, and initial folders. It reloads website progress from JSON and checks that saving preserves a book absent from the local library.

Use `--settings` to enter custom speed limits, change mixing and image quality, scroll to Files and switch animation styles. It checks the saved values and rendered controls on restart.

Use `--updates` to run About against a temporary loopback server. This skips a release, finds it again with a manual check, rejects a corrupt file, retries, and checks the exact saved bytes. The test intercepts the file manager handoff and never launches an installer. Other walkthroughs disable update checks and notifications.

Use `--original` to scroll through the color preview, jump to a page with the thumbnail rail, and send the same book as CBZ and PDF. The runner verifies the page colors, selection, history and output files. It compares every image in the CBZ with the saved source file and compares the two apps’ complete archives and PDFs. Only the validated PDF creation date is excluded.

Use `--presets` to create a preset, rename it with long and padded text, load Manhwa and save those settings over the original preset. The test checks dialogs and notifications, cancels deletion once, then confirms it. It compares the saved preset files at each step.

Use `--preview` to choose, drag and type preview zoom values, dismiss the menu over another thumbnail, keep the same artwork in view when merging and splitting a spread, switch between original and e-reader output, jump from Overview and scroll while Compare is off. The test also takes a chapter offline and damages a page in a second chapter, then checks the visible error states and restores both. The native preview must reload both the thumbnail and the main image. WebKit can retain its cached error for the main image.

Use `--editor` to apply a series crop, type a conversion zoom, choose how to crop the zoomed page, reset contrast, and select a shading style. The runner checks the saved crop scope and settings, then compares the exported XTC files from both apps, ignoring only the creation timestamp.

Use `--export` to add a downloaded title from the sample preview and write a 20-page book to a temporary folder. The check verifies the history record, file name, page count and navigation. The runner then drags the Presets divider, scrolls to the lower Send to controls, switches to XTCH and groups four chapters into two files. It compares the three output files from each app byte for byte apart from the creation time, which it checks separately. The sample preview also checks the weight and placement of four labels. For this comparison use the renderer defaults. The app honors explicit `GPUI_FONTS_GAMMA` and `GPUI_FONTS_GRAYSCALE_ENHANCED_CONTRAST` values on Linux.

Use `--planner` to save a title, choose a chapter in the Library download planner, and request original-quality pages. It checks the resulting chapter, page count, and saved defaults in each temporary profile.

The default comparison exercises Search while the catalog is unavailable. Use `--catalog` to run a tiny, authenticated loopback catalog in each temporary profile and search for a fictional series. It opens the chapter list, saves the series and checks each temporary library file. It also changes the sort order in Search and Library, reopens both lists and verifies which rows are selected. This also needs `wtype`. Its keyboard receives an already-connected socket to the same private compositor. No real sources are contacted. The fixture is a test executable only and is never installed into a normal profile. To exercise process restarts on Linux without displaying any windows, run `cargo test --locked -p mangapoint-gpui engine::tests -- --include-ignored` with Python 3 installed.

## Remaining migration work

The original desktop remains the reference. See [the migration plan](../../docs/plans/gpui-desktop.md) for the cutover criteria. The native app is a development build. The automated checks cover local fixtures, a simulated catalog and Linux rendering. They do not establish pixel parity, physical frame delivery or compatibility with a particular live extension or reader.

Open work includes the remaining differences in motion and layout, native updates and release packaging. Check delivery to actual USB and Wi-Fi readers, upgrades from a copy of an existing profile and rendering on other platforms before cutover.
