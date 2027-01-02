// The icon toolbar follows the menus, and can replace the menu bar.
// IRC defaults only show when the client was started with --irc.
// Build the Rust binary first. Set CHROMIUM to a local executable.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

async function until(predicate) {
  for (let i = 0; i < 200; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for loopback client");
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mist-toolbar-"));
const server = net.createServer(peer => peer.resume());
let child;
async function start(...more) {
  let diagnostics = "";
  const peer = once(server, "connection");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, ...more],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => diagnostics += bytes);
  await until(() => /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  await peer;
  const page = await browser.newPage({ viewport: { width: 1280, height: 760 } });
  page.setDefaultTimeout(5000);
  page.on("pageerror", error => { throw error; });
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  return page;
}
async function stop(page) {
  await page.close();
  const gone = once(child, "exit");
  child.kill();
  await gone;
}
try {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  let page = await start();
  const button = name => page.locator(`#toolbar button[data-for="${name}"]`);
  const shown = id => page.locator(id).isVisible();

  assert.ok(await shown("#toolbar") && await shown("#menubar"));
  assert.ok(await button("reconnect").isDisabled());
  assert.ok(await button("quit").isEnabled());
  assert.equal(await button("show-map").getAttribute("title"), "Map (Alt+M)");

  // The toolbar's Map does the same as the menu bar's, so only one shows. Find is in the menu bar only.
  const doubles = async () => [await shown("#toggle"), await shown("#find-open"), await shown('#toolbar [data-for="show-map"]'), await page.locator('#toolbar [data-for*="find"]').count() > 0];
  assert.deepEqual(await doubles(), [false, true, true, false]);
  await button("show-map").click();
  assert.ok(await shown("#side"));
  await button("show-map").click();
  assert.ok(!await shown("#side"));
  for (const open of [() => page.click("#find-open"), async () => {
    await page.click("#window-menu summary");
    await page.click("#menu-find");
  }]) {
    await open();
    assert.equal(await page.evaluate(() => document.activeElement.id), "find-input");
    assert.ok(await shown("#find-panel"));
    await page.keyboard.press("Escape");
    assert.ok(!await shown("#find-panel"));
  }
  for (const [width, height] of [[700, 760], [1280, 480]]) {
    await page.setViewportSize({ width, height });
    assert.deepEqual(await doubles(), [true, true, false, false], `${width} x ${height}`);
  }
  await page.setViewportSize({ width: 701, height: 481 });
  assert.deepEqual(await doubles(), [false, true, true, false]);
  await page.setViewportSize({ width: 1280, height: 760 });

  // The address stays on one line. One too long for the window breaks before the port.
  await page.click("#games-menu summary");
  const address = name => page.evaluate(name => {
    const host = document.querySelector("#host"), [first, , port] = host.childNodes;
    first.data = name;
    port.data = ":8023";
    const lines = node => {
      const range = document.createRange();
      range.selectNodeContents(node);
      return new Set([...range.getClientRects()].map(box => Math.round(box.top))).size;
    };
    return { all: lines(host), port: lines(port) };
  }, name);
  assert.deepEqual(await address("tsunami.thebigwave.net"), { all: 1, port: 1 });
  await page.setViewportSize({ width: 240, height: 760 });
  const split = [];
  for (let size = 20; size < 40; size++) split.push(await address("a".repeat(size)));
  assert.ok(split.every(lines => lines.port === 1), "The port was split: " + JSON.stringify(split));
  assert.ok(split.some(lines => lines.all === 2));
  await page.setViewportSize({ width: 1280, height: 760 });
  await page.keyboard.press("Escape");

  // A button does what its menu item does, shows the same state and leaves the cursor alone.
  await page.focus("#line");
  assert.equal(await button("mute").getAttribute("aria-pressed"), "false");
  await button("mute").click();
  await page.waitForSelector('#mute[aria-pressed="true"]', { state: "attached" });
  await page.waitForSelector('#toolbar button[data-for="mute"][aria-pressed="true"]');
  assert.equal(await page.evaluate(() => document.activeElement.id), "line");

  assert.deepEqual(await page.locator("#toolbar button").evaluateAll(all => all.map(b => b.dataset.for)), [
    "reconnect", "quit", "automation-triggers", "automation-aliases", "automation-timers", "automation-scripts",
    "automation-keys", "show-map", "notepad-open", "files-open", "mute", "display-open"]);

  // One Tab stop. The arrow keys skip a button that is off.
  assert.equal(await page.locator("#toolbar button").evaluateAll(all => all.filter(b => b.tabIndex === 0).length), 1);
  await button("display-open").focus();
  await page.keyboard.press("ArrowRight");
  assert.equal(await page.evaluate(() => document.activeElement.dataset.for), "quit");
  await page.keyboard.press("ArrowLeft");
  assert.equal(await page.evaluate(() => document.activeElement.dataset.for), "display-open");

  // Names go when they do not fit. Every button stays on screen.
  assert.ok(await button("mute").locator("span").isVisible());
  await page.setViewportSize({ width: 720, height: 760 });
  await page.waitForSelector("#toolbar.tight");
  assert.ok(await page.locator("#toolbar").evaluate(bar => bar.scrollWidth <= bar.clientWidth));
  await page.setViewportSize({ width: 600, height: 760 });
  assert.ok(!await shown("#toolbar"));
  await page.setViewportSize({ width: 1280, height: 760 });
  await page.waitForSelector("#toolbar:not(.tight)");

  // The menus hold these entries, in this order. A line stands between groups.
  const groups = menu => page.locator(`${menu} .menu-group`).evaluateAll(all => all.map(group =>
    [...group.querySelectorAll("button")].map(entry => entry.id).join(" ")));
  assert.deepEqual(await groups("#tools-menu"), [
    "palette-open script-editor automation-triggers automation-aliases automation-timers automation-scripts automation-keys variables-open highlights-open",
    "package-manager-open backups-open notepad-open files-open show-map", "emergency"]);
  assert.deepEqual(await groups("#log-menu"), [
    "review-output show-errors room-inspect", "record quick-replay quick-log share"]);
  assert.deepEqual(await groups("#options-menu"), [
    "display-open toggle-time", "compactInput history multi-open", "mute muteApi muteGame",
    "reader-mode reader-place reader-status reader-quiet"]);

  // Every entry has one icon. It is the toolbar's when there is a button, and no two are the same.
  const icons = await page.evaluate(() => [...document.querySelectorAll("#menubar details button")]
    .map(entry => ({ id: entry.id, count: entry.querySelectorAll("svg").length, first: entry.firstElementChild?.tagName,
      hidden: entry.querySelector("svg")?.getAttribute("aria-hidden"), drawing: entry.querySelector("svg")?.innerHTML,
      toolbar: document.querySelector(`#toolbar [data-for="${entry.id}"] svg`)?.innerHTML })));
  assert.ok(icons.length > 30);
  for (const icon of icons) {
    assert.deepEqual([icon.count, icon.first, icon.hidden], [1, "svg", "true"], icon.id);
    if (icon.toolbar) assert.equal(icon.drawing, icon.toolbar, icon.id);
  }
  assert.equal(icons.filter(icon => icon.toolbar).length, 12);
  assert.equal(new Set(icons.map(icon => icon.drawing)).size, icons.length);
  // A tooltip on the bar or a menu would show for every item inside it.
  assert.equal(await page.locator("#menubar[title], #menubar details[title], #menubar div[title]").count(), 0);

  // The tick follows the name, only while pressed. Neither it nor the icon is read out.
  const open = async menu => {
    await page.evaluate(() => document.querySelectorAll("#menubar details").forEach(other => other.open = false));
    await page.click(`${menu} summary`);
    await page.locator(`${menu} > div`).waitFor();
    // The page moves an open menu into the window just after it opens.
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => setTimeout(done))));
  };
  await open("#options-menu");
  const tick = id => page.locator(id).evaluate(entry => {
    const style = getComputedStyle(entry, "::before");
    return style.content === "none" ? null : Number(style.order);
  });
  assert.equal(await tick("#mute"), 1);
  assert.equal(await tick("#muteGame"), null);
  const names = await page.locator("#options-menu > div").ariaSnapshot();
  assert.match(names, /button "Mute all media( Alt\+K)?" \[pressed\]/);
  assert.match(names, /button "Mute sounds from the game"(?! \[pressed)/);
  assert.doesNotMatch(names, /✓/);

  // A line shows only between groups with something in them.
  const lines = menu => page.locator(`${menu} .menu-group`).evaluateAll(all => all.map(group =>
    group.checkVisibility() && group.getBoundingClientRect().height > 0 && parseFloat(getComputedStyle(group).borderTopWidth) > 0));
  assert.deepEqual(await lines("#options-menu"), [false, true, true, true]);
  const hide = (selector, hidden) => page.locator(selector).evaluateAll((all, value) => all.forEach(entry => entry.hidden = value), hidden);
  await hide("#options-menu .menu-group:first-child button", true);
  assert.deepEqual(await lines("#options-menu"), [false, false, true, true]);
  await hide("#options-menu .menu-group:last-child button", true);
  assert.deepEqual(await lines("#options-menu"), [false, false, true, false]);
  await hide("#options-menu button", false);
  assert.deepEqual(await lines("#options-menu"), [false, true, true, true]);

  // Icons and names line up.
  await open("#tools-menu");
  const edges = await page.locator("#tools-menu button").evaluateAll(all => all.filter(entry => entry.checkVisibility()).map(entry => {
    const range = document.createRange();
    range.selectNodeContents(entry.lastChild);
    return [entry.querySelector("svg").getBoundingClientRect().left, range.getBoundingClientRect().left,
      entry.getBoundingClientRect().height].map(Math.round).join();
  }));
  assert.equal(new Set(edges).size, 1, edges.join(" "));

  // The menus stay inside a narrow window, at any size and in another language.
  for (const zoom of ["1", "2"]) for (const language of ["en", "de"]) {
    await page.setViewportSize({ width: 360, height: 640 });
    await page.evaluate(([zoom, language]) => {
      document.body.style.setProperty("--icon-zoom", zoom);
      MenuLanguage.apply(language);
    }, [zoom, language]);
    for (const menu of ["#tools-menu", "#log-menu", "#options-menu", "#window-menu"]) {
      await open(menu);
      const box = await page.locator(`${menu} > div`).boundingBox();
      assert.ok(box.x >= 0 && box.x + box.width <= 360 && box.y + box.height <= 640,
        `${menu} ${zoom} ${language} ${JSON.stringify(box)}`);
      // Nothing covers the menu.
      assert.ok(await page.locator(`${menu} > div`).evaluate(panel => {
        const box = panel.getBoundingClientRect();
        return panel.contains(document.elementFromPoint(box.left + box.width / 2, box.top + 12));
      }), `${menu} ${zoom} ${language}`);
    }
    assert.ok(await page.locator("#menubar details button").evaluateAll(all => all.every(entry => entry.querySelector("svg"))));
  }
  await page.evaluate(() => {
    document.body.style.removeProperty("--icon-zoom");
    MenuLanguage.apply("en");
  });
  await page.setViewportSize({ width: 1280, height: 760 });

  // With forced colours an icon has the colour of its text.
  await page.emulateMedia({ forcedColors: "active" });
  await open("#options-menu");
  assert.ok(await page.locator("#mute").evaluate(entry =>
    getComputedStyle(entry.querySelector("svg")).stroke === getComputedStyle(entry).color));
  await page.emulateMedia({ forcedColors: "none" });
  await page.keyboard.press("Escape");
  await page.waitForSelector("#toolbar:not(.tight)");

  // The command list leaves IRC out too.
  await page.keyboard.press("Control+k");
  await page.fill("#palette-query", "engine");
  assert.match(await page.locator("#palette-results").innerText(), /Search engine/);
  await page.fill("#palette-query", "nickname");
  assert.doesNotMatch(await page.locator("#palette-results").innerText(), /Nickname/);
  // The first Escape clears the search.
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await page.locator("#palette").waitFor({ state: "hidden" });

  // Preferences opens on Appearance. IRC stays out of the list and the search.
  await button("display-open").click();
  assert.ok(await shown("[name=toolbar]"));
  await page.click("#pref-privacy");
  assert.ok(await shown("[name=webSearch]"));
  assert.ok(!await shown("#irc-options"));
  await page.fill("#pref-search", "irc");
  assert.ok(!await shown("#irc-options"));
  await page.fill("#pref-search", "");

  // Without the menu bar, F10 still opens the menus.
  await page.click("#pref-appearance");
  await page.uncheck("[name=menuBar]");
  await page.click("#display-save");
  await page.locator("#display").waitFor({ state: "hidden" });
  await page.waitForFunction(() => !document.querySelector("#menubar").checkVisibility());
  assert.ok(await shown("#toolbar"));
  await page.focus("#line");
  await page.keyboard.press("F10");
  assert.ok(await shown("#games-menu summary"));
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => !document.querySelector("#menubar").checkVisibility());
  await stop(page);

  // The choice is saved. The menu bar comes back when the toolbar goes.
  page = await start("--irc");
  await page.waitForFunction(() => !document.querySelector("#menubar").checkVisibility());
  await button("display-open").click();
  await page.click("#pref-privacy");
  assert.ok(await shown("#irc-options"));
  await page.click("#pref-appearance");
  assert.ok(!await page.isChecked("[name=menuBar]"));
  await page.uncheck("[name=toolbar]");
  await page.click("#display-apply");
  await page.locator("#display").waitFor({ state: "hidden" });
  await page.waitForFunction(() => document.querySelector("#menubar").checkVisibility());
  assert.ok(!await shown("#toolbar"));
  assert.deepEqual(await doubles(), [true, true, false, false], "the toolbar is off");

  // Little height left on a touch screen: the menu bar makes room for the game, and comes back with the height.
  const menus = () => page.locator("#menubar").isVisible();
  await stop(page);
  page = await start();
  await page.setViewportSize({ width: 740, height: 63 });
  assert.ok(await menus(), "a small window with a mouse keeps its menus");
  const touch = await page.context().newCDPSession(page);
  await touch.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await page.waitForFunction(() => matchMedia("(pointer:coarse)").matches);
  await page.focus("#line");
  assert.ok(!await menus(), "a phone on its side with a tall keyboard");
  assert.ok(await page.locator("#log").evaluate(log => {
    const style = getComputedStyle(log);
    return log.clientHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom) >= parseFloat(style.lineHeight);
  }), "a line of the game fits");
  await page.keyboard.press("F10");
  assert.ok(await shown("#games-menu summary"));
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => !document.querySelector("#menubar").checkVisibility());
  await page.setViewportSize({ width: 740, height: 150 });
  assert.ok(await menus(), "more height left");
  await page.setViewportSize({ width: 740, height: 63 });
  assert.ok(!await menus());
  await page.setViewportSize({ width: 740, height: 340 });
  assert.ok(await menus(), "the keyboard closed");
  await stop(page);
} finally {
  await browser.close();
  child?.kill();
  server.close();
  fs.rmSync(home, { recursive: true, force: true });
}
