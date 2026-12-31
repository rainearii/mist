// Run after building the UI. No game, profile or Rust binary required.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import path from "node:path";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
try {
  const page = await browser.newPage();
  for (const name of ["color-vision", "terrain"]) await page.addScriptTag({ path: path.join(import.meta.dirname, `dist/${name}.js`) });
  const result = await page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.style.cssText = "width:480px;height:320px";
    const panel = new TerrainView.Panel(canvas);
    document.body.append(panel.container);
    const room = { id: 1, name: "Dock", environment: 1, x: 0, y: 0, z: 0, color: "#ffffff" };
    window.clearTerrain = () => panel.update("", null, false);
    window.populationUpdate = (id, occupants) => panel.update("Harbor", {
      rooms: [{...room, id, kit:"plain"}], edges:[], occupants
    },true);
    const draws = [];
    const draw = CanvasRenderingContext2D.prototype.drawImage;
    CanvasRenderingContext2D.prototype.drawImage = function (image, ...args) {
      draws.push(image);
      return draw.call(this, image, ...args);
    };
    const render = (kit, id) => {
      panel.update("Harbor", { rooms: [{ ...room, kit, id }], edges: [] }, true);
      return draws.at(-1);
    };
    const unknown = render(null, 1);
    const label = panel.container.textContent;
    const plain = render("plain", 1);
    const water = Array.from({ length: 128 }, (_, i) => render("water", 4 * (i + 1)));
    const scene = { rooms: [{ ...room, kit: "plain" }, { ...room, id: 2, z: 1, kit: "road" }], edges: [] };
    const observe = (id, kit) => {
      const resolved = TerrainView.resolve({ ...scene, liveTerrain: { id, kit } });
      panel.update("Harbor", resolved, true);
      return panel.container.textContent;
    };
    const live = observe(1, "water");
    const changed = draws.at(-1) !== plain;
    const moved = observe(2, "forest");
    const invalid = observe(1, "constructor");
    observe(1, "water");
    panel.update("Harbor", TerrainView.resolve(scene), true);
    const restored = draws.at(-1) === plain && scene.rooms[0].kit === "plain";
    const landing = { ...room, id: 4, z: 1, kit: "water" };
    panel.update("Harbor", { rooms: [{ ...room, kit: "road" }, landing], edges: [[1, 4]] }, true);
    draws.length = 0;
    panel.container.querySelector('[aria-label="Preview stair landings"]').click();
    const preview = draws[0];
    document.querySelector("dialog[open] button").click();
    const stable = preview === water[0] && draws.at(-1) === preview;
    const light = panel.container.querySelector('[aria-label="Terrain lighting"]');
    const doors = [0,1,2,3,4,5,0].map(status => {
      const source = {...room, kit:"road"};
      if (status === 5) source.oneWay=[2];
      else if (status) source.doors=[[2,"east",status===4 ? 1 : status,status===4]];
      panel.update("Harbor", {rooms:[source,{...room,id:2,x:1}],edges:[[1,2]]},true);
      return [canvas.toDataURL(),canvas.getAttribute("aria-label")];
    });
    const exitMarkers = new Set(doors.map(d=>d[0])).size===5 && doors[3][0]===doors[4][0] &&
      doors[2][1].includes("east closed door") && doors[4][1].includes("route locked") &&
      doors[5][1].includes("One-way to #2") && doors[0][0]===doors[6][0];
    panel.update("Harbor",scene,true);
    const empty = canvas.toDataURL();
    panel.update("Harbor",{...scene,occupants:{players:0,npcs:1}},true);
    const counted = canvas.toDataURL() !== empty && canvas.getAttribute("aria-label").includes("0 players · 1 NPC");
    panel.update("Harbor",{...scene,occupants:{players:2,npcs:null}},true);
    const partial = panel.container.textContent.includes("2 players") && !panel.container.textContent.includes("NPC");
    const roof = render("building",1);
    const cutaway = panel.container.querySelector('[aria-label="Show buildings without roofs"]');
    cutaway.click();
    const indoor = draws.at(-1);
    cutaway.click();
    const restorable = roof.toDataURL() !== indoor.toDataURL() && draws.at(-1) === roof;
    panel.update("Harbor",{...scene,occupants:{players:9,npcs:8}},true);
    const pixels = canvas.getContext("2d").getImageData(0,0,canvas.width,canvas.height).data;
    const marker = (r,g,b) => pixels.some((v,i)=>i%4===0 && v===r && pixels[i+1]===g && pixels[i+2]===b);
    const people = marker(125,234,255) && marker(255,165,109);
    panel.update("Harbor",{rooms:[...scene.rooms,{...room,id:3,z:-1}],edges:[]},true);
    const levels = [canvas.toDataURL()];
    for (const side of ["above","below","above","below"]) {
      panel.container.querySelector(`[aria-label="Outline rooms one floor ${side}"]`).click();
      levels.push(canvas.toDataURL());
    }
    const layers = new Set(levels).size === 4 && levels[0] === levels[4];
    const samples = [];
    for (const time of ["Day", "Dusk", "Night", "Day"]) {
      light.value = time;
      light.dispatchEvent(new Event("change"));
      samples.push(["water","plain","forest","road","building",null].map(kit => render(kit, 4)));
    }
    const lightingChanges = samples[0].every((tile, i) =>
      samples[3][i] === tile && new Set(samples.slice(0, 3).map(s => s[i].toDataURL())).size === 3);
    panel.update("Harbor", { rooms: [{ ...room, kit: "road" }, landing], edges: [[1, 4]] }, true);
    const frames = ["Clear","Rain","Snow","Fog","Rain"].map(weather => {
      panel.update("Harbor", {...scene, atmosphere:{weather, light:"Night"}}, true);
      return canvas.toDataURL();
    });
    const follows = light.disabled && light.value==="Night";
    panel.update("Harbor", { rooms: [{ ...room, kit: "road", doors:[[4,"up",3,false]], oneWay:[4] }, landing], edges: [[1, 4]] }, true);
    return {
      weather: new Set(frames).size===4 && frames[1]===frames[4],
      follows: follows && !light.disabled && light.value==="Day",
      label, live, changed, moved, invalid, restored,
      distinct: unknown.toDataURL() !== plain.toDataURL(),
      cached: new Set(water).size,
      patterns: new Set([...new Set(water)].map((tile) => tile.toDataURL())).size,
      layers, restorable, people, stable, lightingChanges, exitMarkers, counted, partial,
    };
  });
  assert.ok(result.layers, 'independent floor outlines can be combined and restored');
  assert.ok(result.restorable && result.people,"cutaway and anonymous player and NPC figures");
  assert.ok(result.counted && result.partial,"distinguish missing counts from zero");
  assert.ok(result.exitMarkers, "direction, door and lock markers update and clear");
  assert.ok(result.weather, "distinct, stable weather layers");
  assert.ok(result.follows, "restore local lighting after a live feed");
  assert.ok(result.lightingChanges, "each light changes the actual sprites and restores the day cache");
  assert.match(result.live, /water \(live\)/);
  assert.ok(result.changed, "live kit should change the rendered material");
  assert.match(result.moved, /plain/, "ignore hints for a different room");
  assert.match(result.invalid, /plain/, "ignore unrecognized kits");
  assert.ok(result.restored, "removing a live hint restores the saved material");
  assert.match(result.label, /unknown/);
  assert.ok(result.distinct, "unknown rooms should look different from plains");
  assert.equal(result.cached, 4, "share four water sprites across all rooms");
  assert.equal(result.patterns, 4, "vary the water even for room IDs spaced by four");
  assert.ok(result.stable, "landing preview and selected floor should reuse the same room texture");

  await page.getByRole("button", {name:"Fit current floor"}).click();
  const canvas = page.locator("#terrain-canvas");
  const rect = await canvas.boundingBox();
  const x = rect.x + rect.width / 2, y = rect.y + rect.height / 2 + 13;
  const image = () => canvas.evaluate(c => c.toDataURL());
  const centered = await image();
  const names = page.getByRole("button",{name:"Show room names"});
  await names.click();
  assert.equal(await names.getAttribute("aria-pressed"), "true");
  assert.notEqual(await image(), centered);
  await names.click();
  assert.equal(await image(), centered);
  const light = page.getByRole("combobox", {name:"Terrain lighting"});
  await light.selectOption("Night");
  assert.ok(await image() !== centered);
  assert.match(await canvas.getAttribute("aria-label"), /night lighting/);
  await page.getByRole("button", {name:"Preview stair landings"}).click();
  await page.getByRole("img",{name:/Landing terrain water .*Night/}).waitFor({timeout:2000});
  assert.match(await page.locator("dialog[open]").innerText(),/One-way to landing · up locked door/);
  await page.getByText("Cancel",{exact:true}).click();
  await light.selectOption("Day");
  assert.ok(await image() === centered, "lighting does not shift the viewpoint");
  await page.mouse.move(x,y);
  await page.mouse.down();
  await page.mouse.move(x+100,y,{steps:5});
  await page.mouse.up();
  assert.equal(await page.locator("dialog[open]").count(),0,"dragging a stair must not open its preview");
  assert.ok(await image() !== centered,"drag pans the floor");
  await page.mouse.click(x+100,y);
  const preview = page.getByRole("dialog",{name:"Stair landing preview"});
  await preview.waitFor({timeout:2000});
  await preview.getByText("Cancel").click();
  await canvas.press("Home");
  assert.ok(await image() === centered,"Home recenters");
  await canvas.press("ArrowLeft");
  assert.ok(await image() !== centered,"keyboard pans the floor");
  await canvas.press("Home");
  await page.mouse.move(x,y);
  await page.mouse.wheel(0,-120);
  await page.waitForFunction(before => document.querySelector("#terrain-canvas").toDataURL() !== before,
    centered, {timeout:2000});
  await page.getByRole("button", {name:"Fit current floor"}).click();
  assert.ok(await image() === centered,"Fit clears pan and zoom");

  await page.evaluate(()=>window.populationUpdate(1,{players:9,npcs:8,playerSource:"GMCP · Room.Info.players",npcSource:"GMCP · Room.Info.npcs"}));
  const both = await image();
  const population = page.getByRole("button",{name:"Inspect current room population"});
  await population.focus();
  await population.press("Enter");
  const details = page.getByRole("dialog",{name:"Current room population"});
  const totals = details.getByRole("status");
  assert.equal(await totals.innerText(),"Players 9 · NPCs 8");
  assert.match(await details.innerText(), /Players from GMCP · Room.Info.players/);
  assert.match(await details.innerText(), /NPCs from GMCP · Room.Info.npcs/);
  await details.getByLabel("Show player figures").uncheck();
  const npcs = await image();
  assert.notEqual(npcs,both);
  await details.getByLabel("Show NPC figures").uncheck();
  assert.notEqual(await image(),npcs);
  assert.equal(await totals.innerText(),"Players 9 · NPCs 8");
  await details.getByLabel("Show player figures").check();
  await details.getByLabel("Show NPC figures").check();
  assert.equal(await image(),both);
  await page.evaluate(()=>window.populationUpdate(1,{players:0,npcs:null}));
  assert.equal(await totals.innerText(),"Players 0 · NPCs unavailable");
  assert.doesNotMatch(await details.innerText(), /Room.Info/);
  await details.getByRole("button",{name:"Done"}).click();
  assert.ok(await population.evaluate(b=>b===document.activeElement));
  await population.click();
  await page.evaluate(()=>window.populationUpdate(2,null));
  assert.ok(await details.isHidden());
  await page.getByRole("button",{name:"Expand terrain map"}).click();
  await population.click();
  assert.equal(await totals.innerText(),"Players unavailable · NPCs unavailable");
  await page.keyboard.press("Escape");
  assert.ok(await details.isHidden());
  const expanded = page.getByRole("dialog",{name:"Terrain map"});
  assert.ok(await expanded.isVisible());
  // Reopen before the queued close event is delivered.
  await expanded.evaluate(async dialog=>{
    const closed=new Promise(done=>dialog.addEventListener("close",done,{once:true}));
    const toggle=dialog.querySelector('[aria-label="Close terrain map"]');
    toggle.click();
    toggle.click();
    await closed;
  });
  assert.equal(await expanded.locator("canvas").count(),1);
  await population.click();
  await page.evaluate(()=>window.clearTerrain());
  assert.ok(await details.isHidden());
  assert.ok(await expanded.isHidden());
} finally {
  await browser.close();
}
