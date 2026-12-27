// Legacy package paths stay with the profile that owns them. Only the
// connected package manager can change them in the GUI.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  for (const packages of ["packs/Harbour.mpackage","packs/startup.json"]) {
    const page=await browser.newPage({viewport:{width:880,height:710}});
    page.setDefaultTimeout(5000);
    const errors=[];
    page.on("pageerror",e=>errors.push(e));
    await page.addInitScript(packages=>{
      const profile = {name:"Pilot",host:"game.example",port:443,transport:"tls",
        packages,assets:"packs/media",map:"",automation:"",user:"",subsystem:""};
      window.saved=[profile];
      window.connections=[];
      window.calls=[];
      window.__TAURI_INTERNALS__={invoke:async(name,args)=>{
        window.calls.push(name);
        if (name==="profiles") return window.saved;
        if (name==="portable_data") return "/tmp/data";
        if (name==="has_picker") return true;
        if (name==="sessions") return {};
        if (name==="update_profile") return window.saved=[args.new];
        if (name==="connect") window.connections.push(args.profile);
        if (name==="duplicate_profile") {
          window.copied=args.settings;
          return [profile,{...profile,name:args.settings.name,packages:"",assets:""}];
        }
        return [];
      }};
    },packages);
    await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
    await page.waitForSelector("#host:focus");
    await page.click("#options");
    assert.deepEqual(await page.locator("#option-tabs [role=tab]").allTextContents(),
      ["Session","Scripts","Map","Replay"]);
    assert.equal(await page.locator('#packages,#assets,#package-manager,#copy-packages,[id^="pin-"]').count(),0);
    await page.click("#tab-connection");
    await page.fill("#port","444");
    await page.click("#save");
    await page.waitForFunction(()=>window.saved[0].port===444);
    await page.click("#connect");
    await page.waitForFunction(()=>window.connections.length===1);
    for (const p of await page.evaluate(()=>[window.saved[0],window.connections[0]])) {
      assert.equal(p.packages,packages);
      assert.equal(p.assets,"packs/media");
    }
    await page.click("#options");
    await page.check("#skip-legacy");
    await page.click("#connect");
    await page.waitForFunction(()=>window.connections.length===2);
    assert.deepEqual(await page.evaluate(()=>[window.connections[1].packages,window.connections[1].assets]),["",""]);
    assert.equal(await page.evaluate(()=>window.saved[0].packages),packages);
    await page.click("#save");
    await page.waitForFunction(()=>window.saved[0].packages==="");
    assert.equal(await page.evaluate(()=>window.saved[0].assets),"");
    await page.click("#options");
    assert.ok(await page.isHidden("#legacy-startup"));
    await page.click("#tab-connection");
    await page.click("#duplicate");
    await page.fill("#copy-name","Sailor");
    await page.click("#copy-save");
    await page.waitForFunction(()=>!!window.copied);
    assert.equal(await page.evaluate(()=>window.copied.packages),false);
    await page.click("#add");
    await page.fill("#name","New pilot");
    await page.fill("#host","other.example");
    await page.click("#save");
    await page.waitForFunction(()=>window.saved[0].name==="New pilot");
    assert.deepEqual(await page.evaluate(()=>[window.saved[0].packages,window.saved[0].assets]),["",""]);
    assert.ok(!(await page.evaluate(()=>window.calls)).includes("startup_packages"));
    assert.deepEqual(errors,[]);
    await page.close();
  }
  console.log("Launcher preserves legacy package paths and keeps new profiles independent");
} finally {
  await browser.close();
}
