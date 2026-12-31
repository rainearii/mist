// The switch for screen reader mode in the connection manager.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  const page = await browser.newPage({viewport:{width:880,height:710}});
  page.setDefaultTimeout(8000);
  const problems = [];
  page.on("pageerror", error => problems.push(String(error)));
  await page.addInitScript(() => {
    window.on = false;
    window.__TAURI_INTERNALS__ = {invoke: async (name,args) => {
      if (name === "reader") {
        const on = window.on;
        if (window.slow) await new Promise(done => { window.answer = done; });
        return on;
      }
      if (name === "set_reader") {
        if (window.refuse) throw "Disk full.";
        if (window.slow) await new Promise(done => { window.saved = done; });
        window.on = args.on;
        return null;
      }
      if (name === "saved_login") return {supported:false,name:null};
      if (name === "sessions") return {};
      if (name === "profiles" || name === "encodings") return [];
      return null;
    }};
  });
  await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
  const box = page.getByRole("checkbox",{name:"Screen reader mode",exact:true});
  assert.equal(await box.isChecked(),false);
  await box.focus();
  await page.keyboard.press("Space");
  await page.waitForFunction(() => window.on);
  // A game turns it off, and the player comes back.
  await page.evaluate(() => { window.on = false; window.dispatchEvent(new Event("focus")); });
  await page.waitForFunction(() => !document.getElementById("screen-reader").checked);
  // A choice that is not saved is not shown as made.
  await page.evaluate(() => { window.refuse = true; });
  await box.click();
  await page.locator("#status",{hasText:"Disk full."}).waitFor();
  assert.equal(await box.isChecked(),false);
  // A check that read the old choice while the new one was being saved does not undo it.
  await page.evaluate(() => { window.refuse = false; window.slow = true; });
  await box.click();
  await page.evaluate(async () => {
    window.dispatchEvent(new Event("focus"));
    window.saved();
    await new Promise(done => setTimeout(done, 50));
    window.answer();
    await new Promise(done => setTimeout(done, 50));
  });
  assert.equal(await box.isChecked(),true);
  // It is above Safe start, in the smallest window too.
  for (const width of [880,640,420,320]) {
    await page.setViewportSize({width,height:710});
    if (process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/reader-${width}.png`});
    const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    assert.ok(wide <= 0, `${width}: ${wide}`);
    const [reader,safe] = [await box.boundingBox(), await page.getByLabel("Safe start").boundingBox()];
    assert.ok(reader.x === safe.x && reader.y + reader.height <= safe.y, `${width}: ${JSON.stringify([reader,safe])}`);
  }
  // Tab never stops outside the page, in both directions.
  await page.evaluate(() => { window.slow = false; });
  await page.setViewportSize({width:880,height:710});
  const at = () => page.evaluate(() => document.hasFocus() && document.activeElement.id);
  await page.locator("#connect").focus();
  await page.keyboard.press("Tab");
  assert.equal(await at(),"my-games");
  await page.keyboard.press("Shift+Tab");
  assert.equal(await at(),"connect");
  for (const key of ["Tab","Shift+Tab"]) for (let i = 0; i < 40; i++) {
    await page.keyboard.press(key);
    assert.ok(await page.evaluate(() => document.hasFocus() && document.activeElement !== document.body),`${key} ${i+1}`);
  }
  // In a dialog it stays in the dialog, and still reaches a long text after the last button.
  await page.evaluate(() => {
    const dialog = document.createElement("dialog");
    dialog.innerHTML = '<button id="one">One</button><button id="two">Two</button><div id="long"><p>Text</p></div>';
    Object.assign(dialog.querySelector("#long").style,{height:"40px",overflow:"auto"});
    dialog.querySelector("p").style.height = "400px";
    document.body.append(dialog);
    dialog.showModal();
    document.getElementById("two").focus();
  });
  await page.keyboard.press("Tab");
  assert.equal(await at(),"long");
  await page.evaluate(() => { document.getElementById("long").remove(); document.getElementById("two").focus(); });
  await page.keyboard.press("Tab");
  assert.equal(await at(),"one");
  await page.keyboard.press("Shift+Tab");
  assert.equal(await at(),"two");
  assert.deepEqual(problems,[]);
  console.log("Launcher screen reader switch passed");
} finally {
  await browser.close();
}
