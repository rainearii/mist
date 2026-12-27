// Ported from Mudlet src/EnvironmentKit.cpp at e78d575.
// Copyright (C) 2026 by Mudlet Developers. GPL-2.0-or-later upstream; this
// port GPL-3.0-or-later.

//! Terrain styles from Mudlet's EnvironmentKit.cpp (Mudlet Developers, 2026).
use super::Map;
use crate::Color;
use serde_json::{Map as Object, Value};
use std::collections::BTreeMap;

pub const KEY: &str = "system.mapStyle.environmentKits";
pub const NAMES: [&str; 5] = ["plain", "water", "road", "forest", "building"];

fn object(map: &Map) -> Option<Object<String, Value>> {
    match map.user_data.get(KEY) {
        Some(data) => serde_json::from_str(data).ok(),
        None => Some(Object::new()),
    }
}

/// Preserve unknown entries for maps created by other client versions.
pub fn set(map: &mut Map, id: i32, name: &str) -> Result<(), String> {
    if !name.is_empty() && !NAMES.contains(&name) {
        return Err(format!("kit name '{name}' is not one of: {}", NAMES.join(", ")));
    }
    let mut values = object(map).ok_or_else(|| {
        format!("the map user data '{KEY}' is not a JSON object, so is left alone; fix or remove it first")
    })?;
    if name.is_empty() {
        values.remove(&id.to_string());
    } else {
        values.insert(id.to_string(), Value::String(name.to_owned()));
    }
    if values.is_empty() {
        map.user_data.remove(KEY);
    } else {
        map.user_data.insert(KEY.into(), Value::Object(values).to_string());
    }
    map.rooms.unsaved = true;
    Ok(())
}

/// Decode once per scene. Raw map user data can also change outside the kit API.
pub fn stored(map: &Map) -> BTreeMap<i32, &'static str> {
    object(map)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(key, value)| {
            let name = value.as_str()?;
            Some((key.trim().parse().ok()?, NAMES.into_iter().find(|&n| n == name)?))
        })
        .collect()
}

/// Mudlet's HSL thresholds. Alpha has no bearing on the terrain.
pub fn guess(color: Color) -> &'static str {
    let [r, g, b] = [color.r, color.g, color.b].map(f64::from);
    let high = r.max(g).max(b);
    let low = r.min(g).min(b);
    let light = (high + low) / 510.;
    let delta = high - low;
    if light < 0.1 {
        return "road";
    }
    if light > 0.92 {
        return "building";
    }
    let saturation = delta / (255. - (high + low - 255.).abs());
    if saturation < 0.15 || delta < 0.08 * 255. {
        return "road";
    }
    let hue = 60.
        * if high == r {
            ((g - b) / delta).rem_euclid(6.)
        } else if high == g {
            2. + (b - r) / delta
        } else {
            4. + (r - g) / delta
        };
    if (170.0..250.0).contains(&hue) {
        "water"
    } else if (70.0..170.0).contains(&hue) {
        "forest"
    } else if (15.0..50.0).contains(&hue) && (saturation < 0.6 || light < 0.4) {
        "road"
    } else {
        "building"
    }
}
