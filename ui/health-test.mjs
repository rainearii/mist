// The connection health panel: real state from the client, and the rows for
// connections a loopback game cannot offer, shown by editing the state reply.
// Build the Rust binary first. Set CHROMIUM to a local executable. SHOTS saves pictures.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-health-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "broken.lua");
  fs.writeFileSync(script, `tempExactMatchTrigger("break",function() error("secret-name") end)`);
  let socket, diagnostics = "";
  server.on("connection", peer => { socket = peer; peer.resume(); peer.on("error", () => {}); });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page = await browser.newPage({ viewport: { width: 1180, height: 760 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  let edit;
  await page.route("**/state", async route => {
    if (!edit) return route.continue();
    const headers = { ...route.request().headers() };
    delete headers["if-none-match"];
    const response = await route.fetch({ headers }), state = await response.json();
    if (state.health) edit(state);
    await route.fulfill({ response, json: state });
  });
  const url = diagnostics.match(/Console: (\S+)/)[1];
  await page.goto(url);
  const dialog = page.locator("#health-dialog"), row = name => page.locator("#health-list > div").filter({
    has: page.locator("dt", { hasText: new RegExp("^" + name + "$") }) });
  const state = name => row(name).locator("dd").first().textContent();
  const shows = (name, text) => until(async () => await row(name).count() && await state(name) === text);
  const choose = async () => { await page.click("#help-menu summary"); await page.click("#health-open"); };

  // The empty vitals point here, and the panel says why they are empty.
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  await page.click("#vitals-health");
  await dialog.waitFor();
  assert.equal(await state("Connection"), "Telnet, not encrypted");
  assert.equal(await state("GMCP"), "Off");
  assert.equal(await state("Vitals"), "None, because GMCP is off");
  assert.equal(await state("Window width"), "Not reported, the game has not asked");
  assert.equal(await state("Packages"), "0 loaded, 0 disabled");
  assert.equal(await state("Script errors"), "None");
  assert.equal(await row("SSH channel").count(), 0);

  // It follows the connection while open.
  socket.write(Buffer.from([255, 251, 201, 255, 253, 31]));
  await shows("GMCP", "On");
  await shows("Vitals", "None received yet");
  await until(async () => /^Reported as \d+ columns$/.test(await state("Window width")));
  const gmcp = text => socket.write(Buffer.concat([Buffer.from([255, 250, 201]), Buffer.from(text), Buffer.from([255, 240])]));
  gmcp('Char.Vitals {"hp":5,"maxhp":9}');
  gmcp('Room.Info {"num":1,"name":"Pier"}');
  await shows("Vitals", "Received");
  await shows("Room data", "Received");
  socket.write("break\r\n");
  await shows("Script errors", "1 since the profile was loaded");
  assert.doesNotMatch(await dialog.textContent(), /secret-name|127\.0\.0\.1/);
  await row("Script errors").getByRole("button", { name: "Show errors" }).click();
  await page.locator("#lua-errors").waitFor();
  assert.ok(await dialog.isHidden());
  await page.keyboard.press("Escape");
  await page.locator("#vitals-health").waitFor({ state: "hidden" });

  // A password prompt closes it and leaves nothing behind.
  await choose();
  await shows("Vitals", "Received");
  socket.write(Buffer.from([255, 251, 1]));
  await dialog.waitFor({ state: "hidden" });
  assert.equal(await page.locator("#health-list > div").count(), 0);
  assert.ok(await page.locator("#health-open").isDisabled());
  socket.write(Buffer.from([255, 252, 1]));
  await page.waitForFunction(() => !document.getElementById("health-open").disabled);

  // Find an action opens it, and Close returns to the command line.
  await page.keyboard.press("Control+k");
  await page.fill("#palette-query", "connection health");
  await page.keyboard.press("Enter");
  await dialog.waitFor();
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => document.activeElement?.id === "line");

  // Tsunami's plain shell.
  edit = s => { s.transport = "SSH shell"; Object.assign(s.health, { tsunami: true, refused: true, gmcp: "off",
    canAskForText: true, vitals: false, room: false, width: null, disabled: 2 }); };
  await choose();
  await shows("Connection", "SSH, encrypted");
  await shows("SSH channel", "Plain shell, because the game refused the SSH subsystem");
  assert.match(await row("SSH channel").textContent(), /Check that SSH subsystem is telnet@thebigwave\.net/);
  assert.equal(await state("Packages"), "0 loaded, 2 disabled");
  assert.equal(await state("Window width"), "Not reported");
  const ask = row("GMCP").getByRole("button");
  assert.equal(await ask.textContent(), "Type “gmcp text on”");
  // This game is not Tsunami, so the client itself refuses the request.
  const [refused] = await Promise.all([page.waitForResponse("**/display"), ask.click()]);
  assert.equal(refused.ok(), false);
  assert.deepEqual(Object.keys(refused.request().postDataJSON()), ["gmcpText"]);
  await until(async () => /Could not send/.test(await page.textContent("#health-status")));
  await page.route("**/display", route => route.fulfill({ status: 204 }));
  await ask.click();
  await until(async () => /^Sent/.test(await page.textContent("#health-status")));
  await page.unroute("**/display");

  if (process.env.SHOTS) for (const theme of ["dark", "light"]) for (const width of [1180, 360]) {
    await page.emulateMedia({ colorScheme: theme });
    await page.setViewportSize({ width, height: 760 });
    await page.screenshot({ path: path.join(process.env.SHOTS, `health-${theme}-${width}.png`) });
  }
  await page.emulateMedia({ colorScheme: "dark" });
  await page.setViewportSize({ width: 360, height: 760 });
  assert.ok(await dialog.evaluate(d => d.scrollWidth <= d.clientWidth), "no sideways scrolling at 360 px");
  await page.setViewportSize({ width: 1180, height: 760 });

  // Updating a row keeps keyboard focus on its button.
  await ask.focus();
  const before = edit;
  edit = s => { before(s); s.health.errors = 7; };
  await shows("Script errors", "7 since the profile was loaded");
  assert.equal(await page.evaluate(() => document.activeElement.textContent), "Type “gmcp text on”");
  edit = s => { before(s); s.health.gmcp = "text"; };
  await shows("GMCP", "On, as text");
  assert.equal(await page.evaluate(() => document.activeElement.textContent), "Close");

  // A switched-off protocol opens its setting.
  edit = s => { s.health.gmcp = "off"; s.health.gmcpAllowed = false; };
  await shows("GMCP", "Switched off in M*st");
  await row("GMCP").getByRole("button").click();
  await page.locator('#protocol-options select[name="GMCP"]').waitFor();
  assert.ok(await dialog.isHidden());
  assert.deepEqual(errors, []);
  // A status request can still be on its way when the client stops.
  await page.unrouteAll({ behavior: "ignoreErrors" });
  console.log("PASS connection health");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true, force: true });
}
