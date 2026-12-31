#!/usr/bin/env python3
"""Run the Linux GPUI walkthrough on a private Wayland output."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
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


def walkthrough(binary, runtime, output, size):
    env = os.environ.copy()
    # Never let the compositor, app or screenshot tool inherit a live display.
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK",
                "NIRI_SOCKET", "GPUI_HEADLESS", "XDG_ACTIVATION_TOKEN"):
        env.pop(key, None)
    env.update(XDG_RUNTIME_DIR=str(runtime), XDG_CURRENT_DESKTOP="sway",
               DBUS_SESSION_BUS_ADDRESS=f"unix:path={runtime}/bus")
    prefix = Path.home() / ".cache/mangapoint-gpui/headless/usr"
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
            if sockets:
                break
            time.sleep(0.05)
        else:
            raise RuntimeError("Private compositor timed out")
        if server.poll() is not None:
            raise RuntimeError(f"Private compositor failed. See {output}/sway.log")
        env.update(WAYLAND_DISPLAY=sockets[0].name, MANGAPOINT_HOME=str(runtime / "profile"),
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("size", nargs="?", default="1440x900", choices=["1440x900", "840x900"])
    args = parser.parse_args()
    os.chdir(ROOT)
    package = ["--locked", "-p", "mangapoint-gpui"]
    sp.run(["cargo", "test", *package], check=True)
    sp.run(["cargo", "build", *package], check=True)
    metadata = sp.check_output(["cargo", "metadata", "--no-deps", "--format-version=1"])
    binary = Path(json.loads(metadata)["target_directory"]) / "debug/mangapoint-gpui"
    output = Path(tempfile.mkdtemp(prefix="mangapoint-screens-"))
    print(f"Captures in {output}", flush=True)
    with tempfile.TemporaryDirectory(prefix="mp-display-") as runtime:
        walkthrough(binary, Path(runtime), output, args.size)


if __name__ == "__main__":
    main()
