local wm = require("lift")
local bind, action = wm.bind, wm.action

wm.context("work")
wm.context("gaming")
wm.context("personal")

wm.config({
    default_context = "work",
    -- mouse_accel_profile = "flat",
    -- mouse_sensitivity = -0.5,
    inner_gap = 5,
    outer_gap = 10,
    border_width = 2,
    smart_borders = false,
    focus_stripe = 0, -- thickness in logical pixels
    border_active = "#89b4fa",
    border_inactive = "#45475a",
})

bind("Super+A", action.toggle_context("work"))
bind("Super+B", action.toggle_context("gaming"))
bind("Super+C", action.toggle_context("personal"))

for i = 1, 9 do
    bind("Super+" .. i, action.workspace(i))
    bind("Super+Shift+" .. i, action.move_to_workspace(i))
end

bind("Super+Return", action.exec("foot"))
bind("Super+Q", action.close())
bind("Super+F", action.fullscreen())
bind("Super+Space", action.toggle_floating())
bind("Super+MouseLeft", action.drag_move())
bind("Super+MouseRight", action.drag_resize())
bind("Super+Shift+Escape", action.exit_session())

for key, direction in pairs({ H = "left", J = "down", K = "up", L = "right" }) do
    bind("Super+" .. key, action.focus(direction))
    bind("Super+Shift+" .. key, action.move(direction))
    bind("Super+Ctrl+" .. key, action.resize(direction, 20))
end

wm.rule({ app_id = "steam", context = "gaming", workspace = 1 })
wm.rule({ app_id = "pavucontrol", floating = true })
