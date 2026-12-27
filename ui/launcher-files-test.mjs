// Test the actual launcher form with a mocked native dialog. GTK is
// exercised separately by desktop/picker_smoke.py.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  for (const enabled of [false, true]) {
    const page = await browser.newPage({viewport:{width:420,height:540}});
    page.setDefaultTimeout(5000);
    await page.addInitScript(enabled => {
      window.picks = [];
      window.__TAURI_INTERNALS__ = {invoke: async (name,args) => {
        if (name === "has_picker") return enabled;
        if (name === "portable_data" || name === "requested_profile") return null;
        if (name === "sessions") return {};
        if (name === "profiles") return window.saved ?? [];
        if (name === "profile_opened") return true;
        if (name === "saved_login") return {supported:false,name:null};
        if (name === "pick_path") {
          window.picks.push(args.field);
          if (window.response === "error") throw "Choose a new recording filename.";
          return window.response;
        }
        if (name === "inspect_map") {
          window.mapRequest=args;
          if(args.query==="bad") throw "Invalid map";
          return {format:"xml",rooms:31,areas:2,player:15,matches:1,
            rows:[{id:17,name:"<b>Pier</b>",area:"Wharf",coordinates:[1,2,3]}]};
        }
        if (name === "recent_snapshots") return ["C:\\profile\\before.json"];
        if (name === "review_snapshot") {
          if (args.input === "bad") throw "Expected a saveProfile JSON snapshot.";
          if (args.input === "unknown") return {selection:{path:args.input,revision:"b".repeat(64)},
            settings:1,aliases:3,triggers:1,keys:1,buttons:1,timers:1,scripts:1,stopwatches:1};
          if (args.detail) (window.detailRequests ??= []).push(args.detail);
          return {selection:{path:args.input,revision:"a".repeat(64)},
            baseline_revision:args.detail==="timers" ? "changed" : "usual",
            changes:{aliases:{added:1,removed:1,edited:2,reordered:true,
              ...(args.detail==="aliases" ? {truncated:true,entries:[
                {kind:"Edited",name:"<b>Dock</b>",usual:3,snapshot:2,fields:["disabled","Lua source"]},
                {kind:"Added",name:"",usual:null,snapshot:1}
              ]} : {})},
              triggers:{added:1,removed:0,edited:0,reordered:false},
              timers:{added:0,removed:1,edited:0,reordered:false}},
            changed:["aliases","triggers","timers"],current:{aliases:3,triggers:2,timers:1},settings:2,aliases:3,triggers:3,keys:0,buttons:4,timers:0,scripts:0,stopwatches:0};
        }
        if (name === "connect") window.connection = args;
        return [];
      }};
    },enabled);
    await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
    await page.waitForSelector("#name:focus");
    assert.match(await page.textContent("#empty"),/No saved games yet/);
    assert.ok(await page.isHidden("#option-tabs"));
    assert.equal(await page.locator("#panel-packages").count(),0);
    assert.match(await page.innerText("#information"), /Getting started/);
    // Maps, scripts and replays are for a game that was opened before.
    await page.evaluate(()=>{window.saved=[{name:"Old",host:"game.example",port:443,transport:"tls"}]});
    if (await page.isHidden("#refresh")) await page.click("#profiles-toggle");
    await page.click("#refresh");
    await page.waitForFunction(()=>document.querySelector("#name").value==="Old");
    if (await page.isHidden("#option-tabs")) await page.click("#options");
    await page.locator("#tab-map").click();
    assert.equal(await page.locator("#files .file-choice button").count(),enabled ? 8 : 0);
    assert.equal(await page.locator("#preset-browse").evaluate(e=>!e.hidden),enabled);
    assert.ok(await page.isHidden("#map-preview"));
    await page.fill("#map","/tmp/harbour.xml");
    await page.fill("#room","15");
    await page.click("#map-preview");
    await page.waitForSelector("#map-pick:enabled");
    assert.match(await page.innerText("#map-summary"),/31 rooms.*Saved room #15/);
    assert.equal(await page.locator("#map-results b").count(),0);
    assert.match(await page.locator("#map-results option").textContent(),/<b>Pier<\/b>/);
    await page.fill("#map-query","bad");
    assert.ok(await page.isDisabled("#map-pick"));
    await page.press("#map-query","Enter");
    await page.waitForFunction(()=>document.querySelector("#map-summary").textContent==="Invalid map");
    await page.fill("#map-query","Wharf");
    await page.press("#map-query","Enter");
    await page.click("#map-pick");
    assert.equal(await page.inputValue("#room"),"17");
    assert.deepEqual(await page.evaluate(()=>window.mapRequest),{input:"/tmp/harbour.xml",profile:"Old",query:"Wharf"});
    await page.click("#map-preview");
    await page.click("#map-cancel");
    assert.equal(await page.inputValue("#room"),"17");
    await page.click("#map-preview");
    await page.click("#map-location");
    assert.equal(await page.inputValue("#room"),"");
    await page.fill("#map","");
    assert.ok(await page.isHidden("#map-preview"));
    if (enabled) {
      const fields = ["history","map","automation","record","replay","snapshot","script"];
      const targets = {history:"session",map:"map",
        automation:"scripts",record:"replay",replay:"replay",snapshot:"scripts",script:"scripts"};
      for (const field of fields) {
        await page.click("#tab-"+targets[field]);
        if (["script","snapshot","record"].includes(field)) await page.click("#"+field+"-panel > summary");
        const path = "/tmp/" + field + " file";
        await page.evaluate(value => {window.response=value},path);
        await page.locator("#choose-"+field).click();
        assert.equal(await page.locator("#"+field).inputValue(),path);
      }
      assert.deepEqual(await page.evaluate(()=>window.picks),fields);
      await page.fill("#script","");
      assert.equal(await page.evaluate(()=>window.connection),undefined);
      await page.evaluate(()=>{window.response=null});
      await page.click("#tab-replay");
      await page.locator("#choose-replay").click();
      assert.equal(await page.locator("#replay").inputValue(),"/tmp/replay file");
      await page.evaluate(()=>{window.response="error"});
      await page.locator("#choose-record").click();
      assert.equal(await page.locator("#record").inputValue(),"/tmp/record file");
      assert.match(await page.locator("#status").innerText(),/new recording/);
      await page.click("#tab-connection");
      await page.locator("#name").fill("Harbour");
      if (await page.isHidden("#option-tabs")) await page.click("#options");
      await page.click("#tab-replay");
      await page.locator("#play-replay").click();
      const args = await page.evaluate(()=>window.connection);
      assert.equal(args.record,null);
      assert.equal(args.replay,"/tmp/replay file");
      assert.ok(!("replay" in args.profile) && !("record" in args.profile));
      assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth <= innerWidth));
    }
    await page.click("#tab-connection");
    await page.locator("#name").fill("Harbour");
    await page.locator("#host").fill("game.example");
    if (await page.isHidden("#option-tabs")) await page.click("#options");
    await page.click("#tab-scripts");
    if (!enabled) await page.click("#snapshot-panel > summary");
    await page.locator("#automation").fill("/tmp/normal.json");
    await page.locator("#snapshot").fill("bad");
    await page.locator("#review-snapshot").click();
    assert.match(await page.locator("#status").innerText(), /saveProfile/);
    await page.click("#recent-snapshots");
    await page.selectOption("#snapshot-list",{label:"before.json"});
    assert.equal(await page.inputValue("#snapshot"),"C:\\profile\\before.json");
    assert.ok(!await page.isVisible("#snapshot-dialog"));
    const file = "/tmp/<b>snapshot</b>.json";
    await page.locator("#snapshot").fill(file);
    await page.evaluate(()=>{window.connection=null});
    await page.locator("#snapshot").press("Enter");
    await page.waitForSelector("#snapshot-dialog[open]");
    assert.equal(await page.locator("#snapshot-source").textContent(),file);
    assert.equal(await page.locator("#snapshot-source b").count(),0);
    assert.match(await page.locator("#snapshot-summary").innerText(),/3 aliases/);
    assert.match(await page.locator("#snapshot-destination").innerText(),/game.example/);
    await page.keyboard.press("Escape");
    await page.waitForSelector("#snapshot-dialog",{state:"hidden"});
    assert.equal(await page.evaluate(()=>window.connection), null);
    await page.locator("#review-snapshot").click();
    await page.locator("#restore-snapshot").click();
    await page.waitForFunction(()=>window.connection?.snapshot);
    const restored = await page.evaluate(()=>window.connection);
    assert.deepEqual(restored.snapshot,{path:file,revision:"a".repeat(64)});
    assert.ok(!("snapshot" in restored.profile));
    assert.equal(restored.profile.automation,"/tmp/normal.json");
    assert.equal(await page.locator("#snapshot").inputValue(),"");
    await page.locator("#snapshot").fill(file);
    await page.locator("#review-snapshot").click();
    assert.equal(await page.locator("#snapshot-parts input:checked").count(),8);
    assert.match(await page.innerText("#snapshot-summary"),/ · 0 keys · 4 buttons · /);
    await page.click("#snapshot-changed");
    assert.deepEqual(await page.locator("#snapshot-parts input:checked").evaluateAll(xs=>xs.map(x=>x.value)),["triggers","aliases","timers"]);
    assert.match(await page.innerText("#snapshot-parts"),/Aliases \(changed\)/);
    assert.match(await page.innerText("#snapshot-parts"),/1 added · 1 removed · 2 edited · order changed/);
    assert.match(await page.innerText("#snapshot-effect"),/2 added · 2 edited · 2 omitted · order changed/);
    assert.ok(await page.isVisible("#snapshot-effect.warning"));
    assert.deepEqual(await page.evaluate(()=>window.detailRequests ?? []),[]);
    await page.getByText("Review aliases by name").click();
    const details = page.getByRole("list",{name:"Changes to aliases"});
    assert.match(await details.innerText(),/Edited · #3 → #2 · <b>Dock<.b> · disabled, Lua source/);
    assert.equal(await details.locator("b").count(),0);
    assert.match(await details.innerText(),/Added · — → #1 · \(unnamed\)/);
    assert.match(await page.innerText("#snapshot-parts"),/first 100 changes/);
    await page.getByText("Review aliases by name").click();
    await page.waitForFunction(()=>!document.querySelector("#snapshot-parts ul"));
    await page.getByText("Review timers by name").click();
    await page.getByText("Files changed.",{exact:false}).waitFor();
    assert.deepEqual(await page.evaluate(()=>window.detailRequests),["aliases","timers"]);
    assert.equal(await page.locator("#snapshot-parts input:checked").count(),3);
    assert.ok(await page.isDisabled("#restore-snapshot"));
    await page.click("#snapshot-all");
    assert.ok(await page.isDisabled("#restore-snapshot"));
    await page.keyboard.press("Escape");
    await page.waitForSelector("#snapshot-dialog",{state:"hidden"});
    await page.click("#review-snapshot");
    await page.click("#snapshot-additions");
    assert.deepEqual(await page.locator("#snapshot-parts input:checked").evaluateAll(xs=>xs.map(x=>x.value)),["triggers"]);
    assert.match(await page.innerText("#snapshot-effect"),/1 added · 0 edited · 0 omitted/);
    assert.ok(await page.isHidden("#snapshot-effect.warning"));
    await page.click("#snapshot-none");
    assert.ok(await page.isDisabled("#restore-snapshot"));
    await page.check('#snapshot-parts input[value="timers"]');
    assert.match(await page.innerText("#snapshot-effect"),/empty/);
    await page.check('#snapshot-parts input[value="aliases"]');
    await page.click("#restore-snapshot");
    await page.waitForFunction(()=>window.connection.snapshot.scope);
    assert.deepEqual(await page.evaluate(()=>window.connection.snapshot.scope),["aliases","timers"]);
    await page.locator("#snapshot").fill("unknown");
    await page.click("#review-snapshot");
    assert.ok(await page.isDisabled("#snapshot-additions"));
    assert.ok(await page.isDisabled("#snapshot-changed"));
    assert.match(await page.innerText("#snapshot-effect.warning"),/Cannot verify/);
    await page.click("#snapshot-none");
    await page.check('#snapshot-parts input[value="settings"]');
    assert.ok(await page.isHidden("#snapshot-effect.warning"));
    await page.keyboard.press("Escape");
    await page.waitForSelector("#snapshot-dialog",{state:"hidden"});
    await page.locator("#snapshot").fill(file);
    await page.locator("#connect").click();
    await page.waitForFunction(()=>window.connection.snapshot === undefined);
    assert.equal(await page.evaluate(()=>window.connection.profile.automation),"/tmp/normal.json");
    await page.close();
  }
  console.log("Launcher file choices, manual fallback, cancellation, validation and snapshot/replay isolation passed");
} finally {
  await browser.close();
}
