-- The CLI presents an English interface. Profiles may register more direction
-- tables and change interfacelanguage before constructing their widgets.
local directions = {}
for _, word in ipairs({"north", "northeast", "east", "southeast", "south", "southwest",
                       "west", "northwest", "up", "down", "in", "out"}) do
    directions[word] = word
end
mudlet.translations = {interfacelanguage = "en_US", en_US = directions}

-- Mist's built-in Adjustable.Container menus. Keep private immutable strings
-- here and return fresh message records so customizations stay local.
local menus = {
    en_US = {
        lock = "Lock", min_restore = "Minimize / restore", save = "Save", load = "Load",
        attach = "Attach", lockstyle = "Lock style", custom = "Custom",
        connectTo = "Connect to", disconnect = "Disconnect",
        top = "Top", bottom = "Bottom", left = "Left", right = "Right",
        standard = "Standard", border = "Border", full = "Full", light = "Light",
    },
    ru_RU = {
        lock = "Заблокировать", min_restore = "Свернуть / восстановить",
        save = "Сохранить", load = "Загрузить", attach = "Прикрепить",
        lockstyle = "Стиль блокировки", custom = "Пользовательские",
        connectTo = "Подключить к", disconnect = "Отключить",
        top = "Сверху", bottom = "Снизу", left = "Слева", right = "Справа",
        standard = "Стандартный", border = "Рамка", full = "Полный", light = "Лёгкий",
    },
}

local function catalogue(path)
    local file = io.open(path, "rb")
    if not file then return nil end
    local limit = 4 * 1024 * 1024
    local data, err = file:read(limit + 1)
    file:close()
    if err then error(err) end
    if not data or data == "" then return {} end
    assert(#data <= limit, "translation file exceeds 4 MiB")
    local entries = yajl.to_value(data)
    assert(type(entries) == "table", "expected a JSON object in " .. path)
    return entries
end

-- Only read files in response to an explicit folder argument. Never search
-- process-relative directories for replacements for the built-in catalogue.
function loadTranslations(packageName, fileName, language, folder)
    fileName = fileName or "mudlet-lua"
    language = language or mudlet.translations.interfacelanguage
    assert(type(packageName) == "string", "loadTranslations: expected a package name")
    assert(type(fileName) == "string", "loadTranslations: expected a filename")
    assert(type(language) == "string", "loadTranslations: expected a language code")
    local result = {}
    if folder == nil then
        if fileName ~= "mudlet-lua" then
            return nil, "unable to find '" .. fileName .. ".json' in built-in translations"
        end
        if packageName == "AdjustableContainer" then
            local labels = menus[language] or menus.en_US
            for key, fallback in pairs(menus.en_US) do
                result[key] = {message = labels[key] or fallback}
            end
        end
    else
        assert(type(folder) == "string", "loadTranslations: expected a folder path")
        if not folder:match("[/\\]$") then folder = folder .. "/" end
        local base = catalogue(folder .. fileName .. ".json")
        local localized = catalogue(folder .. "translated/" .. fileName .. "_" .. language .. ".json")
        if not base and not localized then
            return nil, "unable to find '" .. fileName .. ".json' in '" .. folder .. "'"
        end
        local prefix = packageName .. "."
        for _, entries in ipairs({base or {}, localized or {}}) do
            for key, value in pairs(entries) do
                if type(key) == "string" and key:sub(1, #prefix) == prefix then
                    result[key:sub(#prefix + 1)] = value
                end
            end
        end
    end
    if not next(result) then
        return nil, "couldn't find translations for '" .. packageName .. "'"
    end
    return result
end
