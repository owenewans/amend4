-- Hosts from ~/.ssh/config in the launcher: type "ssh" and a part of the name.

amend4.plugin { name = "SSH", icon = "terminal" }

amend4.option { id = "terminal", name = amend4.t("Terminal", "Терминал"), default = "kitty" }

local function hosts()
    local found = {}
    local file = io.open(os.getenv("HOME") .. "/.ssh/config")

    if not file then
        return found
    end

    local address = {}

    for line in file:lines() do
        local word, rest = line:match("^%s*(%w+)%s+(.-)%s*$")

        if word and word:lower() == "host" then
            for name in rest:gmatch("%S+") do
                -- patterns are not hosts
                if not name:find("[*?!]") then
                    address = { name = name }
                    table.insert(found, address)
                end
            end
        elseif word and word:lower() == "hostname" then
            address.at = rest
        end
    end

    file:close()

    return found
end

amend4.launcher {
    prefix = "ssh",

    search = function(query)
        local entries = {}

        for _, host in ipairs(hosts()) do
            if host.name:lower():find(query:lower(), 1, true) then
                table.insert(entries, {
                    title = host.name,
                    detail = host.at,
                    icon = "terminal",
                    on_click = function()
                        amend4.spawn(amend4.options.terminal .. " ssh " .. amend4.quote(host.name))
                    end,
                })
            end
        end

        return entries
    end,
}
