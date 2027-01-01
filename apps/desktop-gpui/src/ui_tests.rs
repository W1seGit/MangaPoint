//! GPUI's in-process test platform has its own windows, input and clipboard.
use super::{Page, Point, Root};
use gpui::{AppContext, Entity, TestAppContext, VisualTestContext, px};
use library::SetupStep;

fn test_view(window: &mut gpui::Window, cx: &mut gpui::App) -> Entity<Point> {
    // No worker, network access, user profile, or wall-clock page transitions.
    let (tx, _) = async_channel::unbounded();
    let (_, rx) = async_channel::unbounded();
    let settings = library::Settings {
        animations: library::Animations::Snappy,
        setup_step: library::SetupStep::Done,
        ..Default::default()
    };
    cx.new(|cx| {
        let mut point = Point::new(window, cx, tx, rx, settings);
        point.boot = super::BootState::Ready;
        point
    })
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

fn toggle_group(cx: &mut VisualTestContext, title: &'static str) {
    reveal(cx, "edit-panel", title);
    click(cx, title);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(100));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

// GPUI reports layout bounds for clipped descendants too. Scroll in
// the panel itself and verify the intended click will actually hit it.
fn reveal(cx: &mut VisualTestContext, panel: &'static str, child: &'static str) {
    let port = cx.debug_bounds(panel).unwrap();
    let bounds = cx
        .debug_bounds(child)
        .unwrap_or_else(|| panic!("missing {child} inside {panel}"));
    if !port.contains(&bounds.center()) {
        cx.simulate_event(gpui::ScrollEvent {
            position: port.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(
                px(0.),
                port.center().y - bounds.center().y,
            )),
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(
            port.contains(&cx.debug_bounds(child).unwrap().center()),
            "could not reveal {child} inside {panel}"
        );
    }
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
fn notifications_stack_across_pages_deduplicate_and_expand_on_hover(cx: &mut TestAppContext) {
    use super::Event;
    use std::time::Duration;
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(Event::Finished(Ok("Saved".into())), cx);
            s.handle(Event::Warning("Check disk space".into()), cx);
            s.handle(Event::Warning("Check disk space".into()), cx);
            s.handle(Event::Finished(Err(anyhow::anyhow!("Read failed"))), cx);
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "dock-Library");
    cx.executor().advance_clock(Duration::from_millis(500));
    // A visual test has no compositor to deliver the requested frame.
    cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    cx.run_until_parked();
    let newest = cx
        .debug_bounds("toast-4")
        .expect("error stays visible after navigating");
    assert_eq!(newest.size, gpui::size(px(380.), px(76.)));
    assert!(cx.debug_bounds("toast-2").is_none());
    assert_eq!(
        cx.debug_bounds("toast-3").unwrap().bottom(),
        newest.bottom() - px(9.)
    );
    cx.update(|w, cx| w.simulate_mouse_move(newest.center(), cx));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(12));
    cx.run_until_parked();
    assert_eq!(
        cx.debug_bounds("toast-1").unwrap().bottom(),
        newest.bottom() - px(172.)
    );
    click(cx, "close-toast-3");
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert!(cx.debug_bounds("toast-3").is_none());
    assert!(cx.debug_bounds("toast-4").is_some());
    cx.update(|w, cx| w.simulate_mouse_move(gpui::point(px(20.), px(20.)), cx));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(cx.debug_bounds("toast-4").is_none());
    assert!(cx.debug_bounds("toast-1").is_none());
}

#[gpui::test]
fn notification_lifetimes_and_pending_states_are_distinct(cx: &mut TestAppContext) {
    use super::Event;
    use std::time::Duration;
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(Event::Status("Checking…".into()), cx);
            s.handle(Event::Finished(Ok("Saved".into())), cx);
            s.handle(Event::Warning("Warning".into()), cx);
            s.handle(Event::Finished(Err(anyhow::anyhow!("Error"))), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(4500));
    cx.run_until_parked();
    assert!(cx.debug_bounds("toast-1").is_none());
    assert!(cx.debug_bounds("toast-2").is_some());
    assert!(cx.debug_bounds("toast-3").is_some());
    assert!(cx.debug_bounds("toast-4").is_none());
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert!(cx.debug_bounds("toast-2").is_none());
    assert!(cx.debug_bounds("toast-3").is_some());
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert!(cx.debug_bounds("toast-3").is_none());
}

#[gpui::test]
fn empty_screens_link_back_to_search_and_wait_only_while_starting(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    for page in ["dock-Library", "dock-Tasks"] {
        click(cx, page);
        click(cx, "find-series");
        assert!(cx.debug_bounds("query").is_some());
    }
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(super::Event::Installed(true), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("query").is_none());
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(super::Event::Boot(super::BootState::Ready), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("query").is_some());
}

#[gpui::test]
fn catalog_pending_survives_unrelated_warnings_and_navigation(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(super::Event::Installed(true), cx);
            s.handle(super::Event::Warning("Trouble writing settings".into()), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("query").is_none());
    click(cx, "dock-Library");
    click(cx, "dock-Search");
    assert!(cx.debug_bounds("query").is_none());
}

#[gpui::test]
fn catalog_pending_on_finish_without_a_running_engine(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            setup_fixture(s, SetupStep::Reader);
            s.handle(super::Event::Installed(false), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "setup-Finish");
    assert!(cx.debug_bounds("query").is_none());
    click(cx, "dock-Library");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Library);
}

#[gpui::test]
fn catalog_failure_replaces_the_shell_until_retry(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.handle(super::Event::Installed(true), cx);
            s.handle(
                super::Event::Boot(super::BootState::Failed("Startup failed".into())),
                cx,
            );
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("dock-Library").is_none());
    click(cx, "retry-engine");
    assert!(matches!(
        rx.try_recv().unwrap().0,
        super::Command::StartEngine
    ));
    assert!(cx.debug_bounds("retry-engine").is_none());
    assert!(cx.debug_bounds("query").is_none());
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(super::Event::Boot(super::BootState::Ready), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("query").is_some());
}

#[gpui::test]
fn results_keep_keyboard_focus_and_fill_the_viewport(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, _commands) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, _| {
            s.tx = tx;
            s.installed = true;
        })
    });
    use gpui::Focusable;
    click(cx, "query");
    cx.update(|w, cx| w.simulate_mouse_move(gpui::point(px(10.), px(10.)), cx));
    cx.simulate_input("Sky Garden");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.update(|w, cx| view.read(cx).query.read(cx).focus_handle(cx).is_focused(w)));
    assert!(
        cx.debug_bounds("search-filters").is_some(),
        "the focused input should keep filter and source menus unfolded"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).finder.submitted.clone()),
        "Sky Garden"
    );
    cx.update(|window, cx| {
        view.update(cx, |s, cx| {
            s.finder = super::finder::Finder::new(window, cx);
            search_fixture(s, cx);
            let results = s.finder.results.clone();
            s.finder.results = results.iter().cycle().take(24).cloned().collect();
            s.finder.reorder();
            cx.notify();
        })
    });
    cx.run_until_parked();
    let extent = cx.debug_bounds("results-viewport").unwrap();
    let viewport = cx.update(|window, _| window.viewport_size());
    assert_eq!(extent.bottom(), viewport.height);
    let start = gpui::point(viewport.width - px(6.), px(12.));
    let end = gpui::point(start.x, viewport.height - px(2.));
    use gpui::MouseButton::Left;
    cx.update(|window, cx| window.simulate_mouse_move(start, cx));
    cx.run_until_parked();
    cx.simulate_mouse_down(start, Left, Default::default());
    cx.run_until_parked();
    assert!(cx.update(|_, cx| view.read(cx).finder.list.is_scrollbar_dragging()));
    cx.simulate_mouse_move(end, Left, Default::default());
    cx.run_until_parked();
    cx.simulate_mouse_up(end, Left, Default::default());
    cx.run_until_parked();
    let last = cx
        .debug_bounds("result-23")
        .expect("dragging the thumb reaches the last row");
    assert!(last.bottom() <= viewport.height - px(139.));
    assert!(last.bottom() > extent.top());
    click(cx, "save-result-23");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).page),
        Page::Search,
        "saving does not open the chapter list"
    );
}

#[gpui::test]
fn no_sources_and_no_selected_sources_have_distinct_actions(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.installed = true;
            s.finder.submitted = "Sky Garden".into();
            s.update_search(0, super::catalog_search::Update::NoSources, cx);
        })
    });
    cx.run_until_parked();
    click(cx, "add-search-sources");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Sources);
    click(cx, "dock-Search");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            search_fixture(s, cx);
            s.settings.search_excluded_sources = vec!["First".into(), "Second".into()];
            s.update_search(0, super::catalog_search::Update::NoneSelected, cx);
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("add-search-sources").is_none());
    assert!(cx.debug_bounds("none-selected").is_some());
}

#[gpui::test]
fn search_keeps_typed_query_during_source_setup(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, _requests) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, _| {
            s.tx = tx;
            s.installed = true;
        })
    });
    click(cx, "query");
    cx.simulate_input("manga");
    cx.simulate_keystrokes("enter");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.update_search(1, super::catalog_search::Update::NoSources, cx)
        })
    });
    cx.run_until_parked();
    click(cx, "add-search-sources");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Sources);
    click(cx, "dock-Search");
    cx.update(|_, cx| {
        let app = view.read(cx);
        assert_eq!(app.page, Page::Search);
        assert_eq!(app.query.read(cx).value().as_ref(), "manga");
    });
}

fn search_fixture(s: &mut Point, cx: &mut gpui::Context<Point>) {
    use super::catalog_search::Update;
    let source = |name: &str, adult| catalog::Source {
        id: name.to_owned(),
        name: name.to_owned(),
        lang: "en".into(),
        is_nsfw: adult,
    };
    let sources = vec![source("First", false), source("Second", true)];
    let results = [
        "Zebra",
        "A long title that should wrap onto a second line",
        "Test book",
        "Another series",
        "Six",
        "Seven",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, title)| {
        let candidate = search::Candidate::new(
            &sources[i % 2],
            &catalog::MangaSummary {
                id: i as i64,
                title: title.into(),
                thumbnail_url: None,
            },
        );
        search::RankedSeries {
            title: title.into(),
            members: vec![search::ScoredMember {
                candidate,
                score: 0.9,
                enrichment: Some(search::Enrichment {
                    chapter_count: Some(i as u32 + 1),
                    latest_upload_ms: Some((super::service::now() as i64 - 86400) * 1000),
                }),
            }],
            relevance: 1.,
        }
    })
    .collect();
    s.installed = true;
    s.finder.submitted = "Test".into();
    s.finder.sources = sources;
    s.update_search(0, Update::Results(results, 2, 2, vec![]), cx);
    s.update_search(
        0,
        Update::Tags(vec![(
            ("First".into(), 0),
            vec!["Action".into(), "Manga".into()],
        )]),
        cx,
    );
}

#[gpui::test]
fn dock_panels_shield_results_but_leave_the_gap_interactive(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            search_fixture(s, cx);
            s.finder.results = s.finder.results.iter().cycle().take(24).cloned().collect();
            s.finder.reorder();
            cx.notify();
        })
    });
    cx.run_until_parked();
    for (button, poster) in [("dock-Search", "result-8"), ("dock-Tasks", "result-11")] {
        let center = cx.debug_bounds(button).unwrap().center();
        let card = cx.debug_bounds(poster).unwrap();
        let padding = center - gpui::point(px(38.), px(0.));
        for point in [center, padding] {
            assert!(
                card.contains(&point),
                "{poster} {card:?} must be behind {point:?}"
            );
            cx.update(|w, cx| w.simulate_mouse_move(point, cx));
            advance_frame(cx, 0);
            advance_frame(cx, 350);
            assert_eq!(cx.debug_bounds(poster).unwrap(), card, "{button} hover");
        }
        cx.simulate_click(padding, Default::default());
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Search);
    }
    let gap = cx.debug_bounds("result-10").unwrap();
    let at = gpui::point(
        gap.center().x,
        cx.debug_bounds("dock-Search").unwrap().center().y,
    );
    cx.update(|w, cx| w.simulate_mouse_move(at, cx));
    advance_frame(cx, 0);
    advance_frame(cx, 350);
    assert_eq!(
        cx.debug_bounds("result-10").unwrap().top(),
        gap.top() - px(6.)
    );
}

#[gpui::test]
fn search_has_an_orbit_while_waiting_and_magnifier_when_empty(cx: &mut TestAppContext) {
    use super::catalog_search::Update;
    let (view, cx) = app(cx);
    let (tx, _rx) = async_channel::unbounded();
    cx.update(|_, cx| view.update(cx, |s, _| s.tx = tx));
    click(cx, "query");
    cx.simulate_input("Nothing");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("loading-mascot").is_some());
    assert!(cx.debug_bounds("empty-search").is_none());
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.update_search(1, Update::Results(vec![], 2, 2, vec!["Offline".into()]), cx);
            s.update_search(1, Update::Finished(Ok(())), cx);
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("loading-mascot").is_none());
    assert_eq!(
        cx.debug_bounds("empty-search").unwrap().size.width,
        px(220.)
    );
    click(cx, "check-search-sources");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Sources);
}

#[gpui::test]
fn search_popovers_and_filtered_grid(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| view.update(cx, search_fixture));
    cx.run_until_parked();
    click(cx, "search-sort");
    let field = cx.debug_bounds("search-sort").unwrap();
    let option = cx.debug_bounds("search-sort-match").unwrap();
    assert_eq!(option.top(), field.bottom() + px(1.));
    assert_eq!(option.left(), field.left() + px(1.));
    assert_eq!(option.size.height, px(25.));
    cx.simulate_keystrokes("end escape");
    assert!(cx.debug_bounds("search-sort-match").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).finder.order[0]), 0);
    click(cx, "search-sort");
    cx.simulate_keystrokes("end enter");
    assert_eq!(cx.update(|_, cx| view.read(cx).finder.order[0]), 1);
    click(cx, "search-sort");
    cx.simulate_keystrokes("home enter");
    click(cx, "search-sort");
    click(cx, "search-sort-az");
    assert_eq!(cx.update(|_, cx| view.read(cx).finder.order[0]), 1);
    click(cx, "query");
    click(cx, "search-filters");
    click(cx, "filter-Action");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).finder.order.clone()),
        vec![0]
    );
    click(cx, "filters-done");
    click(cx, "query");
    click(cx, "search-sources");
    click(cx, "source-1");
    click(cx, "source-row-0");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).settings.search_excluded_sources.clone()),
        vec!["Second"]
    );
    click(cx, "sources-done");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.update_search(
                0,
                super::catalog_search::Update::Results(vec![], 0, 0, vec![]),
                cx,
            );
            assert!(s.finder.results.is_empty());
        })
    });
}

fn setup_fixture(s: &mut Point, step: SetupStep) {
    s.settings.setup_step = step;
    s.setup = super::setup::Setup::new(step);
    s.installed = step != SetupStep::Engine;
    s.boot = if s.installed {
        super::BootState::Ready
    } else {
        super::BootState::NeedsEngine
    };
    s.offers = sources::DEFAULTS
        .iter()
        .map(|default| sources::Offer {
            default,
            installed: false,
            available: true,
            choice: None,
        })
        .collect();
}

#[gpui::test]
fn setup_preserves_progress_and_device_defaults(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            setup_fixture(s, SetupStep::Engine);
            cx.notify()
        })
    });
    cx.run_until_parked();
    let action = cx.debug_bounds("setup-Install the engine").unwrap();
    let width = cx.update(|w, _| f32::from(w.viewport_size().width));
    assert_eq!(action.size.width, px(width.min(1240.) - 56.));
    assert_eq!(action.size.height, px(44.));
    assert!(cx.debug_bounds("setup-Next").is_none());
    assert!(cx.debug_bounds("dock-Search").is_none());
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.installed = true;
            s.boot = super::BootState::Ready;
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "setup-Next");
    click(cx, "setup-Next");
    click(cx, "setup-Back");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.setup.step, SetupStep::Sources);
        assert_eq!(s.settings.setup_step, SetupStep::Reader);
    });
    click(cx, "setup-Next");
    assert!(cx.debug_bounds("reader-options").is_some());
    click(cx, "reader-name");
    cx.simulate_input("kobo");
    cx.simulate_keystrokes("down enter");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.settings.devices().len(), 1);
        assert_eq!(
            s.settings.reader_setup().firmware,
            device_profiles::Firmware::Stock
        );
        assert!(s.settings.device_profile().name.contains("Kobo"));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("reader-options").is_none());
    click(cx, "setup-Finish");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).settings.setup_step),
        SetupStep::Done
    );
    assert!(cx.debug_bounds("dock-Search").is_some());
}

#[test]
fn recommended_install_excludes_skipped_missing_and_installed_sources() {
    let mut offer = sources::Offer {
        default: &sources::DEFAULTS[0],
        available: true,
        installed: false,
        choice: None,
    };
    assert!(super::service::recommended_offer(&offer));
    offer.installed = true;
    assert!(!super::service::recommended_offer(&offer));
    offer.installed = false;
    offer.available = false;
    assert!(!super::service::recommended_offer(&offer));
    offer.available = true;
    offer.choice = Some(library::Choice::Skip);
    assert!(!super::service::recommended_offer(&offer));
}

fn add_readers(s: &mut Point) {
    super::profiles::add_known(&mut s.settings, device_profiles::x4_pro()).unwrap();
    super::profiles::add_known(
        &mut s.settings,
        device_profiles::known("kobo-clara-colour").unwrap(),
    )
    .unwrap();
    s.settings.device = device_profiles::X4_PRO_ID.into();
}

#[gpui::test]
fn reader_drafts_and_removal(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    click(cx, "dock-Settings");
    click(cx, "reader-empty-add");
    click(cx, "reader-name");
    cx.simulate_input("X4 Pro");
    cx.simulate_keystrokes("enter");
    click(cx, "Color");
    click(cx, "dock-Library");
    click(cx, "reader-keep");
    click(cx, "dock-Library");
    click(cx, "reader-discard");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Library);
        assert!(!s.settings.device_profile().color);
    });
    click(cx, "dock-Settings");
    click(cx, "Color");
    click(cx, "reader-format");
    cx.simulate_input("cb");
    cx.simulate_keystrokes("enter");
    click(cx, "Wi-Fi");
    click(cx, "USB");
    click(cx, "Wi-Fi");
    click(cx, "dock-Search");
    click(cx, "reader-save-leave");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Search);
        assert!(s.settings.device_profile().color);
        let setup = s.settings.reader_setup();
        assert!(setup.wifi && !setup.usb);
        assert_eq!(setup.formats, ["XTC", "XTCH", "EPUB", "CBZ"]);
    });
    click(cx, "dock-Settings");
    click(cx, "reader-reset");
    click(cx, "reader-save");
    cx.update(|_, cx| assert!(!view.read(cx).settings.device_profile().color));
    click(cx, "reader-remove");
    click(cx, "reader-discard");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert!(s.settings.devices().is_empty());
        assert!(s.settings.reader_setups.is_empty());
    });
}

#[gpui::test]
fn reader_size_validation(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| view.update(cx, |s, _| add_readers(s)));
    click(cx, "dock-Settings");
    click(cx, "reader-width");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("3");
    click(cx, "reader-save");
    cx.update(|_, cx| {
        let s = view.read(cx);
        let d = s.settings.device_profile();
        assert_eq!((d.width, d.height), (660, 1100));
    });
    click(cx, "reader-link");
    click(cx, "reader-width");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("0");
    click(cx, "reader-save");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.settings.device_profile().width, 660);
        assert_ne!(s.status, "Reader saved.");
    });
    cx.update(|_, cx| view.update(cx, |s, _| s.status.clear()));
    click(cx, "reader-width");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("4");
    click(cx, "reader-save");
    cx.update(|_, cx| {
        let d = view.read(cx).settings.device_profile();
        assert_eq!((d.width, d.height), (880, 1100));
    });
}

#[gpui::test]
fn saved_for_later_opens_download_planner_and_preserves_library_on_cancel(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.db.add_saved("Later", vec![], &s.settings.conversion, 0);
            s.go(Page::Library);
            cx.notify();
        })
    });
    cx.run_until_parked();
    let poster = cx.debug_bounds("poster-0").unwrap();
    cx.simulate_click(
        gpui::point(poster.center().x, poster.bottom() - px(30.)),
        Default::default(),
    );
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("plan-header").is_some(),
        "the poster action must open the download planner"
    );
    assert!(cx.debug_bounds("plan-error-0").is_some());
    click(cx, "plan-cancel");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Library);
    assert!(cx.debug_bounds("poster-0").is_some());
}

#[gpui::test]
fn picked_library_titles_offer_batch_downloads(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            for name in ["Later", "Other"] {
                s.db.add_saved(name, vec![], &s.settings.conversion, 0);
            }
            s.go(Page::Library);
            cx.notify();
        })
    });
    cx.run_until_parked();
    let at = cx.debug_bounds("poster-0").unwrap().center();
    cx.update(|w, cx| w.simulate_mouse_move(at, cx));
    cx.run_until_parked();
    click(cx, "check-0");
    click(cx, "select-all-series");
    assert_eq!(cx.update(|_, cx| view.read(cx).shelf.selected.len()), 2);
    click(cx, "download-selection");
    for id in ["plan-section-0", "plan-section-1"] {
        assert!(cx.debug_bounds(id).is_some());
    }
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Library);
    assert!(cx.update(|_, cx| view.read(cx).shelf.selected.is_empty()));
}

fn planner_listing(count: i64) -> super::catalog_search::Listing {
    let merged = search::merge_chapters(&[(1..=count)
        .map(|n| catalog::fake::chapter(n, n as f64, 100))
        .collect()]);
    let requests = pipeline::requests_from_merged(&merged, &["One".into()]);
    super::catalog_search::Listing {
        sources: vec![library::SavedSource {
            source_id: "One".into(),
            source_name: "One".into(),
            ..Default::default()
        }],
        requests,
        merged,
        unreachable: 0,
    }
}

#[gpui::test]
fn planner_keeps_collapsed_series_virtual_and_scrolls_above_the_dock(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(840.), px(680.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let ids = (0..200)
                .map(|i| {
                    s.db.add_saved(&format!("Book {i}"), vec![], &s.settings.conversion, i)
                })
                .collect();
            s.open_download_plan(ids);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("plan-section-0").is_some());
    assert!(
        cx.debug_bounds("plan-section-199").is_none(),
        "offscreen plans must not be built"
    );
    use gpui::MouseButton::Left;
    let start = gpui::point(px(834.), px(6.));
    let end = gpui::point(px(834.), px(678.));
    cx.update(|w, cx| w.simulate_mouse_move(start, cx));
    cx.simulate_mouse_down(start, Left, Default::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(end, Left, Default::default());
    cx.simulate_mouse_up(end, Left, Default::default());
    cx.run_until_parked();
    let last = cx.debug_bounds("plan-section-199").unwrap();
    assert!(last.bottom() <= cx.debug_bounds("plan-cancel").unwrap().top());
    assert!(cx.debug_bounds("plan-section-0").is_none());
}

#[gpui::test]
fn planner_locks_saved_and_queued_rows_and_rechecks_them_on_commit(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    let (first, second) = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.tx = tx;
            let first = s.book.clone();
            let second = s.db.add_saved("Next", vec![], &s.settings.conversion, 1);
            s.go(Page::Library);
            s.open_download_plan(vec![first.clone(), second.clone()]);
            cx.notify();
            (first, second)
        })
    });
    let (super::Command::PlanChapters(generation, ids), flag) = rx.try_recv().unwrap() else {
        panic!("expected planner lookup")
    };
    assert_eq!(ids, [first.clone(), second.clone()]);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(
                super::Event::PlanChapters(generation, second.clone(), Ok(planner_listing(15))),
                cx,
            );
            s.handle(
                super::Event::PlanChapters(generation, first.clone(), Ok(planner_listing(5))),
                cx,
            );
            cx.notify();
        })
    });
    cx.run_until_parked();
    let chosen = |cx: &mut VisualTestContext, slot: usize| {
        cx.update(|_, cx| {
            let s = view.read(cx);
            s.planner
                .grid(slot, s)
                .unwrap()
                .picked
                .iter()
                .copied()
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(chosen(cx, 0), [1, 2, 3]);
    assert!(chosen(cx, 1).is_empty());
    assert!(cx.debug_bounds("plan-0-chapter-table").is_none());
    click(cx, "plan-toggle-0");
    click(cx, "plan-0-chapter-row-0");
    click(cx, "plan-0-chapter-row-4");
    assert_eq!(chosen(cx, 0), [1, 2, 3]);
    click(cx, "plan-0-check-all");
    assert!(chosen(cx, 0).is_empty());
    click(cx, "plan-0-range");
    cx.simulate_keystrokes("1 - 3 enter");
    cx.run_until_parked();
    assert_eq!(chosen(cx, 0), [1, 2]);
    click(cx, "plan-toggle-0");
    click(cx, "plan-toggle-1");
    click(cx, "plan-1-latest");
    assert_eq!(chosen(cx, 1), (5..15).collect::<Vec<_>>());
    click(cx, "plan-1-none");
    click(cx, "plan-1-filter");
    cx.simulate_input("no match");
    cx.run_until_parked();
    click(cx, "plan-1-range");
    assert!(cx.debug_bounds("plan-1-chapters-empty").is_some());
    assert!(cx.debug_bounds("plan-1-chapter-head").is_some());
    click(cx, "clear-plan-1-filter");
    assert!(cx.debug_bounds("plan-1-chapters-empty").is_none());
    cx.simulate_keystrokes("1 5");
    cx.run_until_parked();
    click(cx, "plan-1-check-all");
    assert_eq!(chosen(cx, 1), [14]);
    click(cx, "plan-1-all");
    assert_eq!(chosen(cx, 1).len(), 15);
    click(cx, "plan-add");
    // Another download can finish while the confirmation is still open.
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let mut db = s.db.clone();
            let chapter = planner_listing(1).requests.pop().unwrap();
            db.record_chapter(
                "Next",
                &s.settings.conversion,
                library::DownloadedChapter {
                    key: chapter.key.unwrap(),
                    number: Some(1.),
                    name: "First".into(),
                    source_id: "One".into(),
                    ..Default::default()
                },
                2,
            );
            s.handle(super::Event::Library(db), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(chosen(cx, 1).len(), 14);
    click(cx, "download-quality-original");
    click(cx, "confirm-download");
    assert!(flag.is_cancelled());
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Tasks);
        assert_eq!(s.queue.batches.len(), 3);
        for (batch, n, id) in [
            (&s.queue.batches[1], 2, first),
            (&s.queue.batches[2], 14, second),
        ] {
            assert_eq!(batch.series_id, id);
            assert_eq!(batch.requests.len(), n);
            assert_eq!(batch.quality, Some(library::PageQuality::Full));
        }
    });
}

#[gpui::test]
fn planner_rejects_late_catalog_results_from_a_cancelled_session(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            let id = s.db.add_saved("Later", vec![], &s.settings.conversion, 0);
            s.open_download_plan(vec![id.clone()]);
            s.go(Page::Library);
            let (super::Command::PlanChapters(gen1, _), cancel) = rx.try_recv().unwrap() else {
                panic!("first session")
            };
            assert!(cancel.is_cancelled());
            s.open_download_plan(vec![id.clone()]);
            let (super::Command::PlanChapters(gen2, _), _) = rx.try_recv().unwrap() else {
                panic!("second session")
            };
            assert_ne!(gen1, gen2);
            s.handle(
                super::Event::PlanChapters(gen2, id.clone(), Ok(planner_listing(17))),
                cx,
            );
            s.handle(
                super::Event::PlanChapters(gen1, id, Err(anyhow::anyhow!("old"))),
                cx,
            );
            assert_eq!(s.planner.grid(0, s).unwrap().chapters.len(), 17);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("plan-0-chapter-table").is_some());
    assert!(cx.debug_bounds("plan-error-0").is_none());
}
fn hover_poster(cx: &mut VisualTestContext, i: usize) {
    let at = cx
        .debug_bounds(["poster-0", "poster-1"][i])
        .unwrap()
        .center();
    cx.update(|w, cx| w.simulate_mouse_move(at, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn library_selection_only_operates_on_visible_titles_and_preserves_imports(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let (tx, rx) = async_channel::unbounded();
    let saved = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.tx = tx;
            let id = s.db.add_saved("Later", vec![], &s.settings.conversion, 5);
            s.go(Page::Library);
            cx.notify();
            id
        })
    });
    cx.run_until_parked();
    let card = cx.debug_bounds("poster-1").unwrap();
    assert_eq!(card.top(), px(183.));
    assert!((card.size.height - px(435.)).abs() <= px(2.));
    assert_eq!(
        cx.debug_bounds("library-sort").unwrap().size,
        gpui::size(px(161.), px(45.))
    );
    hover_poster(cx, 1);
    click(cx, "check-1");
    let bar = cx.debug_bounds("library-actions").unwrap();
    assert_eq!(bar.left(), px(0.));
    assert_eq!(bar.bottom(), px(900.));
    assert_eq!(bar.size.height, px(76.));
    click(cx, "select-all-series");
    assert!(cx.debug_bounds("export-selection").is_some());
    click(cx, "shelf-3");
    assert!(cx.debug_bounds("export-selection").is_none());
    assert!(cx.debug_bounds("download-selection").is_some());
    click(cx, "poster-action-1");
    assert!(cx.debug_bounds("library-actions").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Library);
    hover_poster(cx, 1);
    click(cx, "check-1");
    cx.simulate_resize(gpui::size(px(840.), px(610.)));
    cx.run_until_parked();
    let bar = cx.debug_bounds("library-actions").unwrap();
    assert_eq!(bar.left(), px(12.));
    assert_eq!(bar.right(), px(828.));
    assert_eq!(bar.bottom(), px(522.));
    click(cx, "library-selection-menu");
    assert!(cx.debug_bounds("delete-selection-downloads").is_none());
    click(cx, "remove-selection");
    click(cx, "confirm-library-delete");
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|(c, _)| matches!(c,super::Command::Delete(ids,false) if ids==[saved.clone()]))
    );
}

#[gpui::test]
fn library_empty_filters_and_information_sheet(cx: &mut TestAppContext) {
    use gpui::Focusable;
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.exports.add(library::ExportRecord {
                series_id: s.book.clone(),
                format: "xtch".into(),
                chapters: 1,
                files: vec![library::ExportedFileRecord {
                    path: "/tmp/test.xtch".into(),
                    bytes: 4,
                }],
                ..Default::default()
            });
            s.go(Page::Library);
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "shelf-3");
    assert!(cx.debug_bounds("library-empty-saved").is_some());
    click(cx, "shelf-0");
    click(cx, "library-filter");
    cx.simulate_keystrokes("z z z");
    cx.run_until_parked();
    assert!(cx.debug_bounds("library-empty-filter").is_some());
    press_keys(cx, "tab");
    click(cx, "clear-library-filter");
    assert!(cx.debug_bounds("library-empty-filter").is_none());
    assert!(cx.update(|w, cx| view.read(cx).filter.read(cx).focus_handle(cx).is_focused(w)));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    assert!(cx.debug_bounds("library-empty-filter").is_some());
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.run_until_parked();
    hover_poster(cx, 0);
    click(cx, "more-0");
    click(cx, "library-Information");
    assert_eq!(cx.debug_bounds("modal-panel").unwrap().size.width, px(460.));
    assert!(cx.debug_bounds("info-export-file-0").is_some());
    cx.simulate_click(gpui::point(px(30.), px(30.)), Default::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("modal-panel").is_none());
}

#[gpui::test]
fn library_scroll_keeps_tools_pinned_and_last_row_accessible(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            for n in 0..120 {
                s.db.add_saved(&format!("Book {n}"), vec![], &s.settings.conversion, n);
            }
            s.go(Page::Library);
            cx.notify();
        })
    });
    cx.run_until_parked();
    let tools = cx.debug_bounds("library-filter").unwrap();
    let first = cx.debug_bounds("poster-119").unwrap();
    assert_eq!(first.left(), px(36.));
    assert!(cx.debug_bounds("poster-0").is_none());
    let start = gpui::point(px(1434.), px(10.));
    let end = gpui::point(px(1434.), px(899.));
    use gpui::MouseButton::Left;
    cx.update(|w, cx| w.simulate_mouse_move(start, cx));
    cx.simulate_mouse_down(start, Left, Default::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(end, Left, Default::default());
    cx.simulate_mouse_up(end, Left, Default::default());
    cx.run_until_parked();
    let last = cx
        .debug_bounds("poster-0")
        .expect("last title via scrollbar");
    assert!(last.bottom() < cx.debug_bounds("dock-Library").unwrap().top());
    assert_eq!(cx.debug_bounds("library-filter").unwrap(), tools);
    click(cx, "library-filter");
    cx.simulate_keystrokes("1 1 9");
    cx.run_until_parked();
    assert!(cx.debug_bounds("poster-119").is_some());
    assert_eq!(cx.debug_bounds("poster-119").unwrap().top(), first.top());
}

#[gpui::test]
fn library_views_menus_and_selection(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, temp.path());
            s.db.add_saved("Later", vec![], &s.settings.conversion, 0);
            s.exports.add(library::ExportRecord {
                series_id: s.book.clone(),
                chapters: 1,
                chapter_keys: vec!["chapter-1".into()],
                ..Default::default()
            });
            s.go(Page::Library);
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "shelf-3");
    assert!(cx.debug_bounds("poster-1").is_some());
    assert!(cx.debug_bounds("poster-0").is_none());
    click(cx, "shelf-2");
    assert!(cx.debug_bounds("poster-1").is_none());
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.shelf.exported(&s.book), 1)
    });
    click(cx, "library-sort");
    click(cx, "library-Recently read");
    let hover = |cx: &mut VisualTestContext| {
        let at = cx.debug_bounds("poster-0").unwrap().center();
        cx.update(|w, cx| w.simulate_mouse_move(at, cx));
        cx.run_until_parked()
    };
    hover(cx);
    click(cx, "more-0");
    click(cx, "library-Information");
    click(cx, "shelf-done");
    hover(cx);
    click(cx, "check-0");
    assert_eq!(cx.update(|_, cx| view.read(cx).shelf.selected.len()), 1);
    click(cx, "library-selection-menu");
    click(cx, "remove-selection");
    click(cx, "keep-selection");
    assert_eq!(cx.update(|_, cx| view.read(cx).db.series.len()), 2);
    assert!(cx.debug_bounds("library-actions").is_none());
    hover(cx);
    click(cx, "check-0");
    click(cx, "export-selection");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Export);
}

#[gpui::test]
fn late_chapter_responses_cannot_overwrite_a_reopened_series(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.open_chapters("Book".into(), vec![], false);
            let before = s.series.generation;
            s.open_chapters("Book".into(), vec![], false);
            s.handle(
                super::Event::Chapters(s.series.generation, Err(anyhow::anyhow!("latest"))),
                cx,
            );
            s.handle(
                super::Event::Chapters(before, Err(anyhow::anyhow!("old"))),
                cx,
            );
            assert!(
                matches!(&s.series.state, super::series::LoadState::Failed(e) if e == "latest")
            );
        })
    });
}

fn online_series(s: &mut Point, cx: &mut gpui::Context<Point>) {
    let sources = ["One", "Two"]
        .into_iter()
        .map(|id| library::SavedSource {
            source_id: id.to_owned(),
            source_name: id.to_owned(),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let title = "North".to_owned();
    s.start_series(title.clone(), sources, Page::Chapters);
    let merged = search::merge_chapters(&[
        (1..=5)
            .map(|n| catalog::fake::chapter(n, n as f64, 100))
            .collect(),
        vec![
            catalog::fake::chapter(12, 2., 200),
            catalog::fake::chapter(15, 5., 200),
        ],
    ]);
    let requests = pipeline::requests_from_merged(&merged, &["One".into(), "Two".into()]);
    s.db.record_chapter(
        &title,
        &s.settings.conversion,
        library::DownloadedChapter {
            key: requests[0].key.clone().unwrap(),
            number: Some(1.),
            name: "First".into(),
            source_id: "One".into(),
            pages: 1,
            ..Default::default()
        },
        0,
    );
    s.refresh_saved_chapters();
    s.queue.add(super::transfers::batch(
        title,
        vec![requests[4].clone()],
        Default::default(),
    ));
    s.chapters = requests;
    s.series.merged = merged;
    s.refresh_downloads();
    s.sort_chapters(cx);
    s.picked = (0..5).collect();
    s.settings.ask_download_folder = true;
    cx.notify();
}

#[gpui::test]
fn found_series_becomes_a_removable_library_entry_only_after_save(cx: &mut TestAppContext) {
    use super::{Command, Event};
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            online_series(s, cx);
            s.db = Default::default();
            s.queue = Default::default();
            s.picked.clear();
            s.refresh_saved_chapters();
            s.series.info = Some(library::SeriesInfo {
                author: "A".into(),
                artist: "B".into(),
                status: "Ongoing".into(),
                description: "A short story.".into(),
                ..Default::default()
            });
            cx.notify()
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("best-source").is_some());
    assert!(cx.debug_bounds("series-status").is_none());
    assert!(cx.debug_bounds("empty-downloads").is_some());
    click(cx, "add-series");
    let (
        Command::SaveResult {
            title,
            sources,
            count: total,
            announce: true,
        },
        _,
    ) = rx.try_recv().unwrap()
    else {
        panic!("expected save")
    };
    assert_eq!(total, Some(5));
    assert_eq!(title, "North");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let mut db = s.db.clone();
            db.add_saved(&title, sources, &s.settings.conversion, 100);
            s.handle(Event::Library(db), cx);
            cx.notify()
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("best-source").is_none());
    assert!(cx.debug_bounds("series-status").is_some());
    assert!(cx.debug_bounds("not-downloaded").is_some());
    click(cx, "remove-series");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("confirm-library-delete").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Chapters);
    click(cx, "remove-series");
    click(cx, "keep-selection");
    assert!(rx.is_empty());
    click(cx, "remove-series");
    click(cx, "confirm-library-delete");
    let id = library::series_id("North");
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|(cmd, _)| matches!(cmd, Command::Delete(ids,false) if ids==[id.clone()]))
    );
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Chapters);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(Event::Library(Default::default()), cx);
            cx.notify()
        })
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Library);
}

#[gpui::test]
fn saved_series_can_expand_a_cut_description_without_losing_chapters(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.picked.clear();
            s.series.info = Some(library::SeriesInfo {
                description: "One line.\n".repeat(10),
                ..Default::default()
            });
            cx.notify();
        })
    });
    cx.run_until_parked();
    let small = cx.debug_bounds("series-description").unwrap();
    assert!(small.size.height <= px(140.));
    click(cx, "read-more");
    let large = cx.debug_bounds("series-description").unwrap();
    assert!(large.size.height > small.size.height);
    click(cx, "read-more");
    assert_eq!(small, cx.debug_bounds("series-description").unwrap());
    assert!(cx.debug_bounds("chapter-row-0").is_some());
}

#[gpui::test]
fn chapter_selection_keeps_its_table_and_avoids_the_dock(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.picked.clear();
        })
    });
    cx.run_until_parked();
    let table = cx.debug_bounds("chapter-head").unwrap();
    let hint = cx
        .debug_bounds("chapter-hint")
        .expect("show the count and how to sort");
    assert!(cx.debug_bounds("chapter-actions").is_none());
    click(cx, "chapter-row-1");
    assert_eq!(cx.debug_bounds("chapter-head").unwrap(), table);
    assert_eq!(cx.debug_bounds("chapter-hint").unwrap(), hint);
    let bar = cx.debug_bounds("chapter-actions").unwrap();
    let add = cx.debug_bounds("download-picked").unwrap();
    assert_eq!(bar.bottom(), px(900.));
    assert_eq!(bar.left(), px(0.));
    assert_eq!(bar.size.height, px(76.));
    assert!(add.right() <= bar.right());
    assert!(bar.right() <= px(580.));
    assert!(add.size.width <= px(42.));
    cx.simulate_resize(gpui::size(px(840.), px(900.)));
    cx.run_until_parked();
    let bar = cx.debug_bounds("chapter-actions").unwrap();
    assert_eq!(bar.bottom(), px(812.));
    assert_eq!(bar.left(), px(12.));
    assert_eq!(bar.right(), px(828.));
    click(cx, "download-source");
    click(cx, "use-source-0");
    assert_eq!(cx.update(|_, cx| view.read(cx).picked.len()), 1);
    cx.simulate_resize(gpui::size(px(1920.), px(1080.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("download-picked").unwrap().size.width > px(100.));
}

#[gpui::test]
fn long_chapter_tables_fit_and_scroll_independently_of_the_heading(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.queue = Default::default();
            s.picked.clear();
            s.series.merged = s.series.merged.iter().cycle().take(200).cloned().collect();
            s.chapters = s.chapters.iter().cycle().take(200).cloned().collect();
            for (i, ch) in s.series.merged.iter_mut().enumerate() {
                ch.number = Some((200 - i) as f64)
            }
            s.sort_chapters(cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    let table = cx.debug_bounds("chapter-table").unwrap();
    let head = cx.debug_bounds("chapter-head").unwrap();
    assert_eq!(table.left(), px(36.));
    assert_eq!(table.right(), px(1392.));
    assert!((table.bottom() - px(757.)).abs() <= px(1.));
    let start = gpui::point(table.right() - px(6.), table.top() + px(10.));
    let end = gpui::point(start.x, table.bottom() - px(2.));
    use gpui::MouseButton::Left;
    cx.update(|window, cx| window.simulate_mouse_move(start, cx));
    cx.simulate_mouse_down(start, Left, Default::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(end, Left, Default::default());
    cx.simulate_mouse_up(end, Left, Default::default());
    cx.run_until_parked();
    assert_eq!(head, cx.debug_bounds("chapter-head").unwrap());
    assert!(cx.debug_bounds("chapter-row-199").unwrap().bottom() <= table.bottom());
    cx.simulate_resize(gpui::size(px(840.), px(610.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("chapter-table").unwrap().size.height >= px(220.));
}

#[gpui::test]
fn series_queue_actions_respond_to_download_state(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| view.update(cx, online_series));
    cx.run_until_parked();
    assert!(cx.debug_bounds("series-retry").is_none());
    click(cx, "series-downloads");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Tasks);
}

#[gpui::test]
fn dock_restores_the_open_series_until_its_origin_is_clicked_again(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    click(cx, "dock-Library");
    cx.update(|_, cx| view.update(cx, online_series));
    cx.run_until_parked();
    let label = cx.debug_bounds("dock-label").unwrap();
    assert!(
        (label.center().x - cx.debug_bounds("dock-Library").unwrap().center().x).abs() <= px(1.)
    );
    click(cx, "dock-Export");
    click(cx, "dock-Library");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Chapters);
        assert_eq!(s.picked.len(), 5);
        assert_eq!(s.book, library::series_id("North"));
    });
    click(cx, "dock-Library");
    click(cx, "dock-Settings");
    click(cx, "dock-Library");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Library);
}

#[gpui::test]
fn deleting_a_downloading_series_waits_for_its_final_chapter_write(cx: &mut TestAppContext) {
    use super::{Command, Event};
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.busy = true;
            s.downloading = true;
            let id = library::series_id("Live");
            s.queue.add(super::transfers::batch(
                "Live".into(),
                vec![pipeline::ChapterRequest {
                    name: "First".into(),
                    key: Some("c1".into()),
                    number: Some(1.),
                    options: vec![],
                }],
                Default::default(),
            ));
            s.queue.start(1);
            s.queue.batches[0].cancel = s.flag.clone();
            s.send(Command::Delete(vec![id.clone()], false), "Deleting…");
            assert!(s.flag.is_cancelled());
            assert!(
                std::iter::from_fn(|| rx.try_recv().ok())
                    .all(|(cmd, _)| !matches!(cmd, Command::Delete(..)))
            );
            s.handle(Event::Finished(Err(anyhow::anyhow!("Cancelled"))), cx);
            assert!(
                std::iter::from_fn(|| rx.try_recv().ok()).any(
                    |(cmd, _)| matches!(cmd, Command::Delete(ids, false) if ids == [id.clone()])
                )
            );
        });
    })
}

fn export_in_progress(s: &mut Point, cx: &mut gpui::Context<Point>) {
    use super::Event;
    use pipeline::JobEvent;
    s.delivery.flag = Some(pipeline::CancelFlag::new());
    s.handle(Event::ExportStarted("north".into(), "North".into(), 2), cx);
    s.handle(
        Event::ExportProgress(JobEvent::ChapterStarted {
            index: 0,
            total: 2,
            name: "One".into(),
        }),
        cx,
    );
    s.handle(
        Event::ExportProgress(JobEvent::PageDone {
            chapter_index: 0,
            done: 3,
            total: 4,
        }),
        cx,
    );
    assert_eq!(s.delivery.progress.fraction(), 0.375);
    cx.notify();
}

#[gpui::test]
fn close_active_export_requires_confirmation_and_preserves_work_on_escape(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| view.update(cx, export_in_progress));
    cx.run_until_parked();
    let flag = cx.update(|_, cx| view.read(cx).delivery.flag.as_ref().unwrap().clone());
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    assert!(cx.debug_bounds("quit-anyway").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("quit-anyway").is_none());
    assert!(!flag.is_cancelled());
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    click(cx, "keep-working");
    assert!(!flag.is_cancelled());
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    click(cx, "quit-anyway");
    assert!(flag.is_cancelled());
}

#[gpui::test]
fn idle_or_paused_window_can_close_without_prompt(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    assert!(cx.simulate_close());
    cx.update(|_, cx| view.update(cx, export_in_progress));
    cx.run_until_parked();
    click(cx, "task-chip");
    click(cx, "pause-export");
    assert!(cx.simulate_close());
}

#[gpui::test]
fn restored_exports_stay_paused_and_recheck_usb_before_resuming(cx: &mut TestAppContext) {
    use super::{Command, Event};
    use mangapoint_desktop_core::{
        drive_identity::DriveIdentity,
        export::{SavedExport, SavedExportItem},
    };
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    let ids = ["first", "second"];
    let drive = |name: &str| DriveIdentity {
        name: name.into(),
        total_bytes: 1024,
    };
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.handle(
                Event::ExportPlan(Box::new(SavedExport {
                    items: ids
                        .map(|id| SavedExportItem {
                            series_id: id.into(),
                            keys: vec!["ch".into()],
                        })
                        .to_vec(),
                    ..Default::default()
                })),
                cx,
            );
            cx.notify();
        });
    });
    cx.run_until_parked();
    click(cx, "dock-Tasks");
    assert!(rx.is_empty());
    click(cx, "drop-waiting-1");
    assert!(matches!(rx.try_recv().unwrap().0, Command::RemoveExport(id) if id == "second"));
    click(cx, "pause-export");
    assert!(matches!(
        rx.try_recv().unwrap().0,
        Command::ResumeExport(None)
    ));
    let changed = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.handle(
                    Event::DriveChanged("/media/reader".into(), drive("Reader"), drive("Disk")),
                    cx,
                );
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    changed(cx);
    click(cx, "cancel-drive");
    assert!(rx.is_empty());
    click(cx, "pause-export");
    assert!(matches!(
        rx.try_recv().unwrap().0,
        Command::ResumeExport(None)
    ));
    changed(cx);
    click(cx, "confirm-drive");
    assert!(
        matches!(rx.try_recv().unwrap().0, Command::ResumeExport(Some(d)) if d == drive("Disk"))
    );
}

#[gpui::test]
fn task_meters_slide_until_the_count_is_known_and_retarget_without_jumping(
    cx: &mut TestAppContext,
) {
    use super::Event;
    use pipeline::JobEvent;
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.delivery.flag = Some(pipeline::CancelFlag::new());
            s.handle(Event::ExportStarted("north".into(), "North".into(), 2), cx);
            s.handle(
                Event::ExportProgress(JobEvent::ChapterStarted {
                    index: 0,
                    total: 2,
                    name: "A chapter".into(),
                }),
                cx,
            );
            s.go(Page::Tasks);
            cx.notify();
        })
    });
    cx.run_until_parked();
    let moving = cx.debug_bounds("chapter-busy").expect("indeterminate bar");
    advance_frame(cx, 550);
    let centered = cx.debug_bounds("chapter-busy").unwrap();
    assert!(centered.left() > moving.right());
    let set = |cx: &mut VisualTestContext, done| {
        cx.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.handle(
                    Event::ExportProgress(JobEvent::PageDone {
                        chapter_index: 0,
                        done,
                        total: 8,
                    }),
                    cx,
                );
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    let width = |cx: &mut VisualTestContext| cx.debug_bounds("chapter-fill").unwrap().size.width;
    set(cx, 2);
    assert!(cx.debug_bounds("chapter-busy").is_none());
    advance_frame(cx, 255);
    let quarter = width(cx);
    set(cx, 4);
    assert_eq!(width(cx), quarter);
    advance_frame(cx, 90);
    let between = width(cx);
    assert!(between > quarter && between < quarter * 2.);
    set(cx, 8);
    assert_eq!(width(cx), between);
    advance_frame(cx, 255);
    assert!((width(cx) - quarter * 4.).abs() <= px(3.));
}

#[gpui::test]
fn export_progress_switches_to_bytes_and_an_error_can_be_dismissed(cx: &mut TestAppContext) {
    use super::Event;
    use pipeline::JobEvent;
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            export_in_progress(s, cx);
            s.go(Page::Tasks);
            s.handle(
                Event::ExportProgress(JobEvent::ChapterDone { index: 0 }),
                cx,
            );
            s.handle(
                Event::ExportProgress(JobEvent::Writing {
                    file: "one.xtc".into(),
                }),
                cx,
            );
            s.handle(
                Event::ExportProgress(JobEvent::Sent {
                    done: 128,
                    total: 512,
                }),
                cx,
            );
            assert_eq!(s.delivery.progress.fraction(), 0.25);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("export-writing").is_some());
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(Event::ExportProgress(JobEvent::Flushing), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("export-flushing").is_some());
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(
                Event::ExportFinished(Err(anyhow::anyhow!("No space left"))),
                cx,
            );
            cx.notify();
        })
    });
    cx.run_until_parked();
    let dismiss = cx.debug_bounds("dismiss-export-error").unwrap();
    assert_eq!(dismiss.size, gpui::size(px(47.), px(34.)));
    assert_eq!(
        cx.debug_bounds("dismiss-export-error-glyph").unwrap().size,
        gpui::size(px(14.), px(14.))
    );
    click(cx, "dismiss-export-error");
    assert!(cx.update(|_, cx| view.read(cx).tasks_empty()));
}

#[gpui::test]
fn running_export_chip_opens_tasks_and_tracks_pauses(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| view.update(cx, export_in_progress));
    cx.run_until_parked();
    let chip = cx.debug_bounds("task-chip").unwrap();
    assert!(chip.left() > cx.debug_bounds("dock-Export").unwrap().right());
    assert!(cx.debug_bounds("task-fill").unwrap().size.width > px(0.));
    click(cx, "task-chip");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Tasks);
    assert!(cx.debug_bounds("task-chip").is_none());
    click(cx, "pause-export");
    assert!(cx.update(|_, cx| view.read(cx).delivery.flag.as_ref().unwrap().is_paused()));
    click(cx, "pause-export");
    assert!(!cx.update(|_, cx| view.read(cx).delivery.flag.as_ref().unwrap().is_paused()));
    click(cx, "dock-Library");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(super::Event::ExportFinished(Ok("Done".into())), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("task-chip").is_none());
}

#[gpui::test]
fn download_dialog_applies_the_override_only_to_the_confirmed_batch(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.tx = tx;
            s.settings.page_quality = library::PageQuality::Save;
        })
    });
    cx.run_until_parked();
    click(cx, "download-picked");
    let modal = cx.debug_bounds("modal-panel").unwrap();
    assert_eq!(modal.size.width, px(460.));
    let buttons = cx.debug_bounds("confirm-download").unwrap();
    assert_eq!(modal.bottom() - buttons.bottom(), px(24.));
    assert_eq!(buttons.size.height, px(38.));
    assert!(modal.bottom() < cx.update(|w, _| w.viewport_size().height));
    click(cx, "download-quality-original");
    click(cx, "download-dont-ask");
    cx.simulate_click(gpui::point(px(30.), px(30.)), Default::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("modal-panel").is_none());
    assert!(rx.is_empty());
    assert!(cx.update(|_, cx| view.read(cx).settings.ask_download_folder));
    assert_eq!(cx.update(|_, cx| view.read(cx).queue.batches.len()), 1);
    click(cx, "download-picked");
    // Choose folder, both quality choices, the switch and two actions.
    let mut stops = Vec::new();
    for _ in 0..6 {
        press_keys(cx, "tab");
        let focus = cx.update(|w, cx| w.focused(cx).unwrap());
        assert!(
            in_modal(cx) && !stops.contains(&focus),
            "missing dialog stop {}",
            stops.len() + 1
        );
        stops.push(focus);
    }
    press_keys(cx, "tab tab tab");
    assert_eq!(cx.update(|w, cx| w.focused(cx).unwrap()), stops[2]);
    press_keys(cx, "space tab space tab tab enter");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert!(!s.settings.ask_download_folder);
        assert_eq!(s.settings.page_quality, library::PageQuality::Save);
        assert_eq!(s.queue.batches.len(), 2);
        assert_eq!(s.queue.batches[1].quality, Some(library::PageQuality::Full));
    });
    let prefs = std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(|(cmd, _)| {
            if let super::Command::Settings(st) = cmd {
                Some(st)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(prefs.len(), 1);
    assert!(!prefs[0].ask_download_folder);
    assert_eq!(prefs[0].page_quality, library::PageQuality::Save);
}

#[gpui::test]
fn choosing_default_quality_does_not_pin_a_saved_format(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| view.update(cx, online_series));
    cx.run_until_parked();
    click(cx, "download-picked");
    click(cx, "download-quality-original");
    click(cx, "download-quality-setting");
    click(cx, "confirm-download");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert!(s.settings.ask_download_folder);
        // Batches with the same quality and source join in the queue.
        assert_eq!(s.queue.batches.len(), 1);
        assert_eq!(s.queue.batches[0].requests.len(), 4);
        assert_eq!(s.queue.batches[0].quality, None);
    });
}

#[gpui::test]
fn mixed_chapter_actions_fit_the_source_and_both_buttons(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.picked = (0..4).collect();
        });
    });
    cx.run_until_parked();
    let mut bounds = |id| cx.debug_bounds(id).unwrap();
    let source = bounds("download-source");
    assert_eq!(source.size.width, px(228.));
    let delete = bounds("delete-picked");
    assert_eq!(delete.size.width, px(39.));
    assert_eq!(delete.left(), source.right() + px(10.));
    let add = bounds("download-picked");
    assert_eq!(add.left(), delete.right() + px(10.));
    assert_eq!(add.size.width, px(40.));
    assert!(add.right() <= bounds("chapter-actions").right() - px(34.));
}

#[gpui::test]
fn one_source_shows_unavailable_and_excludes_queued_and_saved(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| view.update(cx, online_series));
    cx.run_until_parked();
    click(cx, "download-source");
    let source = cx.debug_bounds("download-source").unwrap();
    let first = cx.debug_bounds("use-adaptive").unwrap();
    let last = cx.debug_bounds("use-source-1").unwrap();
    assert_eq!(last.bottom() + px(1.), source.top());
    assert_eq!(first.size.height, px(25.));
    assert_eq!(first.left(), source.left() + px(1.));
    cx.simulate_keystrokes("end escape");
    assert!(cx.debug_bounds("use-source-1").is_none());
    assert!(cx.debug_bounds("not-offered").is_none());
    click(cx, "download-source");
    cx.simulate_keystrokes("end enter");
    assert!(cx.debug_bounds("not-offered").is_some());
    click(cx, "download-source");
    cx.simulate_keystrokes("home enter");
    assert!(cx.debug_bounds("not-offered").is_none());
    click(cx, "download-source");
    click(cx, "use-source-1");
    assert!(cx.debug_bounds("not-offered").is_some());
    click(cx, "download-source");
    click(cx, "use-adaptive");
    assert!(cx.debug_bounds("not-offered").is_none());
    click(cx, "download-source");
    click(cx, "use-source-1");
    let action = cx.debug_bounds("download-picked").unwrap();
    assert!(action.right() <= cx.debug_bounds("chapter-actions").unwrap().right());
    click(cx, "download-picked");
    click(cx, "confirm-download");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(
            s.page,
            Page::Chapters,
            "adding a chapter leaves the series open"
        );
        assert!(s.picked.is_empty());
        assert_eq!(s.queue.batches.len(), 2);
        let pending = &s.queue.batches[1].requests;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].number, Some(2.));
        assert_eq!(pending[0].options.len(), 1);
        assert_eq!(pending[0].options[0].source_id, "Two");
    });
}

#[gpui::test]
fn selected_download_deletion_needs_confirmation(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.tx = tx;
        })
    });
    cx.run_until_parked();
    click(cx, "delete-picked");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("keep-picked").is_none());
    assert!(cx.debug_bounds("delete-picked").is_some());
    click(cx, "delete-picked");
    click(cx, "keep-picked");
    assert!(rx.is_empty());
    click(cx, "delete-picked");
    click(cx, "confirm-delete-picked");
    // A queued batch for North would download back into the same series.
    assert!(matches!(
        rx.try_recv().unwrap().0,
        super::Command::SaveQueue(_)
    ));
    assert!(!cx.update(|_, cx| {
        view.read(cx)
            .queue
            .series_has_work(&library::series_id("North"))
    }));
    let (super::Command::DeleteChapters(id, keys), _) = rx.try_recv().unwrap() else {
        panic!("expected deletion")
    };
    assert_eq!(id, library::series_id("North"));
    assert_eq!(keys, vec![library::chapter_key(Some(1.), 1)]);
}

#[gpui::test]
fn series_sort_range_filter_and_export(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, temp.path());
            let b = &mut s.db.series[0];
            // This case exercises the downloadable chapter grid. Imported books
            // use their own editable table in saved reading order.
            b.imported = None;
            b.chapters.push(library::DownloadedChapter {
                key: "chapter-2".into(),
                name: "Second".into(),
                number: Some(2.),
                pages: 2,
                ..Default::default()
            });
            s.select(s.book.clone());
            cx.notify()
        })
    });
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| view.read(cx).series.shown.clone()),
        vec![1, 0]
    );
    let head = cx.debug_bounds("chapter-head").unwrap();
    let row = cx.debug_bounds("chapter-row-0").unwrap();
    assert!(
        (head.size.width - row.size.width).abs() <= px(1.),
        "row {row:?}, heading {head:?}"
    );
    click(cx, "sort-No.");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).series.shown.clone()),
        vec![0, 1]
    );
    click(cx, "chapter-filter");
    cx.simulate_input("Second");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| view.read(cx).series.shown.clone()),
        vec![1]
    );
    click(cx, "check-all");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).picked.clone()),
        std::collections::BTreeSet::from([1])
    );
    click(cx, "chapter-range");
    cx.simulate_input("1");
    click(cx, "chapter-select");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).picked.clone()),
        std::collections::BTreeSet::from([0])
    );
    click(cx, "export-picked");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Export);
        assert_eq!(
            s.export_keys,
            std::collections::BTreeSet::from(["chapter-1".into(), "chapter-2".into()]),
            "the series action opens the standard export plan, independently of the download selection",
        );
        assert_eq!(s.ui.chapter, 0);
    });
}

fn finished_batch(s: &mut Point) {
    let book = &s.db.series[0];
    let mut batch =
        super::transfers::batch(book.title.clone(), s.chapters.clone(), Default::default());
    batch.series_id = book.id.clone();
    let added = s.queue.add(batch);
    assert!(added.chapters > 0);
    let id = s.queue.batches.last().unwrap().id;
    s.queue.finish(
        id,
        super::queue::BatchStatus::Done,
        "Downloaded 1 chapter".into(),
        vec![],
        vec![],
    );
}

#[gpui::test]
fn task_badge_counts_running_and_waiting_but_not_paused_batches(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.tx = tx;
            s.queue.paused = true;
            s.go(Page::Tasks);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("dock-badge").is_some());
    click(cx, "pause-batch-1");
    assert!(cx.debug_bounds("dock-badge").is_none());
    click(cx, "pause-batch-1");
    assert!(cx.debug_bounds("dock-badge").is_some());
    click(cx, "pause-all");
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|(job, _)| matches!(job, super::Command::Download { .. }))
    );
    assert!(cx.update(|_, cx| view.read(cx).downloading));
    assert!(cx.debug_bounds("dock-badge").is_some());
}

#[gpui::test]
fn finished_download_actions_distinguish_history_and_saved_files(cx: &mut TestAppContext) {
    use super::Command;
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    let id = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.tx = tx;
            finished_batch(s);
            s.go(Page::Tasks);
            cx.notify();
            s.book.clone()
        })
    });
    cx.run_until_parked();
    let cover = cx.debug_bounds("task-cover-1").unwrap();
    assert_eq!(cover.size, gpui::size(px(54.), px(81.)));
    assert!(cx.debug_bounds("task-export-hint").is_some());
    click(cx, "clear-downloads");
    let confirm = cx.debug_bounds("confirm-tasks").unwrap();
    let keep = cx.debug_bounds("keep-tasks").unwrap();
    let viewport = cx.update(|w, _| w.viewport_size());
    assert_eq!(confirm.right(), viewport.width * 0.5 + px(230. - 24.));
    assert_eq!(confirm.size.height, px(38.));
    assert_eq!(confirm.left() - keep.right(), px(10.));
    // Clicking behind a destructive prompt must not cancel or activate the underlying control.
    cx.simulate_click(cover.center(), Default::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("keep-tasks").is_some());
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Tasks);
    click(cx, "keep-tasks");
    assert_eq!(
        cx.debug_bounds("delete-downloads-1-glyph").unwrap().size,
        gpui::size(px(18.), px(18.))
    );
    click(cx, "delete-downloads-1");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("confirm-tasks").is_none());
    assert!(rx.is_empty());
    click(cx, "delete-downloads-1");
    click(cx, "confirm-tasks");
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|(cmd, _)| matches!(cmd,Command::Delete(ids,true) if ids==[id.clone()]))
    );
    click(cx, "clear-downloads");
    click(cx, "confirm-tasks");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert!(s.queue.batches.is_empty());
        assert_eq!(s.db.find(&id).unwrap().chapters.len(), 1);
    });
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .all(|(cmd, _)| matches!(cmd, Command::SaveQueue(_)))
    );
}

#[gpui::test]
fn task_history_scrolls_to_the_oldest_record_and_recovers_after_clear(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(840.), px(610.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            finished_batch(s);
            let batch = s.queue.batches[0].clone();
            for id in 2..=350 {
                let mut past = batch.clone();
                past.id = id;
                s.queue.batches.push(past);
            }
            s.go(Page::Tasks);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("task-cover-350").is_some());
    assert!(cx.debug_bounds("task-cover-1").is_none());
    let top = gpui::point(px(834.), px(7.));
    let end = gpui::point(px(834.), px(609.));
    use gpui::MouseButton::Left;
    for (start, stop, selector) in [
        (top, end, "task-cover-1"),
        (end - gpui::point(px(0.), px(7.)), top, "task-cover-350"),
    ] {
        cx.update(|window, cx| window.simulate_mouse_move(start, cx));
        cx.simulate_mouse_down(start, Left, Default::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(stop, Left, Default::default());
        cx.simulate_mouse_up(stop, Left, Default::default());
        cx.run_until_parked();
        let cover = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        assert!(cover.top() >= px(0.) && cover.bottom() <= px(610.));
    }
    click(cx, "clear-downloads");
    click(cx, "confirm-tasks");
    assert!(cx.debug_bounds("find-series").is_some());
}

#[gpui::test]
fn task_history_opens_the_series_and_dismisses_single_rows(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            finished_batch(s);
            finished_batch(s);
            s.go(Page::Tasks);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("task-cover-2").unwrap().top()
            < cx.debug_bounds("task-cover-1").unwrap().top()
    );
    click(cx, "dismiss-download-2");
    assert!(cx.debug_bounds("task-cover-2").is_none());
    click(cx, "task-book-1");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Book);
}

#[gpui::test]
fn exported_file_presence_removal_and_preset_menu(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    let local = dir.path().join("present.xtc");
    std::fs::write(&local, b"saved").unwrap();
    let gone = dir.path().join("missing.xtc");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.exports.add(library::ExportRecord {
                id: "r".into(),
                title: "Book".into(),
                target: "folder /mnt".into(),
                settings: Some(Default::default()),
                format: "xtc".into(),
                files: [&local, &gone]
                    .into_iter()
                    .map(|p| library::ExportedFileRecord {
                        path: p.display().to_string(),
                        bytes: 5,
                    })
                    .collect(),
                ..Default::default()
            });
            s.go(Page::Tasks);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("task-download-hint").is_some());
    let delete = cx.debug_bounds("delete-export-r-0").unwrap();
    let forget = cx.debug_bounds("forget-export-r-1").unwrap();
    assert_eq!(
        delete.right(),
        forget.right(),
        "part actions share a right edge"
    );
    assert_eq!(forget.top() - delete.top(), px(40.));
    assert_eq!(forget.size, gpui::size(px(47.), px(34.)));
    assert!(forget.right() > cx.update(|w, _| w.viewport_size().width * 0.5));
    assert_eq!(
        cx.debug_bounds("delete-export-r-0-glyph").unwrap().size,
        gpui::size(px(14.), px(14.))
    );
    click(cx, "forget-export-r-1");
    assert!(
        matches!(rx.try_recv().unwrap().0,super::Command::ForgetFile(id,path,false) if id=="r" && path==gone.display().to_string())
    );
    click(cx, "delete-export-r-0");
    click(cx, "keep-tasks");
    assert!(local.exists() && rx.is_empty());
    let trigger = cx.debug_bounds("export-menu-r").unwrap();
    cx.simulate_click(
        trigger.origin + gpui::point(px(9.), px(15.)),
        Default::default(),
    );
    cx.run_until_parked();
    let popup = cx.debug_bounds("export-record-actions").expect("menu");
    assert_eq!(popup.right(), trigger.right());
    assert_eq!(popup.top(), trigger.bottom() + px(6.));
    assert_eq!(popup.size, gpui::size(px(260.), px(86.)));
    press_keys(cx, "tab enter");
    assert!(cx.debug_bounds("task-save-preset").is_none());
    click(cx, "export-menu-r");
    click(cx, "task-save-preset");
    cx.update(|_, cx| {
        let all = view.read(cx).presets.all();
        for name in ["Book", "Book 2"] {
            assert!(all.iter().any(|e| e.preset.name == name));
        }
    });
    click(cx, "export-menu-r");
    click(cx, "task-delete-export");
    assert!(cx.debug_bounds("confirm-tasks").is_some());
    click(cx, "keep-tasks");
    assert!(local.exists());
}

#[gpui::test]
fn failed_chapters_can_be_retried_after_an_out_of_order_save(cx: &mut TestAppContext) {
    use super::{Command, Event};
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.go(Page::Tasks);
            let requests = ["first", "second"]
                .into_iter()
                .map(|name| pipeline::ChapterRequest {
                    name: name.into(),
                    key: Some(name.into()),
                    number: None,
                    options: vec![],
                })
                .collect();
            s.queue.add(super::transfers::batch(
                "Series".into(),
                requests,
                Default::default(),
            ));
            s.start_next();
            s.handle(Event::SavedChapter("second".into()), cx);
            s.handle(
                Event::DownloadProgress(pipeline::JobEvent::ChapterSkipped {
                    chapter_index: 0,
                    name: "first".into(),
                    reason: "offline".into(),
                }),
                cx,
            );
            s.handle(Event::Finished(Ok("1 downloaded, 1 failed".into())), cx);
            assert_eq!(s.queue.batches[0].failed, ["first"]);
            assert!(!s.downloading);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("failed-detail-1-0").is_some());
    click(cx, "retry-failed-1");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.status, "Trying 1 chapter again.");
        assert!(s.downloading);
        assert_eq!(s.queue.running().unwrap().plan, ["first"]);
        assert!(s.queue.batches[0].failed.is_empty());
    });
    let sent: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(|(job, _)| match job {
            Command::Download { requests, .. } => Some(requests.len()),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [2, 1]);
    click(cx, "pause-batch");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(Event::Finished(Err(anyhow::anyhow!("cancelled"))), cx);
            assert!(!s.downloading);
            assert!(s.queue.running().is_none());
            assert_eq!(s.queue.batches[1].status, super::queue::BatchStatus::Paused);
            assert_eq!(s.queue.batches[1].plan, ["first"]);
        })
    });
}

#[gpui::test]
fn download_preferences_and_live_progress(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    click(cx, "dock-Settings");
    click(cx, "settings-2");
    click(cx, "speed-Advanced");
    click(cx, "limit-0");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("999");
    cx.simulate_keystrokes("enter");
    click(cx, "spread-sources");
    click(cx, "quality-Full");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(
                s.settings.download.custom_chapters,
                library::DownloadLimits::MAX_CHAPTERS
            );
            assert!(s.settings.download.spread_sources);
            assert_eq!(s.settings.page_quality, library::PageQuality::Full);
            s.go(Page::Tasks);
            s.busy = true;
            s.downloading = true;
            s.queue.add(super::transfers::batch(
                "Live".into(),
                vec![pipeline::ChapterRequest {
                    name: "First".into(),
                    key: Some("c1".into()),
                    number: Some(1.),
                    options: vec![],
                }],
                Default::default(),
            ));
            s.queue.start(1);
            s.queue.batches[0].cancel = s.flag.clone();
            s.handle(
                super::Event::DownloadProgress(pipeline::JobEvent::ChapterStarted {
                    index: 0,
                    total: 1,
                    name: "First".into(),
                }),
                cx,
            );
            s.handle(
                super::Event::DownloadProgress(pipeline::JobEvent::PageDone {
                    chapter_index: 0,
                    done: 3,
                    total: 4,
                }),
                cx,
            );
            let progress = &s.queue.running().unwrap().progress;
            assert_eq!(progress.fraction(), 0.75);
            assert_eq!(progress.pages_seen, 3);
            cx.notify()
        })
    });
    cx.run_until_parked();
    // Queue pause lets the current download finish. Pausing the batch
    // itself cancels in-flight requests, then parks unsaved chapters.
    click(cx, "pause-all");
    assert!(cx.update(|_, cx| view.read(cx).queue.paused));
    assert!(!cx.update(|_, cx| view.read(cx).flag.is_cancelled()));
    click(cx, "pause-all");
    assert!(!cx.update(|_, cx| view.read(cx).queue.paused));
    click(cx, "pause-batch");
    assert!(cx.update(|_, cx| view.read(cx).queue.running().unwrap().pausing));
    click(cx, "cancel-all");
    click(cx, "keep-tasks");
    assert!(cx.update(|_, cx| view.read(cx).queue.has_work()));
    click(cx, "cancel-all");
    click(cx, "confirm-tasks");
    assert!(cx.update(|_, cx| {
        view.read(cx)
            .queue
            .running()
            .is_some_and(|b| b.progress.stopping)
            && view.read(cx).flag.is_cancelled()
    }));
}

fn open_sample(s: &mut Point) {
    let edges = super::service::page_edges(&s.pages);
    let pages = std::mem::take(&mut s.pages);
    s.prepare_reader(s.book.clone(), s.chapter.clone());
    s.show_pages(pages, edges);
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

fn scan_fixture(
    s: &mut Point,
    cx: &mut gpui::Context<Point>,
) -> async_channel::Receiver<super::service::Request> {
    // Observe the import commands after Library navigation (which can
    // independently queue a catalog refresh for older titles).
    s.go(Page::Library);
    let (tx, rx) = async_channel::unbounded();
    s.tx = tx;
    let input: Vec<_> = s
        .pages
        .iter()
        .map(|page| {
            let source = page.with_extension("jpg");
            std::fs::copy(page, &source).unwrap();
            source
        })
        .collect();
    s.scan_import(input.clone());
    assert!(matches!(rx.try_recv().unwrap().0, super::Command::Scan(..)));
    let mut result = pipeline::import::scan(&input, &pipeline::CancelFlag::new());
    assert_eq!(result.books.len(), 1);
    result.books[0].meta.title = "Before".into();
    result.books[0].number_chapters(&[]);
    s.handle(super::Event::Scanned(result), cx);
    s.handle(super::Event::Finished(Ok(String::new())), cx);
    cx.notify();
    rx
}

#[gpui::test]
fn import_review_edits_in_memory_until_confirmed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let rx = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            scan_fixture(s, cx)
        })
    });
    cx.run_until_parked();
    click(cx, "import-include");
    click(cx, "import-commit");
    assert!(rx.is_empty());
    click(cx, "import-include");
    click(cx, "import-title");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("New title");
    click(cx, "import-commit");
    let super::Command::Import(books, None, false) = rx.try_recv().unwrap().0 else {
        panic!("missing commit")
    };
    assert_eq!(books[0].book.meta.title, "New title");
    assert_eq!(books[0].book.included_pages(), 2);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(
                super::Event::ImportReport(Ok(super::imports::Report {
                    id: s.book.clone(),
                    title: "Saved".into(),
                    chapters: 1,
                    pages: 2,
                    ..Default::default()
                })),
                cx,
            );
            s.handle(super::Event::Finished(Ok("Imported".into())), cx);
            assert!(s.review.finished());
            s.close_import();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("toast-1").is_some());
    let rx = cx.update(|_, cx| view.update(cx, scan_fixture));
    cx.run_until_parked();
    click(cx, "import-cancel");
    assert!(rx.is_empty());
    assert!(!cx.update(|_, cx| view.read(cx).review.active()));
}

#[gpui::test]
fn empty_export_uses_sample_without_writing_to_library(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    click(cx, "dock-Export");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(160));
    cx.run_until_parked();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            assert!(s.export_book().unwrap().is_sample());
            assert!(s.preview.is_some());
            assert!(s.db.series.is_empty());
            assert!(s.export_batch(cx).is_none());
        })
    });
}

#[gpui::test]
fn export_uses_the_visible_location_without_a_second_dialog(cx: &mut TestAppContext) {
    use super::Command;
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            sample(s, dir.path());
            s.settings.export.output_dir = Some(dir.path().join("output"));
            s.export_only(s.book.clone());
            s.ui.destination = Some(library::ExportMethod::Usb);
            s.start_export(cx);
            assert_eq!(s.page, Page::Export);
            assert!(s.status.contains("Connect"));
            s.ui.destination = None;
            s.start_export(cx);
            assert_eq!(s.page, Page::Export);
            assert!(s.delivery.running());
        })
    });
    let targets: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(|(cmd, _)| match cmd {
            Command::Export(_, target) => Some(target),
            _ => None,
        })
        .collect();
    assert!(
        matches!(targets.as_slice(),[pipeline::ExportTarget::Folder{path}] if path==&dir.path().join("output"))
    );
}
#[gpui::test]
fn export_divider_highlight_animates_and_tracks_the_drag(cx: &mut TestAppContext) {
    use gpui::MouseButton::Left;
    let (_, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    let hit = cx.debug_bounds("split-presets").unwrap();
    let line = |cx: &mut VisualTestContext| {
        cx.debug_bounds("split-presets-line")
            .expect("resize indicator")
    };
    assert_eq!(hit.size.height, px(7.));
    assert_eq!(line(cx).size.height, px(1.));
    cx.simulate_mouse_move(hit.center(), None, Default::default());
    advance_frame(cx, 0);
    advance_frame(cx, 40);
    assert_eq!(line(cx).size.height, px(2.));
    advance_frame(cx, 90);
    assert_eq!(line(cx).size.height, px(3.));
    cx.simulate_mouse_down(hit.center(), Left, Default::default());
    cx.run_until_parked();
    let end = hit.center() - gpui::point(px(0.), px(58.));
    cx.simulate_mouse_move(end, Left, Default::default());
    advance_frame(cx, 140);
    assert_eq!(line(cx).size.height, px(3.));
    assert_eq!(line(cx).center().y, end.y);
    cx.simulate_mouse_up(end, Left, Default::default());
    cx.simulate_mouse_move(gpui::point(px(900.), px(722.)), None, Default::default());
    advance_frame(cx, 0);
    advance_frame(cx, 140);
    assert_eq!(line(cx).size.height, px(1.));
}

#[gpui::test]
fn resize_export_columns_and_panels(cx: &mut TestAppContext) {
    use gpui::MouseButton::Left;
    let (view, cx) = app(cx);
    let window = cx.windows()[0];
    cx.simulate_window_resize(window, gpui::size(px(1440.), px(900.)));
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| view.update(cx, |s, _| s.tx = tx));
    click(cx, "dock-Export");
    for (selector, dx, dy) in [
        ("split-left", 48., 0.),
        ("split-right", -22., 0.),
        ("split-presets", 0., -60.),
        ("split-series", 0., -16.),
        ("split-send", 0., 60.),
    ] {
        let start = cx.debug_bounds(selector).unwrap().center();
        let end = start + gpui::point(px(dx), px(dy));
        cx.simulate_mouse_down(start, Left, Default::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(end, Left, Default::default());
        cx.run_until_parked();
        cx.simulate_mouse_up(end, Left, Default::default());
        cx.run_until_parked();
        assert_eq!(
            cx.debug_bounds(selector).unwrap().center(),
            end,
            "{selector}"
        );
    }
    assert_eq!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|(job, _)| matches!(job, super::Command::SaveLayout(_)))
            .count(),
        5
    );
    let left = cx.debug_bounds("split-left").unwrap();
    click(cx, "panel-0");
    assert!(cx.debug_bounds("split-presets").is_none());
    click(cx, "panel-0");
    click(cx, "dock-Library");
    click(cx, "dock-Export");
    assert_eq!(cx.debug_bounds("split-left").unwrap(), left);
}

#[gpui::test]
fn rejected_preset_names_remain_editable_and_do_not_replace_the_saved_name(
    cx: &mut TestAppContext,
) {
    let (view, cx) = app(cx);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let (tx, _rx) = async_channel::unbounded();
    cx.update(|_, cx| view.update(cx, |s, _| s.tx = tx));
    click(cx, "dock-Export");
    click(cx, "new-preset");
    let field = cx.update(|_, cx| view.read(cx).preset_name.clone());
    let value = |cx: &mut VisualTestContext| cx.update(|_, cx| field.read(cx).value().to_string());
    let saved = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let s = view.read(cx);
            s.presets
                .find(s.edits.preset.as_deref().unwrap())
                .unwrap()
                .preset
                .name
        })
    };
    click(cx, "preset-name");
    cx.simulate_keystrokes("ctrl-a m a n g a enter");
    cx.run_until_parked();
    assert_eq!(value(cx), "manga");
    assert_eq!(saved(cx), "My preset");
    cx.simulate_keystrokes("ctrl-a backspace enter");
    cx.run_until_parked();
    assert_eq!(value(cx), "");
    assert_eq!(saved(cx), "My preset");
    cx.simulate_input(&"w".repeat(41));
    assert_eq!(value(cx), "w".repeat(40));
    cx.simulate_keystrokes("ctrl-a");
    cx.update(|window, cx| {
        field.update(cx, |input, cx| {
            input.replace_all(format!("{}😀x", "a".repeat(38)), window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(value(cx), format!("{}😀", "a".repeat(38)));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    assert_eq!(
        value(cx),
        "w".repeat(40),
        "undo must restore the text before a long insertion"
    );
    cx.simulate_keystrokes("ctrl-a p a g e");
    cx.update(|window, cx| {
        field.update(cx, |input, cx| {
            use gpui::EntityInputHandler;
            input.replace_text_in_range(Some(1..3), &"o".repeat(44), window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(value(cx), format!("p{}e", "o".repeat(38)));
    cx.simulate_keystrokes("end enter");
    cx.run_until_parked();
    click(cx, "export-range");
    advance_frame(cx, 20);
    assert!(cx.update(|window, cx| {
        use gpui::Focusable;
        view.read(cx)
            .export_range
            .focus_handle(cx)
            .is_focused(window)
    }));
    assert_eq!(
        cx.update(|_, cx| field.read(cx).scroll_offset().x),
        px(0.),
        "an unfocused name should show its beginning"
    );
    click(cx, "preset-name");
    cx.simulate_keystrokes("ctrl-a p a p e r enter");
    cx.run_until_parked();
    assert_eq!(value(cx), "paper");
    assert_eq!(saved(cx), "paper");
}

#[gpui::test]
fn preset_management_and_confirmation(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let window = cx.windows()[0];
    cx.simulate_window_resize(window, gpui::size(px(1440.), px(1100.)));
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| view.update(cx, |s, _| s.tx = tx));
    click(cx, "dock-Export");
    click(cx, "new-preset");
    let id = cx.update(|_, cx| view.read(cx).edits.preset.clone().unwrap());
    click(cx, "preset-name");
    cx.simulate_keystrokes("ctrl-a b o o k enter");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| view.read(cx).presets.find(&id).unwrap().preset.name),
        "book"
    );
    click(cx, "preset-manhwa");
    click(cx, "preset-cancel");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).edits.preset.clone()),
        Some(id.clone())
    );
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.edits.conversion.contrast = 81;
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "preset-save");
    click(cx, "preset-confirm");
    assert_eq!(
        cx.update(|_, cx| view
            .read(cx)
            .presets
            .find(&id)
            .unwrap()
            .preset
            .settings
            .contrast),
        81
    );
    click(cx, "preset-trash");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.update(|_, cx| view.read(cx).presets.find(&id).is_some()));
    click(cx, "preset-trash");
    click(cx, "preset-confirm");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert!(s.presets.find(&id).is_none());
        assert!(s.edits.preset.is_none());
        assert_eq!(s.edits.conversion.contrast, 81);
    });
    click(cx, "preset-manhwa");
    click(cx, "preset-confirm");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).edits.preset.clone()),
        Some("manhwa".into())
    );
    assert_eq!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|(job, _)| match job {
                super::Command::SavePresets { confirmation, .. } => Some(confirmation),
                _ => None,
            })
            .collect::<Vec<_>>(),
        [
            None,
            None,
            Some("Preset saved.".into()),
            Some("Preset deleted.".into())
        ]
    );
}

#[gpui::test]
fn replanning_a_spread_keeps_the_source_under_the_reader(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    advance_frame(cx, 250);
    toggle_group(cx, "edit-Spreads and zoom");
    click(cx, "thumb-4");
    advance_frame(cx, 200);
    // The second half of the spread should become the whole image.
    click(cx, "conversion-Fit");
    advance_frame(cx, 125);
    assert!(cx.debug_bounds("render-veil-4").is_some());
    assert!(cx.debug_bounds("source-art-3").is_some());
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.page), 3);
    advance_frame(cx, 125);
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.page), 2);
    assert!(cx.debug_bounds("source-art-3").is_some());
    click(cx, "thumb-4");
    advance_frame(cx, 200);
    // The page after it should move down as the book gains a page.
    click(cx, "conversion-Split");
    advance_frame(cx, 250);
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.page), 4);
    assert!(cx.debug_bounds("source-art-5").is_some());
}

#[gpui::test]
fn replanning_retains_the_current_images_until_the_edit_arrives(cx: &mut TestAppContext) {
    use std::sync::Arc;
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    advance_frame(cx, 250);
    let original = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let original = s.preview.clone().unwrap();
            s.edits.conversion.contrast = 78;
            s.save_conversion();
            assert!(
                s.preview
                    .as_ref()
                    .is_some_and(|p| Arc::ptr_eq(p, &original))
            );
            s.edits.conversion.contrast = 79;
            s.save_conversion();
            cx.notify();
            original
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("source-art-1").is_some());
    assert!(cx.debug_bounds("render-veil-1").is_some());
    click(cx, "thumb-2");
    advance_frame(cx, 300);
    assert!(cx.debug_bounds("render-veil-2").is_none());
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.ui.page, 1);
        assert_eq!(s.edits.conversion.contrast, 79);
        assert!(s.preview.is_some());
    });
    click(cx, "thumb-1");
    advance_frame(cx, 250);
    cx.update(|_, cx| {
        assert!(!Arc::ptr_eq(
            view.read(cx).preview.as_ref().unwrap(),
            &original
        ))
    });
}

#[gpui::test]
fn split_pages_share_artwork_until_manual_crop(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let window = cx.windows()[0];
    cx.simulate_window_resize(window, gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(160));
    cx.run_until_parked();
    click(cx, "thumb-3");
    let art = cx.debug_bounds("source-art-3").unwrap();
    assert!(art.size.width > art.size.height);
    assert!(cx.debug_bounds("source-mark-3").is_some());
    assert!(cx.debug_bounds("source-mark-4").is_some());
    assert!(cx.debug_bounds("source-art-4").is_none());
    assert!(cx.debug_bounds("preview-crop").is_none());
    click(cx, "thumb-4");
    assert_eq!(cx.debug_bounds("source-art-3").unwrap().size, art.size);
    toggle_group(cx, "edit-Crop");
    click(cx, "crop-manual");
    let piece = cx.debug_bounds("preview-crop").unwrap();
    assert!(piece.size.width < piece.size.height);
    assert!(cx.debug_bounds("source-mark-4").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.page), 3);
}

#[gpui::test]
fn multi_series_selection_survives_panel_switches(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let window = cx.windows()[0];
    cx.simulate_window_resize(window, gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            // No explicit format list permits every supported format.
            s.settings.update_reader_setup(|r| r.formats.clear());
            for name in ["One", "Two"] {
                s.db.series.push(library::DownloadedSeries {
                    id: name.into(),
                    title: name.into(),
                    chapters: vec![
                        library::DownloadedChapter {
                            key: "c1".into(),
                            number: Some(1.),
                            pages: 3,
                            ..Default::default()
                        },
                        library::DownloadedChapter {
                            key: "c2".into(),
                            number: Some(2.),
                            pages: 2,
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                });
            }
            s.exports.add(library::ExportRecord {
                series_id: "One".into(),
                chapter_keys: vec!["c1".into()],
                ..Default::default()
            });
            s.export_only("One".into());
            s.add_series("Two".into());
            s.add_series("Two".into());
            s.plan.grouping = 2;
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "panel-0");
    click(cx, "panel-0");
    reveal(cx, "destination", "CBZ");
    click(cx, "CBZ");
    click(cx, "plan-item-0");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(s.book, "One");
            assert_eq!(s.export_keys.len(), 1);
            assert!(s.export_keys.contains("c2"));
            assert_eq!(
                s.ui.chapter, 0,
                "the preview starts on the first chapter even if already exported"
            );
            let batch = s.export_batch(cx).unwrap();
            assert_eq!(batch.books.len(), 2);
            assert!(
                batch
                    .books
                    .iter()
                    .all(|b| b.settings.output() == library::OutputFormat::Cbz)
            );
            assert_eq!(batch.books[0].chapters.len(), 1);
            assert_eq!(batch.books[1].chapters.len(), 2);
            assert_eq!(batch.grouping, pipeline::Grouping::EveryN(10));
            assert_ne!(s.settings.conversion.output(), library::OutputFormat::Cbz);
        })
    });
    click(cx, "show-chapter-0");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.ui.chapter, 0);
        assert!(!s.export_keys.contains("c1"));
    });
    click(cx, "include-chapter-1");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.ui.chapter, 0);
        assert!(s.export_keys.is_empty());
    });
    click(cx, "export-range");
    cx.simulate_input("2-");
    cx.simulate_keystrokes("enter");
    cx.update(|_, cx| assert!(view.read(cx).export_keys.contains("c2")));
    reveal(cx, "destination", "original-quality");
    click(cx, "original-quality");
    reveal(cx, "destination", "original-pdf");
    click(cx, "original-pdf");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let batch = s.export_batch(cx).unwrap();
            assert!(device_profiles::is_original(&batch.device.id));
            assert_eq!(batch.original, Some(pipeline::OriginalFormat::Pdf));
            assert!(
                batch
                    .books
                    .iter()
                    .all(|book| book.settings.output() == library::OutputFormat::Cbz)
            );
        })
    });
    click(cx, "include-series-1");
    click(cx, "dock-Library");
    click(cx, "dock-Export");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let batch = s.export_batch(cx).unwrap();
            assert_eq!(batch.books.len(), 1);
            assert_eq!(batch.books[0].id, "One");
        })
    });
    click(cx, "remove-series-1");
    click(cx, "remove-series-0");
    cx.update(|_, cx| assert!(view.read(cx).export_book().unwrap().is_sample()));
}

#[gpui::test]
fn conversion_groups_change_the_output_and_survive_a_panel_switch(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let window = cx.windows()[0];
    cx.simulate_window_resize(window, gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.export_only(s.book.clone());
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "conversion-advanced");
    toggle_group(cx, "edit-Layout");
    let card = cx.debug_bounds("conversion-Automatic").unwrap();
    assert!(
        card.size.height >= px(94.),
        "the Layout cards should include the page illustration and a hint"
    );
    assert!(cx.debug_bounds("conversion-Strip tuning").is_some());
    reveal(cx, "edit-panel", "conversion-Left to right");
    click(cx, "conversion-Left to right");
    reveal(cx, "edit-panel", "conversion-Landscape");
    click(cx, "conversion-Landscape");
    cx.update(|_, cx| {
        assert_eq!(
            view.read(cx).edits.conversion.spread,
            converter::process::SpreadMode::Fit
        )
    });
    reveal(cx, "edit-panel", "edit-Layout");
    toggle_group(cx, "edit-Layout");
    toggle_group(cx, "edit-Spreads and zoom");
    click(cx, "conversion-zoom-toggle");
    reveal(cx, "edit-panel", "conversion-Fit width");
    click(cx, "conversion-Fit width");
    reveal(cx, "edit-panel", "conversion-Crop to centre");
    click(cx, "conversion-Crop to centre");
    reveal(cx, "edit-panel", "edit-Spreads and zoom");
    toggle_group(cx, "edit-Spreads and zoom");
    toggle_group(cx, "edit-Look");
    reveal(cx, "edit-panel", "conversion-neutral");
    click(cx, "conversion-neutral");
    reveal(cx, "edit-panel", "conversion-Patterned");
    click(cx, "conversion-Patterned");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            assert!(s.settings.advanced_conversion);
            let batch = s.export_batch(cx).unwrap();
            let c = &batch.books[0].settings;
            assert_eq!(c.direction, converter::xtc::ReadDirection::LeftToRight);
            assert_eq!(c.orientation, library::Orientation::Landscape);
            assert_eq!(c.zoom, converter::process::PageZoom::Width);
            assert_eq!(c.zoom_mode, converter::process::ZoomMode::Crop);
            assert_eq!(c.dither, converter::Dither::Ordered);
            assert_eq!(c.contrast, 50);
        })
    });
}

#[gpui::test]
fn editor_missing_files_keep_the_error_visible_and_zero_the_page_number(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let hidden = dir.path().join("hold");
    let path = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            let path = s.pages[0].parent().unwrap().to_path_buf();
            std::fs::rename(&path, &hidden).unwrap();
            s.export_only(s.book.clone());
            cx.notify();
            path
        })
    });
    cx.run_until_parked();
    advance_frame(cx, 160);
    let message = cx
        .debug_bounds("editor-warning")
        .expect("missing files banner");
    let jump = cx.debug_bounds("page-jump-zero").expect("no current page");
    let rail = cx.debug_bounds("thumbnail-rail").unwrap();
    assert_eq!(message.size.height, px(37.));
    assert!(message.top() > jump.bottom() && message.bottom() < rail.top());
    std::fs::rename(&hidden, &path).unwrap();
    click(cx, "editor-warning");
    advance_frame(cx, 160);
    assert!(cx.debug_bounds("editor-warning").is_none());
    assert!(cx.debug_bounds("page-jump-zero").is_none());
    assert!(cx.update(|_, cx| view.read(cx).preview.is_some()));
    std::fs::rename(&path, &hidden).unwrap();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.settings.device = device_profiles::PHONE_ORIGINAL_ID.into();
            s.reset_preview();
            cx.notify();
        })
    });
    cx.run_until_parked();
    advance_frame(cx, 160);
    assert!(cx.debug_bounds("editor-warning").is_none());
    assert!(cx.debug_bounds("page-jump-zero").is_some());
    assert!(cx.debug_bounds("editor-pages").is_some());
    assert!(cx.debug_bounds("thumb-1").is_none());
}

#[gpui::test]
fn export_overview_traps_focus_and_accepts_a_page_without_leaving_the_editor(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.export_only(s.book.clone());
            cx.notify();
        })
    });
    cx.run_until_parked();
    advance_frame(cx, 220);
    // The two captions reserve 44px each beside Compare. Their text
    // sits 22px outward from its page center while the pages stay put.
    for (pane, page, inset) in [
        ("source-title", "source-art-1", -22.),
        ("reader-title", "result-page-1", 22.),
    ] {
        let x = cx.debug_bounds(pane).expect("comparison title").center().x;
        let content = cx.debug_bounds(page).unwrap();
        assert!((x - content.center().x - px(inset)).abs() <= px(1.));
    }
    click(cx, "preview-overview");
    press_keys(cx, "ctrl-k");
    assert!(cx.debug_bounds("overview-panel").is_some());
    press_keys(cx, "tab tab tab enter");
    assert!(cx.debug_bounds("overview-panel").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.page), 1);
    click(cx, "preview-overview");
    press_keys(cx, "escape");
    assert!(cx.debug_bounds("overview-panel").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Export);
}

#[gpui::test]
fn export_preview_navigation_and_comparison(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.export_only(s.book.clone());
            cx.notify();
        })
    });
    let ready = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(160));
        cx.run_until_parked();
        cx.update(|_, cx| assert!(view.read(cx).preview.is_some()));
    };
    ready(cx);
    click(cx, "preview-next");
    ready(cx);
    cx.update(|_, cx| assert_eq!(view.read(cx).ui.page, 1));
    assert!(cx.debug_bounds("source-art-1").is_some());
    click(cx, "preview-compare");
    ready(cx);
    assert!(cx.debug_bounds("source-art-1").is_none());
    click(cx, "preview-compare");
    ready(cx);
    assert!(cx.debug_bounds("source-art-1").is_some());
    click(cx, "preview-previous");
    ready(cx);
    cx.update(|_, cx| assert_eq!(view.read(cx).ui.page, 0));
    click(cx, "preview-overview");
    click(cx, "thumb-2");
    ready(cx);
    cx.update(|_, cx| assert_eq!(view.read(cx).ui.page, 1));
    click(cx, "preview-zoom-toggle");
    click(cx, "preview-125%");
    assert!(cx.debug_bounds("preview-zoom-current-125%").is_some());
    cx.update(|_, cx| {
        assert_eq!(
            view.read(cx).edits.conversion.zoom,
            converter::process::PageZoom::Fit
        )
    });
    click(cx, "page-jump");
    cx.simulate_keystrokes("ctrl-a 1 enter");
    ready(cx);
    cx.update(|_, cx| assert_eq!(view.read(cx).ui.page, 0));
    click(cx, "dock-Library");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert!(s.preview.is_none());
    });
}

fn small_reader(s: &mut Point, dir: &std::path::Path) {
    sample(s, dir);
    let b = &mut s.db.series[0];
    b.imported = None;
    b.chapters[0].source_id = "s".into();
    b.chapters[0].chapter_id = 48;
    b.chapters[0].quality = Some(library::PageQuality::Save);
    for (key, source, quality) in [
        ("full", "s", library::PageQuality::Full),
        ("local", "import", library::PageQuality::Save),
        ("other", "s", library::PageQuality::Ultra),
    ] {
        b.chapters.push(library::DownloadedChapter {
            key: key.into(),
            pages: 2,
            quality: Some(quality),
            source_id: source.into(),
            ..Default::default()
        });
    }
    open_sample(s);
}

#[gpui::test]
fn reader_quality_dismissal_is_saved_per_series(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            small_reader(s, dir.path());
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "reader-banner-dismiss");
    assert!(cx.debug_bounds("reader-banner-download").is_none());
    assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(|(request,_)| matches!(request, super::Command::Bookmark(_,_,_,_,_,p) if p.hide_small_banner)));
    cx.simulate_keystrokes("escape");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            assert!(s.db.reading_of(&s.book).unwrap().prefs.hide_small_banner);
            open_sample(s);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("reader-banner-dismiss").is_none());
}

#[gpui::test]
fn reader_quality_can_replace_only_the_small_source_chapters(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            small_reader(s, dir.path());
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "reader-banner-download");
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok()).any(|(request, _)| matches!(
            request,
            super::Command::Download {
                replace: true,
                quality: Some(library::PageQuality::Full),
                ..
            }
        ))
    );
    assert!(cx.debug_bounds("reader-banner-dismiss").is_none());
    cx.update(|_, cx| {
        let s = view.read(cx);
        let batch = s.queue.running().unwrap();
        assert_eq!(s.page, Page::Reader);
        assert_eq!(batch.series_id, s.book);
        assert!(batch.replace);
        assert_eq!(batch.quality, Some(library::PageQuality::Full));
        assert_eq!(batch.plan, ["chapter-1", "other"]);
        assert_eq!(batch.requests[0].options[0].chapter_id, 48);
        assert!(!s.db.reading_of(&s.book).unwrap().prefs.hide_small_banner);
    });
}

#[gpui::test]
fn reader_missing_chapter_recovers_and_late_results_do_not_reopen_it(cx: &mut TestAppContext) {
    use super::{Command, Event};
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    let pages = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            sample(s, dir.path());
            let pages = s.pages.clone();
            s.send(Command::Read(s.book.clone(), s.chapter.clone()), "Opening…");
            cx.notify();
            pages
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("reader-opening").is_some());
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Reader);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let (Command::Read(..), first) = rx.try_recv().unwrap() else {
                panic!("missing load")
            };
            s.handle(Event::Pages(first, vec![], vec![0.]), cx);
            cx.notify()
        })
    });
    cx.run_until_parked();
    let label = cx.debug_bounds("reader-retry").unwrap();
    assert!(label.top() >= cx.debug_bounds("reader-chapter-picker").unwrap().bottom());
    assert!(cx.debug_bounds("reader-end-back").is_some());
    cx.update(|_, cx| {
        let s = view.read(cx);
        let progress = s.db.reading_of(&s.book).unwrap();
        assert_eq!(progress.chapter.as_deref(), Some(s.chapter.as_str()));
        assert!(!progress.is_read(&s.chapter));
        assert_eq!((progress.page, progress.scroll), (0, 0.));
    });
    click(cx, "reader-retry");
    assert!(cx.debug_bounds("reader-opening").is_some());
    let (_, retry) = std::iter::from_fn(|| rx.try_recv().ok())
        .find(|(job, _)| matches!(job, Command::Read(..)))
        .expect("missing retry");
    cx.simulate_keystrokes("escape");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let edges = super::service::page_edges(&pages);
            assert!(retry.is_cancelled());
            s.handle(Event::Pages(retry, pages, edges), cx);
            assert_eq!(s.page, Page::Book);
        })
    });
}

#[gpui::test]
fn reader_refreshes_changed_pages_and_handles_removed_chapters(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            sample(s, dir.path());
            open_sample(s);
            cx.notify()
        })
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let mut db = s.db.clone();
            db.series[0].chapters[0].bytes += 42;
            s.handle(super::Event::Library(db), cx);
            assert!(
                std::iter::from_fn(|| rx.try_recv().ok())
                    .any(|(cmd, _)| matches!(cmd, super::Command::Read(..)))
            );
            let mut db = s.db.clone();
            db.series[0].chapters.clear();
            s.handle(super::Event::Library(db), cx);
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "reader-gone-back");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Book);
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn linux_wheel_eases_notches_and_stops_for_precise_input(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            for n in 0..120 {
                s.db.add_saved(&format!("Book {n}"), vec![], &s.settings.conversion, n);
            }
            s.go(Page::Library);
            s.started -= std::time::Duration::from_secs(4);
            s.settings.animations = library::Animations::Clean;
            cx.notify();
        })
    });
    cx.run_until_parked();
    let start = cx.debug_bounds("poster-119").unwrap().top();
    let distance =
        |cx: &mut VisualTestContext| start - cx.debug_bounds("poster-119").unwrap().top();
    let scroll = |cx: &mut VisualTestContext, delta| {
        cx.simulate_event(gpui::ScrollEvent {
            position: gpui::point(px(791.), px(560.)),
            delta,
            ..Default::default()
        });
        cx.run_until_parked();
    };
    let frame = |cx: &mut VisualTestContext, ms| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        cx.update(|w, cx| w.simulate_next_frame(cx));
        cx.run_until_parked();
    };
    let down = gpui::ScrollDelta::Lines(gpui::point(0., -3.));
    scroll(cx, down);
    let jitter = gpui::point(px(793.), px(560.));
    cx.update(|w, cx| w.simulate_mouse_move(jitter, cx));
    frame(cx, 16);
    assert_eq!(cx.update(|w, _| w.mouse_position()), jitter);
    let first = distance(cx);
    assert!(first > px(0.) && first < px(139.), "first frame {first:?}");
    scroll(cx, down);
    frame(cx, 16);
    assert!(distance(cx) > first && distance(cx) < px(279.));
    frame(cx, 200);
    assert_eq!(distance(cx), px(279.));
    scroll(cx, down);
    frame(cx, 16);
    let partial = distance(cx);
    scroll(cx, gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(21.))));
    assert_eq!(distance(cx), partial - px(21.));
    frame(cx, 200);
    assert_eq!(distance(cx), partial - px(21.));
    scroll(cx, down);
    frame(cx, 16);
    let turning = distance(cx);
    scroll(cx, gpui::ScrollDelta::Lines(gpui::point(0., 3.)));
    frame(cx, 16);
    let reversed = distance(cx);
    assert!(reversed < turning);
    cx.simulate_click(gpui::point(px(12.), px(540.)), Default::default());
    frame(cx, 200);
    assert_eq!(distance(cx), reversed);
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn linux_wheel_matches_the_reader_and_preview_without_rescaling_trackpads(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(720.)));
    let test_scroll = |cx: &mut VisualTestContext, id: &'static str, first: f32, both: f32| {
        let position = gpui::point(px(791.), px(560.));
        let origin = cx.debug_bounds(id).unwrap().top();
        let mut scroll = |delta| {
            cx.simulate_event(gpui::ScrollEvent {
                position,
                delta,
                ..Default::default()
            });
            cx.run_until_parked();
            origin - cx.debug_bounds(id).unwrap().top()
        };
        let notch = gpui::ScrollDelta::Lines(gpui::point(0., -3.));
        assert_eq!(scroll(notch), px(first), "{id} single notch");
        assert_eq!(scroll(notch), px(both), "{id} consecutive notches");
        let pixels = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(21.)));
        assert_eq!(scroll(pixels), px(both - 21.), "{id} trackpad");
    };
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            for n in 0..120 {
                s.db.add_saved(&format!("Book {n}"), vec![], &s.settings.conversion, n);
            }
            s.go(Page::Library);
            cx.notify();
        })
    });
    advance_frame(cx, 220);
    test_scroll(cx, "poster-119", 120., 240.);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    advance_frame(cx, 220);
    test_scroll(cx, "result-page-1", 139., 279.);
    cx.simulate_resize(gpui::size(px(1440.), px(1080.)));
    let dir = tempfile::tempdir().unwrap();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.pages = s.pages.iter().cycle().take(30).cloned().collect();
            open_sample(s);
            cx.notify();
        })
    });
    advance_frame(cx, 220);
    test_scroll(cx, "reader-page-1", 157., 315.);
}

#[gpui::test]
fn reader_scrollbar_seeks_in_the_virtual_strip(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.pages = s.pages.iter().cycle().take(60).cloned().collect();
            s.db.series[0].chapters[0].pages = s.pages.len();
            open_sample(s);
            cx.notify()
        })
    });
    cx.run_until_parked();
    let size = cx.update(|w, _| w.viewport_size());
    assert_eq!(
        cx.debug_bounds("reader-stage").unwrap().size.width,
        size.width - px(12.)
    );
    assert!(cx.update(|_, cx| view.read(cx).index) < 5);
    cx.simulate_click(
        gpui::point(size.width - px(6.), size.height * 0.72),
        Default::default(),
    );
    cx.run_until_parked();
    assert!(cx.update(|_, cx| view.read(cx).index) > 30);
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    assert!(cx.update(|_, cx| view.read(cx).index) < 5);
}

#[gpui::test]
fn reader_controls_match_the_reference_dimensions(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            open_sample(s);
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "reader-chapter-picker");
    let row = cx.debug_bounds("reader-chapter-0").unwrap();
    assert_eq!(row.size.width, px(206.));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    click(cx, "reader-view-button");
    let segment = cx.debug_bounds("reader-bars-auto").unwrap();
    assert_eq!(segment.size.height, px(29.));
    assert!((segment.size.width - px(215.5)).abs() <= px(1.));
    let toggle = cx.debug_bounds("reader-zoom-toggle").unwrap();
    assert_eq!(toggle.size.width, px(32.));
    assert_eq!(toggle.size.height, px(29.));
    click(cx, "reader-zoom-toggle");
    let fit = cx.debug_bounds("reader-zoom-100").unwrap();
    assert_eq!(fit.size.width, px(286.));
    assert_eq!(fit.size.height, px(35.));
    assert!((fit.top() - px(142.)).abs() <= px(1.));
    click(cx, "reader-zoom-150");
    click(cx, "reader-settings-close");
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    let back = cx.debug_bounds("reader-end-back").unwrap();
    assert_eq!(back.size.height, px(38.));
    assert!(
        (back.bottom() - cx.update(|w, _| w.viewport_size().height) + px(112.)).abs() <= px(1.)
    );
}

#[gpui::test]
fn reader_escape_exits_only_fullscreen_requested_by_the_reader(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|window, cx| {
        window.toggle_fullscreen();
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            open_sample(s);
            cx.notify()
        })
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert_eq!(view.read(cx).page, Page::Book);
        assert!(window.is_fullscreen());
        window.toggle_fullscreen();
        view.update(cx, |s, cx| {
            open_sample(s);
            cx.notify()
        })
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("f11");
    cx.run_until_parked();
    assert!(cx.update(|w, _| w.is_fullscreen()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!cx.update(|w, _| w.is_fullscreen()));
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Reader);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Book);
}

fn reader_with_chapters(s: &mut Point, dir: &std::path::Path, count: usize) {
    sample(s, dir);
    let chapters = &mut s.db.series[0].chapters;
    for n in 2..=count {
        chapters.push(library::DownloadedChapter {
            key: format!("chapter-{n}"),
            name: format!("Chapter {n}"),
            number: Some(n as f64),
            ..chapters[0].clone()
        });
    }
    open_sample(s);
}

#[gpui::test]
fn reader_choosing_a_chapter_at_the_top_starts_at_zero_until_scroll(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    let pages = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            reader_with_chapters(s, dir.path(), 4);
            cx.notify();
            s.pages.clone()
        })
    });
    cx.run_until_parked();
    click(cx, "reader-chapter-picker");
    click(cx, "reader-chapter-2");
    let request = std::iter::from_fn(|| rx.try_recv().ok())
        .find_map(|(job, request)| {
            matches!(job,super::Command::Read(_,k) if k=="chapter-3").then_some(request)
        })
        .unwrap();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(super::Event::Pages(request, pages, vec![0., 1.5, 3.]), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let s = view.read(cx);
        let p = s.db.reading_of(&s.book).unwrap();
        assert_eq!(p.chapter.as_deref(), Some("chapter-3"));
        assert_eq!((p.page, p.scroll), (0, 0.));
    });
    press_keys(cx, "pagedown");
    advance_frame(cx, 300);
    assert!(cx.update(|_, cx| {
        let s = view.read(cx);
        s.db.reading_of(&s.book).unwrap().scroll > 0.
    }));
}

#[gpui::test]
fn reader_wrapped_end_card_keeps_navigation_above_the_caption(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            reader_with_chapters(s, dir.path(), 4);
            let book = &mut s.db.series[0];
            book.chapters[2].number = None;
            book.chapters[2].name = "Red Fields and the Story of the Forgotten Mountain".into();
            s.chapter = book.chapters[3].key.clone();
            let pages = std::mem::take(&mut s.pages);
            s.show_pages(pages, vec![0., 1.5, 3.]);
            cx.notify();
        })
    });
    cx.run_until_parked();
    press_keys(cx, "end");
    advance_frame(cx, 50);
    let prev = cx.debug_bounds("reader-prev-chapter").unwrap();
    let back = cx.debug_bounds("reader-end-back").unwrap();
    let screen = cx.update(|window, _| window.viewport_size());
    assert!(
        (back.top() - prev.bottom() - px(22.)).abs() <= px(1.),
        "{prev:?} {back:?}"
    );
    assert!(
        (back.bottom() - screen.height + px(112.)).abs() <= px(1.),
        "{back:?}"
    );
    cx.simulate_event(gpui::ScrollEvent {
        position: back.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(180.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("reader-end-back")
            .is_none_or(|b| b.top() >= back.top() + px(179.)),
        "scroll stalled over the card"
    );
}

#[gpui::test]
fn reader_chapter_menu_fits_named_extras_and_stays_in_the_viewport(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            reader_with_chapters(s, dir.path(), 4);
            let ch = &mut s.db.series[0].chapters[2];
            ch.number = None;
            ch.name = "Red Fields and the Story of the Forgotten Mountain".into();
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "reader-chapter-picker");
    let named = cx.debug_bounds("reader-chapter-2").unwrap();
    assert!(
        named.size.width > px(315.),
        "Clipped named extra at {named:?}"
    );
    press_keys(cx, "escape");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.db.series[0].chapters[2].name = "Very long\nsubtitle ".repeat(100);
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "reader-chapter-picker");
    let longest = cx.debug_bounds("reader-chapter-2").unwrap();
    let window = cx.update(|w, _| w.viewport_size());
    assert!(longest.size.width > named.size.width);
    assert!(longest.left() >= px(6.) && longest.right() <= window.width - px(6.));
}

#[gpui::test]
fn reader_header_and_chapter_menu_are_keyboard_accessible(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            reader_with_chapters(s, dir.path(), 4);
            cx.notify()
        })
    });
    cx.run_until_parked();
    press_keys(cx, "tab tab tab space");
    let first = cx.debug_bounds("reader-chapter-0").expect("chapter menu");
    let last = cx.debug_bounds("reader-chapter-3").unwrap();
    assert_eq!(last.top() - first.top(), px(3. * 37.));
    press_keys(cx, "tab tab enter");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).chapter.clone()),
        "chapter-2"
    );
    assert!(cx.debug_bounds("reader-chapter-0").is_none());
    press_keys(cx, "tab tab enter");
    assert!(cx.debug_bounds("reader-settings-close").is_some());
    press_keys(cx, "escape");
    assert!(cx.debug_bounds("reader-stage").is_some());
}

#[gpui::test]
fn reader_remembers_explicit_fit_without_pinning_untouched_zoom(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            sample(s, dir.path());
            open_sample(s);
            cx.notify()
        })
    });
    cx.run_until_parked();
    let saved = || {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|(job, _)| {
                if let super::Command::Bookmark(_, _, _, _, _, prefs) = job {
                    Some(prefs.zoom)
                } else {
                    None
                }
            })
            .last()
    };
    assert_eq!(saved(), Some(None));
    click(cx, "reader-view-button");
    click(cx, "reader-zoom-box");
    click(cx, "reader-zoom-toggle");
    assert!(cx.debug_bounds("reader-zoom-150").is_some());
    press_keys(cx, "escape");
    assert!(cx.debug_bounds("reader-zoom-150").is_none());
    assert!(cx.debug_bounds("reader-settings-close").is_some());
    press_keys(cx, "escape");
    assert!(cx.debug_bounds("reader-stage").is_some());
    press_keys(cx, "pagedown");
    cx.update(|_, cx| view.update(cx, |s, _| s.flush_reader()));
    assert_eq!(
        saved(),
        Some(None),
        "dismissing the zoom field must not pin a value"
    );
    press_keys(cx, "0");
    advance_frame(cx, 300);
    assert_eq!(saved(), Some(Some(100)), "explicit reset is a preference");
}

#[gpui::test]
fn reader_click_and_keyboard(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            open_sample(s);
            cx.notify()
        })
    });
    cx.run_until_parked();
    let size = cx.update(|w, _| w.viewport_size());
    cx.simulate_click(
        gpui::point(size.width * 0.9, size.height * 0.5),
        Default::default(),
    );
    assert!(cx.update(|_, cx| view.read(cx).ui.hidden));
    cx.simulate_keystrokes("pagedown");
    assert!(cx.update(|_, cx| !view.read(cx).ui.hidden));
    cx.simulate_keystrokes("end");
    assert_eq!(cx.update(|_, cx| view.read(cx).index), 1);
    cx.simulate_keystrokes("home");
    click(cx, "reader-chapter-picker");
    assert!(cx.update(|_, cx| view.read(cx).ui.reader_chapters));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Reader);
        assert!(!s.ui.hidden);
        assert!(!s.ui.reader_chapters);
    });
    click(cx, "reader-view-button");
    click(cx, "reader-bars-always");
    click(cx, "reader-zoom-toggle");
    click(cx, "reader-zoom-150");
    click(cx, "reader-settings-close");
    assert!(cx.update(|_, cx| view.read(cx).settings.reader_bars_always));
    cx.simulate_keystrokes("escape");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Book);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(s.db.reading_of(&s.book).unwrap().prefs.zoom, Some(150));
            s.go(Page::Library);
            open_sample(s);
            cx.notify();
        })
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("pagedown escape");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Library);
        assert!(s.db.reading_of(&s.book).unwrap().scroll > 0.);
    });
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
        for step in [
            SetupStep::Engine,
            SetupStep::Sources,
            SetupStep::Reader,
            SetupStep::Done,
        ] {
            cx.update(|cx| {
                view.update(cx, |s, cx| {
                    setup_fixture(s, step);
                    if step == SetupStep::Done {
                        s.go(Page::Library);
                    }
                    cx.notify()
                })
            });
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            let image = cx.capture_screenshot(window.into())?;
            image.save(output.path().join(format!("{width}-Setup-{step:?}.png")))?;
        }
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
                    if page == Page::Settings {
                        add_readers(s);
                    }
                    if page == Page::Reader {
                        open_sample(s)
                    } else {
                        s.go(page)
                    }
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
            if page == Page::Tasks {
                // White pixel-font heading on the solid page background.
                // Its edges must not acquire RGB fringes on Linux.
                let mut lit = 0;
                for y in 28..64 {
                    for x in 36..126 {
                        let [r, g, b, _] = image.get_pixel(x, y).0;
                        if r.max(g).max(b) > 80 {
                            lit += 1;
                            assert!(
                                r.max(g).max(b) - r.min(g).min(b) <= 12,
                                "colour fringe on heading at {x},{y}: {r},{g},{b}"
                            );
                        }
                    }
                }
                assert!(lit > 100, "missing Tasks title");
            }
            image.save(output.path().join(format!("{width}-{page:?}.png")))?;
            if page == Page::Chapters {
                cx.update(|cx| {
                    view.update(cx, |s, cx| {
                        online_series(s, cx);
                        export_in_progress(s, cx);
                    })
                });
                for _ in 0..2 {
                    cx.run_until_parked();
                    cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                }
                cx.capture_screenshot(window.into())?
                    .save(output.path().join(format!("{width}-Selection.png")))?;
                cx.update(|cx| {
                    view.update(cx, |s, cx| {
                        s.handle(super::Event::Finished(Ok(String::new())), cx);
                    })
                });
            }
            if page == Page::Library {
                let _rx = cx.update(|cx| view.update(cx, scan_fixture));
                for _ in 0..2 {
                    cx.run_until_parked();
                    cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                }
                cx.capture_screenshot(window.into())?
                    .save(output.path().join(format!("{width}-Import.png")))?;
                cx.update(|cx| view.update(cx, |s, _| s.close_import()));
            }
            if page == Page::Search {
                cx.simulate_window_scale_factor_change(window.into(), 1.5);
                for _ in 0..2 {
                    cx.run_until_parked();
                    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                }
                let scaled = cx.capture_screenshot(window.into())?;
                assert_eq!(scaled.dimensions(), (width * 3 / 2, 1350));
                scaled.save(output.path().join(format!("{width}-Search-150.png")))?;
                cx.simulate_window_scale_factor_change(window.into(), 1.);
                cx.update(|cx| {
                    view.update(cx, |s, cx| {
                        search_fixture(s, cx);
                        s.finder.results.extend_from_within(..);
                        s.finder.reorder();
                        cx.notify();
                    })
                });
                for _ in 0..2 {
                    cx.run_until_parked();
                    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                }
                let image = cx.capture_screenshot(window.into())?;
                image.save(output.path().join(format!("{width}-Results.png")))?;
                let gutter = (width - 12..width)
                    .filter(|x| image.get_pixel(*x, 64) != image.get_pixel(0, 64))
                    .collect::<Vec<_>>();
                assert_eq!(
                    gutter,
                    (width - 8..width - 4).collect::<Vec<_>>(),
                    "12-pixel gutter with a 4-pixel thumb"
                );
                cx.update(|cx| {
                    view.update(cx, |s, cx| {
                        s.update_search(
                            0,
                            super::catalog_search::Update::Results(vec![], 2, 2, vec![]),
                            cx,
                        )
                    })
                });
                for _ in 0..2 {
                    cx.run_until_parked();
                    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                }
                cx.capture_screenshot(window.into())?
                    .save(output.path().join(format!("{width}-Nothing.png")))?;
            }
        }
    }
    println!("Captures in {}", output.keep().display());
    Ok(())
}

#[gpui::test]
fn source_removal_requires_confirmation(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.installed = true;
            s.handle(
                super::Event::SourceList(vec![sources::InstalledSource {
                    source: catalog::Source {
                        id: "mock".into(),
                        name: "Example".into(),
                        lang: "en".into(),
                        is_nsfw: false,
                    },
                    extension: catalog::Extension {
                        name: "Example".into(),
                        pkg_name: "example.pkg".into(),
                        lang: "en".into(),
                        is_installed: true,
                        is_nsfw: false,
                        has_update: false,
                    },
                    default: None,
                }]),
                cx,
            );
            s.go(Page::Sources);
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "remove-source-0");
    click(cx, "keep-source");
    assert!(rx.is_empty());
    click(cx, "remove-source-0");
    click(cx, "confirm-remove-source");
    assert!(
        matches!(rx.try_recv().unwrap().0,super::Command::Extensions(super::service::SourceAction::Remove(pkg)) if pkg=="example.pkg")
    );
}
#[gpui::test]
fn library_keeps_departing_cards_during_a_filter_change(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.db.add_saved("Later", vec![], &s.settings.conversion, 5);
            s.go(Page::Library);
            s.started -= std::time::Duration::from_secs(4);
            s.settings.animations = library::Animations::Clean;
            cx.notify();
        })
    });
    cx.run_until_parked();
    let old = cx.debug_bounds("poster-0").unwrap();
    click(cx, "shelf-3");
    let departing = cx
        .debug_bounds("poster-0")
        .expect("the previous book should fade in place");
    assert!((departing.center().x - old.center().x).abs() <= px(1.));
    cx.simulate_click(departing.center(), Default::default());
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Library);
    click(cx, "shelf-0");
    assert!(cx.debug_bounds("poster-0").is_some());
}
#[gpui::test]
fn library_with_only_the_export_sample_shows_the_empty_shelf(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.db.add_saved(library::SAMPLE_TITLE, vec![], &s.settings.conversion, 9);
            s.go(Page::Library);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("library-filter").is_none());
    assert!(cx.debug_bounds("library-sort").is_none());
}
#[gpui::test]
fn imported_books_have_direct_editing_and_single_chapter_deletion(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let id = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, temp.path());
            s.tx = tx;
            cx.notify();
            s.book.clone()
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("chapter-filter").is_none());
    assert!(cx.debug_bounds("import-pages").is_some());
    let field = cx.debug_bounds("imported-name-0").expect("name editor");
    assert!((field.top() - px(445.)).abs() <= px(2.));
    assert_eq!(field.left(), px(137.));
    assert_eq!(
        cx.debug_bounds("imported-number-0").unwrap().size.width,
        px(64.)
    );
    click(cx, "imported-delete-0");
    click(cx, "keep-picked");
    assert!(rx.is_empty());
    click(cx, "imported-delete-0");
    click(cx, "confirm-delete-picked");
    let (super::Command::DeleteChapters(series, keys), _) = rx.try_recv().unwrap() else {
        panic!("expected one deletion")
    };
    assert_eq!(series, id);
    assert_eq!(keys, vec!["chapter-1"]);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let mut db = s.db.clone();
            db.remove_chapter(&id, "chapter-1");
            s.handle(super::Event::Library(db), cx);
            cx.notify()
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("imported-empty").is_some());
    assert!(cx.debug_bounds("import-pages").is_some());
    assert!(cx.debug_bounds("export-chapters").is_none());
}
#[gpui::test]
fn imported_book_edits_are_pinned_to_chapter_keys(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    // The test platform starts inactive. Activate only this virtual window
    // so GPUI delivers the focus and blur events between the two inputs.
    cx.update(|window, _| window.activate_window());
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, temp.path());
            s.tx = tx;
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "imported-name-0");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("  First Ride  ");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    click(cx, "imported-number-0");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("2,5");
    click(cx, "imported-name-0");
    assert_eq!(rx.len(), 2, "Enter and blur must commit each edit once");
    cx.update(|_, cx| {
        let s = view.read(cx);
        let ch = s.db.find(&s.book).unwrap().chapter("chapter-1").unwrap();
        assert_eq!(ch.name, "First Ride");
        assert_eq!(ch.number, Some(2.5));
    });
    click(cx, "export-chapters");
    cx.update(|_, cx| assert_eq!(view.read(cx).page, Page::Export));
}
#[gpui::test]
fn imported_details_can_be_opened_from_the_keyboard(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |s, cx| {
            sample(s, temp.path());
            cx.notify();
        });
    });
    cx.run_until_parked();
    // Back, In your library, Edit details.
    press_keys(cx, "tab tab tab enter");
    assert!(cx.debug_bounds("detail-title").is_some());
    assert!(cx.debug_bounds("edit-details").is_none());
}

#[gpui::test]
fn imported_details_discard_a_draft_and_validate_the_title(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |s, cx| {
            sample(s, temp.path());
            s.tx = tx;
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "edit-details");
    assert!(cx.debug_bounds("series-cover").is_none());
    assert!(cx.debug_bounds("detail-first-page").is_some());
    click(cx, "detail-title");
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.run_until_parked();
    click(cx, "save-details");
    assert!(cx.debug_bounds("cancel-details").is_some());
    assert!(rx.is_empty());
    click(cx, "cancel-details");
    assert!(rx.is_empty());
    assert_eq!(
        cx.update(|_, cx| view.read(cx).db.series[0].title.clone()),
        "Example book"
    );
    click(cx, "edit-details");
    click(cx, "detail-status");
    click(cx, "status-Completed");
    click(cx, "genre-input");
    cx.simulate_input("Drama");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("genre-Drama").is_some());
    cx.simulate_input("drama");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("genre-drama").is_none());
    cx.simulate_input("Comedy");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    click(cx, "genre-Drama");
    assert!(cx.debug_bounds("genre-Drama").is_none());
    assert!(cx.debug_bounds("genre-Comedy").is_some());
    click(cx, "detail-description");
    cx.simulate_input("A garden");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("in winter");
    click(cx, "save-details");
    let (super::Command::EditDetails(id, data, cover), _) = rx.try_recv().unwrap() else {
        panic!("save book")
    };
    assert!(cover.is_none() && rx.is_empty());
    assert_eq!(data.status, "Completed");
    assert_eq!(data.genres, ["Comedy"]);
    assert_eq!(data.description, "A garden\nin winter");
    assert_eq!(data.title, "Example book");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(super::Event::DetailsSaved(id), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("edit-details").is_some());
}
#[gpui::test]
fn legacy_library_waits_for_the_engine_then_requests_missing_information(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.db.add_saved(
                "Sky Garden",
                vec![library::SavedSource {
                    manga_id: 100,
                    source_id: "1".into(),
                    ..Default::default()
                }],
                &s.settings.conversion,
                3,
            );
            s.handle(super::Event::Installed(true), cx);
            s.go(Page::Library);
            assert!(rx.is_empty());
            s.handle(super::Event::Boot(super::BootState::Ready), cx);
            cx.notify()
        })
    });
    cx.run_until_parked();
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|(command, _)| matches!(command, super::Command::RefreshLibrary(None)))
    );
}
#[gpui::test]
fn dock_export_opens_sample_until_an_explicit_choice_and_reconciles_deletions(
    cx: &mut TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let id = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, temp.path());
            let id = s.book.clone();
            s.go(Page::Library);
            cx.notify();
            id
        })
    });
    cx.run_until_parked();
    click(cx, "dock-Export");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            assert!(s.export_book().unwrap().is_sample());
            assert!(s.export_batch(cx).is_none());
            s.go(Page::Library);
            s.export_only(id.clone());
            assert_eq!(s.export_book().unwrap().id, id);
            assert_eq!(s.export_keys.len(), 1);
            let mut updated = s.db.clone();
            updated.series[0].chapters.insert(
                0,
                library::DownloadedChapter {
                    key: "new".into(),
                    name: "Prologue".into(),
                    number: Some(0.),
                    pages: 1,
                    ..Default::default()
                },
            );
            s.handle(super::Event::Library(updated.clone()), cx);
            assert_eq!(s.ui.chapter, 1, "keep the chapter being previewed");
            assert_eq!(s.export_keys.len(), 2, "include the new download");
            updated.series[0].chapters.clear();
            s.handle(super::Event::Library(updated), cx);
            assert!(s.export_book().unwrap().is_sample());
            assert!(s.export_batch(cx).is_none());
        })
    });
}

#[gpui::test]
fn export_picker_opens_the_focused_book_with_the_keyboard(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let book = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            let id = s.book.clone();
            s.go(Page::Export);
            cx.notify();
            id
        })
    });
    cx.run_until_parked();
    click(cx, "add-series");
    assert!(cx.debug_bounds("available-0").is_some());
    press_keys(cx, "tab tab enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("modal-panel").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).book.clone()), book);
}

#[gpui::test]
fn export_checkboxes_and_chapter_buttons_have_distinct_tab_stops(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    advance_frame(cx, 180);
    let selected = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).export_keys.len());
    assert_eq!(selected(cx), 1);
    click(cx, "export-range");
    press_keys(cx, "shift-tab space");
    cx.run_until_parked();
    assert_eq!(selected(cx), 0, "Every chapter");
    press_keys(cx, "tab tab tab space");
    cx.run_until_parked();
    assert_eq!(selected(cx), 1, "Include the first chapter");
    press_keys(cx, "tab enter");
    cx.run_until_parked();
    assert_eq!(selected(cx), 1, "Opening a chapter must not exclude it");
    assert!(cx.debug_bounds("destination").is_some());
    press_keys(cx, "tab enter");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("destination").is_none(),
        "Send to collapsed"
    );
}

#[gpui::test]
fn add_export_series_uses_a_modal_without_leaving_the_editor(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    let book = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, temp.path());
            let book = s.book.clone();
            s.db.series.push(library::DownloadedSeries {
                id: "saved-only".into(),
                ..Default::default()
            });
            s.go(Page::Export);
            cx.notify();
            book
        })
    });
    cx.run_until_parked();
    click(cx, "add-series");
    let panel = cx.debug_bounds("modal-panel").expect("opens over export");
    assert_eq!(panel.size.width, px(460.));
    assert!(cx.debug_bounds("plan-item-0").is_some());
    assert!(cx.debug_bounds("available-1").is_none());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("modal-panel").is_none());
    click(cx, "add-series");
    click(cx, "dock-Library");
    assert!(cx.debug_bounds("modal-panel").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Export);
    click(cx, "add-series");
    click(cx, "available-0");
    assert!(cx.debug_bounds("modal-panel").is_none());
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Export);
        assert_eq!(s.book, book);
    });
    click(cx, "add-series");
    assert!(cx.debug_bounds("available-0").is_none());
    assert!(cx.debug_bounds("no-available-series").is_some());
    click(cx, "done-adding");
    assert!(cx.debug_bounds("modal-panel").is_none());
    click(cx, "remove-series-0");
    click(cx, "add-series");
    assert!(cx.debug_bounds("available-0").is_some());
    click(cx, "close-adding");
    assert!(cx.debug_bounds("modal-panel").is_none());
}

#[gpui::test]
fn export_range_feedback_keeps_the_last_chapter_in_view(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.db.series[0]
                .chapters
                .extend((2..=4).map(|i| library::DownloadedChapter {
                    key: format!("chapter-{i}"),
                    name: format!("Chapter {i}"),
                    number: Some(i as f64),
                    pages: 1,
                    ..Default::default()
                }));
            s.export_only(s.book.clone());
            cx.notify();
        })
    });
    cx.run_until_parked();
    let position = cx.debug_bounds("show-chapter-0").unwrap().center();
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-200.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let before = cx.debug_bounds("show-chapter-3").unwrap();
    click(cx, "export-range");
    cx.simulate_input("abc");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("chapter-range-error").is_some());
    assert_eq!(cx.debug_bounds("show-chapter-3").unwrap(), before);
    cx.simulate_keystrokes("ctrl-a 1 enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("chapter-range-error").is_none());
    assert_eq!(cx.debug_bounds("show-chapter-3").unwrap(), before);
}

#[gpui::test]
fn export_range_errors_stay_inline_and_do_not_replace_the_selection(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.export_only(s.book.clone());
            cx.notify();
        })
    });
    cx.run_until_parked();
    let before = cx.debug_bounds("export-range").unwrap();
    let chapter = cx.debug_bounds("show-chapter-0").unwrap();
    click(cx, "export-range");
    cx.simulate_input("4-1");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| view.read(cx).export_range.read(cx).value().to_string()),
        "4-1"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("chapter-range-error").is_some());
    assert_eq!(
        cx.debug_bounds("export-range").unwrap(),
        before,
        "one line of feedback fits without a scrollbar"
    );
    let after = cx.debug_bounds("show-chapter-0").unwrap();
    assert_eq!(after.size.width, chapter.size.width);
    assert_eq!(after.top() - chapter.top(), px(25.));
    assert_eq!(cx.update(|_, cx| view.read(cx).export_keys.len()), 1);
    cx.simulate_input("9");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("chapter-range-error").is_some(),
        "the last submission stays visible while editing"
    );
    assert!(cx.debug_bounds("export-range-hint").is_none());
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.run_until_parked();
    assert!(cx.debug_bounds("export-range-hint").is_some());
    cx.simulate_input("4-8");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("chapter-range-error").is_some());
    assert_eq!(cx.update(|_, cx| view.read(cx).export_keys.len()), 1);
    click(cx, "select-all-chapters");
    assert!(cx.debug_bounds("chapter-range-error").is_none());
    assert!(cx.debug_bounds("export-disabled").is_some());
    click(cx, "select-all-chapters");
    assert!(cx.debug_bounds("export-start").is_some());
}

#[gpui::test]
fn export_footer_matches_the_editor_and_validates_group_size_before_sending(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            sample(s, dir.path());
            s.export_only(s.book.clone());
            cx.notify();
        })
    });
    cx.run_until_parked();
    let footer = cx.debug_bounds("export-footer").unwrap();
    assert_eq!(footer.top(), px(636.));
    assert_eq!(footer.bottom(), px(820.));
    let button = cx.debug_bounds("export-start").unwrap();
    assert_eq!(button.size.height, px(44.));
    assert_eq!(button.size.width, px(321.));
    cx.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.plan.grouping = 2;
            s.every_n.update(cx, |i, cx| i.set_value("0", w, cx));
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "export-disabled");
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .all(|(cmd, _)| !matches!(cmd, super::Command::Export(..)))
    );
    cx.update(|w, cx| {
        view.read(cx)
            .every_n
            .clone()
            .update(cx, |i, cx| i.set_value("2", w, cx))
    });
    cx.run_until_parked();
    click(cx, "export-start");
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|(cmd, _)| matches!(cmd, super::Command::Export(..)))
    );
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Export);
    assert!(cx.debug_bounds("export-disabled").is_some());
}

#[gpui::test]
fn send_panel_uses_reader_formats_and_changes_method_when_needed(cx: &mut TestAppContext) {
    use library::ExportMethod::{Usb, WiFi};
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(1050.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.settings.custom_devices = vec![device_profiles::x4_pro(), device_profiles::x4()];
            s.settings.device = device_profiles::x4_pro().id;
            s.settings.update_reader_setup(|r| r.wifi = true);
            s.settings.reader_setups.insert(
                device_profiles::x4().id,
                library::ReaderSetup {
                    usb: false,
                    wifi: true,
                    formats: vec!["epub".into()],
                    ..Default::default()
                },
            );
            s.export_only(s.book.clone());
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("XTCH").is_some());
    assert!(cx.debug_bounds("CBZ").is_none());
    click(cx, "On my reader");
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.destination), Some(Usb));
    click(cx, "send-device-1");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.ui.destination, Some(WiFi));
        assert_eq!(s.edits.conversion.output(), library::OutputFormat::Epub);
    });
    assert!(cx.debug_bounds("XTC").is_none());
    assert!(cx.debug_bounds("EPUB").is_some());
    click(cx, "Folder on this computer");
    reveal(cx, "destination", "group-2");
    click(cx, "group-2");
    reveal(cx, "destination", "group-size");
    click(cx, "group-size");
    cx.simulate_keystrokes("ctrl-a 0");
    cx.run_until_parked();
    assert!(cx.debug_bounds("invalid-group").is_some());
    assert!(cx.debug_bounds("export-disabled").is_some());
    cx.simulate_keystrokes("ctrl-a 2");
    cx.run_until_parked();
    assert!(cx.debug_bounds("invalid-group").is_none());
    assert!(cx.debug_bounds("export-start").is_some());
}

#[gpui::test]
fn send_panel_has_a_usb_menu_and_tests_the_entered_wifi_address(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(1220.)));
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.settings.update_reader_setup(|r| r.wifi = true);
            s.go(Page::Export);
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "On my reader");
    click(cx, "choose-reader-drive");
    assert!(cx.debug_bounds("browse-reader-folder").is_some());
    assert!(cx.update(|_, cx| view.read(cx).dialogs.active()));
    press_keys(cx, "tab");
    let browse = cx.update(|w, cx| w.focused(cx).unwrap());
    press_keys(cx, "tab");
    assert_eq!(
        cx.update(|w, cx| w.focused(cx).unwrap()),
        browse,
        "Tab left the drive menu"
    );
    press_keys(cx, "escape");
    assert!(cx.debug_bounds("browse-reader-folder").is_none());
    click(cx, "send-via-wifi");
    assert!(cx.debug_bounds("wifi-test-disabled").is_some());
    click(cx, "wifi-address");
    cx.simulate_input(" http://127.0.0.1:43210 ");
    cx.run_until_parked();
    click(cx, "wifi-test");
    assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(
        |(cmd, _)| matches!(cmd,super::Command::CheckWifi(url) if url=="http://127.0.0.1:43210")
    ));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).settings.reader_setup().wifi_url),
        Some("http://127.0.0.1:43210".into())
    );
    click(cx, "send-via-usb");
    assert!(cx.debug_bounds("wifi-address").is_none());
}

#[gpui::test]
fn color_reader_choice_is_shared_by_all_books_and_survives_format_switches(
    cx: &mut TestAppContext,
) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1450.), px(1300.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let reader = device_profiles::known("kobo-libra-colour").unwrap();
            s.settings.device = reader.id.clone();
            s.settings.custom_devices = vec![reader];
            s.settings.update_reader_setup(|r| {
                r.formats = vec!["epub".into(), "CBZ".into(), "XTC".into()]
            });
            for title in ["Sky Garden", "Night Train"] {
                s.db.series.push(library::DownloadedSeries {
                    id: title.into(),
                    title: title.into(),
                    chapters: vec![library::DownloadedChapter {
                        key: "c".into(),
                        pages: 2,
                        ..Default::default()
                    }],
                    ..Default::default()
                });
            }
            s.export_only("Sky Garden".into());
            s.add_series("Night Train".into());
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("pages-color").is_none());
    click(cx, "EPUB");
    click(cx, "pages-gray");
    click(cx, "XTC");
    assert!(cx.debug_bounds("pages-gray").is_none());
    click(cx, "CBZ");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert!(s.db.series.iter().all(|b| b.settings.black_and_white));
    });
    click(cx, "pages-color");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let plan = s.export_batch(cx).unwrap();
            assert!(plan.device.color);
            assert_eq!(plan.books.len(), 2);
            assert!(
                plan.books
                    .iter()
                    .all(|b| b.settings.keeps_color(&plan.device))
            );
        })
    });
}

#[gpui::test]
fn last_export_card_tracks_edits_and_reloads_from_its_description(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let original = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, folder.path());
            let original = s.db.series[0].settings.clone();
            s.exports.add(library::ExportRecord {
                series_id: s.book.clone(),
                settings: Some(original.clone()),
                at: super::service::now(),
                ..Default::default()
            });
            s.export_only(s.book.clone());
            cx.notify();
            original
        })
    });
    cx.run_until_parked();
    let card = cx.debug_bounds("preset-last-export").unwrap();
    assert!(card.size.height > px(100.));
    assert!(cx.debug_bounds("preset-edited").is_none());
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.edit_outputs(|c| c.contrast = 83);
            cx.notify()
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("preset-edited").is_some());
    click(cx, "last-export-description");
    click(cx, "preset-cancel");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).edits.conversion.contrast),
        83
    );
    click(cx, "last-export-description");
    click(cx, "preset-confirm");
    assert!(cx.debug_bounds("preset-edited").is_none());
    assert_eq!(
        cx.update(|_, cx| view.read(cx).edits.conversion.clone()),
        original
    );
}
#[gpui::test]
fn zoom_menu_dismissal_does_not_click_through_or_change_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    advance_frame(cx, 250);
    click(cx, "preview-zoom-toggle");
    assert!(cx.debug_bounds("preview-75%").is_some());
    click(cx, "thumb-2");
    assert!(cx.debug_bounds("preview-75%").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.page), 0);
    toggle_group(cx, "edit-Spreads and zoom");
    click(cx, "conversion-zoom-toggle");
    assert!(cx.debug_bounds("conversion-125%").is_some());
    click(cx, "thumb-2");
    assert!(cx.debug_bounds("conversion-125%").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.page), 0);
    click(cx, "thumb-2");
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.page), 1);
}

#[gpui::test]
fn preview_zoom_choices_animate_into_place_and_support_keyboard_selection(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    advance_frame(cx, 250);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.settings.animations = library::Animations::Clean;
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "preview-zoom-toggle");
    let distance = |cx: &mut VisualTestContext| {
        cx.debug_bounds("preview-Fit page").unwrap().top()
            - cx.debug_bounds("preview-zoom-toggle").unwrap().bottom()
    };
    let start = distance(cx);
    advance_frame(cx, 60);
    let mid = distance(cx);
    advance_frame(cx, 130);
    let end = distance(cx);
    assert!(start < mid && mid < end, "{start:?}, {mid:?}, {end:?}");
    assert!((end - start - px(6.)).abs() < px(1.));
    press_keys(cx, "tab tab enter");
    assert!(cx.debug_bounds("preview-zoom-current-Fit width").is_some());
}

#[gpui::test]
fn zoom_entry_supports_percent_width_and_scrubbing_with_escape(cx: &mut TestAppContext) {
    use converter::process::PageZoom;
    use gpui::MouseButton::Left;
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(950.)));
    click(cx, "dock-Export");
    toggle_group(cx, "edit-Spreads and zoom");
    let value = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).edits.conversion.zoom);
    for (keys, expected) in [
        ("ctrl-a 1 7 5 enter", PageZoom::Percent(175)),
        ("ctrl-a w i d t h enter", PageZoom::Width),
        ("ctrl-a 9 9 9 enter", PageZoom::Percent(300)),
        ("ctrl-a a enter", PageZoom::Percent(300)),
        ("ctrl-a 5 5 enter", PageZoom::Fit),
    ] {
        click(cx, "conversion-zoom-field");
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert_eq!(value(cx), expected, "{keys}");
    }
    let start = cx.debug_bounds("conversion-zoom-scrub").unwrap().center();
    let end = start + gpui::point(px(50.), px(0.));
    cx.simulate_mouse_down(start, Left, Default::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(end, Left, Default::default());
    cx.run_until_parked();
    assert_eq!(value(cx), PageZoom::Percent(150));
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(end, Left, Default::default());
    cx.run_until_parked();
    assert_eq!(value(cx), PageZoom::Fit);
}
#[gpui::test]
fn crop_handles_move_the_frame_and_apply_only_to_the_chosen_scope(cx: &mut TestAppContext) {
    use gpui::MouseButton::Left;
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    let advance = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(220));
        cx.run_until_parked();
    };
    advance(cx);
    toggle_group(cx, "edit-Crop");
    click(cx, "crop-manual");
    advance(cx);
    let frame = cx.debug_bounds("preview-crop").unwrap();
    let drag = |cx: &mut VisualTestContext, name: &'static str, x: f32, y: f32| {
        let start = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .center();
        let end = start + gpui::point(frame.size.width * x, frame.size.height * y);
        cx.simulate_mouse_down(start, Left, Default::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(end, Left, Default::default());
        cx.run_until_parked();
        cx.simulate_mouse_up(end, Left, Default::default());
        cx.run_until_parked();
        advance(cx);
    };
    for name in [
        "crop-nw", "crop-n", "crop-ne", "crop-e", "crop-se", "crop-s", "crop-sw", "crop-w",
    ] {
        assert!(cx.debug_bounds(name).is_some(), "manual crop needs {name}");
    }
    drag(cx, "crop-nw", 0.16, 0.08);
    let near = |a: f32, b: f32| assert!((a - b).abs() < 0.006, "expected {b}, got {a}");
    cx.update(|_, cx| {
        let s = view.read(cx);
        near(s.crop.left, 0.16);
        near(s.crop.top, 0.08);
        assert!(s.edits.crops.series.is_none());
    });
    drag(cx, "crop-move", -0.04, -0.05);
    cx.update(|_, cx| {
        let crop = view.read(cx).crop;
        near(crop.left, 0.12);
        near(crop.top, 0.03);
        near(crop.right, 0.04);
        near(crop.bottom, 0.05);
    });
    reveal(cx, "edit-panel", "crop-left");
    click(cx, "crop-left");
    cx.simulate_keystrokes("ctrl-a 1 7 . 5 enter");
    cx.run_until_parked();
    advance(cx);
    cx.update(|_, cx| near(view.read(cx).crop.left, 0.175));
    reveal(cx, "edit-panel", "crop-series");
    click(cx, "crop-series");
    reveal(cx, "edit-panel", "apply-crop");
    click(cx, "apply-crop");
    advance(cx);
    cx.update(|_, cx| near(view.read(cx).edits.crops.series.unwrap().left, 0.175));
    click(cx, "thumb-2");
    advance(cx);
    cx.update(|_, cx| near(view.read(cx).crop.left, 0.175));
    reveal(cx, "edit-panel", "conversion-Keep whole");
    click(cx, "conversion-Keep whole");
    advance(cx);
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.crop, library::CropRect::default());
        near(s.edits.crops.series.unwrap().left, 0.175);
    });
    click(cx, "thumb-1");
    advance(cx);
    cx.update(|_, cx| near(view.read(cx).crop.left, 0.175));
    assert!(cx.debug_bounds("crop-left").is_some());
}
#[gpui::test]
fn draft_crops_stay_local_and_advanced_edges_are_conversion_settings(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    let settle = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(230));
        cx.run_until_parked();
    };
    settle(cx);
    click(cx, "conversion-advanced");
    toggle_group(cx, "edit-Crop");
    click(cx, "crop-manual");
    settle(cx);
    let replace = |cx: &mut VisualTestContext, id: &'static str, keys: &str| {
        reveal(cx, "edit-panel", id);
        click(cx, id);
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        settle(cx);
    };
    replace(cx, "crop-top", "ctrl-a 1 2 enter");
    assert!(cx.debug_bounds("discard-crop").is_some());
    reveal(cx, "edit-panel", "discard-crop");
    click(cx, "discard-crop");
    settle(cx);
    cx.update(|_, cx| assert_eq!(view.read(cx).crop.top, 0.));
    replace(cx, "crop-top", "ctrl-a 1 8 enter");
    click(cx, "thumb-2");
    settle(cx);
    click(cx, "thumb-1");
    settle(cx);
    cx.update(|_, cx| assert_eq!(view.read(cx).crop.top, 0.));
    replace(cx, "margin-left", "ctrl-a 6 7 enter");
    settle(cx);
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.edits.conversion.margins.left, 40);
        assert_eq!(s.crop, library::CropRect::default());
        assert_eq!(s.export_book().unwrap().settings.margins.left, 40);
    });
    reveal(cx, "edit-panel", "conversion-Trim margins");
    click(cx, "conversion-Trim margins");
    settle(cx);
    cx.update(|_, cx| assert!(view.read(cx).edits.conversion.margins.is_none()));
}

#[gpui::test]
fn editor_fits_the_reader_page_and_positions_the_rail_below_the_toolbar(cx: &mut TestAppContext) {
    let (_, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(250));
    cx.run_until_parked();
    let check = |cx: &mut VisualTestContext, name: &'static str, expected: [f32; 4]| {
        let b = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("missing {name}"));
        let actual = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from);
        for (a, b) in actual.into_iter().zip(expected) {
            assert!(
                (a - b).abs() <= 1.5,
                "{name} actual {actual:?}, reference {expected:?}"
            );
        }
    };
    check(cx, "page-jump", [348., 11., 72., 35.]);
    check(cx, "thumb-1", [297., 65., 71., 128.]);
    check(cx, "preview-overview", [297., 731., 71., 34.]);
    check(cx, "result-page-1", [743., 133., 324., 540.]);
    check(cx, "result-page-2", [743., 727., 324., 540.]);
    click(cx, "preview-compare");
    check(cx, "result-page-1", [552., 159., 360., 600.]);
    click(cx, "preview-compare");
    click(cx, "preview-overview");
    check(cx, "overview-panel", [170., 307., 1100., 287.]);
    check(cx, "thumb-1", [189., 389., 122., 186.]);
    click(cx, "thumb-3");
    cx.run_until_parked();
    assert!(cx.debug_bounds("source-mark-3").is_some());
    assert!(cx.debug_bounds("source-mark-4").is_some());
    let mark = cx.debug_bounds("source-mark-3").unwrap();
    assert!(mark.origin.x > px(540.));
    // In compare mode the saved crop is shown on its own source piece,
    // including when the interactive handles are closed.
    let guide = cx.debug_bounds("source-guide-3").expect("the crop guide");
    assert_eq!(guide, mark);
}

#[gpui::test]
fn editing_whole_source_retains_a_zoomed_reader_region(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.edits.conversion.zoom = converter::process::PageZoom::Percent(135);
            s.edits.conversion.zoom_mode = converter::process::ZoomMode::Crop;
            s.reset_preview();
            cx.notify();
        })
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(220));
    cx.run_until_parked();
    let mark = cx.debug_bounds("source-mark-1").unwrap();
    toggle_group(cx, "edit-Crop");
    click(cx, "crop-manual");
    assert!(cx.debug_bounds("crop-move").is_some());
    assert_eq!(cx.debug_bounds("source-mark-1"), Some(mark));
}

#[gpui::test]
fn original_export_preview_keeps_page_shapes_and_virtualizes_the_color_strip(
    cx: &mut TestAppContext,
) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Export");
    let wait = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(240));
        cx.run_until_parked();
    };
    wait(cx);
    reveal(cx, "destination", "original-quality");
    click(cx, "original-quality");
    wait(cx);
    let first = cx
        .debug_bounds("original-page-1")
        .expect("continuous original preview");
    assert_eq!(first.origin, gpui::point(px(375.), px(57.)));
    assert_eq!(first.size.width, px(714.));
    assert_eq!(
        cx.debug_bounds("original-page-2").unwrap().top(),
        first.bottom()
    );
    assert!(cx.debug_bounds("original-page-4").is_none());
    assert!(cx.debug_bounds("preview-compare").is_none());
    assert!(cx.debug_bounds("preview-overview").is_none());
    assert!(cx.debug_bounds("thumb-4").is_some());
    click(cx, "thumb-3");
    wait(cx);
    let wide = cx.debug_bounds("original-page-3").unwrap();
    assert!(wide.size.width > wide.size.height);
    assert_eq!(wide.origin.y, first.origin.y);
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.page), 2);
    click(cx, "preview-zoom-toggle");
    click(cx, "preview-125%");
    wait(cx);
    assert_eq!(
        cx.debug_bounds("original-page-2").unwrap().size.width,
        px(1000.)
    );
    click(cx, "page-jump");
    cx.simulate_keystrokes("ctrl-a 1 enter");
    wait(cx);
    assert_eq!(cx.update(|_, cx| view.read(cx).ui.page), 0);
    assert_eq!(
        cx.debug_bounds("original-page-1").unwrap().origin,
        first.origin
    );
}

#[gpui::test]
fn original_preview_recovers_after_a_bad_page_and_evicts_distant_assets(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            let files = library::LibraryFiles::new(dir.path().to_owned());
            for n in 2..500 {
                let path = files.page_path(&s.book, &s.chapter, n);
                if n == 125 {
                    std::fs::write(path, b"unreadable page").unwrap();
                } else {
                    std::fs::hard_link(&s.pages[0], path).unwrap();
                }
            }
            s.db.series[0].chapters[0].pages = 500;
            s.settings.device = device_profiles::PHONE_ORIGINAL_ID.into();
            s.export_only(s.book.clone());
            cx.notify();
        })
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(250));
    cx.run_until_parked();
    for (keys, i) in [
        ("ctrl-a 1 2 6 enter", 126),
        ("ctrl-a 2 9 1 enter", 291),
        ("ctrl-a 3 enter", 3),
    ] {
        click(cx, "page-jump");
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        cx.update(|_, cx| {
            let state = view.read(cx);
            assert_eq!(state.ui.page + 1, i);
            assert_eq!(state.preview.is_none(), i == 126);
            let (full, thumbs) = state.preview_cache_counts();
            assert!(
                full <= 6 && thumbs <= 9,
                "retained {full} full pages and {thumbs} thumbnails"
            );
        });
        if i == 126 {
            assert!(cx.debug_bounds("failed-thumbnail-126").is_some());
            cx.update(|_, cx| {
                let state = view.read(cx);
                let files = library::LibraryFiles::new(dir.path().to_owned());
                let restored = files.page_path(&state.book, &state.chapter, 125);
                std::fs::copy(files.page_path(&state.book, &state.chapter, 0), restored).unwrap();
            });
            click(cx, "thumb-126");
            advance_frame(cx, 250);
            assert!(cx.debug_bounds("failed-thumbnail-126").is_none());
            assert!(cx.debug_bounds("original-page-126").is_some());
            cx.update(|_, cx| {
                let state = view.read(cx);
                assert_eq!(state.ui.page, 125);
                assert!(state.preview.is_some());
            });
        }
    }
    assert!(cx.debug_bounds("original-page-291").is_none());
    assert!(cx.debug_bounds("thumb-291").is_none());
}

#[gpui::test]
fn about_lists_version_engine_and_the_daily_check_above_the_profile(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Settings");
    click(cx, "settings-5");
    let check = cx
        .debug_bounds("check-updates")
        .expect("manual version check");
    let daily = cx.debug_bounds("automatic-updates").unwrap();
    let data = cx.debug_bounds("settings-data").unwrap();
    assert!((f32::from(check.origin.y) - 141.).abs() < 2.);
    assert!((f32::from(check.right()) - 1033.).abs() < 2.);
    assert!(check.bottom() < daily.top() && daily.bottom() < data.top());
    let enabled = cx.update(|_, cx| view.read(cx).settings.update_check);
    click(cx, "automatic-updates");
    cx.update(|_, cx| assert_ne!(view.read(cx).settings.update_check, enabled));
}

#[gpui::test]
fn startup_update_waits_for_work_and_manual_checks_include_skipped_versions(
    cx: &mut TestAppContext,
) {
    use super::{
        Command, Event,
        updates::{Job, Message},
    };
    use mangapoint_desktop_core::updates::{Apply, Update};
    use std::time::Duration;
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let (tx, rx) = async_channel::unbounded();
    let offer = Update {
        version: "7.1.2".into(),
        summary: vec!["Remember each page".into()],
        asset: None,
        sums: None,
        page: String::new(),
        apply: Apply::Reveal,
    };
    cx.update(|_, cx| {
        view.update(cx, |s, _| {
            s.tx = tx;
            s.settings.update_check = true;
            s.downloading = true;
        })
    });
    let advance = |cx: &mut VisualTestContext, n| {
        cx.executor().advance_clock(Duration::from_secs(n));
        cx.run_until_parked();
    };
    advance(cx, 7);
    assert!(rx.is_empty());
    advance(cx, 1);
    assert!(matches!(
        rx.try_recv().unwrap().0,
        Command::Update(Job::Check)
    ));
    let event = |cx: &mut VisualTestContext, message: Message| {
        cx.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.handle(Event::Update(message), cx);
                cx.notify();
            })
        });
        cx.run_until_parked();
    };
    event(cx, Message::Checked(Ok(Some(offer.clone()))));
    assert!(
        matches!(rx.try_recv().unwrap().0,Command::Settings(settings) if settings.update_last_check!=0)
    );
    assert!(cx.debug_bounds("update-offer").is_none());
    advance(cx, 30);
    assert!(cx.debug_bounds("update-offer").is_none());
    cx.update(|_, cx| view.update(cx, |s, _| s.downloading = false));
    advance(cx, 30);
    click(cx, "update-skip");
    click(cx, "update-later");
    assert!(
        matches!(rx.try_recv().unwrap().0,Command::Settings(settings) if settings.update_skipped=="7.1.2")
    );
    event(cx, Message::Checked(Ok(Some(offer.clone()))));
    assert!(cx.debug_bounds("update-offer").is_none());
    click(cx, "dock-Settings");
    click(cx, "settings-5");
    while rx.try_recv().is_ok() {}
    click(cx, "check-updates");
    click(cx, "check-updates");
    assert!(matches!(
        rx.try_recv().unwrap().0,
        Command::Update(Job::Check)
    ));
    assert!(rx.is_empty(), "manual checks should not race");
    event(cx, Message::Checked(Ok(Some(offer.clone()))));
    click(cx, "update-start");
    assert!(matches!(rx.try_recv().unwrap().0,Command::Update(Job::Download(u)) if u==offer));
    event(cx, Message::Progress(0.62));
    click(cx, "update-later");
    assert!(cx.debug_bounds("update-offer").is_some());
    event(cx, Message::Finished(Err("Corrupt download".into())));
    assert!(cx.debug_bounds("update-failed").is_some());
    click(cx, "update-retry");
    assert!(matches!(
        rx.try_recv().unwrap().0,
        Command::Update(Job::Download(_))
    ));
    event(
        cx,
        Message::Finished(Ok(mangapoint_desktop_core::updates::Applied::Handed {
            path: "update/reader".into(),
            command: None,
        })),
    );
    assert!(cx.debug_bounds("update-saved").is_some());
    click(cx, "update-done");
    assert!(cx.debug_bounds("update-offer").is_none());
}

#[gpui::test]
fn settings_sections_share_layout_and_keep_navigation_in_reach(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Settings");
    click(cx, "settings-2");
    let custom = cx.debug_bounds("speed-Advanced").unwrap();
    assert!((f32::from(custom.center().y) - 183.).abs() <= 2.);
    assert!(cx.debug_bounds("browser-support").is_none());
    click(cx, "speed-Advanced");
    assert!(cx.debug_bounds("speed-warning").is_some());
    let chapters = cx.debug_bounds("limit-0").unwrap();
    assert!((f32::from(chapters.size.width) - 440.).abs() < 1.);
    assert!((f32::from(chapters.center().y) - 248.).abs() <= 2.);
    click(cx, "limit-0");
    cx.simulate_keystrokes("ctrl-a 7 enter");
    click(cx, "limit-1");
    cx.simulate_keystrokes("ctrl-a 3 5 enter");
    cx.update(|_, cx| {
        let d = &view.read(cx).settings.download;
        assert_eq!((d.custom_chapters, d.custom_pages), (7, 35));
    });
    reveal(cx, "settings-page", "settings-library");
    let top = cx.debug_bounds("settings-0").unwrap().top();
    assert!((f32::from(top) - 64.).abs() <= 2., "sticky nav {top:?}");
    click(cx, "settings-3");
    assert!((f32::from(cx.debug_bounds("settings-0").unwrap().top()) - 127.).abs() <= 2.);
    assert!(cx.debug_bounds("settings-library").is_none());
    assert!(cx.debug_bounds("download-location").is_some());
    click(cx, "settings-4");
    assert!(cx.debug_bounds("reading-state-save").is_some());
    assert!(cx.debug_bounds("reading-state-load").is_some());
    click(cx, "animations-clean");
    cx.update(|_, cx| {
        assert_eq!(
            view.read(cx).settings.animations,
            library::Animations::Clean
        )
    });
}

#[gpui::test]
fn settings_switch_animates_in_place_and_can_be_reversed(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Settings");
    click(cx, "settings-2");
    let position = |cx: &mut VisualTestContext| {
        cx.debug_bounds("spread-sources-knob")
            .expect("native toggle knob")
            .left()
            - cx.debug_bounds("spread-sources").unwrap().left()
    };
    let advance = |cx: &mut VisualTestContext, ms| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    };
    assert_eq!(position(cx), px(2.));
    click(cx, "spread-sources");
    cx.update(|_, cx| assert!(view.read(cx).settings.download.spread_sources));
    advance(cx, 50);
    let moving = position(cx);
    assert!(moving > px(2.) && moving < px(22.), "{moving:?}");
    click(cx, "spread-sources");
    assert!((position(cx) - moving).abs() < px(0.5));
    advance(cx, 290);
    assert_eq!(position(cx), px(2.));
    click(cx, "spread-sources");
    advance(cx, 270);
    assert_eq!(position(cx), px(22.));
}

#[gpui::test]
fn export_directory_can_be_selected_and_copied_but_not_typed_over(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Settings");
    click(cx, "settings-3");
    for path in [
        "/sample/a very long folder containing exported chapters",
        "/sample/next",
    ] {
        cx.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.settings.export.output_dir = Some(path.into());
                cx.notify();
            })
        });
        cx.run_until_parked();
        click(cx, "export-location");
        cx.simulate_keystrokes("ctrl-a x ctrl-a ctrl-c");
        cx.update(|_, cx| {
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some(path)
            );
            assert_eq!(
                view.read(cx).settings.export.output_dir.as_deref(),
                Some(std::path::Path::new(path))
            );
        });
    }
}

#[gpui::test]
fn reader_picker_keeps_form_and_focus_and_dismisses_without_creating(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| view.update(cx, |s, _| add_readers(s)));
    click(cx, "dock-Settings");
    let initial = cx.debug_bounds("reader-width").unwrap();
    click(cx, "reader-add");
    assert!(cx.debug_bounds("reader-width").is_some());
    assert!(cx.debug_bounds("reader-options").is_some());
    cx.simulate_input("paperwhite");
    cx.simulate_keystrokes("tab shift-tab escape");
    assert!(cx.debug_bounds("reader-options").is_none());
    assert_eq!(cx.debug_bounds("reader-width").unwrap(), initial);
    cx.update(|_, cx| assert_eq!(view.read(cx).settings.devices().len(), 2));
    click(cx, "reader-add");
    cx.simulate_input("My Pocket Reader");
    cx.simulate_keystrokes("enter");
    cx.update(|_, cx| {
        let s = &view.read(cx).settings;
        assert_eq!(s.devices().len(), 3);
        assert_eq!(s.device_profile().name, "My Pocket Reader");
    });
    assert!(cx.debug_bounds("reader-options").is_none());
    click(cx, "reader-remove");
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("reader-keep").is_none());
    cx.update(|_, cx| assert_eq!(view.read(cx).settings.devices().len(), 3));
}

#[gpui::test]
fn reader_dropdowns_overlay_the_form_and_dismiss_without_losing_edits(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| view.update(cx, |s, _| add_readers(s)));
    click(cx, "dock-Settings");
    let top = cx.debug_bounds("reader-folder").unwrap().top();
    click(cx, "reader-format");
    assert_eq!(cx.debug_bounds("reader-folder").unwrap().top(), top);
    assert!(
        cx.debug_bounds("format-CBZ").unwrap().top()
            > cx.debug_bounds("reader-format").unwrap().bottom()
    );
    click(cx, "format-CBZ");
    click(cx, "Color");
    click(cx, "firmware");
    assert_eq!(cx.debug_bounds("reader-folder").unwrap().top(), top);
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("firmware-stock").is_none());
    click(cx, "firmware");
    assert!(
        cx.debug_bounds("firmware-stock").unwrap().top()
            > cx.debug_bounds("firmware").unwrap().bottom()
    );
    click(cx, "firmware-stock");
    click(cx, "settings-3");
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("reader-keep").is_none());
    click(cx, "reader-save");
    cx.update(|_, cx| {
        let s = &view.read(cx).settings;
        assert!(s.reader_setup().formats.iter().any(|x| x == "CBZ"));
        assert_eq!(s.reader_setup().firmware, device_profiles::Firmware::Stock);
        assert!(s.device_profile().color);
    });
}

#[gpui::test]
fn linked_reader_dimensions_step_and_save_with_the_original_aspect_ratio(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| view.update(cx, |s, _| add_readers(s)));
    click(cx, "dock-Settings");
    click(cx, "reader-width");
    cx.simulate_keystrokes("ctrl-a 3 up");
    click(cx, "reader-save");
    cx.update(|_, cx| {
        let device = view.read(cx).settings.device_profile();
        assert_eq!(device.width, 662);
        assert_eq!(device.height, 1104);
    });
    click(cx, "reader-ppi");
    cx.simulate_keystrokes("up");
    click(cx, "reader-save");
    cx.update(|_, cx| {
        let device = view.read(cx).settings.device_profile();
        assert_eq!(device.ppi, 221);
    });
}

#[gpui::test]
fn compact_reader_names_leave_room_for_dimension_controls(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, _| {
            add_readers(s);
            super::profiles::add_known(
                &mut s.settings,
                device_profiles::known("kobo-clara-bw").unwrap(),
            )
            .unwrap();
        })
    });
    click(cx, "dock-Settings");
    let name = cx.debug_bounds("reader-rename").unwrap();
    let dimensions = cx.debug_bounds("reader-width").unwrap();
    assert!(
        (name.center().y - dimensions.center().y).abs() <= px(1.),
        "{name:?} {dimensions:?}"
    );
}

fn extension(name: &str, lang: &str, adult: bool) -> catalog::Extension {
    catalog::Extension {
        pkg_name: format!("test.{lang}.{name}"),
        name: name.into(),
        lang: lang.into(),
        is_installed: false,
        is_nsfw: adult,
        has_update: false,
    }
}
fn installed_sources() -> Vec<sources::InstalledSource> {
    sources::DEFAULTS
        .iter()
        .take(2)
        .enumerate()
        .map(|(i, source)| {
            let mut item = extension(source.name, "all", false);
            item.is_installed = true;
            item.pkg_name = source.pkg_name();
            sources::InstalledSource {
                source: catalog::Source {
                    id: (i + 1).to_string(),
                    name: source.name.into(),
                    lang: "en".into(),
                    is_nsfw: false,
                },
                extension: item,
                default: Some(source),
            }
        })
        .collect()
}

#[gpui::test]
fn installed_sources_have_individual_actions_without_stalling_a_download(cx: &mut TestAppContext) {
    use super::{Command, Event};
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Settings");
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.handle(Event::SourceList(installed_sources()), cx);
            s.busy = true;
            s.downloading = true;
            cx.notify();
        })
    });
    click(cx, "settings-1");
    let control = cx.debug_bounds("retest-0").unwrap();
    assert_eq!(control.size, gpui::size(px(36.), px(36.)));
    assert_eq!(
        cx.debug_bounds("remove-source-0").unwrap().left() - control.right(),
        px(6.)
    );
    while rx.try_recv().is_ok() {}
    click(cx, "retest-0");
    assert!(
        matches!(rx.try_recv().unwrap().0,Command::Retest(items) if items.len()==1 && items[0].0.id=="1")
    );
    click(cx, "retest-0");
    click(cx, "retest-all");
    assert!(rx.is_empty());
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(Event::TestsStopped, cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "retest-all");
    assert!(
        matches!(rx.try_recv().unwrap().0,Command::Retest(items) if items.len()==2 && items[0].1.step_timeout.as_secs()==45)
    );
    click(cx, "remove-source-1");
    click(cx, "keep-source");
    assert!(rx.is_empty());
    click(cx, "add-sources");
    assert!(cx.debug_bounds("sources-close").is_some());
    cx.update(|_, cx| {
        assert!(view.read(cx).downloading && view.read(cx).busy);
    });
}

#[gpui::test]
fn source_store_filters_by_language_and_keeps_trust_and_adult_options_local(
    cx: &mut TestAppContext,
) {
    use super::{Command, Event, service::SourceAction as Action};
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    click(cx, "dock-Settings");
    click(cx, "settings-1");
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.handle(Event::SourceList(installed_sources()), cx);
            s.settings.language = "en".into();
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "add-sources");
    assert!(cx.debug_bounds("recommended-en.mangapill").is_some());
    assert!(cx.debug_bounds("recommended-all.mangadex").is_none());
    let panel = cx.debug_bounds("modal-panel").unwrap();
    assert_eq!(panel.size, gpui::size(px(820.), px(680.)));
    click(cx, "extension-store");
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let list = vec![
                extension("Garden", "en", false),
                extension("Garden Japan", "ja", false),
                extension("Garden Night", "all", true),
                extension("Forest", "all", false),
            ];
            s.handle(Event::Store(list), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("install-extension-1").is_some());
    assert!(cx.debug_bounds("install-extension-2").is_none());
    click(cx, "store-search");
    cx.simulate_input("garden");
    assert!(cx.debug_bounds("install-extension-1").is_none());
    click(cx, "clear-store-search");
    assert!(cx.debug_bounds("install-extension-1").is_some());
    cx.simulate_input("garden");
    assert!(cx.debug_bounds("install-extension-1").is_none());
    click(cx, "show-adult");
    click(cx, "store-language");
    cx.simulate_keystrokes("j a enter");
    assert!(cx.debug_bounds("language-any").is_none());
    assert!(cx.debug_bounds("store-result-1").is_some());
    assert!(cx.debug_bounds("store-result-0").is_none());
    click(cx, "store-language");
    cx.simulate_keystrokes("home escape");
    assert!(cx.debug_bounds("store-result-0").is_none());
    click(cx, "store-language");
    click(cx, "language-any");
    assert!(cx.debug_bounds("install-extension-2").is_some());
    while rx.try_recv().is_ok() {}
    click(cx, "install-extension-1");
    assert!(
        matches!(rx.try_recv().unwrap().0,Command::Extensions(Action::Install(pkg)) if pkg=="test.ja.Garden Japan")
    );
    click(cx, "sources-close");
    click(cx, "add-sources");
    click(cx, "extension-store");
    assert!(cx.debug_bounds("install-extension-1").is_some());
    assert!(cx.debug_bounds("install-extension-2").is_none());
    while rx.try_recv().is_ok() {}
    click(cx, "store-url");
    cx.simulate_input("https://store.invalid/index.pb");
    click(cx, "add-store");
    assert!(
        matches!(rx.try_recv().unwrap().0,Command::Extensions(Action::Add(url)) if url=="https://store.invalid/index.pb")
    );
    click(cx, "store-language");
    cx.simulate_keystrokes("end enter");
    assert!(cx.debug_bounds("language-any").is_none());
    click(cx, "store-language");
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("language-any").is_none());
    assert!(cx.debug_bounds("sources-close").is_some());
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("sources-close").is_none());
}

#[gpui::test]
fn a_failed_source_refresh_can_be_retried_without_navigating_away(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    click(cx, "dock-Settings");
    click(cx, "settings-1");
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            s.handle(super::Event::DiscoveryFailed("Timeout".into()), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "retry-sources");
    assert!(matches!(rx.try_recv().unwrap().0, super::Command::Discover));
    assert!(cx.debug_bounds("retry-sources").is_none());
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(super::Event::SourceList(installed_sources()), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("retest-0").is_some());
}

#[gpui::test]
fn onboarding_uses_the_reference_row_heights_hit_areas_and_install_paths(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            setup_fixture(s, SetupStep::Sources);
            s.offers[0].installed = true;
            s.offers[1].installed = true;
            cx.notify();
        })
    });
    cx.run_until_parked();
    let list = cx.debug_bounds("setup-sources").unwrap();
    assert_eq!(list.size, gpui::size(px(780.), px(300.)));
    assert!((f32::from(list.top()) - 498.).abs() <= 1.);
    let install = cx.debug_bounds("setup-install-en.mangapill").unwrap();
    assert_eq!(install.size.height, px(34.));
    assert!(install.contains(&gpui::point(px(1031.), px(648.))));
    assert!(cx.debug_bounds("setup-install-all.mangadex").is_none());
    let fifth = cx.debug_bounds("setup-install-en.mangakatana").unwrap();
    assert_eq!(fifth.top() - install.top(), px(122.));
    assert!(list.contains(&fifth.center()));
    click(cx, "setup-install-en.mangapill");
    assert!(
        matches!(rx.try_recv().unwrap().0,super::Command::Sources(Some((id,true))) if id=="en.mangapill")
    );
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.handle(super::Event::Finished(Ok(String::new())), cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "setup-all");
    assert!(matches!(
        rx.try_recv().unwrap().0,
        super::Command::InstallRecommended
    ));
}

/// GPUI's default test platform uses a no-op font backend. This page is
/// vertically centered around a wrapping paragraph, so measure the text
/// with the same shaper as the Linux desktop, without opening a window.
#[cfg(target_os = "linux")]
fn linux_fonts(cx: &TestAppContext) -> TestAppContext {
    TestAppContext::build_with_text_system(
        cx.dispatcher.clone(),
        None,
        std::sync::Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Inter")),
    )
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn first_reader_list_does_not_push_the_search_box_above_its_click_target(cx: &mut TestAppContext) {
    let mut context = linux_fonts(cx);
    let (view, cx) = app(&mut context);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            setup_fixture(s, SetupStep::Reader);
            cx.notify();
        })
    });
    cx.run_until_parked();
    let top = |cx: &mut VisualTestContext| cx.debug_bounds("reader-options").unwrap().top();
    assert!((f32::from(top(cx)) - 466.).abs() <= 1.);
    cx.simulate_click(gpui::point(px(704.), px(447.)), Default::default());
    cx.simulate_input("kobo");
    assert!((f32::from(top(cx)) - 466.).abs() <= 1.);
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    cx.update(|_, cx| assert_eq!(view.read(cx).settings.device, "kobo-clara-colour"));
    let chip = cx.debug_bounds("picked-reader-0").unwrap();
    assert_eq!(chip.size.height, px(27.));
    assert!(chip.contains(&gpui::point(px(716.), px(408.))));
}

#[gpui::test]
fn setup_tracks_both_indeterminate_and_measured_engine_downloads(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            setup_fixture(s, SetupStep::Engine);
            cx.notify();
        })
    });
    for percent in [None, Some(0), Some(37), Some(100)] {
        cx.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.handle(
                    super::Event::Boot(super::BootState::Starting {
                        message: "Downloading…".into(),
                        percent,
                    }),
                    cx,
                );
                cx.notify();
            })
        });
        cx.run_until_parked();
        let meter = cx.debug_bounds("engine-meter").unwrap();
        assert_eq!(meter.size, gpui::size(px(320.), px(6.)));
        let fill = cx.debug_bounds("engine-meter-fill").unwrap();
        assert!((f32::from(fill.size.width) - 3.2 * f32::from(percent.unwrap_or(35))).abs() < 1.);
        assert!(cx.debug_bounds("setup-Next").is_none());
    }
}

#[gpui::test]
fn setup_slides_page_by_page_and_keeps_navigation_stationary(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            setup_fixture(s, SetupStep::Sources);
            s.settings.animations = library::Animations::Clean;
            cx.notify();
        })
    });
    cx.run_until_parked();
    let nav = cx.debug_bounds("setup-Next").unwrap().center();
    let advance = |cx: &mut VisualTestContext, ms| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx)
        });
        cx.run_until_parked();
    };
    advance(cx, 300);
    let start = cx.debug_bounds("setup-sources").unwrap().left();
    assert!((f32::from(start) - 1050.).abs() < 4., "{start:?}");
    assert_eq!(cx.debug_bounds("setup-Next").unwrap().center(), nav);
    advance(cx, 420);
    click(cx, "setup-Next");
    advance(cx, 300);
    let outgoing = cx.debug_bounds("setup-sources").unwrap().left();
    let incoming = cx.debug_bounds("reader-picker").unwrap().left();
    assert!((f32::from(outgoing) + 390.).abs() < 4.);
    assert!((f32::from(incoming) - 1270.).abs() < 4.);
    click(cx, "setup-Finish");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).setup.step),
        SetupStep::Reader
    );
    advance(cx, 420);
    assert!(cx.debug_bounds("setup-sources").is_none());
    let start = cx.debug_bounds("reader-picker").unwrap().top();
    click(cx, "reader-choice-0");
    advance(cx, 90);
    let tween = cx.debug_bounds("reader-picker").unwrap().top();
    assert!(
        tween > start && tween < start + px(21.),
        "{start:?} -> {tween:?}"
    );
    advance(cx, 300);
    // A 27px pill plus 14px padding expands a vertically centered page.
    let delta = cx.debug_bounds("reader-picker").unwrap().top() - start;
    assert!((f32::from(delta) - 20.5).abs() <= 0.5, "{delta:?}");
}

/// Check the actual GPU colors above and below the hover transition.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a wgpu adapter"]
fn export_controls_fade_and_actions_have_distinct_tints() -> anyhow::Result<()> {
    use gpui::{HeadlessAppContext, point, size};
    use gpui_renderer_wgpu::{CosmicTextSystem, WgpuHeadlessRenderer};
    use std::{sync::Arc, time::Duration};
    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("Inter")),
        Arc::new(()),
        || Ok(Some(Box::new(WgpuHeadlessRenderer::new()?))),
    );
    cx.update(super::init_ui);
    let (tx, _rx) = async_channel::unbounded();
    let window = cx
        .open_window(size(px(1440.), px(900.)), |window, cx| {
            let view = test_view(window, cx);
            view.update(cx, |s, _| {
                s.tx = tx;
                s.go(Page::Export);
                s.create_preset("Paper", s.edits.conversion.clone(), true);
            });
            cx.new(|cx| Root::new(view, window, cx))
        })?
        .into();
    cx.simulate_window_scale_factor_change(window, 1.);
    let frame = |cx: &mut HeadlessAppContext, ms| -> anyhow::Result<_> {
        cx.advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })?;
        cx.run_until_parked();
        cx.capture_screenshot(window)
    };
    let hover = |cx: &mut HeadlessAppContext, x, y| -> anyhow::Result<()> {
        cx.update_window(window, |_, window, cx| {
            window.simulate_mouse_move(point(px(x), px(y)), cx)
        })?;
        frame(cx, 0)?;
        Ok(())
    };
    frame(&mut cx, 0)?;
    // The test pointer starts at the top-left inside the first title.
    hover(&mut cx, 900., 820.)?;
    let rest = frame(&mut cx, 300)?;
    // The reference draws one three-pixel dash per six pixels on the
    // straight edge. GPUI's default dashed border repeats twice as often.
    let dashes = (36..216)
        .filter(|&x| rest.get_pixel(x, 254)[0] > 56 && rest.get_pixel(x - 1, 254)[0] <= 56)
        .count();
    assert!((29..=31).contains(&dashes), "saw {dashes} dashes");
    assert_eq!(rest.get_pixel(235, 15)[0], 0x45);
    // A heading is one hover target, even over its nested Add action.
    hover(&mut cx, 128., 15.)?;
    let mid = frame(&mut cx, 53)?;
    let red = mid.get_pixel(235, 15)[0];
    assert!((0x46..0x52).contains(&red), "heading snapped to {red}");
    assert_eq!(frame(&mut cx, 200)?.get_pixel(235, 15)[0], 0x52);
    hover(&mut cx, 233., 680.)?;
    assert_eq!(
        frame(&mut cx, 200)?.get_pixel(148, 680)[0],
        0x52,
        "Add should also highlight the Series heading"
    );
    assert_eq!(rest.get_pixel(128, 70)[0], 0x16);
    hover(&mut cx, 128., 70.)?;
    let mid = frame(&mut cx, 53)?;
    let red = mid.get_pixel(128, 70)[0];
    assert!((0x17..0x3b).contains(&red), "Manga snapped to {red}");
    assert_eq!(mid.get_pixel(128, 124)[0], 0x16, "unrelated card changed");
    assert_eq!(frame(&mut cx, 200)?.get_pixel(128, 70)[0], 0x3b);
    for (x, low, high) in [(184, 142, 171), (214, 192, 241)] {
        hover(&mut cx, x as f32, 226.)?;
        let mid = frame(&mut cx, 46)?;
        let red = mid.get_pixel(x - 11, 226)[0];
        assert!((0x3c..0x45).contains(&red), "icon snapped to {red}");
        let painted = frame(&mut cx, 200)?;
        let red = (219..234)
            .flat_map(|y| (x - 7..x + 8).map(move |i| (i, y)))
            .map(|(x, y)| painted.get_pixel(x, y)[0])
            .max()
            .unwrap();
        assert!((low..high).contains(&red), "unexpected tint {red} at {x}");
    }
    // Compare has its own hover behavior: the selected tab stays solid
    // and a deselected tab highlights only its text and outline.
    use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    let position = point(px(734.), px(64.));
    hover(&mut cx, 734., 64.)?;
    assert_eq!(frame(&mut cx, 200)?.get_pixel(696, 65)[0], 0xaa);
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    frame(&mut cx, 0)?;
    let off = frame(&mut cx, 200)?;
    assert_eq!(off.get_pixel(696, 65)[0], 0x3b);
    assert_eq!(off.get_pixel(690, 65)[0], 0xaa);
    hover(&mut cx, 922., 85.)?;
    let mid = frame(&mut cx, 53)?;
    assert!((0x5b..0xaa).contains(&mid.get_pixel(690, 65)[0]));
    assert_eq!(frame(&mut cx, 200)?.get_pixel(690, 65)[0], 0x5a);
    Ok(())
}

/// Sample the actual native paint at intermediate times, including an
/// interrupted hover. A pair of identical endpoint screenshots misses jumps.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a wgpu adapter"]
fn button_transitions_retarget_and_release_on_drag_out() -> anyhow::Result<()> {
    use gpui::{
        Context, HeadlessAppContext, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent,
        ParentElement, PlatformInput, Render, Styled, Window, div, point, rgb, size,
    };
    use gpui_renderer_wgpu::{CosmicTextSystem, WgpuHeadlessRenderer};
    use std::{sync::Arc, time::Duration};

    struct Controls(Entity<Point>, std::rc::Rc<std::cell::Cell<bool>>);
    impl Render for Controls {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let clicked = self.1.clone();
            self.0.update(cx, |_, cx| {
                let mut transparent = div();
                *transparent.style() = super::button::focus_outline(Default::default());
                div()
                    .size_full()
                    .relative()
                    .bg(rgb(0))
                    .child(
                        transparent
                            .absolute()
                            .left(px(5.))
                            .top(px(45.))
                            .w(px(35.))
                            .h(px(40.)),
                    )
                    .child(
                        super::scene::button_base(cx, "secondary", false, |_, _| {})
                            .absolute()
                            .left(px(50.))
                            .top(px(20.))
                            .w(px(100.)),
                    )
                    .child(
                        super::scene::button_base(cx, "disabled", true, move |_, _| {
                            clicked.set(true)
                        })
                        .absolute()
                        .left(px(160.))
                        .top(px(20.))
                        .w(px(72.))
                        .child("Test")
                        .disabled_on(true, 0),
                    )
                    .child(
                        super::workspace::segment(cx, "segment", true, |_, _| {})
                            .absolute()
                            .left(px(50.))
                            .top(px(60.))
                            .w(px(160.)),
                    )
            })
        }
    }

    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("Inter")),
        Arc::new(()),
        || Ok(Some(Box::new(WgpuHeadlessRenderer::new()?))),
    );
    cx.update(super::init_ui);
    let disabled_click = std::rc::Rc::new(std::cell::Cell::new(false));
    let mut settings = None;
    let window = cx
        .open_window(size(px(240.), px(100.)), |window, cx| {
            let view = test_view(window, cx);
            view.update(cx, |s, _| {
                s.settings.animations = library::Animations::Clean
            });
            settings = Some(view.clone());
            cx.new(|_| Controls(view, disabled_click.clone()))
        })?
        .into();
    cx.simulate_window_scale_factor_change(window, 1.);
    let frame = |cx: &mut HeadlessAppContext, ms| -> anyhow::Result<(u8, u8)> {
        cx.advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })?;
        cx.run_until_parked();
        let picture = cx.capture_screenshot(window)?;
        Ok((picture.get_pixel(100, 35)[0], picture.get_pixel(100, 20)[0]))
    };
    let over = point(px(100.), px(35.));
    let outside = point(px(5.), px(5.));
    let pointer = |cx: &mut HeadlessAppContext, at| {
        cx.update_window(window, |_, window, cx| window.simulate_mouse_move(at, cx))
            .unwrap();
    };
    assert_eq!(frame(&mut cx, 0)?, (0x45, 0x45));
    let painted = cx.capture_screenshot(window)?;
    assert_eq!(
        painted.get_pixel(20, 65)[2],
        0,
        "focus filled a transparent row"
    );
    assert_eq!(painted.get_pixel(6, 65)[2], 0xe4, "missing focus ring");
    let red = (25..49)
        .flat_map(|y| (178..214).map(move |x| (x, y)))
        .map(|(x, y)| painted.get_pixel(x, y)[0])
        .min()
        .unwrap();
    assert!(red < 23, "disabled button lost label contrast ({red})");
    pointer(&mut cx, over);
    frame(&mut cx, 0)?;
    let partial = frame(&mut cx, 60)?.0;
    assert!(
        partial > 0x45 && partial < 0x52,
        "hover jumped to {partial:#x}"
    );
    pointer(&mut cx, outside);
    assert_eq!(frame(&mut cx, 0)?.0, partial);
    let reversing = frame(&mut cx, 60)?.0;
    assert!(reversing > 0x45 && reversing < partial);
    assert_eq!(frame(&mut cx, 180)?.0, 0x45);
    pointer(&mut cx, over);
    frame(&mut cx, 0)?;
    assert_eq!(frame(&mut cx, 180)?.0, 0x52);
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: over,
                button: MouseButton::Left,
                ..Default::default()
            }),
            cx,
        );
    })?;
    frame(&mut cx, 0)?;
    assert_eq!(frame(&mut cx, 120)?, (0x52, 0));
    pointer(&mut cx, outside);
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: outside,
                button: MouseButton::Left,
                ..Default::default()
            }),
            cx,
        );
    })?;
    frame(&mut cx, 0)?;
    assert_eq!(frame(&mut cx, 180)?, (0x45, 0x45));
    let inactive = point(px(200.), px(35.));
    pointer(&mut cx, inactive);
    frame(&mut cx, 0)?;
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: inactive,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: inactive,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    frame(&mut cx, 200)?;
    assert!(!disabled_click.get());
    let segment = point(px(130.), px(74.));
    let surface = |cx: &mut HeadlessAppContext| -> anyhow::Result<(u8, u8, u8)> {
        let picture = cx.capture_screenshot(window)?;
        Ok((
            picture.get_pixel(50, 74)[0],
            picture.get_pixel(130, 74)[0],
            picture.get_pixel(209, 74)[0],
        ))
    };
    assert_eq!(surface(&mut cx)?, (0xaa, 0xaa, 0xaa));
    pointer(&mut cx, segment);
    frame(&mut cx, 0)?;
    frame(&mut cx, 220)?;
    assert_eq!(surface(&mut cx)?, (0xaa, 0xaa, 0xaa));
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: segment,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    frame(&mut cx, 0)?;
    frame(&mut cx, 150)?;
    assert_eq!(surface(&mut cx)?, (0, 0xaa, 0));
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: segment,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    frame(&mut cx, 0)?;
    frame(&mut cx, 150)?;
    assert_eq!(surface(&mut cx)?, (0xaa, 0xaa, 0xaa));
    cx.update(|cx| {
        settings.unwrap().update(cx, |s, cx| {
            s.settings.animations = library::Animations::Snappy;
            cx.notify();
        })
    });
    pointer(&mut cx, over);
    frame(&mut cx, 0)?;
    let snappy = frame(&mut cx, 20)?.0;
    assert!(snappy > 0x45 && snappy < 0x52);
    assert_eq!(frame(&mut cx, 30)?.0, 0x52);
    Ok(())
}

fn advance_frame(cx: &mut VisualTestContext, ms: u64) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(ms));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn filter_pills_lift_and_navigation_slides_without_moving_siblings(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let temp = tempfile::tempdir().unwrap();
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, temp.path());
            s.go(Page::Library);
            cx.notify();
        })
    });
    cx.run_until_parked();
    let first = cx.debug_bounds("shelf-0").unwrap();
    let second = cx.debug_bounds("shelf-1").unwrap();
    cx.update(|w, cx| w.simulate_mouse_move(second.center(), cx));
    advance_frame(cx, 0);
    advance_frame(cx, 51);
    assert_eq!(cx.debug_bounds("shelf-0").unwrap(), first);
    assert_eq!(
        cx.debug_bounds("shelf-1").unwrap().top(),
        second.top() - px(1.)
    );
    cx.update(|w, cx| w.simulate_mouse_move(first.center(), cx));
    advance_frame(cx, 0);
    advance_frame(cx, 51);
    assert_eq!(
        cx.debug_bounds("shelf-0").unwrap().top(),
        first.top() - px(1.)
    );
    assert_eq!(cx.debug_bounds("shelf-1").unwrap(), second);

    click(cx, "dock-Settings");
    let nav = cx.debug_bounds("settings-2").unwrap();
    let other = cx.debug_bounds("settings-1").unwrap();
    cx.update(|w, cx| w.simulate_mouse_move(nav.center(), cx));
    advance_frame(cx, 0);
    advance_frame(cx, 15);
    let delta = cx.debug_bounds("settings-2").unwrap().left() - nav.left();
    assert!(
        delta > px(0.) && delta < px(5.),
        "navigation jumped by {delta:?}"
    );
    advance_frame(cx, 40);
    assert_eq!(
        cx.debug_bounds("settings-2").unwrap().left(),
        nav.left() + px(5.)
    );
    assert_eq!(cx.debug_bounds("settings-1").unwrap(), other);
    click(cx, "settings-2");
    advance_frame(cx, 0);
    advance_frame(cx, 51);
    // Downloads adds a 12px scrollbar gutter, shifting both columns
    // 6px to the left. The selected entry returns to the common edge.
    let selected = cx.debug_bounds("settings-2").unwrap();
    assert_eq!(
        selected.left(),
        cx.debug_bounds("settings-1").unwrap().left()
    );
    assert_eq!(selected.left(), nav.left() - px(6.));
    assert_eq!(selected.size, nav.size);
}

#[gpui::test]
fn library_sort_uses_the_original_option_targets_and_keyboard(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let tmp = tempfile::tempdir().unwrap();
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, tmp.path());
            s.go(Page::Library);
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "library-sort");
    let field = cx.debug_bounds("library-sort").unwrap();
    let first = cx.debug_bounds("library-Recently added").unwrap();
    assert_eq!(first.top(), field.bottom() + px(1.));
    assert_eq!(first.left(), field.left() + px(1.));
    assert_eq!(first.size.width, field.size.width - px(2.));
    assert_eq!(first.size.height, px(25.));
    let third = cx.debug_bounds("library-Most chapters").unwrap();
    assert_eq!(third.top(), first.top() + px(50.));
    cx.simulate_click(gpui::point(px(1303.), px(203.)), Default::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("library-sort-chapters").is_some());
    click(cx, "library-sort");
    cx.simulate_keystrokes("home down escape");
    assert!(cx.debug_bounds("library-sort-chapters").is_some());
    click(cx, "library-sort");
    cx.simulate_keystrokes("home down enter");
    assert!(cx.debug_bounds("library-sort-title").is_some());
    assert!(cx.debug_bounds("library-Recently added").is_none());
    click(cx, "library-sort");
    cx.simulate_keystrokes("b enter");
    assert!(cx.debug_bounds("library-sort-size").is_some());
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn import_review_preserves_the_reference_controls_and_fold(cx: &mut TestAppContext) {
    let mut context = linux_fonts(cx);
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(&mut context);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let rx = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            scan_fixture(s, cx)
        })
    });
    cx.run_until_parked();
    let status = cx.debug_bounds("detail-status").unwrap();
    assert_eq!(status.size.width, px(320.));
    assert!((f32::from(status.top()) - 400.).abs() <= 1., "{status:?}");
    assert_eq!(
        cx.debug_bounds("import-include").unwrap().size.width,
        px(15.)
    );
    assert_eq!(
        cx.debug_bounds("import-commit").unwrap().size.height,
        px(38.)
    );
    click(cx, "detail-status");
    let option = cx.debug_bounds("status-Completed").unwrap();
    assert!(
        option.contains(&gpui::point(px(614.), px(504.))),
        "{option:?}"
    );
    cx.simulate_keystrokes("c o enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("status-Completed").is_none());
    click(cx, "import-fold");
    assert!(cx.debug_bounds("detail-status").is_none());
    let panel = cx.debug_bounds("modal-panel").unwrap();
    assert!(
        (f32::from(panel.size.height) - 202.).abs() <= 1.,
        "{panel:?}"
    );
    click(cx, "import-fold");
    click(cx, "import-commit");
    let super::Command::Import(books, None, false) = rx.try_recv().unwrap().0 else {
        panic!()
    };
    assert_eq!(books[0].book.meta.status.to_lowercase(), "completed");
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn import_description_resize_stays_with_the_pointer_as_the_dialog_recenters(
    cx: &mut TestAppContext,
) {
    use gpui::{MouseButton::Left, point};
    let mut context = linux_fonts(cx);
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = app(&mut context);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let _rx = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, d.path());
            scan_fixture(s, cx)
        })
    });
    cx.run_until_parked();
    let start = point(px(1106.), px(554.));
    cx.update(|w, cx| w.simulate_mouse_move(start, cx));
    cx.simulate_mouse_down(start, Left, Default::default());
    for i in 1..=18 {
        cx.simulate_mouse_move(
            start + point(px(0.), px((82 * i / 18) as f32)),
            Left,
            Default::default(),
        );
        advance_frame(cx, 16);
    }
    cx.simulate_mouse_up(point(px(1106.), px(636.)), Left, Default::default());
    cx.run_until_parked();
    let h = cx.debug_bounds("detail-description").unwrap().size.height;
    assert!(
        (f32::from(h) - 238.).abs() <= 4.,
        "description height {h:?}"
    );
    assert!(cx.debug_bounds("import-include").unwrap().bottom() < px(701.));
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn import_fold_interpolates_and_reverses_from_the_visible_height(cx: &mut TestAppContext) {
    let mut context = linux_fonts(cx);
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = app(&mut context);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let _rx = cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, d.path());
            s.settings.animations = library::Animations::Clean;
            scan_fixture(s, cx)
        })
    });
    cx.run_until_parked();
    let height = |cx: &mut VisualTestContext| cx.debug_bounds("modal-panel").unwrap().size.height;
    advance_frame(cx, 400);
    let expanded = height(cx);
    click(cx, "import-fold");
    advance_frame(cx, 125);
    let middle = height(cx);
    assert!(middle > px(203.) && middle < expanded, "{middle:?}");
    click(cx, "import-fold");
    assert!((height(cx) - middle).abs() < px(2.));
    advance_frame(cx, 120);
    assert!(height(cx) > middle && height(cx) < expanded);
    advance_frame(cx, 200);
    assert!((height(cx) - expanded).abs() < px(2.));
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn search_panels_keep_the_reference_locations_and_restore_focus(cx: &mut TestAppContext) {
    let mut context = linux_fonts(cx);
    let (view, cx) = app(&mut context);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| view.update(cx, search_fixture));
    cx.run_until_parked();
    click(cx, "query");
    click(cx, "search-filters");
    for (name, x, y) in [
        ("filter-Manga", 145., 205.),
        ("filter-Action", 150., 326.),
        ("filter-Tragedy", 314., 449.),
        ("filters-done", 483., 504.),
    ] {
        let b = cx.debug_bounds(name).unwrap();
        assert!(b.contains(&gpui::point(px(x), px(y))), "{name} {b:?}");
    }
    let panel = cx.debug_bounds("search-menu").unwrap();
    assert_eq!(panel.size.width, px(480.));
    assert!(
        (f32::from(panel.size.height) - 375.).abs() <= 1.,
        "{panel:?}"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("filter-Manga").is_none());
    assert!(cx.debug_bounds("search-sources").is_some());
    click(cx, "search-sources");
    let panel = cx.debug_bounds("search-menu").unwrap();
    assert!(
        (f32::from(panel.size.height) - 249.).abs() <= 1.,
        "{panel:?}"
    );
    click(cx, "source-1");
    click(cx, "source-row-0");
    click(cx, "sources-done");
    cx.update(|_, cx| assert_eq!(view.read(cx).settings.search_excluded_sources, ["Second"]));
}

#[gpui::test]
fn changing_search_sources_saves_immediately_and_reuses_only_the_submitted_query(
    cx: &mut TestAppContext,
) {
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            search_fixture(s, cx)
        })
    });
    cx.run_until_parked();
    click(cx, "query");
    cx.simulate_input("Not submitted");
    click(cx, "search-sources");
    click(cx, "source-row-0");
    let super::Command::Settings(settings) = rx.try_recv().unwrap().0 else {
        panic!("settings")
    };
    assert_eq!(settings.search_excluded_sources, ["First"]);
    assert!(rx.is_empty());
    click(cx, "sources-done");
    let super::Command::Search(_, query) = rx.try_recv().unwrap().0 else {
        panic!("search")
    };
    assert_eq!(query, "Test");
    cx.update(|_, cx| {
        assert_eq!(
            view.read(cx).query.read(cx).value().as_ref(),
            "Not submitted"
        )
    });
}

#[gpui::test]
fn search_clears_results_only_on_submit_and_blocks_clicks_through_the_menu(
    cx: &mut TestAppContext,
) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| view.update(cx, search_fixture));
    cx.run_until_parked();
    click(cx, "query");
    cx.simulate_input("Sky");
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| view.read(cx).finder.submitted.clone()),
        "Test"
    );
    cx.simulate_input("Leave these results alone");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert!(view.read(cx).query.read(cx).value().is_empty());
        assert_eq!(view.read(cx).finder.submitted, "Test");
    });
    click(cx, "query");
    click(cx, "search-sources");
    cx.simulate_click(gpui::point(px(760.), px(413.)), Default::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("source-input").is_none());
    assert!(cx.update(|_, cx| view.read(cx).page == Page::Search));
    click(cx, "query");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.update(|_, cx| view.read(cx).finder.submitted.is_empty()));
}

// GPUI synthesizes a focused button's click on key release.
// simulate_keystrokes provides the key-down half only.
fn press_keys(cx: &mut VisualTestContext, keys: &str) {
    for key in keys.split_ascii_whitespace() {
        cx.simulate_keystrokes(key);
        let keystroke =
            cx.update(|_, cx| gpui::Keystroke::parse_with_os(key, cx.platform_info().os).unwrap());
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
    }
}

#[gpui::test]
fn keyboard_search_starts_ready_and_shortcuts_select_the_existing_query(cx: &mut TestAppContext) {
    use gpui::Focusable;
    let (view, cx) = app(cx);
    let focused_query = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let state = view.read(cx).query.read(cx);
            assert!(
                state.focus_handle(cx).is_focused(window),
                "expected query focus"
            );
            state.selected_value().to_string()
        })
    };
    assert_eq!(focused_query(cx), "");
    cx.simulate_input("Sky Garden");
    press_keys(cx, "enter");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| view.read(cx).finder.submitted.clone()),
        "Sky Garden"
    );
    click(cx, "dock-Library");
    press_keys(cx, "/");
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Search);
    assert_eq!(focused_query(cx), "Sky Garden");
    cx.simulate_input("Shelf");
    press_keys(cx, "/");
    press_keys(cx, "ctrl-k");
    cx.run_until_parked();
    assert_eq!(focused_query(cx), "Shelf/");
    click(cx, "dock-Tasks");
    press_keys(cx, "cmd-k");
    cx.run_until_parked();
    assert_eq!(focused_query(cx), "Shelf/");
}

#[gpui::test]
fn keyboard_search_tabs_between_the_query_menus_and_submit(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| view.update(cx, search_fixture));
    cx.run_until_parked();
    click(cx, "query");
    cx.simulate_input("Find this");
    press_keys(cx, "tab tab enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("filter-Manga").is_some());
    press_keys(cx, "escape tab enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("source-1").is_some());
    press_keys(cx, "escape tab enter");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| view.read(cx).finder.submitted.clone()),
        "Find this"
    );
}

#[gpui::test]
fn keyboard_dock_wraps_before_the_query_and_keeps_focus_after_navigation(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    click(cx, "query");
    for page in [
        Page::Settings,
        Page::Tasks,
        Page::Export,
        Page::Library,
        Page::Search,
    ] {
        press_keys(cx, "shift-tab enter");
        assert_eq!(cx.update(|_, cx| view.read(cx).page), page);
    }
}

#[gpui::test]
fn keyboard_search_obeys_unsaved_reader_changes(cx: &mut TestAppContext) {
    use gpui::Focusable;
    let (view, cx) = app(cx);
    cx.update(|_, cx| view.update(cx, |s, _| add_readers(s)));
    click(cx, "dock-Settings");
    click(cx, "Color");
    press_keys(cx, "ctrl-k");
    assert!(cx.debug_bounds("reader-keep").is_some());
    press_keys(cx, "escape");
    assert!(cx.debug_bounds("reader-keep").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Settings);
    press_keys(cx, "ctrl-k");
    click(cx, "reader-discard");
    cx.update(|w, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Search);
        assert!(s.query.read(cx).focus_handle(cx).is_focused(w));
        assert!(!s.settings.device_profile().color);
    });
}

#[gpui::test]
fn keyboard_chapter_cursor_follows_sorted_rows_and_respects_text_fields(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.picked.clear();
            cx.notify();
        })
    });
    cx.run_until_parked();
    let picked = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| view.read(cx).picked.iter().copied().collect::<Vec<_>>())
    };
    press_keys(cx, "down down space");
    assert_eq!(picked(cx), [3]);
    assert_eq!(
        cx.debug_bounds("chapter-cursor").unwrap().center().y,
        cx.debug_bounds("chapter-row-3").unwrap().center().y
    );
    press_keys(cx, "end down space home space");
    assert_eq!(picked(cx), [0, 3, 4]);
    click(cx, "chapter-filter");
    press_keys(cx, "down end space");
    assert_eq!(picked(cx), [0, 3, 4]);
    press_keys(cx, "escape");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Chapters);
    assert_eq!(picked(cx), [0, 3, 4]);
    press_keys(cx, "escape");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Search);
}

#[gpui::test]
fn keyboard_chapter_cursor_reaches_the_virtual_ends_without_selecting_on_move(
    cx: &mut TestAppContext,
) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            let data = planner_listing(1000);
            s.start_series("Large".into(), data.sources, Page::Chapters);
            s.chapters = data.requests;
            s.series.merged = data.merged;
            s.sort_chapters(cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("chapter-row-0").is_none());
    for (key, selector) in [
        ("up", "chapter-row-0"),
        ("home", "chapter-row-999"),
        ("end", "chapter-row-0"),
        ("up", "chapter-row-1"),
    ] {
        press_keys(cx, key);
        let marker = cx.debug_bounds("chapter-cursor").unwrap();
        let row = cx.debug_bounds(selector).unwrap();
        let table = cx.debug_bounds("chapter-table").unwrap();
        assert_eq!(marker.center().y, row.center().y);
        assert!(marker.top() >= cx.debug_bounds("chapter-head").unwrap().bottom());
        assert!(marker.bottom() <= table.bottom());
        assert!(cx.update(|_, cx| view.read(cx).picked.is_empty()));
    }
}

#[gpui::test]
fn keyboard_download_plan_skips_locked_rows_and_visits_only_open_series(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.tx = tx;
            let other = s.db.add_saved("Other", vec![], &s.settings.conversion, 1);
            s.go(Page::Library);
            s.open_download_plan(vec![s.book.clone(), other]);
            let (super::Command::PlanChapters(generation, ids), _) = rx.try_recv().unwrap() else {
                panic!()
            };
            for id in ids {
                s.handle(
                    super::Event::PlanChapters(generation, id, Ok(planner_listing(5))),
                    cx,
                );
            }
            cx.notify();
        })
    });
    cx.run_until_parked();
    press_keys(cx, "down");
    assert!(cx.debug_bounds("chapter-cursor").is_none());
    click(cx, "plan-toggle-0");
    press_keys(cx, "home space");
    let picked = |cx: &mut VisualTestContext, i| {
        cx.update(|_, cx| {
            let s = view.read(cx);
            s.planner
                .grid(i, s)
                .unwrap()
                .picked
                .iter()
                .copied()
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(picked(cx, 0), [1, 2]);
    press_keys(cx, "end space");
    assert_eq!(picked(cx, 0), [2]);
    click(cx, "plan-toggle-1");
    press_keys(cx, "down space");
    assert_eq!(picked(cx, 1), [4]);
    press_keys(cx, "up space");
    assert_eq!(picked(cx, 0), [1, 2]);
}

#[gpui::test]
fn chapter_listing_distinguishes_waiting_empty_partial_and_missing_sources(
    cx: &mut TestAppContext,
) {
    use super::Event;
    let (view, cx) = app(cx);
    let (tx, _rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tx = tx;
            online_series(s, cx);
            s.db.series[0].chapter_total = Some(2030);
            s.open_chapters(s.title.clone(), s.chapter_sources.clone(), false);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("chapter-loading").is_some());
    assert!(cx.debug_bounds("long-series-note").is_some());
    assert!(cx.debug_bounds("chapter-head").is_none());
    let receive = |cx: &mut VisualTestContext, result| {
        cx.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.handle(Event::Chapters(s.series.generation, result), cx);
                cx.notify()
            })
        });
        cx.run_until_parked();
    };
    receive(cx, Ok(planner_listing(0)));
    assert!(cx.debug_bounds("chapter-loading").is_none());
    assert!(cx.debug_bounds("chapter-head").is_some());
    assert!(cx.debug_bounds("chapters-empty").is_some());
    assert!(cx.debug_bounds("chapter-filter").is_some());
    let mut partial = planner_listing(5);
    partial.sources.push(Default::default());
    partial.unreachable = 1;
    partial.requests.remove(2);
    partial.merged.remove(2);
    receive(cx, Ok(partial));
    let banner = cx.debug_bounds("unreachable-sources").unwrap();
    assert!(banner.bottom() <= cx.debug_bounds("chapter-filter").unwrap().top());
    assert!(cx.debug_bounds("chapter-gaps").is_some());
    click(cx, "chapter-filter");
    cx.simulate_input("none");
    cx.run_until_parked();
    assert!(cx.debug_bounds("chapters-empty").is_some());
    click(cx, "chapter-range");
    cx.simulate_input("abc");
    click(cx, "chapter-select");
    let error = cx.debug_bounds("series-range-error").unwrap();
    assert!(error.bottom() <= cx.debug_bounds("chapter-head").unwrap().top());
    click(cx, "chapter-range");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("1");
    click(cx, "chapter-select");
    assert!(cx.debug_bounds("series-range-error").is_none());
    click(cx, "clear-chapter-filter");
    assert!(cx.debug_bounds("chapters-empty").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).picked.len()), 1);
    let mut unavailable = planner_listing(0);
    unavailable.unreachable = 1;
    receive(cx, Ok(unavailable));
    assert!(cx.debug_bounds("chapter-head").is_none());
    assert!(cx.debug_bounds("downloaded-row-0").is_some());
    assert!(
        cx.debug_bounds("downloaded-row-1").is_some(),
        "queued chapters stay visible"
    );
    click(cx, "downloaded-delete-0");
    assert!(cx.debug_bounds("keep-picked").is_some());
    click(cx, "keep-picked");
    receive(cx, Err(anyhow::anyhow!("Engine unavailable")));
    assert!(cx.debug_bounds("chapters-failed").is_some());
    assert!(cx.debug_bounds("downloaded-row-0").is_some());
    let mut unlinked = planner_listing(0);
    unlinked.sources.clear();
    receive(cx, Ok(unlinked));
    assert!(cx.debug_bounds("downloaded-row-0").is_some());
    click(cx, "find-more-chapters");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Search);
        assert_eq!(s.finder.submitted, "North");
        assert_eq!(s.query.read(cx).value(), "North");
    });
}

#[gpui::test]
fn series_toolbar_exports_all_saved_chapters_even_when_one_is_selected(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, temp.path());
            let book = &mut s.db.series[0];
            book.imported = None;
            book.chapters.push(library::DownloadedChapter {
                key: "chapter-2".into(),
                number: Some(2.),
                name: "Second".into(),
                pages: 1,
                ..Default::default()
            });
            s.select(s.book.clone());
            s.picked.insert(0);
            cx.notify()
        })
    });
    cx.run_until_parked();
    click(cx, "export-chapters");
    cx.update(|_, cx| {
        let s = view.read(cx);
        assert_eq!(s.page, Page::Export);
        assert_eq!(s.export_keys.len(), 2);
    });
}

fn in_modal(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.context_stack().iter().any(|c| c.contains("Modal")))
}

#[gpui::test]
fn confirmation_keeps_tab_and_shortcuts_inside_and_returns_focus(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.tx = tx;
        })
    });
    cx.run_until_parked();
    click(cx, "delete-picked");
    assert!(in_modal(cx));
    press_keys(cx, "/ ctrl-k");
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Chapters);
    assert!(cx.debug_bounds("keep-picked").is_some());
    press_keys(cx, "tab");
    let keep = cx.update(|w, cx| w.focused(cx).unwrap());
    assert!(in_modal(cx));
    press_keys(cx, "shift-tab");
    let delete = cx.update(|w, cx| w.focused(cx).unwrap());
    assert_ne!(keep, delete);
    assert!(in_modal(cx));
    press_keys(cx, "tab tab tab");
    assert_eq!(cx.update(|w, cx| w.focused(cx).unwrap()), keep);
    press_keys(cx, "enter");
    assert!(!in_modal(cx));
    assert!(cx.debug_bounds("keep-picked").is_none());
    assert!(rx.is_empty());
    press_keys(cx, "down");
    assert!(cx.debug_bounds("chapter-cursor").is_some());
    click(cx, "delete-picked");
    press_keys(cx, "tab tab escape");
    assert!(!in_modal(cx));
    assert!(rx.is_empty());
}

#[gpui::test]
fn quit_prompt_is_keyboard_accessible_over_another_confirmation(cx: &mut TestAppContext) {
    let (view, cx) = app(cx);
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            online_series(s, cx);
            s.downloading = true;
        })
    });
    cx.run_until_parked();
    click(cx, "delete-picked");
    press_keys(cx, "tab");
    let keep = cx.update(|w, cx| w.focused(cx).unwrap());
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    assert!(cx.debug_bounds("quit-anyway").is_some());
    press_keys(cx, "tab enter");
    assert!(cx.debug_bounds("quit-anyway").is_none());
    assert!(cx.debug_bounds("keep-picked").is_some());
    assert_eq!(cx.update(|w, cx| w.focused(cx).unwrap()), keep);
    press_keys(cx, "space");
    assert!(cx.debug_bounds("keep-picked").is_none());
    assert!(!cx.update(|_, cx| view.read(cx).flag.is_cancelled()));
}

#[gpui::test]
fn poster_press_keeps_its_slot_and_menu_does_not_pin_hover(cx: &mut TestAppContext) {
    use gpui::MouseButton::Left;
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.db.add_saved("Later", vec![], &s.settings.conversion, 5);
            s.go(Page::Library);
            s.started -= std::time::Duration::from_secs(4);
            s.settings.animations = library::Animations::Clean;
            cx.notify();
        })
    });
    cx.run_until_parked();
    let poster = |cx: &mut VisualTestContext| cx.debug_bounds("poster-0").unwrap();
    let first = poster(cx);
    let next = cx.debug_bounds("poster-1").unwrap();
    hover_poster(cx, 0);
    advance_frame(cx, 0);
    advance_frame(cx, 510);
    assert_eq!(poster(cx).top(), first.top() - px(7.));
    let menu = cx.debug_bounds("more-0").unwrap().center();
    cx.simulate_mouse_down(menu, Left, Default::default());
    advance_frame(cx, 0);
    advance_frame(cx, 320);
    let held = poster(cx);
    assert!((held.center().y - first.center().y + px(3.)).abs() <= px(1.));
    assert!((held.size.width - first.size.width * 0.99).abs() <= px(1.));
    assert_eq!(cx.debug_bounds("poster-1").unwrap(), next);
    cx.simulate_mouse_up(menu, Left, Default::default());
    cx.run_until_parked();
    cx.update(|w, cx| w.simulate_mouse_move(gpui::point(px(8.), px(800.)), cx));
    advance_frame(cx, 0);
    advance_frame(cx, 510);
    assert_eq!(poster(cx), first);
    assert!(
        cx.debug_bounds("more-0").is_some(),
        "menu closed on pointer exit"
    );
    assert!(cx.debug_bounds("check-0").is_none(), "menu pinned hover");
}

#[gpui::test]
fn search_press_releases_outside_without_moving_other_results(cx: &mut TestAppContext) {
    use gpui::MouseButton::Left;
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            search_fixture(s, cx);
            s.started -= std::time::Duration::from_secs(4);
            s.settings.animations = library::Animations::Clean;
            s.motion.results = None;
            cx.notify();
        })
    });
    cx.run_until_parked();
    let result = |cx: &mut VisualTestContext| cx.debug_bounds("result-0").unwrap();
    let first = result(cx);
    let next = cx.debug_bounds("result-1").unwrap();
    cx.update(|w, cx| w.simulate_mouse_move(first.center(), cx));
    advance_frame(cx, 0);
    advance_frame(cx, 300);
    assert_eq!(result(cx).top(), first.top() - px(6.));
    cx.simulate_mouse_down(first.center(), Left, Default::default());
    advance_frame(cx, 0);
    advance_frame(cx, 300);
    let held = result(cx);
    assert!((held.size.width - first.size.width * 0.99).abs() <= px(1.));
    assert!((held.center().y - first.center().y + px(2.)).abs() <= px(1.));
    assert_eq!(cx.debug_bounds("result-1").unwrap(), next);
    let outside = gpui::point(px(4.), px(840.));
    cx.simulate_mouse_up(outside, Left, Default::default());
    cx.update(|w, cx| w.simulate_mouse_move(outside, cx));
    advance_frame(cx, 0);
    advance_frame(cx, 320);
    assert_eq!(result(cx), first);
}

#[gpui::test]
fn poster_actions_animate_with_their_parent_and_keep_a_stable_hit_area(cx: &mut TestAppContext) {
    use gpui::MouseButton::Left;
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    for (name, action, lift) in [
        ("poster-0", "poster-action-0", 7.),
        ("result-0", "save-result-0", 6.),
    ] {
        cx.update(|_, cx| {
            view.update(cx, |s, cx| {
                if name == "poster-0" {
                    sample(s, dir.path());
                    s.go(Page::Library);
                } else {
                    s.go(Page::Search);
                    search_fixture(s, cx);
                    s.motion.results = None;
                }
                s.started -= std::time::Duration::from_secs(4);
                s.settings.animations = library::Animations::Clean;
                cx.notify();
            })
        });
        cx.run_until_parked();
        let card = cx.debug_bounds(name).unwrap();
        let button = cx.debug_bounds(action).unwrap();
        cx.update(|w, cx| w.simulate_mouse_move(button.center(), cx));
        advance_frame(cx, 0);
        advance_frame(cx, 520);
        assert_eq!(
            cx.debug_bounds(name).unwrap().top(),
            card.top() - px(lift),
            "{action} detached from {name}"
        );
        let target = cx.debug_bounds(action).unwrap();
        assert_eq!(target.size, button.size);
        let fill = cx.debug_bounds("card-action-fill").unwrap();
        assert!((fill.size.width - target.size.width * 1.03).abs() <= px(1.));
        cx.simulate_mouse_down(target.center(), Left, Default::default());
        advance_frame(cx, 0);
        advance_frame(cx, 350);
        let pressed = cx.debug_bounds(action).unwrap();
        let fill = cx.debug_bounds("card-action-fill").unwrap();
        // A held Read returns to its base width. The more specific
        // Add to library style contracts another 3% inside the card.
        let held_scale = if name == "poster-0" { 1. } else { 0.97 };
        assert!((fill.size.width - pressed.size.width * held_scale).abs() <= px(1.));
        assert!(
            (cx.debug_bounds(name).unwrap().size.width - card.size.width * 0.99).abs() <= px(1.)
        );
        let outside = gpui::point(px(4.), px(840.));
        cx.simulate_mouse_up(outside, Left, Default::default());
        cx.update(|w, cx| w.simulate_mouse_move(outside, cx));
        advance_frame(cx, 0);
        advance_frame(cx, 525);
        assert_eq!(cx.debug_bounds(action).unwrap(), button);
    }
}

#[gpui::test]
fn an_empty_import_has_no_download_action(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.db.series[0].chapters.clear();
            s.db.add_saved("Saved", vec![], &s.settings.conversion, 2);
            s.go(Page::Library);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("poster-0").is_some());
    assert!(cx.debug_bounds("poster-action-0").is_none());
    assert!(cx.debug_bounds("poster-action-1").is_some());
}

#[gpui::test]
fn pressing_the_tallest_result_keeps_the_row_height(cx: &mut TestAppContext) {
    use gpui::MouseButton::Left;
    let (view, cx) = app(cx);
    for width in [1280., 1350., 1440., 1600., 1920.] {
        cx.simulate_resize(gpui::size(px(width), px(950.)));
        cx.update(|_, cx| {
            view.update(cx, |s, cx| {
                if s.finder.results.is_empty() {
                    search_fixture(s, cx);
                }
                s.started -= std::time::Duration::from_secs(4);
                s.settings.animations = library::Animations::Clean;
                s.motion.results = None;
                cx.notify();
            })
        });
        cx.run_until_parked();
        let card = cx.debug_bounds("result-1").unwrap();
        let neighbor = cx.debug_bounds("result-0").unwrap();
        cx.update(|w, cx| w.simulate_mouse_move(card.center(), cx));
        advance_frame(cx, 0);
        advance_frame(cx, 520);
        cx.simulate_mouse_down(card.center(), Left, Default::default());
        advance_frame(cx, 0);
        for delta in [12, 35, 50, 60, 100, 50] {
            advance_frame(cx, delta);
            assert_eq!(
                cx.debug_bounds("result-0").unwrap(),
                neighbor,
                "result row shifted at width {width}"
            );
        }
        let outside = gpui::point(px(4.), px(840.));
        cx.simulate_mouse_up(outside, Left, Default::default());
        cx.update(|w, cx| w.simulate_mouse_move(outside, cx));
        advance_frame(cx, 0);
        advance_frame(cx, 525);
    }
}

#[gpui::test]
fn keyboard_library_can_select_and_inspect_an_unhovered_poster(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, cx) = app(cx);
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        view.update(cx, |s, cx| {
            sample(s, dir.path());
            s.go(Page::Library);
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, "library-filter");
    press_keys(cx, "tab enter");
    assert!(
        cx.debug_bounds("library-Recently added").is_some(),
        "sort field must receive focus after the filter"
    );
    press_keys(cx, "home down enter");
    assert!(cx.debug_bounds("library-sort-title").is_some());
    assert!(
        cx.debug_bounds("library-Recently added").is_none(),
        "Enter reopened the popup"
    );
    press_keys(cx, "tab space");
    assert!(
        cx.debug_bounds("library-actions").is_some(),
        "checking a poster must not depend on the mouse"
    );
    press_keys(cx, "space");
    assert!(cx.debug_bounds("library-actions").is_none());
    press_keys(cx, "tab enter");
    assert!(cx.debug_bounds("library-Information").is_some());
    press_keys(cx, "tab tab enter");
    assert!(
        cx.debug_bounds("shelf-done").is_some(),
        "information should open from the poster's menu"
    );
    press_keys(cx, "tab enter");
    assert!(cx.debug_bounds("shelf-done").is_none());
    press_keys(cx, "enter");
    assert!(
        cx.debug_bounds("library-Information").is_some(),
        "closing Information restores focus to More"
    );
    press_keys(cx, "escape");
    assert!(cx.debug_bounds("library-Information").is_none());
    assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Library);
}
