-- Tunnels of amneziawg-tools: a switch for each, and what goes through them.
--
-- Whether a tunnel is up and how much it carries is read without root. Only switching needs it,
-- through doas or sudo. Without a rule that allows it, a terminal opens for the password.

local ui = amend4.ui
local t = amend4.t

local USUAL = "/etc/amnezia/amneziawg"

-- where programs of root are, also when the shell was started without them
local PATHS = 'PATH="$PATH:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"; '

-- seconds between two looks at the counters
local STEP = 2

-- seconds of asking again and again without an answer. A handshake is repeated every 5 seconds,
-- and packets further apart than that are the ones that keep the tunnel open and get no answer
local SILENT = 15
local AGAIN = 10

local function has(program)
    return os.execute(PATHS .. "command -v " .. amend4.quote(program) .. " >/dev/null 2>&1") == true
end

local function first(commands)
    for _, command in ipairs(commands) do
        if has(command:match("%S+")) then
            return command
        end
    end

    return commands[1]
end

local terminals = { "kitty", "foot", "alacritty -e", "ghostty -e", "wezterm start --", "konsole -e", "xterm -e" }

amend4.plugin { name = "AmneziaWG", icon = "vpn_key" }

amend4.option {
    id = "shows",
    name = t("On the bar", "На панели"),
    default = "icon",
    choices = {
        { "icon", t("Icon", "Иконка") },
        { "name", t("Name", "Имя") },
        { "speed", t("Speed", "Скорость") },
    },
}

amend4.option { id = "single", name = t("One at a time", "Только один"), default = true }
amend4.option { id = "root", name = t("Root", "Права"), default = first { "doas", "sudo" }, choices = { "doas", "sudo" } }
amend4.option { id = "terminal", name = t("Terminal", "Терминал"), default = first(terminals) }
amend4.option { id = "folder", name = t("Folder", "Папка"), default = USUAL }

local store = amend4.store

store.names = store.names or {}

local installed = has("awg-quick")

-- what is up: the counters, the speeds, and how long nobody has answered
local links = {}

-- what is being switched, and to what
local busy = {}

-- the speeds of the last minutes, for the graph
local history = {}

-- whether the folder can be listed: as you, as root, or not without a password
local access

-- when it was listed, in seconds since the start of the machine
local listed = -1000

-- files and links that could be added, while they are being chosen from
local offers

-- the tunnel that somebody is asked about before it is deleted
local leaving

local item

local function trimmed(text)
    return (text:gsub("^%s+", ""):gsub("%s+$", ""))
end

local function read(path)
    local file = io.open(path)

    if not file then
        return ""
    end

    local text = file:read("a") or ""

    file:close()

    return text
end

local function now()
    return tonumber(read("/proc/uptime"):match("^%S+")) or 0
end

local function folder()
    local path = trimmed(amend4.options.folder):gsub("^~", os.getenv("HOME") or "~"):gsub("(.)/+$", "%1")

    return path ~= "" and path or USUAL
end

-- a file only this user can read, gone with the session
local function scratch(name)
    return (os.getenv("XDG_RUNTIME_DIR") or os.getenv("HOME")) .. "/amend4-amneziawg." .. name
end

local function valid(name)
    return #name <= 15 and name:find("^[%w_=+.-]+$") ~= nil
end

local function bytes(count)
    local units = {}

    for unit in t("B KB MB GB TB", "Б КБ МБ ГБ ТБ"):gmatch("%S+") do
        table.insert(units, unit)
    end

    local index = 1

    while count >= 1000 and index < #units do
        count = count / 1024
        index = index + 1
    end

    local number = string.format((index == 1 or count >= 100) and "%.0f" or "%.1f", count)

    return number:gsub("%.", t(".", ",")) .. " " .. units[index]
end

local function speed(count)
    return bytes(count) .. t("/s", "/с")
end

local function known(name)
    for _, other in ipairs(store.names) do
        if other == name then
            return true
        end
    end

    return false
end

local function keep(names)
    table.sort(names, function(one, other)
        return one:lower() < other:lower()
    end)

    -- it is written to the disk whenever it changes
    if table.concat(names, "/") ~= table.concat(store.names, "/") then
        store.names = names
    end
end

-- one of the kernel says so, and one of amneziawg-go has a socket
local function is_tunnel(name)
    if read("/sys/class/net/" .. name .. "/uevent"):find("DEVTYPE=amneziawg", 1, true) then
        return true
    end

    local sockets = "/var/run/amneziawg/"

    -- a socket cannot be opened like a file, but 2 means that there is none
    local _, _, reason = io.open(sockets .. name .. ".sock")

    if reason == 2 then
        return false
    end

    local open = io.open(sockets)

    if open then
        open:close()

        return true
    end

    -- nothing can be seen in there
    return known(name)
end

local function sorted(set)
    local names = {}

    for name in pairs(set) do
        table.insert(names, name)
    end

    table.sort(names)

    return names
end

local function is_silent(link)
    return link ~= nil and link.asked ~= nil and link.sent - link.asked >= SILENT
end

local function state(name)
    local link = links[name]

    if busy[name] == "gone" then
        return t("Deleting", "Удаляется")
    elseif busy[name] then
        return busy[name] == "up" and t("Starting", "Включается") or t("Stopping", "Отключается")
    elseif not link then
        return t("Off", "Отключён")
    elseif is_silent(link) then
        return t("No answer", "Нет ответа")
    elseif link.rx == 0 and link.asked and link.at - link.asked < SILENT then
        return t("Connecting", "Подключается")
    end

    return "↓ " .. speed(link.down) .. "   ↑ " .. speed(link.up)
end

local function failing()
    for _, link in pairs(links) do
        if is_silent(link) then
            return true
        end
    end

    return false
end

local function show()
    local up = sorted(links)
    local shows = amend4.options.shows
    local text = ""

    if #up > 0 and shows == "name" then
        text = table.concat(up, ", ")
    elseif #up > 0 and shows == "speed" then
        local down = 0

        for _, link in pairs(links) do
            down = down + link.down
        end

        text = speed(down)
    end

    item:set {
        icon = failing() and "vpn_key_alert" or #up > 0 and "vpn_key" or "vpn_key_off",
        color = failing() and "error" or "",
        active = #up > 0,
        text = text,
        tooltip = #up > 0 and table.concat(up, ", ") or "AmneziaWG",
    }
end

local function look()
    local at = now()
    local seen = {}
    local down, up = 0, 0

    for name, numbers in read("/proc/net/dev"):gmatch("([^%s:]+):([^\n]*)") do
        local link = links[name]

        -- an interface that was there is still the same
        if link or is_tunnel(name) then
            local count = {}

            for number in numbers:gmatch("%d+") do
                table.insert(count, tonumber(number))
            end

            local rx, tx = count[1] or 0, count[9] or 0

            if not link or rx < link.rx or tx < link.tx then
                link = { rx = rx, tx = tx, at = at, down = 0, up = 0 }

                if rx == 0 and tx > 0 then
                    link.asked, link.sent = at, at
                end
            elseif at > link.at then
                local passed = at - link.at

                link.down, link.up = (rx - link.rx) / passed, (tx - link.tx) / passed

                if rx > link.rx then
                    link.asked = nil
                elseif tx > link.tx then
                    if not link.asked or at - link.sent > AGAIN then
                        link.asked = at
                    end

                    link.sent = at
                end

                link.rx, link.tx, link.at = rx, tx, at
            end

            seen[name] = link
            down, up = down + link.down, up + link.up
        end
    end

    links = seen

    for name in pairs(links) do
        store.last = store.last or name

        if not known(name) then
            keep { name, table.unpack(store.names) }
        end
    end

    if next(links) then
        table.insert(history, down + up)

        if #history > 60 then
            table.remove(history, 1)
        end
    else
        history = {}
    end

    show()
end

-- the last line that says what went wrong; awg-quick prints what it runs after [#]
local function reason(output)
    local last = ""

    for line in output:gmatch("[^\r\n]+") do
        if not line:find("^%[#%]") and trimmed(line) ~= "" then
            last = line
        end
    end

    return trimmed(last:gsub("^%S*awg%-quick: ", ""):gsub("^line %d+: ", ""))
end

local function names_of(output)
    local names = {}

    for line in output:gmatch("[^\r\n]+") do
        local name = line:match("^(.+)%.conf$")

        if name and valid(name) then
            table.insert(names, name)
        end
    end

    -- one that is up belongs here too, wherever its file is
    for name in pairs(links) do
        local there = false

        for _, other in ipairs(names) do
            there = there or other == name
        end

        if not there then
            table.insert(names, name)
        end
    end

    return names
end

local function list()
    listed = now()

    local command = "LC_ALL=C ls -1 " .. amend4.quote(folder()) .. " 2>/dev/null"

    amend4.run(command, function(output, status)
        if status == 0 then
            access = "open"
            keep(names_of(output))

            return
        end

        amend4.run(amend4.options.root .. " -n ls -1 " .. amend4.quote(folder()) .. " 2>/dev/null </dev/null", function(output, status)
            access = status == 0 and "root" or "closed"

            if status == 0 then
                keep(names_of(output))
            end
        end)
    end)
end

-- runs a script where a password can be typed, and stays there when it fails
local function in_terminal(script, done)
    -- a tunnel of amneziawg-go lives on when the window is closed
    local whole = 'trap "" HUP; ' .. PATHS .. "{ " .. script .. '; } || { printf "\\n[Enter] "; read -r _; }'

    -- an open panel has the keyboard
    item:close()

    amend4.run(amend4.options.terminal .. " sh -c " .. amend4.quote(whole) .. " >/dev/null 2>&1", done)
end

-- doas and sudo have not run the command, but would with a password
local function needs_password(output)
    if output:find("command not found", 1, true) then
        return false
    end

    return output:find("^doas: Auth") ~= nil or output:find("^sudo: ") ~= nil
end

-- runs what needs root one after the other: without a password first, then in a terminal
local function as_root(commands, done, index)
    index = index or 1

    local root = amend4.options.root .. " "

    if index > #commands then
        done(true)

        return
    end

    local log = scratch("log")

    local script = PATHS .. 'trap "" HUP; ' .. root .. "-n " .. commands[index] .. " >" .. amend4.quote(log) .. " 2>&1 </dev/null"

    amend4.run(script, function(_, status)
        local output = read(log)

        os.remove(log)

        if status == 0 then
            as_root(commands, done, index + 1)
        elseif needs_password(output) then
            local rest = table.concat(commands, " && ", index)

            -- doas may ask for every command, so several of them go as one
            if index < #commands then
                rest = "sh -c " .. amend4.quote(rest)
            end

            in_terminal(root .. rest, function(_, status)
                done(status == 0)
            end)
        else
            done(false, reason(output))
        end
    end)
end

local function quick(action, name)
    local target = folder() == USUAL and name or folder() .. "/" .. name .. ".conf"

    return "awg-quick " .. action .. " " .. amend4.quote(target)
end

-- what it returns is what the terminal says
local function switch(name, up)
    if next(busy) then
        return "busy"
    elseif (links[name] ~= nil) == up then
        return
    end

    local commands = {}

    if up and amend4.options.single then
        for _, other in ipairs(sorted(links)) do
            busy[other] = "down"
            table.insert(commands, quick("down", other))
        end
    end

    busy[name] = up and "up" or "down"
    store.last = name

    table.insert(commands, quick(up and "up" or "down", name))

    as_root(commands, function(_, why)
        busy = {}

        look()

        if why then
            amend4.notify { title = name, text = why ~= "" and why or t("Could not be switched", "Не удалось переключить") }
        end
    end)
end

local function toggle(name)
    name = name or next(links) or store.last or store.names[1]

    if not name then
        return "no tunnel"
    end

    return switch(name, links[name] == nil)
end

-- the kernel allows 15 letters, and awg-quick not all of them
local function name_for(path)
    local name = (path:match("([^/]+)$") or ""):gsub("%.conf$", ""):gsub("%.vpn$", ""):gsub("[^%w_=+.-]+", "-")

    return (name:gsub("^%-+", ""):sub(1, 15):gsub("%-+$", ""))
end

local function is_link(text)
    return text:find("^%s*vpn:/") ~= nil
end

-- the configuration in a link of the Amnezia app, and what the server is called there. It is
-- JSON, packed by Qt, which puts the length in front of it
local function unpacked(link)
    local data = amend4.base64((link:gsub("%s+", ""):gsub("^vpn:/+", ""))) or ""
    local text = amend4.inflate(data:sub(5)) or data:match("^{.*}$")
    local settings = text and amend4.json.decode(text)

    if type(settings) ~= "table" then
        return nil
    end

    local found

    for _, container in ipairs(type(settings.containers) == "table" and settings.containers or {}) do
        local part = container.awg or container.wireguard
        local last = type(part) == "table" and type(part.last_config) == "string" and amend4.json.decode(part.last_config)

        -- the one the app itself would use comes first
        if type(last) == "table" and type(last.config) == "string" and (not found or container.container == settings.defaultContainer) then
            found = last.config
        end
    end

    if not found then
        return nil
    end

    local servers = { PRIMARY = settings.dns1, SECONDARY = settings.dns2 }

    found = found:gsub("%$(%u+)_DNS", function(which)
        return servers[which] or ""
    end)

    -- a list of servers with one of them missing
    found = found:gsub("([Dd][Nn][Ss]%s*=[^\r\n]-)[%s,]*([\r\n])", "%1%2")

    local name = name_for(tostring(settings.description or ""))

    return found, name ~= "" and name or "amnezia"
end

-- what is wrong with a configuration, and whether it runs commands of its own
local function check(text)
    text = (text or ""):lower()

    if not text:find("%[interface%]") or not text:find("privatekey%s*=") then
        return t("Not a configuration of AmneziaWG", "Это не конфигурация AmneziaWG")
    end

    for line in text:gmatch("[^\r\n]+") do
        local word = line:match("^%s*(%a+)%s*=")

        if word == "preup" or word == "postup" or word == "predown" or word == "postdown" then
            return nil, true
        end
    end
end

-- the text of a file or a link, and the name for its tunnel
local function opened(what)
    if is_link(what) then
        return unpacked(what)
    end

    local text = read(what)

    if is_link(text) then
        return unpacked(text)
    end

    return text, name_for(what)
end

-- one that nobody has: a link gives no choice, and two servers can be called the same
local function free(name)
    local new, count = name, 1

    while known(new) do
        count = count + 1
        new = name:sub(1, 14 - #tostring(count)) .. "-" .. count
    end

    return new
end

-- takes the path of a file, or a link
local function add(what)
    what = trimmed(what)

    if not is_link(what) then
        what = what:gsub("^file://", ""):gsub("^~", os.getenv("HOME") or "~")
    end

    local text, name = opened(what)
    local wrong = check(text)

    if is_link(what) then
        name = name and free(name)
        wrong = not text and t("No AmneziaWG in this link", "В этой ссылке нет AmneziaWG") or wrong
    elseif name and known(name) then
        wrong = t("There is one with this name", "Такое имя уже есть")
    end

    if wrong then
        amend4.notify { title = name or "AmneziaWG", text = wrong }

        return wrong
    end

    -- the text holds a key, so nobody else may read it on the way either
    local path = scratch("conf")

    os.execute("umask 077; : >" .. amend4.quote(path))

    local file = io.open(path, "w")

    if not file then
        amend4.notify { title = name, text = path }

        return path
    end

    file:write(text)
    file:close()

    local target = amend4.quote(folder() .. "/" .. name .. ".conf")

    -- the list may be old, so nothing is written over
    local script = "install -d -m 700 " .. amend4.quote(folder())
        .. " && if [ -e " .. target .. " ]; then echo " .. amend4.quote(t("There is one with this name", "Такое имя уже есть"))
        .. "; false; else install -m 600 " .. amend4.quote(path) .. " " .. target .. "; fi"

    as_root({ "sh -c " .. amend4.quote(script) }, function(done, why)
        os.remove(path)

        if done then
            offers = nil
            keep { name, table.unpack(store.names) }
        elseif why then
            amend4.notify { title = name, text = why }
        end
    end)
end

-- deletes a tunnel and its file. One that is up goes down first
local function delete(name)
    if next(busy) then
        return "busy"
    end

    local commands = { "rm -f " .. amend4.quote(folder() .. "/" .. name .. ".conf") }

    if links[name] then
        table.insert(commands, 1, quick("down", name))
    end

    busy[name] = "gone"

    as_root(commands, function(done, why)
        busy = {}

        look()

        if done then
            local names = {}

            for _, other in ipairs(store.names) do
                if other ~= name then
                    table.insert(names, other)
                end
            end

            keep(names)

            store.last = store.last ~= name and store.last or nil
        elseif why then
            amend4.notify { title = name, text = why ~= "" and why or t("Could not be deleted", "Не удалось удалить") }
        end
    end)
end

-- what looks right: a link that was copied, and files from where a browser puts them
local function offer()
    offers = {}

    local copied = amend4.clipboard() or ""

    if is_link(copied) then
        local text, name = unpacked(copied)
        local wrong, commands = check(text)

        if not wrong and not known(name) then
            table.insert(offers, { path = copied, name = name, commands = commands, copied = true })
        end
    end

    local places = 'd=$(xdg-user-dir DOWNLOAD 2>/dev/null); d=${d:-$HOME/Downloads}; for f in "$d"/*.conf "$d"/*.vpn "$HOME"/*.conf "$HOME"/*.vpn; do [ -f "$f" ] && printf "%s\\n" "$f"; done'

    amend4.run(places, function(output)
        if not offers then
            return
        end

        local found = {}

        for path in output:gmatch("[^\n]+") do
            local text, name = opened(path)
            local wrong, commands = check(text)

            if not wrong and not found[path] and not known(name) then
                found[path] = true
                table.insert(offers, { path = path, name = name, commands = commands })
            end
        end
    end)
end

-- reads the names once, where the password can be typed
local function unlock()
    local names = scratch("names")

    in_terminal(amend4.options.root .. " ls -1 " .. amend4.quote(folder()) .. " >" .. amend4.quote(names), function(_, status)
        local output = read(names)

        os.remove(names)

        if status == 0 then
            keep(names_of(output))
        end
    end)
end

local function tunnel(name)
    local link = links[name]
    local on = link ~= nil
    local silent = is_silent(link)

    if busy[name] then
        on = busy[name] == "up"
    elseif leaving == name then
        return ui.entry {
            text = name,
            detail = t("Delete?", "Удалить?"),
            icon = "delete",
            color = "error",
            ui.row {
                gap = 4,
                ui.button {
                    icon = "close",
                    style = "plain",
                    size = 36,
                    on_click = function()
                        leaving = nil
                    end,
                },
                ui.button {
                    icon = "check",
                    style = "filled",
                    size = 36,
                    on_click = function()
                        leaving = nil
                        delete(name)
                    end,
                },
            },
        }
    end

    return ui.entry {
        id = "tunnel " .. name,
        text = name,
        detail = (link or busy[name]) and state(name),
        icon = silent and "vpn_key_alert" or on and "vpn_key" or "vpn_key_off",
        color = silent and "error" or on and "primary" or "muted",
        on_click = function()
            toggle(name)
        end,
        not busy[name] and ui.button {
            icon = "delete",
            style = "plain",
            size = 36,
            hover = true,
            on_click = function()
                leaving = name
            end,
        },
        ui.switch {
            id = "switch " .. name,
            on = on,
            on_change = function()
                toggle(name)
            end,
        },
    }
end

local function chooser()
    local lines = { gap = 6 }

    for index = 1, math.min(#offers, 6) do
        local offer = offers[index]

        table.insert(lines, ui.entry {
            text = offer.name,
            detail = offer.commands and t("Runs commands as root", "Запускает команды от root")
                or offer.copied and t("From the clipboard", "Из буфера обмена")
                or offer.path:gsub("^" .. (os.getenv("HOME") or "~"):gsub("%p", "%%%0"), "~"),
            icon = offer.copied and "content_paste" or "note_add",
            color = offer.commands and "error" or "",
            on_click = function()
                add(offer.path)
            end,
        })
    end

    table.insert(lines, ui.input { id = "path", text = t("vpn:// or ~/tunnel.conf", "vpn:// или ~/tunnel.conf"), icon = "file_open", on_submit = add })

    return ui.column(lines)
end

local function graph()
    local most = 0

    for _, value in ipairs(history) do
        most = math.max(most, value)
    end

    -- there is nothing to see in a few packets
    if most < 4096 then
        return
    end

    local values = {}

    for index = 1, 60 do
        values[index] = (history[index - 60 + #history] or 0) / most
    end

    return ui.graph { values = values, height = 52 }
end

local function total()
    local rx, tx = 0, 0

    for _, link in pairs(links) do
        rx, tx = rx + link.rx, tx + link.tx
    end

    return ui.row {
        gap = 4,
        ui.icon("arrow_downward", { size = 18, color = "muted" }),
        ui.text(bytes(rx), { color = "muted" }),
        ui.space { width = 8 },
        ui.icon("arrow_upward", { size = 18, color = "muted" }),
        ui.text(bytes(tx), { color = "muted" }),
    }
end

item = amend4.item {
    name = "AmneziaWG",
    tooltip = "AmneziaWG",
    icon = "vpn_key_off",
    width = 320,

    on_click = function(button)
        if button == "right" then
            toggle()
        end
    end,

    view = function()
        installed = installed or has("awg-quick")

        if not installed then
            return ui.entry {
                text = "amneziawg-tools",
                detail = t("Not installed", "Не установлены"),
                icon = "vpn_key_alert",
                color = "error",
            }
        end

        -- root is asked less often, since that is written down somewhere every time
        if now() - listed > (access == "open" and 10 or 60) then
            list()
        end

        local lines = { gap = 6 }

        for _, name in ipairs(store.names) do
            table.insert(lines, tunnel(name))
        end

        local up = next(links) ~= nil
        local empty = #store.names == 0

        -- nothing to choose from but new ones
        if empty and not offers and (access == "open" or access == "root") then
            offer()
        end

        return ui.column {
            not empty and ui.column(lines),
            empty and access == "closed" and ui.entry {
                text = t("Show the tunnels", "Показать туннели"),
                detail = folder(),
                icon = "key",
                on_click = unlock,
            },
            up and graph(),
            offers and chooser(),
            ui.row {
                up and total(),
                ui.spacer {},
                access == "closed" and not empty and ui.button { icon = "refresh", style = "plain", on_click = unlock },
                (access == "closed" or not empty) and ui.button {
                    icon = offers and "close" or "add",
                    style = "plain",
                    on_click = function()
                        if offers then
                            offers = nil
                        else
                            offer()
                        end
                    end,
                },
            },
        }
    end,
}

amend4.every(STEP, look)

amend4.on("options", function()
    access, listed = nil, -1000
    list()
    show()
end)

list()

amend4.launcher {
    prefix = "vpn",

    search = function(query)
        local entries = {}
        local begins = 0

        for _, name in ipairs(store.names) do
            local at = name:lower():find(trimmed(query):lower(), 1, true)

            if at then
                begins = begins + (at == 1 and 1 or 0)

                -- names that begin with it come first
                table.insert(entries, at == 1 and begins or #entries + 1, {
                    title = name,
                    detail = state(name),
                    icon = links[name] and "vpn_key" or "vpn_key_off",
                    on_click = function()
                        toggle(name)
                    end,
                })
            end
        end

        return entries
    end,
}

amend4.command("toggle", toggle)

amend4.command("up", function(name)
    name = name or store.last or store.names[1]

    if not name then
        return "no tunnel"
    end

    return switch(name, true)
end)

amend4.command("down", function(name)
    name = name or next(links)

    return name and switch(name, false)
end)

amend4.command("add", function(what)
    return add(what or "")
end)

amend4.command("delete", function(name)
    if not name or not known(name) then
        return "no tunnel"
    end

    return delete(name)
end)

amend4.command("status", function()
    local lines = {}

    for _, name in ipairs(store.names) do
        table.insert(lines, name .. "  " .. state(name))
    end

    return #lines > 0 and table.concat(lines, "\n") or "no tunnel"
end)
