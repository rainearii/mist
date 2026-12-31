// What a screen reader is told, checked in the live regions of the page. Build the Rust binary first and set
// CHROMIUM to a local executable. No screen reader takes part.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-speak-"));
const theme = path.join(home, "theme");
fs.writeFileSync(theme, "auto \n");
const stops = [];
const errors = [];

async function start(name, before="") {
  const profile = path.join(home, name), script = path.join(home, "speak.lua");
  fs.mkdirSync(profile, {recursive: true});
  fs.writeFileSync(script, `
    tempTrigger("See the door", function() selectString("door", 1) setLink([[send("open door")]], "Open") end)
    tempTrigger("shout", function() announce("Heal now", "importantall") end)
    tempTrigger("gossips", function() mistChatAdd({text="hello all", talker="Ann", channel="gossip", tab="gossip"}) end)
    tempRegexTrigger("^Ann nods to", function() mistChatAdd({text="no", talker="Ann", channel="party", tab="party"}) end)
    tempRegexTrigger("^(You walk|\\\\(exits\\\\)|Bob says)", function() mistChatAdd({text="no", talker="Ann", channel="tell", tab="tell"}) end)
    tempRegexTrigger("^Ann says, 'no'", function() mistChatAdd({text="no", talker="Ann", channel="room", tab="room"}) end)
    tempRegexTrigger("^You say, 'yes'", function() mistChatAdd({text="yes", talker="Harbor", channel="room", tab="room"}) end)
    tempRegexTrigger("^<party>", function() mistChatAdd({text="fine", talker="Ann", channel="group", tab="party"}) end)
    tempRegexTrigger("^A voice", function() mistChatAdd({text="meet me at the old north gate", talker="Ann", channel="yell", tab="yell"}) end)
    tempTrigger("tells", function() deleteLine() mistChatAdd({text="psst", talker="Bob", channel="tell", tab="tell"}) end)
  `);
  const game = {received: ""};
  const server = net.createServer(peer => {
    game.socket = peer;
    if (before) peer.write(before);
    peer.on("error", () => {});
    peer.on("data", bytes => game.received += bytes.toString("latin1"));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", profile, "--script", script],
    {stdio: ["ignore", "ignore", "pipe"], env: {...process.env, MIST_UI_THEME_FILE: theme, MIST_SCREEN_READER_FILE: path.join(home, "screen-reader")}});
  stops.push(() => { child.kill(); server.close(); });
  let diagnostics = "";
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  for (let i = 0; i < 200 && !(game.socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics)); i++) await pause(50);
  if (before) await pause(700);
  const page = game.page = await browser.newPage({viewport: {width: 1180, height: 760}});
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.addInitScript(() => {
    window.heard = [];
    new MutationObserver(changes => {
      for (const {target, addedNodes} of changes)
        if (["announcements", "urgent-announcements"].includes(target.id))
          for (const node of addedNodes) window.heard.push(node.textContent.trim());
    }).observe(document, {subtree: true, childList: true});
  });
  game.address = diagnostics.match(/Console: (\S+)/)[1];
  await page.goto(game.address);
  await page.waitForSelector("#line:enabled");
  // Everything heard until `last`, and a little longer for what should not come.
  game.until = async last => {
    await page.waitForFunction(text => window.heard.includes(text), last)
      .catch(async () => assert.fail(`"${last}" was not heard: ` + JSON.stringify(await page.evaluate(() => window.heard))));
    await pause(400);
    return page.evaluate(() => window.heard.splice(0));
  };
  game.key = async (key, last) => { await page.keyboard.press(key); return game.until(last); };
  return game;
}
const label = page => page.locator("#line").getAttribute("aria-label");
const focused = page => page.evaluate(() => document.activeElement.id || document.activeElement.textContent);

try {
  let game = await start("first"), {page} = game;
  const send = text => game.socket.write(text, "latin1");

  // Without the mode: questions, passwords, the way to the mode, and every line once and in order.
  send("Welcome\r\nWhat is your name? ");
  assert.deepEqual(await game.until("Press Alt+Shift+R for screen reader mode"),
    ["Welcome", "What is your name?", "Press Alt+Shift+R for screen reader mode"]);
  send("\r\nHello Ann\r\n\xff\xfb\x01Password: ");
  assert.deepEqual(await game.until("Typing is hidden"), ["Hello Ann", "Password:", "Typing is hidden"]);
  assert.equal(await label(page), "Password");
  // NVDA says "star" for each letter in an element that ever was a password field.
  await page.locator("#line").evaluate(line => { window.secretField = line; });
  assert.equal(await page.evaluate(() => document.activeElement.type), "password");
  send("\r\n\xff\xfc\x01=======\r\n");
  assert.deepEqual(await game.until("======="), ["======="]);
  assert.deepEqual(await page.evaluate(() => [document.activeElement.id, document.activeElement.type, document.activeElement === window.secretField]),
    ["line", "text", false]);
  // NVDA passes arrow keys and Escape to an application. Elsewhere it keeps the arrows, and in a toolbar each first Escape.
  assert.equal(await page.getByRole("application", {name: "Menus"}).locator("summary").count(), 7);
  await page.keyboard.press("F10");
  for (const key of ["ArrowRight", "ArrowDown", "Escape", "Escape"]) await page.keyboard.press(key);
  assert.equal(await focused(page), "line");
  assert.equal(await label(page), "Command");
  const lines = Array.from({length: 30}, (_, i) => "row " + (i + 1));
  for (const line of lines) { send(line + "\r\n"); await pause(15); }
  assert.deepEqual(await game.until("row 30"), lines);
  assert.equal(await page.locator("#reader-place").isHidden(), true);
  assert.ok(!(await page.locator("#shortcut-list").textContent()).includes("Read where I am"));
  for (const key of ["Alt+1", "Alt+W", "Alt+S", "Alt+Q"]) await page.keyboard.press(key);
  await pause(200);
  assert.deepEqual(await page.evaluate(() => window.heard), []);

  // The mode, by its key.
  const announced = "Screen reader mode on. The Options menu lists its keys.";
  await game.key("Alt+Shift+R", announced);
  assert.equal(await focused(page), "line");
  await page.waitForSelector("#reader-place:not([hidden])", {state: "attached"});
  const saved = JSON.parse(fs.readFileSync(path.join(home, "first/display.json"), "utf8")).interface;
  assert.equal(saved.reader.mode, true);
  assert.equal(saved.reviewKey, "f7");
  assert.equal(fs.readFileSync(path.join(home, "screen-reader"), "utf8"), "on\n");

  // A burst is whole, or tells what is missing.
  const burst = n => Array.from({length: n}, (_, i) => "burst " + n + " line " + (i + 1));
  send(burst(200).join("\r\n") + "\r\n");
  assert.deepEqual(await game.until("burst 200 line 200"), burst(200));
  assert.ok(await page.locator("#announcements > div").count() >= 200, "earlier lines stay until they are read");
  send(burst(400).join("\r\n") + "\r\n");
  const many = await game.until("burst 400 line 400");
  const lost = Number(many.find(text => / lines skipped$/.test(text))?.split(" ")[0] ?? 0);
  assert.equal(many.length - (lost ? 1 : 0) + lost, 400);

  // Decoration and prompts.
  send("----------\r\n/\\_/\\ ( o.o ) (> ^ <)\r\n>>>>> ok\r\n;-) k\r\n=====[ Map ]=====\r\nWait...\r\nHp 10>\xff\xf9");
  assert.deepEqual(await game.until("Hp 10>"), ["ok", ";-) k", "[ Map ]", "Wait", "Hp 10>"]);
  send("You wait.\r\nHp 10>\xff\xf9A bird sings.\r\nHp 9>\xff\xf9");
  assert.deepEqual(await game.until("Hp 9>"), ["You wait.", "A bird sings.", "Hp 9>"]);
  // The same for prompts without an end mark. Text that follows on that line is read alone.
  send("Hp 8> ");
  await game.until("Hp 8>");
  send("A cat meows.\r\nHp 8> ");
  await game.until("A cat meows.");
  send("Done.\r\n");
  assert.deepEqual(await game.until("Done."), ["Done."]);

  // Repeat the last lines, and pause.
  assert.deepEqual(await game.key("Alt+1", "Done."), ["Done."]);
  assert.deepEqual(await game.key("Alt+2", "A cat meows."), ["A cat meows."]);
  await game.key("Alt+Q", "Automatic reading off");
  send("Silent line\r\n");
  await page.waitForFunction(() => document.getElementById("log").textContent.includes("Silent line"));
  await pause(300);
  assert.deepEqual(await game.key("Alt+1", "Silent line"), ["Silent line"]);
  await game.key("Alt+Q", "Automatic reading on");

  // An unchanged prompt is left out also when the text comes at once after the prompt. A changed prompt is read with its line, once.
  send("Hp 8> Room 1.\r\nHp 8> Room 2.\r\nHp 7> Room 3.\r\nHp 7> Room 4.\r\nHp 7>\r\nHp 70 is full.\r\n");
  assert.deepEqual(await game.until("Hp 70 is full."), ["Room 1.", "Room 2.", "Hp 7> Room 3.", "Room 4.", "Hp 70 is full."]);
  // The start of a sentence is no prompt.
  send("The");
  await game.until("The");
  send(" sun.\r\nThe moon.\r\n");
  assert.deepEqual(await game.until("The moon."), ["sun.", "The moon."]);

  // Chat that the game prints too is read once.
  send("Ann gossips, hello all\r\nBob tells you psst\r\n");
  const talk = await game.until("[tell] Bob: psst");
  assert.deepEqual(talk, ["Ann gossips, hello all", "[tell] Bob: psst"]);

  // A few words that are in other text by chance are not a repeat.
  for (const text of ["You walk north.", "(exits) no way out", "Bob says, 'no'"]) {
    send(text + "\r\n");
    assert.deepEqual(await game.until("[tell] Ann: no"), [text, "[tell] Ann: no"]);
  }
  send("Ann nods to Bob, 'no way'\r\n");
  assert.deepEqual(await game.until("[party] Ann: no"), ["Ann nods to Bob, 'no way'", "[party] Ann: no"]);
  // Lines from more than 3 seconds ago do not count.
  await pause(3000);
  send("Ann says, 'no' to you.\r\nYou say, 'yes'\r\n<party> fine\r\nA voice begs to meet me at the old\r\n    north gate\r\n");
  await pause(900);
  send("Quiet\r\n");
  assert.deepEqual(await game.until("Quiet"),
    ["Ann says, 'no' to you.", "You say, 'yes'", "<party> fine", "A voice begs to meet me at the old", "north gate", "Quiet"]);

  // The choices in Preferences.
  const choose = async values => {
    await page.keyboard.press("Alt+P");
    await page.locator("#pref-access").press("Enter");
    for (const [name, value] of Object.entries(values)) {
      const control = page.locator(`[name=${name}]`);
      if (typeof value === "boolean") { if (await control.isChecked() !== value) await control.press("Space"); }
      else await control.selectOption(value);
    }
    await page.getByRole("button", {name: "Apply for session"}).press("Enter");
    await page.waitForFunction(() => !document.querySelector("dialog[open]"));
    assert.equal(await focused(page), "line");
    await page.evaluate(() => window.heard.splice(0));
  };
  await choose({readerPrompts: "always", readerDecoration: true, readerOwn: true});
  send("Hp 7>\xff\xf9\r\n-----\r\nHp 7>\xff\xf9\r\nNext\r\n");
  assert.deepEqual(await game.until("Next"), ["Hp 7>", "-----", "Hp 7>", "Next"]);
  send("Hp 7> ");
  await game.until("Hp 7>");
  send("Up.\r\nHp 7> Down.\r\n");
  assert.deepEqual(await game.until("Hp 7> Down."), ["Up.", "Hp 7> Down."]);
  await page.keyboard.type("look");
  assert.ok((await game.key("Enter", "look")).includes("look"));
  assert.equal(await page.locator("#line").inputValue(), "", "a kept command would be read again");
  await page.keyboard.press("ArrowUp");
  assert.equal(await page.locator("#line").inputValue(), "look");
  await page.locator("#line").fill("");
  await choose({readerPrompts: "questions", readerDecoration: false, readerOwn: false});
  send("Hp 6>\xff\xf9\r\nSure?\xff\xf9\r\nNext\r\n");
  assert.deepEqual(await game.until("Next"), ["Sure?", "Next"]);
  send("Hp 6>\xff\xf9\r\nHp 5> North.\r\nHp 5> South.\r\n");
  assert.deepEqual(await game.until("South."), ["North.", "South."]);
  await choose({readerPrompts: "changed", readerSpeak: "chat"});
  send("A bird sings.\r\nBob tells you psst\r\n");
  assert.deepEqual(await game.until("[tell] Bob: psst"), ["[tell] Bob: psst"]);
  await choose({readerSpeak: "scripts"});
  send("Bob tells you psst\r\n");
  await pause(800);
  send("shout\r\n");
  assert.deepEqual(await game.until("Heal now"), ["Heal now"]);
  await choose({readerSpeak: "all", readerFocused: true});
  await page.evaluate(() => document.hasFocus = () => false);
  send("One\r\nTwo\r\n");
  await page.waitForFunction(() => document.getElementById("log").textContent.includes("Two"));
  await pause(300);
  await page.evaluate(() => { delete document.hasFocus; window.dispatchEvent(new Event("focus")); });
  assert.deepEqual(await game.until("2 new lines"), ["2 new lines"]);
  await choose({readerFocused: false});

  // Room and gauges.
  assert.match((await game.key("Alt+W", "No room is known. The game sends none and the map has none."))[0], /^No room/);
  await game.key("Alt+S", "The game sends no health or other gauges.");
  send("\xff\xfb\xc9");
  const gmcp = text => send("\xff\xfa\xc9" + text + "\xff\xf0");
  gmcp('Room.Info {"num":7,"name":"Old Square","area":"Harbour","exits":{"n":8,"sw":9}}');
  gmcp('Char.Vitals {"hp":42,"maxhp":50}');
  await page.waitForFunction(() => document.getElementById("vitals").textContent.includes("42"));
  assert.match((await game.key("Alt+W", "Old Square, Harbour. Exits: north; southwest"))[0], /^Old Square/);
  await game.key("Alt+S", "Health 42 / 50");

  // The game's text in a text field.
  send("See the door\r\nLast line\r\n");
  await game.until("Last line");
  await page.keyboard.press("F7");
  const text = page.locator("#game-text textarea");
  await text.waitFor();
  assert.equal(await text.getAttribute("aria-label"), "Game text");
  assert.equal(await page.locator("#game-text").getAttribute("role"), "application");
  assert.equal(await page.title(), "Mist");
  const at = () => text.evaluate(area => area.value.slice(area.selectionStart).split("\n")[0]);
  assert.match(await text.inputValue(), /^Welcome\n/);
  assert.deepEqual((await text.inputValue()).trimEnd().split("\n").slice(-2), ["See the door", "Last line"]);
  const up = async row => {
    for (let i = 0; i < 4 && await at() !== row; i++) await page.keyboard.press("ArrowUp");
    assert.equal(await at(), row);
  };
  await up("Last line");
  await game.key("Enter", "No link in this line");
  await up("See the door");
  await page.keyboard.press("Enter");
  assert.equal(await focused(page), "door");
  assert.ok(await text.isHidden());
  await page.locator("#line").focus();
  await page.keyboard.press("F7");
  await text.waitFor();
  await page.keyboard.press("Escape");
  assert.equal(await focused(page), "line");

  // Out of the menu bar with Escape.
  await page.keyboard.press("F10");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  assert.equal(await focused(page), "line");

  // A click in a dialog leaves the command line ready to type.
  await page.locator("#line").evaluate(line => { line.value = ""; });
  await page.keyboard.press("Alt+P");
  await page.locator("#pref-access").click();
  // The browser tells of it a moment after it closed.
  await page.evaluate(() => document.addEventListener("close", () => { window.closed1 = true; }, {capture: true, once: true}));
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => window.closed1);
  await page.keyboard.type("north");
  assert.equal(await page.locator("#line").inputValue(), "north");

  // Only the change of the connection, not the countdown.
  await page.evaluate(() => window.heard.splice(0));
  game.socket.destroy();
  await page.waitForFunction(() => window.heard.length);
  await pause(1500);
  const drop = await page.evaluate(() => window.heard.splice(0));
  assert.ok(drop.length <= 2 && /^(Connection lost|Disconnected)/.test(drop[0]), JSON.stringify(drop));

  // Another game starts in the mode that was chosen last.
  game = await start("second");
  page = game.page;
  game.socket.write("*****\r\nReady\r\n");
  assert.deepEqual(await game.until("Ready"), ["Ready"]);
  await pause(1500);
  assert.deepEqual(await page.evaluate(() => window.heard), []);
  await game.key("Alt+Shift+R", "Screen reader mode off");
  assert.equal(fs.readFileSync(path.join(home, "screen-reader"), "utf8"), "off\n");

  // The choice counts for every game, also for one where the player chose otherwise before.
  assert.equal(JSON.parse(fs.readFileSync(path.join(home, "first/display.json"), "utf8")).interface.reader.mode, true);
  game = await start("first");
  await game.key("Alt+Shift+R", "Screen reader mode on. The Options menu lists its keys.");

  // A mode tried for the session and then saved counts for all games too.
  const shared = path.join(home, "screen-reader");
  ({page} = game);
  const setMode = async (mode, save) => {
    await page.keyboard.press("Alt+P");
    await page.locator("#pref-access").press("Enter");
    if (await page.locator("[name=readerMode]").isChecked() !== mode) await page.locator("[name=readerMode]").press("Space");
    await page.locator(save).press("Enter");
    await page.waitForFunction(() => !document.querySelector("dialog[open]"));
  };
  await setMode(false, "#display-apply");
  assert.equal(fs.readFileSync(shared, "utf8"), "on\n");
  await setMode(false, "#display-save");
  assert.equal(fs.readFileSync(shared, "utf8"), "off\n");
  // Saving something else keeps what another game or the connection manager chose since.
  fs.writeFileSync(shared, "on\n");
  await setMode(false, "#display-save");
  assert.equal(fs.readFileSync(shared, "utf8"), "on\n");
  // The player hears it when the choice cannot be saved for other games.
  fs.rmSync(shared);
  fs.mkdirSync(shared);
  await page.keyboard.press("Alt+Shift+R");
  await page.waitForFunction(() => document.getElementById("log").textContent.includes("not for your other games"));
  fs.rmdirSync(shared);

  // Settings that this version cannot read do not turn the mode off, and it can still be changed for the session.
  fs.writeFileSync(shared, "on\n");
  fs.mkdirSync(path.join(home, "third"));
  const newer = '{"version":2,"interface":{}}';
  fs.writeFileSync(path.join(home, "third/display.json"), newer);
  ({page} = await start("third"));
  await page.waitForSelector("#reader-place:not([hidden])", {state: "attached"});
  await setMode(false, "#display-apply");
  await page.waitForSelector("#reader-place[hidden]", {state: "attached"});
  assert.equal(fs.readFileSync(path.join(home, "third/display.json"), "utf8"), newer);

  // What came before the page is not lost without a word. After a reload, only the end.
  fs.writeFileSync(shared, "off\n");
  const early = Array.from({length: 50}, (_, i) => "early " + (i + 1));
  game = await start("fourth", early.join("\r\n") + "\r\n");
  const first = await game.until("early 50"), skipped = Number(first[0].split(" lines skipped")[0]);
  assert.ok(skipped > 0 && skipped < 25, first[0]);
  assert.deepEqual(first.slice(1), early.slice(skipped));
  await game.page.evaluate(address => history.replaceState(null, "", address), game.address);
  await game.page.reload();
  assert.deepEqual(await game.until("early 50"), early.slice(-3));
  assert.deepEqual(errors, []);
  console.log("Speech for screen readers passed");
} finally {
  for (const stop of stops) stop();
  await browser.close();
  fs.rmSync(home, {recursive: true, force: true});
}
