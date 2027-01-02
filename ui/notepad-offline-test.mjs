// Notes need no game: they are read and saved while it is disconnected.
import assert from "node:assert/strict";
import fs from "node:fs";
import { start, status, words } from "./notepad-kit.mjs";

const kit = await start();
try {
  const page = await kit.visit(() => {
    // The pause before another try, without the wait.
    const real = setTimeout;
    window.setTimeout = (run,ms,...rest) => real(run,ms === 10_000 ? 300 : ms,...rest);
  });
  const saved = (name = "notes.txt") => fs.existsSync(kit.file(name)) ? fs.readFileSync(kit.file(name),"utf8") : "";
  await page.keyboard.press("Alt+n");
  await page.waitForSelector("#notepad-note:focus:not([aria-readonly=true])");
  await page.keyboard.type("Online");
  await kit.until(() => saved() === "Online","the first save");

  kit.socket.destroy();
  await page.waitForFunction(() => /disconnected/i.test(document.querySelector("#status").textContent));
  await page.focus("#notepad-note");
  await page.keyboard.press("Control+End");
  await page.keyboard.type(", and not");
  await kit.until(() => saved() === "Online, and not","a save without the game");
  await page.click("#notepad-new");
  await page.waitForSelector("#notepad-tabs input:focus");
  await page.keyboard.type("Shop");
  await page.keyboard.press("Enter");
  await page.waitForSelector("#notepad-note:focus");
  await page.keyboard.type("Sells rope");
  await kit.until(() => fs.existsSync(kit.file("notes")) && fs.readdirSync(kit.file("notes")).some(name => saved("notes/"+name) === "Sells rope"),"a new note without the game");
  await page.click("#notepad-tabs [role=tab]:first-child");
  await kit.until(async () => await words(page) === "Online, and not","the first note again");

  // When no answer comes, the notepad tries again by itself.
  let lost = 0;
  await page.route("**/notepad",route => {
    if (route.request().postDataJSON().do !== "save" || lost > 1) return route.continue();
    lost++;
    return route.fulfill({status:408});
  });
  await page.focus("#notepad-note");
  await page.keyboard.press("Control+End");
  await page.keyboard.type("!");
  await kit.until(() => lost === 1,"a lost save");
  await status(page,"Trying again");
  await kit.until(() => saved() === "Online, and not!","the save after two lost ones");
  await status(page,"Saved");

  // A refusal comes again each time, so it is shown and left.
  let refused = 0;
  await page.unroute("**/notepad");
  await page.route("**/notepad",route => {
    if (route.request().postDataJSON().do !== "save") return route.continue();
    refused++;
    return route.fulfill({status:409,json:"No."});
  });
  await page.keyboard.type("?");
  await status(page,"No.");
  await page.waitForTimeout(900);
  assert.equal(refused,1);
  assert.deepEqual(kit.errors,[]);
  console.log("notes without the game OK");
} finally {
  await kit.end();
}
