"""Drive both real import forms through their private, debug-only inboxes."""
import json
import os
from pathlib import Path
from runpy import run_path
import time
from zipfile import ZipFile, ZipInfo


def comic(profile, title, chapter, count):
    page = run_path(str(Path(__file__).with_name("catalog.py")))["page"]
    path = profile / f"{title}.cbz"
    # A fixed ZIP time and filesystem mtime make the duplicate detection
    # metadata reproducible across profiles built minutes apart.
    with ZipFile(path, "w") as archive:
        for i in range(count):
            archive.writestr(ZipInfo(f"Page {i + 1}.png"), page(i))
        archive.writestr(ZipInfo("ComicInfo.xml"), (
            f"<ComicInfo><Title>{title}</Title><Number>{chapter}</Number>"
            f"<Series>{title}</Series><Writer>R. Hill</Writer><Penciller>N. Park</Penciller>"
            "<Summary>A train arrives at a mountain garden once every seven years.</Summary>"
            "<Genre>Fantasy, Adventure</Genre></ComicInfo>"
        ))
    os.utime(path, (1700000300, 1700000300))
    return path


def read_book(profile):
    saved = profile / "library.json"
    if saved.is_file():
        series = json.loads(saved.read_text())["series"]
        if len(series) == 1:
            return series[0]
        if series:
            raise RuntimeError(f"Unexpected books in {profile.name} import")
    return None


def snapshot(profile, expected):
    """Check the actual database and page files. Only ignore write times and profile roots."""
    for _ in range(45):
        book = read_book(profile)
        if book and [(c["key"], c["pages"]) for c in book["chapters"]] == expected:
            break
        time.sleep(0.1)
    else:
        raise RuntimeError(f"{profile.name} did not save chapters {expected}")
    if book["title"] != "Sky Station" or book["info"]["status"] != "Completed":
        raise RuntimeError(f"{profile.name} lost changes to the review")
    for key in ("added_at", "updated_at"):
        book.pop(key)
    book["info"].pop("saved_at")
    book["imported"].pop("at")
    book["imported"]["books"] = [
        path.removeprefix(f"{profile}/") for path in book["imported"]["books"]
    ]
    for chapter in book["chapters"]:
        chapter.pop("downloaded_at")
    folder = profile / "offline" / book["id"]
    images = {str(path.relative_to(folder)): path.read_bytes() for path in folder.rglob("*.img")}
    files = {"cover.img"} | {
        f"{chapter}/{i:05}.img" for chapter, count in expected for i in range(1, count + 1)
    }
    if images.keys() != files or not all(images.values()):
        raise RuntimeError(f"{profile.name} has missing or stale pages: {images.keys() ^ files}")
    return book, images


def review(profile, click, type_keys, capture, colors, pixels):
    inbox = profile / "inbox"

    def snap(label, delay=0.65):
        time.sleep(delay)
        capture(label)

    def check_tick(included):
        # The white tick covers about 45 pixels at this scale. Thin action
        # icons can look checked but cover fewer than ten.
        rgb = pixels(461, 587, 23, 23)
        white = sum(min(rgb[i:i+3]) > 224 for i in range(0, len(rgb), 3))
        if (included and not 30 <= white <= 60) or (not included and white):
            raise RuntimeError(f"{profile.name} import tick has {white} bright pixels")

    def push(*actions):
        pending = inbox / "pending"
        request = inbox / "import.txt"
        pending.write_text("\n".join(map(str, actions)))
        pending.rename(request)
        for _ in range(50):
            if not request.exists():
                return
            time.sleep(0.1)
        raise RuntimeError(f"{profile.name} did not respond to the import inbox")

    first = comic(profile, "Sky Garden", 1, 3)
    second = comic(profile, "Mountain Train", 2, 5)
    broken = profile / "Broken.cbz"
    broken.write_text("Invalid example")
    click(720, 862)
    snap("empty-library", 1.2)
    push(broken)
    snap("unreadable", 1)
    type_keys("-k", "Escape")
    time.sleep(0.5)
    push(first)
    snap("review", 1)
    colors([(419, 301, "793f58"), (517, 407, "343434"), (760, 533, "2d2d2d")])
    click(1106, 554, "drag", 1106, 636)
    snap("resized")
    colors([(820, 615, "2d2d2d"), (785, 661, "3b2f2a")])
    type_keys("-k", "Escape")
    time.sleep(0.5)
    push(first)
    snap("single", 1)
    check_tick(True)
    click(474, 598)
    snap("excluded")
    check_tick(False)
    click(1024, 699)
    click(474, 598)
    click(447, 252)
    type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", "Sky Station")
    click(365, 345, "hover")
    snap("cover-hover", 0.25)
    click(612, 417)
    snap("status-options")
    colors([(743, 453, "3584e4"), (742, 502, "ffffff")])
    click(615, 504)
    click(348, 251)
    snap("folded")
    click(346, 442)
    snap("expanded")
    push("more", second)
    snap("two-books", 1)
    click(326, 122)
    snap("combined")
    if read_book(profile) is not None:
        raise RuntimeError(f"{profile.name} wrote a book before confirmation")
    click(1059, 813)
    original = [("c1", 3), ("c2", 5)]
    results = {"combined": snapshot(profile, original)}
    snap("finished")
    click(1052, 505)
    snap("opened", 1.3)

    # Use the same source file and existing series for every placement.
    target = "series: " + results["combined"][0]["id"]
    for label, option, expected in [
        ("append", 1, [("c1", 6), ("c2", 5)]),
        ("replace", 2, original),
        ("both", 3, [("c1", 3), ("u-3", 3), ("c2", 5)]),
        ("skip", 0, [("c1", 3), ("u-3", 3), ("c2", 5)]),
    ]:
        push(target, first)
        snap(f"{label}-review", 1)
        if option:
            click(472, 503)
            snap(f"{label}-choices", 0.4)
            click(397, 537 + 25 * option)
            snap(f"{label}-selected")
        click(1067, 581)
        snap(label, 1.3)
        results[label] = snapshot(profile, expected)
        if option:
            click(1003, 501)
            time.sleep(0.8)
    if results["skip"] != results["both"]:
        raise RuntimeError(f"{profile.name} changed the library after skipping a duplicate")
    type_keys("-k", "Escape")
    snap("close-review")
    click(83, 48)
    snap("imported-library", 1.4)
    return results
