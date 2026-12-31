"use strict";
var MapView;
(function (MapView) {
    MapView.LEVEL = 1.5;
    // Matches the focal length of the script perspective camera in app.ts.
    MapView.FOV = 2 * Math.atan(1 / 2.4) * 180 / Math.PI;
    // Every shape stands on the bottom of the plain box, so scaling grows upward.
    const BASE = -.125;
    const TOPS = { box: .25, sphere: .5, cylinder: .25, cone: .5, pyramid: .5 };
    const LIMIT = 1e6, STUB = .4, UNKNOWN = 0x808080;
    const DIRECTIONS = {
        n: [0, 1, 0], ne: [1, 1, 0], e: [1, 0, 0], se: [1, -1, 0], s: [0, -1, 0], sw: [-1, -1, 0], w: [-1, 0, 0], nw: [-1, 1, 0],
        up: [0, 0, 1], down: [0, 0, -1],
    };
    // Above the plain shapes, and just below their feet.
    const TOP = .4, UNDER = BASE - .02, FADED = .2;
    // Limits for one scene: custom line segments, and pixels of label.
    const DASHES = 1e5, PIXELS = 16e6;
    const SUN = 1.8, AMBIENT = 1.6;
    const clamp = (v, low, high) => Math.min(high, Math.max(low, v));
    const radians = (degrees) => degrees * Math.PI / 180;
    function world(room) {
        return [clamp(room.x, -LIMIT, LIMIT), clamp(room.y, -LIMIT, LIMIT), clamp(room.z, -LIMIT, LIMIT) * MapView.LEVEL];
    }
    MapView.world = world;
    function extent(points) {
        if (!points.length)
            return { min: [0, 0, 0], max: [0, 0, 0] };
        const min = [...points[0]], max = [...points[0]];
        for (const p of points)
            for (let i = 0; i < 3; i++) {
                min[i] = Math.min(min[i], p[i]);
                max[i] = Math.max(max[i], p[i]);
            }
        return { min, max };
    }
    // Rooms without finite coordinates are dropped. An exit to a room that is
    // not shown becomes a short stub; in and out have no direction to point.
    function layout(rooms, visible = () => true, looks = {}, lines = []) {
        const usable = rooms.filter(r => Number.isFinite(r.x + r.y + r.z));
        const all = extent(usable.map(world));
        // The origin covers every floor, so filtering does not move the scene.
        const origin = all.min.map((v, i) => Math.round((v + all.max[i]) / 2));
        const shown = usable.filter(r => visible(r.z));
        const styles = shown.map(r => looks[r.id]);
        // A raised room carries its exit lines with it.
        const points = shown.map((r, i) => {
            const [x, y, z] = world(r);
            return [x, y, z + (styles[i]?.height ?? 0)];
        });
        const levels = new Map(shown.map(r => [r.id, r.z]));
        const local = (p) => p.map((v, i) => v - origin[i]);
        const at = new Map(shown.map((r, i) => [r.id, local(points[i])]));
        const flat = [], climbs = [], stubs = [], locks = [];
        const linked = new Set();
        for (const [index, room] of shown.entries()) {
            const from = at.get(room.id);
            for (const [dir, id] of room.exits) {
                const to = at.get(id);
                if (to) {
                    const key = room.id < id ? room.id + ":" + id : id + ":" + room.id;
                    if (id === room.id || linked.has(key))
                        continue;
                    linked.add(key);
                    (room.z === levels.get(id) ? flat : climbs).push(...from, ...to);
                }
                else {
                    const step = DIRECTIONS[dir];
                    if (step)
                        stubs.push(...from, ...from.map((v, i) => v + step[i] * STUB));
                }
            }
            if (room.locked) {
                const { shape = "box", scale: [wide, deep, tall] = [1, 1, 1] } = styles[index] ?? {};
                const [x, y, z] = from, w = .3 * wide, d = .3 * deep, top = z + BASE + TOPS[shape] * tall + .015;
                const corners = [[x - w, y - d], [x + w, y - d], [x + w, y + d], [x - w, y + d]];
                corners.forEach((a, i) => locks.push(...a, top, ...corners[(i + 1) % 4], top));
            }
        }
        const trails = [], trailInks = [], heads = [], headInks = [];
        let left = DASHES;
        for (const line of lines) {
            const start = at.get(line.from);
            if (!start)
                continue;
            const { dashes, head } = ExitLines.trace(line, .3, Math.min(4096, left));
            left = Math.max(0, left - dashes.length);
            const rgba = ink(line);
            const add = (spots, ends, inks) => {
                for (const [x, y] of spots) {
                    ends.push(clamp(x, -LIMIT, LIMIT) - origin[0], clamp(y, -LIMIT, LIMIT) - origin[1], start[2]);
                    inks.push(...rgba);
                }
            };
            for (const dash of dashes)
                add(dash, trails, trailInks);
            if (head)
                add(head, heads, headInks);
        }
        return {
            ids: Int32Array.from(shown, r => r.id),
            positions: Float32Array.from(points.flatMap(local)),
            colors: Uint32Array.from(shown, (r, i) => {
                const color = styles[i]?.color;
                if (color)
                    return color[0] << 16 | color[1] << 8 | color[2];
                return /^#[0-9a-f]{6}$/i.test(r.color) ? parseInt(r.color.slice(1), 16) : UNKNOWN;
            }),
            looks: styles, levels: Int32Array.from(shown, r => r.z),
            flat: new Float32Array(flat), climbs: new Float32Array(climbs),
            stubs: new Float32Array(stubs), locks: new Float32Array(locks),
            trails: new Float32Array(trails), trailInks: new Float32Array(trailInks),
            heads: new Float32Array(heads), headInks: new Float32Array(headInks),
            origin, ...extent(points),
        };
    }
    MapView.layout = layout;
    // three.js mixes light, so it wants the color without its screen curve.
    function ink({ color, alpha }) {
        const hex = /^#[0-9a-f]{6}$/i.test(color) ? parseInt(color.slice(1), 16) : UNKNOWN;
        const [r, g, b] = [hex >> 16, hex >> 8 & 255, hex & 255].map(v => v <= 10 ? v / 255 / 12.92 : ((v / 255 + .055) / 1.055) ** 2.4);
        return [r, g, b, clamp(alpha / 255, 0, 1)];
    }
    // Draw a label's text once, for both the 3D scene and the flat fallback.
    function letters(words) {
        const rows = words.text.split(/\r?\n/).slice(0, 12);
        const art = document.createElement("canvas"), ctx = art.getContext("2d");
        if (!ctx || !words.text.trim() || !Number.isFinite(words.x + words.y + words.z))
            return;
        // The 2D area map shows 30 pixels per map unit at its normal zoom.
        const size = clamp(words.height ? words.height / (1.2 * rows.length) : words.points * 4 / 3 / 30, .05, 10);
        let font = 32;
        const measure = () => {
            ctx.font = font + "px sans-serif";
            return Math.max(...rows.map(row => ctx.measureText(row).width));
        };
        let width = measure();
        if (width > 2000) {
            font *= 2000 / width;
            width = measure();
        }
        const pad = font / 6;
        art.width = Math.ceil(width + 2 * pad);
        art.height = Math.ceil(rows.length * font * 1.2 + pad);
        ctx.fillStyle = words.bg;
        ctx.fillRect(0, 0, art.width, art.height);
        ctx.font = font + "px sans-serif"; // resizing the canvas cleared it
        ctx.textBaseline = "top";
        ctx.lineJoin = "round";
        ctx.lineWidth = Math.max(1, font / 10);
        ctx.strokeStyle = words.outline ?? words.fg;
        ctx.fillStyle = words.fg;
        rows.forEach((row, i) => {
            const y = pad / 2 + i * font * 1.2;
            if (words.outline && words.outline !== words.fg)
                ctx.strokeText(row, pad, y);
            ctx.fillText(row, pad, y);
        });
        const { x, y, z, top } = words, scale = size / font;
        return { x, y, z, top, width: art.width * scale, height: art.height * scale, art };
    }
    MapView.letters = letters;
    // An image label. The copy is upright in WebGL, which a bitmap is not.
    function picture(at, bitmap) {
        const art = document.createElement("canvas"), ctx = art.getContext("2d");
        const scale = Math.min(1, 2048 / Math.max(bitmap.width, bitmap.height));
        art.width = Math.max(1, Math.round(bitmap.width * scale));
        art.height = Math.max(1, Math.round(bitmap.height * scale));
        if (!ctx || !Number.isFinite(at.x + at.y + at.z))
            return;
        ctx.drawImage(bitmap, 0, 0, art.width, art.height);
        return { ...at, art };
    }
    MapView.picture = picture;
    const lift = (sign) => sign.top ? TOP : UNDER;
    // Custom lines without WebGL. floor gives the z of a room that is shown.
    function paintLines(ctx, lines, floor, project) {
        ctx.save();
        for (const line of lines) {
            const z = floor(line.from);
            if (z === undefined)
                continue;
            const { dashes, head } = ExitLines.trace(line, .3);
            const path = (spots) => {
                const at = spots.map(([x, y]) => project(x, y, z));
                if (at.every(spot => !!spot))
                    at.forEach((spot, i) => i ? ctx.lineTo(spot.x, spot.y) : ctx.moveTo(spot.x, spot.y));
            };
            ctx.globalAlpha = line.alpha / 255;
            ctx.strokeStyle = ctx.fillStyle = line.color;
            ctx.beginPath();
            dashes.forEach(path);
            ctx.stroke();
            ctx.beginPath();
            if (head)
                path(head);
            ctx.fill();
        }
        ctx.restore();
    }
    MapView.paintLines = paintLines;
    // The signs without WebGL. A flat canvas can only slant one, not taper it.
    function paintSigns(ctx, signs, top, level, project) {
        for (const sign of signs) {
            if (sign.top !== top)
                continue;
            const { x, y, z, width, height, art } = sign, up = z + lift(sign) / MapView.LEVEL;
            const a = project(x, y, up), b = project(x + width, y, up), c = project(x, y - height, up);
            if (!a || !b || !c)
                continue;
            ctx.save();
            ctx.globalAlpha = z === level ? 1 : FADED;
            ctx.transform((b.x - a.x) / art.width, (b.y - a.y) / art.width, (c.x - a.x) / art.height, (c.y - a.y) / art.height, a.x, a.y);
            ctx.drawImage(art, 0, 0);
            ctx.restore();
        }
    }
    MapView.paintSigns = paintSigns;
    const onLevel = (scene, i, z) => scene.levels[i] === z;
    // The bounds of one floor, or of everything when that floor has no rooms.
    function floorBounds(scene, z) {
        const points = [];
        scene.ids.forEach((_, i) => {
            if (z !== undefined && onLevel(scene, i, z))
                points.push(scene.origin.map((v, j) => v + scene.positions[i * 3 + j]));
        });
        return points.length ? extent(points) : scene;
    }
    MapView.floorBounds = floorBounds;
    MapView.roomAt = (scene, instance) => instance === undefined ? undefined : scene.ids[instance];
    // Tilt is measured from overhead. Azimuth is the side the camera stands
    // on, counterclockwise from east, so 270 puts north at the top.
    MapView.home = () => ({ target: [0, 0, 0], distance: 24, tilt: 45, azimuth: 270, roll: 0 });
    function limit(c) {
        const or = (v, other) => Number.isFinite(v) ? v : other;
        return {
            target: c.target.map(v => clamp(or(v, 0), -2 * LIMIT, 2 * LIMIT)),
            distance: clamp(or(c.distance, 24), 2, 8 * LIMIT),
            tilt: clamp(or(c.tilt, 45), .01, 82),
            azimuth: (or(c.azimuth, 270) % 360 + 360) % 360,
            roll: or(c.roll, 0) % 360,
        };
    }
    MapView.limit = limit;
    MapView.orbit = (c, azimuth, tilt) => limit({ ...c, azimuth: c.azimuth + azimuth, tilt: c.tilt + tilt });
    MapView.zoom = (c, factor) => limit({ ...c, distance: c.distance / factor });
    // Move the point on the target's floor with a pointer that moved dx,dy
    // pixels (down is positive) across a view of this height.
    function pan(c, dx, dy, height) {
        if (!height)
            return c;
        const focal = height / 2 / Math.tan(radians(MapView.FOV) / 2);
        const a = radians(c.azimuth), r = radians(c.roll), t = radians(c.tilt);
        const u = (dx * Math.cos(r) + dy * Math.sin(r)) / focal, v = (dx * Math.sin(r) - dy * Math.cos(r)) / focal;
        // The floor recedes, so a point further up the screen is further away.
        // The bound stops a long drag from reaching the horizon.
        const away = v * c.distance / Math.max(Math.cos(t) / 4, Math.cos(t) - v * Math.sin(t));
        const right = u * (c.distance + away * Math.sin(t));
        const [x, y, z] = c.target;
        return limit({ ...c, target: [x + right * Math.sin(a) + away * Math.cos(a), y - right * Math.cos(a) + away * Math.sin(a), z] });
    }
    MapView.pan = pan;
    function eye(c) {
        const t = radians(c.tilt), a = radians(c.azimuth), [x, y, z] = c.target;
        return [x + c.distance * Math.sin(t) * Math.cos(a), y + c.distance * Math.sin(t) * Math.sin(a), z + c.distance * Math.cos(t)];
    }
    MapView.eye = eye;
    // Centre the bounds and back off far enough to see their enclosing sphere.
    function frame(c, { min, max }, aspect) {
        const radius = Math.hypot(...max.map((v, i) => v - min[i])) / 2 + 1;
        const half = Math.atan(Math.tan(radians(MapView.FOV) / 2) * Math.min(1, aspect > 0 ? aspect : 1));
        return limit({ ...c, target: min.map((v, i) => (v + max[i]) / 2), distance: radius / Math.sin(half) });
    }
    MapView.frame = frame;
    // The values setMapPerspective and shiftMapPerspective leave in the scene,
    // aimed at the player's room. zoomStep is the client's cameraZoom.
    function scriptCamera([radius, tilt, azimuth, roll], zoomStep, room) {
        return limit({ target: world(room), distance: 12 * radius / 2 ** (zoomStep / 4), tilt, azimuth, roll });
    }
    MapView.scriptCamera = scriptCamera;
    function geometries() {
        const made = {
            box: new MistThree.BoxGeometry(.5, .5, .25),
            sphere: new MistThree.SphereGeometry(.25, 16, 12),
            cylinder: new MistThree.CylinderGeometry(.25, .25, .25, 20),
            cone: new MistThree.ConeGeometry(.25, .5, 20),
            // Four sides, turned so that they face the compass points.
            pyramid: new MistThree.ConeGeometry(.25 * Math.SQRT2, .5, 4).rotateY(Math.PI / 4),
        };
        // three.js builds these along y. Up is z here.
        for (const shape of ["cylinder", "cone", "pyramid"])
            made[shape].rotateX(Math.PI / 2);
        for (const shape in TOPS)
            made[shape].translate(0, 0, TOPS[shape] / 2);
        return made;
    }
    // Opacity and glow vary per room, which instancing has no slot for.
    function surface(clear) {
        // Clear rooms leave depth alone, so the rooms behind them still show.
        const material = new MistThree.MeshLambertMaterial({ transparent: clear, depthWrite: !clear });
        material.onBeforeCompile = (shader) => {
            shader.vertexShader = "attribute vec2 look;varying vec2 vLook;\n" + shader.vertexShader
                .replace("#include <begin_vertex>", "#include <begin_vertex>\nvLook=look;");
            shader.fragmentShader = "varying vec2 vLook;\n" + shader.fragmentShader
                .replace("#include <emissivemap_fragment>", "#include <emissivemap_fragment>\ndiffuseColor.a*=vLook.x;totalEmissiveRadiance+=diffuseColor.rgb*vLook.y;");
        };
        return material;
    }
    // A package's GLSL between our own lines. It changes a room's color before
    // light, fog and fading, and cannot reach the page: it has no directives,
    // and WebGL checks the result like any other shader.
    const wrap = (source) => "// package shader\n" + source + "\n// end of package shader\n";
    function painted({ source, speed }, clear, origin) {
        const material = surface(clear), plain = material.onBeforeCompile, time = { value: 0 };
        material.onBeforeCompile = (shader) => {
            plain(shader);
            Object.assign(shader.uniforms, { mistTime: time, mistOrigin: { value: new MistThree.Vector3(...origin) } });
            shader.vertexShader = "attribute vec4 fade;uniform vec3 mistOrigin;varying vec4 vFade;varying vec3 vAt,vFacing;\n" +
                shader.vertexShader.replace("#include <begin_vertex>", `#include <begin_vertex>
vFade=fade;vAt=(instanceMatrix*vec4(position,1.)).xyz+mistOrigin;
vFacing=objectNormal/vec3(instanceMatrix[0][0],instanceMatrix[1][1],instanceMatrix[2][2]);`);
            shader.fragmentShader = "varying vec4 vFade;varying vec3 vAt,vFacing;uniform float mistTime;\n" + shader.fragmentShader
                // A function, because $ in the package's text means something to replace().
                .replace("void main() {", () => wrap(source) + "void main() {")
                .replace("#include <color_fragment>", `#include <color_fragment>
vec3 mistGlow=vec3(0.);
room(diffuseColor.rgb,mistGlow,vAt,normalize(vFacing),mistTime);
diffuseColor.rgb=mix(clamp(diffuseColor.rgb,0.,1.),vFade.rgb,vFade.a);`)
                .replace("#include <emissivemap_fragment>", "#include <emissivemap_fragment>\ntotalEmissiveRadiance+=clamp(mistGlow,0.,1.)*(1.-vFade.a);");
        };
        // three.js would share one program between all shaders without this.
        material.customProgramCacheKey = () => source;
        return { material, time, speed };
    }
    // Triangles all models of a scene may draw. Rooms past it stay plain.
    const BUDGET = 1e6;
    // Models paint themselves; fade mixes in the paper color, by its alpha.
    function fading(shader) {
        shader.vertexShader = "attribute vec4 fade;varying vec4 vFade;\n" + shader.vertexShader
            .replace("#include <begin_vertex>", "#include <begin_vertex>\nvFade=fade;");
        shader.fragmentShader = "varying vec4 vFade;\n" + shader.fragmentShader
            .replace("#include <color_fragment>", "#include <color_fragment>\ndiffuseColor.rgb=mix(diffuseColor.rgb,vFade.rgb,vFade.a);");
    }
    function textures(material) {
        return Object.values(material).filter(value => value?.isTexture);
    }
    async function unpack(file) {
        let broken = false;
        const manager = new MistThree.LoadingManager();
        manager.onError = () => { broken = true; };
        const loader = new MistThree.GLTFLoader(manager);
        // The loader would fetch() embedded textures from blob: URLs, which the
        // page policy refuses. It allows them in an <img>, which this uses.
        loader.register((parser) => {
            parser.textureLoader = new MistThree.TextureLoader(manager);
            return { name: "MIST_textures" };
        });
        const { scene } = await loader.parseAsync(file, "");
        // glTF has y up. Up is z here.
        scene.rotation.x = Math.PI / 2;
        scene.updateMatrixWorld();
        const kit = { parts: [], triangles: 0 };
        scene.traverse((part) => {
            if (!part.isMesh)
                return;
            kit.parts.push(part);
            // The loader believes the bounds a file claims. Measure them instead.
            part.geometry.computeBoundingBox();
            part.geometry.computeBoundingSphere();
            const { index, attributes } = part.geometry;
            kit.triangles += (index ?? attributes.position).count / 3;
            part.material.onBeforeCompile = fading;
            // There is nothing to reflect, so metal would be black.
            if (part.material.metalness)
                part.material.metalness = 0;
        });
        // Without meshes these are infinite.
        const { min, max } = new MistThree.Box3().setFromObject(scene);
        // A torn image counts as loaded, and decodes as black. This refuses it.
        await Promise.all(kit.parts.flatMap(({ material }) => textures(material))
            .map(async (map) => (await createImageBitmap(map.image)).close()))
            .catch(() => { broken = true; });
        if (broken || ![...min, ...max].every(Number.isFinite)) {
            release(kit);
            throw Error("Unusable model");
        }
        return kit;
    }
    function release(kit) {
        for (const { geometry, material } of kit.parts) {
            geometry.dispose();
            for (const map of textures(material))
                map.dispose();
            material.dispose();
        }
    }
    // Where a three.js camera sees the spots of one area, on a canvas of w by h.
    // origin is the scene's; the camera's matrices must be up to date.
    function lens(camera, origin, area, w, h) {
        const scale = h / 2 / Math.tan(radians(camera.fov) / 2), near = -camera.near;
        // In front of the camera, z is negative.
        const seen = ([, x, y, z]) => {
            const p = world({ x, y, z });
            return new MistThree.Vector3(p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]).applyMatrix4(camera.matrixWorldInverse);
        };
        const pixel = (v) => {
            const unit = scale / -v.z;
            return [w / 2 + v.x * unit, h / 2 - v.y * unit, unit];
        };
        return {
            at(spot) {
                if (spot[0] !== area)
                    return;
                const v = seen(spot);
                return v.z <= near ? pixel(v) : undefined;
            },
            // Keep the visible part of a line that runs past the camera.
            line(from, to) {
                if (from[0] !== area || to[0] !== area)
                    return;
                const a = seen(from), b = seen(to);
                if (a.z > near && b.z > near)
                    return;
                const cut = (v, other) => v.z > near ? v.clone().lerp(other, (near - v.z) / (other.z - v.z)) : v;
                return [pixel(cut(a, b)), pixel(cut(b, a))];
            },
        };
    }
    MapView.lens = lens;
    class View {
        host;
        events;
        canvas = document.createElement("canvas");
        // Script markers and paths, over the 3D canvas.
        pins = document.createElement("canvas");
        overlay = null;
        pinArea;
        renderer;
        scene = new MistThree.Scene();
        camera = new MistThree.PerspectiveCamera(MapView.FOV, 1);
        shapes = geometries();
        ring = new MistThree.TorusGeometry(.45, .05, 8, 32);
        solid = surface(false);
        clearPaint = surface(true);
        sun = new MistThree.DirectionalLight(0xffffff, SUN);
        ambient = new MistThree.AmbientLight(0xffffff, AMBIENT);
        area = {};
        // flat, climbs, stubs, locks
        inks = [0x567784, 0xe7ca96, 0x567784, 0xff9777].map(color => new MistThree.LineBasicMaterial({ color }));
        player = new MistThree.Mesh(this.ring, new MistThree.MeshBasicMaterial({ color: 0xfbd695 }));
        selected = new MistThree.Mesh(this.ring, new MistThree.MeshBasicMaterial({ color: 0x68e2c6 }));
        // Custom lines and their arrows.
        strokes = [MistThree.LineBasicMaterial, MistThree.MeshBasicMaterial].map(Material => new Material({ vertexColors: true, transparent: true, depthWrite: false, side: MistThree.DoubleSide }));
        worn = "null";
        girth = 1;
        signs = []; // set with hang()
        hung = []; // one mesh per sign that fits
        drawn = [];
        models = {};
        kits = new Map(); // by path
        shaders = {};
        paints = new Map();
        broken = new Set(); // shaders that did not compile
        changed = false; // more than time has moved since the last frame
        last = 0;
        scenes = 0; // counts show() and close(), to spot a late model
        data = layout([]);
        view = MapView.home();
        marks = {};
        level;
        pending = 0;
        size = "";
        observer;
        frames;
        drag;
        lost = () => { this.close(); this.events.fallback(); };
        constructor(host, label, events) {
            this.host = host;
            this.events = events;
            const canvas = this.canvas;
            canvas.className = "map3d";
            canvas.tabIndex = 0;
            canvas.setAttribute("aria-label", label);
            canvas.setAttribute("aria-description", "Use arrow keys to pan, shift and arrow keys to orbit. Drag to orbit, shift or right drag to pan. Plus and minus to zoom, Home to fit.");
            // Throws without WebGL2. The canvas is not in the page yet.
            this.renderer = new MistThree.WebGLRenderer({ canvas, antialias: true, alpha: true });
            this.renderer.debug.onShaderError = (gl, program, _, fragment) => {
                const text = gl.getShaderSource(fragment) ?? "";
                let bad = Object.values(this.shaders).filter(({ source }) => text.includes(wrap(source)));
                // three.js rewrites some names in it, so this may be one we don't recognize.
                if (!bad.length && text.includes(wrap("").split("\n")[0]))
                    bad = Object.values(this.shaders);
                for (const { source } of bad)
                    this.broken.add(source);
                if (!bad.length)
                    console.error("THREE.WebGLProgram: Shader Error", gl.getProgramInfoLog(program));
            };
            this.sun.position.set(-1, -2, 4);
            this.player.visible = this.selected.visible = false;
            this.scene.add(this.ambient, this.sun, this.player, this.selected);
            this.camera.up.set(0, 0, 1);
            this.listen();
            this.pins.className = "map-pins";
            this.pins.width = this.pins.height = 1;
            this.pins.setAttribute("aria-hidden", "true");
            host.append(canvas, this.pins);
            this.observer = new ResizeObserver(() => this.draw());
            this.observer.observe(canvas);
        }
        // Replace the rooms. The camera stays where it is. keep holds on to the
        // model files already loaded, so that a walk does not flash plain rooms.
        show(rooms, visible, looks, area, models, keep = false, lines) {
            this.data = layout(rooms, visible, looks ?? {}, lines);
            this.area = area ?? {};
            this.models = models ?? {};
            this.unpaint();
            this.clear();
            this.discard(keep);
            this.surround();
            this.build();
            this.mark(this.marks.player, this.marks.selected);
            this.furnish();
            this.seat();
        }
        // Map labels, flat on their floor like the rest of the map. Show() keeps them.
        hang(signs) {
            this.unhang();
            this.signs = signs;
            let left = PIXELS;
            for (const sign of signs) {
                const { width, height, art } = sign;
                left -= art.width * art.height;
                if (left < 0)
                    break;
                const map = new MistThree.CanvasTexture(art);
                map.colorSpace = MistThree.SRGBColorSpace;
                const ends = [0, 0, 0, width, 0, 0, 0, -height, 0, width, -height, 0];
                const geometry = new MistThree.BufferGeometry();
                geometry.setAttribute("position", new MistThree.BufferAttribute(new Float32Array(ends), 3));
                geometry.setAttribute("uv", new MistThree.BufferAttribute(new Float32Array([0, 1, 1, 1, 0, 0, 1, 0]), 2));
                geometry.setIndex([0, 2, 1, 1, 2, 3]);
                const mesh = new MistThree.Mesh(geometry, new MistThree.MeshBasicMaterial({ map, transparent: true, depthWrite: false, side: MistThree.DoubleSide }));
                mesh.userData.sign = sign;
                this.hung.push(mesh);
            }
            if (this.hung.length)
                this.scene.add(...this.hung);
            this.seat();
            this.dim();
            this.draw();
        }
        // The scene is centered on its rooms, so other rooms move the signs.
        seat() {
            const { origin } = this.data;
            for (const { position, userData: { sign } } of this.hung) {
                const at = world(sign);
                position.set(at[0] - origin[0], at[1] - origin[1], at[2] - origin[2] + lift(sign));
            }
        }
        unhang() {
            for (const mesh of this.hung) {
                this.scene.remove(mesh);
                mesh.geometry.dispose();
                mesh.material.map.dispose();
                mesh.material.dispose();
            }
            this.hung = [];
        }
        dim() {
            for (const { material, userData } of this.hung)
                material.opacity = this.level === undefined || userData.sign.z === this.level ? 1 : FADED;
        }
        // Paint rooms of the current scene with a package's shaders. show() ends it.
        shade(shaders) {
            this.unpaint();
            this.shaders = shaders;
            this.clear();
            this.build();
            this.draw();
        }
        unpaint() {
            for (const { material } of this.paints.values())
                material.dispose();
            this.paints.clear();
            this.shaders = {};
        }
        paint(shader, clear) {
            const key = [shader.speed, clear, shader.source].join();
            let paint = this.paints.get(key);
            if (!paint)
                this.paints.set(key, paint = painted(shader, clear, this.data.origin));
            return paint.material;
        }
        // Rooms start plain. Each model takes over its rooms once it has loaded.
        furnish() {
            const scene = this.scenes;
            const paths = new Set([...this.data.ids].flatMap(id => this.models[id]?.path ?? []));
            for (const path of paths) {
                if (this.kits.has(path))
                    continue;
                const loading = this.events.model?.(path).then(unpack);
                loading?.then(kit => {
                    if (scene !== this.scenes) {
                        release(kit);
                        return;
                    }
                    this.kits.set(path, kit);
                    this.clear();
                    this.build();
                    this.draw();
                }, () => { }); // missing or bad: stay plain
            }
        }
        discard(keep = false) {
            this.scenes++;
            const used = new Set(keep ? [...this.data.ids].map(id => this.models[id]?.path) : []);
            for (const [path, kit] of this.kits) {
                if (used.has(path))
                    continue;
                release(kit);
                this.kits.delete(path);
            }
        }
        // The player's ring takes the marker's colour and size.
        wear(look) {
            const now = JSON.stringify(look ?? null);
            if (now === this.worn)
                return;
            this.worn = now;
            this.girth = look ? Math.max(50, look[1]) / 120 : 1;
            this.player.material.color.set(look ? MapPins.shades(look)[look[0] === 2 ? 1 : 0].slice(0, 7) : 0xfbd695);
            this.mark(this.marks.player, this.marks.selected);
        }
        mark(player, selected) {
            this.marks = { player, selected };
            for (const [marker, id, size] of [[this.player, player, .85 * this.girth], [this.selected, selected, 1.15]]) {
                const i = id === undefined ? -1 : this.data.ids.indexOf(id);
                marker.visible = i >= 0;
                if (i < 0)
                    continue;
                marker.position.fromArray(this.data.positions, i * 3);
                // A wide room must not swallow its ring.
                const [wide, deep] = this.data.looks[i]?.scale ?? [1, 1];
                marker.scale.setScalar(size * Math.max(1, wide, deep));
            }
            this.draw();
        }
        // Every floor of the area; other areas are left out.
        pin(overlay, area) {
            this.overlay = overlay ?? null;
            this.pinArea = area;
            this.draw();
        }
        paintPins(w, h, ratio) {
            const { pins, overlay } = this;
            if (!overlay) {
                pins.width = pins.height = 1;
                return;
            }
            // Chromium can bring the old picture back when a canvas is set to the size
            // it has and nothing is drawn on it. A new size really empties it.
            pins.width = 1;
            pins.width = Math.round(w * ratio);
            pins.height = Math.round(h * ratio);
            const ctx = pins.getContext("2d");
            if (!ctx)
                return;
            ctx.scale(ratio, ratio);
            MapPins.paint(ctx, overlay, lens(this.camera, this.data.origin, this.pinArea, w, h));
        }
        // Fade the rooms on other floors. Only instance colors change.
        emphasise(level) {
            if (level === this.level)
                return;
            this.level = level;
            this.tint();
            this.dim();
            this.draw();
        }
        // The color of exits that stay on one floor.
        ink(color) {
            this.inks[0].color.set(color);
            this.draw();
        }
        // Where the shown rooms are on the canvas, with the pixels per map unit.
        // Rooms behind the camera are missing.
        spots() {
            this.aim();
            const { ids, positions } = this.data, w = this.canvas.clientWidth, h = this.canvas.clientHeight;
            const scale = h / 2 / Math.tan(radians(MapView.FOV) / 2), found = new Map();
            const v = new MistThree.Vector3();
            ids.forEach((id, i) => {
                v.fromArray(positions, i * 3).applyMatrix4(this.camera.matrixWorldInverse);
                if (v.z > -this.camera.near)
                    return;
                const unit = scale / -v.z;
                found.set(id, [w / 2 + v.x * unit, h / 2 - v.y * unit, unit]);
            });
            return found;
        }
        get cameraState() { return this.view; }
        setCamera(c) { this.view = limit(c); this.draw(); }
        fit() {
            const aspect = this.canvas.clientWidth / this.canvas.clientHeight;
            this.setCamera(frame(this.view, floorBounds(this.data, this.level), aspect));
        }
        // The page's own background, unless the area has one.
        paper() {
            const color = this.area.background;
            return color ? new MistThree.Color().setRGB(...color.map(v => v / 255), MistThree.SRGBColorSpace) :
                new MistThree.Color(getComputedStyle(this.canvas).backgroundColor);
        }
        surround() {
            const { background, light = 1, fog = 0 } = this.area;
            this.scene.background = background ? this.paper() : null;
            this.scene.fog = fog > 0 ? new MistThree.Fog(this.paper()) : null;
            this.sun.intensity = SUN * light;
            this.ambient.intensity = AMBIENT * light;
        }
        // The one place that turns rooms into objects. Anything added to drawn
        // is released by clear().
        build() {
            const { ids, positions, looks, flat, climbs, stubs, locks, trails, trailInks, heads, headInks } = this.data;
            // One mesh per shape and kind of paint. members holds the layout's
            // index for each instance.
            const groups = new Map();
            const modelled = new Map();
            let left = BUDGET;
            for (let i = 0; i < ids.length; i++) {
                const kit = this.kits.get(this.models[ids[i]]?.path);
                if (kit && kit.triangles <= left) {
                    left -= kit.triangles;
                    const members = modelled.get(kit);
                    if (members)
                        members.push(i);
                    else
                        modelled.set(kit, [i]);
                    continue;
                }
                const shape = looks[i]?.shape ?? "box", clear = (looks[i]?.opacity ?? 1) < 1;
                let shader = this.shaders[ids[i]];
                if (shader && this.broken.has(shader.source))
                    shader = undefined;
                const key = [shape, clear, shader?.speed, shader?.source].join();
                let group = groups.get(key);
                if (!group)
                    groups.set(key, group = { shape, clear, shader, members: [] });
                group.members.push(i);
            }
            const matrix = new MistThree.Matrix4();
            for (const { shape, clear, shader, members } of groups.values()) {
                // The attribute belongs to this mesh, so it needs its own geometry.
                const geometry = this.shapes[shape].clone();
                geometry.setAttribute("look", new MistThree.InstancedBufferAttribute(new Float32Array(members.length * 2), 2));
                if (shader)
                    geometry.setAttribute("fade", new MistThree.InstancedBufferAttribute(new Float32Array(members.length * 4), 4));
                const material = shader ? this.paint(shader, clear) : clear ? this.clearPaint : this.solid;
                const mesh = new MistThree.InstancedMesh(geometry, material, members.length);
                members.forEach((i, at) => {
                    matrix.makeScale(...(looks[i]?.scale ?? [1, 1, 1]));
                    mesh.setMatrixAt(at, matrix.setPosition(positions[i * 3], positions[i * 3 + 1], positions[i * 3 + 2] + BASE));
                });
                mesh.userData.members = members;
                this.drawn.push(mesh);
            }
            for (const [kit, members] of modelled)
                this.place(kit, members);
            this.tint();
            [flat, climbs, stubs, locks].forEach((ends, i) => {
                if (!ends.length)
                    return;
                const geometry = new MistThree.BufferGeometry();
                geometry.setAttribute("position", new MistThree.BufferAttribute(ends, 3));
                this.drawn.push(new MistThree.LineSegments(geometry, this.inks[i]));
            });
            [[trails, trailInks], [heads, headInks]].forEach(([ends, inks], i) => {
                if (!ends.length)
                    return;
                const geometry = new MistThree.BufferGeometry();
                geometry.setAttribute("position", new MistThree.BufferAttribute(ends, 3));
                geometry.setAttribute("color", new MistThree.BufferAttribute(inks, 4));
                this.drawn.push(new [MistThree.LineSegments, MistThree.Mesh][i](geometry, this.strokes[i]));
            });
            if (this.drawn.length)
                this.scene.add(...this.drawn);
        }
        place(kit, members) {
            const { ids, positions } = this.data;
            const fade = new MistThree.InstancedBufferAttribute(new Float32Array(members.length * 4), 4);
            const matrix = new MistThree.Matrix4(), turn = new MistThree.Matrix4();
            for (const part of kit.parts) {
                part.geometry.setAttribute("fade", fade);
                const mesh = new MistThree.InstancedMesh(part.geometry, part.material, members.length);
                // three.js picks the front of a triangle from the mesh, not from each
                // instance. So a mirrored part mirrors its mesh, and each instance back.
                if (part.matrixWorld.determinant() < 0)
                    mesh.scale.x = -1;
                members.forEach((i, at) => {
                    const { scale, rotation } = this.models[ids[i]];
                    matrix.makeScale(scale, scale, scale).premultiply(turn.makeRotationZ(radians(rotation)))
                        .setPosition(positions[i * 3], positions[i * 3 + 1], positions[i * 3 + 2] + BASE)
                        .premultiply(turn.makeScale(mesh.scale.x, 1, 1)).multiply(part.matrixWorld);
                    mesh.setMatrixAt(at, matrix);
                });
                mesh.userData.members = members;
                this.drawn.push(mesh);
            }
        }
        get meshes() { return this.drawn.filter(o => o.isInstancedMesh); }
        tint() {
            const paper = this.paper(), color = new MistThree.Color(), level = this.level;
            for (const mesh of this.meshes) {
                const { look, fade } = mesh.geometry.attributes;
                mesh.userData.members.forEach((i, at) => {
                    const { opacity = 1, glow = 0 } = this.data.looks[i] ?? {};
                    const faded = level !== undefined && !onLevel(this.data, i, level);
                    // Models and shaders paint first and fade afterwards.
                    fade?.setXYZW(at, paper.r, paper.g, paper.b, faded ? .8 : 0);
                    if (!look)
                        return;
                    color.setHex(this.data.colors[i]);
                    if (faded && !fade)
                        color.lerp(paper, .8);
                    mesh.setColorAt(at, color);
                    look.setXY(at, opacity, faded ? glow * .2 : glow);
                });
                if (fade)
                    fade.needsUpdate = true;
                if (look)
                    mesh.instanceColor.needsUpdate = look.needsUpdate = true;
            }
        }
        clear() {
            for (const object of this.drawn) {
                this.scene.remove(object);
                object.geometry.dispose();
                if (object.isInstancedMesh)
                    object.dispose();
            }
            this.drawn = [];
        }
        aim() {
            const c = this.view, { origin, min, max } = this.data, camera = this.camera;
            const local = (p) => p.map((v, i) => v - origin[i]);
            camera.position.set(...local(eye(c)));
            camera.lookAt(...local(c.target));
            camera.rotateZ(radians(c.roll));
            const reach = Math.hypot(...c.target.map((v, i) => v - (min[i] + max[i]) / 2)) + Math.hypot(...max.map((v, i) => v - min[i]));
            camera.near = Math.max(.1, c.distance / 1000);
            camera.far = c.distance + reach + 10;
            // Measured from the camera's distance, so zooming out never hides the target.
            const fog = this.scene.fog;
            if (fog) {
                fog.near = c.distance;
                fog.far = c.distance * (1 + 1 / this.area.fog);
            }
            camera.aspect = this.canvas.clientWidth / this.canvas.clientHeight || 1;
            camera.updateProjectionMatrix();
            camera.updateMatrixWorld();
        }
        // One frame for any number of changes. Only a moving shader keeps frames
        // coming, at about 30 a second.
        draw() {
            this.changed = true;
            this.inks[1].color.set(ColorVision.mark("#e7ca96"));
            this.inks[3].color.set(ColorVision.mark("#ff9777"));
            this.selected.material.color.set(ColorVision.mark("#68e2c6"));
            if (this.worn === "null")
                this.player.material.color.set(ColorVision.mark("#fbd695"));
            this.next();
        }
        get moving() {
            return this.drawn.some(({ material }) => [...this.paints.values()].some(p => p.speed > 0 && p.material === material)) &&
                !matchMedia("(prefers-reduced-motion: reduce)").matches;
        }
        stop() {
            this.frames?.cancelAnimationFrame(this.pending);
            this.pending = 0;
        }
        next() {
            if (!this.renderer)
                return;
            // Frames come from the window that shows the canvas. It may have moved
            // to another one, whose frames still come when this page is hidden.
            const view = (this.canvas.ownerDocument?.defaultView ?? globalThis);
            if (this.pending && this.frames !== view)
                this.stop();
            this.frames = view;
            this.pending ||= view.requestAnimationFrame(now => {
                this.pending = 0;
                if (!this.changed && now - this.last < 30) {
                    this.next();
                    return;
                }
                const w = this.canvas.clientWidth, h = this.canvas.clientHeight;
                if (!w || !h)
                    return;
                const ratio = Math.min(view.devicePixelRatio, 4096 / Math.max(w, h));
                const size = [w, h, ratio].join();
                if (size !== this.size) {
                    this.size = size;
                    this.renderer.setPixelRatio(ratio);
                    this.renderer.setSize(w, h, false);
                }
                this.aim();
                const moving = this.moving, bad = this.broken.size;
                if (moving)
                    for (const { time, speed } of this.paints.values())
                        time.value = now / 1000 * speed;
                this.renderer.render(this.scene, this.camera);
                this.last = now;
                if (this.changed) {
                    this.changed = false;
                    this.paintPins(w, h, ratio);
                    this.events.painted?.();
                }
                // Rooms whose shader failed were not drawn. Draw them plain.
                if (this.broken.size > bad) {
                    this.clear();
                    this.build();
                    this.draw();
                }
                else if (moving)
                    this.next();
            });
        }
        // The room at a point of the canvas, in CSS pixels.
        idAt(x, y) {
            const meshes = this.meshes;
            if (!meshes.length)
                return;
            this.aim();
            const ray = new MistThree.Raycaster();
            ray.setFromCamera(new MistThree.Vector2(x / this.canvas.clientWidth * 2 - 1, 1 - y / this.canvas.clientHeight * 2), this.camera);
            const hit = ray.intersectObjects(meshes)[0];
            return MapView.roomAt(this.data, hit?.object.userData.members[hit.instanceId]);
        }
        pick(x, y) {
            const id = this.idAt(x, y);
            if (id !== undefined)
                this.events.select(id);
        }
        listen() {
            const canvas = this.canvas;
            canvas.addEventListener("webglcontextlost", this.lost);
            canvas.oncontextmenu = e => e.preventDefault();
            canvas.onpointerdown = e => {
                if ((e.button !== 0 && e.button !== 2) || !e.isPrimary)
                    return;
                const pan = e.button === 2 || e.shiftKey;
                this.drag = { id: e.pointerId, x: e.offsetX, y: e.offsetY, pan, pick: !pan, moved: false };
                canvas.setPointerCapture(e.pointerId);
            };
            canvas.onpointermove = e => {
                const drag = this.drag;
                if (drag?.id !== e.pointerId)
                    return;
                const dx = e.offsetX - drag.x, dy = e.offsetY - drag.y;
                if (!drag.moved && Math.hypot(dx, dy) < 4)
                    return;
                drag.moved = true;
                drag.x = e.offsetX;
                drag.y = e.offsetY;
                this.setCamera(drag.pan ? pan(this.view, dx, dy, canvas.clientHeight) : MapView.orbit(this.view, -dx * .4, -dy * .4));
            };
            canvas.onpointerup = e => {
                if (this.drag?.id !== e.pointerId)
                    return;
                if (this.drag.pick && !this.drag.moved)
                    this.pick(e.offsetX, e.offsetY);
                this.drag = undefined;
            };
            canvas.onlostpointercapture = () => { this.drag = undefined; };
            canvas.onwheel = e => { e.preventDefault(); this.setCamera(MapView.zoom(this.view, e.deltaY < 0 ? 1.25 : .8)); };
            canvas.onkeydown = e => {
                if (e.isComposing || e.altKey || e.ctrlKey || e.metaKey)
                    return;
                const move = (x, y, azimuth, tilt) => this.setCamera(e.shiftKey ?
                    MapView.orbit(this.view, azimuth, tilt) : pan(this.view, x, y, canvas.clientHeight));
                switch (e.key) {
                    case "ArrowLeft":
                        move(60, 0, -15, 0);
                        break;
                    case "ArrowRight":
                        move(-60, 0, 15, 0);
                        break;
                    case "ArrowUp":
                        move(0, 60, 0, -10);
                        break;
                    case "ArrowDown":
                        move(0, -60, 0, 10);
                        break;
                    case "+":
                    case "=":
                        this.setCamera(MapView.zoom(this.view, 1.4));
                        break;
                    case "-":
                        this.setCamera(MapView.zoom(this.view, 1 / 1.4));
                        break;
                    case "Home":
                        this.fit();
                        break;
                    default: return;
                }
                e.preventDefault();
            };
        }
        close() {
            if (!this.renderer)
                return;
            this.stop();
            this.observer.disconnect();
            this.canvas.removeEventListener("webglcontextlost", this.lost);
            this.clear();
            this.unhang();
            this.unpaint();
            this.discard();
            for (const item of [...Object.values(this.shapes), this.ring, this.solid, this.clearPaint, ...this.inks, ...this.strokes, this.player.material, this.selected.material])
                item.dispose();
            this.renderer.dispose();
            // The canvas is discarded; give its context back now.
            this.renderer.forceContextLoss();
            this.renderer = undefined;
            this.canvas.remove();
            this.pins.remove();
        }
    }
    MapView.View = View;
    function open(host, label, events) {
        try {
            return new View(host, label, events);
        }
        catch {
            events.fallback();
        }
    }
    MapView.open = open;
})(MapView || (MapView = {}));
