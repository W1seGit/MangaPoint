//! Exercise the actual command loop with a fresh profile and no remote services.
use super::*;
use pipeline::{ExportTarget, Grouping, OriginalFormat};

struct Worker {
    tx: Sender<Request>,
    events: Receiver<Event>,
    thread: std::thread::JoinHandle<Result<()>>,
}

impl Worker {
    fn open(paths: &AppPaths) -> Self {
        let (tx, jobs) = async_channel::unbounded();
        let (results, events) = async_channel::unbounded();
        let weak = tx.downgrade();
        let paths = paths.clone();
        let thread =
            std::thread::spawn(move || run(jobs, results, weak, paths, Settings::default()));
        Self { tx, events, thread }
    }

    async fn wait_for(&self, check: impl Fn(&Event) -> bool) -> Event {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let event = self.events.recv().await.expect("worker stopped early");
                if check(&event) {
                    return event;
                }
                match event {
                    Event::Warning(message) => panic!("{message}"),
                    Event::Finished(Err(error)) => panic!("{error:#}"),
                    _ => {}
                }
            }
        })
        .await
        .expect("timed out waiting for the profile worker")
    }

    fn send(&self, job: Command, flag: &CancelFlag) {
        self.tx.try_send((job, flag.clone())).unwrap();
    }

    fn close(self) {
        self.send(Command::Quit, &CancelFlag::new());
        self.thread.join().unwrap().unwrap();
    }
}

fn library_fixture(paths: &AppPaths) -> Result<LibraryDb> {
    let mut db = LibraryDb::default();
    let settings = Settings::default();
    let files = files(paths, &settings);
    for title in ["Sky Garden", "The Night Train", "Almanac"] {
        let id = library::series_id(title);
        for key in ["a", "b"] {
            db.record_chapter(
                title,
                &settings.conversion,
                library::DownloadedChapter {
                    key: key.into(),
                    name: key.into(),
                    pages: 1,
                    ..Default::default()
                },
                0,
            );
            std::fs::create_dir_all(files.chapter_dir(&id, key))?;
            std::fs::write(
                files.page_path(&id, key, 0),
                include_bytes!("../../../docs/screenshots/library.jpg"),
            )?;
        }
    }
    JsonFile::new(paths.library_file()).save(&db)?;
    Ok(db)
}

fn batch(db: &LibraryDb) -> crate::export::Batch {
    let mut books = db.series.clone();
    for book in &mut books {
        book.chapters.retain(|chapter| chapter.key == "b");
    }
    crate::export::Batch {
        books,
        device: device_profiles::phone_original(),
        grouping: Grouping::EveryN(2),
        original: Some(OriginalFormat::Cbz),
    }
}

#[tokio::test]
async fn interrupted_export_saves_selection_before_writing_and_keeps_it_on_close() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let paths = AppPaths::new(temp.path());
    let db = library_fixture(&paths)?;
    let worker = Worker::open(&paths);
    let flag = CancelFlag::new();
    flag.pause();
    let target = ExportTarget::Folder {
        path: temp.path().join("output"),
    };
    worker.send(Command::Export(batch(&db), target.clone()), &flag);
    worker
        .wait_for(|e| matches!(e, Event::ExportStarted(..)))
        .await;
    let saved = std::fs::read(paths.export_job_file());
    flag.cancel();
    flag.resume();
    worker.close();
    let saved = saved.context("export must be recoverable before the first page")?;
    assert_eq!(std::fs::read(paths.export_job_file())?, saved);
    let plan: serde_json::Value = serde_json::from_slice(&saved)?;
    assert_eq!(plan["items"].as_array().unwrap().len(), 3);
    assert_eq!(plan["items"][0]["keys"], serde_json::json!(["b"]));
    assert_eq!(plan["grouping"]["EveryN"], 2);
    assert_eq!(plan["target"], serde_json::to_value(target)?);
    assert_eq!(
        plan["original_format"],
        serde_json::to_value(OriginalFormat::Cbz)?
    );
    // Exercise an actual restart and an explicit resume, not just decoding.
    let restarted = Worker::open(&paths);
    restarted
        .wait_for(|e| matches!(e, Event::ExportPlan(p) if p.items.len() == 3))
        .await;
    restarted.send(Command::ResumeExport(None), &CancelFlag::new());
    let Event::ExportFinished(result) = restarted
        .wait_for(|e| matches!(e, Event::ExportFinished(_)))
        .await
    else {
        unreachable!()
    };
    result?;
    restarted.close();
    assert!(!paths.export_job_file().exists());
    let history = JsonFile::<library::ExportsDb>::new(paths.exports_file()).load();
    assert_eq!(history.records.len(), 3);
    assert!(
        history
            .records
            .iter()
            .all(|r| r.chapter_keys == ["b"] && r.pages == 1)
    );
    Ok(())
}

#[tokio::test]
async fn restoring_skips_finished_chapters_and_resumes_only_on_request() -> Result<()> {
    use mangapoint_desktop_core::export::{SavedExport, SavedExportItem, SavedGrouping};
    let temp = tempfile::tempdir()?;
    let paths = AppPaths::new(temp.path());
    let db = library_fixture(&paths)?;
    let out = temp.path().join("output");
    let mut items: Vec<_> = db
        .series
        .iter()
        .map(|book| SavedExportItem {
            series_id: book.id.clone(),
            keys: vec!["gone".into(), "b".into()],
        })
        .collect();
    items.push(SavedExportItem {
        series_id: "deleted series".into(),
        keys: vec!["old".into()],
    });
    JsonFile::new(paths.export_job_file()).save(&SavedExport {
        items,
        next: 1,
        grouping: SavedGrouping::PerChapter,
        target: Some(ExportTarget::Folder { path: out.clone() }),
        drive: None,
        original_format: Some(OriginalFormat::Cbz),
    })?;
    let worker = Worker::open(&paths);
    let Event::ExportPlan(plan) = worker.wait_for(|e| matches!(e, Event::ExportPlan(_))).await
    else {
        unreachable!()
    };
    assert_eq!(plan.items.len(), 2);
    assert_eq!(plan.next, 0);
    assert_eq!(plan.items[0].series_id, db.series[1].id);
    assert_eq!(plan.items[0].keys, ["b"]);
    assert!(!out.exists());

    let flag = CancelFlag::new();
    flag.pause();
    worker.send(Command::ResumeExport(None), &flag);
    worker
        .wait_for(|e| matches!(e, Event::ExportStarted(..)))
        .await;
    worker.send(
        Command::RemoveExport(db.series[2].id.clone()),
        &CancelFlag::new(),
    );
    worker
        .wait_for(|e| matches!(e, Event::ExportPlan(p) if p.items.len() == 1))
        .await;
    worker.send(
        Command::Read(db.series[0].id.clone(), "b".into()),
        &CancelFlag::new(),
    );
    worker.wait_for(|e| matches!(e, Event::Pages(..))).await;
    assert!(flag.is_paused(), "reading must not resume the conversion");
    flag.resume();
    let Event::ExportFinished(result) = worker
        .wait_for(|e| matches!(e, Event::ExportFinished(_)))
        .await
    else {
        unreachable!()
    };
    result?;
    worker.close();
    assert!(!paths.export_job_file().exists());
    let history = JsonFile::<library::ExportsDb>::new(paths.exports_file()).load();
    assert_eq!(history.records.len(), 1);
    let record = &history.records[0];
    assert_eq!(record.series_id, db.series[1].id);
    assert_eq!(record.chapter_keys, ["b"]);
    assert_eq!(record.pages, 1);
    assert!(std::fs::read_dir(out)?.next().is_some());
    Ok(())
}

#[test]
fn confirm_only_the_drive_actually_shown() -> Result<()> {
    use super::export_jobs::check_destination;
    use pipeline::export::Drive;
    let mount = PathBuf::from("/media/card");
    let drive = |name: &str| Drive {
        name: name.into(),
        mount: mount.clone(),
        total_bytes: 4_000_000_000,
        available_bytes: 0,
    };
    let original = DriveIdentity {
        name: "Reader".into(),
        total_bytes: 4_000_000_000,
    };
    let was = Some(&original);
    assert!(check_destination(&mount, was, None, &[]).is_err());
    assert!(check_destination(&mount, was, None, &[drive("Reader")])?.is_none());
    let (_, current) = check_destination(&mount, was, None, &[drive("Disk")])?.unwrap();
    assert!(check_destination(&mount, was, Some(&current), &[drive("Disk")])?.is_none());
    assert!(check_destination(&mount, was, Some(&current), &[drive("New")])?.is_some());
    Ok(())
}

#[tokio::test]
async fn removing_a_book_stops_its_writer_and_retains_the_rest_of_the_queue() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let paths = AppPaths::new(temp.path());
    let db = library_fixture(&paths)?;
    let worker = Worker::open(&paths);
    let flag = CancelFlag::new();
    flag.pause();
    worker.send(
        Command::Export(
            batch(&db),
            ExportTarget::Folder {
                path: temp.path().join("out"),
            },
        ),
        &flag,
    );
    worker
        .wait_for(|e| matches!(e, Event::ExportStarted(..)))
        .await;
    let id = db.series[0].id.clone();
    worker.send(Command::Delete(vec![id.clone()], false), &CancelFlag::new());
    worker
        .wait_for(|e| matches!(e, Event::Library(books) if books.find(&id).is_none()))
        .await;
    let stopped = flag.is_cancelled();
    worker.close();
    assert!(
        stopped,
        "the active writer must stop before its files are deleted"
    );
    let plan =
        JsonFile::<mangapoint_desktop_core::export::SavedExport>::new(paths.export_job_file())
            .load();
    assert_eq!(plan.items.len(), 2);
    assert_eq!(plan.items[0].series_id, db.series[1].id);
    Ok(())
}

async fn webdav_reader(listener: tokio::net::TcpListener) -> Vec<u8> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    for method in ["HEAD", "MKCOL", "PUT"] {
        let (socket, _) = listener.accept().await.unwrap();
        let mut request = BufReader::new(socket);
        let mut line = String::new();
        request.read_line(&mut line).await.unwrap();
        assert!(
            line.starts_with(&format!("{method} /Comics%20Folder/")),
            "{line}"
        );
        let mut len = 0;
        loop {
            line.clear();
            assert!(request.read_line(&mut line).await.unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some(size) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                len = size.trim().parse().unwrap();
            }
        }
        let mut data = vec![0; len];
        request.read_exact(&mut data).await.unwrap();
        let status = if method == "HEAD" {
            "404 Not Found"
        } else {
            "201 Created"
        };
        request
            .get_mut()
            .write_all(
                format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
        if method == "PUT" {
            return data;
        }
    }
    unreachable!()
}

#[tokio::test]
async fn export_to_usb_folder_and_loopback_wifi_reader() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let paths = AppPaths::new(temp.path());
    let db = library_fixture(&paths)?;
    let mount = temp.path().join("test-usb");
    std::fs::create_dir_all(&mount)?;
    let worker = Worker::open(&paths);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base_url = format!("http://{}", listener.local_addr()?);
    let receiver = tokio::spawn(webdav_reader(listener));
    let folder = String::from("Comics Folder");
    for target in [
        ExportTarget::Device {
            mount: mount.clone(),
            folder: folder.clone(),
        },
        ExportTarget::WebDav {
            base_url,
            folder: folder.clone(),
        },
    ] {
        let mut selection = batch(&db);
        selection.books.truncate(1);
        let expected = match &target {
            ExportTarget::Device { .. } => "safe to unplug.",
            _ => "sent to the reader.",
        };
        let title = selection.books[0].title.clone();
        worker.send(Command::Export(selection, target), &CancelFlag::new());
        let Event::Success(message) = worker
            .wait_for(|e| matches!(e, Event::Success(_) | Event::ExportFinished(_)))
            .await
        else {
            panic!("missing per-series export confirmation")
        };
        assert_eq!(message, format!("{title}: exported 1 file(s). {expected}"));
        let Event::ExportFinished(result) = worker
            .wait_for(|e| matches!(e, Event::ExportFinished(_)))
            .await
        else {
            unreachable!()
        };
        result?;
        assert!(!paths.export_job_file().exists());
    }
    worker.close();
    let received = receiver.await?;
    let file = std::fs::read_dir(mount.join(folder))?
        .next()
        .unwrap()?
        .path();
    assert_eq!(file.extension().unwrap(), "cbz");
    let device = std::fs::read(&file)?;
    assert!(device.starts_with(b"PK"));
    assert_eq!(received.len(), device.len());
    assert!(received.starts_with(b"PK"));
    let history = JsonFile::<library::ExportsDb>::new(paths.exports_file()).load();
    assert_eq!(history.records.len(), 2);
    assert!(
        history.records.iter().all(|r| r.pages == 1
            && r.files.len() == 1
            && r.files[0].bytes == received.len() as u64)
    );
    Ok(())
}
