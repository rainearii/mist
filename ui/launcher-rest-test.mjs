// At rest the connection manager and the tab strip ask the host nothing. A call of the host brings one question.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  const context = await browser.newContext();
  await context.addInitScript(() => {
    window.asked = [];
    window.__TAURI_INTERNALS__ = {invoke:async (name,args) => {
      asked.push(name);
      if (name === "theme") return "dark";
      if (name === "profile_tabs") return {active:"a",tabs:[{id:"a",name:"Alpha"}],windows:[]};
      if (name === "profiles" || name === "encodings") return [];
      return name === "sessions" ? {} : null;
    }};
  });
  const rest = async (name,calls) => {
    const page = await context.newPage();
    await page.goto(new URL("../desktop/launcher/" + name + ".html",import.meta.url).href);
    await page.waitForTimeout(800);
    assert.ok(await page.evaluate(() => asked.splice(0).length),"it asks when it opens");
    await page.waitForTimeout(2500);
    assert.deepEqual(await page.evaluate(() => asked.splice(0)),[],name + " asks nothing at rest");
    for (const [event,questions] of calls) {
      await page.evaluate(event => window.dispatchEvent(new Event(event)),event);
      await page.waitForTimeout(200);
      assert.deepEqual(await page.evaluate(() => asked.splice(0)),questions,event);
    }
  };
  await Promise.all([
    rest("index",[["mist-theme",["theme"]],["mist-sessions",["sessions","requested_profile"]]]),
    rest("tabs",[["mist-theme",["theme"]],["mist-refresh",["profile_tabs"]]])
  ]);
} finally { await browser.close(); }
