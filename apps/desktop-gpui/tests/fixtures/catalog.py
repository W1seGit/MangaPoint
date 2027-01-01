#!/usr/bin/env python3
"""Disposable local Koma test double for the headless desktop checks.

Installed only under a temporary profile. Speaks HTTP to the unmodified Rust
client, including the server's per-launch Basic authentication. No internet,
third party dependencies or downloaded books.
"""
import base64
from functools import lru_cache
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import struct
import sys
import time
from threading import Lock
import zlib


def setting(key):
    prefix = "-Dsuwayomi.tachidesk.config.server." + key + "="
    return next(arg[len(prefix):] for arg in sys.argv if arg.startswith(prefix))


TITLES = (
    "Sky Garden", "Sky Garden After the Rain", "Sky Garden Almanac",
    "Sky Garden and the Keeper of the Last Mountain Railway",
    "The Sky Garden Club", "Sky Garden Notes", "Sky Garden in Winter",
    "Sky Garden Atlas", "Sky Garden: Lanterns on the Water",
)
PREFIX = "eu.kanade.tachiyomi.extension."
# The fixture models catalog metadata only. No extension code is fetched or
# executed. Stable numeric IDs let the existing chapter tests use the same data.
EXTENSIONS = (
    ("all.mangadex", "MangaDex"),
    ("all.mangafire", "MangaFire"),
    ("en.mangapill", "MangaPill"),
    ("en.mangabuddy", "MangaK"),
    ("en.mangakatana", "MangaKatana"),
    ("en.asurascans", "Asura Scans"),
    ("en.flamecomics", "Flame Comics"),
    ("all.mangaplus", "MANGA Plus by SHUEISHA"),
    ("all.webtoons", "Webtoons.com"),
    ("en.garden", "Garden Station"),
    ("ja.garden", "Garden East"),
    ("all.night", "Garden at Night"),
    ("es.garden", "Garden South"),
) + tuple((f"en.fixture{i}", f"Sample shelf {i:02}") for i in range(1, 61))
LOCK = Lock()
INSTALLED = {PREFIX + k for k, _ in EXTENSIONS[:2]}


def extensions():
    return [dict(pkgName=PREFIX + key, name=name, lang=key.split(".")[0],
                 isInstalled=PREFIX + key in INSTALLED,
                 isNsfw=(key == "all.night"), hasUpdate=False)
            for key, name in EXTENSIONS]


@lru_cache(maxsize=16)
def page(index):
    # Distinct, reproducible pages with ink, margins and asymmetric corners.
    width, height = 480, 720
    def chunk(tag, data):
        return (struct.pack(">I", len(data)) + tag + data
                + struct.pack(">I", zlib.crc32(tag + data)))
    color = (0x793F59, 0x316868, 0x815A32, 0x46446B)[index % 4]
    accent = color.to_bytes(3, "big")
    ink, paper = b"\x21\x1e\x21", b"\xfa\xf2\xe0"
    rows = bytearray()
    for y in range(height):
        row = paper * width
        if 20 <= y < height-20:
            row = paper * 20 + accent * (width-40) + paper * 20
            if 50 <= y < 360:
                x = 80 + (index * 17) % 280
                r = int(max(0, 52**2 - (y - 156)**2) ** .5)
                row = row[:3*(x-r)] + paper * (2*r) + row[3*(x+r):]
            if 260 <= y < 480:
                x = 30 + (y-260) * 3 // 2
                row = row[:3*x] + ink * 60 + row[3*(x+60):]
            if 540 <= y < 646 and (y - 540) % 24 < 9:
                row = row[:156] + paper * 265 + row[951:]
        rows.extend(b"\0" + row)
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b""))


def series(number):
    index = number % 100
    return dict(id=number, title=TITLES[index % len(TITLES)],
                description="A train arrives at a mountain garden once every seven years. "
                            "The new station keeper must decide who takes the last ride home.",
                author="R. Hill", artist="N. Park", genre=["Adventure", "Fantasy"],
                status="ONGOING", thumbnailUrl=f"/cover/{index}.png")


def answer(query):
    if "aboutServer" in query:
        return {"aboutServer": {"name": "Test catalog", "version": "1", "buildType": "test"}}
    if "addExtensionStore" in query or "removeExtensionStore" in query:
        return {}
    if "fetchExtensions" in query:
        return {"fetchExtensions": {"extensions": extensions()}}
    if "updateExtension" in query:
        pkg = re.search(r'updateExtension\(input:\{id:"([^"]+)"', query)[1]
        if not any(PREFIX + key == pkg for key, _ in EXTENSIONS):
            raise ValueError("Not in the test store")
        with LOCK:
            if "uninstall:true" in query:
                INSTALLED.discard(pkg)
            elif "install:true" in query:
                INSTALLED.add(pkg)
            else:
                raise ValueError("Unsupported extension patch")
            (root / "fixture-installed.json").write_text(json.dumps(sorted(INSTALLED)))
        return {"updateExtension": {"extension": dict(pkgName=pkg, isInstalled=pkg in INSTALLED)}}
    if "sources(" in query:
        # The profile-writer test holds a catalog reply while issuing an
        # unrelated write. A normal launch has no such file.
        gate = root / "fixture.hold"
        if gate.exists():
            (root / "fixture.waiting").touch()
            end = time.monotonic() + 5
            while gate.exists() and time.monotonic() < end:
                time.sleep(0.01)
        return {"sources": {"nodes": [
            dict(id=str(i), name=ext["name"], lang="en" if ext["lang"] == "all" else ext["lang"],
                 isNsfw=ext["isNsfw"])
            for i, ext in enumerate(extensions(), 1) if ext["isInstalled"]
        ]}}
    if "fetchSourceManga" in query:
        source = int(re.search(r'source:"(\d+)"', query)[1])
        # Only the search-controls walkthrough creates this trace. Record
        # source IDs and whether the known fixture query was reused.
        trace = root / "fixture-searches"
        if trace.is_file():
            with trace.open("a") as log:
                print(source, 'query:"Sky Garden"' in query, file=log)
        items = [series(100 * source + i) for i in range(len(TITLES))]
        # Let one source fail the reference search. The rest complete all
        # checks, including the download and validation of a real PNG.
        if source != 2 and 'query:"One Piece"' in query:
            items[0]["title"] = "One Piece"
        return {"fetchSourceManga": dict(hasNextPage=False, mangas=items)}
    if "fetchChapters" in query:
        manga = int(re.search(r'mangaId:(\d+)', query)[1])
        # The chapter workflow changes the reply between visits to the
        # same saved series, without going online or altering the library.
        fixture = root / "fixture-chapters.json"
        options = json.loads(fixture.read_text()) if fixture.exists() else {}
        if options.get("wait"):
            (root / "fixture-chapters.waiting").touch()
            deadline = time.monotonic() + 8
            while fixture.exists() and time.monotonic() < deadline:
                time.sleep(0.02)
        if manga in options.get("unavailable", []):
            raise ValueError("Source unavailable for this series")
        return {"fetchChapters": {"chapters": [
            dict(id=manga*1000+i, name=f"Chapter {i}: The Garden", chapterNumber=i,
                 scanlator="Garden Club", uploadDate=1720000000000 + i*86400000,
                 isDownloaded=False) for i in range(options.get("count", 24), 0, -1)
            if i not in options.get("missing", [])
        ]}}
    if "fetchChapterPages" in query:
        n = int(re.search(r'chapterId:(\d+)', query)[1])
        return {"fetchChapterPages": {"pages": [f"/page/{n}/{i}.png" for i in range(5)]}}
    if "chapter(id:" in query:
        n = int(re.search(r'chapter\(id:(\d+)', query)[1])
        return {"chapter": dict(manga=series(n//1000), pageCount=5, isDownloaded=False)}
    if "manga(id:" in query or "fetchManga" in query:
        n = int(re.search(r'id:(\d+)', query)[1])
        result = {"manga": series(n)}
        return {"fetchManga": result} if "fetchManga" in query else result
    raise ValueError("Unexpected catalog operation")


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, kind, data):
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.headers.get("Authorization") != self.server.expected:
            return self.send_error(401)
        match = re.fullmatch(r"/(?:cover|page/\d+)/(\d+)\.png", self.path)
        if not match:
            return self.send_error(404)
        # Let the Tasks comparison interrupt an actual partially downloaded
        # chapter. Keep chapter 5 and the first page of chapter 6 unblocked.
        gate = root / "fixture-pages.wait"
        if self.path.startswith("/page/100006/") and match[1] != "0" and gate.exists():
            (root / "fixture-pages.requested").touch()
            until = time.monotonic() + 15
            while gate.exists() and time.monotonic() < until:
                time.sleep(0.02)
            if not root.exists():
                return
        self.reply("image/png", page(int(match[1])))

    def do_POST(self):
        if self.headers.get("Authorization") != self.server.expected:
            return self.send_error(401)
        size = int(self.headers.get("Content-Length", 0))
        if not 0 < size <= 65536:
            return self.send_error(400)
        try:
            query = json.loads(self.rfile.read(size))["query"]
            data = answer(query)
        except (ValueError, KeyError, TypeError) as error:
            return self.send_error(400, str(error))
        self.reply("application/json", json.dumps({"data": data}).encode())


if __name__ == "__main__":
    assert setting("ip") == "127.0.0.1"
    assert setting("authMode") == "BASIC_AUTH"
    for key in ("kcefEnabled", "webUIEnabled", "initialOpenInBrowserEnabled", "systemTrayEnabled"):
        assert setting(key) == "false"
    root = Path(setting("rootDir"))
    record = root / "fixture-installed.json"
    if record.exists():
        INSTALLED = set(json.loads(record.read_text()))
    with ThreadingHTTPServer(("127.0.0.1", int(setting("port"))), Handler) as http:
        pair = (setting("authUsername") + ":" + setting("authPassword")).encode()
        http.expected = "Basic " + base64.b64encode(pair).decode()
        # Exercise real watchdog recovery without sending process signals.
        (root / "fixture.pid").write_text(str(os.getpid()))
        http.timeout = 0.1
        while root.exists():
            stop = root / "fixture.stop"
            if stop.exists():
                stop.unlink()
                break
            http.handle_request()
