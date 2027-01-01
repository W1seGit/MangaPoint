"""A FileChooser portal for the two Linux test processes, on a private D-Bus."""
import contextlib
from pathlib import Path
from queue import Empty, Queue
import select
import subprocess
import threading


INTERFACE = """
<node><interface name="org.freedesktop.portal.FileChooser">
  <method name="OpenFile">
    <arg direction="in" type="s"/><arg direction="in" type="s"/>
    <arg direction="in" type="a{sv}"/><arg direction="out" type="o"/>
  </method>
  <method name="SaveFile">
    <arg direction="in" type="s"/><arg direction="in" type="s"/>
    <arg direction="in" type="a{sv}"/><arg direction="out" type="o"/>
  </method>
</interface></node>
"""


@contextlib.contextmanager
def portal(profile, env):
    try:
        from gi.repository import Gio, GLib
    except ImportError as exc:
        raise RuntimeError("--files requires Python with PyGObject, Gio and GLib") from exc

    # No service directories or activation of any desktop services.
    address = f"unix:path={profile}/portal-bus"
    config = profile / "bus.conf"
    config.write_text(f"""<busconfig>
        <type>session</type><listen>{address}</listen><auth>EXTERNAL</auth>
        <policy context="default"><allow user="{profile.owner()}"/>
        <allow own="*"/><allow send_destination="*"/><allow receive_sender="*"/>
        </policy></busconfig>""")
    service = subprocess.Popen(
        ["dbus-daemon", "--nofork", "--print-address=1", f"--config-file={config}"],
        env=env, stdout=subprocess.PIPE,
    )
    try:
        if not select.select([service.stdout], [], [], 4)[0]:
            raise RuntimeError("Private D-Bus did not start")
        bus = service.stdout.readline().decode().strip()
        if not bus.startswith(address + ",guid="):
            raise RuntimeError("Unexpected address from the private D-Bus")
        env["DBUS_SESSION_BUS_ADDRESS"] = bus
        context = GLib.MainContext.new()
        loop = GLib.MainLoop.new(context, False)
        answers = Queue()
        requests = Queue()

        def respond(connection, sender, obj, interface, method, args, invocation):
            _, title, options = args.unpack()
            token = options.pop("handle_token")
            peer = sender.removeprefix(":").replace(".", "_")
            handle = f"{obj}/request/{peer}/{token}"
            invocation.return_value(GLib.Variant("(o)", (handle,)))
            try:
                uris = answers.get_nowait()
            except Empty:
                uris = []
            # A real portal returns a request handle, then waits for input.
            # Deliver the signal in a separate dispatch after the client
            # has received the method reply and started reading responses.
            def reply(*_):
                data = {"uris": GLib.Variant("as", uris)}
                connection.emit_signal(
                    sender, handle, "org.freedesktop.portal.Request", "Response",
                    GLib.Variant("(ua{sv})", (0 if uris else 1, data)),
                )
                requests.put((method, title, options))
                return GLib.SOURCE_REMOVE

            timer = GLib.timeout_source_new(80)
            timer.set_callback(reply)
            timer.attach(context)

        context.push_thread_default()
        try:
            flags = Gio.DBusConnectionFlags
            connection = Gio.DBusConnection.new_for_address_sync(
                bus, flags.AUTHENTICATION_CLIENT | flags.MESSAGE_BUS_CONNECTION, None, None
            )
            connection.set_exit_on_close(False)
            code, = connection.call_sync(
                "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                "RequestName", GLib.Variant("(su)", ("org.freedesktop.portal.Desktop", 0)),
                GLib.VariantType.new("(u)"), Gio.DBusCallFlags.NONE, 3000, None
            ).unpack()
            if code != 1:
                raise RuntimeError("Private portal could not register")
            info = Gio.DBusNodeInfo.new_for_xml(INTERFACE)
            registration = connection.register_object(
                "/org/freedesktop/portal/desktop", info.interfaces[0], respond, None, None
            )
        finally:
            context.pop_thread_default()

        def choose(trigger, *paths):
            for path in paths:
                if not path.resolve().is_relative_to(profile.resolve()):
                    raise ValueError("Test choices must stay inside the disposable profile")
            answers.put([path.as_uri() for path in paths])
            trigger()
            try:
                return requests.get(timeout=5)
            except Empty as error:
                raise RuntimeError(f"No file chooser request from {profile.name}") from error

        thread = threading.Thread(target=loop.run, daemon=True)
        thread.start()
        try:
            yield choose
        finally:
            loop.quit()
            thread.join(timeout=3)
            connection.unregister_object(registration)
            connection.close_sync(None)
    finally:
        service.terminate()
        try:
            service.wait(timeout=4)
        except subprocess.TimeoutExpired:
            service.kill()
            service.wait()
        service.stdout.close()


def walk(profile, choose, click, capture, root):
    """Verify the portal traffic and the effect of each returned file."""
    import json
    import time

    requests = []

    def step(x, y, label, delay=0.85):
        click(x, y)
        time.sleep(delay)
        capture(label)

    def pick(x, y, label, *paths):
        method, title, options = choose(lambda: click(x, y), *paths)
        if "current_folder" in options:
            folder = bytes(options["current_folder"]).rstrip(b"\0").decode()
            options["current_folder"] = str(Path(folder).relative_to(profile))
        if not title:
            raise RuntimeError(f"Missing chooser title at {label}")
        requests.append((method, title, options))
        time.sleep(0.85)
        capture(label)
        return options

    step(1386, 865, "settings", 1.15)
    step(226, 336, "preferences")
    state = profile / "reading state.mpstate"
    save = pick(890, 183, "saved", state)
    if save.get("current_name") != "mangapoint-reading.mpstate":
        raise RuntimeError("Incorrect default reading state name")
    data = json.loads(state.read_text())
    if data["format"] != "mangapoint-state":
        raise RuntimeError("Save did not produce a reading-state file")
    # An unmatched website book must survive a load/save cycle.
    source = profile / "browser.json"
    data["books"].append({
        "fingerprint": "12" * 32, "size": 12345, "fileName": "Cloud book.cbz",
        "title": "Cloud book", "chapters": 6, "lastReadAt": 555000,
        "position": {"chapter": 1, "page": 9}, "chaptersRead": [0],
    })
    source.write_text(json.dumps(data))
    load = pick(993, 182, "loaded", source)
    for dialog in [save, load]:
        if dialog.get("filters") != [("Reading state", [(0, "*.mpstate"), (0, "*.json")])]:
            raise RuntimeError("Both supported reading-state extensions should be available")
    again = profile / "exported.json"
    pick(890, 183, "resaved", again)
    state = json.loads(again.read_text())
    del state["savedAt"]
    if not any(b["fileName"] == "Cloud book.cbz" and b["position"]["page"] == 9
               for b in state["books"]):
        raise RuntimeError(f"{profile.name} lost the website book or its saved page")

    step(220, 287, "storage")
    export = profile / "New exports"
    export.mkdir()
    folder = pick(906, 183, "new-export-folder", export)
    if not folder["directory"] or folder["current_folder"] != ".":
        raise RuntimeError("The export dialog should fall back to the nearest existing parent")
    pick(908, 377, "keep-download-folder")
    settings = json.loads((profile / "settings.json").read_text())
    if settings["export"]["output_dir"] != str(export) or settings["library_dir"] != str(profile / "offline"):
        raise RuntimeError("Folder selection changed the wrong setting")

    # Choose a disposable reader folder. Never start an export.
    step(788, 862, "sample", 1.5)
    click(1188, 584, "scroll", 18)
    time.sleep(0.75)
    step(1172, 320, "on-reader")
    click(1190, 583, "scroll", 15)
    time.sleep(0.75)
    step(1350, 258, "drive-menu")
    reader = profile / "Reader"
    reader.mkdir()
    pick(1227, 352, "reader-folder", reader)
    settings = json.loads((profile / "settings.json").read_text())
    if not any(s.get("reader_dir") == str(reader) for s in settings["reader_setups"].values()):
        raise RuntimeError("Browse did not save the reader folder")
    if any(reader.iterdir()):
        raise RuntimeError("Picking a reader folder must not write any files")

    step(721, 862, "library", 1.3)
    step(1351, 50, "menu")
    pick(1239, 139, "cancel-folder")
    photo = profile / "One day.jpeg"
    photo.write_bytes((root / "docs/screenshots/library.jpg").read_bytes())
    step(1351, 50, "files-menu")
    library = pick(1232, 96, "review", photo)
    if not library["multiple"] or len(library["filters"][0][1]) != 15:
        raise RuntimeError("Import should offer all 15 formats and multiple selection")
    pick(389, 374, "cancel-cover")
    more = pick(717, 699, "cancel-more-files")
    if more != library:
        raise RuntimeError("File choices changed when adding more to an open review")
    pick(870, 700, "cancel-more-folders")
    return requests, state
