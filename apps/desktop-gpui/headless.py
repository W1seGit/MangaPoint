#!/usr/bin/env python3
"""Run the Linux GPUI walkthrough on a private Wayland output."""
import argparse
import contextlib
import json
import os
import re
from pathlib import Path
import shutil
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
def private_display(runtime, output, size):
    env = os.environ.copy()
    # Never let the compositor, app or screenshot tool inherit a live display.
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK",
                "NIRI_SOCKET", "GPUI_HEADLESS", "XDG_ACTIVATION_TOKEN",
                "MANGAPOINT_NATIVE_SMOKE", "MANGAPOINT_SMOKE_CAPTURE",
                "MANGAPOINT_ONBOARDING", "MANGAPOINT_DEBUG_PORT"):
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
    config.write_text(f"output * mode {size}\nxwayland disable\ndefault_border none\n")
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
    env.update(MANGAPOINT_HOME=str(runtime / "profile"),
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


def selected(env, x):
    # The active dock item is a 50px clay circle. Sample the whole button
    # because its dark icon can cover any individual pixel.
    return pixels_in(env, x - 25, 838, 50, 50).count(bytes.fromhex("aa8d7e")) > 950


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


def plan_chapter(saved, click, capture):
    """Plan from a saved poster. The quality override must leave defaults alone."""
    click(720, 863)
    time.sleep(1.4)
    capture("shelf")
    click(140, 581)
    time.sleep(1.5)
    capture("planner")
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


def compare(binary, runtime, output, env, catalog=False, workflow=False, planner=False):
    # Input goes through an already-connected socket, never a global input
    # device. The example cannot start an input session on the user's display.
    address = runtime / env["WAYLAND_DISPLAY"]
    if address.parent != runtime or not address.is_socket() or address.is_symlink():
        raise RuntimeError("No private compositor socket")
    tool = binary.parent / "examples/headless-click"
    for name, app in [("dioxus", binary.with_name("mangapoint")), ("native", binary)]:
        profile = runtime / name
        profile.mkdir()
        (profile / "settings.json").write_text(json.dumps({
            "setup_step": "Reader", "update_check": False, "notifications": False,
            **({"library_dir": str(profile / "offline"), "ask_download_folder": planner,
                "page_quality": "Save"} if workflow or planner else {}),
        }))
        if catalog:
            install_fixture(profile)
        isolated = dict(env, MANGAPOINT_HOME=str(profile), GDK_BACKEND="wayland",
                        XDG_SESSION_TYPE="wayland", GDK_SCALE="1",
                        XDG_CACHE_HOME=str(profile / "cache"),
                        XDG_CONFIG_HOME=str(profile / "config"),
                        XDG_DATA_HOME=str(profile / "data"))
        if name == "dioxus":
            isolated = reference_env(isolated)
        with (output / f"{name}.log").open("w") as log, running(
            [app], env=isolated, stdout=log, stderr=sp.STDOUT
        ) as process:
            time.sleep(2)
            fullscreen(runtime, isolated)
            time.sleep(1)

            def click(x, y):
                with socket.socket(socket.AF_UNIX) as client:
                    client.connect(str(address))
                    sp.run([tool, str(x), str(y)], stdin=client, env=isolated,
                           check=True, timeout=5)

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

            capture("setup")
            for page, x, y, active in [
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
                        plan_chapter(saved, click, capture)
            if catalog:
                (profile / "server-data/fixture.stop").touch()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("size", nargs="?", default="1440x900", choices=["1440x900", "840x900"])
    parser.add_argument("--compare", action="store_true",
                        help="Run the original and GPUI builds on the same private 1440x900 output")
    parser.add_argument("--catalog", action="store_true",
                        help="Include offline catalog search and chapters in the comparison")
    paths = parser.add_mutually_exclusive_group()
    paths.add_argument("--planner", action="store_true",
                       help="Plan a chapter from the library and verify the quality override")
    paths.add_argument("--workflow", action="store_true",
                        help="Also download, read and upgrade a chapter in both temporary profiles")
    args = parser.parse_args()
    if args.workflow or args.planner:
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
    with tempfile.TemporaryDirectory(prefix="mp-display-") as runtime:
        with private_display(Path(runtime), output, args.size) as env:
            if args.compare:
                compare(binary, Path(runtime), output, env, args.catalog, args.workflow, args.planner)
            else:
                walkthrough(binary, Path(runtime), output, env)


if __name__ == "__main__":
    main()
