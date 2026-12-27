use super::{bad_area, ret, warn, Args, Lua, Map, Ret};
use mud_core::map::graph::{valid_position, Graph, Layout};

pub(super) fn call(lua: &Lua, map: &mut Map, a: &Args) -> Ret {
    let layout = match a.func() {
        "setAreaGraphPosition" => {
            let id = a.int(1, "areaID")?;
            let x = a.number(2, "x")?;
            let y = a.number(3, "y")?;
            if !valid_position(x, y) {
                return warn(
                    lua,
                    "x and y must be numbers between -1000000000000000 and 1000000000000000",
                );
            }
            if map.rooms.area(id).is_none() && !map.rooms.area_names().contains_key(&id) {
                return warn(lua, bad_area(id));
            }
            Layout::Pin(id, x, y)
        }
        "resetAreaGraphLayout" => Layout::Reset {
            keep_pinned: !a.is_none_or_nil(1) && a.boolean_optional(1, "keep pinned areas")?,
        },
        _ => Layout::Restore,
    };
    let graph = Graph::build(map, layout);
    if let Layout::Pin(id, _, _) = layout {
        if !graph.areas.contains_key(&id) {
            return warn(lua, bad_area(id));
        }
    }
    graph.save(map);
    if !matches!(layout, Layout::Restore) {
        return ret(lua, true);
    }
    let out = lua.create_table()?;
    let areas = lua.create_table()?;
    for (id, node) in graph.areas {
        let item = lua.create_table()?;
        item.set("name", node.name)?;
        item.set("rooms", node.rooms)?;
        item.set("radius", node.radius)?;
        item.set("x", node.x)?;
        item.set("y", node.y)?;
        item.set("pinned", node.pinned)?;
        areas.set(id, item)?;
    }
    let links = lua.create_table()?;
    for ((from, to), exits) in graph.links {
        let link = lua.create_table()?;
        link.set("from", from)?;
        link.set("to", to)?;
        link.set("exits", exits)?;
        links.push(link)?;
    }
    out.set("areas", areas)?;
    out.set("links", links)?;
    ret(lua, out)
}
