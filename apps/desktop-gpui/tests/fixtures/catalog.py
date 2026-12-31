#!/usr/bin/env python3
"""Disposable local Suwayomi test double for the headless desktop checks.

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
SOURCES = ("MangaDex", "MangaFire")
PREFIX = "eu.kanade.tachiyomi.extension.all."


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
        return {"fetchExtensions": {"extensions": [
            dict(pkgName=PREFIX + name.lower(), name=name, lang="all",
                 isInstalled=True, isNsfw=False, hasUpdate=False) for name in SOURCES
        ]}}
    if "sources(" in query:
        return {"sources": {"nodes": [
            dict(id=str(i), name=name, lang="en", isNsfw=False)
            for i, name in enumerate(SOURCES, 1)
        ]}}
    if "fetchSourceManga" in query:
        source = int(re.search(r'source:"(\d+)"', query)[1])
        return {"fetchSourceManga": dict(hasNextPage=False, mangas=[
            series(100 * source + i) for i in range(len(TITLES))
        ])}
    if "fetchChapters" in query:
        manga = int(re.search(r'mangaId:(\d+)', query)[1])
        return {"fetchChapters": {"chapters": [
            dict(id=manga*1000+i, name=f"Chapter {i}: The Garden", chapterNumber=i,
                 scanlator="Garden Club", uploadDate=1720000000000 + i*86400000,
                 isDownloaded=False) for i in range(24, 0, -1)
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
    root = Path(setting("rootDir"))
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
