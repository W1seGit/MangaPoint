#!/usr/bin/env python3
"""Run the Linux GPUI walkthrough on a private Wayland output."""
import argparse
import contextlib
import json
import os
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
            if sockets:
                break
            time.sleep(0.05)
        else:
            raise RuntimeError("Private compositor timed out")
        if server.poll() is not None:
            raise RuntimeError(f"Private compositor failed. See {output}/sway.log")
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


def selected(env, x):
    # The active dock item is a 50px clay circle. Sample the whole button
    # because its dark icon can cover any individual pixel.
    shot = sp.check_output(
        ["grim", "-g", f"{x - 25},838 50x50", "-t", "ppm", "-"],
        env=env, timeout=5,
    )
    header, pixels = shot.split(b"255\n", 1)
    if not header.startswith(b"P6") or len(pixels) != 50 * 50 * 3:
        raise RuntimeError("Unexpected dock capture geometry")
    return pixels.count(bytes.fromhex("aa8d7e")) > 950


def reference_env(base):
    # A local libxdo can support the legacy WebView build on machines that
    # only have native desktop dependencies installed system-wide.
    env = dict(base)
    lib = CACHE / "libxdo"
    if (lib / "libxdo.so").is_file():
        for key in ("LIBRARY_PATH", "LD_LIBRARY_PATH"):
            env[key] = os.pathsep.join(filter(None, [env.get(key), str(lib)]))
    return env


def compare(binary, runtime, output, env):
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
            "setup_step": "Reader", "update_check": False,
        }))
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
            time.sleep(3)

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
                with socket.socket(socket.AF_UNIX) as client:
                    client.connect(str(address))
                    sp.run([tool, str(x), str(y)], stdin=client, env=isolated,
                           check=True, timeout=5)
                time.sleep(1.5)
                for _ in range(12):
                    if selected(isolated, active):
                        break
                    time.sleep(0.25)
                else:
                    capture(f"failed-{page}")
                    raise RuntimeError(f"{name} did not activate {page}")
                capture(page)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("size", nargs="?", default="1440x900", choices=["1440x900", "840x900"])
    parser.add_argument("--compare", action="store_true",
                        help="Run the original and GPUI builds on the same private 1440x900 output")
    args = parser.parse_args()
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
            run = compare if args.compare else walkthrough
            run(binary, Path(runtime), output, env)


if __name__ == "__main__":
    main()
