-- How many packages can be updated. Knows xbps, pacman, apt, dnf and flatpak.

local ui = amend4.ui

amend4.plugin { name = amend4.t("Updates", "Обновления"), icon = "deployed_code_update" }

amend4.option { id = "hours", name = amend4.t("Check every, hours", "Проверять раз в, часов"), default = 3, min = 1, max = 24 }
amend4.option { id = "terminal", name = amend4.t("Terminal", "Терминал"), default = "kitty" }
amend4.option { id = "root", name = amend4.t("Root", "Права"), choices = { "sudo", "doas" } }

-- one package for each line, and how to install them all
local managers = {
    { "xbps-install", "xbps-install -Mnu | awk '{print $1}'", "%s xbps-install -Su" },
    { "checkupdates", "checkupdates | awk '{print $1}'", "%s pacman -Syu" },
    { "apt", "apt list --upgradable 2>/dev/null | sed -n 's|/.*||p'", "%s apt upgrade" },
    { "dnf", "dnf -q check-update | awk 'NF == 3 {print $1}'", "%s dnf upgrade" },
}

local packages = {}
local checking = true
local install

local item

local function show()
    item:set {
        text = #packages > 0 and #packages or "",
        visible = #packages > 0,
        color = #packages > 50 and "tertiary" or "",
    }
end

local function check()
    checking = true

    for _, manager in ipairs(managers) do
        if os.execute("command -v " .. manager[1] .. " >/dev/null") then
            install = manager[3]

            amend4.run(manager[2], function(output)
                checking = false
                packages = {}

                for name in output:gmatch("%S+") do
                    table.insert(packages, name)
                end

                show()
            end)

            return
        end
    end

    checking = false
end

item = amend4.item {
    name = amend4.t("Updates", "Обновления"),
    icon = "deployed_code_update",
    tooltip = amend4.t("Updates", "Обновления"),
    visible = false,
    width = 320,

    view = function()
        local list = { gap = 4 }

        for index = 1, math.min(#packages, 12) do
            table.insert(list, ui.entry { text = packages[index] })
        end

        return ui.column {
            ui.row {
                ui.text(tostring(#packages), { style = "title" }),
                ui.spacer {},
                ui.button { icon = "refresh", style = "plain", on_click = check },
            },
            ui.column(list),
            #packages > 12 and ui.text("+" .. #packages - 12, { style = "small" }),
            ui.button {
                text = amend4.t("Update", "Обновить"),
                style = "filled",
                on_click = function()
                    item:close()
                    amend4.spawn(amend4.options.terminal .. " " .. install:format(amend4.options.root))
                end,
            },
        }
    end,
}

amend4.every(amend4.options.hours * 3600, check)
amend4.command("check", check)
