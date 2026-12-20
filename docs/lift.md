# Lift

Lift runs as River's window manager. Each context remembers its current workspace, including an empty one. Each workspace keeps its own windows, split ratios, stacking order and keyboard focus for the lifetime of the session.

## Install with Nix

With flakes enabled, install Lift in your user profile and start a session from a TTY.

```sh
nix profile add github:luxean/liftwm#lift
lift
```

To run without installing, use `nix run github:luxean/liftwm`. From a checkout, use `nix profile add .` or `nix run .` instead. Running from a Wayland terminal opens a nested session. The host desktop may intercept Super shortcuts.

- From a TTY with no display set, the packaged `lift` command starts River with Lift. Inside River, `lift` connects to the running compositor.
- `lift-session` always starts a new River session, including from another desktop. Both startup paths bypass River's usual init script. Press **Super+Return** for a terminal and **Super+Shift+Escape** to exit the default session.
- The package makes Foot available to the default binding and includes a copy of the Lua config under `share/lift/init.lua`. Both launch methods use your normal Lift configuration.

To customize a profile install, copy the packaged example once. The commands preserve an existing config.

```sh
dir="${XDG_CONFIG_HOME:-$HOME/.config}/lift"
mkdir -p "$dir"
cp -n ~/.nix-profile/share/lift/init.lua "$dir/init.lua"
```

To update or remove the GitHub installation, use `nix profile upgrade lift` or `nix profile remove lift`.

### NixOS and Home Manager

For a declarative install, add `inputs.lift.url = "github:luxean/liftwm";` to your flake and include `lift` in the arguments to `outputs`. Add `lift.nixosModules.default` to the machine's `modules` list, then rebuild as usual. This installs both commands and registers a **Lift** Wayland session for display managers with a session picker. It leaves the default session unchanged.

For a user-only Home Manager install, pass the flake input to your home module and add the package to `home.packages`.

```nix
{ pkgs, lift, ... }:
{
  home.packages = [ lift.packages.${pkgs.stdenv.hostPlatform.system}.default ];
}
```

## Build with Cargo

Use a recent stable Rust toolchain, a C compiler and the development files for libxkbcommon. Cargo builds Lua 5.4 from source. Lift uses River's stable window management protocol (interface version 4 or newer) and XKB bindings. The protocol XML in `protocols/` comes from River 0.5.2.

On NixOS you can get the tools for building, running and testing with one shell.

```sh
nix-shell -p cargo rustc clippy rustfmt libxkbcommon river foot fuzzel grim python3 wtype wlrctl
```

From the project directory, build and start a fresh River session.

```sh
cargo build --release --locked
river -c 'exec "$PWD/target/release/lift"'
```

For a regular login session, install the binary with `cargo install --path . --locked` and add `exec lift` at the end of your executable River init script, normally `~/.config/river/init`. Ensure the install directory is on your session's PATH. Only one window manager can manage a River session.

Lift uses the first logical output and falls back to the next available output if it disappears. For identical displays, configure mirroring outside Lift so River presents a single logical output. Separate logical outputs do not each get a copy of the layout. Lift supports layer-shell launchers and selection tools such as Fuzzel and Slurp. There is no built-in indicator, bar integration or IPC service.

## Try it

With the default config, press **Super+2** in the work context and **Super+Return** to open Foot. Press **Super+B**, then **Super+5** to visit an empty gaming workspace. **Super+A** returns to the terminal on work workspace 2. Press **Super+A** again to go back to gaming workspace 5. Each further press of **Super+A** switches between the two.

| Default binding | Action |
| --- | --- |
| Super+A / B / C | Select work / gaming / personal, or go back if already there |
| Super+1 through 9 | Select a workspace in this context |
| Super+Shift+1 through 9 | Move the focused window to that workspace and follow it |
| Super+Return | Launch Foot |
| Super+Q | Ask the focused window to close |
| Super+F | Toggle fullscreen |
| Super+Space | Toggle floating |
| Super+H / J / K / L | Focus left / down / up / right |
| Super+Shift+H / J / K / L | Swap with a neighboring tile or move a floating window |
| Super+Ctrl+H / J / K / L | Move the nearest corresponding split or resize a floating window |
| Super+left drag | Drop a tile onto another to swap, or move a floating window |
| Super+right drag | Resize tiles or the nearest corner of a floating window |
| Super+Shift+Escape | End the entire River session, disconnecting all clients |

Moving the pointer into a window focuses it. Switching contexts with a stationary pointer preserves the restored keyboard focus. A new tile splits the focused tile in half, side by side in wide regions and top to bottom in tall ones. If a floating window has focus, the most recently focused tile splits. Closing a tile expands its sibling.

## Configure with Lua

Lift uses the [sample configuration](../examples/init.lua) when the config file is missing. To customize it, copy the example to your config directory. These commands preserve an existing config.

```sh
dir="${XDG_CONFIG_HOME:-$HOME/.config}/lift"
mkdir -p "$dir"
cp -n examples/init.lua "$dir/init.lua"
```

Lift checks the contents of `init.lua` every 300 ms, including when an editor replaces the file. It evaluates a changed file in a fresh Lua state. Use trusted configuration files and keep side effects out of the top level, since evaluation runs on every edit. Lua builds the bindings and rules. Rust executes actions when triggered.

A failed reload reports an error on standard error and keeps the previous configuration. A reload that removes or renames an occupied context is rejected. Close its windows before removing it. Existing contexts retain their current workspace, windows and focus. Changed rules apply to newly opened windows.

### Declare contexts and bindings

```lua
local wm = require("lift")
local a = wm.action

wm.context("dev")
wm.context("music")
wm.config({ default_context = "dev", inner_gap = 6, outer_gap = 8 })

wm.bind("Super+D", a.toggle_context("dev"))
wm.bind("Super+M", a.toggle_context("music"))
wm.bind("Super+Shift+D", a.move_to_context("dev"))
wm.bind("Super+Shift+M", a.move_to_context("music"))
wm.bind("Super+Return", a.exec("foot"))
for i = 1, 9 do
    wm.bind("Super+" .. i, a.workspace(i))
    wm.bind("Super+Shift+" .. i, a.move_to_workspace(i))
end
```

Declare at least one uniquely named context. The first is the default unless `default_context` is set. Each starts on workspace 1. Positive workspace numbers are created on demand. A custom file defines all bindings and rules from scratch.

Use `toggle_context(name)` to go back when you press the active context's shortcut. For a dedicated shortcut that switches between the last two contexts, bind `previous_context()`. Going back does nothing until you have visited a second context. A window rule that switches contexts updates this history.

Moving a window to another context or workspace switches to the destination and keeps the window focused. Use `previous_context()` or `previous_workspace()` to return to where you started. If no window is focused or the destination is already active, the move does nothing.

Use `wm.spawn_once("exec channel")` for programs that should launch when Lift first takes control of River. Each call starts a separate shell. Reloading the config leaves those programs alone. Changes to startup commands take effect next session.

Use `wm.config` with a settings table. Set `inner_gap`, `outer_gap` and `border_width` in logical pixels, plus `border_active` and `border_inactive` as `#RRGGBB` colors. Unspecified fields use the sample's defaults.

For gapless tiling with a single divider at each split and a lavender line on the focused window, use these settings.

```lua
wm.config({
    inner_gap = 0,
    outer_gap = 0,
    border_width = 1,
    smart_borders = true,
    focus_stripe = 2,
    border_active = "#b4befe",
    border_inactive = "#6c7086",
})
```

`smart_borders` removes the outside frame from tiled windows. Each interior divider is drawn once, on the tile to its right or below it. Floating windows keep all four borders. The default is `false`.

`focus_stripe` sets the thickness of a line over the top edge of the focused window in logical pixels. It uses `border_active` and leaves the borders in `border_inactive`. Moving focus keeps the window sizes unchanged. A lone tile with smart borders and fullscreen windows have no stripe. Set the thickness to `0` (the default) to use border colors alone. Lift also falls back to border colors if River lacks the viewporter or single-pixel buffer protocol.

Add `mouse_accel_profile = "flat"` to your `wm.config` table to move the pointer the same distance for a given mouse movement, regardless of how fast you move. Use `"adaptive"` for speed-dependent acceleration. Lift skips unsupported profiles and leaves existing custom curves alone.

Set `mouse_sensitivity` independently to adjust speed from `-1` (slowest) through `0` (device default) to `1` (fastest). For example, these two fields give you slower movement with a constant multiplier.

```lua
wm.config({
    mouse_accel_profile = "flat",
    mouse_sensitivity = -0.5,
})
```

Lift applies each setting to existing and newly connected libinput pointers and reapplies it if another tool changes it. Omit either field to leave that setting alone. Removing a field on reload restores its previous value for each mouse. Lift skips devices with tap-to-click support, such as touchpads. In a nested session, the host desktop controls mouse movement.

By default, shortcuts follow the active keyboard layout. Set `binding_layout = 0` to always match shortcuts using the first XKB layout, even when typing in a different layout. XKB layout indices start at zero.

Use `wm.bind(chord, action)` with a plus-separated combination of modifiers and an XKB keysym such as `Return`, `space` or `XF86AudioRaiseVolume`. Supported modifiers include `Super`, `Ctrl`, `Shift`, `Alt`, `Mod3` and `Mod5`. Mouse buttons are `MouseLeft`, `MouseMiddle` and `MouseRight`. Duplicate bindings are rejected. Lift disables bindings while the session is locked.

| Constructor on `wm.action` | Behavior |
| --- | --- |
| `context(name)` | Select a configured context and stay there if already active |
| `toggle_context(name)` | Select a context, or return to the previous one if already there |
| `previous_context()` | Switch back and forth between the last two contexts |
| `move_to_context(name)` | Move the focused window to the context's remembered workspace and follow it |
| `workspace(number)` | Select a local workspace |
| `toggle_workspace(number)` | Select a local workspace, or return to the previous one if already there |
| `previous_workspace()` | Switch back and forth between the last two workspaces in this context |
| `move_to_workspace(number)` | Move the focused window to a local workspace and follow it |
| `exec(command)` | Launch a command through `sh -c` |
| `focus(direction)`, `move(direction)` | Select or move a window in a direction |
| `focus_tile(number)` | Focus a tile in split-tree order, starting at 1 and skipping floating windows |
| `resize(direction, pixels)` | Adjust a split or floating size, defaulting to 20 pixels |
| `drag_move()`, `drag_resize()` | Start a mouse operation, bound to a mouse button |
| `toggle_floating()`, `fullscreen()`, `close()` | Act on the focused window |
| `exit_session()` | Exit River and end the session |

Directions are `"left"`, `"right"`, `"up"` and `"down"`.

Commands launched by `exec` receive the focused window's layout rectangle in `LIFT_FOCUSED_GEOMETRY` (for example `8,8 620x704`). It covers the whole output for a fullscreen window and is unset when no window is focused. Use `grim -g "$LIFT_FOCUSED_GEOMETRY"` to capture that area, including borders and anything drawn over it.

### Place new windows

```lua
wm.rule({ app_id = "spotify", context = "music", workspace = 2 })
wm.rule({ app_id = "dropdown", floating = true, floating_size = { 0.75, 0.5 } })
```

Rules use exact, case-sensitive matches on `app_id`, `title` or both when the window opens. The first matching rule wins. Optional fields are `context`, `workspace` and `floating`. A destination rule switches to the destination and focuses the new window. Omitting the workspace uses the destination context's remembered workspace. By default, child dialogs open floating with their parent.

With `floating = true`, use `floating_size = { width, height }` to center a new window at a fraction of the available area. Each fraction must be greater than zero and at most one. The default is two thirds in both directions.

## Checks

Run `nix flake check` to evaluate the flake and build the package with its Rust tests. For local development and the headless session test, run the following from the repository root.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
python3 tests/headless.py
```

The last check starts an isolated, headless River session with Foot, Fuzzel, grim, wtype and wlrctl. It checks divider and focus stripe pixels, layer-shell launcher focus and restoration, resizing, floating, window moves, fullscreen, rule-driven context switches and automatic reloads.
