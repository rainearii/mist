//! Check a package's `.glb` room model before the page parses it: static,
//! self-contained triangle meshes only. Refuses, never panics.
use serde_json::Value;

pub const MIME: &str = "model/gltf-binary";
/// Room for MAX_TRIANGLES with normals and UVs (a few MiB) plus small
/// textures, while bounding what Art keeps in memory and copies per request.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_JSON: usize = 1024 * 1024;
const MAX_VERTICES: u64 = 65_536;
const MAX_TRIANGLES: u64 = 50_000;
/// Primitives drawn by all nodes, one draw call each.
const MAX_PRIMITIVES: u64 = 64;
const MAX_NODES: usize = 256;
const MAX_DEPTH: usize = 32;
const MAX_ITEMS: usize = 1024;
const MAX_IMAGES: usize = 16;
/// A few KiB of PNG can unpack to gigabytes, so count pixels, not bytes.
const MAX_SIDE: usize = 2048;
/// For all textures of a file: 16 MiB once unpacked.
const MAX_PIXELS: usize = 2048 * 2048;
// Extensions three.js reads by itself, without a decoder or extra objects.
// Not transmission: it draws the whole scene a second time.
const EXTENSIONS: &[&str] = &[
    "KHR_materials_anisotropy",
    "KHR_materials_clearcoat",
    "KHR_materials_emissive_strength",
    "KHR_materials_ior",
    "KHR_materials_iridescence",
    "KHR_materials_sheen",
    "KHR_materials_specular",
    "KHR_materials_unlit",
    "KHR_mesh_quantization",
    "KHR_texture_transform",
];

type Check<T = ()> = Result<T, &'static str>;

fn word(data: &[u8], at: usize) -> Check<usize> {
    at.checked_add(4)
        .and_then(|end| data.get(at..end))
        .and_then(|bytes| bytes.try_into().ok())
        .map(|bytes| u32::from_le_bytes(bytes) as usize)
        .ok_or("truncated file")
}

/// The chunk at `at`: its type, its body and where the next one starts.
fn chunk(data: &[u8], at: usize) -> Check<(&[u8], &[u8], usize)> {
    let length = word(data, at)?;
    let start = at.checked_add(8).ok_or("bad chunk length")?;
    let end = start.checked_add(length).ok_or("bad chunk length")?;
    let kind = data.get(at + 4..start).ok_or("truncated file")?;
    let body = data.get(start..end).ok_or("bad chunk length")?;
    if length % 4 != 0 {
        return Err("bad chunk length");
    }
    Ok((kind, body, end))
}

/// Err says why the page must not load it.
pub fn validate(data: &[u8]) -> Check {
    if data.len() > MAX_BYTES {
        return Err("file too large");
    }
    if data.get(..4) != Some(b"glTF".as_slice()) {
        return Err("not a GLB file");
    }
    if word(data, 4)? != 2 {
        return Err("not GLB version 2");
    }
    if word(data, 8)? != data.len() {
        return Err("wrong file length");
    }
    let (kind, json, next) = chunk(data, 12)?;
    if kind != b"JSON" {
        return Err("first chunk is not JSON");
    }
    if json.len() > MAX_JSON {
        return Err("JSON too large");
    }
    let mut bin = None;
    if next < data.len() {
        let (kind, body, end) = chunk(data, next)?;
        if kind != b"BIN\0" || end != data.len() {
            return Err("unexpected chunk");
        }
        bin = Some(body);
    }
    let root: Value = serde_json::from_slice(json).map_err(|_| "bad JSON")?;
    document(&root, bin.unwrap_or_default())
}

// serde_json limits nesting, so this recursion is bounded.
fn references(value: &Value) -> Check {
    match value {
        Value::Array(items) => items.iter().try_for_each(references),
        Value::Object(object) => {
            for (key, value) in object {
                match key.as_str() {
                    "extras" => continue,
                    "uri" => return Err("external or data URI"),
                    "extensions" => {
                        let used = value.as_object().ok_or("bad extensions")?;
                        if !used.keys().all(|name| EXTENSIONS.contains(&name.as_str())) {
                            return Err("unsupported extension");
                        }
                    }
                    _ => {}
                }
                references(value)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn list<'a>(value: &'a Value, key: &str, max: usize) -> Check<&'a [Value]> {
    match value.get(key) {
        None => Ok(&[]),
        Some(Value::Array(items)) if items.len() <= max => Ok(items),
        Some(_) => Err("bad or oversized list"),
    }
}

fn number(value: &Value, key: &str, default: Option<u64>) -> Check<u64> {
    match value.get(key) {
        None => default.ok_or("missing number"),
        Some(value) => value.as_u64().ok_or("bad number"),
    }
}

fn item<'a, T>(items: &'a [T], index: &Value) -> Check<&'a T> {
    index
        .as_u64()
        .and_then(|i| usize::try_from(i).ok())
        .and_then(|i| items.get(i))
        .ok_or("index out of range")
}

struct View {
    length: u64,
    offset: u64,
    stride: Option<u64>,
}

struct Accessor {
    count: u64,
    component: u64,
    kind: String,
}

#[derive(Clone, Copy, Default)]
struct Cost {
    vertices: u64,
    triangles: u64,
    primitives: u64,
}

impl Cost {
    fn add(&mut self, other: Cost) -> Check {
        self.vertices = self.vertices.saturating_add(other.vertices);
        self.triangles = self.triangles.saturating_add(other.triangles);
        self.primitives = self.primitives.saturating_add(other.primitives);
        if self.vertices > MAX_VERTICES {
            return Err("too many vertices");
        }
        if self.triangles > MAX_TRIANGLES {
            return Err("too many triangles");
        }
        if self.primitives > MAX_PRIMITIVES {
            return Err("too many primitives");
        }
        Ok(())
    }
}

fn document(root: &Value, bin: &[u8]) -> Check {
    if root.pointer("/asset/version").and_then(Value::as_str) != Some("2.0") {
        return Err("not glTF 2.0");
    }
    for name in list(root, "extensionsRequired", MAX_ITEMS)? {
        if !name.as_str().is_some_and(|name| EXTENSIONS.contains(&name)) {
            return Err("unsupported extension");
        }
    }
    references(root)?;
    if !list(root, "skins", 0).is_ok_and(<[Value]>::is_empty) {
        return Err("skins are not supported");
    }
    if !list(root, "animations", 0).is_ok_and(<[Value]>::is_empty) {
        return Err("animations are not supported");
    }

    let buffers = list(root, "buffers", 1)?;
    let mut size = 0;
    if let Some(buffer) = buffers.first() {
        size = number(buffer, "byteLength", None)?;
        if size > bin.len() as u64 {
            return Err("buffer longer than the binary chunk");
        }
    }
    let mut views = Vec::new();
    for view in list(root, "bufferViews", MAX_ITEMS)? {
        item(buffers, view.get("buffer").unwrap_or(&Value::Null))?;
        let offset = number(view, "byteOffset", Some(0))?;
        let length = number(view, "byteLength", None)?;
        if offset.checked_add(length).is_none_or(|end| end > size) {
            return Err("bufferView out of bounds");
        }
        let stride = match view.get("byteStride") {
            None => None,
            Some(_) => Some(number(view, "byteStride", None)?),
        };
        if stride.is_some_and(|s| !(4..=252).contains(&s) || s % 4 != 0) {
            return Err("bad byteStride");
        }
        views.push(View { length, offset, stride });
    }
    let mut accessors = Vec::new();
    for accessor in list(root, "accessors", MAX_ITEMS)? {
        // Both would let a small file ask for large arrays.
        if accessor.get("sparse").is_some() {
            return Err("sparse accessors are not supported");
        }
        let view: &View = item(&views, accessor.get("bufferView").unwrap_or(&Value::Null))?;
        let component = number(accessor, "componentType", None)?;
        let width = match component {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err("bad componentType"),
        };
        let kind = accessor.get("type").and_then(Value::as_str).unwrap_or_default();
        let parts = match kind {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" | "MAT2" => 4,
            "MAT3" => 9,
            "MAT4" => 16,
            _ => return Err("bad accessor type"),
        };
        let count = number(accessor, "count", None)?;
        if count == 0 || count > MAX_TRIANGLES * 3 {
            return Err("bad accessor count");
        }
        let offset = number(accessor, "byteOffset", Some(0))?;
        if !offset.is_multiple_of(width) || !view.offset.is_multiple_of(width) {
            return Err("misaligned accessor");
        }
        let element = width * parts;
        let stride = view.stride.unwrap_or(element);
        let end = (count - 1)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(element))
            .and_then(|n| n.checked_add(offset));
        if stride < element || end.is_none_or(|end| end > view.length) {
            return Err("accessor out of bounds");
        }
        accessors.push(Accessor {
            count,
            component,
            kind: kind.to_owned(),
        });
    }
    let mut images = Vec::new();
    for image in list(root, "images", MAX_IMAGES)? {
        let view: &View = item(&views, image.get("bufferView").unwrap_or(&Value::Null))?;
        // Views are inside the buffer, so these fit.
        let data = &bin[view.offset as usize..][..view.length as usize];
        let kind = match image.get("mimeType").and_then(Value::as_str) {
            Some("image/png") => imagesize::ImageType::Png,
            Some("image/jpeg") => imagesize::ImageType::Jpeg,
            _ => return Err("image is not PNG or JPEG"),
        };
        if !imagesize::image_type(data).is_ok_and(|found| found == kind) {
            return Err("image is not PNG or JPEG");
        }
        let size = imagesize::blob_size(data).map_err(|_| "bad image")?;
        if size.width > MAX_SIDE || size.height > MAX_SIDE {
            return Err("image too large");
        }
        images.push(size.width * size.height);
    }
    // Textures with different samplers each keep a copy of a shared image.
    let mut pixels = 0;
    for texture in list(root, "textures", MAX_ITEMS)? {
        pixels += *item(&images, texture.get("source").unwrap_or(&Value::Null))?;
        if pixels > MAX_PIXELS {
            return Err("too many texture pixels");
        }
    }

    let mut meshes = Vec::new();
    for mesh in list(root, "meshes", MAX_ITEMS)? {
        let mut cost = Cost::default();
        for primitive in list(mesh, "primitives", MAX_ITEMS)? {
            if primitive.get("targets").is_some() {
                return Err("morph targets are not supported");
            }
            let attributes = primitive
                .get("attributes")
                .and_then(Value::as_object)
                .ok_or("missing attributes")?;
            let position: &Accessor = item(&accessors, attributes.get("POSITION").unwrap_or(&Value::Null))?;
            if position.kind != "VEC3" {
                return Err("POSITION is not VEC3");
            }
            for index in attributes.values() {
                if item(&accessors, index)?.count != position.count {
                    return Err("attribute counts differ");
                }
            }
            let mut corners = position.count;
            if let Some(index) = primitive.get("indices") {
                let indices = item(&accessors, index)?;
                if indices.kind != "SCALAR" || !matches!(indices.component, 5121 | 5123 | 5125) {
                    return Err("bad indices");
                }
                corners = indices.count;
            }
            let triangles = match number(primitive, "mode", Some(4))? {
                4 => corners / 3,
                5 | 6 => corners.saturating_sub(2),
                _ => return Err("only triangles are supported"),
            };
            cost.add(Cost {
                vertices: position.count,
                triangles,
                primitives: 1,
            })?;
        }
        meshes.push(cost);
    }

    let nodes = list(root, "nodes", MAX_NODES)?;
    let mut child = vec![false; nodes.len()];
    let indexes: Vec<usize> = (0..nodes.len()).collect();
    let mut children = vec![Vec::new(); nodes.len()];
    let mut total = Cost::default();
    for (node, children) in nodes.iter().zip(&mut children) {
        if node.get("skin").is_some() {
            return Err("skins are not supported");
        }
        if let Some(mesh) = node.get("mesh") {
            total.add(*item(&meshes, mesh)?)?;
        }
        for index in list(node, "children", MAX_NODES)? {
            let index = *item(&indexes, index)?;
            if std::mem::replace(child.get_mut(index).ok_or("index out of range")?, true) {
                return Err("node has two parents");
            }
            children.push(index);
        }
    }
    // With one parent each, a node that no root reaches is on a cycle.
    let mut stack: Vec<(usize, usize)> = indexes.iter().filter(|&&i| !child[i]).map(|&i| (i, 1)).collect();
    let mut seen = 0;
    while let Some((node, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            return Err("nodes nested too deeply");
        }
        seen += 1;
        stack.extend(children[node].iter().map(|&i| (i, depth + 1)));
    }
    if seen != nodes.len() {
        return Err("node cycle");
    }
    let [scene] = list(root, "scenes", 1)? else {
        return Err("needs one scene");
    };
    for index in list(scene, "nodes", MAX_NODES)? {
        if child[*item(&indexes, index)?] {
            return Err("scene node has a parent");
        }
    }
    if root.get("scene").is_some_and(|scene| scene.as_u64() != Some(0)) {
        return Err("index out of range");
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    fn pack(json: &[u8], bin: &[u8]) -> Vec<u8> {
        let mut json = json.to_vec();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut bin = bin.to_vec();
        bin.resize(bin.len().next_multiple_of(4), 0);
        let mut out = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
        for (kind, body) in [(b"JSON", &json), (b"BIN\0", &bin)] {
            if !body.is_empty() {
                out.extend((body.len() as u32).to_le_bytes());
                out.extend(kind);
                out.extend(body);
            }
        }
        let length = out.len() as u32;
        out[8..12].copy_from_slice(&length.to_le_bytes());
        out
    }

    // One indexed triangle: 36 bytes of positions and three u16 indices.
    fn triangle() -> Value {
        json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"},
            ],
            "bufferViews": [
                {"buffer": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 6},
            ],
            "buffers": [{"byteLength": 44}],
        })
    }

    fn model(json: &Value) -> Vec<u8> {
        pack(&serde_json::to_vec(json).unwrap(), &[0; 44])
    }

    pub(crate) fn sample() -> Vec<u8> {
        model(&triangle())
    }

    fn refused(expected: &str, change: impl FnOnce(&mut Value)) {
        let mut json = triangle();
        change(&mut json);
        assert_eq!(validate(&model(&json)), Err(expected), "{json}");
    }

    #[test]
    fn a_small_model_passes() {
        assert_eq!(validate(&sample()), Ok(()));
        let mut json = triangle();
        json["extensionsRequired"] = json!(["KHR_materials_unlit"]);
        json["materials"] = json!([{"extensions": {"KHR_materials_unlit": {}}}]);
        json["extras"] = json!({"uri": "ignored"});
        assert_eq!(validate(&model(&json)), Ok(()));
    }

    // The size is all that is read of an image, so a header will do.
    fn textured(width: u32, height: u32, change: impl FnOnce(&mut Value)) -> Check {
        let mut json = triangle();
        json["images"] = json!([{"bufferView": 0, "mimeType": "image/png"}]);
        json["textures"] = json!([{"source": 0}]);
        change(&mut json);
        let mut bin = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        bin.extend(width.to_be_bytes());
        bin.extend(height.to_be_bytes());
        bin.resize(44, 0);
        validate(&pack(&serde_json::to_vec(&json).unwrap(), &bin))
    }

    #[test]
    fn texture_pixels_are_counted_before_unpacking() {
        let side = MAX_SIDE as u32;
        assert_eq!(textured(side, side, |_| ()), Ok(()));
        assert_eq!(textured(side + 1, 1, |_| ()), Err("image too large"));
        assert_eq!(textured(1, u32::MAX, |_| ()), Err("image too large"));
        let two = |j: &mut Value| j["textures"] = json!([{"source": 0}, {"source": 0}]);
        assert_eq!(textured(side, side / 2, two), Ok(()));
        assert_eq!(textured(side, side / 2 + 1, two), Err("too many texture pixels"));
        let missing = |j: &mut Value| j["textures"] = json!([{}]);
        assert_eq!(textured(1, 1, missing), Err("index out of range"));
        // The loader goes by the declared type, so the bytes must agree.
        let jpeg = |j: &mut Value| j["images"][0]["mimeType"] = json!("image/jpeg");
        assert_eq!(textured(1, 1, jpeg), Err("image is not PNG or JPEG"));
    }

    #[test]
    fn container_refusals() {
        let good = sample();
        let patched = |at: usize, value: &[u8]| {
            let mut data = good.clone();
            data[at..at + value.len()].copy_from_slice(value);
            data
        };
        for (data, expected) in [
            (vec![0; MAX_BYTES + 1], "file too large"),
            (patched(0, b"gltf"), "not a GLB file"),
            (patched(4, &[1]), "not GLB version 2"),
            (patched(8, &[1]), "wrong file length"),
            (patched(12, &u32::MAX.to_le_bytes()), "bad chunk length"),
            (patched(12, &[1, 0, 0, 0]), "bad chunk length"),
            (patched(16, b"BIN\0"), "first chunk is not JSON"),
            (pack(&vec![b' '; MAX_JSON + 4], &[]), "JSON too large"),
            (pack(b"{", &[]), "bad JSON"),
            (pack(&[b'['; 4096], &[]), "bad JSON"),
            (
                {
                    let mut data = good.clone();
                    data.extend([0; 8]);
                    let length = data.len() as u32;
                    data[8..12].copy_from_slice(&length.to_le_bytes());
                    data
                },
                "unexpected chunk",
            ),
        ] {
            assert_eq!(validate(&data), Err(expected));
        }
    }

    #[test]
    fn every_truncation_is_refused_without_a_panic() {
        let good = sample();
        for length in 0..good.len() {
            let mut data = good[..length].to_vec();
            assert!(validate(&data).is_err(), "{length}");
            // The same cut with a header that agrees with it.
            if length >= 12 {
                data[8..12].copy_from_slice(&(length as u32).to_le_bytes());
                assert!(validate(&data).is_err(), "{length}");
            }
        }
    }

    #[test]
    fn document_refusals() {
        refused("not glTF 2.0", |j| j["asset"]["version"] = json!("1.0"));
        refused("external or data URI", |j| j["buffers"][0]["uri"] = json!("a.bin"));
        refused("external or data URI", |j| {
            j["images"] = json!([{"uri": "data:image/png;base64,AA=="}])
        });
        for name in [
            "KHR_draco_mesh_compression",
            "EXT_meshopt_compression",
            "KHR_texture_basisu",
            "KHR_materials_transmission",
        ] {
            refused("unsupported extension", |j| j["extensionsRequired"] = json!([name]));
        }
        refused("unsupported extension", |j| {
            j["nodes"][0]["extensions"] = json!({"EXT_mesh_gpu_instancing": {}})
        });
        refused("skins are not supported", |j| j["skins"] = json!([{}]));
        refused("skins are not supported", |j| j["nodes"][0]["skin"] = json!(0));
        refused("animations are not supported", |j| j["animations"] = json!([{}]));
        refused("morph targets are not supported", |j| {
            j["meshes"][0]["primitives"][0]["targets"] = json!([])
        });
        refused("sparse accessors are not supported", |j| {
            j["accessors"][0]["sparse"] = json!({})
        });
        refused("bad or oversized list", |j| j["buffers"] = json!([{}, {}]));
        refused("bad or oversized list", |j| {
            j["nodes"] = json!(vec![json!({}); MAX_NODES + 1])
        });
        refused("bad or oversized list", |j| {
            j["images"] = json!(vec![json!({}); MAX_IMAGES + 1])
        });
    }

    #[test]
    fn bounds_refusals() {
        refused("buffer longer than the binary chunk", |j| {
            j["buffers"][0]["byteLength"] = json!(45)
        });
        refused("index out of range", |j| j["bufferViews"][0]["buffer"] = json!(1));
        refused("bufferView out of bounds", |j| {
            j["bufferViews"][0]["byteLength"] = json!(45)
        });
        refused("bufferView out of bounds", |j| {
            j["bufferViews"][0]["byteOffset"] = json!(u64::MAX)
        });
        refused("bad byteStride", |j| j["bufferViews"][0]["byteStride"] = json!(2));
        refused("index out of range", |j| j["accessors"][0]["bufferView"] = json!(2));
        refused("bad componentType", |j| {
            j["accessors"][0]["componentType"] = json!(5124)
        });
        refused("bad accessor type", |j| j["accessors"][0]["type"] = json!("VEC5"));
        refused("bad accessor count", |j| j["accessors"][0]["count"] = json!(0));
        refused("bad accessor count", |j| j["accessors"][0]["count"] = json!(u64::MAX));
        refused("misaligned accessor", |j| j["accessors"][0]["byteOffset"] = json!(2));
        refused("accessor out of bounds", |j| j["accessors"][0]["count"] = json!(4));
        refused("accessor out of bounds", |j| {
            j["accessors"][0]["byteOffset"] = json!(u64::MAX - 3)
        });
        refused("index out of range", |j| j["images"] = json!([{"bufferView": 9}]));
        refused("image is not PNG or JPEG", |j| {
            j["images"] = json!([{"bufferView": 0, "mimeType": "image/svg+xml"}])
        });
        refused("index out of range", |j| {
            j["meshes"][0]["primitives"][0]["attributes"]["POSITION"] = json!(7)
        });
        refused("POSITION is not VEC3", |j| {
            j["meshes"][0]["primitives"][0]["attributes"]["POSITION"] = json!(1)
        });
        refused("attribute counts differ", |j| {
            j["accessors"][1]["count"] = json!(2);
            j["meshes"][0]["primitives"][0]["attributes"]["_A"] = json!(1);
        });
        refused("bad indices", |j| j["meshes"][0]["primitives"][0]["indices"] = json!(0));
        refused("only triangles are supported", |j| {
            j["meshes"][0]["primitives"][0]["mode"] = json!(1)
        });
    }

    #[test]
    fn scene_and_budget_refusals() {
        // 300 nodes' worth of one mesh is within the list limits but not the budget.
        refused("too many primitives", |j| {
            j["nodes"] = json!(vec![json!({"mesh": 0}); 65]);
        });
        let mut cost = Cost::default();
        let over = |vertices, triangles| Cost {
            vertices,
            triangles,
            primitives: 1,
        };
        assert_eq!(cost.add(over(MAX_VERTICES + 1, 0)), Err("too many vertices"));
        cost = Cost::default();
        assert_eq!(cost.add(over(0, MAX_TRIANGLES + 1)), Err("too many triangles"));
        refused("index out of range", |j| j["nodes"][0]["mesh"] = json!(1));
        refused("index out of range", |j| j["nodes"][0]["children"] = json!([1]));
        refused("node has two parents", |j| {
            j["nodes"] = json!([{"children": [1, 1]}, {}])
        });
        refused("node cycle", |j| j["nodes"] = json!([{"children": [0]}]));
        refused("node cycle", |j| {
            j["nodes"] = json!([{}, {"children": [2]}, {"children": [1]}])
        });
        refused("nodes nested too deeply", |j| {
            let mut nodes: Vec<_> = (1..=MAX_DEPTH).map(|i| json!({"children": [i]})).collect();
            nodes.push(json!({}));
            j["nodes"] = json!(nodes);
        });
        refused("needs one scene", |j| j["scenes"] = json!([]));
        refused("scene node has a parent", |j| {
            j["nodes"] = json!([{"children": [1]}, {}]);
            j["scenes"][0]["nodes"] = json!([1]);
        });
        refused("index out of range", |j| j["scene"] = json!(1));
    }
}
