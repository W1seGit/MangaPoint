//! Edit the metadata of an existing import without changing its storage id.
use super::*;
use pipeline::import::BookMeta;

pub(super) struct Editor {
    id: String,
    fields: Entity<details::Fields>,
    image: Option<Arc<Image>>,
    bytes: Option<Vec<u8>>,
    loading: bool,
}

impl Point {
    pub(super) fn edit_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(book) = self.db.find(&self.book).filter(|b| b.is_imported()) else {
            return;
        };
        let info = book.info.clone().unwrap_or_default();
        let meta = BookMeta {
            title: book.title.clone(),
            description: info.description,
            author: info.author,
            artist: info.artist,
            status: info.status,
            genres: info.genres,
            ..Default::default()
        };
        let fields = details::Fields::new(&meta, true, window, cx);
        let title = fields.read(cx).title.clone();
        cx.subscribe(&title, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.series.local.editor = Some(Editor {
            id: book.id.clone(),
            fields,
            image: None,
            bytes: None,
            loading: false,
        });
        self.series.outer.set_offset(Default::default());
        cx.notify();
    }

    pub fn finish_details(&mut self, id: &str, cx: &mut Context<Self>) {
        if self
            .series
            .local
            .editor
            .as_ref()
            .is_some_and(|editor| editor.id == id)
        {
            self.close_details(cx);
        }
        if self.book == id
            && let Some(book) = self.db.find(id)
        {
            self.title.clone_from(&book.title);
            self.series.cover = None;
        }
    }
    fn close_details(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.series.local.editor.take() {
            if let Some(image) = editor.image {
                ImageSource::from(image).remove_asset(cx);
            }
            self.series.outer.set_offset(Default::default());
            self.focus_page = true;
            cx.notify();
        }
    }
    pub fn dismiss_details(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(editor) = &self.series.local.editor else {
            return false;
        };
        if !editor.fields.update(cx, |f, cx| f.dismiss(cx)) {
            self.close_details(cx);
        }
        true
    }
    fn store_details(&mut self, cx: &App) {
        let Some(editor) = &self.series.local.editor else {
            return;
        };
        if self.busy || editor.loading {
            return;
        }
        let mut meta = BookMeta::default();
        editor.fields.read(cx).write_to(&mut meta, cx);
        if !meta.title.is_empty() {
            self.send(
                Command::EditDetails(editor.id.clone(), Box::new(meta), editor.bytes.clone()),
                "Saving details…",
            );
        }
    }
    fn change_cover(&mut self, first: bool, cx: &mut Context<Self>) {
        let Some(editor) = self.series.local.editor.as_mut() else {
            return;
        };
        if editor.loading {
            return;
        }
        let Some(book) = self.db.find(&editor.id) else {
            return;
        };
        editor.loading = true;
        let marker = editor.fields.entity_id();
        let source = first.then(|| {
            (
                service::files(&service::paths(), &self.settings),
                book.id.clone(),
            )
        });
        cx.spawn(async move |view, cx| {
            let result = if let Some((files, id)) = source {
                Some(
                    cx.background_executor()
                        .spawn(async move {
                            let path = import_rules::first_imported_page(&files, &id)?;
                            imports::read_cover(&path)
                        })
                        .await,
                )
            } else {
                imports::pick_cover(cx).await
            };
            let _ = view.update(cx, |s, cx| {
                let Some(editor) = s
                    .series
                    .local
                    .editor
                    .as_mut()
                    .filter(|d| d.fields.entity_id() == marker)
                else {
                    return;
                };
                editor.loading = false;
                match result {
                    Some(Some(bytes)) => {
                        if let Some(old) = editor.image.replace(imports::thumbnail(&bytes)) {
                            ImageSource::from(old).remove_asset(cx);
                        }
                        editor.bytes = Some(bytes);
                    }
                    Some(None) => s.problem("This picture could not be used as a cover."),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn detail_editor(&self, cx: &Context<Self>) -> Option<Div> {
        let editor = self.series.local.editor.as_ref()?;
        let book = self.db.find(&editor.id)?;
        let cover = editor
            .image
            .clone()
            .map(ImageSource::from)
            .or_else(|| {
                book.info.as_ref().filter(|info| info.has_cover).map(|_| {
                    service::files(&service::paths(), &self.settings)
                        .cover_path(&book.id)
                        .into()
                })
            })
            .map(illustrations::cover)
            .unwrap_or_else(illustrations::placeholder);
        let image = div()
            .w(px(84.))
            .h(px(126.))
            .rounded(px(6.))
            .bg(rgb(SUB))
            .flex_none()
            .child(
                cover
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .rounded(px(6.)),
            );
        let actions = row()
            .gap_2()
            .flex_wrap()
            .flex_1()
            .min_w_0()
            .child(
                button_base(cx, "detail-cover-file", false, |s, cx| {
                    s.change_cover(false, cx)
                })
                .gap_2()
                .text_size(px(13.05))
                .font_weight(FontWeight::MEDIUM)
                .child(icon("image", INK, 14.))
                .child("Choose a picture…"),
            )
            .child(
                button_base(cx, "detail-first-page", false, |s, cx| {
                    s.change_cover(true, cx)
                })
                .debug_selector(|| "detail-first-page".into())
                .text_size(px(13.05))
                .font_weight(FontWeight::MEDIUM)
                .child(if editor.loading {
                    "Loading…"
                } else {
                    "Use the first page"
                }),
            );
        let enabled = !self.busy
            && !editor.loading
            && !editor
                .fields
                .read(cx)
                .title
                .read(cx)
                .value()
                .trim()
                .is_empty();
        let form = col()
            .gap(px(12.))
            .w_full()
            .max_w(px(760.))
            .flex_none()
            .mt_1()
            .child(editor.fields.clone())
            .child(
                col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(11.6))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0x817f7f))
                            .line_height(px(14.))
                            .child("Cover"),
                    )
                    .child(row().gap(px(14.)).items_end().child(image).child(actions)),
            )
            .child(
                row()
                    .mt_1()
                    .gap(px(10.))
                    .child(
                        button_base(cx, "save-details", true, |s, cx| s.store_details(cx))
                            .debug_selector(|| "save-details".into())
                            .px(px(18.))
                            .h(px(38.))
                            .gap_2()
                            .when(!enabled, |e| e.opacity(0.45).cursor_default())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(13.775))
                            .child(icon("save", DARK, 15.))
                            .child("Save"),
                    )
                    .child(
                        button_base(cx, "cancel-details", false, |s, cx| s.close_details(cx))
                            .debug_selector(|| "cancel-details".into())
                            .px(px(18.))
                            .h(px(38.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(13.775))
                            .bg(rgba(0))
                            .text_color(rgb(0x817f7f))
                            .child("Cancel"),
                    ),
            );
        Some(
            col()
                .gap_0()
                .flex_none()
                .w_full()
                .child(
                    label("Edit details")
                        .text_size(px(26.1))
                        .line_height(px(34.)),
                )
                .child(form),
        )
    }
}
