"""Create, edit, apply and remove a preset through the export panel."""
import json
import time


def walk(profile, click, type_keys, capture, check):
    path = profile / "presets.json"
    history = []

    def snap(label, delay=0.8):
        time.sleep(delay)
        capture(label)

    def expect(names):
        for _ in range(30):
            if path.exists():
                document = json.loads(path.read_text())
                if [p["name"] for p in document["presets"]] == names:
                    history.append(document)
                    return document["presets"]
            time.sleep(0.1)
        raise RuntimeError(f"{profile.name} did not save the expected presets {names}")

    def rename(text, label):
        click(59, 228)
        type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", "-d", "20", text, "-k", "Return")
        snap(label)

    click(788, 862)
    snap("sample", 1.5)
    click(156, 222)
    snap("created")
    expect(["My preset"])
    long = "Some really long custom name that goes on and on forever"
    rename(long, "long")
    expect([long[:40]])
    rename("   Paper   ", "trimmed")
    original = expect(["Paper"])[0]

    click(91, 121)
    snap("load")
    check([(503, 428, "3b2f2a")])
    click(885, 506)
    snap("loaded")
    click(84, 244, "scroll", 4)
    snap("bottom")
    click(207, 200, "hover")
    snap("hover", 0.21)
    check([(142, 196, "3b2f2a")])
    click(207, 200)
    snap("overwrite")
    check([(503, 428, "3b2f2a")])
    click(885, 496)
    snap("saved")
    check([(1187, 748, "3b2f2a")])
    updated = expect(["Paper"])[0]
    if updated["settings"]["layout"] != "Webtoon" or original["settings"] == updated["settings"]:
        raise RuntimeError(f"{profile.name} did not store the loaded Manhwa settings")

    click(238, 196)
    snap("remove")
    check([(503, 428, "3b2f2a")])
    type_keys("-k", "Escape")
    snap("kept")
    if expect(["Paper"])[0] != updated:
        raise RuntimeError(f"{profile.name} changed a preset when deletion was canceled")
    click(238, 196)
    time.sleep(0.5)
    click(890, 494)
    snap("deleted")
    check([(1187, 748, "3b2f2a")])
    expect([])
    return history
