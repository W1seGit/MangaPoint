//! GPUI's in-process test platform has its own windows, input and clipboard.
use super::{Page, Point, Root};
use gpui::{AppContext, Entity, TestAppContext, VisualTestContext, px};

fn test_view(window: &mut gpui::Window, cx: &mut gpui::App) -> Entity<Point> {
    // No worker, network access, user profile, or wall-clock page transitions.
    let (tx, _) = async_channel::unbounded();
    let (_, rx) = async_channel::unbounded();
    let settings = library::Settings {
        animations: library::Animations::Snappy,
        ..Default::default()
    };
    cx.new(|cx| Point::new(window, cx, tx, rx, settings))
}

fn app(cx: &mut TestAppContext) -> (Entity<Point>, &mut VisualTestContext) {
    cx.update(super::init_ui);
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let point = test_view(window, cx);
        view = Some(point.clone());
        Root::new(point, window, cx)
    });
    (view.unwrap(), cx)
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let bounds = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("missing {name}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

#[gpui::test]
fn dock_navigation(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    for (name, page) in [
        ("dock-Library", Page::Library),
        ("dock-Export", Page::Export),
        ("dock-Tasks", Page::Tasks),
        ("dock-Settings", Page::Settings),
        ("dock-Search", Page::Search),
    ] {
        click(cx, name);
        assert_eq!(cx.update(|_, cx| view.read(cx).page), page);
        let label = cx.debug_bounds("dock-label");
        if matches!(page, Page::Tasks | Page::Settings) {
            assert!(label.is_none());
        } else {
            let label = label.unwrap();
            let button = cx.debug_bounds(name).unwrap();
            assert_eq!(label.size.height, px(18.));
            assert!((label.center().x - button.center().x).abs() <= px(1.));
            assert!(label.bottom() <= cx.update(|window, _| window.viewport_size().height));
        }
    }
}

#[gpui::test]
fn search_keeps_typed_query_during_source_setup(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    click(cx, "query");
    cx.simulate_input("manga");
    cx.simulate_keystrokes("enter");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Sources);
    click(cx, "dock-Search");
    cx.update(|_, cx| {
        let app = view.read(cx);
        assert_eq!(app.page, Page::Search);
        assert_eq!(app.query.read(cx).value().as_ref(), "manga");
    });
}

fn sample(s: &mut Point, dir: &std::path::Path) {
    let files = library::LibraryFiles::new(dir.to_owned());
    let key = "chapter-1";
    let id = s.db.add_imported(
        "Example book",
        &s.settings.conversion,
        None,
        vec![],
        vec![library::DownloadedChapter {
            key: key.into(),
            name: "Chapter 1".into(),
            number: Some(1.),
            pages: 2,
            ..Default::default()
        }],
        0,
    );
    s.settings.library_dir = Some(dir.to_owned());
    std::fs::create_dir_all(files.chapter_dir(&id, key)).unwrap();
    let bytes = include_bytes!("../../../docs/screenshots/library.jpg");
    std::fs::write(files.cover_path(&id), bytes).unwrap();
    s.pages = (0..2)
        .map(|i| {
            let path = files.page_path(&id, key, i);
            std::fs::write(&path, bytes).unwrap();
            path
        })
        .collect();
    s.select(id);
    s.chapter = key.into();
    s.title = "Example book".into();
    s.chapters = vec![pipeline::ChapterRequest {
        name: "Chapter 1".into(),
        number: Some(1.),
        key: Some(key.into()),
        options: vec![],
    }];
}

#[gpui::test]
fn reader_click_and_keyboard(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.go(Page::Reader);
            cx.notify()
        })
    });
    cx.run_until_parked();
    let size = cx.update(|w, _| w.viewport_size());
    cx.simulate_click(
        gpui::point(size.width * 0.9, size.height * 0.5),
        Default::default(),
    );
    assert_eq!(cx.update(|_, cx| view.read(cx).index), 1);
    cx.simulate_keystrokes("left");
    assert_eq!(cx.update(|_, cx| view.read(cx).index), 0);
    cx.simulate_keystrokes("escape");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Book);
}

/// Optional real GPU rendering. No compositor or desktop connection.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a wgpu adapter"]
fn offscreen_screenshots() -> anyhow::Result<()> {
    use gpui::{HeadlessAppContext, size};
    use gpui_renderer_wgpu::{CosmicTextSystem, WgpuHeadlessRenderer};
    use std::sync::Arc;

    let output = tempfile::Builder::new()
        .prefix("mangapoint-gpu-")
        .tempdir()?;
    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("Inter")),
        Arc::new(()),
        || Ok(Some(Box::new(WgpuHeadlessRenderer::new()?))),
    );
    cx.update(super::init_ui);
    for width in [840, 1440] {
        let mut view = None;
        let window = cx.open_window(size(px(width as f32), px(900.)), |window, cx| {
            let point = test_view(window, cx);
            view = Some(point.clone());
            cx.new(|cx| Root::new(point, window, cx))
        })?;
        cx.simulate_window_scale_factor_change(window.into(), 1.);
        let view = view.unwrap();
        let dir = tempfile::tempdir()?;
        cx.update(|cx| view.update(cx, |s, _| sample(s, dir.path())));
        for page in [
            Page::Search,
            Page::Library,
            Page::Book,
            Page::Reader,
            Page::Export,
            Page::Chapters,
            Page::Settings,
            Page::Tasks,
            Page::Sources,
        ] {
            cx.update(|cx| {
                view.update(cx, |s, cx| {
                    s.go(page);
                    cx.notify()
                })
            });
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            cx.advance_clock(std::time::Duration::from_millis(150));
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            if page == Page::Export {
                assert!(cx.update(|cx| view.read(cx).preview.is_some()));
            }
            let image = cx.capture_screenshot(window.into())?;
            assert_eq!(image.dimensions(), (width, 900));
            assert!(
                image.pixels().any(|p| p != image.get_pixel(0, 0)),
                "blank {page:?} frame"
            );
            image.save(output.path().join(format!("{width}-{page:?}.png")))?;
        }
    }
    println!("Captures in {}", output.keep().display());
    Ok(())
}
