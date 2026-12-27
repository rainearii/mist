// Check the bundled launcher with a simulated Tauri backend. The native
// desktop/update_smoke.py test exercises a signed local feed and real IPC.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  for (const portable of [false, true]) {
    const page = await browser.newPage({viewport:{width:880,height:710}});
    page.setDefaultTimeout(5000);
    await page.addInitScript(enabled => {
      window.actions=[];
      window.view={running:"1", selected:"1", previous:null, configured:false};
      window.__TAURI_INTERNALS__={invoke:async(name,args)=>{
        if (name === "sessions") return {};
        if (name === "requested_profile") return null;
        if (name === "portable_data") return enabled ? "/portable/data" : null;
        if (name === "portable_updates") {
          const {action}=args;
          window.actions.push(action);
          if (action === "enable" || action === "disable") window.view.automatic = action === "enable";
          if (action === "check") return {...window.view,available:"2"};
          if (action === "install") Object.assign(window.view,{selected:"2",previous:"1"});
          if (action === "rollback") Object.assign(window.view,{selected:"1",previous:null});
          return {...window.view};
        }
        return [];
      }};
    }, portable);
    await page.goto(new URL("../desktop/launcher/index.html", import.meta.url).href);
    await page.waitForSelector("#name:focus");
    const panel=page.locator("#updates");
    assert.equal(await panel.isVisible(),portable);
    if (!portable) {
      assert.deepEqual(await page.evaluate(()=>window.actions),[]);
      await page.close();
      continue;
    }
    await page.focus("#refresh");
    await page.keyboard.press("Tab");
    await page.waitForSelector("#updates summary:focus");
    await page.keyboard.press("Enter");
    const check=page.locator("#check-update");
    assert.ok(await check.isDisabled());
    assert.match(await page.locator("#feed").innerText(),/updates\.json/);
    await panel.locator("summary").click();
    await page.evaluate(()=>{window.view.configured=true});
    await panel.locator("summary").click();
    const auto = page.locator("#auto-update");
    await auto.click();
    assert.match(await auto.innerText(), /Disable/);
    await auto.click();
    assert.match(await auto.innerText(), /Enable/);
    await check.click();
    assert.match(await page.locator("#update-message").innerText(),/Release 2 is available/);
    await page.locator("#install-update").click();
    assert.ok(await page.locator("#restart").isVisible());
    assert.match(await page.locator("#selection").innerText(),/Running release 1.*Selected release 2/);
    await page.locator("#rollback").click();
    await page.keyboard.press("Enter");
    assert.equal((await page.evaluate(()=>window.actions)).includes("rollback"),false);
    await page.locator("#rollback").click();
    await page.locator("#restore").click();
    assert.ok(!await page.locator("#restart").isVisible());
    assert.ok(!await page.locator("#rollback").isVisible());
    assert.match(await page.locator("#update-message").innerText(),/Restored release 1/);
    await page.close();
  }
  console.log("Portable-only updates, keyboard order, manual check, restart notice and confirmed rollback passed");
} finally {
  await browser.close();
}
