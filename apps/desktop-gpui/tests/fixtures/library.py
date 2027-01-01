"""Compare interactions on a library containing an imported and a downloaded title."""
import json
from pathlib import Path
from runpy import run_path
import time


def seed(profile, seed_import):
    saved = profile / "library.json"
    seed_import(profile, pages=5)
    book = json.loads(saved.read_text())["series"][0]
    book.update(added_at=1700000300, updated_at=1700000300)
    run_path(str(Path(__file__).with_name("chapters.py")))["seed"](profile)
    online = json.loads(saved.read_text())["series"][0]
    online.update(chapter_total=24)
    saved.write_text(json.dumps(dict(series=[book, online])))


def files(folder):
    return {p.relative_to(folder): p.read_bytes() for p in folder.rglob("*") if p.is_file()}


def walk(name, profile, click, type_keys, capture, check, pixels, hold):
    saved = profile / "library.json"
    folder = profile / "offline"
    imported = files(folder / "my-import")
    downloaded = files(folder / "sky-garden-7a30c43b")
    if len(imported) != 21 or len(downloaded) != 11:
        raise RuntimeError("Expected both disposable series and all their page files")

    def snap(label, delay=0.85):
        time.sleep(delay)
        capture(label)

    def menu():
        click(451, 249)
        time.sleep(0.85)

    def dismiss():
        type_keys("-k", "Escape")
        time.sleep(0.6)

    def verify(stage):
        library = {b["id"]: b for b in json.loads(saved.read_text())["series"]}
        if files(folder / "my-import") != imported or len(library["my-import"]["chapters"]) != 4:
            raise RuntimeError(f"{stage} changed files or chapters of the import")
        book = library.get("sky-garden-7a30c43b")
        if stage == "removed":
            if book is not None or (folder / "sky-garden-7a30c43b").exists():
                raise RuntimeError("Removal left a library entry or downloaded files")
        elif stage == "deleted":
            if book is None or book.get("chapters") or book["info"].get("has_cover"):
                raise RuntimeError("Deleting the last chapter must clear artwork and keep the series")
            if (folder / book["id"]).exists():
                raise RuntimeError("Deleting the last chapter did not release the folder")
        elif book is None or files(folder / book["id"]) != downloaded or len(book["chapters"]) != 2:
            raise RuntimeError("Dismissing a confirmation changed the saved chapters")

    def card_bounds():
        # Locate the flat top and outer edges of the chapter counter.
        data = pixels(16, 160, 252, 60)
        color = bytes.fromhex("45362e")
        def matches(x, y):
            pos = (252 * y + x) * 3
            return data[pos:pos+3] == color
        top = next(y for y in range(36) if matches(110, y))
        xs = [x for x in range(252) if matches(x, top+21)]
        return 160+top, xs[-1] - xs[0] + 1

    click(720, 863)
    snap("shelf", 1.7)
    check([(138, 355, "46446b"), (377, 350, "793f59")])
    rest, width = card_bounds()
    click(142, 302, "hover")
    snap("over")
    up, _ = card_bounds()
    with hold(142, 302):
        snap("held", 0.45)
        pressed, smaller = card_bounds()
    snap("book", 1.5)
    dismiss()
    time.sleep(1.2)
    click(219, 252)
    # Exercise the post-click transition with the pointer outside the menu.
    click(1010, 710, "hover")
    time.sleep(0.65)
    # WebKit repeatedly toggles :hover when the click-away layer of the
    # transformed poster crosses its bounds. Capture its resting position.
    # In GPUI the menu must stay at rest for the entire sampling interval.
    positions = []
    for _ in range(12):
        top, _ = card_bounds()
        positions.append(top)
        if abs(rest-top) <= 1 and name == "dioxus":
            break
        time.sleep(0.06)
    capture("menu")
    check([(70, 306, "161210")])
    opened = positions[-1]
    steady = name == "dioxus" or max(positions) == min(positions)
    if not (5 <= rest - up <= 9 and up < pressed <= rest+1 and
            1 <= width - smaller <= 4 and abs(rest-opened) <= 1 and steady):
        raise RuntimeError(f"Unexpected poster motion {rest=}, {width=}, {up=}, "
                           f"{pressed=}, {smaller=}, {opened=}")
    print(f"Poster rest, hover, held, open: {rest}, {up}, {pressed}, {opened}. "
          f"Width {width} to {smaller}", flush=True)
    dismiss()
    menu()
    click(360, 334)
    snap("information")
    check([(701, 331, "3b2f2a")])
    dismiss()
    menu()
    click(355, 465)
    snap("delete-one")
    check([(701, 352, "3b2f2a")])
    dismiss()
    menu()
    click(360, 510)
    snap("remove-one")
    dismiss()
    verify("cancel")

    click(62, 248)
    snap("import-selected")
    check([(35, 876, "161210"), (331, 861, "1e1916")])
    click(294, 248)
    snap("both-selected")
    check([(331, 861, "45362e")])
    click(1140, 128)
    type_keys("Sky")
    snap("filtered")
    check([(138, 355, "793f59"), (377, 350, "1e1916")])
    click(1140, 128)
    type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", "void")
    snap("none")
    check([(138, 355, "1e1916"), (35, 876, "1e1916")])
    click(1212, 128)
    snap("restored")
    check([(138, 355, "46446b"), (377, 350, "793f59"), (331, 861, "45362e")])
    click(320, 861)
    snap("selection-menu")
    check([(201, 765, "161210")])
    click(208, 774)
    snap("delete-selection")
    check([(701, 343, "3b2f2a")])
    click(848, 514)
    snap("deleted", 1.5)
    verify("deleted")
    check([(138, 355, "46446b"), (377, 350, "1e1916")])
    menu()
    snap("no-downloads")
    click(365, 427)
    snap("remove-saved")
    check([(700, 374, "3b2f2a")])
    click(851, 495)
    snap("removed", 1.6)
    verify("removed")
    check([(138, 355, "46446b"), (377, 350, "1e1916")])
    return imported
