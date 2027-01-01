"""Exercise the export canvas with real pointer, keyboard, and disk changes."""
import time


def walk(profile, click, type_keys, capture, pixels):
    def snap(label, delay=0.75):
        time.sleep(delay)
        capture(label)

    def step(x, y, label, delay=0.75):
        click(x, y)
        snap(label, delay)

    def expect(x, y, color):
        actual = pixels(x, y, 1, 1).hex()
        if actual != color:
            raise RuntimeError(
                f"{profile.name} preview at {x},{y} expected {color}, got {actual}"
            )

    def expect_zoom(first, second, third):
        # Three points inside the sample's white margin at different scales.
        for y, on_page in ((180, first), (310, second), (464, third)):
            expect(410, y, "ffffff" if on_page else "1e1916")

    step(790, 863, "sample", 1.55)
    # A disabled primary button fades as one layer. The dark lettering
    # must stay readable against the tinted background.
    red = pixels(1164, 771, 202, 25)[0::3]
    if min(red) > 27 or max(red) not in range(86, 93):
        raise RuntimeError(f"{profile.name} disabled export label lost contrast")
    expect_zoom(True, True, True)
    step(1059, 29, "zoom-menu")
    expect(1043, 103, "161210")
    step(327, 232, "dismiss")
    expect(1043, 103, "1e1916")
    expect(302, 128, "3b2f2a")  # dismissing over thumbnail 2 keeps page 1
    click(1059, 29)
    time.sleep(0.4)
    step(990, 194, "percent")
    expect_zoom(False, True, True)
    click(920, 28, "drag", 1002, 28)
    snap("drag")
    expect_zoom(False, False, False)
    click(998, 28)
    type_keys("-M", "ctrl", "-k", "a", "-m", "ctrl", "125", "-k", "Return")
    snap("enter")
    expect_zoom(False, False, True)
    click(1059, 28)
    time.sleep(0.4)
    type_keys("-k", "Escape")
    snap("escape")
    expect(1043, 103, "1e1916")
    expect_zoom(False, False, True)
    click(1059, 29)
    time.sleep(0.4)
    step(990, 74, "fit")
    expect_zoom(True, True, True)
    # Page 4 is the second half of the third source. Fitting the whole
    # spread moves it to page 3. Splitting it again while looking at
    # the following picture should move that picture to page 5.
    click(95, 514)
    time.sleep(0.65)
    step(91, 385, "spreads")
    step(331, 498, "fourth")
    expect(303, 513, "3b2f2a")
    click(226, 460)
    capture("merging")
    snap("merged", 1.25)
    expect(303, 385, "3b2f2a")
    expect(585, 400, "969696")
    step(331, 498, "following")
    expect(585, 400, "888888")
    click(57, 488)
    capture("splitting")
    snap("split", 1.25)
    expect(303, 648, "3b2f2a")
    expect(585, 400, "888888")
    click(331, 114)
    time.sleep(0.65)
    click(91, 385)
    time.sleep(0.65)
    click(95, 514)
    time.sleep(0.65)
    step(250, 682, "add")
    type_keys("-k", "Tab", "-k", "Tab")
    snap("book-focus")
    expect(815, 417, "3b2f2a")
    if profile.name == "native":
        # A transparent row should retain its background under the ring.
        region = pixels(513, 406, 414, 70)
        blue = sum(b > 175 and r < 95 for r, b in zip(region[::3], region[2::3]))
        if not 150 < blue < 2600:
            raise RuntimeError(f"Unexpected book focus ring ({blue} blue pixels)")

    root = profile / "offline/my-import"
    page = root / "chapter-2/00001.img"
    good = page.read_bytes()
    page.write_bytes(b"bad page")
    (root / "chapter-1").rename(profile / "missing")
    step(635, 438, "missing", 1.55)
    for label in ("missing", "damaged"):
        if label == "damaged":
            step(1230, 138, label, 1.2)
        # Both the missing directory and the decode failure show a red
        # inline message with no thumbnails from the previous chapter.
        strip = pixels(310, 72, 750, 26)
        red = sum(r > 170 and g < 160 and b < 160
                  for r, g, b in zip(strip[0::3], strip[1::3], strip[2::3]))
        if red < 100:
            raise RuntimeError(f"No error message for {label} ({red} red pixels)")
        expect(302, 128, "1e1916")

    step(1225, 258, "phone-damaged", 1.25)
    expect(335, 108, "ffffff")
    expect(714, 194, "000000")
    step(1232, 107, "phone-missing", 1.2)
    expect(302, 128, "1e1916")
    expect(714, 194, "000000")
    (profile / "missing").rename(root / "chapter-1")
    page.write_bytes(good)
    step(1230, 138, "phone-fixed", 1.25)
    expect(335, 108, "46446b")
    # WebKit can keep the failed main image cached even after the file
    # was repaired. The native canvas should always pick up the new bytes.
    if profile.name == "native":
        expect(714, 194, "46446b")
    step(1223, 335, "ready", 1.45)
    expect(404, 340, "494949")
    step(333, 750, "overview", 1.1)
    expect(302, 496, "3b2f2a")
    step(507, 479, "selected", 1.2)
    expect(302, 376, "3b2f2a")
    expect(404, 340, "585858")
    step(734, 70, "solo", 1.15)
    expect(404, 340, "1e1916")
    click(615, 410, "scroll", 4)
    snap("scrolled")
    step(734, 70, "both", 1.2)
    expect(302, 496, "3b2f2a")
    expect(404, 340, "616161")
