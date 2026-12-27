// Real MUSHclient world plus synthetic secret-bearing and invalid input.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { chromium } from "playwright-core";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  const page = await browser.newPage({viewport:{width:880,height:710}});
  page.setDefaultTimeout(10000);
  await page.addInitScript(() => {
    const profiles = [{name:"Mist Import QA",host:"original.example",port:22,transport:"ssh",
      identity:"old-key",user:"old-user",packages:"old-package"}];
    window.calls = [];
    window.__TAURI_INTERNALS__ = {invoke:async (method,args) => {
      if (args) window.calls.push({method,args});
      if (method==="profiles") return profiles;
      if (method==="encodings") return [];
      if (method==="sessions") return {};
      if (method==="import_preset") {
        if (profiles.some(p => p.name===args.name)) throw "Already exists";
        return [...profiles,{name:args.name,...args.preset}];
      }
      return null;
    }};
  });
  await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
  await page.waitForSelector("#host:focus");
  const open = async () => {
    await page.click("#more-games summary");
    await page.click("#world-import");
  };
  const load = buffer => page.setInputFiles("#world-file",
    {name:"world.MCL",mimeType:"application/xml",buffer:Buffer.from(buffer)});
  const draft = () => page.evaluate(() => ["name","host","port","mode"].map(k=>document.getElementById("world-"+k).value));
  await open();
  await load(gunzipSync(readFileSync(new URL("./fixtures/QATest.mcl.gz",import.meta.url))));
  await page.waitForSelector("#world-review");
  assert.deepEqual(await draft(),["Mist Import QA 2","127.0.0.1","1",""]);
  await page.click("#world-cancel");
  assert.equal(await page.inputValue("#host"),"original.example");
  await open();
  assert.equal(await page.isVisible("#world-review"),false);
  if (process.env.MIST_TEST_WORLD) {
    await load(readFileSync(process.env.MIST_TEST_WORLD));
    await page.waitForSelector("#world-review");
    await page.click("#world-cancel");
    await open();
  }
  const world = '<muclient><world name="mist import qa" site="game.example" port="4000" player="PRIVATE" password="PRIVATE" proxy_password="PRIVATE" /><plugin name="PRIVATE"/><script>PRIVATE</script></muclient>';
  for (const bad of [world.replace("4000","65536"),world.replace("game.example","PRIVATE@game.example"),
      world.replace("</muclient>","<world/></muclient>"),"<!DOCTYPE muclient SYSTEM 'PRIVATE'>"+world,
      Buffer.alloc(2097153),"<muclient>"]) {
    await load(bad);
    await page.waitForSelector("#world-error");
    assert.ok(await page.isDisabled("#world-save"));
  }
  await load(world);
  await page.waitForSelector("#world-review");
  assert.deepEqual(await draft(),["mist import qa 2","game.example","4000",""]);
  assert.ok(!(await page.textContent("body")).includes("PRIVATE"));
  assert.ok(await page.evaluate(()=>!window.calls.some(call=>call.method==="import_preset")));
  await page.fill("#world-name","Mist Import QA");
  await page.selectOption("#world-mode","tls");
  await page.click("#world-save");
  await page.waitForSelector("#world-error");
  assert.equal(await page.textContent("#world-error"),"Already exists");
  await page.fill("#world-name","New world");
  await page.fill("#world-port","4023");
  await page.click("#world-save");
  await page.waitForSelector("#host:focus");
  assert.equal(await page.inputValue("#identity"),"");
  assert.equal(await page.inputValue("#host"),"game.example");
  const calls = await page.evaluate(()=>window.calls);
  assert.ok(!JSON.stringify(calls).includes("PRIVATE"));
  assert.ok(!calls.some(c=>["connect","update_profile"].includes(c.method)));
  assert.deepEqual(calls.filter(c=>c.method==="import_preset").at(-1).args,
    {name:"New world",user:"",preset:{version:1,host:"game.example",port:4023,transport:"tls"}});
  console.log("MUSHclient world import passed");
} finally {
  await browser.close();
}
