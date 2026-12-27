-- Package scripts share one logical working directory per Lua state.
-- Keep it out of the host process so other profiles retain their own paths.
local files, join, own = ...
local disk = {currentdir=lfs.currentdir, dir=lfs.dir, attributes=lfs.attributes, mkdir=lfs.mkdir,
              symlinkattributes=lfs.symlinkattributes, rmdir=lfs.rmdir, touch=lfs.touch}
local function virtual(path)
    return path and (path:match("^:[/\\]") or path:match("^%.[/\\]:[/\\]"))
end
local cwd
local function resolve(path)
    if not path or path == "" then return path end
    if virtual(path) then
        return (path:gsub("^%.[/\\]", ""):gsub("\\", "/"))
    end
    return join(cwd, path)
end

local function prefix(path)
    return path:sub(-1) == "/" and path or path .. "/"
end

local function directory(path)
    local head = prefix(path)
    for name in pairs(files) do
        if name:sub(1, #head) == head then return true end
    end
    return false
end

local function attributes(read, path, field)
    path = resolve(path)
    local info, err
    local data = files[path]
    if data then
        if field == "mode" then return "file" end
        local size
        if type(data) == "function" then size = data(path, false) else size = #data end
        info = {mode="file", size=size}
    else
        if virtual(path) then err = "resource not found" else info, err = read(path) end
        if not info and directory(path) then info = {mode="directory", size=0} end
    end
    if not info then return nil, err end
    if type(field) == "table" then
        for k,v in pairs(info) do field[k] = v end
        return field
    end
    if field then return info[field] end
    return info
end
function lfs.attributes(path, field)
    return attributes(disk.attributes, path, field)
end
function lfs.symlinkattributes(path, field)
    return attributes(disk.symlinkattributes, path, field)
end

function lfs.currentdir()
    if cwd then return cwd end
    return disk.currentdir()
end

function lfs.chdir(path)
    if path == "" then return nil, "empty directory name" end
    local target = join(lfs.currentdir(), path)
    local mode, err = lfs.attributes(target, "mode")
    if mode ~= "directory" then return nil, err or "not a directory" end
    cwd = target
    return true
end

function lfs.mkdir(path)
    path = resolve(path)
    if files[path] or directory(path) then return nil, "file exists" end
    if virtual(path) then return nil, "package resources are read-only" end
    return disk.mkdir(path)
end

function lfs.touch(path, ...)
    path = resolve(path)
    if virtual(path) or directory(path) then return nil, "package resources are read-only" end
    if files[path] then
        local ok, err = own(path)
        if not ok then return nil, err end
    end
    return disk.touch(path, ...)
end

function lfs.rmdir(path)
    path = resolve(path)
    if virtual(path) or files[path] or directory(path) then return nil, "package resources are read-only" end
    return disk.rmdir(path)
end

function lfs.dir(path)
    path = resolve(path)
    if files[path] then error("not a directory", 2) end
    local head = prefix(path)
    local children = {}
    for name in pairs(files) do
        if name:sub(1, #head) == head then
            children[name:sub(#head + 1):match("^[^/]+")] = true
        end
    end
    local real
    if virtual(path) and not next(children) then error("resource directory not found", 2) end
    if not virtual(path) and (not next(children) or disk.attributes(path, "mode") == "directory") then
        real = disk.dir(path)
    else
        children["."], children[".."] = true, true
    end
    -- The iterator and handle share one cursor. Closing early releases
    -- the host directory iterator even if the Lua handle stays in scope.
    local handle = {}
    function handle:close()
        if not rawequal(self, handle) then error("directory handle expected", 2) end
        real, children = nil, nil
    end
    local function iterate()
        if not children then return end
        if real then
            local entry = real()
            if entry then children[entry] = nil; return entry end
            real = nil
        end
        local entry = next(children)
        if entry then children[entry] = nil else handle:close() end
        return entry
    end
    function handle:next()
        if not rawequal(self, handle) then error("directory handle expected", 2) end
        if not children then error("closed directory", 2) end
        return iterate()
    end
    return iterate, handle
end

local exists, remove, rename = io.exists, os.remove, os.rename
function io.exists(path)
    path = resolve(path)
    return files[path] ~= nil or directory(path) or (not virtual(path) and exists(path))
end
function os.remove(path)
    path = resolve(path)
    if virtual(path) or directory(path) then return nil, "package resources are read-only" end
    if files[path] then
        local ok, err = own(path)
        if not ok then return nil, err end
    end
    return remove(path)
end
function os.rename(from, to)
    from, to = resolve(from), resolve(to)
    if virtual(from) or virtual(to) or directory(from) or directory(to) then return nil, "package resources are read-only" end
    -- Copy both first, so that a rename over a shipped file replaces it.
    for _, path in ipairs({from, to}) do
        if files[path] then
            local ok, err = own(path)
            if not ok then return nil, err end
        end
    end
    return rename(from, to)
end
-- Packages may write generated artwork beside mounted assets. Only create
-- the missing parent when a script actually opens a new file for writing.
local open = io.open
function io.open(path, mode)
    if virtual(path) then return nil, "resource not found" end
    if mode and mode:match("^[wa]") then
        local parent = path:match("^(.+)/[^/]+$")
        if parent and not disk.attributes(parent) and directory(parent) then
            disk.mkdir(parent)
        end
    end
    return open(path, mode)
end
-- Lua 5.1 opens filenames passed to the default stream setters and
-- require's file searchers directly, bypassing the io.open wrapper.
for _, key in ipairs({"input", "output"}) do
    local stream = io[key]
    if stream then
        io[key] = function(value)
            if type(value) == "string" and virtual(value) then
                if key == "output" then error("package resources are read-only", 2) end
                value = assert(io.open(value, "r"))
            end
            return stream(value)
        end
    end
end

local function guard_searcher(index, key)
    local loader = package.loaders[index]
    if not loader then return end
    package.loaders[index] = function(name)
        if virtual(name) then return "\n\tno such package resource" end
        local original = package[key]
        if type(original) ~= "string" or not original:find(":",1,true) then return loader(name) end
        local paths = {}
        for template in original:gmatch("[^;]+") do
            if not virtual(template) then paths[#paths+1] = template end
        end
        -- The stock searcher returns a chunk without executing it. Restore
        -- the original search path even if the chunk could not be compiled.
        package[key] = table.concat(paths, ";")
        local ok, result = pcall(loader, name)
        package[key] = original
        if not ok then error(result, 2) end
        return result
    end
end
guard_searcher(2, "path")
guard_searcher(3, "cpath")
guard_searcher(4, "cpath")

return resolve
