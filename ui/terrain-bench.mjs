// Run after npm run build. Measures Chromium canvas work, excluding the network and Rust.
import { chromium } from "playwright-core";
import path from "node:path";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  await page.addScriptTag({ path: path.join(import.meta.dirname, "dist/terrain.js") });
  const results = await page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.style.cssText = "width:1152px;height:640px";
    const panel = new TerrainView.Panel(canvas);
    document.body.append(panel.container);
    const rooms = [], edges = [];
    const kits = ["water", "road", "building", "forest", "plain"];
    for (let z = -2; z <= 2; z++) for (let y = -8; y <= 8; y++) for (let x = -8; x <= 8; x++) {
      const id = rooms.length + 1;
      rooms.push({id, x, y, z, kit:kits[id % kits.length], name:"Room " + id, environment:1, color:"#ffffff"});
      if (x > -8) edges.push([id - 1, id]);
      if (y > -8) edges.push([id - 17, id]);
    }
    rooms.unshift(...rooms.splice(Math.floor(rooms.length / 2), 1));
    const scene = { rooms, edges };
    panel.update("Dense", scene, true);
    const click = label => panel.container.querySelector(`[aria-label="${label}"]`).click();
    for (const side of ["above","below"]) click("Outline rooms one floor " + side);
    click("Show buildings without roofs");
    const ctx = canvas.getContext("2d");
    const measure = fn => {
      const times = [];
      for (let i = 0; i < 55; i++) {
        const start = performance.now();
        fn();
        // Include canvas rasterization without transferring the full image.
        ctx.getImageData(576, 320, 1, 1);
        if (i >= 5) times.push(performance.now() - start);
      }
      times.sort((a,b) => a-b);
      return { medianMs: times[24], p95Ms: times[47] };
    };
    return {rooms:rooms.length, edges:edges.length, unchanged:measure(() => panel.update("Dense",scene,true)),
      rotation:measure(() => click("Rotate right"))};
  });
  console.log(browser.version(), JSON.stringify(results));
} finally {
  await browser.close();
}
