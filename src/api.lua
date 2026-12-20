local config = {}
local action = {}
local wm = { action = action }
package.loaded.lift = wm

function wm.config(settings)
    assert(type(settings) == "table", "expected a settings table")
    config.settings = settings
end

function wm.context(name)
    config.contexts = config.contexts or {}
    assert(name, "expected a context name")
    table.insert(config.contexts, name)
end

function wm.spawn_once(command)
    assert(type(command) == "string", "expected a startup command")
    config.startup = config.startup or {}
    table.insert(config.startup, command)
end

function wm.bind(keys, command)
    assert(keys and command, "expected keys and an action")
    config.bindings = config.bindings or {}
    table.insert(config.bindings, { keys, command })
end

function wm.rule(rule)
    assert(type(rule) == "table", "expected a rule table")
    config.rules = config.rules or {}
    table.insert(config.rules, rule)
end

for _, name in ipairs({
    "context", "toggle_context", "move_to_context",
    "workspace", "toggle_workspace", "move_to_workspace",
    "exec", "focus", "focus_tile", "move",
}) do
    action[name] = function(value)
        return { [name] = assert(value, "missing argument to " .. name) }
    end
end

for _, name in ipairs({
    "previous_context", "previous_workspace", "close", "fullscreen", "toggle_floating",
    "drag_move", "drag_resize", "exit_session",
}) do
    action[name] = function() return name end
end

function action.resize(direction, pixels)
    return { resize = { direction, pixels or 20 } }
end

return config
