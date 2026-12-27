// Opt-in test for a trusted TideglassUI archive using only a temporary profile.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const archive = process.env.TIDEGLASS_UI_PACKAGE;
if (!archive) {
  console.log("Skipping TideglassUI. Set TIDEGLASS_UI_PACKAGE to the trusted archive.");
  process.exit(0);
}
const binary = path.resolve(process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client"));
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mist-tideglass-"));
const server = net.createServer(socket => {
  socket.on("error", () => {});
  socket.resume();
});
const timeout = 90000;
async function check(restarted) {
  const env = {...process.env,HOME:home};
  for (const k of Object.keys(env)) if (k.startsWith("MUD_MCP_")) delete env[k];
  const child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--no-browser", "--home", home],
    {cwd:home, env, stdio:["ignore","ignore","pipe"]});
  const exited = once(child,"exit");
  let url;
  let diagnostics = "";
  child.stderr.on("data", bytes => {
    if (url) return;
    diagnostics += bytes;
    url = diagnostics.match(/Console: (\S+#[0-9a-f]{64})/)?.[1];
  });
  const page = await browser.newPage({viewport:{width:1920,height:1000}});
  const widget = id => page.locator('[data-name="TacticalUI.'+id+'"]');
  try {
    for (let i = 0; i < timeout/100 && !url && child.exitCode === null; i++) await pause(100);
    assert.ok(url,"TideglassUI failed to start");
    page.setDefaultTimeout(timeout);
    await page.route("**/*", route => new URL(route.request().url()).origin === new URL(url).origin
      ? route.continue() : route.abort());
    await page.goto(url);
    await widget("settings_open").click();
    await widget("settings_theme1").waitFor();
    if (restarted) {
      assert.equal(await widget("settings_frame").evaluate(el => getComputedStyle(el).backgroundColor),"rgb(36, 40, 45)");
      return;
    }
    await widget("settings_choosecolour").click();
    const wheel = widget("colourPicker_wheel");
    await wheel.waitFor();
    await page.waitForFunction(() => {
      const node = document.querySelector('[data-name="TacticalUI.colourPicker_wheel"]');
      return node?.style.getPropertyValue("--svg-source").includes("blob:");
    });
    const box = await wheel.boundingBox();
    const preview = () => widget("colourPicker_preview").evaluate(el => el.style.backgroundColor);
    const before = await preview();
    await wheel.evaluate(node => {
      const sources = new Set();
      let frames = 0, blanks = 0, request;
      function sample() {
        const src = node.style.getPropertyValue("--svg-source");
        if (!node.isConnected || !node.offsetWidth || !src.includes("blob:")) blanks++;
        sources.add(src);
        frames++;
        request = requestAnimationFrame(sample);
      }
      sample();
      window.endDragCheck = () => {
        cancelAnimationFrame(request);
        return {frames,blanks,revisions:sources.size};
      };
    });
    await page.mouse.move(box.x+65,box.y+130);
    await page.mouse.down();
    for (let i=0;i<25;i++) {
      await page.mouse.move(box.x+128+102*Math.cos(i/5),box.y+128+102*Math.sin(i/5));
      await pause(36);
    }
    await page.mouse.up();
    await page.waitForFunction(old => document.querySelector('[data-name="TacticalUI.colourPicker_preview"]')?.style.backgroundColor !== old,before);
    const stats = await page.evaluate(() => window.endDragCheck());
    console.log("Picker drag", stats);
    assert.equal(stats.blanks,0);
    assert.ok(stats.revisions > 1);
    assert.notEqual(await preview(),before);
    await widget("colourPicker_cancel").click();
    await widget("settings_theme1").click();
    const config = path.join(home,"TideglassUI/custom/appearance.json");
    // The first save copies the packaged file, with the old colour, a moment before the package rewrites it.
    const saved = () => {
      try { return JSON.parse(fs.readFileSync(config,"utf8")).colors.bg; } catch { return undefined; }
    };
    for (let i=0;i<200 && saved()!=="#24282D";i++) await pause(50);
    await widget("settings_open").waitFor();
    assert.equal(saved(),"#24282D");
  } finally {
    child.kill();
    await page.close();
    await exited;
  }
}
try {
  // Stage a copy in the managed store. A large package exceeds the CLI --package limit.
  const store = path.join(home,".mist-packages");
  fs.mkdirSync(store);
  const hash = createHash("sha256");
  for await (const chunk of fs.createReadStream(archive)) hash.update(chunk);
  const sha256 = hash.digest("hex");
  fs.copyFileSync(archive,path.join(store,sha256+".mpackage"));
  const entry = {name:"TideglassUI",sha256,xml:false,enabled:true,original:null};
  fs.writeFileSync(path.join(store,"manifest.json"),JSON.stringify({version:1,entries:[entry]}));
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  await check(false);
  await check(true);
  console.log("TideglassUI picker drag and theme persistence passed");
} finally {
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
