-- Compatibility for scripts that expect optional community libraries to
-- have loaded already. Packages can replace either global at startup.
local CSS = {}
CSS.__index = CSS
function CSS.new(text)
  assert(type(text) == "string", "CSSMan.new expects a stylesheet")
  local properties = Geyser.StyleSheet:parseCSS(text .. ";")
  return setmetatable({stylesheet=properties}, CSS)
end
function CSS:get(key) return self.stylesheet[key] end
function CSS:set(key, value) self.stylesheet[key] = value end
function CSS:gettable() return self.stylesheet end
function CSS:settable(properties)
  assert(type(properties) == "table", "expected a property table")
  self.stylesheet = properties
end
function CSS:getCSS()
  local lines = {}
  for key, value in spairs(self.stylesheet) do
    lines[#lines+1] = key .. ": " .. value .. ";"
  end
  return table.concat(lines, "\n")
end
CSSMan = CSSMan or CSS

-- Makes text safe to echo into a label or to use in its link targets, so that
-- text from the game cannot add links, pictures or styles.
local entities = {["&"]="&amp;", ["<"]="&lt;", [">"]="&gt;", ['"']="&quot;", ["'"]="&apos;"}
function escapeHtml(text)
  return (tostring(text):gsub("[&<>\"']", entities))
end

-- Use ordinary labels for both headers and pages so existing callbacks,
-- layout propagation and nested consoles all work through Geyser.
local Tabs = Geyser.Container:new{name="TabWindowClass"}
Tabs.parent = Geyser.Container
function Tabs:new(options, container)
  local window = Geyser.Container.new(self, options, container)
  local height = window.tabBarHeight or "10%"
  window.tabBar = Geyser.Label:new({
    name=window.name .. ".bar", x=0, y=0, height=height, width="100%",
  }, window)
  window.tabBar:setColor(window.tabBarColor or "black")
  local tabs = window.tabs or {}
  window.tabs = {}
  window.floatingPages = {}
  for _, name in ipairs(tabs) do window:addTab(name, nil, true) end
  if #window.tabs > 0 then
    if not window:setActiveTab(options.current) then window:setActiveTab(window.tabs[#window.tabs]) end
  end
  return window
end

-- Community tab windows accept CSS rgb() values as well as Geyser colours.
local function background(label, color)
  if type(color) == "string" then
    local r, g, b = color:match("^rgb%(%s*(%d+)%s*,%s*(%d+)%s*,%s*(%d+)%s*%)$")
    if r then return label:setColor(tonumber(r), tonumber(g), tonumber(b)) end
  end
  return label:setColor(color)
end

local ensureTabDir = ...
local function tabFile(window, slot, dir)
  local base = dir or window.defaultDir or (getMudletHomeDir() .. "/AdjustableTabWindow/")
  return base .. "TabWindowTabs" .. (slot or "") .. ".lua", base
end

-- Multiple windows can share a slot. Keep the other windows and any
-- additional settings the full community library put on this window.
function Tabs:save(slot, dir)
  local file, base = tabFile(self, slot, dir)
  local saved = {}
  if io.exists(file) then table.load(file, saved) end
  local state = saved[self.name] or {}
  state.tabs, state.current = self.tabs, self.current
  saved[self.name] = state
  if base:match("[/\\]$") and not io.exists(base) then
    local ok, err = ensureTabDir(base)
    if not ok then return nil, err end
  end
  return table.save(file, saved)
end

-- Detached pages are session-local. The header order still includes them.
function Tabs:load(slot, dir)
  local file = tabFile(self, slot, dir)
  if not io.exists(file) then return "No saved settings found at: " .. file end
  local saved = {}
  table.load(file, saved)
  local state = saved[self.name]
  if type(state) ~= "table" then return false end
  local order = {}
  local function append(name)
    if table.index_of(self.tabs, name) and not table.index_of(order, name) then
      table.insert(order, name)
    end
  end
  for _, name in ipairs(state.tabs or {}) do append(name) end
  for _, name in ipairs(self.tabs) do append(name) end
  self.tabs = order
  return self:setActiveTab(state.current) or self:setActiveTab(self.current)
end

function Tabs:adjustTabStyle()
  for index, name in ipairs(self.tabs) do
    local tab = self[name]
    local active = self.current == name
    local bg = active and (self.activeTabBGColor or self.color1 or "DarkSlateGray")
                          or (self.inactiveTabBGColor or self.color2 or "black")
    local fg = active and (self.activeTabFGColor or "white") or (self.inactiveTabFGColor or "gray")
    background(tab, bg)
    tab:echo((self.floatingPages[name] and "↩ " or "") .. tab.tabText, fg, "c")
    tab:move((100 * (index - 1) / #self.tabs) .. "%", 0)
    tab:resize((100 / #self.tabs) .. "%", "100%")
  end
end

-- Keep the existing page, children and callbacks. The frame belongs to
-- the deck so hiding or deleting the whole deck also affects its floats.
function Tabs:detachTab(name, x, y)
  if type(name) == "number" then name = self.tabs[name] end
  if not table.index_of(self.tabs, name) or self.floatingPages[name] then return false end
  local page = self[name .. "center"]
  local frame = Adjustable.Container:new({
    name=self[name].name .. ".float", titleText=name, autoSave=false, autoLoad=false,
    x=x or 20, y=y or self.tabBar:get_height()+20,
    width=math.max(160, self:get_width()), height=math.max(100, page:get_height()+30),
  }, self)
  if not frame then return false end
  page:changeContainer(frame.Inside)
  if page.container ~= frame.Inside then frame:delete() return false end
  self.floatingPages[name] = frame
  frame.exitLabel:setClickCallback(function() self:attachTab(name) end)
  page:move(0,0)
  page:resize("100%", "100%")
  page:show()
  if self.current == name then
    self.current = nil
    for _, key in ipairs(self.tabs) do
      if not self.floatingPages[key] then self:setActiveTab(key) break end
    end
  end
  self:adjustTabStyle()
  frame:raise()
  return true
end

function Tabs:attachTab(name)
  if type(name) == "number" then name = self.tabs[name] end
  local frame = self.floatingPages[name]
  if not frame then return false end
  local page = self[name .. "center"]
  page:changeContainer(self)
  if page.container ~= self then return false end
  self.floatingPages[name] = nil
  frame:delete()
  page:show(true) -- Clear inherited hiding from a minimized frame.
  page:move(0,self.tabBar.height)
  page:resize("100%","-0px")
  return self:setActiveTab(name)
end

function Tabs:setActiveTab(name)
  if type(name) == "number" then name = self.tabs[name] end
  if not table.index_of(self.tabs, name) then return false end
  if self.floatingPages[name] then return self:attachTab(name) end
  self.current = name
  for _, key in ipairs(self.tabs) do
    local page = self[key .. "center"]
    if name == key then page:show() elseif not self.floatingPages[key] then page:hide() end
  end
  self:adjustTabStyle()
  return true
end
Tabs.activateTab = Tabs.setActiveTab

function Tabs:addTab(name, position, batch)
  if type(name) ~= "string" or name == "" or self[name] ~= nil or self[name .. "center"] ~= nil then
    return false
  end
  table.insert(self.tabs, position or #self.tabs + 1, name)
  local id = self.name .. ".tab." .. name
  local tab = Geyser.Label:new({name=id}, self.tabBar)
  tab.tabText = name
  -- The browser captures the pressed label. Release coordinates remain
  -- relative to it, including negative x when dragging to an earlier tab.
  local pressed, pressedY
  tab:setClickCallback(function(event)
    self:setActiveTab(name)
    pressedY = event and event.y
    pressed = event and event.button == "LeftButton" and event.x or nil
  end)
  tab:setReleaseCallback(function(event)
    local start, startY = pressed, pressedY
    pressed, pressedY = nil, nil
    if not start or event.button ~= "LeftButton" then return end
    local x, y = getWindowGeometry(id)
    if not x then return end
    x, y = x + event.x, y + event.y
    if startY and math.abs(event.y-startY) >= 24 and
       (event.y < -16 or event.y >= self.tabBar:get_height()+16) then
      local w,h = getMainWindowSize()
      -- Negative coordinates in Geyser measure from the far edge.
      local function relative(pixel, origin, size)
        local delta = pixel - origin
        return delta < 0 and delta-size or delta
      end
      local left = math.max(0, math.min(x-start,w-math.max(160,self:get_width())))
      local top = math.max(0, math.min(y-10,h-40))
      self:detachTab(name, relative(left,self:get_x(),self:get_width()),
                           relative(top,self:get_y(),self:get_height()))
      return
    end
    if math.abs(event.x - start) < 4 then return end
    for index, key in ipairs(self.tabs) do
      local left, top, width, height = getWindowGeometry(self[key].name)
      if left and x >= left and x < left + width and y >= top and y < top + height then
        local source = table.index_of(self.tabs, name)
        if source and source ~= index then
          table.remove(self.tabs, source)
          table.insert(self.tabs, index, name)
          self:adjustTabStyle()
        end
        return
      end
    end
  end)
  self[name] = tab
  local page = Geyser.Label:new({
    name=id .. ".page", x=0, y=self.tabBar.height, width="100%", height="-0px",
  }, self)
  page:setColor(0, 0, 0, 0)
  if self.centerStyle then page:setStyleSheet(self.centerStyle) end
  self[name .. "center"] = page
  if not batch then self:setActiveTab(name) end
  return true
end

function Tabs:removeTab(name)
  if type(name) == "number" then name = self.tabs[name] end
  local index = table.index_of(self.tabs, name)
  if not index then return false end
  if self.floatingPages[name] then
    self.floatingPages[name]:delete()
    self.floatingPages[name] = nil
  else
    self[name .. "center"]:delete()
  end
  table.remove(self.tabs, index)
  self[name]:delete()
  self[name], self[name .. "center"] = nil, nil
  if name == self.current then
    self.current = nil
    for _, key in ipairs(self.tabs) do
      if not self.floatingPages[key] then self.current = key break end
    end
  end
  if self.current then self:setActiveTab(self.current) else self:adjustTabStyle() end
  return true
end

function Tabs:setTabBarColor(color)
  self.tabBarColor = color
  self.tabBar:setColor(color)
end
function Tabs:setTabBarCSS(css) self.tabBar:setStyleSheet(css) end
for _, property in ipairs({"ActiveTabBGColor", "ActiveTabFGColor", "InactiveTabBGColor", "InactiveTabFGColor"}) do
  local key = property:sub(1,1):lower() .. property:sub(2)
  Tabs["set" .. property] = function(self, color)
    self[key] = color
    self:adjustTabStyle()
  end
end
Adjustable.TabWindow = Adjustable.TabWindow or Tabs
Geyser.TabWindow = Geyser.TabWindow or Tabs

-- Locking a new panel can request border measurements before attachToBorder
-- registers the panel. Registration itself requests a fresh measurement.
local adjustBorder = Adjustable.Container.adjustBorder
function Adjustable.Container:adjustBorder()
  if type(self.attached) == "string" then
    local registered = Adjustable.Container.Attached[self.attached:lower()]
    if not registered or registered[self.name] ~= self then return false end
  end
  return adjustBorder(self)
end
