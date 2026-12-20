"""Run from the repo root after cargo build. Requires River, foot, fuzzel, grim, wtype and wlrctl."""

import os
from pathlib import Path
import re
import subprocess
import tempfile
import time


def wait_for(pattern):
    deadline = time.monotonic() + 4
    while time.monotonic() < deadline:
        if log.exists():
            match = re.search(pattern, log.read_text()[start:])
            if match:
                return match
        if river.poll() is not None:
            break
        time.sleep(0.02)
    raise AssertionError(f"Missing {pattern!r} in River session")


def mark():
    global start
    start = len(log.read_text())


def press(key, *modifiers):
    mark()
    args = ["wtype", "-M", "logo"]
    for modifier in modifiers:
        args.extend(["-M", modifier])
    args.extend(["-k", key])
    for modifier in reversed(("logo", *modifiers)):
        args.extend(["-m", modifier])
    subprocess.run(args, check=True, timeout=3)
    wait_for(r"river_xkb_binding_v1@\d+\.pressed")


def launch(app_id):
    mark()
    clients.append(subprocess.Popen(["foot", "-a", app_id, "sleep", "60"], stderr=diagnostics))
    window = wait_for(r'(river_window_v1@\d+)\.app_id.*"' + app_id + '"')[1]
    wait_for(r"focus_window\(" + window)
    wait_for(window + r"\.dimensions")
    return window


def check_stripe(left, right):
    def frame():
        ppm = subprocess.check_output(["grim", "-t", "ppm", "-"], timeout=3)
        magic, size, maximum, data = ppm.split(b"\n", 3)
        assert magic == b"P6" and maximum == b"255"
        w, h = map(int, size.split())

        def pixel(x, y):
            i = (y * w + x) * 3
            return data[i : i + 3].hex()

        return w, h, pixel

    def check(predicate):
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            if predicate(*frame()):
                return
            time.sleep(0.03)
        raise AssertionError("Unexpected focus stripe or divider pixels")

    mark()
    config.write_text(
        sample.replace("inner_gap = 5", "inner_gap = 0")
        .replace("outer_gap = 10", "outer_gap = 0")
        .replace("border_width = 2", "border_width = 1")
        .replace("smart_borders = false", "smart_borders = true")
        .replace("focus_stripe = 0", "focus_stripe = 2")
        .replace("#89b4fa", "#b4befe")
        .replace("#45475a", "#6c7086")
    )
    wait_for("configuration reloaded")
    wait_for(right + r"\.get_decoration_above")
    wait_for(right + r"\.set_borders\(4, 1,")
    active, divider = "b4befe", "6c7086"

    def split(w, h, pixel):
        x, y = w // 2, h // 2
        return (
            pixel(3 * w // 4, 0) == pixel(3 * w // 4, 1) == active
            and pixel(3 * w // 4, 2) != active
            and pixel(w // 4, 0) != active
            and pixel(x, y) == divider
            and all(pixel(i, y) != divider for i in (0, x - 1, x + 1, w - 1))
        )

    check(split)
    bottom = launch("bottom")
    wait_for(bottom + r"\.set_borders\(5, 1,")
    check(lambda w, h, p: (
        p(3 * w // 4, h // 2) == p(3 * w // 4, h // 2 + 1) == active
        and p(3 * w // 4, h // 2 + 2) != active
        and p(w // 2, h // 2) == divider
    ))
    press("k")
    wait_for(right + r"\.get_decoration_above")
    check(lambda w, h, p: (
        p(3 * w // 4, h // 2 - 1) != divider
        and p(3 * w // 4, h // 2) == divider
        and p(3 * w // 4, h // 2 + 1) != divider
    ))
    press("j")
    wait_for(bottom + r"\.get_decoration_above")
    press("q")
    wait_for(bottom + r"\.closed")
    check(split)
    press("h")
    wait_for(left + r"\.get_decoration_above")
    check(lambda w, h, p: p(w // 4, 0) == active and p(3 * w // 4, 0) != active)
    press("f")
    wait_for(left + r"\.fullscreen\(")
    check(lambda w, h, p: p(w // 4, 0) != active and p(w // 2, h // 2) != divider)
    press("f")
    wait_for(left + r"\.exit_fullscreen")
    press("l")
    wait_for(r"focus_window\(" + right)
    press("4", "shift")
    wait_for(right + r"\.hide")
    wait_for(r"river_decoration_v1@\d+\.destroy")
    check(lambda w, h, p: p(w // 4, 0) != active and p(w // 2, h // 2) != divider)
    press("4")
    wait_for(r"focus_window\(" + right)
    press("2", "shift")
    wait_for(right + r"\.hide")
    press("2")
    wait_for(r"focus_window\(" + right)
    wait_for(right + r"\.get_decoration_above")
    check(split)
    mark()
    config.write_text(sample)
    wait_for("configuration reloaded")
    wait_for(right + r"\.set_borders\(15, 2,")
    wait_for(r"river_decoration_v1@\d+\.destroy")


def exercise():
    wait_for("startup marker")
    press("Print")
    wait_for("capture:empty")
    press("2")
    left = launch("left")
    press("Print")
    wait_for(r"capture:10,10 \d+x\d+")
    right = launch("right")
    wait_for(left + r"\.propose_dimensions")
    check_stripe(left, right)
    mark()
    subprocess.run(["wlrctl", "pointer", "move", "800", "0"], check=True, timeout=3)
    wait_for(r"pointer_enter.*" + right)
    mark()
    subprocess.run(["wlrctl", "pointer", "move", "-800", "0"], check=True, timeout=3)
    wait_for(r"focus_window\(" + left)

    mark()
    menu = subprocess.Popen(
        ["fuzzel", "--dmenu"], stdin=subprocess.PIPE, stderr=diagnostics
    )
    clients.append(menu)
    menu.stdin.write(b"one\ntwo\n")
    menu.stdin.close()
    wait_for(r"\.focus_exclusive")
    subprocess.run(["wtype", "-k", "Escape"], check=True, timeout=3)
    wait_for(r"\.focus_none")
    wait_for(r"focus_window\(" + left)
    menu.wait(timeout=3)

    press("l", "ctrl")
    wait_for(left + r"\.propose_dimensions")
    press("space")
    wait_for(left + r"\.set_tiled\(0\)")
    press("space")
    wait_for(left + r"\.set_tiled\(15\)")
    press("3", "shift")
    wait_for(right + r"\.hide")
    wait_for(left + r"\.propose_dimensions")
    press("f")
    wait_for(left + r"\.fullscreen\(")
    press("Print")
    wait_for(r"capture:0,0 \d+x\d+")
    press("f")
    wait_for(left + r"\.exit_fullscreen")
    press("2")
    wait_for(r"focus_window\(" + right)

    game = launch("steam")
    wait_for(right + r"\.hide")
    press("5")
    wait_for(game + r"\.hide")
    press("a")
    wait_for(r"focus_window\(" + right)
    press("a")
    wait_for(r"\.clear_focus")
    press("a")
    wait_for(r"focus_window\(" + right)
    press("3")
    wait_for(r"focus_window\(" + left)
    press("b", "shift")
    press("Print")
    wait_for(r"capture:10,10 \d+x\d+")
    press("Tab")
    wait_for(left + r"\.hide")
    wait_for(r"\.clear_focus")
    press("2")
    wait_for(r"focus_window\(" + right)
    press("b")
    wait_for(r"focus_window\(" + left)
    press("1")
    wait_for(r"focus_window\(" + game)

    mark()
    config.write_text("invalid lua!")
    wait_for("reload rejected")
    press("a")
    wait_for(r"focus_window\(" + right)
    mark()
    replacement = config.with_suffix(".tmp")
    replacement.write_text(
        sample.replace("Super+B", "Super+Z")
        .replace("outer_gap = 10", "outer_gap = 20")
        .replace("-- mouse_accel_profile", "mouse_accel_profile")
        .replace("-- mouse_sensitivity", "mouse_sensitivity")
    )
    replacement.replace(config)
    wait_for("configuration reloaded")
    wait_for(r"\.bind\(.*river_input_manager_v1")
    wait_for(r"\.bind\(.*river_libinput_config_v1")
    wait_for(right + r"\.propose_dimensions")
    press("z")
    wait_for(r"focus_window\(" + game)
    press("Tab")
    wait_for(r"focus_window\(" + right)
    press("Tab")
    wait_for(r"focus_window\(" + game)
    press("q")
    wait_for(game + r"\.closed")
    assert log.read_text().count("startup marker") == 1


with tempfile.TemporaryDirectory(prefix="lift-") as directory:
    root = Path(directory)
    display = root / "display"
    log = root / "wm.log"
    config = root / "lift/init.lua"
    config.parent.mkdir()
    sample = Path("examples/init.lua").read_text()
    sample = sample.replace("outer_gap = 10", "binding_layout = 0, outer_gap = 10")
    sample += '\nwm.spawn_once("echo startup marker >&2")\n'
    sample += 'wm.bind("Super+Tab", action.previous_context())\n'
    sample += 'wm.bind("Super+Shift+B", action.move_to_context("gaming"))\n'
    sample += 'wm.bind("Super+Print", action.exec("echo capture:${LIFT_FOCUSED_GEOMETRY-empty} >&2"))\n'
    config.write_text(sample)
    os.environ.update(
        XDG_RUNTIME_DIR=directory, XDG_CONFIG_HOME=directory, XDG_CACHE_HOME=directory,
        WLR_BACKENDS="headless", WLR_RENDERER="pixman", WLR_HEADLESS_OUTPUTS="1",
    )
    for name in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET"):
        os.environ.pop(name, None)
    clients = []
    start = 0
    diagnostics = (root / "clients.log").open("w")
    river = subprocess.Popen([
        "river", "-no-xwayland", "-c",
        'echo "$WAYLAND_DISPLAY" > "$XDG_RUNTIME_DIR/display"; '
        'WAYLAND_DEBUG=client exec ./target/debug/lift 2>"$XDG_RUNTIME_DIR/wm.log"',
    ], stderr=diagnostics)
    try:
        wait_for(r"\.manage_finish")
        wait_for(r"\.set_layout_override\(0\)")
        os.environ["WAYLAND_DISPLAY"] = display.read_text().strip()
        exercise()
        print("Headless River checks passed")
    except Exception:
        print((root / "clients.log").read_text())
        if log.exists():
            print(log.read_text()[-4500:])
        raise
    finally:
        for client in clients:
            client.terminate()
        river.terminate()
        river.wait(timeout=5)
        for client in clients:
            client.wait(timeout=5)
        diagnostics.close()
