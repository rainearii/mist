-- Lua 5.1 collects userdata with finalizers, but ignores __gc on tables.
-- Only opt-in callers of require("__gc") get this setmetatable variant.
if not (package and package.preload and newproxy) then return end
local anchor = {}
local set, proxy, get, put = setmetatable, newproxy, rawget, rawset
package.preload["__gc"] = function()
  return function(object, mt)
    -- Preserve normal type checks, __metatable protection and table identity.
    set(object, mt)
    if mt and get(mt, "__gc") then
      -- Anchor on the object itself. A weak-key registry with a strong
      -- callback referencing the object would keep it alive in Lua 5.1.
      local guard = proxy(true)
      getmetatable(guard).__gc = function(dead)
        -- A replaced or removed metatable invalidates its old guard.
        if get(object, anchor) ~= dead then return end
        put(object, anchor, nil)
        local finalize = get(mt, "__gc")
        if finalize then finalize(object) end
      end
      put(object, anchor, guard)
    else
      put(object, anchor, nil)
    end
    return object
  end
end
