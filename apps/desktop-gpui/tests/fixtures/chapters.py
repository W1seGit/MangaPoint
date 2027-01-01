"""Exercise each source response against a saved book, with the real catalog client."""
import json
from pathlib import Path
from runpy import run_path
import time


def seed(profile):
    page = run_path(str(Path(__file__).with_name("catalog.py")))["page"]
    folder = profile / "offline/sky-garden-7a30c43b"
    folder.mkdir(parents=True)
    (folder / "cover.img").write_bytes(page(0))
    chapters = []
    for i in (1, 2):
        key = f"c{i}"
        (folder / key).mkdir()
        size = 0
        for j in range(1, 6):
            data = page((i + j) % 8)
            (folder / key / f"{j:05}.img").write_bytes(data)
            size += len(data)
        chapters.append(dict(key=key, number=i, name=f"Chapter {i}: The Garden",
                             source_id="1", chapter_id=100000+i, pages=5, bytes=size,
                             downloaded_at=1700000000, quality="Save"))
    sources = [dict(source_id=str(i), source_name=name, manga_id=100*i,
                    lang="en", thumbnail="/cover/0.png")
               for i, name in enumerate(("MangaDex", "MangaFire"), 1)]
    info = dict(description="A train arrives at a mountain garden once every seven years. "
                            "The new station keeper must decide who takes the last ride home.",
                author="R. Hill", artist="N. Park", status="Ongoing", has_cover=True,
                genres=["Adventure", "Fantasy"], source_names=[["1", "MangaDex"]])
    book = dict(id=folder.name, title="Sky Garden", chapters=chapters, info=info,
                sources=sources, chapter_total=2030, added_at=1700000000, updated_at=1700000000)
    (profile / "library.json").write_text(json.dumps(dict(series=[book])))


def exercise(profile, click, type_keys, capture, check, pixels):
    fixture = profile / "server-data/fixture-chapters.json"

    def snap(label, delay=0.65):
        time.sleep(delay)
        capture(label)

    def visit(label, **options):
        fixture.write_text(json.dumps(options))
        click(143, 303)
        snap(label, 1.45)

    def back():
        click(90, 44)
        time.sleep(1.1)

    def require_ink(label, box, minimum):
        area = pixels(*box)
        if sum(value > 96 for value in area[0::3]) < minimum:
            raise RuntimeError(f"{profile.name} missing {label} at {box}")

    click(720, 863)
    time.sleep(0.9)
    visit("waiting", wait=True)
    if not fixture.with_suffix(".waiting").exists():
        raise RuntimeError("Did not reach the slow chapter request")
    check([(50, 365, "1e1916"), (84, 431, "1e1916")])
    require_ink("long series note", (500, 652, 420, 44), 300)
    fixture.unlink()
    snap("loaded", 1.55)
    check([(290, 370, "3b2f2a"), (635, 428, "3b2f2a"), (655, 463, "161210")])
    click(112, 371)
    type_keys("void")
    snap("filtered")
    require_ink("empty table mascot", (670, 466, 96, 110), 1200)
    click(1107, 373)
    type_keys("abc", "-k", "Return")
    snap("invalid")
    error = pixels(36, 390, 600, 28)
    if sum(r > 130 and r > g * 1.32 for r, g in zip(error[0::3], error[1::3])) < 45:
        raise RuntimeError(f"{profile.name} missing the inline range warning")
    click(295, 372)
    snap("cleared")
    check([(650, 454, "3b2f2a"), (771, 486, "161210")])
    require_ink("first chapter row after clearing", (171, 474, 250, 20), 120)
    back()
    visit("gaps", missing=[3, 4, 8, 9, 13], unavailable=[200])
    check([(291, 420, "3b2f2a"), (635, 469, "3b2f2a"), (630, 513, "161210")])
    require_ink("partial response warning", (72, 360, 480, 29), 270)
    require_ink("missing chapter numbers", (834, 737, 250, 48), 100)
    back()
    visit("unavailable", unavailable=[100, 200])
    check([(400, 375, "3b2f2a"), (402, 411, "161210"), (491, 452, "161210")])
    require_ink("on-disk chapter size", (1236, 396, 90, 61), 85)
    click(1371, 414)
    snap("offline-delete")
    type_keys("-k", "Escape")
    snap("offline-keep")
    if profile.name == "native":
        # Cross the dialog boundary backwards, then forwards back onto
        # Keep. Neither global search nor Tab may reach the page behind it.
        click(1371, 414)
        time.sleep(0.45)
        type_keys("-M", "ctrl", "-k", "k", "-m", "ctrl", "-k", "Tab",
                  "-M", "shift", "-k", "Tab", "-m", "shift", "-k", "Tab")
        snap("keep-focus", 0.3)
        type_keys("-k", "Return")
        snap("keep-keyboard")
        check([(400, 375, "3b2f2a"), (402, 411, "161210")])
    back()
    visit("empty", count=0)
    check([(291, 370, "3b2f2a"), (636, 428, "3b2f2a")])
    require_ink("empty list mascot", (670, 466, 96, 110), 1200)
    book, = json.loads((profile / "library.json").read_text())["series"]
    if sorted(c["key"] for c in book["chapters"]) != ["c1", "c2"]:
        raise RuntimeError("Lost a saved chapter when the source failed")
    for chapter in book["chapters"]:
        files = profile / "offline" / book["id"] / chapter["key"]
        if sum(f.stat().st_size for f in files.glob("*.img")) != chapter["bytes"]:
            raise RuntimeError("Chapter file sizes changed while testing source replies")

    # The bottom action opens the same export plan as the series toolbar.
    # Select just chapter 2, but verify both the inclusion defaults and
    # the preview position when entering the editor for the first time.
    back()
    visit("restored")
    click(1107, 373)
    type_keys("2", "-k", "Return")
    snap("one-download")
    check([(192, 851, "aa8d7e")])
    click(200, 862)
    snap("opening-export", 1.45)
    for y in (96, 129):
        if pixels(1113, y, 15, 15).count(bytes.fromhex("aa8d7e")) < 95:
            raise RuntimeError(f"{profile.name} omitted a chapter from the export plan")
    check([(1300, 113, "45362e"), (1148, 128, "161210")])
