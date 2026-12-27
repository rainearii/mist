-- The game sends a lowercase live room feed and uppercase explored-map
-- batches. Keep the adapter private so a package can take over the same DAT.
local newKey, reconcile = ...
local owner = "mist.tsunami.mapper"
local key, batch, current, asked, dirty
local rooms, waiting, areas, nextId, count
local directions = {north=1,northeast=2,northwest=3,east=4,west=5,south=6,
                    southeast=7,southwest=8,up=9,down=10,["in"]=11,out=12}
local terrain = {
    forest={273,"forest"}, jungle={285,"forest"}, water={275,"water"},
    underwater={281,"water"}, building={288,"building"}, road={289,"road"},
    town={287,"road"}, bridge={290,"road"}, plains={279,"plain"}
}

local function eligible()
    -- The switch is Mist's. The flag is set by Mudlet's mapping scripts to say that one is running.
    if getConfig("mistBuiltInMap") == false then return false end
    if type(mudlet) == "table" and mudlet.mapper_script == true then return false end
    local host, port, online = getConnectionInfo()
    local transport = getConnectionTransport()
    if not ((transport=="tls" and port==8023) or (transport=="ssh" and (port==22 or port==2222))) then return false end
    host = host:lower()
    if not online or (host ~= "tsunami.thebigwave.net" and host ~= "thebigwave.net") then return false end
    if TsunamiMapper or TsunamiMapUpdater or TideglassUI or DisdainUI or TsunamiUI or GrimoireMap then return false end
    for _, name in ipairs(getPackages()) do
        local n = name:lower()
        if n:find("mapper",1,true) or n:find("tideglass",1,true) or n:find("disdain",1,true)
            or n:find("tsunamiui",1,true) then return false end
    end
    return true
end

local function integer(n)
    return type(n) == "number" and n == math.floor(n) and math.abs(n) <= 2147483647
end

-- One pending destination per room/direction. Withdraw obsolete requests
-- immediately, even if the old destination is never sent by the game.
local function queue(id, code, remote)
    waiting[remote] = waiting[remote] or {}
    waiting[remote][id * 16 + code] = true
end

local function link(id, code, remote)
    if not code or not integer(remote) or remote <= 0 then return end
    local changed, pending, previous = reconcile(id,code,remote,rooms[remote] or 0)
    if changed then dirty = true end
    if previous > 0 and previous ~= remote and waiting[previous] then
        waiting[previous][id * 16 + code] = nil
        if not next(waiting[previous]) then waiting[previous] = nil end
    end
    if pending then queue(id,code,remote) end
end

local function resolve(remote)
    local slots = waiting[remote]
    waiting[remote] = nil
    for slot in pairs(slots or {}) do
        local id, code = math.floor(slot/16), slot%16
        -- A script may have deleted or replaced the source while we waited.
        if getRoomUserData(id,"mist.exit."..code) == tostring(-remote) then
            link(id,code,remote)
        end
    end
end

local function start()
    local saved = getMapUserData("tsunami.map_id")
    local known = getRooms()
    if getMapUserData(owner) ~= "1" then
        if saved or next(known) or next(getAllMapUserData()) then return false end
        dirty = true
        saved = newKey
        setMapUserData(owner,"1")
        setMapUserData("tsunami.map_id",saved)
    end
    if type(saved) ~= "string" or not saved:match("^mist%-%x+$") or #saved ~= 21 then return false end
    rooms, waiting, areas, nextId, count = {}, {}, getAreaTable(), 1, 0
    for id in pairs(known) do
        count = count + 1
        local data = getAllRoomUserData(id)
        local remote = tonumber(data["tsunami.gmcp_id"])
        if remote then rooms[remote] = id end
        if data["tsunami.map_src"] == "server" then
            for name,value in pairs(data) do
                local code = tonumber(name:match("^mist%.exit%.(%d+)$"))
                local dest = code and tonumber(value)
                if code and code >= 1 and code <= 12 and integer(dest) and dest < 0 then
                    queue(id,code,-dest)
                end
            end
        end
    end
    for remote in pairs(rooms) do
        if waiting[remote] then resolve(remote) end
    end
    key = saved
    return true
end

local function place(remote, area, x, y, z, exits, tags)
    if not integer(remote) or remote <= 0 then return end
    local id = rooms[remote]
    if not id then
        if type(area) ~= "string" or #area == 0 or #area > 256 or area:find("%c") or
           not integer(x) or not integer(y) or not integer(z) or
           math.max(math.abs(x),math.abs(y),math.abs(z)) > 1000000 then return end
        if count >= 100000 then return end
        if not areas[area] then areas[area] = addAreaName(area) end
        if not areas[area] then return end
        id = createRoomID(nextId)
        if not id or not addRoom(id,areas[area]) then return end
        dirty = true
        nextId, count = id + 1, count + 1
        rooms[remote] = id
        setRoomCoordinates(id,x,y,z)
        setRoomName(id,"["..remote.."]")
        setRoomUserData(id,"tsunami.gmcp_id",tostring(remote))
        setRoomUserData(id,"tsunami.map_src","server")
        resolve(remote)
    end
    if getRoomUserData(id,"mist.scope_hidden") == "1" then
        setRoomHidden(id,false)
        setRoomUserData(id,"mist.scope_hidden","")
        dirty = true
    end
    if type(exits) == "table" then
        for dir,to in pairs(exits) do link(id,directions[dir],to) end
    end
    if type(tags) == "table" and getRoomEnv(id) == -1 then
        for _, tag in ipairs(tags) do
            local entry = type(tag) == "string" and terrain[tag:lower()]
            if entry then
                setRoomEnv(id,entry[1])
                local _, configured = getMapEnvironmentKit(entry[1])
                if not configured then setMapEnvironmentKit(entry[1],entry[2]) end
                break
            end
        end
    end
    return id
end

local function active()
    return asked and eligible() and getMapUserData(owner) == "1" and getMapUserData("tsunami.map_id") == key
end

registerAnonymousEventHandler("sysConnectionEvent", function()
    asked, batch, current = false, nil, nil
end)
registerAnonymousEventHandler("gmcp.room", function()
    local r = gmcp.room
    if type(r) ~= "table" or not integer(r.id) or r.id <= 0 then return end
    if not asked then
        if not eligible() or not start() then return end
        asked = true
        sendGMCP('Map.Sync {"map":"'..key..'","place":2}')
    end
    if not active() then return end
    current = r.id
    local id = place(current,r.areaid,r.x,r.y,r.z,r.exit_ids)
    if id then centerview(id) end
end)
registerAnonymousEventHandler("gmcp.Map.Begin", function()
    local b = gmcp.Map.Begin
    if active() and type(b)=="table" and b.map == key and integer(b.total) and b.total >= 0 and b.total <= 100000 then
        batch = {total=b.total,remaining=b.total,scope=b.scope,seen={},full=b.full==1}
    end
end)
registerAnonymousEventHandler("gmcp.Map.Rooms", function()
    local m = gmcp.Map.Rooms
    if not batch or not active() or type(m)~="table" or m.map ~= key or type(m.rooms)~="table" then return end
    if #m.rooms > 200 or #m.rooms > batch.remaining then batch=nil; return end
    for _, row in ipairs(m.rooms) do
        if type(row) ~= "table" or batch.seen[row[1]] or not place(row[1],row[2],row[3],row[4],row[5],row[6],row[8]) then
            batch=nil; return
        end
        batch.seen[row[1]]=true
        batch.remaining=batch.remaining-1
    end
    if rooms[current] then centerview(rooms[current]) end
end)
registerAnonymousEventHandler("gmcp.Map.End", function()
    local e = gmcp.Map.End
    if not batch or not active() or type(e)~="table" or e.map ~= key then return end
    local b = batch
    batch = nil
    if b.remaining ~= 0 or e.sent ~= b.total then return end
    -- On a complete narrower scope, hide only previously synced rooms.
    -- Retain notes and manual edits, and never unhide player-hidden rooms.
    local prior = getMapUserData("tsunami.map_scope")
    if b.full and prior == "account" and b.scope == "character" then
        for remote,id in pairs(rooms) do
            if not b.seen[remote] and remote ~= current and not getRoomHidden(id)
                and getRoomUserData(id,"tsunami.map_src") == "server" then
                setRoomHidden(id,true)
                setRoomUserData(id,"mist.scope_hidden","1")
            end
        end
    end
    if b.scope=="account" or b.scope=="character" then setMapUserData("tsunami.map_scope",b.scope) end
    if dirty or b.total > 0 or b.scope ~= prior then
        -- Without a name every sync would leave another dated file behind.
        dirty = not saveMap("map/autosave.dat")
        if dirty then echo("M*st could not save the Tsunami map.\n") end
    end
end)
