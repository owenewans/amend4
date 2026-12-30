-- Codes for signing in with a second factor. They are worked out here from a key and the time, as
-- RFC 6238 has it, and the keys never leave the computer.

local ui = amend4.ui
local t = amend4.t

amend4.plugin { name = "2FA", icon = "encrypted" }

local store = amend4.store

store.accounts = store.accounts or {}

local LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"

-- a shorter one is a word and not a key
local SHORTEST = 16

-- seconds in which a code is about to change
local LATE = 5

-- what is in the field for new ones: nothing, or an account that has no name yet
local adding, pending
-- the key of the account that was just copied, and of the one that is asked about
local copied, leaving
-- the clipboard as it was when it was looked at, and what is in it
local seen, offers
-- a QR code is being looked for on the screen
local scanning

local item

-- ---- keys and codes ----

local function plain(text)
    return (text:gsub("[%s%-=]", ""):upper())
end

local function is_key(text)
    text = plain(text)

    return #text >= SHORTEST and not text:find("[^A-Z2-7]")
end

local function from_base32(text)
    local bytes = {}
    local bits, count = 0, 0

    for letter in plain(text):gmatch(".") do
        bits = (bits << 5 | (LETTERS:find(letter, 1, true) - 1)) & 0xffff
        count = count + 5

        if count >= 8 then
            count = count - 8
            table.insert(bytes, string.char(bits >> count & 0xff))
        end
    end

    return table.concat(bytes)
end

local function to_base32(bytes)
    local letters = {}
    local bits, count = 0, 0

    for index = 1, #bytes do
        bits = (bits << 8 | bytes:byte(index)) & 0xffff
        count = count + 8

        while count >= 5 do
            count = count - 5

            local at = (bits >> count & 31) + 1

            table.insert(letters, LETTERS:sub(at, at))
        end
    end

    if count > 0 then
        local at = (bits << (5 - count) & 31) + 1

        table.insert(letters, LETTERS:sub(at, at))
    end

    return table.concat(letters)
end

-- the text with its length at the end, in blocks of a size
local function padded(text, block, long)
    local rest = (block - (#text + 1 + long) % block) % block

    return text .. "\x80" .. ("\0"):rep(rest + long - 8) .. string.pack(">I8", #text * 8)
end

local function sha1(text)
    local a0, b0, c0, d0, e0 = 0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0

    local function turned(value, by)
        return (value << by | value >> (32 - by)) & 0xffffffff
    end

    text = padded(text, 64, 8)

    for start = 1, #text, 64 do
        local w = { string.unpack(">" .. ("I4"):rep(16), text, start) }

        for index = 17, 80 do
            w[index] = turned(w[index - 3] ~ w[index - 8] ~ w[index - 14] ~ w[index - 16], 1)
        end

        local a, b, c, d, e = a0, b0, c0, d0, e0

        for index = 1, 80 do
            local f, k

            if index <= 20 then
                f, k = b & c | ~b & d, 0x5a827999
            elseif index <= 40 then
                f, k = b ~ c ~ d, 0x6ed9eba1
            elseif index <= 60 then
                f, k = b & c | b & d | c & d, 0x8f1bbcdc
            else
                f, k = b ~ c ~ d, 0xca62c1d6
            end

            a, b, c, d, e = (turned(a, 5) + (f & 0xffffffff) + e + k + w[index]) & 0xffffffff, a, turned(b, 30), c, d
        end

        a0, b0, c0, d0, e0 = (a0 + a) & 0xffffffff, (b0 + b) & 0xffffffff, (c0 + c) & 0xffffffff, (d0 + d) & 0xffffffff, (e0 + e) & 0xffffffff
    end

    return string.pack(">I4I4I4I4I4", a0, b0, c0, d0, e0)
end

-- the constants of sha512, whose upper halves are the ones of sha256
local K = {
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc, 0x3956c25bf348b538, 0x59f111f1b605d019,
    0x923f82a4af194f9b, 0xab1c5ed5da6d8118, 0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694, 0xe49b69c19ef14ad2, 0xefbe4786384f25e3,
    0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65, 0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4, 0xc6e00bf33da88fc2, 0xd5a79147930aa725,
    0x06ca6351e003826f, 0x142929670a0e6e70, 0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
    0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b, 0xa2bfe8a14cf10364, 0xa81a664bbc423001,
    0xc24b8b70d0f89791, 0xc76c51a30654be30, 0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8, 0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb,
    0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3, 0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
    0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b, 0xca273eceea26619c, 0xd186b8c721c0c207,
    0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178, 0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c, 0x4cc5d4becb3e42b6, 0x597f299cfc657e2a,
    0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
}

local H = {
    0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
    0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
}

-- sha256 and sha512 do the same with words of 32 and of 64 bits
local function sha2(bits, rounds, first, last, small, large)
    local bytes = bits // 8
    local whole = bits == 64 and -1 or 0xffffffff
    local words = ">" .. ("I" .. bytes):rep(16)

    if bits == 64 then
        words = ">" .. ("i8"):rep(16)
    end

    local function turned(value, by)
        return (value >> by | value << (bits - by)) & whole
    end

    return function(text)
        local h = {}

        for index = 1, 8 do
            h[index] = bits == 64 and H[index] or H[index] >> 32
        end

        text = padded(text, bytes * 16, bytes * 2)

        for start = 1, #text, bytes * 16 do
            local w = { string.unpack(words, text, start) }

            for index = 17, rounds do
                local x, y = w[index - 15], w[index - 2]

                local s0 = turned(x, first[1]) ~ turned(x, first[2]) ~ x >> first[3]
                local s1 = turned(y, last[1]) ~ turned(y, last[2]) ~ y >> last[3]

                w[index] = (w[index - 16] + s0 + w[index - 7] + s1) & whole
            end

            local a, b, c, d, e, f, g, i = table.unpack(h)

            for index = 1, rounds do
                local k = bits == 64 and K[index] or K[index] >> 32

                local s1 = turned(e, large[1]) ~ turned(e, large[2]) ~ turned(e, large[3])
                local one = i + s1 + (e & f ~ ~e & g) + k + w[index]

                local s0 = turned(a, small[1]) ~ turned(a, small[2]) ~ turned(a, small[3])
                local two = s0 + (a & b ~ a & c ~ b & c)

                a, b, c, d, e, f, g, i = (one + two) & whole, a, b, c, (d + one) & whole, e, f, g
            end

            for index, value in ipairs { a, b, c, d, e, f, g, i } do
                h[index] = (h[index] + value) & whole
            end
        end

        return string.pack(">" .. (bits == 64 and "i8" or "I4"):rep(8), table.unpack(h))
    end
end

local sums = {
    SHA1 = { sha1, 64 },
    SHA256 = { sha2(32, 64, { 7, 18, 3 }, { 17, 19, 10 }, { 2, 13, 22 }, { 6, 11, 25 }), 64 },
    SHA512 = { sha2(64, 80, { 1, 8, 7 }, { 19, 61, 6 }, { 28, 34, 39 }, { 14, 18, 41 }), 128 },
}

local function hmac(name, key, text)
    local sum, block = table.unpack(sums[name])

    if #key > block then
        key = sum(key)
    end

    key = key .. ("\0"):rep(block - #key)

    local function mixed(with)
        return (key:gsub(".", function(letter)
            return string.char(letter:byte() ~ with)
        end))
    end

    return sum(mixed(0x5c) .. sum(mixed(0x36) .. text))
end

local function code(account, time)
    local sum = hmac(account.algorithm, from_base32(account.key), string.pack(">I8", (time or os.time()) // account.period))

    local at = (sum:byte(#sum) & 15) + 1

    local number = (string.unpack(">I4", sum, at) & 0x7fffffff) % math.tointeger(10 ^ account.digits)

    return ("%0" .. account.digits .. "d"):format(number)
end

-- in two halves, which are easier to read and to type
local function halves(digits)
    local half = #digits // 2

    return digits:sub(1, half) .. " " .. digits:sub(half + 1)
end

-- ---- what is given ----

local function unescaped(text)
    return (text:gsub("%%(%x%x)", function(hex)
        return string.char(tonumber(hex, 16))
    end))
end

local function trimmed(text)
    return (text or ""):match("^%s*(.-)%s*$")
end

local function account(fields)
    local name, issuer = trimmed(fields.name), trimmed(fields.issuer)

    -- most of them name the service twice
    if issuer ~= "" and name:sub(1, #issuer + 1):lower() == issuer:lower() .. ":" then
        name = trimmed(name:sub(#issuer + 2))
    end

    return {
        name = name,
        issuer = issuer,
        key = plain(fields.key),
        algorithm = fields.algorithm or "SHA1",
        digits = fields.digits or 6,
        period = fields.period or 30,
    }
end

-- otpauth://totp/Service:name?secret=…&issuer=…, which is in most QR codes
local function from_link(link)
    local label, rest = link:match("^otpauth://totp/([^?]*)%?(.+)$")

    if not label then
        return
    end

    local given = {}

    for name, value in rest:gmatch("([^&=]+)=([^&]*)") do
        given[name:lower()] = unescaped((value:gsub("+", " ")))
    end

    local digits, period = math.tointeger(tonumber(given.digits or 6)), math.tointeger(tonumber(given.period or 30))
    local algorithm = (given.algorithm or "SHA1"):upper():gsub("%-", "")

    local key = plain(given.secret or "")

    -- a service may have a key as short as it likes
    if key == "" or key:find("[^A-Z2-7]") or not sums[algorithm] or not digits or digits < 6 or digits > 9 or not period or period < 1 then
        return
    end

    return account {
        name = unescaped(label),
        issuer = given.issuer,
        key = key,
        algorithm = algorithm,
        digits = digits,
        period = period,
    }
end

-- the parts of a message of protocol buffers, by their numbers
local function parts(text)
    local at = 1

    local function number()
        local value, by = 0, 0

        while true do
            local byte = text:byte(at)

            if not byte or by > 63 then
                error("cut off")
            end

            at = at + 1
            value = value | (byte & 127) << by
            by = by + 7

            if byte < 128 then
                return value
            end
        end
    end

    return function()
        if at > #text then
            return
        end

        local tag = number()
        local kind = tag & 7

        if kind == 0 then
            return tag >> 3, number()
        elseif kind == 2 then
            local long = number()

            if long < 0 or at + long - 1 > #text then
                error("cut off")
            end

            at = at + long

            return tag >> 3, text:sub(at - long, at - 1)
        end

        error("not known")
    end
end

-- otpauth-migration://offline?data=…, with which Google Authenticator hands over several at once
local function from_export(link)
    local data = link:match("^otpauth%-migration://offline%?data=([^&]+)")
    local bytes = data and amend4.base64(unescaped(data))

    if not bytes then
        return {}
    end

    local found = {}

    local good = pcall(function()
        for part, value in parts(bytes) do
            if part == 1 then
                local given = {}

                for inner, what in parts(value) do
                    given[inner] = what
                end

                local algorithm = ({ [0] = "SHA1", "SHA1", "SHA256", "SHA512" })[given[4] or 0]

                -- the ones that count instead of looking at the clock are left out
                if given[6] ~= 1 and algorithm and #(given[1] or "") > 0 then
                    table.insert(found, account {
                        key = to_base32(given[1]),
                        name = given[2],
                        issuer = given[3],
                        algorithm = algorithm,
                        digits = given[5] == 2 and 8 or 6,
                    })
                end
            end
        end
    end)

    return good and found or {}
end

-- all accounts in a text: a link, or a key alone
local function accounts_in(text)
    text = trimmed(text)

    if #text > 16384 then
        return {}
    end

    if text:find("^otpauth%-migration:") then
        return from_export(text)
    end

    if text:find("^otpauth:") then
        return { from_link(text) }
    end

    return is_key(text) and { account { key = text } } or {}
end

-- ---- the accounts ----

local function title(of)
    return of.issuer ~= "" and of.issuer or of.name ~= "" and of.name or t("No name", "Без названия")
end

local function detail(of)
    return of.issuer ~= "" and of.name or ""
end

local function place(key)
    for index, known in ipairs(store.accounts) do
        if known.key == key then
            return index
        end
    end
end

local function keep(new)
    local at = place(new.key)

    if at then
        store.accounts[at] = new
    else
        table.insert(store.accounts, new)
    end
end

local function drop(key)
    local at = place(key)

    if at then
        table.remove(store.accounts, at)
    end

    if store.last == key then
        store.last = nil
    end
end

-- names that begin with it come first
local function matching(query)
    query = trimmed(query):lower()

    local found, begins = {}, 0

    for _, known in ipairs(store.accounts) do
        local first = title(known):lower():find(query, 1, true)
        local at = first or known.name:lower():find(query, 1, true)

        if at then
            begins = begins + (first == 1 and 1 or 0)

            table.insert(found, first == 1 and begins or #found + 1, known)
        end
    end

    return found
end

local function copy(of)
    amend4.copy(code(of))

    copied = of.key
    store.last = place(of.key) and of.key or store.last

    amend4.after(1.6, function()
        if copied == of.key then
            copied = nil
        end
    end)
end

-- takes a link or a key. Says what is wrong, if anything
local function add(text, name)
    local found = accounts_in(text)

    if #found == 0 then
        return "neither a key nor a link"
    end

    name = trimmed(name)

    if #found == 1 and title(found[1]) == t("No name", "Без названия") then
        if name == "" then
            pending = found[1]

            return
        end

        found[1].name = name
    end

    for _, new in ipairs(found) do
        keep(new)
    end

    adding, pending = nil, nil
end

-- what was copied, which is looked at while there is a field for it
local function offered()
    local text = amend4.clipboard() or ""

    if text ~= seen then
        seen, offers = text, accounts_in(text)
    end

    local new = {}

    for _, one in ipairs(offers) do
        if not place(one.key) then
            table.insert(new, one)
        end
    end

    return new
end

-- ---- the panel ----

local function digits(of)
    return ui.text(halves(code(of)), { size = 20, bold = true, color = "primary" })
end

local function line(of)
    if leaving == of.key then
        return ui.entry {
            id = "leaving",
            text = title(of),
            detail = t("Delete?", "Удалить?"),
            icon = "delete",
            color = "error",
            ui.row {
                ui.button {
                    icon = "close",
                    on_click = function()
                        leaving = nil
                    end,
                },
                ui.button {
                    icon = "check",
                    style = "filled",
                    on_click = function()
                        leaving = nil
                        drop(of.key)
                    end,
                },
            },
        }
    end

    return ui.entry {
        id = "account " .. of.key,
        app = title(of),
        text = title(of),
        detail = detail(of),
        on = copied == of.key,
        on_click = function()
            copy(of)
        end,
        ui.button {
            icon = "delete",
            style = "plain",
            size = 36,
            hover = true,
            on_click = function()
                leaving = of.key
            end,
        },
        of.period ~= 30 and ui.ring { value = 1 - os.time() % of.period / of.period, size = 26 },
        copied == of.key and ui.icon("check", { size = 20, color = "primary" }),
        digits(of),
    }
end

-- how long the codes are good for, which fills the line, and the way to another account
local function head()
    local left = 30 - os.time() % 30

    return ui.row {
        ui.entry {
            text = string.format(t("%d s", "%d с"), left),
            icon = "timer",
            value = left / 30,
            color = left <= LATE and "error" or "",
        },
        ui.button {
            icon = adding and "close" or "add",
            on_click = function()
                adding, pending = not adding, nil
            end,
        },
    }
end

-- puts the lines for a new account into the panel
local function choose(lines)
    if pending then
        table.insert(lines, ui.entry {
            id = "pending",
            text = t("New key", "Новый ключ"),
            icon = "key",
            on = copied == pending.key,
            on_click = function()
                copy(pending)
            end,
            digits(pending),
        })

        table.insert(lines, ui.row {
            ui.input {
                id = "name",
                text = t("Name", "Название"),
                icon = "edit",
                on_submit = function(name)
                    name = trimmed(name)

                    if name ~= "" then
                        pending.name = name
                        keep(pending)
                        adding, pending = nil, nil
                    end
                end,
            },
            ui.button {
                icon = "close",
                on_click = function()
                    pending = nil
                end,
            },
        })

        return
    end

    local found = offered()
    local names = {}

    for index = 1, math.min(#found, 3) do
        names[index] = title(found[index])
    end

    if #found > 0 then
        table.insert(lines, ui.entry {
            id = "offer",
            text = #found == 1 and found[1].name == "" and found[1].issuer == "" and t("Copied key", "Скопированный ключ")
                or table.concat(names, ", ") .. (#found > 3 and " +" .. #found - 3 or ""),
            detail = t("From the clipboard", "Из буфера обмена"),
            icon = "content_paste",
            on_click = function()
                add(seen)
            end,
        })
    end

    table.insert(lines, ui.row {
        ui.input {
            id = "key",
            text = t("Key or otpauth://", "Ключ или otpauth://"),
            icon = "key",
            on_submit = add,
        },
        ui.button {
            icon = "qr_code_scanner",
            on_click = function()
                -- what it reads is copied, and then it is offered here
                adding, scanning = true, true

                offered()
                amend4.call("screenshot", "code")
            end,
        },
    })
end

item = amend4.item {
    name = "2FA",
    tooltip = "2FA",
    icon = "encrypted",
    width = 320,

    -- the last one again, without the panel
    on_click = function(button)
        local at = store.last and place(store.last)

        if button == "right" and at then
            copy(store.accounts[at])

            item:set { icon = "check", text = halves(code(store.accounts[at])) }

            amend4.after(2.5, function()
                item:set { icon = "encrypted", text = "" }
            end)
        end
    end,

    view = function()
        local empty = #store.accounts == 0
        local lines = {}

        if not empty then
            table.insert(lines, head())
        end

        if adding or empty then
            choose(lines)
        end

        for _, known in ipairs(store.accounts) do
            table.insert(lines, line(known))
        end

        return ui.column(lines)
    end,
}

-- the panel is drawn again after it
amend4.every(1, function()
    if scanning and amend4.clipboard() ~= seen then
        scanning = nil

        if #offered() > 0 then
            item:open()
        end
    end
end)

amend4.launcher {
    prefix = "2fa",

    search = function(query)
        local entries = {}

        -- a key works right away, without being kept
        for _, one in ipairs(accounts_in(query)) do
            table.insert(entries, {
                title = halves(code(one)),
                detail = title(one) ~= t("No name", "Без названия") and title(one) or nil,
                icon = "key",
                on_click = function()
                    copy(one)
                end,
            })
        end

        if #entries > 0 then
            return entries
        end

        for _, known in ipairs(matching(query)) do
            table.insert(entries, {
                title = title(known) .. "  " .. halves(code(known)),
                detail = detail(known),
                icon = "encrypted",
                on_click = function()
                    copy(known)
                end,
            })
        end

        return entries
    end,
}

amend4.command("add", function(text, ...)
    local wrong = add(text or "", table.concat({ ... }, " "))

    if pending then
        pending = nil

        return "a key alone needs a name after it"
    end

    return wrong
end)

amend4.command("code", function(...)
    local text = table.concat({ ... }, " ")
    local found = accounts_in(text)[1] or matching(text)[1]

    return found and code(found) or "no such account"
end)

amend4.command("copy", function(...)
    local found = matching(table.concat({ ... }, " "))[1]

    if not found then
        return "no such account"
    end

    copy(found)
end)

amend4.command("delete", function(...)
    local name = trimmed(table.concat({ ... }, " ")):lower()

    for _, known in ipairs(store.accounts) do
        if name ~= "" and (title(known):lower() == name or known.name:lower() == name) then
            return drop(known.key)
        end
    end

    return "no such account"
end)

amend4.command("list", function()
    local lines = {}

    for _, known in ipairs(store.accounts) do
        table.insert(lines, title(known) .. (detail(known) ~= "" and "  " .. detail(known) or ""))
    end

    return #lines > 0 and table.concat(lines, "\n") or "no accounts"
end)
