"""Exercise the persistent queue, multi-file export history and saved conversion presets."""
import json
from pathlib import Path
from runpy import run_path
import time


def seed(profile):
    run_path(str(Path(__file__).with_name("chapters.py")))["seed"](profile)
    saved = profile / "library.json"
    book = json.loads(saved.read_text())["series"][0]
    book.update(chapter_total=24)
    saved.write_text(json.dumps(dict(series=[book])))
    now = 1700000000
    other_title = "Between the sea and the mountains"
    batches = []
    statuses = ["Done", {"Failed": "Temporarily unavailable"}, "Waiting", "Paused", "Waiting"]
    for i, status in enumerate(statuses, start=1):
        requests = [dict(number=j, name=f"Chapter {j}", key=f"c{j}",
                         options=[dict(source_id="1", chapter_id=100000 + j)])
                    for j in (i * 2 - 1, i * 2)]
        batches.append(dict(
            id=i, series_id=book["id"] if i < 5 else "overseas",
            title=book["title"] if i < 5 else other_title,
            requests=requests, plan=[r["key"] for r in requests],
            only_source=None, source_names={"1": "MangaDex"}, status=status,
            summary="Saved both chapters" if i == 1 else None,
            stats=dict(secs=3, pages=10) if i == 1 else None,
            skipped=["Chapter 3 (temporarily unavailable)"] if i == 2 else [],
            failed=["c3"] if i == 2 else [], added_at=now, finished_at=now + 5 if i < 3 else 0,
        ))
    queue = profile / "queue.json"
    queue.write_text(json.dumps(dict(batches=batches, paused=True, next_id=len(batches))))

    out = profile / "local-export"
    out.mkdir()
    parts = []
    for i in range(1, 4):
        path = out / f"Sky Garden part {i:02}.xtc"
        if i != 2:
            path.write_bytes(bytes(range(32)))
        parts.append(dict(path=str(path), bytes=32))
    record = dict(id="sky", series_id=book["id"], title=book["title"], chapters=2, pages=10,
                  format="xtc", files=parts, target=f"folder {out}", settings={},
                  chapter_keys=["c1", "c2"], at=now)
    missing = dict(record, id="sea", series_id="overseas", title=other_title, settings=None,
                   format="cbz", files=[dict(path=str(out / "gone.cbz"), bytes=458)])
    (profile / "exports.json").write_text(json.dumps(dict(records=[missing, record])))
    return batches[2]


def walk(profile, click, type_keys, capture, pixels):
    def read(name):
        return json.loads((profile / f"{name}.json").read_text())

    def snap(label, delay=0.65):
        time.sleep(delay)
        capture(label)

    def step(x, y, label):
        click(x, y)
        snap(label)

    def wait_for(label, check):
        # The original app debounces queue and preset saves.
        for _ in range(70):
            if check():
                return
            time.sleep(0.05)
        raise RuntimeError(f"{profile.name} did not persist {label}")

    def queue(ids, paused=(), retry=False):
        def matches():
            data = read("queue")
            rows = data["batches"]
            if not data["paused"] or [b["id"] for b in rows] != ids:
                return False
            if [b["id"] for b in rows if b["status"] == "Paused"] != list(paused):
                return False
            if retry:
                return rows[2]["plan"] == ["c5", "c6", "c3"] and not rows[1]["failed"]
            return True

        wait_for(f"batches {ids}, set aside {paused}, retry {retry}", matches)

    def history(ids, numbers):
        def matches():
            records = read("exports")["records"]
            if [r["id"] for r in records] != ids:
                return False
            parts = [Path(p["path"]).name for r in records if r["id"] == "sky" for p in r["files"]]
            expected = [f"Sky Garden part {i:02}.xtc" for i in numbers]
            files = sorted(p.name for p in (profile / "local-export").iterdir())
            return parts == expected and files == [p for p in expected if "02." not in p]

        wait_for(f"export history {ids} with parts {numbers}", matches)

    def pages():
        return {p: p.read_bytes() for p in (profile / "offline").rglob("*.img")}

    before = pages()
    click(1317, 863)
    snap("tasks", 1.3)
    step(1184, 402, "prioritized")
    queue([1, 2, 5, 3, 4], [4])
    step(1283, 193, "paused")
    queue([1, 2, 5, 3, 4], [5, 4])
    step(1283, 193, "resumed")
    queue([1, 2, 5, 3, 4], [4])
    step(1365, 193, "removed")
    queue([1, 2, 3, 4], [4])
    step(1150, 415, "retry")
    queue([1, 2, 3, 4], [4], retry=True)
    step(1345, 145, "cancel")
    step(896, 505, "cancelled")
    queue([1, 2])
    step(1301, 201, "delete-downloads")
    type_keys("-k", "Escape")
    snap("kept")
    step(1340, 145, "clear")
    step(892, 505, "cleared")
    queue([])

    step(1375, 346, "preset-menu")
    step(1205, 395, "created")
    wait_for("conversion preset", lambda: (profile / "presets.json").exists()
             and [p["name"] for p in read("presets")["presets"]] == ["Sky Garden"])
    step(1375, 500, "disabled")
    click(382, 520)
    snap("closed")
    history(["sea", "sky"], [1, 2, 3])

    # The random profile directory changes the target label's width.
    # Find the rightmost glyph of the missing file row, next to its size.
    row = pixels(800, 365, 215, 19)
    ink = [i % 215 for i, red in enumerate(row[0::3]) if red > 90]
    if not ink or max(ink) < 80:
        raise RuntimeError("Missing file actions were not aligned on the right")
    x = 800 + max(ink) - 4
    step(x, 375, "forgot")
    history(["sea", "sky"], [1, 3])
    step(x, 335, "delete-file")
    step(899, 507, "deleted")
    history(["sea", "sky"], [3])
    step(1375, 304, "single-menu")
    step(1201, 394, "delete-all")
    step(895, 503, "done")
    history(["sea"], [])
    if pages() != before or len(before) != 11:
        raise RuntimeError("Clearing history changed the downloaded pages or cover")
    return read("presets")


def transfer(profile, click, capture, pixels):
    def snap(label, delay=1.2):
        time.sleep(delay)
        capture(label)

    def saved():
        return [c["key"] for c in json.loads((profile / "library.json").read_text())["series"][0]["chapters"]]

    def wait_for(status, keys):
        for _ in range(100):
            rows = json.loads((profile / "queue.json").read_text())["batches"]
            if len(rows) == 1 and rows[0]["status"] == status and sorted(saved()) == keys:
                return rows[0]
            time.sleep(0.05)
        raise RuntimeError(f"{profile.name} did not reach {status} with {keys}, found {saved()}")

    wait_for("Waiting", ["c1", "c2"])
    click(1317, 863)
    snap("waiting")
    gate = profile / "server-data/fixture-pages.wait"
    gate.touch()
    try:
        click(1195, 144)
        for _ in range(100):
            if gate.with_suffix(".requested").exists():
                break
            time.sleep(0.05)
        else:
            raise RuntimeError("Did not see the request for chapter 6")
        snap("downloading", 1.6)
        # One completed chapter and one of five pages in the second.
        fill = pixels(128, 222, 1112, 10).count(bytes.fromhex("aa8d7e"))
        if not 3700 <= fill <= 4250:
            raise RuntimeError(f"Expected the main progress bar at 60%, got {fill} pixels")
        click(720, 863)
        snap("chip")
        click(1134, 861)
        snap("back-to-tasks")
        click(1280, 199)
        snap("pausing", 0.35)
    finally:
        gate.unlink()
    paused = wait_for("Paused", ["c1", "c2", "c5"])
    if paused["plan"] != ["c6"]:
        raise RuntimeError("Pausing must preserve completed chapters and queue only chapter 6")
    snap("parked", 0.5)
    click(1281, 197)
    wait_for("Done", ["c1", "c2", "c5", "c6"])
    snap("finished", 0.6)
    folder = profile / "offline"
    files = {p.relative_to(folder): p.read_bytes() for p in folder.rglob("*.img")}
    if len(files) != 21:
        raise RuntimeError(f"Expected four chapters and a cover, got {len(files)} files")
    return files
