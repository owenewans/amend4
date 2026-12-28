-- Work and breaks in turns. A click opens the panel, a right click starts and stops.

local ui = amend4.ui

amend4.plugin { name = "Pomodoro", icon = "timer" }

amend4.option { id = "work", name = amend4.t("Work, minutes", "Работа, минут"), default = 25, min = 5, max = 90, step = 5 }
amend4.option { id = "rest", name = amend4.t("Break, minutes", "Перерыв, минут"), default = 5, min = 1, max = 30 }

local store = amend4.store

local working, running = true, false
local left

local function length()
    return (working and amend4.options.work or amend4.options.rest) * 60
end

left = length()

local function clock()
    return string.format("%d:%02d", left // 60, left % 60)
end

local item

local function show()
    item:set {
        icon = working and "timer" or "coffee",
        text = running and clock() or "",
        progress = running and left / length(),
        active = running,
    }
end

local function toggle()
    running = not running
    show()
end

local function skip()
    working = not working
    left = length()
    show()
end

item = amend4.item {
    name = "Pomodoro",
    tooltip = "Pomodoro",
    icon = "timer",
    width = 280,

    on_click = function(button)
        if button == "right" then
            toggle()
        end
    end,

    view = function()
        return ui.column {
            align = "center",
            gap = 14,
            ui.ring { value = left / length(), text = clock(), size = 150, color = working and "primary" or "tertiary" },
            ui.row {
                align = "center",
                ui.button { icon = "skip_next", style = "plain", on_click = skip },
                ui.button {
                    icon = running and "pause" or "play_arrow",
                    style = "filled",
                    size = 56,
                    on_click = toggle,
                },
                ui.button {
                    icon = "restart_alt",
                    style = "plain",
                    on_click = function()
                        left = length()
                        show()
                    end,
                },
            },
            ui.row {
                align = "center",
                ui.icon("task_alt", { size = 18, color = "muted" }),
                ui.text(tostring(store.done or 0), { style = "small" }),
            },
        }
    end,
}

amend4.every(1, function()
    if not running then
        return
    end

    left = left - 1

    if left <= 0 then
        if working then
            store.done = (store.done or 0) + 1
        end

        amend4.notify {
            title = working and amend4.t("Time for a break", "Пора отдохнуть") or amend4.t("Back to work", "Пора за дело"),
        }

        skip()
    else
        show()
    end
end)

amend4.on("options", function()
    if not running then
        left = length()
    end
end)

amend4.command("toggle", toggle)
amend4.command("skip", skip)
