# MangaPoint desktop migration to GPUI

## Decision and scope

Target a native GPUI desktop application on Linux, Windows and macOS. Match the current desktop app's appearance, interaction, data and file formats. Keep the Dioxus desktop build available as a reference until the new one passes the same workflows. Ship one desktop UI after cutover. No permanent embedded WebView is needed for the app screens. Preserve any separate browser integration required by sources.

Keep both websites as they are. The browser app in `apps/web` uses Dioxus, OPFS, IndexedDB and workers. The landing page in `apps/site` consumes shared CSS, fonts and generated art. Preserve the asset paths, the site art test and both build scripts. [GPUI 0.3](https://docs.rs/crate/gpui/0.3.0) supports WebAssembly, so a shared GPUI browser UI is a possible later project. It would need its own mobile, keyboard, accessibility, storage, offline and download testing. It is independent of desktop cutover.

The ongoing cost is maintaining two view implementations for shared screens. Share the decisions, fixtures and artwork. Check both views when changing a shared feature. Do not create a second library model or a generic framework that tries to render every widget in both toolkits.

## Code boundaries

| Current location | Proposed treatment |
|---|---|
| `crates/{catalog,sources,search,library,pipeline,formats,converter,device-profiles}` | Reuse these crates. Keep existing data directories, identifiers, settings, progress, queue and output formats. Retain the desktop use of the core feature of `web-engine` where needed. |
| `crates/ui/src/logic` | Extract chapters, reader, preview and formatting into a renderer-independent crate. Re-export from the existing path for web callers. Move tests with the code. |
| `crates/ui/src/host.rs`, `apps/desktop/src/state` | Keep Dioxus signals and UI callbacks on the Dioxus side. Separate durable state and commands from transient GPUI entities for focus, selection, scroll, drag and animation. |
| `apps/desktop/src/{backend.rs,queue,ui/work}` | Keep queue rules. Move supervision, work dispatch and persistence out of Dioxus tasks into a desktop service with a Tokio runtime. Send commands to workers and typed progress, completion or error events back. Cancel stale searches and previews by request ID. Coalesce progress without losing terminal events. |
| `apps/desktop/src/{covers,pages}.rs` | Extract cache, validation and byte-loading functions from Wry requests. Retain path checks and versioned keys. Decode off the UI thread, bound cache memory and prefetch near visible items. Release GPU images when entries expire. |
| `crates/ui/src/art`, `crates/ui/assets`, `crates/ui/css` | Share original vectors, sprite data, licenses and design values. Keep Dioxus components and CSS for the web. Generate native constants or verify them against CSS in tests. |
| `apps/desktop/src/js` and `crates/ui/js` | Replace desktop DOM behavior with GPUI input, focus, layout and scroll handling. Preserve the shared scripts for the browser. |

Add a sibling `apps/desktop-gpui` during development. Pin matching `gpui` and `gpui_platform` releases because the [upstream API](https://github.com/zed-industries/gpui) is pre-1.0. Keep library-specific code in the desktop views. Use GPUI primitives for branded widgets. Test an input component with selection, clipboard, undo, IME composition and keyboard navigation before adopting a widget dependency.

Use isolated test data via `MANGAPOINT_HOME` and fake catalog responses for comparisons. Never run two queue writers or engine supervisors against the same profile.

## Visual contract

Use the running desktop build as the migration baseline. See [design.md](../design.md) for the original design intent. Record discrepancies with Figma separately from the port. Capture clean reference images with deterministic data, a fixed window size and an animation clock. The existing JPEGs in `docs/screenshots` help with coverage but are unsuitable for pixel comparisons.

- Preserve Inter and Pixelify Sans, weights, line heights, wrapping and fallback scripts. Validate font loading on all three platforms. The checked-in web subsets are WOFF2. Package matching native fonts with their licenses if necessary.
- Match the search scene in `crates/ui/css/shell.css` and `apps/desktop/css/desktop.css`. At logical width W, the right cloud is 25.56% of W, inset 5% from the right. The left is 22.22% of W, inset 6.11% from the left. Preserve aspect ratios, vertical offsets and clipping. Use the full-color image path for the two-tone SVGs. Test crispness at fractional scale. Use tintable masks for monochrome icons.
- Animate entrance from ±60% of viewport width and zero opacity over 900 ms with cubic-bezier(0.2, 0.8, 0.2, 1). Delay the left cloud by 100 ms. Keep the independent 800 ms exit and the rocks' arrival delays. Idle drift starts at 3 seconds and deliberately uses pixel steps over 36 and 48 seconds. Smoothing idle drift would be a separate design change.
- Drive progress by elapsed time. Request frames while motion is active, schedule only the next step for idle sprites, and stop hidden animations. Preserve reduced motion, motion settings and interrupted transitions.
- Compare images at 0, 100, 450 and 1000 ms and after settling. Test viewport sizes including 1675 × 1001 logical pixels at 1.5×. Inspect overlay differences for layout, color, clipping and baselines. Review font antialiasing separately. Exact pixels across different text engines cannot be promised.

## Order of work and exit criteria

1. **Prove the renderer.** Build Search with real assets, animated title, dock, editable query and a scrolling cover grid. Also build one reader page with zoom and a draggable crop handle. These test both visual fidelity and difficult input early. Compare release builds on the same display, scale, power profile and fixture. Record presented frame intervals, missed refreshes, input latency, idle CPU and peak memory. A 180 Hz refresh takes 5.56 ms. Distinguish callbacks from presented frames. Benchmark cold startup and warm transitions separately. Proceed only after visual review and a demonstrable improvement on the target hardware.
2. **Connect real work.** Implement boot, setup, onboarding, engine recovery, sources, search, series workspace, chapter filtering and selection, download dialog and Tasks. Verify cancellation, retry, reorder, restart and error handling while scrolling. Preserve Search and Library state across navigation.
3. **Finish the library and reader.** Cover import, selection, deletion, reading direction, page modes, shortcuts, touchpad zoom anchoring, full screen, progress persistence and chapter transitions. Test large books with bounded memory.
4. **Finish conversion and delivery.** Port Plan, Export, preview, crop, split panes, presets, device profiles and destination handling. Compare crop coordinates and decoded output against the original using the same fixture. Exercise USB, folder and Wi-Fi delivery.
5. **Complete platform integration.** Cover Settings, confirmations, unsaved edits, notifications, dialogs, mascot states, accessibility, updates, shutdown and recovery. Replace DOM-specific desktop automation with action tests and platform smoke tests. Keep browser tests intact.
6. **Cut over.** Test upgrades on copies of existing profiles and verify rollback. Update the package entry point, architecture checks, Linux dependencies, CI, installers, licenses and release docs. Verify clean installs on all three systems, including Wayland and X11. Retire the old desktop renderer only after parity sign-off.

## Compatibility check

In a disposable copy of the workspace on Linux with Rust 1.100.1, a sibling package declaring GPUI and gpui_platform 0.3.0, catalog and pipeline passed `cargo check --locked -p mp-gpui-check` after initial dependency resolution. The probe declared a window and an image element pointing to the first cloud. It did not call the backend or display the window.

The resulting lockfile changed shared dependencies including unicode-properties from 0.1.4 to 0.1.3 and ICU components from 2.3 to 2.4. In that same copy, `cargo check --locked --target wasm32-unknown-unknown -p mangapoint-web -p web-engine` passed with unchanged web sources. These checks establish type and dependency compatibility only. Linking, launch, asset rendering, browser behavior and frame delivery remain unverified.
