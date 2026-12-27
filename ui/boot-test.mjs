// Exercise the shipped page without a client or a real bearer.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import path from "node:path";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  const page = await browser.newPage();
  const origin = "http://127.0.0.1:43210";
  let blocked = false;
  await page.route("**/*", route => {
    const {pathname} = new URL(route.request().url());
    if (pathname === "/app.js") blocked = true;
    if (!["/", "/boot.js"].includes(pathname)) return route.abort();
    return route.fulfill({path:path.join(import.meta.dirname,"dist",pathname === "/" ? "index.html" : "boot.js")});
  });
  await page.goto(origin + "/#fake-bearer");
  assert.ok(blocked);
  assert.equal(page.url(),origin + "/");
  assert.equal(await page.evaluate(()=>Object.keys(window).includes("mistBoot")),false);
  await page.evaluate(()=>history.replaceState({packages:true},"","/#fake-reload"));
  await page.reload();
  assert.equal(page.url(),origin + "/");
  assert.equal(await page.evaluate(()=>history.state),null);
  assert.equal(await page.evaluate(()=>window.mistBoot.packages),true);
  console.log("The fragment clears on launch and reload even when app.js fails");
} finally {
  await browser.close();
}
