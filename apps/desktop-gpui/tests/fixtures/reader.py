"""Read a four-chapter local import, with no network or real input devices."""
import json
import time


def bars(profile, pixels, visible):
    # The left toolbar button is drawn over the black margin of the book.
    brightness = max(pixels(10, 12, 34, 32)[0::3])
    if visible != (brightness > 80):
        raise RuntimeError(f"{profile.name} reader controls, expected visible={visible}, got {brightness}")


def bookmark(profile, chapter, page, zoom, read=False):
    prefs = json.loads((profile / "settings.json").read_text())
    if not prefs.get("reader_bars_always"):
        raise RuntimeError("Pinned controls did not persist")
    pos = json.loads((profile / "library.json").read_text())["reading"]["my-import"]
    del pos["last_read_at"]
    progress = pos["chapters"][f"chapter-{chapter}"]
    if (pos["chapter"], pos["page"], pos["prefs"]["zoom"], progress["read"]) != (
            f"chapter-{chapter}", page, zoom, read):
        raise RuntimeError(f"{profile.name} saved unexpected progress {pos}")
    return pos


def compare(reference, native):
    for original, saved in zip(reference, native, strict=True):
        y, new_y = original.pop("scroll"), saved.pop("scroll")
        # WebKit snaps the final scroll position to a whole CSS pixel.
        if abs(y - new_y) > 0.00025 or original != saved:
            raise RuntimeError(f"Reader progress differs {original}@{y}, {saved}@{new_y}")


def walk(profile, click, type_keys, capture, pixels):
    def snap(label, delay=0.65):
        time.sleep(delay)
        capture(label)

    def step(x, y, label, delay=0.65):
        click(x, y)
        snap(label, delay)

    def key(k, label, delay=0.7):
        type_keys("-k", k)
        snap(label, delay)

    step(720, 863, "library", 1.3)
    # A corrupt image should be retryable, and an unmounted chapter
    # should keep its adjacent chapter buttons and its place in the book.
    series = profile / "offline/my-import"
    page = series / "chapter-1/00001.img"
    original = page.read_bytes()
    page.write_bytes(b"bad page")
    (series / "chapter-2").rename(profile / "missing")
    step(144, 587, "bad-page", 1.2)
    if pixels(490, 305, 4, 4) != bytes.fromhex("161210") * 16:
        raise RuntimeError("No error tile for a broken page")
    page.write_bytes(original)
    step(714, 518, "reader", 1.1)
    if pixels(490, 305, 4, 4) != bytes.fromhex("815a32") * 16:
        raise RuntimeError("Retry did not replace the damaged image")
    bars(profile, pixels, True)
    snap("hidden", 2.5)
    bars(profile, pixels, False)
    click(710, 24, "hover")
    snap("hover")
    bars(profile, pixels, True)
    step(782, 30, "missing", 0.95)
    if pixels(818, 197, 4, 4) != bytes.fromhex("aa8d7e") * 16:
        raise RuntimeError("Cannot advance past a missing chapter")
    (profile / "missing").rename(series / "chapter-2")
    step(721, 30, "chapters")
    step(694, 153, "third")
    step(1409, 30, "prefs")
    step(1024, 113, "zooms")
    step(900, 389, "choice")
    step(933, 179, "pinned-choice")
    step(422, 42, "back")
    # The title and percentage straddle a solid burgundy panel here. Dark
    # pixels distinguish a legible shadow from the unaltered page and text.
    shadow = sum(max(0, 120 - x) for x in pixels(637, 852, 98, 37)[0::3])
    print(f"{profile.name} pinned title shadow {shadow}", flush=True)
    if not 15500 < shadow < 30000:
        raise RuntimeError(f"{profile.name} lost the pinned caption shadow")
    key("Page_Down", "down")
    visible = pixels(400, 200, 400, 562)
    key("Escape", "left", 1.45)
    saved = bookmark(profile, 3, 1, 150)
    if saved["chapters"]["chapter-2"] != dict(read=False, furthest=0):
        raise RuntimeError("Missing chapter was marked complete")
    step(142, 586, "resumed", 1.45)
    if visible != pixels(400, 200, 400, 562):
        raise RuntimeError("Reopening the book moved the page")
    snap("pinned", 2.15)
    bars(profile, pixels, True)
    key("End", "end")
    step(1409, 30, "pinned-settings")
    step(809, 115, "editing")
    type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", "167", "-k", "Return")
    snap("typed")
    step(423, 35, "custom")
    key("Escape", "left2", 1.45)
    return saved, bookmark(profile, 3, 4, 167, True)


def reopen(profile, click, type_keys, capture, pixels):
    click(720, 863)
    time.sleep(1.3)
    click(142, 586)
    time.sleep(1.4)
    capture("reopened")
    bars(profile, pixels, True)
    type_keys("-k", "bracketright")
    time.sleep(0.85)
    capture("last")
    type_keys("-k", "End")
    time.sleep(0.9)
    capture("finished")
    type_keys("-k", "Escape")
    time.sleep(1.4)
    capture("return")
    return bookmark(profile, 4, 4, 167, True)
