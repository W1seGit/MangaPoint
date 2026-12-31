//! Native installed-source list and extension store. Search reads the same
//! health records that the individual and bulk retests update.
use super::{scene::*, *};
use catalog::{Catalog, Extension};
use library::{JsonFile, SourceState};
use sources::{InstalledSource, SourceManager};
use std::path::Path;

pub enum Action {
    List,
    Add(String),
    Install(String),
    Remove(String),
}
pub async fn update_store(
    client: &impl Catalog,
    paths: &library::AppPaths,
    action: Action,
) -> anyhow::Result<(Vec<Extension>, Vec<String>)> {
    let manager = SourceManager::new(client);
    let file = JsonFile::<SourceState>::new(paths.sources_file());
    let mut state = file.load();
    manager.ensure_default_store(&mut state).await?;
    file.save(&state)?;
    let extensions = match action {
        Action::List => None,
        Action::Add(url) => Some(manager.add_store(&mut state, &url).await?),
        Action::Install(pkg) => {
            if let Some(default) = sources::defaults::find_by_pkg(&pkg) {
                manager
                    .answer(&mut state, default.id, library::Choice::Install)
                    .await?;
            } else {
                manager.install_custom(&mut state, &pkg).await?;
            }
            None
        }
        Action::Remove(pkg) => {
            manager.remove(&mut state, &pkg).await?;
            None
        }
    };
    file.save(&state)?;
    let mut extensions = match extensions {
        Some(items) => items,
        None => client.fetch_extensions().await?,
    };
    extensions.sort_by_cached_key(|e| e.name.to_lowercase());
    Ok((extensions, state.custom_stores))
}

pub async fn retest(
    client: &impl Catalog,
    jobs: Vec<(catalog::Source, sources::CheckOptions)>,
    path: &Path,
    events: &Sender<Event>,
) {
    let file = JsonFile::<library::HealthDb>::new(path.to_owned());
    sources::test_many(client, jobs, 3, |source, test| {
        let mut health = file.load();
        health.record_test(&source.id, &source.name, test.clone());
        if let Err(e) = file.save(&health) {
            let _ = events.try_send(Event::Warning(e.to_string()));
        }
        let _ = events.try_send(Event::Tested(source.id.clone(), test.clone()));
    })
    .await;
}

#[derive(Default)]
enum Dialog {
    #[default]
    Closed,
    Recommended,
    Store,
    Remove(String, String),
    Browser,
}
pub struct Manager {
    pub installed: Vec<InstalledSource>,
    pub testing: BTreeSet<String>,
    dialog: Dialog,
    store: Entity<InputState>,
    search: Entity<InputState>,
    language: Entity<InputState>,
    stores: Vec<String>,
    extensions: Vec<Extension>,
    adult: bool,
    shown: Vec<usize>,
    scroll: UniformListScrollHandle,
}
impl Manager {
    pub fn new(window: &mut Window, cx: &mut Context<Point>) -> Self {
        let store =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://…/index.min.json"));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find an extension"));
        let language = cx.new(|cx| InputState::new(window, cx).placeholder("Language code"));
        for input in [&language, &search] {
            cx.subscribe(input, |s, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    s.manager.filter(cx);
                    cx.notify();
                }
            })
            .detach();
        }
        Self {
            store,
            search,
            language,
            installed: vec![],
            testing: Default::default(),
            dialog: Default::default(),
            stores: vec![],
            extensions: vec![],
            adult: false,
            shown: vec![],
            scroll: Default::default(),
        }
    }
    pub fn close(&mut self) {
        self.dialog = Dialog::Closed;
        self.adult = false;
    }
    pub fn showing(&self) -> bool {
        !matches!(self.dialog, Dialog::Closed)
    }
    pub fn receive(&mut self, extensions: Vec<Extension>, stores: Vec<String>, cx: &App) {
        self.extensions = extensions;
        self.stores = stores;
        self.filter(cx);
    }
    fn filter(&mut self, cx: &App) {
        let needle = self.search.read(cx).value().trim().to_lowercase();
        let lang = self.language.read(cx).value().trim().to_lowercase();
        self.shown = self
            .extensions
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                !e.is_installed
                    && (!e.is_nsfw || self.adult)
                    && (lang.is_empty() || e.lang == "all" || e.lang == lang)
                    && (needle.is_empty() || e.name.to_lowercase().contains(&needle))
            })
            .map(|(i, _)| i)
            .collect();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
}
impl Point {
    fn test_sources(&mut self, one: Option<&str>) {
        let jobs: Vec<_> = self
            .manager
            .installed
            .iter()
            .filter(|item| {
                one.is_none_or(|id| id == item.source.id)
                    && !self.manager.testing.contains(&item.source.id)
            })
            .map(|item| {
                (
                    item.source.clone(),
                    sources::CheckOptions {
                        reference_title: item
                            .default
                            .and_then(|d| d.reference_title)
                            .map(str::to_owned),
                        ..Default::default()
                    },
                )
            })
            .collect();
        let ids: Vec<_> = jobs.iter().map(|(s, _)| s.id.clone()).collect();
        if !jobs.is_empty()
            && self
                .tx
                .try_send((Command::Retest(jobs), CancelFlag::new()))
                .is_ok()
        {
            self.manager.testing.extend(ids);
        }
    }
    pub fn sources_view(&self, cx: &Context<Self>) -> Div {
        if !self.installed {
            return col().child(label("Sources")).child("MangaPoint uses Suwayomi to search for and download chapters. The one-time installation downloads about 340 MB. You can also read and convert local books.")
                .child(row().flex_wrap().child(button(cx,"Install the engine",true,|s,_|s.send(Command::Sources(None),"Loading sources…")))
                    .child(button(cx,"Open Library",false,|s,_|s.go(Library))));
        }
        let m = &self.manager;
        let mut list = col().child(
            row()
                .flex_wrap()
                .child(label("Sources"))
                .child(div().flex_1())
                .child(button(cx, "Retest all", false, |s, _| s.test_sources(None)))
                .child(
                    button(cx, "Add sources", true, |s, _| {
                        if s.busy {
                            return;
                        }
                        s.manager.dialog = Dialog::Recommended;
                        s.send(Command::Sources(None), "Loading sources…");
                    })
                    .debug_selector(|| "add-sources".into()),
                ),
        );
        if m.installed.is_empty() {
            list = list
                .child("No installed sources found for your language.")
                .child(button(cx, "Refresh sources", false, |s, _| {
                    s.refresh_search_sources()
                }));
        }
        for (i, item) in m.installed.iter().enumerate() {
            let delay = if i < 16 { 0.14 + 0.035 * i as f32 } else { 0. };
            let progress = ease((self.time() - delay) / 0.36, [0.2, 0.8, 0.2, 1.]);
            let src = &item.source;
            let id = src.id.clone();
            let name = src.name.clone();
            let pkg = item.extension.pkg_name.clone();
            let test = self.finder.health.latest(&src.id);
            let testing = m.testing.contains(&src.id);
            let mut main = col().flex_1().min_w_0().gap_1().child(
                row()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(LIGHT))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.clone()),
                    )
                    .child(src.lang.clone())
                    .when(src.is_nsfw, |r| r.child("18+")),
            );
            if let Some(d) = item.default {
                main = main
                    .child(
                        div()
                            .id("site")
                            .cursor_pointer()
                            .text_xs()
                            .child(d.site)
                            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(d.site))),
                    )
                    .child(div().text_sm().child(d.description));
            }
            if testing {
                main = main.child("Testing…");
            } else if let Some(t) = test {
                let ok = t.verdict == library::Verdict::Pass;
                main = main.child(
                    div()
                        .text_sm()
                        .text_color(rgb(if ok { 0x93bf94 } else { 0xe7b379 }))
                        .child(format!(
                            "{} · Tested {} · {:.1} s",
                            wording::verdict_label(t.verdict),
                            wording::ago(service::now(), t.at),
                            t.total_ms() as f64 / 1000.
                        )),
                );
                if !ok {
                    main = main.child(t.message.clone());
                }
                if t.verdict == library::Verdict::NeedsBrowser && !self.settings.browser_support {
                    main = main.child(button(cx, "Turn on browser support", false, |s, _| {
                        s.manager.dialog = Dialog::Browser
                    }));
                }
            } else {
                main = main.child(div().text_xs().child("Not tested yet"));
            }
            list = list.child(
                row()
                    .id(("source", i))
                    .opacity(progress)
                    .relative()
                    .top(px((1. - progress) * 12.))
                    .p_3()
                    .rounded(px(15.))
                    .bg(rgb(DARK))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .size(px(44.))
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(THIRD))
                            .font_family(PIXEL)
                            .text_size(px(22.))
                            .child(name.chars().take(1).collect::<String>()),
                    )
                    .child(main)
                    .child(
                        button(cx, "Retest", false, move |s, _| s.test_sources(Some(&id)))
                            .debug_selector(move || format!("retest-{i}"))
                            .px_2(),
                    )
                    .child(
                        button(cx, "Remove", false, move |s, _| {
                            s.manager.dialog = Dialog::Remove(pkg.clone(), name.clone())
                        })
                        .debug_selector(move || format!("remove-source-{i}"))
                        .px_2(),
                    ),
            );
        }
        list
    }
    fn store_view(&self, h: f32, cx: &Context<Self>) -> Div {
        let m = &self.manager;
        let list = uniform_list(
            "extensions",
            m.shown.len(),
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let item = s.manager.extensions.get(*s.manager.shown.get(i)?)?;
                        let pkg = item.pkg_name.clone();
                        Some(
                            row()
                                .id(("extension", i))
                                .w_full()
                                .h(px(52.))
                                .px_2()
                                .rounded_lg()
                                .hover(|el| el.bg(rgb(SUB)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(rgb(LIGHT))
                                        .child(item.name.clone()),
                                )
                                .child(item.lang.clone())
                                .when(item.is_nsfw, |el| el.child("18+"))
                                .child(
                                    button(cx, "Install", true, move |s, _| {
                                        if sources::defaults::find_by_pkg(&pkg).is_some_and(|d| {
                                            d.requires == sources::Requires::Browser
                                        }) && !s.settings.browser_support
                                        {
                                            s.manager.dialog = Dialog::Recommended;
                                            s.setup.browser_prompt =
                                                sources::defaults::find_by_pkg(&pkg).map(|d| d.id);
                                        } else {
                                            s.send(
                                                Command::Extensions(Action::Install(pkg.clone())),
                                                "Installing extension…",
                                            );
                                        }
                                    })
                                    .debug_selector(move || format!("install-extension-{i}")),
                                ),
                        )
                    })
                    .collect()
            }),
        )
        .track_scroll(&m.scroll)
        .h(px((h * 0.38).max(110.)));
        col()
            .child(
                div()
                    .text_color(rgb(0xe7b379))
                    .child(sources::defaults::EXTENSION_TRUST_WARNING),
            )
            .children(
                m.stores
                    .iter()
                    .map(|url| div().text_sm().truncate().child(url.clone())),
            )
            .child(
                row()
                    .child(div().flex_1().min_w_0().child(Input::new(&m.store)))
                    .child(button(cx, "Add store", false, |s, cx| {
                        let url = s.manager.store.read(cx).value().to_string();
                        match sources::manager::validate_store_url(&url) {
                            Ok(valid) => s.send(
                                Command::Extensions(Action::Add(valid)),
                                "Adding extension store…",
                            ),
                            Err(err) => s.status = err.to_string(),
                        }
                    })),
            )
            .child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&m.search).cleanable(true)),
                    )
                    .child(div().w(px(154.)).child(Input::new(&m.language)))
                    .child(
                        button(cx, "Show 18+", m.adult, |s, cx| {
                            s.manager.adult ^= true;
                            s.manager.filter(cx);
                        })
                        .debug_selector(|| "show-adult".into()),
                    ),
            )
            .child(quantity(m.shown.len(), "extension"))
            .child(list)
    }
    pub fn source_dialog(&self, h: f32, cx: &Context<Self>) -> Option<Div> {
        let m = &self.manager;
        let mut body = col()
            .id("source-dialog")
            .occlude()
            .rounded(px(22.))
            .bg(rgb(BG))
            .p_5()
            .max_w(relative(0.94))
            .max_h(relative(0.9))
            .overflow_y_scroll();
        let close = button(cx, "Close", false, |s, _| {
            s.manager.close();
            s.setup.browser_prompt = None;
        })
        .debug_selector(|| "sources-close".into());
        match &m.dialog {
            Dialog::Closed => return None,
            Dialog::Remove(pkg, name) => {
                let pkg = pkg.clone();
                body = body
                    .w(px(480.))
                    .child(label("Remove this source?"))
                    .child(format!(
                        "{name} will no longer be searched. You can install it again later."
                    ))
                    .child(
                        row()
                            .justify_end()
                            .child(
                                button(cx, "Keep", false, |s, _| s.manager.close())
                                    .debug_selector(|| "keep-source".into()),
                            )
                            .child(
                                button(cx, "Remove", true, move |s, _| {
                                    if s.busy {
                                        return;
                                    }
                                    s.manager.close();
                                    s.send(
                                        Command::Extensions(Action::Remove(pkg.clone())),
                                        "Removing source…",
                                    );
                                })
                                .debug_selector(|| "confirm-remove-source".into()),
                            ),
                    );
            }
            Dialog::Browser => {
                body = body
                    .w(px(480.))
                    .child(label("Turn on browser support?"))
                    .child("The catalog engine will restart on this computer.")
                    .child(row().justify_end().child(close).child(button(
                        cx,
                        "Enable",
                        true,
                        |s, _| {
                            if s.busy {
                                return;
                            }
                            s.manager.close();
                            s.settings.browser_support = true;
                            s.save();
                            s.refresh_search_sources();
                        },
                    )));
            }
            Dialog::Recommended | Dialog::Store => {
                let store = matches!(m.dialog, Dialog::Store);
                body = body
                    .w(px(800.))
                    .child(
                        row()
                            .justify_between()
                            .child(label("Add sources"))
                            .child(close),
                    )
                    .child(
                        row()
                            .flex_wrap()
                            .child(button(cx, "Recommended", !store, |s, _| {
                                s.manager.dialog = Dialog::Recommended
                            }))
                            .child(
                                button(cx, "From an extension store", store, |s, _| {
                                    if !s.busy {
                                        s.manager.dialog = Dialog::Store;
                                        s.send(
                                            Command::Extensions(Action::List),
                                            "Loading extensions…",
                                        );
                                    }
                                })
                                .debug_selector(|| "extension-store".into()),
                            ),
                    )
                    .when(!self.status.is_empty(), |el| el.child(self.status.clone()))
                    .child(if store {
                        self.store_view(h, cx)
                    } else {
                        self.source_choices(false, h, cx)
                    });
            }
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_center()
                .child(
                    div()
                        .id("dismiss-sources")
                        .occlude()
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x00000099))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.manager.close();
                            s.setup.browser_prompt = None;
                            cx.notify();
                        })),
                )
                .child(body),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, SourceManager, retest, update_store};
    use catalog::fake::{FakeCatalog, chapter};
    use library::{AppPaths, HealthDb, JsonFile, SourceState, Verdict};

    #[test]
    fn custom_store_install_retest_and_remove() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = AppPaths::new(temp.path());
        let client = FakeCatalog::new();
        client.add_extension("extra", "Extra", "en", "extra-en");
        client.add_manga("extra-en", 1, "Reading");
        client.set_chapters(1, vec![chapter(7, 1., 0)]);
        client.set_pages(7, &["page.jpg"]);
        client.set_bytes(
            "page.jpg",
            include_bytes!("../../../docs/screenshots/series.jpg").to_vec(),
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async{
            let url="https://store.example/index.min.json";
            let (all,stores)=update_store(&client,&paths,Action::Add(url.into())).await?;
            assert_eq!(all.len(),1);
            assert_eq!(stores,[url]);
            assert!(update_store(&client,&paths,Action::Add("file:///wrong".into())).await.is_err());
            update_store(&client,&paths,Action::Install("extra".into())).await?;
            let installed=SourceManager::new(&client).installed("en").await?;
            assert_eq!(installed.len(),1);
            let (tx,rx)=async_channel::unbounded();
            retest(&client,vec![(installed[0].source.clone(),Default::default())],&paths.health_file(),&tx).await;
            assert!(matches!(rx.try_recv(),Ok(crate::Event::Tested(_,record)) if record.verdict==Verdict::Pass));
            let health=JsonFile::<HealthDb>::new(paths.health_file()).load();
            assert_eq!(health.latest("extra-en").unwrap().verdict,Verdict::Pass);
            update_store(&client,&paths,Action::Remove("extra".into())).await?;
            assert!(!client.is_installed("extra"));
            let state=JsonFile::<SourceState>::new(paths.sources_file()).load();
            assert!(state.custom_extensions.is_empty());
            assert_eq!(state.custom_stores,[url]);
            Ok(())
        })
    }
}
