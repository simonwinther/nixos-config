"""Bars, menus and hotplugging on several outputs of the private compositor."""
import json
import os
import re
import signal
import subprocess
import time

WIDTH, HEIGHT = 1920, 1080


def exercise(context):
    control, panel, wait_for = context.control, context.panel, context.wait_for

    def monitors():
        return json.loads(control("-j", "monitors"))

    def layers(prefix):
        return {
            layer["namespace"].removeprefix(prefix)
            for output in json.loads(control("-j", "layers")).values()
            for level in output["levels"].values()
            for layer in level
            if layer["namespace"].startswith(prefix)
        }

    def bars():
        return {name for name in layers("desktop-bar-") if not name.startswith("panel-")}

    def opened(*names):
        return lambda: layers("desktop-bar-panel-") == set(names)

    def dispatch(**target):
        fields = ",".join(f"{key}={json.dumps(value)}" for key, value in target.items())
        control("eval", "hl.dispatch(hl.dsp.focus({" + fields + "}))")

    def focus(name):
        dispatch(monitor=name)
        wait_for(lambda: next(m["focused"] for m in monitors() if m["name"] == name))

    def workspace(name):
        return next(m["activeWorkspace"]["id"] for m in monitors() if m["name"] == name)

    def move(name, x, y):
        left = order.index(name) * WIDTH
        context.send(f"absolute {round(left + x)} {round(y)} {len(order) * WIDTH} {HEIGHT}")

    def click():
        context.send("272 1")
        context.send("272 0")

    def shown(name, numbers):
        lines = re.findall(
            rf"bar-workspaces output={re.escape(name)} visible=(\[.*\])",
            (context.root / "bar.log").read_text(),
        )
        return bool(lines) and json.loads(lines[-1]) == numbers

    def plug(position):
        known = {m["name"] for m in monitors()}
        control("output", "create", "headless")
        name = wait_for(lambda: next((m["name"] for m in monitors() if m["name"] not in known), None))
        control("eval", f'hl.monitor({{output={json.dumps(name)},mode="{WIDTH}x{HEIGHT}@60",position="{position * WIDTH}x0",scale=1}})')
        return name

    # Connected outputs get a bar without a reload or a list of names.
    first = context.monitor
    second, third = plug(1), plug(2)
    order = [first, second, third]
    wait_for(lambda: bars() == set(order))

    # A new output receives the next unused workspace, often above ten.
    for name, numbers in ((second, (13, 15)), (third, (14,))):
        for number in numbers:
            control("eval", f'hl.workspace_rule({{workspace="{number}",monitor={json.dumps(name)},persistent=true}})')
        focus(name)
        dispatch(workspace=str(numbers[0]))
    wait_for(lambda: shown(second, [13, 15]))
    wait_for(lambda: shown(third, [14]))
    time.sleep(0.4)
    for name in order:
        context.capture("outputs-resting-" + name, name)

    # Scrolling a strip cycles through its own workspaces only.
    strip_left = (WIDTH - (182 + 2 * 22)) / 2 + 18
    move(second, strip_left + 11, 16)
    for expected in (15, 13):
        context.send("axis 0 15 1 0")
        wait_for(lambda: workspace(second) == expected)
        time.sleep(0.2)
    assert workspace(first) in (1, 5, 10) and workspace(third) == 14
    move(second, strip_left + 22 + 11, 16)
    click()
    wait_for(lambda: workspace(second) == 15)
    move(second, WIDTH / 2, HEIGHT / 2)

    # Each shortcut opens on the focused output.
    for name in (third, first, second):
        focus(name)
        panel("controls")
        wait_for(opened(name))
    time.sleep(0.6)
    context.capture("outputs-menu", second)
    # Repeated on the same output it closes; elsewhere it moved instead.
    panel("controls")
    wait_for(opened())

    # A page already in the menu stack elsewhere also opens where focus is.
    focus(first)
    panel("controls")
    panel("menu/main")
    wait_for(opened(first))
    focus(third)
    panel("controls")
    wait_for(opened(third))

    # Another output's notch cannot replace a menu that holds the keyboard,
    # and a click on any output dismisses it.
    move(second, WIDTH / 2, 16)
    time.sleep(0.4)
    assert opened(third)(), "Hovering another notch replaced a keyboard menu"
    move(first, WIDTH / 2, HEIGHT / 2)
    click()
    wait_for(opened())

    # Without a keyboard menu each notch still opens on hover.
    time.sleep(0.4)
    move(second, WIDTH / 2, 16)
    wait_for(opened(second))
    move(second, WIDTH / 2, HEIGHT - 100)
    wait_for(opened())

    # Selection dialogs follow focus, and moving on answers their caller.
    focus(third)
    dialog = context.start([str(context.binary), "--dmenu"], "dialog", stdin=subprocess.PIPE, text=True)
    dialog.stdin.write("one\ntwo\n")
    dialog.stdin.close()
    wait_for(opened(third))
    focus(first)
    panel("controls")
    wait_for(opened(first))
    assert dialog.wait(timeout=5) == 130

    # Removing an output drops its menu and leaves the others working.
    focus(third)
    panel("controls")
    wait_for(opened(third))
    control("output", "remove", third)
    wait_for(lambda: bars() == {first, second} and opened()())
    order.remove(third)
    focus(second)
    panel("controls")
    wait_for(opened(second))
    panel("close")
    wait_for(opened())
    third = plug(2)
    order.append(third)
    wait_for(lambda: bars() == set(order))
    time.sleep(1)
    memory = context.memory()

    # With the bar stopped, a temporary process opens the menu the same way.
    os.kill(context.pid, signal.SIGTERM)
    context.bar.wait(timeout=5)
    wait_for(lambda: not bars())
    focus(second)
    temporary = context.start([str(context.binary), "--menu", "controls"], "temporary")
    wait_for(opened(second))
    panel("close")
    assert temporary.wait(timeout=5) == 0
    return {"outputs": len(order), "memory_kib": memory}
