import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({ executablePath:process.env.CHROMIUM });
try {
  const page = await browser.newPage({ viewport:{width:460,height:680} });
  page.setDefaultTimeout(5000);
  page.on("pageerror", error => { throw error; });
  await page.addInitScript(() => {
    window.__TAURI_INTERNALS__ = {invoke:async (name,args) => {
      if (name === "profiles") return [{name:"Alice",host:"example.test",port:443,transport:"tls"}];
      if (name === "sessions") return {};
      if (name === "portable_data" || name === "requested_profile") return null;
      if (name === "transcripts" || name === "transcript_page") {
        if (args.profile !== "Alice") throw Error("Incorrect profile");
        if (name === "transcripts") return [
          {file:"session-200-0.html",bytes:456789,modified:1700000000},
          {file:"session-100-0.txt",bytes:10,modified:1600000000},
        ];
        if (args.file.endsWith(".txt")) return {text:"Older text",start:0,end:10,size:10};
        if (window.slow) await new Promise(resolve => {window.release = resolve;});
        if (args.before === 300000) return {text:"Earlier page",start:0,end:300000,size:456789};
        return {text:"<a href='javascript:alert(1)'>[Sea🌊]</a> [Sea🌊]",start:300000,end:456789,size:456789};
      }
      return [];
    }};
  });
  await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
  await page.click("#profiles-toggle");
  await page.click("#more-games summary");
  await page.click("#logs-open");
  await page.waitForFunction(()=>document.querySelector("#logs-preview").textContent.includes("<a href"));
  assert.equal(await page.locator("#logs-preview a").count(),0);
  assert.equal(await page.locator("#logs-list option").count(),2);
  await page.fill("#logs-query","[sea🌊]");
  assert.equal(await page.textContent("#logs-count"),"1/2");
  await page.press("#logs-query","Enter");
  assert.equal(await page.textContent("#logs-count"),"2/2");
  assert.equal(await page.textContent("#logs-preview mark"),"[Sea🌊]");
  await page.click("#logs-prev");
  assert.equal(await page.textContent("#logs-preview"),"Earlier page");
  await page.click("#logs-next");
  assert.equal(await page.textContent("#logs-count"),"1/2");
  await page.evaluate(()=>window.slow=true);
  await page.click("#logs-refresh");
  await page.waitForFunction(()=>!!window.release);
  await page.fill("#logs-filter",".txt");
  await page.evaluate(()=>window.release());
  assert.equal(await page.textContent("#logs-preview"),"Older text");
  assert.equal(await page.locator("#logs-list option").count(),1);
  // Mist's own menu copies selected text. The browser's shows nothing in the app.
  const choose = selector => page.evaluate(selector => {
    const node = document.querySelector(selector);
    getSelection().selectAllChildren(node);
    const box = node.getBoundingClientRect();
    return [box.left+20, box.top+18];
  }, selector);
  await page.evaluate(()=>{
    window.copied=[];
    window.refuse=false;
    navigator.clipboard.writeText=async text=>{ if(window.refuse) throw Error("denied"); window.copied.push(text); };
    document.execCommand=name=>window.copied.push(name+": "+getSelection());
  });
  const copy = page.locator("#copy-menu button");
  await page.mouse.click(...await choose("#logs-preview"),{button:"right"});
  await copy.click(); // Fails if the dialog covers the menu.
  assert.ok(await copy.isHidden());
  await page.evaluate(()=>window.refuse=true);
  await page.mouse.click(...await choose("#logs-preview"),{button:"right"});
  await copy.press("Enter");
  await page.waitForFunction(()=>window.copied.length===2);
  assert.deepEqual(await page.evaluate(()=>window.copied),["Older text","copy: Older text"]);
  await page.mouse.click(...await choose("#logs-preview"),{button:"right"});
  await copy.press("Escape");
  assert.ok(await copy.isHidden());
  assert.ok(await page.locator("#logs-dialog").isVisible(),"Escape closed the dialog too");
  await page.mouse.click(...await choose("#logs-preview"),{button:"right"});
  await page.click("#logs-title");
  assert.ok(await copy.isHidden());
  await page.evaluate(()=>getSelection().removeAllRanges());
  await page.click("#logs-title",{button:"right"});
  assert.ok(await copy.isHidden());
  await page.click("#logs-close");
  await page.waitForFunction(()=>!document.querySelector("#logs-preview").textContent);
  assert.equal(await page.inputValue("#logs-query"),"");
  console.log("Transcript filtering, paging, inert markup, search and stale responses passed");
} finally {
  await browser.close();
}
