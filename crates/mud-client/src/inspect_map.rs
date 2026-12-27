//! Read a map without starting a Lua VM, writing files or connecting.
use crate::{assets::digest, Result};
use mud_core::map::{file, json, xml, Map};
use serde_json::{json, Value};
use std::{collections::BTreeSet, ffi::OsString, fs::OpenOptions, io::Read, path::Path};

const LIMIT: u64 = 128 * 1024 * 1024;
const RESULTS: usize = 80;

fn inspect(path: &Path, profile: &str, query: &str) -> Result<Value> {
    if profile.len() > 512 || query.len() > 512 {
        return Err("Search or profile too long.".into());
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags((rustix::fs::OFlags::NONBLOCK | rustix::fs::OFlags::NOFOLLOW).bits() as i32);
    }
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err("Choose a regular map file up to 128 MiB.".into());
    }
    let input = opts.open(path)?;
    if !input.metadata()?.is_file() {
        return Err("Choose a regular map file.".into());
    }
    let mut bytes = Vec::new();
    input.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err("Map exceeds 128 MiB.".into());
    }
    let mut map = Map::new();
    map.profile_name = profile.to_owned();
    let format = path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match format.as_str() {
        "dat" => {
            file::load(&mut map, &bytes)?;
        }
        "json" => {
            json::load(&mut map, &bytes, "preview")?;
        }
        "xml" => {
            xml::load(&mut map, &bytes)?;
        }
        _ => return Err("Choose a DAT, JSON or XML map.".into()),
    }
    let names = map.rooms.area_names();
    let term = query.trim().to_lowercase();
    let number = term.parse::<i32>().ok();
    let areas: BTreeSet<_> = names
        .iter()
        .filter(|(_, n)| n.to_lowercase().contains(&term))
        .map(|(&id, _)| id)
        .collect();
    let mut results = BTreeSet::new();
    let mut count = 0;
    for (&id, room) in map.rooms.rooms() {
        if id <= 0 {
            continue;
        }
        let exact = Some(id) == number;
        if exact || term.is_empty() || areas.contains(&room.area()) || room.name.to_lowercase().contains(&term) {
            count += 1;
            results.insert((!exact, Some(id) != map.player_room, id));
            if results.len() > RESULTS {
                results.pop_last();
            }
        }
    }
    let short = |s: &str| s.chars().filter(|c| !c.is_control()).take(128).collect::<String>();
    let rows: Vec<_> = results
        .into_iter()
        .map(|(_, _, id)| {
            let r = map.rooms.room(id).unwrap();
            json!({"id":id,"name":short(&r.name),"area":names.get(&r.area()).map(|n|short(n)),
            "coordinates":[r.x(),r.y(),r.z()]})
        })
        .collect();
    Ok(
        json!({"rooms":map.rooms.room_count(),"areas":map.rooms.areas().len(),"player":map.player_room,
        "format":format,"matches":count,"rows":rows,"revision":digest(&bytes)}),
    )
}

pub fn run(args: &[OsString]) -> Result<()> {
    let [path, profile, query] = args else {
        return Err("expected --inspect-map PATH PROFILE SEARCH".into());
    };
    let view = inspect(
        Path::new(path),
        profile.to_str().ok_or("Invalid profile")?,
        query.to_str().ok_or("Invalid search")?,
    )?;
    println!("{view}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_all_formats_preserves_contents_and_caps_matches() {
        let dir = tempfile::tempdir().unwrap();
        let mut map = Map::new();
        map.profile_name = "Harbour".into();
        let area = map.rooms.add_area_named("Docks");
        for id in 1..=95 {
            map.rooms.add_room(id);
            map.rooms.set_room_area(id, area);
            map.rooms.room_mut(id).unwrap().name = format!("Jetty {id}");
        }
        map.player_room = Some(93);
        for (name, bytes) in [
            ("town.DAT", file::save(&map, 0).unwrap()),
            ("town.json", json::save(&map).into_bytes()),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, &bytes).unwrap();
            let view = inspect(&path, "Harbour", "docks").unwrap();
            assert_eq!(view["rows"].as_array().unwrap().len(), 80);
            assert_eq!(view["matches"], 95);
            assert_eq!(view["rows"][0]["id"], 93);
            assert_eq!(inspect(&path, "Harbour", "94").unwrap()["rows"][0]["name"], "Jetty 94");
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
        let path = dir.path().join("town.xml");
        std::fs::write(&path,r#"<map><areas><area id="1" name="Port"/></areas><rooms><room id="17" area="1" title="Pier"><coord x="1" y="2" z="0"/></room></rooms></map>"#).unwrap();
        assert_eq!(
            inspect(&path, "Test", "PIER").unwrap()["rows"][0]["coordinates"],
            json!([1, 2, 0])
        );
        std::fs::write(&path, b"<MudletPackage/>").unwrap();
        assert!(inspect(&path, "Test", "").is_err());
    }
}
