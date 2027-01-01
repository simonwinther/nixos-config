"""Keyboard acceptance through real input in the bar's private compositor."""
import json
from pathlib import Path
import subprocess
import time


def exercise(context):
    def tap(key):
        context.send(f"key {key} 1")
        context.send(f"key {key} 0")

    def chord(modifiers, key):
        for modifier in modifiers:
            context.send(f"key {modifier} 1")
        tap(key)
        for modifier in reversed(modifiers):
            context.send(f"key {modifier} 0")

    def help_page():
        chord([42], 53)  # ?

    def dashboard():
        chord([125, 29], 32)  # Super+Ctrl+D

    # Place the caret between b and x, then fix the typo without losing def.
    picker = context.start(
        [str(context.binary), "--dmenu", "--inputonly", "--query", "abxdef"],
        "edit-input", stdout=subprocess.PIPE, text=True,
    )
    context.wait_for(lambda: context.settled_height(156))
    x = context.width // 2 - 240 + 50 + 16
    before = context.pixel("WAYLAND-1", x, 22)
    context.move(x, 29)
    context.send("272 1")
    context.send("272 0")
    context.wait_for(lambda: context.pixel("WAYLAND-1", x, 22) != before)
    context.capture("input-caret")
    tap(111)  # Delete
    tap(46)   # c
    tap(28)   # Enter
    assert picker.communicate(timeout=3)[0].rstrip("\n") == "abcdef"
    context.wait_for(context.no_backdrop)

    # Exercise the shipped clipboard shortcut in both styles.
    source = Path(__file__).resolve().parent.parent / "dotfiles/hypr/.config/hypr/defaults/bindings/clipboard.lua"
    context.control("eval", "dofile(" + json.dumps(str(source)) + ")")
    context.control("eval", 'hl.bind("SUPER + CTRL + D", hl.dsp.exec_cmd(' + json.dumps(str(context.binary) + " --panel controls") + '), {description="Toggle dashboard"})')
    context.move(context.width - 100, context.height - 100)
    dashboard()
    context.wait_for(lambda: context.settled_height(312))
    time.sleep(0.2)
    layers = context.control("-j", "layers")
    first = lambda: context.pixel("WAYLAND-1", context.width // 2 - 250, 70)
    selected = first()
    for down, up in [(36, 37), (38, 35)]:  # j/k, then l/h.
        tap(down)
        context.wait_for(lambda: first() != selected)
        tap(up)
        context.wait_for(lambda: first() == selected)
    tap(36)
    context.capture("dashboard-hjkl")
    help_page()
    context.wait_for(lambda: context.settled_height(252))
    context.capture("dashboard-help")
    help_page()
    context.wait_for(lambda: context.settled_height(312))
    assert first() != selected, "Help lost the dashboard selection"
    tap(37)
    context.wait_for(lambda: first() == selected)

    chord([29], 38)  # Ctrl+L: a literal l must be searchable.
    tap(38)
    time.sleep(0.12)
    context.wait_for(lambda: first() == selected)
    context.capture("dashboard-search-literal-l")
    tap(1)  # Leave search while retaining the filter.
    tap(14)
    tap(53)  # /: search for Bluetooth, including literal l and h.
    for key in (48, 38, 22, 18, 20, 24, 24, 20, 35):
        tap(key)
    tap(28)
    context.wait_for(lambda: context.settled_height(352))
    tap(1)
    context.wait_for(lambda: context.settled_height(312))
    help_page()
    context.wait_for(lambda: context.settled_height(252))
    tap(1)
    context.wait_for(lambda: context.settled_height(312))
    assert context.control("-j", "layers") == layers
    dashboard()
    context.wait_for(context.no_backdrop)

    clipboard_height = round(context.height * 0.6) + 16
    chord([56], 47)  # Alt+V follows the shipped binding into the current bar.
    context.wait_for(lambda: context.settled_height(clipboard_height))
    time.sleep(0.2)
    border = lambda: context.pixel("WAYLAND-1", round(context.width * 0.2) + 26, 125)
    history = border()
    for down, up in [(38, 35), (36, 37)]:  # Ctrl+L/H and Ctrl+J/K move one entry.
        chord([29], down)
        context.wait_for(lambda: border() != history)
        chord([29], up)
        context.wait_for(lambda: border() == history)
    tap(25)  # p previews immediately, without Escape.
    context.wait_for(lambda: border() != history)
    context.capture("clipboard-immediate-preview")
    help_page()
    context.wait_for(lambda: context.settled_height(252))
    context.capture("clipboard-preview-help")
    tap(1)
    context.wait_for(lambda: context.settled_height(clipboard_height))
    assert border() != history, "Help lost the preview"
    tap(1)
    context.wait_for(lambda: border() == history)
    help_page()
    context.wait_for(lambda: context.settled_height(304))
    context.capture("clipboard-help")
    tap(1)
    context.wait_for(lambda: context.settled_height(clipboard_height))
    # The long fourth clip has a scrollbar. Scrolling its preview keeps the
    # list focus, and clicking near the bottom of the preview never pastes.
    left = round(context.width * 0.2)
    right = context.width - left
    context.move(left + 56, 355)
    fourth = lambda: context.pixel("WAYLAND-1", left + 26, 355)
    context.wait_for(lambda: fourth() == history)
    context.move(right - 75, 470)
    thumb = lambda: context.pixel("WAYLAND-1", right - 27, 154)
    start = thumb()
    context.send("axis 0 15 1 0")
    context.wait_for(lambda: thumb() != start)
    assert fourth() == history, "Preview scrolling moved the history focus"
    context.capture("clipboard-scrolled")
    context.send("272 1")
    context.send("272 0")
    tap(104)  # Page Up
    context.wait_for(lambda: thumb() == start)
    assert not context.no_backdrop(), "Clicking the preview closed the clipboard"
    context.move(context.width - 100, context.height - 100)
    tap(53)  # / enters clipboard search; Ctrl+L moves to the next item.
    tap(25)  # p remains literal text while editing a search.
    help_page()
    context.wait_for(lambda: context.settled_height(304))
    tap(1)
    context.wait_for(lambda: context.settled_height(clipboard_height))
    tap(1)
    assert not context.no_backdrop(), "Help lost search focus"
    tap(1)
    context.wait_for(context.no_backdrop)

    # A fullscreen application covers the resting notch. Menus still open above
    # it, and closing one restores whatever the window mode showed before.
    notch = lambda: context.pixel("WAYLAND-1", context.width // 2 - 100, 3)
    resting = notch()
    client = context.start([str(context.fullscreen_client), "Notch fullscreen fixture"], "notch-fullscreen")
    try:
        def fixture_mode():
            return next((window["fullscreen"] for window in json.loads(context.control("-j", "clients"))
                         if window.get("class") == "hs-capture-fixture"), None)

        def toggle(mode, expected):
            context.control("eval", "hl.dispatch(hl.dsp.window.fullscreen({mode=" + json.dumps(mode) + "}))")
            context.wait_for(lambda: fixture_mode() == expected)

        def open_and_close_dashboard(name):
            dashboard()
            context.wait_for(lambda: context.settled_height(312))
            context.wait_for(lambda: notch() == resting)
            context.capture("motion-" + name + "-menu")
            dashboard()
            context.wait_for(context.no_backdrop)

        context.wait_for(lambda: fixture_mode() == 0)
        toggle("fullscreen", 2)
        context.wait_for(lambda: notch() != resting)
        covered = notch()
        context.capture("motion-fullscreen")
        open_and_close_dashboard("fullscreen")
        context.wait_for(lambda: notch() == covered)
        toggle("fullscreen", 0)
        context.wait_for(lambda: notch() == resting)
        toggle("maximized", 1)
        open_and_close_dashboard("maximized")
        time.sleep(0.2)
        assert notch() == resting, "Closing a menu hid the notch over a maximized window"
    finally:
        client.terminate()
        client.wait(timeout=3)

    context.style("native-clean")
    # Menus must paint above a fullscreen application, not just acquire focus.
    context.control("eval", 'hl.window_rule({match={class="hs-capture-fixture"},fullscreen=true})')
    client = context.start([str(context.fullscreen_client), "Native menu fullscreen fixture"], "fullscreen")
    try:
        context.wait_for(lambda: any(window.get("class") == "hs-capture-fixture" and window.get("fullscreen") == 2
                                    for window in json.loads(context.control("-j", "clients"))))
        context.control("eval", 'hl.bind("CTRL + K", hl.dsp.exec_cmd(' +
                        json.dumps(str(context.binary) + " --menu keybindings") +
                        '), {description="Open keybindings"})')
        first_row = lambda: context.pixel("WAYLAND-1", context.width // 2 - 210,
                                           context.height // 2 - 90)
        chord([29], 37)
        context.wait_for(lambda: context.settled_height(352))
        time.sleep(0.1)
        selected = first_row()
        context.move(context.width // 2, context.height // 2)
        # Reopen both during the close and after its surfaces have gone away.
        # Exercise navigation too: a visible stale frame must not pass.
        for delay in (0.0, 0.04, 0.12, 0.4):
            tap(1)
            time.sleep(delay)
            chord([29], 37)
            context.wait_for(lambda: context.settled_height(352), timeout=2)
            context.wait_for(lambda: first_row() == selected, timeout=2)
            chord([29], 36)
            context.wait_for(lambda: first_row() != selected, timeout=2)
            tap(103)  # Up restores the first row without toggling the shortcut.
            context.wait_for(lambda: first_row() == selected, timeout=2)
        context.capture("clean-rapid-reopen")
        tap(1)
        context.wait_for(context.no_backdrop, timeout=2)
        position = ("WAYLAND-1", context.width // 2, context.height // 2)
        context.move(50, context.height - 50)  # Captures include the pointer.
        background = context.pixel(*position)
        for name, modifiers, key, panel in (
            ("apps", [125], 57, "apps"),
            ("keybindings", [125], 37, "keybindings"),
            ("clipboard", [56], 47, "clipboard"),
            ("notifications", [125], 49, "notifications"),
        ):
            key_name = {"apps": "SUPER + SPACE", "keybindings": "SUPER + K",
                        "clipboard": "ALT + V", "notifications": "SUPER + N"}[name]
            if name != "clipboard":
                context.control("eval", "hl.bind(" + json.dumps(key_name) + ", hl.dsp.exec_cmd(" +
                                json.dumps(str(context.binary) + " --menu " + panel) + "))")
            chord(modifiers, key)
            context.wait_for(lambda: context.pixel(*position) != background)
            time.sleep(0.2)
            context.capture("clean-fullscreen-" + name)
            if name == "notifications":
                context.move(50, context.height - 50)
                context.send("272 1")
                context.send("272 0")
            else:
                tap(1)
            context.wait_for(context.no_backdrop)
            context.wait_for(lambda: context.pixel(*position) == background)
    finally:
        client.terminate()
        client.wait(timeout=3)

    dashboard()
    context.wait_for(lambda: context.settled_height(312))
    help_page()
    context.wait_for(lambda: context.settled_height(252))
    context.capture("dashboard-help-clean")
    tap(1)
    context.wait_for(lambda: context.settled_height(312))
    tap(1)
    context.wait_for(context.no_backdrop)
