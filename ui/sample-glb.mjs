// A tiny .glb for tests: a flat square facing up, half a step above its base.
// options.nodes are glTF nodes, png an embedded texture, copies repeats the
// triangles, corner overrides the first corner's height, bounds the claimed ones.
import zlib from "node:zlib";

const u32 = n => { const b = Buffer.alloc(4); b.writeUInt32LE(n); return b; };
const pad = (data, fill) => Buffer.concat([data, Buffer.alloc(-data.length & 3, fill)]);
const chunk = (type, data) => Buffer.concat([u32(data.length), Buffer.from(type, "latin1"), data]);

export function sampleGlb({ nodes = [{ mesh: 0 }], png, copies = 1, corner = .5, bounds } = {}) {
  const parts = [
    Buffer.from(new Float32Array([-.45, corner, .45, .45, .5, .45, .45, .5, -.45, -.45, .5, -.45]).buffer),
    Buffer.from(new Float32Array([0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0]).buffer),
    Buffer.from(new Float32Array([0, 0, 1, 0, 1, 1, 0, 1]).buffer),
    Buffer.from(new Uint16Array(Array.from({ length: copies }, () => [0, 1, 2, 0, 2, 3]).flat()).buffer),
    ...png ? [png] : [],
  ];
  let offset = 0;
  const bufferViews = parts.map(part => {
    const view = { buffer: 0, byteOffset: offset, byteLength: part.length };
    offset += pad(part).length;
    return view;
  });
  const bin = Buffer.concat(parts.map(part => pad(part)));
  const json = {
    asset: { version: "2.0" }, scene: 0, scenes: [{ nodes: nodes.map((_, i) => i) }], nodes,
    meshes: [{ primitives: [{ attributes: { POSITION: 0, NORMAL: 1, TEXCOORD_0: 2 }, indices: 3, material: 0 }] }],
    materials: [{ pbrMetallicRoughness: png ? { baseColorTexture: { index: 0 } } : {} }],
    accessors: [[4, "VEC3"], [4, "VEC3"], [4, "VEC2"], [copies * 6, "SCALAR"]].map(([count, type], i) =>
      ({ bufferView: i, componentType: i === 3 ? 5123 : 5126, count, type,
        ...i ? {} : { min: bounds?.min ?? [-.45, .5, -.45], max: bounds?.max ?? [.45, .5, .45] } })),
    bufferViews, buffers: [{ byteLength: bin.length }],
    ...png ? { textures: [{ source: 0 }], images: [{ bufferView: 4, mimeType: "image/png" }] } : {},
  };
  const body = Buffer.concat([
    chunk("JSON", pad(Buffer.from(JSON.stringify(json)), " ")), chunk("BIN\0", bin)]);
  return Buffer.concat([Buffer.from("glTF"), u32(2), u32(body.length + 12), body]);
}

// A square PNG of one color.
export function samplePng(rgb, side = 2) {
  const big = n => { const b = Buffer.alloc(4); b.writeUInt32BE(n); return b; };
  const part = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    return Buffer.concat([big(data.length), body, big(zlib.crc32(body))]);
  };
  const row = Buffer.from([0, ...Array.from({ length: side }, () => rgb).flat()]);
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    part("IHDR", Buffer.concat([big(side), big(side), Buffer.from([8, 2, 0, 0, 0])])),
    part("IDAT", zlib.deflateSync(Buffer.concat(Array.from({ length: side }, () => row)))),
    part("IEND", Buffer.alloc(0)),
  ]);
}
