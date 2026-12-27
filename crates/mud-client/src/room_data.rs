//! Bounded, allowlisted room observations. Never retain raw protocol packets.
use mud_net::msdp;
use serde::Serialize;
use serde_json::Value;

pub struct Observation<'a> {
    pub protocol: &'static str,
    pub path: &'a str,
    pub value: &'a str,
}

#[derive(Clone, Default, Serialize)]
pub struct RoomData {
    gmcp: Vec<Row>,
    msdp: Vec<Row>,
}
#[derive(Clone, Serialize)]
struct Row {
    field: String,
    path: String,
    value: String,
}

fn text(value: &Value) -> Option<String> {
    let s = value.as_str()?.trim();
    (!s.is_empty()
        && s.len() <= 180
        && !s.chars().any(char::is_control)
        && !crate::auth::private_line(s)
        && !crate::auth::credential_command(s)
        && !s.contains("://"))
    .then(|| s.to_owned())
}
fn number(value: &Value) -> Option<String> {
    let n = value.as_i64().or_else(|| value.as_str()?.parse().ok())?;
    Some(n.to_string())
}
// Only retain a count, even when the game sends full character records.
fn count(value: &Value) -> Option<String> {
    let n = match value {
        Value::Array(entries) => entries.len(),
        Value::String(s) if s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok()?,
        _ => usize::try_from(value.as_u64()?).ok()?,
    };
    (n <= 9999).then(|| n.to_string())
}
fn fields(body: &Value, prefix: &str, rows: &mut Vec<Row>) {
    let Some(object) = body.as_object() else { return };
    for (key, value) in object {
        if rows.len() >= 40 || key.len() > 20 {
            continue;
        }
        let lower = key.to_ascii_lowercase();
        let k = lower.strip_prefix("room_").unwrap_or(&lower);
        let path = format!("{prefix}{key}");
        let (field, result) = match k {
            "num" | "id" | "vnum" | "number" => ("Room ID", number(value)),
            "name" | "short" | "title" => ("Name", text(value)),
            "area" | "areaid" | "area_id" | "zone" | "zone_name" => ("Area", number(value).or_else(|| text(value))),
            "terrain" | "environment" | "env" | "sector" => ("Terrain", number(value).or_else(|| text(value))),
            "players" | "player_count" | "playercount" => ("Players", count(value)),
            "mobs" | "npcs" | "mob_count" | "npc_count" | "mobcount" | "npccount" => ("NPCs", count(value)),
            "daytime" | "time_of_day" | "timeofday" | "daylight" | "lighting" | "light" => {
                let Some(raw) = value.as_str().filter(|s| s.len() <= 32) else {
                    continue;
                };
                let label = match raw.trim().to_ascii_lowercase().as_str() {
                    "day" | "daytime" | "daylight" | "morning" | "noon" | "afternoon" => "Day",
                    "dawn" | "dusk" | "twilight" | "sunset" | "sunrise" | "evening" => "Dusk",
                    "night" | "nighttime" | "midnight" => "Night",
                    _ => continue,
                };
                ("Lighting", Some(label.into()))
            }
            "weather" | "sky" => {
                let Some(raw) = value.as_str().filter(|s| s.len() <= 32) else {
                    continue;
                };
                let label = match raw.trim().to_ascii_lowercase().as_str() {
                    "rain" | "raining" | "rainy" | "drizzle" => "Rain",
                    "snow" | "snowing" | "snowy" => "Snow",
                    "fog" | "foggy" | "mist" | "misty" => "Fog",
                    "clear" | "sunny" => "Clear",
                    _ => continue,
                };
                ("Weather", Some(label.into()))
            }
            "x" | "y" | "z" => (
                match k {
                    "x" => "X",
                    "y" => "Y",
                    _ => "Z",
                },
                number(value),
            ),
            "coords" | "coordinates" => {
                if let Some(coords) = value.as_object() {
                    for (axis, num) in coords {
                        if !matches!(axis.as_str(), "x" | "y" | "z" | "X" | "Y" | "Z") {
                            continue;
                        }
                        if let Some(v) = number(num) {
                            rows.push(Row {
                                field: axis.to_uppercase(),
                                path: format!("{path}.{axis}"),
                                value: v,
                            });
                        }
                    }
                }
                continue;
            }
            "exit_ids" | "exits" => {
                if let Some(exits) = value.as_object() {
                    for (dir, to) in exits {
                        if rows.len() >= 40 || dir.len() > 9 {
                            continue;
                        }
                        let normalized = dir.to_ascii_lowercase();
                        let dir_name = match normalized.as_str() {
                            "n" | "north" => "North",
                            "s" | "south" => "South",
                            "w" | "west" => "West",
                            "e" | "east" => "East",
                            "ne" | "northeast" => "Northeast",
                            "se" | "southeast" => "Southeast",
                            "sw" | "southwest" => "Southwest",
                            "nw" | "northwest" => "Northwest",
                            "u" | "up" => "Up",
                            "d" | "down" => "Down",
                            "in" => "In",
                            "out" => "Out",
                            _ => continue,
                        };
                        let mut target = number(to);
                        let mut source = format!("{path}.{dir}");
                        if let Some(nested) = to.as_object() {
                            for k in ["id", "num", "to", "vnum", "ID", "VNUM", "TO"] {
                                if let Some(n) = nested.get(k).and_then(number) {
                                    target = Some(n);
                                    source.push('.');
                                    source.push_str(k);
                                    break;
                                }
                            }
                        }
                        rows.push(Row {
                            field: format!("Exit · {dir_name}"),
                            path: source,
                            value: target.unwrap_or_else(|| "Unknown destination".into()),
                        });
                    }
                }
                continue;
            }
            _ => continue,
        };
        if let Some(value) = result {
            rows.push(Row {
                field: field.to_owned(),
                path,
                value,
            });
        }
    }
}

fn convert(v: msdp::Value, depth: u8) -> Value {
    match v {
        msdp::Value::String(s) => Value::String(s),
        // Preserve array shape only. Other fields cannot interpret a list as a scalar.
        msdp::Value::Array(items) if items.len() <= 9999 => Value::Array(vec![Value::Null; items.len()]),
        msdp::Value::Table(t) if depth < 3 => Value::Object(
            t.into_iter()
                .take(64)
                .map(|(key, v)| (key, convert(v, depth + 1)))
                .collect(),
        ),
        _ => Value::Null,
    }
}
impl RoomData {
    // A choice is an exact path, including case and protocol. Auto mode
    // requires an unambiguous observation, just like the live preview.
    pub(crate) fn matched_observation(
        &self,
        field: &str,
        choices: &std::collections::BTreeMap<String, String>,
        room: i32,
        gmcp: bool,
        msdp: bool,
    ) -> Option<Observation<'_>> {
        let resolve = |field: &str| {
            let mut matches = [("GMCP", &self.gmcp, gmcp), ("MSDP", &self.msdp, msdp)]
                .into_iter()
                .filter(|(_, _, enabled)| *enabled)
                .flat_map(|(protocol, rows, _)| rows.iter().map(move |row| (protocol, row)))
                .filter(|(protocol, row)| {
                    row.field == field
                        && choices
                            .get(field)
                            .is_none_or(|path| path.split_once(" · ") == Some((*protocol, row.path.as_str())))
                });
            let first = matches.next()?;
            matches.next().is_none().then_some(first)
        };
        let (feed, id) = resolve("Room ID")?;
        let (other, row) = resolve(field)?;
        (feed == other && id.value.parse::<i32>().ok()? == room).then_some(Observation {
            protocol: feed,
            path: &row.path,
            value: &row.value,
        })
    }

    /// Reuse the observation allowlist to validate a saved field/path pair.
    /// Construct only a synthetic leaf, never store observed values.
    pub fn valid_source(field: &str, source: &str) -> bool {
        if source.len() > 80 || field.len() > 32 {
            return false;
        }
        let Some((protocol, path)) = source.split_once(" · ") else {
            return false;
        };
        let lower = path.to_ascii_lowercase();
        let n = match protocol {
            "GMCP" if lower.starts_with("room.info.") => 10,
            "GMCP" | "MSDP" if lower.starts_with("room.") => 5,
            "MSDP" if lower.starts_with("room_info.") => 10,
            "MSDP" if lower.starts_with("room_") => 0,
            _ => return false,
        };
        let mut sample = Value::from(match field {
            "Lighting" => "Day",
            "Weather" => "Clear",
            _ => "1",
        });
        for key in path[n..].rsplit('.') {
            if key.is_empty() {
                return false;
            }
            sample = serde_json::json!({key:sample});
        }
        let mut rows = vec![];
        fields(&sample, &path[..n], &mut rows);
        rows.iter().any(|row| row.field == field && row.path == path)
    }

    /// Whether the game has described a room on this connection.
    pub fn received(&self) -> bool {
        !self.gmcp.is_empty() || !self.msdp.is_empty()
    }
    pub(crate) fn clear(&mut self, name: &str) {
        match name {
            "gmcp" => self.gmcp.clear(),
            "msdp" => self.msdp.clear(),
            _ => {}
        }
    }
    /// Reads only `Room` and `Room.Info`.
    pub(crate) fn observe_gmcp(&mut self, data: &[u8]) {
        let Ok(packet) = std::str::from_utf8(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data)) else {
            return;
        };
        let Some((module, body)) = packet.split_once(char::is_whitespace) else {
            return;
        };
        if !module.eq_ignore_ascii_case("room") && !module.eq_ignore_ascii_case("room.info") {
            return;
        }
        self.gmcp.clear();
        if let Ok(obj) = serde_json::from_str::<Value>(body) {
            fields(&obj, &format!("{module}."), &mut self.gmcp);
        }
    }
    /// Reads only packets that name a room.
    pub(crate) fn observe_msdp(&mut self, data: &[u8]) {
        if !data.windows(4).any(|k| k.eq_ignore_ascii_case(b"room")) {
            return;
        }
        let Ok(vars) = msdp::decode(data) else { return };
        let mut rows = Vec::new();
        let mut room_packet = false;
        for (key, v) in vars {
            if key.eq_ignore_ascii_case("ROOM") || key.eq_ignore_ascii_case("ROOM_INFO") {
                room_packet = true;
                fields(&convert(v, 0), &format!("{key}."), &mut rows);
            } else if key.get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("ROOM_")) {
                room_packet = true;
                fields(&serde_json::json!({key:convert(v,0)}), "", &mut rows);
            }
        }
        if room_packet {
            self.msdp = rows;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn occupancy_reduces_lists_to_counts_and_drops_stale_or_invalid_values() {
        let mut data = RoomData::default();
        let paths = Default::default();
        data.observe_gmcp(br#"Room.Info {"id":12,"players":["private",{"name":"private"}],"npcCount":0}"#);
        assert_eq!(
            data.matched_observation("Players", &paths, 12, true, false)
                .map(|o| o.value),
            Some("2")
        );
        assert_eq!(
            data.matched_observation("NPCs", &paths, 12, true, false)
                .map(|o| o.value),
            Some("0")
        );
        assert_eq!(
            data.matched_observation("Players", &paths, 13, true, false)
                .map(|o| o.value),
            None
        );
        assert!(!serde_json::to_string(&data).unwrap().contains("private"));
        assert!(RoomData::valid_source("Players", "MSDP · ROOM_PLAYERS"));
        data.observe_gmcp(br#"Room.Info {"id":12,"players":-1,"npcs":"private","mobs":10000}"#);
        assert_eq!(
            data.matched_observation("Players", &paths, 12, true, false)
                .map(|o| o.value),
            None
        );
        assert_eq!(
            data.matched_observation("NPCs", &paths, 12, true, false)
                .map(|o| o.value),
            None
        );
        data.observe_msdp(b"\x01ROOM_VNUM\x0212\x01ROOM_PLAYERS\x0203\x01ROOM_MOBS\x02\x05\x02private\x06");
        assert_eq!(
            data.matched_observation("Players", &paths, 12, false, true)
                .map(|o| o.value),
            Some("3")
        );
        assert_eq!(
            data.matched_observation("NPCs", &paths, 12, false, true)
                .map(|o| o.value),
            Some("1")
        );
        assert!(!serde_json::to_string(&data).unwrap().contains("private"));
    }

    #[test]
    fn atmosphere_accepts_only_known_categories_and_matching_sources() {
        let mut data = RoomData::default();
        let paths = Default::default();
        data.observe_msdp(b"\x01ROOM_VNUM\x027\x01ROOM_WEATHER\x02Snowing\x01ROOM_LIGHTING\x02midnight");
        assert_eq!(
            data.matched_observation("Weather", &paths, 7, false, true)
                .map(|o| o.value),
            Some("Snow")
        );
        assert_eq!(
            data.matched_observation("Lighting", &paths, 7, false, true)
                .map(|o| o.value),
            Some("Night")
        );
        assert!(RoomData::valid_source("Lighting", "GMCP · Room.Info.timeOfDay"));
        assert!(RoomData::valid_source("Weather", "MSDP · ROOM_WEATHER"));
        assert!(!RoomData::valid_source("Weather", "MSDP · ROOM_LIGHTING"));
        data.observe_gmcp(br#"Room.Info {"num":7,"sky":"Fog","weather":"rain","light":"private"}"#);
        assert_eq!(
            data.matched_observation("Weather", &paths, 7, true, false)
                .map(|o| o.value),
            None
        );
        assert!(!serde_json::to_string(&data).unwrap().contains("private"));
    }

    #[test]
    fn never_join_an_id_to_another_feed_or_earlier_msdp_sample() {
        let mut data = RoomData::default();
        let mut paths = std::collections::BTreeMap::new();
        data.observe_gmcp(br#"Room.Info {"num":7,"terrain":"road"}"#);
        data.observe_msdp(b"\x01ROOM_VNUM\x027\x01ROOM_TERRAIN\x02forest");
        assert_eq!(
            data.matched_observation("Terrain", &paths, 7, true, false)
                .map(|o| o.value),
            Some("road")
        );
        assert_eq!(
            data.matched_observation("Terrain", &paths, 7, false, true)
                .map(|o| o.value),
            Some("forest")
        );
        assert_eq!(
            data.matched_observation("Terrain", &paths, 7, true, true)
                .map(|o| o.value),
            None
        );
        paths.insert("Room ID".into(), "GMCP · Room.Info.num".into());
        paths.insert("Terrain".into(), "MSDP · ROOM_TERRAIN".into());
        assert_eq!(
            data.matched_observation("Terrain", &paths, 7, true, true)
                .map(|o| o.value),
            None
        );
        paths.insert("Room ID".into(), "MSDP · ROOM_VNUM".into());
        assert_eq!(
            data.matched_observation("Terrain", &paths, 7, true, true)
                .map(|o| o.value),
            Some("forest")
        );
        data.observe_msdp(b"\x01CHAT\x02room");
        assert_eq!(
            data.matched_observation("Terrain", &paths, 7, true, true)
                .map(|o| o.value),
            Some("forest")
        );
        data.observe_msdp(b"\x01ROOM_VNUM\x02unknown");
        assert_eq!(
            data.matched_observation("Terrain", &paths, 7, true, true)
                .map(|o| o.value),
            None
        );
        data.observe_msdp(b"\x01ROOM_TERRAIN\x02water");
        assert_eq!(
            data.matched_observation("Terrain", &paths, 7, true, true)
                .map(|o| o.value),
            None
        );
    }

    #[test]
    fn latest_room_only_with_safe_exit_paths() {
        let mut data = RoomData::default();
        data.observe_gmcp(br#"room {"id":1,"areaid":"Old"}"#);
        data.observe_gmcp(br#"rOoM.InFo {"num":"004","name":"Gate","coords":{"x":-2,"token":"private"},"exits":{"n":{"id":5,"pin":"private"},"s":"private","private":123},"session":"private","terrain":"password: private"}"#);
        data.observe_gmcp(br#"Char.Login {"name":"private"}"#);
        let json = serde_json::to_string(&data).unwrap();
        assert!(!json.contains("private") && !json.contains("Old"));
        assert!(json.contains("rOoM.InFo.exits.n.id") && json.contains("Unknown destination"));
        assert!(data.gmcp.iter().any(|row| row.value == "4"));
        data.observe_msdp(b"\x01ROOM_VNUM\x02123\x01ROOM_EXITS\x02\x03\x01E\x02456\x04\x01ACCOUNT\x02private");
        assert_eq!(data.msdp.len(), 2);
        assert_eq!(data.msdp[1].path, "ROOM_EXITS.E");
        data.clear("gmcp");
        assert!(data.gmcp.is_empty());
    }
}
