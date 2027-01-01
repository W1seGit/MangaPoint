#!/usr/bin/env python3
"""Run the Linux GPUI walkthrough on a private Wayland output."""
import argparse
import contextlib
import json
import os
import re
from pathlib import Path
import shutil
import select
import socket
import subprocess as sp
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
CACHE = Path.home() / ".cache/mangapoint-gpui/headless"
PAGES = "Search Library Book Reader Export Settings Sources Tasks Chapters".split()


@contextlib.contextmanager
def running(command, **kwargs):
    process = sp.Popen(command, **kwargs)
    try:
        yield process
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=3)
            except sp.TimeoutExpired:
                process.kill()
                process.wait()


@contextlib.contextmanager
def private_display(runtime, output, size, scale=1):
    env = os.environ.copy()
    # Never let the compositor, app or screenshot tool inherit a live display.
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK",
                "NIRI_SOCKET", "GPUI_HEADLESS", "XDG_ACTIVATION_TOKEN",
                "MANGAPOINT_NATIVE_SMOKE", "MANGAPOINT_SMOKE_CAPTURE",
                "MANGAPOINT_IMPORT_WATCH", "MANGAPOINT_ONBOARDING", "MANGAPOINT_DEBUG_PORT"):
        env.pop(key, None)
    env.update(XDG_RUNTIME_DIR=str(runtime), XDG_CURRENT_DESKTOP="sway",
               DBUS_SESSION_BUS_ADDRESS=f"unix:path={runtime}/bus")
    prefix = CACHE / "usr"
    sway = shutil.which("sway")
    compositor = dict(env, WLR_BACKENDS="headless", WLR_HEADLESS_OUTPUTS="1",
                      WLR_RENDERER="gles2", WLR_LIBINPUT_NO_DEVICES="1")
    if not sway:
        sway = prefix / "bin/sway"
        compositor["LD_LIBRARY_PATH"] = str(prefix / "lib")
    if not Path(sway).is_file() or not shutil.which("grim"):
        raise SystemExit("Headless UI checks require sway and grim.")
    devices = sorted(Path("/dev/dri").glob("renderD*"))
    if devices:
        compositor.setdefault("WLR_RENDER_DRM_DEVICE", str(devices[0]))
    config = runtime / "config"
    config.write_text(f"output * mode {size} scale {scale}\nxwayland disable\ndefault_border none\n")
    with (output / "sway.log").open("w") as log, running(
        [sway, "-c", config], env=compositor, stdout=log, stderr=sp.STDOUT
    ) as server:
        for _ in range(100):
            if server.poll() is not None:
                break
            sockets = [p for p in runtime.glob("wayland-*") if p.is_socket()]
            ipc = list(runtime.glob(f"sway-ipc.*.{server.pid}.sock"))
            if sockets and ipc and ipc[0].is_socket():
                break
            time.sleep(0.05)
        else:
            raise RuntimeError("Private compositor timed out")
        if server.poll() is not None:
            raise RuntimeError(f"Private compositor failed. See {output}/sway.log")
        env["SWAYSOCK"] = str(ipc[0])
        env["WAYLAND_DISPLAY"] = sockets[0].name
        yield env


def walkthrough(binary, runtime, output, env):
    profile = runtime / "profile"
    profile.mkdir()
    (profile / "settings.json").write_text(json.dumps({"update_check": False, "notifications": False}))
    env.update(MANGAPOINT_HOME=str(profile),
               MANGAPOINT_NATIVE_SMOKE="1", MANGAPOINT_SMOKE_CAPTURE="1",
               MANGAPOINT_SMOKE_BOOK=str(ROOT / "docs/screenshots/library.jpg"))
    seen = []
    with running(["timeout", "45s", binary], env=env, stderr=sp.STDOUT,
                 stdout=sp.PIPE, text=True) as app:
        for line in app.stdout:
            print(line.rstrip(), flush=True)
            if line.startswith("Smoke "):
                page = line.split()[1]
                if page != PAGES[len(seen)]:
                    raise RuntimeError(f"Unexpected screen {page}")
                sp.run(["grim", output / f"{page.lower()}.png"], env=env,
                       check=True, timeout=4)
                seen.append(page)
        if app.wait() or seen != PAGES:
            raise RuntimeError(f"Incomplete walkthrough: {seen}")


def pixels_in(env, x, y, w, h):
    shot = sp.check_output(
        ["grim", "-g", f"{x},{y} {w}x{h}", "-t", "ppm", "-"],
        env=env, timeout=5,
    )
    header, pixels = shot.split(b"255\n", 1)
    if not header.startswith(b"P6") or len(pixels) != w * h * 3:
        raise RuntimeError("Unexpected capture geometry")
    return pixels


def check_option(env, x, y, rows, selected_row):
    """Check which row is highlighted when a closed popup reopens."""
    pixels = pixels_in(env, x, y, 150, 25 * rows)
    counts = []
    for i in range(rows):
        region = pixels[i * 25 * 150 * 3:(i + 1) * 25 * 150 * 3]
        counts.append(sum(b > 160 and r < 125 for r, b in zip(region[0::3], region[2::3])))
    if counts[selected_row] < 2000 or any(n > 650 for i, n in enumerate(counts) if i != selected_row):
        raise RuntimeError(f"Expected row {selected_row + 1} at {x},{y}, highlighted pixels {counts}")


def keyboard_walk(profile, click, type_keys, capture, env):
    """Use a real key-down and key-up for every activation, including Space."""
    trace = profile / "server-data/fixture-searches"
    trace.touch()

    def snap(label, delay=0.55):
        time.sleep(delay)
        capture(label)

    def require_query():
        seen = sorted(trace.read_text().splitlines())
        if seen != ["1 True", "2 True"]:
            raise RuntimeError(f"{profile.name} expected Sky Garden on both sources, saw {seen}")
        trace.write_text("")

    def outline(x, y, w):
        area = pixels_in(env, x, y, w, 40)
        if sum(b > 150 and r < 125 for r, b in zip(area[0::3], area[2::3])) < 130:
            raise RuntimeError(f"{profile.name} missing keyboard outline at {x},{y}")

    time.sleep(0.9)
    type_keys("Sky Garden")
    snap("typed")
    type_keys("-k", "Tab", "-s", "240", "-k", "Tab")
    snap("filter-focus")
    outline(440, 498, 94)
    type_keys("-k", "Return")
    snap("menu")
    check_colors(env, [(303, 603, "aa8d7e")])
    type_keys("-k", "Escape")
    snap("after-escape")
    type_keys("-k", "Tab", "-s", "240", "-k", "Tab")
    snap("submit-focus")
    outline(1122, 497, 46)
    type_keys("-k", "Return")
    snap("entered", 2)
    require_query()
    type_keys("-M", "ctrl", "-k", "k", "-m", "ctrl")
    snap("title")
    for label, x in [("settings", 1385), ("tasks", 1317), ("export", 788), ("library", 720)]:
        type_keys("-M", "shift", "-k", "Tab", "-m", "shift")
        snap(label + "-focus", 0.4)
        if pixels_in(env, x - 10, 831, 20, 6).count(bytes.fromhex("aa8d7e")) < 8:
            raise RuntimeError(f"{profile.name} failed to focus {label} on Shift+Tab")
    type_keys("-k", "space")
    snap("library", 1.35)
    if not selected(env, 720):
        raise RuntimeError(f"{profile.name} failed to open Library on Space")
    type_keys("-k", "slash")
    snap("shortcut", 1.25)
    if not selected(env, 652):
        raise RuntimeError(f"{profile.name} failed to return to Search on /")
    type_keys("Other")
    snap("changed")
    type_keys("-M", "ctrl", "-k", "k", "-m", "ctrl", "-s", "350", "Sky Garden")
    snap("selected")
    type_keys("-k", "Return")
    snap("results", 2)
    require_query()

    # Open a real series. The marked row must move and scroll independently
    # of the ticks. Inspect both long edges away from the text and checkbox.
    click(140, 305)
    snap("table", 2)
    for key, label, y, checked in [
        ("Down", "first", 437, False),
        ("Down", "second", 479, False),
        ("space", "picked", 479, True),
        ("End", "last", 714, False),
        ("space", "picked-last", 714, True),
        ("Up", "previous", 672, False),
    ]:
        type_keys("-k", key)
        snap(label)
        for edge in (y, y + 40):
            block = pixels_in(env, 360, edge - 2, 280, 6)
            if block.count(bytes.fromhex("aa8d7e")) < 500:
                raise RuntimeError(f"{profile.name} missing chapter outline at {edge} after {key}")
        check_colors(env, [(480, y + 18, "3b2f2a" if checked else "161210")])
    type_keys("-k", "Home")
    snap("home")
    type_keys("-k", "Escape")
    snap("back-to-results", 1.25)
    check_colors(env, [(150, 302, "793f59")])


def filter_walk(profile, click, type_keys, capture, env):
    """Exercise the two panel heights, dismissal and a change of sources."""
    trace = profile / "server-data/fixture-searches"
    trace.touch()

    def snap(label, delay=0.65):
        time.sleep(delay)
        capture(label)

    def requests(expected):
        actual = sorted(trace.read_text().splitlines())
        if actual != expected:
            raise RuntimeError(f"{profile.name} catalog expected {expected}, saw {actual}")

    def open_sources():
        click(358, 122, "hover")
        time.sleep(0.5)
        click(358, 122)
        time.sleep(0.4)

    click(621, 477, "hover")
    time.sleep(0.65)
    click(486, 519)
    snap("before-query")
    click(545, 670, "scroll", 7)
    snap("before-scrolled")
    type_keys("-k", "Escape")
    time.sleep(0.55)
    click(716, 470)
    type_keys("Sky Garden", "-s", "300", "-k", "Return")
    snap("results", 2)
    requests(["1 True", "2 True"])
    trace.write_text("")
    click(258, 120)
    snap("filters")
    check_colors(env, [(68, 206, "aa8d7e"), (68, 327, "aa8d7e")])
    click(145, 202)
    click(150, 326)
    snap("filtered")
    check_colors(env, [(120, 206, "aa8d7e"), (120, 326, "aa8d7e")])
    click(482, 505)
    snap("no-matches")
    check_colors(env, [(150, 302, "1e1916")])
    click(258, 121)
    time.sleep(0.5)
    click(505, 177)
    click(505, 296)
    snap("cleared")
    type_keys("-k", "Escape")
    time.sleep(0.6)
    open_sources()
    snap("sources")
    # This is directly over a poster. Only the menu should close.
    click(760, 413)
    snap("dismissed")
    check_colors(env, [(706, 104, "3b2f2a"), (150, 302, "793f59")])
    click(156, 69)
    type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", "Draft")
    open_sources()
    click(145, 185)
    snap("none")
    click(160, 225)
    type_keys("fire")
    snap("matching-language-or-name")
    click(78, 275)
    snap("selected")
    settings = json.loads((profile / "settings.json").read_text())
    if settings.get("search_excluded_sources") != ["1"]:
        raise RuntimeError(f"{profile.name} did not immediately save its source choice")
    requests([])
    click(477, 346)
    snap("applied", 2.1)
    requests(["2 True"])
    check_colors(env, [(150, 302, "793f59")])
    click(143, 69)
    type_keys("-k", "Escape")
    snap("query-cleared")
    check_colors(env, [(150, 302, "793f59")])
    # WebKit can clear the displayed value on Escape without emitting
    # an input event. Enter an explicit blank to commit an empty query.
    click(143, 69)
    type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", "-k", "space", "-s", "250", "-k", "Return")
    snap("returned-home", 1.4)
    check_colors(env, [(716, 485, "3b2f2a")])


def sort_walk(page, click, capture, env):
    # Hit the same option in each process. Close, reopen and read the
    # highlighted row so a menu with incorrect row spacing fails the test.
    if page == "search":
        field, popup, choose, row = (338, 519), (286, 535), (338, 574), 1
    else:
        field, popup, choose, row = (1312, 126), (1247, 150), (1303, 203), 2
    click(*field)
    time.sleep(0.45)
    capture(page + "-sort")
    check_option(env, *popup, 5, 0)
    click(*choose)
    time.sleep(0.6)
    click(*field)
    time.sleep(0.45)
    capture(page + "-by-chapters")
    check_option(env, *popup, 5, row)
    click(choose[0], popup[1] + 12)
    time.sleep(0.5)


def selected(env, x):
    # The active dock item is a 50px clay circle. Sample the whole button
    # because its dark icon can cover any individual pixel.
    # A notification above Tasks can cast a small shadow onto its circle.
    pixels = pixels_in(env, x - 25, 838, 50, 50)
    return sum(abs(r - 170) <= 7 and abs(g - 141) <= 7 and abs(b - 126) <= 7
               for r, g, b in zip(*[iter(pixels)] * 3)) > 950


def check_reader_title(env):
    # A white pixel-font heading on black catches changes in strip height
    # and differences between headless and real Wayland text rendering.
    pixels = pixels_in(env, 572, 668, 293, 24)
    glyphs = [rgb for rgb in zip(*[iter(pixels)] * 3) if max(rgb) > 32]
    if len(glyphs) < 100:
        raise RuntimeError("Missing or misplaced end-of-chapter heading")
    if any(max(rgb) - min(rgb) > 20 for rgb in glyphs):
        raise RuntimeError("Colour fringes on end-of-chapter heading")


def reference_env(base):
    # A local libxdo can support the legacy WebView build on machines that
    # only have native desktop dependencies installed system-wide.
    env = dict(base)
    lib = CACHE / "libxdo"
    if (lib / "libxdo.so").is_file():
        for key in ("LIBRARY_PATH", "LD_LIBRARY_PATH"):
            env[key] = os.pathsep.join(filter(None, [env.get(key), str(lib)]))
    return env


def fullscreen(runtime, env):
    # Exclude e.g. GTK's client-side title bar. Both windows must get the
    # same content viewport, with no cropping or scaling of the captures.
    ipc = Path(env["SWAYSOCK"])
    if ipc.parent != runtime or not ipc.is_socket() or ipc.is_symlink():
        raise RuntimeError("No private compositor IPC socket")
    command = shutil.which("swaymsg")
    private = dict(env)
    if not command:
        command = CACHE / "usr/bin/swaymsg"
        private["LD_LIBRARY_PATH"] = str(CACHE / "usr/lib")
    sp.run([command, "-s", ipc, "fullscreen enable"], env=private,
           check=True, stdout=sp.DEVNULL, timeout=4)


def install_fixture(profile):
    release = (ROOT / "crates/catalog/src/release.rs").read_text()
    tag = re.search('VERSION_TAG: &str = "([^"]+)"', release)[1]
    install = profile / "suwayomi" / f"suwayomi-{tag}"
    (install / "bin").mkdir(parents=True)
    (install / "bin/Suwayomi-Server.jar").touch()
    program = install / "jre/bin/java"
    program.parent.mkdir(parents=True)
    shutil.copyfile(Path(__file__).parent / "tests/fixtures/catalog.py", program)
    program.chmod(0o700)


def chapter_round_trip(saved, click, type_keys, capture, env):
    """Download from the offline fixture, upgrade it, and verify the bookmark."""
    def await_chapter(quality):
        for _ in range(100):
            library = json.loads(saved.read_text())
            book, = library["series"]
            if book["chapters"]:
                chapter, = book["chapters"]
                if chapter["quality"] == quality and chapter["pages"] == 5:
                    return book["id"], chapter["key"]
            time.sleep(0.1)
        capture("failed-" + quality.lower())
        raise RuntimeError(f"Did not find the five-page {quality} chapter")

    click(222, 459)
    time.sleep(1)
    capture("selected")
    click(229, 856)
    time.sleep(0.5)
    capture("download-sources")
    check_option(env, 154, 764, 3, 0)
    click(245, 799)
    time.sleep(0.45)
    click(229, 856)
    time.sleep(0.5)
    capture("picked-source")
    check_option(env, 154, 764, 3, 1)
    click(201, 775)
    time.sleep(0.4)
    click(400, 863)
    book, chapter = await_chapter("Save")
    time.sleep(0.8)
    capture("downloaded")
    click(910, 459)
    time.sleep(1.5)
    capture("reader")
    click(952, 856)
    if await_chapter("Full") != (book, chapter):
        raise RuntimeError("The quality upgrade changed the book or chapter key")
    time.sleep(1)
    capture("full")
    type_keys("-k", "End")
    time.sleep(1)
    capture("end")
    check_reader_title(env)
    type_keys("-k", "Escape")
    time.sleep(0.8)
    capture("exitreader")
    for _ in range(30):
        progress = json.loads(saved.read_text()).get("reading", {}).get(book, {})
        if progress.get("chapter") == chapter and progress.get("page") == 4:
            return
        time.sleep(0.1)
    raise RuntimeError("The reader did not remember the last page")


def plan_chapter(saved, click, type_keys, capture):
    """Plan from a saved poster. The quality override must leave defaults alone."""
    click(720, 863)
    time.sleep(1.4)
    capture("shelf")
    click(140, 581)
    time.sleep(1.5)
    capture("planner")
    click(134, 234)
    type_keys("void")
    click(410, 234)
    time.sleep(0.5)
    capture("planner-empty")
    # The clear button is available even after focus moved to Range.
    # Selecting chapter 23 below requires the original order to return.
    click(275, 234)
    time.sleep(0.5)
    capture("planner-cleared")
    click(202, 361)
    time.sleep(0.5)
    capture("ticked")
    click(282, 862)
    time.sleep(0.65)
    capture("folder")
    click(826, 468)
    time.sleep(0.5)
    capture("quality")
    click(864, 608)
    for _ in range(100):
        book, = json.loads(saved.read_text())["series"]
        if book["chapters"]:
            chapter, = book["chapters"]
            if (chapter["number"], chapter["quality"], chapter["pages"]) == (23, "Full", 5):
                break
        time.sleep(0.1)
    else:
        capture("failed-plan")
        raise RuntimeError("The planner did not download chapter 23 at original quality")
    settings = json.loads(saved.with_name("settings.json").read_text())
    if settings.get("page_quality", "Save") != "Save" or not settings.get("ask_download_folder", True):
        raise RuntimeError("One download changed the default settings")
    time.sleep(0.7)
    capture("planned")


def seed_import(profile, pages=1):
    """Build an ordinary old-style imported book with four editable chapters."""
    from runpy import run_path

    page = run_path(str(Path(__file__).parent / "tests/fixtures/catalog.py"))["page"]
    folder = profile / "offline/my-import"
    folder.mkdir(parents=True)
    (folder / "cover.img").write_bytes(page(3))
    chapters = []
    for i in range(1, 5):
        key = f"chapter-{i}"
        (folder / key).mkdir()
        size = 0
        for j in range(1, pages + 1):
            data = page((i + j) % 8)
            (folder / key / f"{j:05}.img").write_bytes(data)
            size += len(data)
        chapters.append(dict(key=key, number=i, source_id="import", chapter_id=-i,
                             name=f"Chapter {i}: The Garden", pages=pages, bytes=size))
    book = dict(id=folder.name, title="A Train in the Mountains", chapters=chapters,
                imported=dict(files=["My Book.cbz"], at=1700000300),
                info=dict(description="A train arrives at a mountain garden.",
                          author="R. Hill", artist="N. Park", status="Ongoing",
                          genres=["Adventure", "Fantasy"], has_cover=True))
    (profile / "library.json").write_text(json.dumps(dict(series=[book])))


def edit_import(name, profile, click, type_keys, capture):
    """Use real text input, renumber a chapter, change the cover and verify durable edits."""
    def replace(x, y, value):
        click(x, y)
        type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", value)
        type_keys("-k", "Return")
        time.sleep(0.4)

    saved = profile / "library.json"
    art = profile / "offline/my-import/cover.img"
    original = art.read_bytes()
    click(720, 863)
    time.sleep(1.4)
    capture("imported-library")
    click(144, 346)
    time.sleep(1.4)
    capture("imported")
    replace(270, 463, "First Ride")
    replace(80, 463, "2,5")
    click(1050, 370)
    time.sleep(0.4)
    capture("renumbered")
    book, = json.loads(saved.read_text())["series"]
    chapter = book["chapters"][1]
    if (chapter["key"], chapter["number"], chapter["name"]) != ("chapter-1", 2.5, "First Ride"):
        raise RuntimeError(f"{name} did not reorder and retain the edited chapter")
    click(1374, 463)
    time.sleep(0.4)
    capture("delete-imported")
    type_keys("-k", "Escape")
    time.sleep(0.4)
    click(1330, 94)
    time.sleep(0.7)
    capture("details")
    replace(75, 142, "Spring")
    # The reference places the form inside the 150px cover column. The
    # native editor uses a full row to keep titles and tags legible.
    click(*((206, 616) if name == "dioxus" else (394, 566)))
    time.sleep(1)
    capture("first-page")
    click(72, 671 if name == "dioxus" else 616)
    time.sleep(1.3)
    capture("renamed")
    book, = json.loads(saved.read_text())["series"]
    if book["id"] != "my-import" or book["title"] != "Spring" or len(book["chapters"]) != 4:
        raise RuntimeError(f"{name} lost the imported book during editing")
    if not (art.parent / "chapter-1/00001.img").is_file() or original == art.read_bytes():
        raise RuntimeError(f"{name} did not preserve storage and replace the cover")
    click(87, 47)
    time.sleep(1.3)
    capture("updated-library")
    return art.read_bytes()


def label_coverage(env):
    # Sum the red channel above the flat #161210 panel behind a few whole
    # labels. Coverage catches excess glyph weight without depending on an
    # identical baseline, hinting, or antialiasing at individual pixels.
    regions = [(22, 51, 103, 34), (23, 104, 104, 29),
               (1110, 359, 130, 36), (1110, 714, 110, 36)]
    return sum(max(0, red - 22) for region in regions
               for red in pixels_in(env, *region)[::3])


def edit_pages(name, profile, click, type_keys, capture):
    """Exercise the inspector through the private pointer and keyboard."""
    def enter(x, y, text):
        click(x, y)
        type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", text)
        type_keys("-k", "Return")
        time.sleep(0.6)

    def top():
        click(107, 435, "scroll", -12)
        time.sleep(0.65)

    click(95, 514)  # advanced settings
    click(72, 428)  # Crop
    time.sleep(0.65)
    click(225, 551)  # Manual
    time.sleep(0.8)
    capture("manual")
    click(97, 448, "scroll", 2)
    time.sleep(0.75)
    enter(52, 447, "8")
    click(206, 570)  # Series
    time.sleep(0.35)
    capture("crop-scope")
    click(69, 648)  # Apply
    time.sleep(1.3)
    click(337, 191)  # page 2 should inherit the same crop
    time.sleep(0.8)
    capture("applied")
    top()
    click(72, 428)
    time.sleep(0.6)
    click(91, 385)  # Spreads and zoom
    time.sleep(0.6)
    enter(117, 597, "135")
    click(419, 58)  # finish editing the zoom field
    time.sleep(0.75)
    click(197, 644)  # Crop to centre
    time.sleep(1.0)
    capture("zoomed")
    top()
    click(86, 385)
    time.sleep(0.6)
    click(69, 470)  # Look
    time.sleep(0.6)
    click(127, 600)  # Reset to neutral
    time.sleep(0.8)
    click(107, 450, "scroll", 17)
    time.sleep(0.7)
    click(78, 471)  # Patterned
    time.sleep(1.0)
    capture("shading")
    for _ in range(40):
        books = json.loads((profile / "library.json").read_text())["series"]
        book = next(b for b in books if b["id"] == "my-import")
        crops = book.get("crops", {})
        series = crops.get("series") or {}
        settings = book.get("settings", {})
        expected = dict(contrast=50, dither="Ordered", zoom={"Percent": 135}, zoom_mode="Crop")
        if (series.get("left") == 0.08 and not crops.get("pages") and not crops.get("chapters")
                and all(settings.get(k) == v for k, v in expected.items())):
            return
        time.sleep(0.1)
    raise RuntimeError(f"{name} saved different conversion choices: {crops} {settings}")


def check_colors(env, points):
    for x, y, color in points:
        block = pixels_in(env, x, y, 4, 4)
        if block.count(bytes.fromhex(color)) < 12:
            raise RuntimeError(f"Expected {color} at {x},{y}")


def original_exports(name, profile, click, capture, env):
    """Preview multiple source files in color and compare the actual CBZ and PDF."""
    from datetime import datetime, timezone
    from zipfile import ZipFile

    click(1225, 258)
    time.sleep(1.2)
    capture("phone")
    check_colors(env, [(435, 111, "815a32"), (654, 300, "815a32"),
                       (312, 129, "815a32"), (312, 257, "46446b")])
    click(656, 402, "scroll", 5)
    time.sleep(0.95)
    capture("scrolled")
    check_colors(env, [(435, 111, "815a32"), (435, 733, "46446b")])
    click(340, 617)
    time.sleep(0.85)
    capture("fifth")
    check_colors(env, [(308, 594, "3b2f2a"), (654, 300, "faf2e0")])
    click(1220, 475, "scroll", 8)
    time.sleep(0.75)
    capture("original-options")

    result = {}
    history = profile / "exports.json"
    for fmt in ("cbz", "pdf"):
        if fmt == "pdf":
            click(1394, 774)  # Dismiss completion.
            time.sleep(0.55)
            click(1316, 456)
            time.sleep(0.75)
            capture("pdf-option")
        click(1252, 785)
        for _ in range(160):
            if history.is_file():
                records = json.loads(history.read_text())["records"]
                found = [r for r in records if r["format"] == fmt]
                if found:
                    break
            time.sleep(0.1)
        else:
            capture("failed-" + fmt)
            raise RuntimeError(f"{name} did not finish the {fmt} export")
        time.sleep(0.8)
        capture(fmt)
        record, = found
        entry, = record["files"]
        target = profile / "local-export" / f"A Train in the Mountains - Ch 1-4.{fmt}"
        data = target.read_bytes()
        if (record["series_id"], record["chapters"], record["pages"], Path(entry["path"]),
                entry["bytes"]) != ("my-import", 4, 20, target, len(data)):
            raise RuntimeError(f"{name} recorded the wrong {fmt} file or selection")
        print(f"{name} wrote {target.name}, {len(data)} bytes", flush=True)
        if fmt == "cbz":
            with ZipFile(target) as book:
                paths = sorted((profile / "offline/my-import").glob("chapter-*/*.img"))
                if len(paths) != 20 or len(book.namelist()) != 21 or "ComicInfo.xml" not in book.namelist():
                    raise RuntimeError(f"{name} produced an incomplete CBZ")
                for i, source in enumerate(paths, 1):
                    if book.read(f"{i:05}.png") != source.read_bytes():
                        raise RuntimeError(f"{name} changed the pixels or encoding on page {i}")
        else:
            if b"/Type /Pages /Count 20 " not in data or b"/Outlines" not in data:
                raise RuntimeError(f"{name} produced an incomplete PDF")
            date, = re.findall(rb"/CreationDate \(D:(\d{14})Z\)", data)
            created = datetime.strptime(date.decode(), "%Y%m%d%H%M%S").replace(tzinfo=timezone.utc)
            if abs(time.time() - created.timestamp()) > 300:
                raise RuntimeError(f"{name} wrote an invalid PDF creation date")
            data = data.replace(b"/CreationDate (D:" + date + b"Z)", b"/CreationDate", 1)
        result[target.name] = data
    return result


def export_book(name, profile, click, type_keys, capture, env, editor=False, original=False):
    """Use displayed controls and the real writer on a disposable local folder."""
    click(790, 863)
    time.sleep(1.5)
    capture("sample")
    coverage = label_coverage(env)
    click(250, 682)
    time.sleep(0.65)
    capture("add-series")
    click(635, 438)
    time.sleep(1.5)
    capture("ready")
    if original:
        return original_exports(name, profile, click, capture, env), coverage
    if editor:
        edit_pages(name, profile, click, type_keys, capture)
    click(1250, 782)
    history = profile / "exports.json"
    for _ in range(160):
        if history.exists():
            records = json.loads(history.read_text())["records"]
            if records:
                break
        time.sleep(0.1)
    else:
        capture("failed-export")
        raise RuntimeError(f"{name} did not create the export")
    time.sleep(0.8)
    capture("exported")
    if not selected(env, 788):
        raise RuntimeError(f"{name} navigated away from Export after sending")
    record, = records
    if (record["series_id"], record["chapters"], record["pages"], record["format"]) != (
            "my-import", 4, 20, "xtc"):
        raise RuntimeError(f"{name} exported the wrong selection")
    entry, = record["files"]
    target = profile / "local-export" / "A Train in the Mountains - Ch 1-4.xtc"
    if Path(entry["path"]) != target or entry["bytes"] != target.stat().st_size:
        raise RuntimeError(f"{name} recorded a different file than the one written")
    files = {target.name: xtc_contents(name, target)}
    if editor:
        return files, coverage
    # Dismiss the completion toast, resize Presets, then reach the lower
    # controls by scrolling the Send to panel. No profile values are edited.
    click(1394, 774)
    time.sleep(0.5)
    click(230, 279, "drag", 230, 170)
    time.sleep(0.6)
    if pixels_in(env, 20, 180, 200, 18).count(bytes.fromhex("45362e")) < 2300:
        capture("failed-resize")
        raise RuntimeError(f"{name} did not move the Edit header")
    click(1200, 477, "scroll", 21)
    time.sleep(0.6)
    capture("send-options")
    click(1329, 460)
    time.sleep(0.6)
    click(1214, 606)
    click(1175, 510, "scroll", 10)
    time.sleep(0.5)
    click(1180, 604)
    type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", "2")
    time.sleep(0.5)
    capture("grouped")
    click(1250, 782)
    for _ in range(160):
        records = json.loads(history.read_text())["records"]
        if len(records) == 2:
            break
        time.sleep(0.1)
    else:
        capture("failed-group")
        raise RuntimeError(f"{name} did not complete the grouped export")
    second, = [r for r in records if r["format"] == "xtch"]
    if (second["chapters"], second["pages"], len(second["files"])) != (4, 20, 2):
        raise RuntimeError(f"{name} did not group 4 chapters into two XTCH files")
    for entry in second["files"]:
        path = Path(entry["path"])
        if path.parent != target.parent or path.suffix != ".xtch" or path.stat().st_size != entry["bytes"]:
            raise RuntimeError(f"{name} recorded a wrong XTCH path or size")
        files[path.name] = xtc_contents(name, path)
    if len(files) != 3:
        raise RuntimeError(f"{name} overwrote an export")
    time.sleep(0.8)
    capture("group-exported")
    click(1300, 863)
    time.sleep(1.8)
    capture("tasks")
    if not selected(env, 1317):
        raise RuntimeError(f"{name} could not reach Tasks after exporting")
    return files, coverage


def xtc_contents(name, target):
    data = target.read_bytes()
    # converter/src/xtc/writer.rs writes a 56-byte header followed by the
    # title, author, publisher, language, then a little-endian creation time.
    created = 56 + 128 + 64 + 32 + 16
    timestamp = int.from_bytes(data[created:created + 4], "little")
    if len(data) < 1024 or abs(timestamp - time.time()) > 90:
        raise RuntimeError(f"{name} wrote an incomplete XTC or an invalid creation date")
    print(f"{name} wrote {target.name}, {len(data)} bytes", flush=True)
    return data[:created] + data[created + 4:]


def update_dialog(name, profile, click, capture, fixture):
    """Exercise only a loopback release and a temporary file-manager stand-in."""
    click(1389, 862)
    time.sleep(1.2)
    click(241, 388)
    time.sleep(0.75)
    capture("about")
    click(926, 159)
    time.sleep(0.95)
    capture("offer")
    click(513, 556)
    time.sleep(0.25)
    capture("skip")
    click(728, 604)
    time.sleep(0.65)
    capture("later")
    settings = json.loads((profile / "settings.json").read_text())
    if settings.get("update_skipped") != fixture["VERSION"]:
        raise RuntimeError(f"{name} did not remember the skipped version")
    click(946, 163)
    time.sleep(0.9)
    capture("offered-again")
    click(849, 604)
    time.sleep(0.85)
    capture("failed")
    opened = profile / "opened"
    directory = profile / "update"
    if opened.exists() or directory.exists():
        raise RuntimeError(f"{name} kept or opened a failed download")
    click(889, 605)
    for _ in range(50):
        if opened.is_file() and opened.read_text() == str(directory):
            break
        time.sleep(0.1)
    else:
        capture("no-handoff")
        raise RuntimeError(f"{name} did not hand off the verified file")
    if (directory / fixture["ASSET"]).read_bytes() != fixture["CONTENT"]:
        raise RuntimeError(f"{name} saved a different file")
    time.sleep(0.65)
    capture("received")
    click(918, 636)
    time.sleep(0.5)
    capture("done")
    click(1001, 238)
    time.sleep(0.55)
    settings = json.loads((profile / "settings.json").read_text())
    if not settings.get("update_check", True):
        raise RuntimeError(f"{name} could not turn startup checks on")
    capture("startup-checks")


def settings_walk(name, profile, click, type_keys, capture, env, reopen=False):
    """Exercise controls through both applications using the same coordinates."""
    click(1386, 865)
    time.sleep(1)
    click(221, 238)
    time.sleep(0.8)
    capture("downloads-reopened" if reopen else "downloads")
    if not reopen:
        # Open the confirmation only. Never install a browser in this test.
        click(950, 787)
        time.sleep(0.6)
        capture("browser-confirmation")
        panel = pixels_in(env, 717, 340, 1, 220)
        rows = [i for i, (r, g, b) in enumerate(zip(*[iter(panel)] * 3))
                if abs(r - 59) < 4 and abs(g - 47) < 4 and abs(b - 42) < 4]
        if not rows or not 178 <= rows[-1] - rows[0] + 1 <= 186:
            raise RuntimeError(f"{name} did not display a two-line browser prompt")
        type_keys("-k", "Escape")
        time.sleep(0.5)
        click(983, 185)
        time.sleep(0.6)
        capture("advanced")
        for y, value in [(248, "7"), (311, "35")]:
            click(734, y)
            type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", value, "-k", "Return")
            time.sleep(0.35)
        click(1003, 480)
        click(1003, 546)
        click(953, 782)
        time.sleep(0.6)
        capture("custom")
    # Verify both toggles and the selected quality from rendered pixels as
    # well as checking the settings file after the original process exits.
    for x, y in [(980, 467), (980, 533), (885, 769)]:
        pixels = pixels_in(env, x, y, 46, 26)
        if sum(abs(r - 170) < 5 and abs(g - 141) < 5 and abs(b - 126) < 5
               for r, g, b in zip(*[iter(pixels)] * 3)) < 550:
            raise RuntimeError(f"{name} did not display the selected value at {x},{y}")
    if not reopen:
        click(791, 475, "scroll", 8)
        time.sleep(0.8)
        capture("downloads-bottom")
        click(215, 226)
        time.sleep(0.8)
        click(1010, 446)
        time.sleep(0.6)
        capture("files")
        click(222, 336)
        time.sleep(0.8)
        click(914, 300)
        time.sleep(0.7)
        capture("preferences")
    data = json.loads((profile / "settings.json").read_text())
    want = dict(speed="Custom", custom_chapters=7, custom_pages=35,
                spread_sources=True, race_sources=True)
    fields = dict(page_quality="Full", ask_download_folder=True,
                  browser_support=False, animations="Snappy")
    for expected, stored in [(want, data["download"]), (fields, data)]:
        for key, value in expected.items():
            if stored.get(key) != value:
                raise RuntimeError(f"{name} saved {key} as {stored.get(key)!r}, expected {value!r}")


def devices_walk(name, profile, click, type_keys, capture, env):
    """Change a reader, save on leaving, add another, and cancel removal."""
    def snap(label):
        time.sleep(0.75)
        capture(label)

    def type_value(x, y, text):
        click(x, y)
        type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", text)

    def profile_data(device, firmware):
        data = json.loads((profile / "settings.json").read_text())
        if data.get("device") != device:
            raise RuntimeError(f"{name} did not switch to {device}")
        readers = {d["id"]: d for d in data["custom_devices"]}
        pro = readers["xteink-x4-pro"]
        if (pro["width"], pro["height"], pro["ppi"], pro["color"]) != (660, 1100, 220, True):
            raise RuntimeError(f"{name} saved incorrect linked dimensions or color mode")
        setups = data["reader_setups"]
        expected = dict(usb=True, wifi=True, wifi_url=None, folder="Garden", reader_dir=None,
                        formats=["XTC", "XTCH", "CBZ"], firmware=firmware)
        if setups["xteink-x4-pro"] != expected:
            raise RuntimeError(f"{name} did not keep the edited formats or delivery methods")
        return readers, setups

    click(1389, 862)
    snap("reader")
    type_value(678, 195, "3")
    snap("width")
    click(916, 271)
    click(889, 337)
    type_keys("cb", "-k", "Return")
    click(903, 475)
    snap("wifi")
    type_value(730, 662, "Garden")
    click(563, 144)
    snap("unsaved")
    click(885, 484)
    snap("saved")
    profile_data("xteink-x4", "CrossPoint")
    click(435, 140)
    snap("back")
    click(921, 405)
    snap("firmware")
    click(714, 466)
    snap("stock")
    click(983, 742)
    snap("stock-saved")
    profile_data("xteink-x4-pro", "Stock")
    click(837, 140)
    snap("adding")
    type_keys("kobo")
    snap("kobo")
    type_keys("-k", "Return")
    snap("chosen")
    before = profile_data("kobo-clara-bw", "Stock")
    click(497, 655)
    snap("removing")
    if pixels_in(env, 515, 422, 1, 1) != bytes.fromhex("3b2f2a"):
        raise RuntimeError(f"{name} did not ask before removing a reader")
    type_keys("-k", "Escape")
    snap("kept")
    if before != profile_data("kobo-clara-bw", "Stock"):
        raise RuntimeError(f"{name} changed the devices after cancellation")
    return before


def dock_walk(name, click, capture, env, hold, scale):
    """Exercise real pointer states, including the pressed frame before release."""
    def strip():
        # Even logical dimensions also give integral bounds at 150%.
        w, h = round(850 * scale), round(80 * scale)
        shot = sp.check_output(["grim", "-g", "590,820 850x80", "-s", str(scale),
                                "-t", "ppm", "-"], env=env, timeout=4)
        header, data = shot.split(b"255\n", 1)
        if not header.startswith(b"P6") or len(data) != w * h * 3:
            raise RuntimeError("Unexpected dock capture geometry")
        return [data[row * 3:(row + w) * 3:3] for row in range(0, w * h, w)]

    def center(x):
        return round((x - 590) * scale)

    def icon(x):
        image = strip()
        left = center(x - 20)
        points = [(i, j) for j in range(round(21 * scale), round(62 * scale))
                  for i in range(left, center(x + 20)) if image[j][i] > 95]
        if not points:
            raise RuntimeError(f"{name} did not draw the icon at {x}")
        xs, ys = zip(*points)
        return (max(xs) + 1 - min(xs), max(ys) + 1 - min(ys),
                sum(xs) / len(xs) - center(x), sum(ys) / len(ys), len(points))

    def label(x):
        image = strip()
        # On rows that cross the pill, the dark pixels between its two
        # colored edges are letters. Check both the tag and its contents.
        rows, letters = [], []
        for j in range(round(58 * scale), len(image)):
            lit = [i for i in range(center(x - 34), center(x + 34)) if image[j][i] >= 110]
            if lit:
                rows.append((j, max(lit) - min(lit) + 1))
                if j >= round(61 * scale):
                    # Never classify an antialiased edge of the tag as ink.
                    letters.extend((i, j) for i in range(min(lit) + 1, max(lit))
                                   if image[j][i] < 110)
        if not letters or rows[-1][0] >= len(image) - 2:
            raise RuntimeError(f"{name} clipped or omitted the label at {x}")
        xs, ys = zip(*letters)
        return (max(xs) + 1 - min(xs), max(ys) + 1 - min(ys),
                max(r[1] for r in rows), rows[-1][0],
                # Weight partial glyph coverage between #aa8d7e and #161210.
                sum((170 - image[j][i]) / 148 for i, j in letters))

    time.sleep(0.6)
    capture("dock-search")
    measurements = {"Search": label(652)}
    for page, x in [("Library", 720), ("Export", 788), ("Tasks", 1317),
                    ("Settings", 1385), ("Search", 652)]:
        idle = icon(x)
        click(x, 863, "hover")
        time.sleep(0.24)
        hovered = icon(x)
        capture("hover-" + page)
        if max(hovered[:2]) <= max(idle[:2]) or hovered[3] >= idle[3] - scale:
            raise RuntimeError(f"{name} {page} did not grow and lift on hover")
        measurements[page + "-idle"] = idle
        measurements[page + "-hover"] = hovered
        if page == "Library":
            with hold(x, 863):
                pressed = icon(x)
                capture("dock-pressed")
                if max(pressed[:2]) >= max(hovered[:2]) or pressed[3] <= hovered[3]:
                    raise RuntimeError(f"{name} did not contract the pressed icon")
                measurements["Library-pressed"] = pressed
        else:
            click(x, 863)
        time.sleep(1.35)
        capture("active-" + page)
        # Check the selected circle independently of the label. Tasks
        # and Settings only have circles.
        image = strip()
        disk = sum(image[j][i] > 120 for j in range(round(23 * scale), round(61 * scale))
                   for i in range(center(x - 20), center(x + 20)))
        if disk < 900 * scale ** 2:
            raise RuntimeError(f"{name} did not select {page}")
        if x < 900:
            measurements[page] = label(x)
    return measurements


def compare_dock(reference, native, scale):
    for key, value in reference.items():
        observed = native[key]
        # Compare edges, centroid and filled area separately. A blank
        # circle with a misaligned or truncated word must fail.
        if (any(abs(a - b) > max(2, 1.5 * scale) for a, b in zip(value[:4], observed[:4]))
                or not 0.8 <= observed[-1] / value[-1] <= 1.2):
            raise RuntimeError(f"{key} at {scale}x differs: {value} vs {observed}")
    print(f"Checked {len(reference)} dock measurements at {scale}x", flush=True)


def onboarding_walk(name, profile, click, type_keys, capture, env):
    """Choose a source, install the rest, add a real reader profile and revisit each page."""
    def snap(label, delay=0.85):
        time.sleep(delay)
        capture(label)

    def progress(step):
        saved = json.loads((profile / "settings.json").read_text())
        if saved["setup_step"] != step:
            raise RuntimeError(f"{name} did not retain the {step} step")
        return saved

    def sources():
        return json.loads((profile / "sources.json").read_text())

    capture("engine-ready")
    click(1263, 855)
    snap("setup-sources", 1.1)
    progress("Sources")
    click(1031, 648)  # MangaPill
    snap("one-install")
    if sources()["choices"] != {"en.mangapill": "Install"}:
        raise RuntimeError(f"{name} missed the single install")
    click(730, 477)
    snap("installed", 1.2)
    if list(sources()["choices"].values()) != ["Install"] * 7:
        raise RuntimeError(f"{name} did not install the remaining recommendations")
    click(1018, 560, "scroll", 6)
    snap("setup-list-end")
    click(1263, 855)
    snap("setup-reader", 1.2)
    progress("Reader")
    if not sources()["onboarding_done"]:
        raise RuntimeError(f"{name} did not finish source setup")
    check_colors(env, [(665, 426, "3b2f2a"), (675, 476, "45362e")])
    click(704, 447)
    type_keys("kobo")
    snap("reader-matches")
    type_keys("-k", "Down", "-k", "Return")
    snap("added")
    added = progress("Reader")
    if added["device"] != "kobo-clara-colour" or len(added["custom_devices"]) != 1:
        raise RuntimeError(f"{name} did not choose Kobo Clara Colour")
    click(173, 853)  # Back only changes the visible step.
    snap("revisit", 1.2)
    progress("Reader")
    click(1263, 855)
    snap("again", 1.2)
    click(1263, 855)
    snap("finished", 2.7)
    if not selected(env, 652):
        raise RuntimeError(f"{name} did not show Search")
    return progress("Done"), sources()


def sources_walk(name, profile, click, type_keys, capture, env):
    """Run the real store against an offline catalog with mixed languages and verdicts."""
    def snap(label):
        time.sleep(0.68)
        capture(label)

    click(1389, 862)
    time.sleep(0.8)
    click(223, 188)
    snap("sources")
    click(826, 152)  # Retest all
    snap("tested")
    records = json.loads((profile / "health.json").read_text())["sources"]
    health = {}
    for key, record in records.items():
        test, = record["history"]
        health[key] = (record["name"], test["verdict"], test["message"],
                       [(step["name"], step["ok"]) for step in test["steps"]])
    if {k: v[1] for k, v in health.items()} != {"1": "Pass", "2": "Failed"}:
        raise RuntimeError(f"{name} recorded unexpected source health {health}")

    click(966, 149)
    snap("recommended")
    click(645, 377)  # MangaPill
    snap("added")
    click(611, 198)
    snap("store")
    check_colors(env, [(1098, 268, "45362e")])
    click(810, 566, "scroll", 90)
    snap("store-end")
    check_colors(env, [(1098, 730, "45362e")])
    click(810, 566, "scroll", -90)
    time.sleep(0.6)
    click(529, 342)
    store = "https://test.invalid/index.pb"
    type_keys(store, "-k", "Return")
    snap("store-added")
    click(529, 392)
    type_keys("garden")
    snap("garden")
    check_colors(env, [(865, 493, "45362e"), (865, 553, "3b2f2a")])
    click(624, 443)
    snap("adult")
    check_colors(env, [(865, 553, "45362e"), (865, 613, "3b2f2a")])
    click(553, 444)
    snap("languages")
    click(484, 471)
    snap("all")
    check_colors(env, [(865, 673, "45362e"), (865, 733, "3b2f2a")])
    click(1032, 500)
    snap("installed")
    check_colors(env, [(865, 613, "45362e"), (865, 673, "3b2f2a")])
    click(1080, 146)
    snap("closed")
    click(1001, 262)
    snap("remove")
    click(892, 497)
    snap("removed")
    state = json.loads((profile / "sources.json").read_text())
    if (not state["default_store_added"]
            or state["choices"] != {"all.mangadex": "Skip", "en.mangapill": "Install"}
            or state["custom_stores"] != [store]
            or state["custom_extensions"] != ["eu.kanade.tachiyomi.extension.en.garden"]):
        raise RuntimeError(f"{name} saved different source choices {state}")
    return state, health


def compare(binary, runtime, output, env, catalog=False, scenario=None, scale=1):
    workflow = scenario == "workflow"
    planner = scenario == "planner"
    imported = scenario == "imported"
    keyboard = scenario == "keyboard"
    library = scenario == "library"
    reader = scenario == "reader"
    tasks = scenario == "tasks"
    chapters = scenario == "chapters"
    filters = scenario == "filters"
    review = scenario == "review"
    export = scenario in ("export", "editor", "original", "preview", "presets")
    updates = scenario == "updates"
    chooser_test = scenario == "files"
    settings = scenario == "settings"
    devices = scenario == "devices"
    sources = scenario == "sources"
    onboarding = scenario == "onboarding"
    dock = scenario == "dock"
    start_in_app = reader or tasks or library or chapters or keyboard or filters or review or imported or export or updates or settings or devices or sources or dock or chooser_test
    # Input goes through an already-connected socket, never a global input
    # device. The example cannot start an input session on the user's display.
    address = runtime / env["WAYLAND_DISPLAY"]
    if address.parent != runtime or not address.is_socket() or address.is_symlink():
        raise RuntimeError("No private compositor socket")
    tool = binary.parent / "examples/headless-click"
    reference_dock = None
    reference_onboarding = None
    reference_sources = None
    reference_progress = None
    reference_readers = None
    reference_review = None
    reference_chooser = None
    reference_presets = None
    reference_download = None
    reference_cover = None
    reference_export = None
    reference_coverage = None
    for name, app in [("dioxus", binary.with_name("mangapoint")), ("native", binary)]:
        profile = runtime / name
        profile.mkdir()
        (profile / "settings.json").write_text(json.dumps({
            "setup_step": "Done" if start_in_app else "Reader", "update_check": False, "notifications": False,
            **({"library_dir": str(profile / "offline"), "ask_download_folder": planner,
                "page_quality": "Save"} if workflow or planner or start_in_app else {}),
            **({"setup_step": "Engine", "readers_listed": True,
                "color_screens_checked": True} if onboarding else {}),
            **({"export": {"output_dir": str(profile / "local-export")}} if export else {}),
            **({"export": {"output_dir": str(profile / "not-made" / "missing")}} if chooser_test else {}),
        }))
        if tasks:
            from runpy import run_path
            history = run_path(str(Path(__file__).parent / "tests/fixtures/tasks.py"))
            waiting = history["seed"](profile)
        if library:
            from runpy import run_path
            shelf = run_path(str(Path(__file__).parent / "tests/fixtures/library.py"))
            shelf["seed"](profile, seed_import)
        if chapters:
            from runpy import run_path
            chapter_test = run_path(str(Path(__file__).parent / "tests/fixtures/chapters.py"))
            chapter_test["seed"](profile)
        if reader:
            from runpy import run_path
            reader_test = run_path(str(Path(__file__).parent / "tests/fixtures/reader.py"))
        if imported or export or reader or chooser_test:
            seed_import(profile, pages=1 if imported else 5)
        if export:
            (profile / "local-export").mkdir()
        isolated = dict(env, MANGAPOINT_HOME=str(profile), GDK_BACKEND="wayland",
                        XDG_SESSION_TYPE="wayland", GDK_SCALE="1",
                        XDG_CACHE_HOME=str(profile / "cache"),
                        XDG_CONFIG_HOME=str(profile / "config"),
                        XDG_DATA_HOME=str(profile / "data"))
        if review:
            inbox = profile / "inbox"
            inbox.mkdir()
            isolated["MANGAPOINT_IMPORT_WATCH"] = str(inbox)
        if name == "dioxus":
            isolated = reference_env(isolated)
        if onboarding:
            # Check consent with no engine present. Never click Install or
            # contact a release endpoint. Reopen with our offline fixture.
            with ((output / f"{name}-consent.log").open("w") as log,
                  running([app], env=isolated, stdout=log, stderr=sp.STDOUT) as first):
                time.sleep(2)
                fullscreen(runtime, isolated)
                time.sleep(1)
                if first.poll() is not None:
                    raise RuntimeError(f"{name} exited before the engine prompt")
                sp.run(["grim", output / f"{name}-consent.png"], env=isolated,
                       check=True, timeout=5)
                check_colors(isolated, [(241, 607, "aa8d7e"), (1260, 850, "1e1916")])
            if any((profile / "suwayomi").rglob("*.jar")):
                raise RuntimeError(f"{name} installed an engine without consent")
        if catalog:
            install_fixture(profile)
        with contextlib.ExitStack() as cleanup:
            if updates:
                from runpy import run_path
                release = run_path(str(Path(__file__).parent / "tests/fixtures/updates.py"))
                url = cleanup.enter_context(release["releases"]())
                release["configure"](profile, isolated, url)
            if chooser_test:
                from runpy import run_path
                chooser = run_path(str(Path(__file__).parent / "tests/fixtures/chooser.py"))
                choose = cleanup.enter_context(chooser["portal"](profile, isolated))
            log = cleanup.enter_context((output / f"{name}.log").open("w"))
            process = cleanup.enter_context(running([app], env=isolated, stdout=log, stderr=sp.STDOUT))
            time.sleep(2)
            fullscreen(runtime, isolated)
            time.sleep(1)

            def click(x, y, *gesture):
                with socket.socket(socket.AF_UNIX) as client:
                    client.connect(str(address))
                    sp.run([tool, str(x), str(y), *map(str, gesture)], stdin=client, env=isolated,
                           check=True, timeout=5)

            @contextlib.contextmanager
            def hold(x, y):
                with socket.socket(socket.AF_UNIX) as client:
                    client.connect(str(address))
                    with running([tool, str(x), str(y), "hold"], stdin=client, env=isolated,
                                 stdout=sp.PIPE) as press:
                        if not select.select([press.stdout], [], [], 4)[0] or press.stdout.readline() != b"pressed\n":
                            raise RuntimeError("No press from the private pointer")
                        yield
                        if press.wait(timeout=4) != 0:
                            raise RuntimeError("Private press failed")

            def type_keys(*args):
                # libwayland takes ownership of this already-connected socket.
                with socket.socket(socket.AF_UNIX) as client:
                    client.connect(str(address))
                    fd = client.fileno()
                    sp.run(["wtype", "-s", "250", "-d", "180", *args],
                           env=dict(isolated, WAYLAND_SOCKET=str(fd)),
                           pass_fds=(fd,), check=True, timeout=8)

            def capture(page):
                if process.poll() is not None:
                    raise RuntimeError(f"{name} exited. See {output}/{name}.log")
                sp.run(["grim", output / f"{name}-{page}.png"], env=isolated,
                       check=True, timeout=5)
                print(f"Captured {name} {page}", flush=True)

            if dock:
                measurements = dock_walk(name, click, capture, isolated, hold, scale)
                if reference_dock is not None:
                    compare_dock(reference_dock, measurements, scale)
                reference_dock = measurements
            elif onboarding:
                first_run = onboarding_walk(name, profile, click, type_keys, capture, isolated)
                if reference_onboarding is not None and reference_onboarding != first_run:
                    raise RuntimeError("First-run profiles differ between apps")
                reference_onboarding = first_run
            elif sources:
                choices = sources_walk(name, profile, click, type_keys, capture, isolated)
                if reference_sources is not None and reference_sources != choices:
                    raise RuntimeError("Source choices or health checks differ between apps")
                reference_sources = choices
            elif devices:
                profiles = devices_walk(name, profile, click, type_keys, capture, isolated)
                if reference_readers is not None and reference_readers != profiles:
                    raise RuntimeError("Reader profiles or saved settings differ between apps")
                reference_readers = profiles
            elif settings:
                settings_walk(name, profile, click, type_keys, capture, isolated)
            elif updates:
                update_dialog(name, profile, click, capture, release)
            elif chooser_test:
                dialogs = chooser["walk"](profile, choose, click, capture, ROOT)
                if reference_chooser is not None and dialogs != reference_chooser:
                    raise RuntimeError("File chooser requests or exported reading positions differ")
                reference_chooser = dialogs
            elif scenario == "presets":
                from runpy import run_path
                panel = run_path(str(Path(__file__).parent / "tests/fixtures/presets.py"))
                snapshots = panel["walk"](
                    profile, click, type_keys, capture,
                    lambda points: check_colors(isolated, points),
                )
                if reference_presets is not None and snapshots != reference_presets:
                    raise RuntimeError("Saved preset settings differ between apps")
                reference_presets = snapshots
            elif scenario == "preview":
                from runpy import run_path
                canvas = run_path(str(Path(__file__).parent / "tests/fixtures/preview.py"))
                canvas["walk"](profile, click, type_keys, capture, lambda *box: pixels_in(isolated, *box))
            elif export:
                result, coverage = export_book(name, profile, click, type_keys, capture, isolated, scenario == "editor", scenario == "original")
                if reference_export is not None and reference_export != result:
                    raise RuntimeError("Output bytes differ outside the creation timestamp")
                reference_export = result
                if reference_coverage is not None:
                    ratio = coverage / reference_coverage
                    print(f"Native label coverage {ratio:.1%} of reference", flush=True)
                    if not 0.88 <= ratio <= 1.12:
                        raise RuntimeError("Text weight or placement differs from the original")
                reference_coverage = coverage
            elif reader:
                progress = reader_test["walk"](
                    profile, click, type_keys, capture, lambda *box: pixels_in(isolated, *box),
                )
            elif tasks:
                presets = history["walk"](
                    profile, click, type_keys, capture, lambda *box: pixels_in(isolated, *box),
                )
                if reference_presets is not None and presets != reference_presets:
                    raise RuntimeError("The settings saved from Tasks differ between apps")
                reference_presets = presets
            elif library:
                remaining = shelf["walk"](
                    name, profile, click, type_keys, capture,
                    lambda points: check_colors(isolated, points),
                    lambda *box: pixels_in(isolated, *box), hold,
                )
                displayed = pixels_in(isolated, 50, 250, 165, 180)
            elif chapters:
                chapter_test["exercise"](
                    profile, click, type_keys, capture,
                    lambda points: check_colors(isolated, points),
                    lambda *box: pixels_in(isolated, *box),
                )
            elif keyboard:
                keyboard_walk(profile, click, type_keys, capture, isolated)
            elif filters:
                filter_walk(profile, click, type_keys, capture, isolated)
            elif review:
                from runpy import run_path
                fixture = run_path(str(Path(__file__).parent / "tests/fixtures/review.py"))
                results = fixture["review"](
                    profile, click, type_keys, capture,
                    lambda points: check_colors(isolated, points),
                    lambda *box: pixels_in(isolated, *box),
                )
                if reference_review is not None:
                    for key, (details, images) in results.items():
                        old, originals = reference_review[key]
                        if details != old:
                            diff = [k for k in old.keys() | details.keys() if old.get(k) != details.get(k)]
                            raise RuntimeError(f"Different {key} data in {diff}")
                        if images != originals:
                            raise RuntimeError(f"Different cover or page bytes after {key}")
                reference_review = results
                displayed = pixels_in(isolated, 50, 250, 165, 180)
            elif imported:
                cover = edit_import(name, profile, click, type_keys, capture)
                if reference_cover is not None and reference_cover != cover:
                    raise RuntimeError("Different artwork for the same first page")
                reference_cover = cover
                displayed = pixels_in(isolated, 50, 250, 165, 180)
            else:
                capture("setup")
            for page, x, y, active in [] if start_in_app or onboarding else [
                ("search", 1260, 854, 652), ("library", 720, 863, 720),
                ("tasks", 1300, 863, 1317), ("settings", 1370, 863, 1385),
                ("export", 788, 863, 788)
            ]:
                click(x, y)
                time.sleep(1.5)
                for _ in range(12):
                    if selected(isolated, active):
                        break
                    time.sleep(0.25)
                else:
                    capture(f"failed-{page}")
                    raise RuntimeError(f"{name} did not activate {page}")
                capture(page)
                if catalog and not scenario and page in ("search", "library"):
                    sort_walk(page, click, capture, isolated)
                if catalog and page == "search":
                    click(705, 466)
                    type_keys("Sky Garden", "-s", "300", "-k", "Return")
                    time.sleep(2)
                    capture("results")
                    # Click the first cover, then wait for chapter discovery.
                    click(140, 305)
                    time.sleep(2)
                    capture("series")
                    click(1310, 95)
                    saved = profile / "library.json"
                    for _ in range(50):
                        if saved.exists() and '"Sky Garden"' in saved.read_text():
                            break
                        time.sleep(0.1)
                    else:
                        capture("failed-save")
                        raise RuntimeError(f"{name} did not save the selected series")
                    time.sleep(1)
                    capture("saved")
                    if workflow:
                        chapter_round_trip(saved, click, type_keys, capture, isolated)
                    if planner:
                        plan_chapter(saved, click, type_keys, capture)
            if catalog:
                (profile / "server-data/fixture.stop").touch()

        if reader or tasks or library or imported or review or settings or onboarding:
            # Restart the normal binary against the same disposable profile.
            time.sleep(0.4)
            if tasks:
                # Resume a batch from disk after the history cleanup.
                (profile / "queue.json").write_text(json.dumps(dict(
                    batches=[waiting], paused=True, next_id=5,
                )))
            (profile / "server-data/fixture.stop").unlink(missing_ok=True)
            with (output / f"{name}.log").open("a") as log, running(
                [app], env=isolated, stdout=log, stderr=sp.STDOUT
            ) as process:
                time.sleep(2)
                fullscreen(runtime, isolated)
                time.sleep(1)
                if reader:
                    finished = reader_test["reopen"](
                        profile, click, type_keys, capture, lambda *box: pixels_in(isolated, *box),
                    )
                    progress += (finished,)
                    if reference_progress is not None:
                        reader_test["compare"](reference_progress, progress)
                    reference_progress = progress
                    (profile / "server-data/fixture.stop").touch()
                    continue
                if tasks:
                    files = history["transfer"](
                        profile, click, capture, lambda *box: pixels_in(isolated, *box),
                    )
                    if reference_download is not None and files != reference_download:
                        raise RuntimeError("Downloaded bytes differ after pausing and resuming")
                    reference_download = files
                    (profile / "server-data/fixture.stop").touch()
                    continue
                if onboarding:
                    capture("reopened")
                    if not selected(isolated, 652):
                        raise RuntimeError(f"{name} did not return to Search after setup")
                    if json.loads((profile / "sources.json").read_text()) != first_run[1]:
                        raise RuntimeError(f"{name} changed first-run sources on restart")
                    (profile / "server-data/fixture.stop").touch()
                    continue
                if settings:
                    settings_walk(name, profile, click, type_keys, capture, isolated, reopen=True)
                    (profile / "server-data/fixture.stop").touch()
                    continue
                click(720, 863)
                time.sleep(1.5)
                capture("reopened-library")
                if library:
                    ids = [b["id"] for b in json.loads((profile / "library.json").read_text())["series"]]
                    if ids != ["my-import"] or shelf["files"](profile / "offline/my-import") != remaining:
                        raise RuntimeError(f"{name} did not restore the surviving import")
                    check_colors(isolated, [(377, 350, "1e1916")])
                if displayed != pixels_in(isolated, 50, 250, 165, 180):
                    raise RuntimeError(f"{name} showed a different cover after restart")
                click(144, 346)
                time.sleep(1.5)
                capture("reopened-book")
                (profile / "server-data/fixture.stop").touch()


def dock_scales(binary, output):
    for size, scale in [("1440x900", 1), ("2160x1350", 1.5)]:
        folder = output / f"{scale}x"
        folder.mkdir()
        with tempfile.TemporaryDirectory(prefix="mp-display-") as runtime:
            with private_display(Path(runtime), folder, size, scale) as env:
                compare(binary, Path(runtime), folder, env, True, "dock", scale)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("size", nargs="?", default="1440x900", choices=["1440x900", "840x900"])
    parser.add_argument("--compare", action="store_true",
                        help="Run the original and GPUI builds on the same private 1440x900 output")
    parser.add_argument("--catalog", action="store_true",
                        help="Include offline catalog search and chapters in the comparison")
    paths = parser.add_mutually_exclusive_group()
    scenarios = {
        "dock": "Check dock hover, press, selection and label bounds at 100% and 150%",
        "onboarding": "Check engine consent, source selection, reader and saved setup progress",
        "sources": "Retest, install, filter and remove sources in an offline catalog",
        "devices": "Edit and add readers and compare the complete saved profiles",
        "files": "Check system file requests and reading-state files on a private D-Bus",
        "settings": "Change downloads, files and animation settings and check on restart",
        "updates": "Test skipped updates, failed verification and retry on loopback",
        "original": "Compare color previews and original-quality CBZ and PDF exports",
        "presets": "Compare preset names, settings, confirmation dialogs and deletion",
        "preview": "Test zoom, page selection, damaged previews and recovery",
        "editor": "Apply crop, zoom and shading edits and compare the exported pages",
        "export": "Compare local XTC exports from the two real editors",
        "reader": "Read, zoom and resume local chapters across restarts",
        "tasks": "Check saved queue actions, retries, multi-file exports and presets",
        "library": "Compare poster motion, filtering and deletion with a mixed library",
        "chapters": "Exercise loading, empty results, partial sources and saved chapters offline",
        "keyboard": "Check typing, keyboard activation and the dock with both binaries",
        "filters": "Check filter panels, source persistence and actual search requests",
        "review": "Review, combine and resolve duplicate imports, comparing saved bytes on disk",
        "imported": "Edit an imported book, compare cover bytes and verify a restart",
        "planner": "Plan a chapter from the library and verify the quality override",
        "workflow": "Also download, read and upgrade a chapter in both temporary profiles",
    }
    for key, description in scenarios.items():
        paths.add_argument("--" + key, action="store_const", const=key,
                           dest="scenario", help=description)
    args = parser.parse_args()
    if args.scenario:
        args.catalog = True
    if args.catalog:
        args.compare = True
        if not shutil.which("wtype"):
            parser.error("--catalog needs wtype for the private Wayland keyboard")
    if args.compare and args.size != "1440x900":
        parser.error("--compare uses 1440x900 to match the original app's minimum size")
    os.chdir(ROOT)
    package = ["--locked", "-p", "mangapoint-gpui"]
    sp.run(["cargo", "test", *package], check=True)
    sp.run(["cargo", "build", *package], check=True)
    if args.compare:
        sp.run(["cargo", "build", *package, "--example", "headless-click"], check=True)
        sp.run(["cargo", "build", "--locked", "-p", "mangapoint"],
               env=reference_env(os.environ), check=True)
    metadata = sp.check_output(["cargo", "metadata", "--no-deps", "--format-version=1"])
    binary = Path(json.loads(metadata)["target_directory"]) / "debug/mangapoint-gpui"
    output = Path(tempfile.mkdtemp(prefix="mangapoint-screens-"))
    print(f"Captures in {output}", flush=True)
    if args.scenario == "dock":
        dock_scales(binary, output)
        return
    with tempfile.TemporaryDirectory(prefix="mp-display-") as runtime:
        with private_display(Path(runtime), output, args.size) as env:
            if args.compare:
                compare(binary, Path(runtime), output, env, args.catalog, args.scenario)
            else:
                walkthrough(binary, Path(runtime), output, env)


if __name__ == "__main__":
    main()
