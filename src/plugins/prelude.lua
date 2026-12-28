-- What a plugin finds under `amend4`. The rest of it is written in Rust.

local amend4 = ...

-- ui.text("hello", { bold = true }) and ui.text { text = "hello", bold = true } are the same
local ui = {}

local first = {
    text = "text",
    icon = "icon",
    button = "text",
    entry = "text",
    switch = "text",
    image = "path",
    slider = "value",
    progress = "value",
    ring = "value",
    input = "id",
    digits = "text",
    space = "height",
    column = false,
    row = false,
    card = false,
    graph = false,
    spacer = false,
}

for kind, name in pairs(first) do
    ui[kind] = function(one, more)
        local piece = one

        if type(one) ~= "table" then
            piece = more or {}

            if name then
                piece[name] = one
            end
        end

        piece.kind = kind

        return piece
    end
end

amend4.ui = ui

function amend4.item(fields)
    local item = { id = fields.id or "main" }

    function item:set(changes)
        amend4.set_item(self.id, changes)

        return self
    end

    function item:open()
        amend4.open_panel(self.id, true)
    end

    function item:close()
        amend4.open_panel(self.id, false)
    end

    return item:set(fields)
end

-- the same on the desktop, where its view is always seen
function amend4.widget(fields)
    fields.id = fields.id or "widget"
    fields.desktop = true

    return amend4.item(fields)
end

function amend4.scene(fields)
    local scene = { id = fields.id or "main" }

    function scene:set(changes)
        amend4.set_scene(self.id, changes)

        return self
    end

    -- the seconds since it came up
    function scene:age()
        return amend4.scene_age(self.id)
    end

    return scene:set(fields)
end

local function timer(id)
    return {
        stop = function()
            amend4.stop_timer(id)
        end,
    }
end

function amend4.every(seconds, action)
    return timer(amend4.start_timer(seconds, true, action))
end

function amend4.after(seconds, action)
    return timer(amend4.start_timer(seconds, false, action))
end

amend4.options = setmetatable({}, {
    __index = function(_, id)
        return amend4.option_value(id)
    end,
    __newindex = function(_, id, value)
        amend4.set_option(id, value)
    end,
})

function print(...)
    local words = table.pack(...)

    for index = 1, words.n do
        words[index] = tostring(words[index])
    end

    amend4.log(table.concat(words, " "))
end
