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
      window.oldActions=[];
      window.restarts=[];
      window.tabs=0;
      window.old={automatic:true, count:57, bytes:5324*1024*1024};
      window.inUse=0;
      window.view={running:"1", selected:"1", previous:null, configured:false};
      window.__TAURI_INTERNALS__={invoke:async(name,args)=>{
        if (name === "sessions") return {};
        if (name === "requested_profile") return null;
        if (name === "portable_data") return enabled ? "/portable/data" : null;
        if (name === "old_versions") {
          const {action}=args;
          window.oldActions.push(action);
          if (action === "enable" || action === "disable") window.old.automatic = action === "enable";
          if (action === "remove") {
            if (window.refuse) throw window.refuse;
            Object.assign(window.old,{count:window.inUse,bytes:window.inUse*90*1024*1024});
          }
          return {...window.old};
        }
        if (name === "restart") {
          window.restarts.push(args.close);
          return args.close ? [0,0] : [window.tabs,window.unsaved ?? 0];
        }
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
    // The clean-up can add a release to go back to, so the state is read again after it.
    if (portable) await page.waitForFunction(()=>window.actions.length === 2);
    assert.equal(await panel.isVisible(),portable);
    if (!portable) {
      assert.deepEqual(await page.evaluate(()=>[window.actions,window.oldActions]),[[],[]]);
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
    // One button installs and restarts. Open games are closed only after a second answer.
    const now=page.locator("#restart-now");
    assert.equal(await now.innerText(),"Apply update and restart now");
    await page.evaluate(()=>{window.tabs=2});
    await now.click();
    await page.waitForSelector("#cancel-restart:focus");
    assert.equal(await page.locator("#restart-games").innerText(),"2 games are open in tabs. Restarting closes them.");
    assert.equal((await page.evaluate(()=>window.actions)).at(-1),"install");
    await page.keyboard.press("Enter");
    await page.waitForSelector("#restart-now:focus");
    assert.equal(await now.innerText(),"Restart now");
    assert.deepEqual(await page.evaluate(()=>window.restarts),[false]);
    const installs=await page.evaluate(()=>window.actions.length);
    await now.click();
    await page.locator("#close-restart").click();
    await page.waitForFunction(()=>window.restarts.length === 3);
    // Words in Files that are not saved go with their game.
    await page.evaluate(()=>{window.unsaved=1});
    await now.click();
    await page.waitForSelector("#cancel-restart:focus");
    assert.match(await page.locator("#restart-games").innerText(),/2 games .*Changes in Files are not saved in 1 of them\.$/);
    await page.keyboard.press("Enter");
    await page.evaluate(()=>{window.restarts.pop()});
    assert.deepEqual(await page.evaluate(()=>window.restarts),[false,false,true]);
    assert.equal(await page.evaluate(()=>window.actions.length),installs,"a restart installs nothing again");
    await page.evaluate(()=>{window.tabs=0});
    await now.click();
    await page.waitForFunction(()=>window.restarts.length === 4);
    assert.ok(await page.locator("#confirm-restart").isHidden());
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
    assert.ok(!await now.isVisible());
    assert.match(await page.locator("#update-message").innerText(),/Restored release 1/);

    // Old versions: asked to clean up once per start, then only read until the player chooses.
    const seen = () => page.evaluate(()=>window.oldActions);
    assert.equal((await seen())[0],"start");
    assert.ok((await seen()).slice(1).every(action => action === "status"), String(await seen()));
    const size=page.locator("#old-size");
    const button=page.locator("#remove-old");
    const keep=page.locator("#auto-remove");
    const message=page.locator("#update-message");
    // Reading the size again keeps the answer to what the player did before.
    assert.match(await message.innerText(),/Restored release 1/);
    assert.equal(await size.innerText(),"57 old versions use 5.2 GB.");
    assert.ok(await keep.isChecked());
    await keep.focus();
    await page.keyboard.press("Space");
    await page.waitForFunction(()=>window.oldActions.at(-1) === "disable");
    await page.waitForSelector("#auto-remove:focus");
    assert.ok(!await keep.isChecked());
    await page.keyboard.press("Space");
    await page.waitForFunction(()=>window.oldActions.at(-1) === "enable");
    await page.waitForSelector("#auto-remove:focus");
    assert.ok(await keep.isChecked());
    await page.evaluate(()=>{window.refuse="An update is running."});
    await button.click();
    await page.waitForSelector("#update-message.error");
    assert.equal(await message.innerText(),"An update is running.");
    await page.evaluate(()=>{window.refuse=null;window.inUse=1});
    await button.click();
    await page.waitForSelector("#remove-old:focus");
    assert.equal(await message.innerText(),"Freed 5.1 GB. The rest is still in use. Close all games and try again.");
    assert.equal(await size.innerText(),"1 old version uses 90 MB.");
    await page.evaluate(()=>{window.inUse=0});
    await button.click();
    await page.waitForSelector("#auto-remove:focus");
    assert.equal(await message.innerText(),"Freed 90 MB.");
    assert.ok(!await button.isVisible());
    assert.equal(await size.innerText(),"");
    await page.close();
  }
  console.log("Old versions, portable-only updates, keyboard order, manual check, restart notice and confirmed rollback passed");
} finally {
  await browser.close();
}
