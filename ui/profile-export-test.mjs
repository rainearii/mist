// Use only the trusted disposable profiles saved by Mudlet and MUSHclient. See fixtures/README.md.
import { chromium } from "playwright-core";
import { once } from "node:events";
import { spawn } from "node:child_process";
import assert from "node:assert/strict";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import os from "node:os";
import { setTimeout as pause } from "node:timers/promises";
import { gunzipSync } from "node:zlib";
import { quit } from "./quit.mjs";
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
async function until(fn, msg) {
  for (let i = 0; i < 600; i++) {
    if (fn()) return;
    await pause(50);
  }
  throw Error(msg);
}
async function importWorld(page, asset, home) {
  await page.click("#tools-menu summary");
  await page.click("#automation-triggers");
  const review = page.locator("#ae-import-review");
  for (const [section, name] of [
    ["Triggers (1002)", "QAhello"],
    ["Aliases (501)", "QAalias"],
    ["Timers (30)", null],
    ["Variables (1)", null],
  ]) {
    await page.click("#ae-import");
    if (section === "Timers (30)") {
      // Test a variant of the actual 5.06 export before importing the
      // untouched original. Its native timers all have zero offsets.
      const timers = asset.buffer.toString("latin1").match(/<timers\b[\s\S]*?<\/timers>/)[0];
      const staggered = timers.replace('offset_second="0.00"', 'offset_minute="1" offset_second="0.25"');
      await review.locator("textarea").fill(staggered);
      await review.getByRole("button", { name:"Preview" }).click();
      await review.getByText(/First after 599750 ms, then every 660000 ms/).waitFor();
      assert.match(await review.locator("[role=status]").innerText(),/30 timers ready · 0 skipped/);
    }
    await review.locator("input[type=file]").setInputFiles(asset);
    await review.locator("select").selectOption({ label: section });
    const status = review.locator("[role=status]");
    if (name === "QAhello") {
      assert.match(await status.innerText(), /1001 skipped/);
      await review.getByLabel(/Convert %1/).check();
      await page.waitForFunction(() =>
        document.querySelector("#ae-import-review [role=status]").textContent.includes("1002 selected"),
      );
    }
    if (section === "Variables (1)") {
      assert.match(await status.innerText(), /1 variable ready · 0 skipped · 0 selected/);
      assert.doesNotMatch(await review.innerText(), /First & second/);
      assert.ok(await review.getByText("Select visible").isDisabled());
      await review.getByLabel("Import Variable · sample").check();
    }
    console.log(section, await status.innerText());
    await review.getByText("Add rules").click();
  }
  await page.click("#ae-import");
  await review.locator("textarea").fill(`<variables>
    <variable name="Sample">collision</variable>
    <variable name="session_token">hide-me</variable>
    <variable name="target">login hide-me</variable>
    <variable name="bad"><nested/></variable>
    <variable name="quoted">"&amp;\n</variable>
  </variables>`);
  await review.getByText("Preview",{exact:true}).click();
  assert.match(await review.innerText(), /1 variable ready · 4 skipped · 0 selected/);
  assert.doesNotMatch(await review.innerText(), /hide-me/);
  await review.locator("textarea").fill(`<muclient><plugin name="demo"/><script>ignored()</script><aliases>
    <alias match="wave"><send>look</send></alias>
    ${['Send("look")','world.Note "local"','Send("login secret")','Send("a"); Note("b")',
      'Send("a;b")','Send("x" .. variable)','Note("@variable")','Send("escape\\n")']
      .map(call=>`<alias send_to="12" match="test"><send>${call}</send></alias>`).join("")}
  </aliases></muclient>`);
  await review.getByText("Preview",{exact:true}).click();
  assert.match(await review.innerText(), /3 aliases ready · 6 skipped/);
  assert.match(await review.innerText(), /Rebuilt Note → Local output → local/);
  assert.match(await review.innerText(), /Rebuilt Send → look/);
  assert.match(await review.innerText(), /Skipped 2 script or plugin blocks/);
  const reviewAliases =
    "<aliases>" +
    ["look %1", "%1", "login %1", "say %1;%2", "say %1 %0", "say %10", "say @foo %1"]
      .map((send, i) => '<alias match="thing' + i + ' *"><send>' + send + "</send></alias>")
      .join("") +
    "</aliases>";
  await review.locator("textarea").fill(reviewAliases);
  await review.getByLabel(/Convert %1/).check();
  await page.waitForFunction(() =>
    document.querySelector("#ae-import-review [role=status]").textContent.includes("6 skipped"),
  );
  await review.locator("textarea").fill(
    '<aliases><alias enabled="y" name="Trade" match="trade * for *"><send>inspect %1;give %1 to %2;say %2 %2</send></alias>' +
    '<alias enabled="y" name="Missing" match="missing *"><send>start;look %2</send></alias>' +
    '<alias enabled="y" name="Ninth" send_to="12" match="nine * * * * * * * * *"><send>world.Send("say %9")</send></alias>' +
    ["look %1;login %2", "look %1;%2 go", "say %1;;say %2", "say %1 %10", "say %1 @a", "say "+ "%1".repeat(17)]
      .map(send => '<alias match="unsafe *"><send>' + send + '</send></alias>').join("") +
    '</aliases>',
  );
  await review.getByLabel(/Split commands/).check();
  await review.getByRole("button", {name:"Preview"}).click();
  await review.getByText(/3 aliases ready · 6 skipped/).waitFor();
  await review.getByText("Add rules").click();
  await page.click("#ae-save");
  await page.waitForSelector("#ae-save:disabled");
  await page.click("#ae-close");
  const data = JSON.parse(fs.readFileSync(path.join(home, "mist-automation.json")));
  // What a person imports is on, as in the file.
  for (const [key, n] of [["triggers", 1002], ["aliases", 504]]) {
    assert.equal(data[key].length, n);
    assert.ok(data[key].every((r) => r.enabled));
  }
  assert.equal(data.scripts.length, 1);
  assert.equal(data.scripts[0].enabled, true);
  assert.ok(data.scripts[0].source.endsWith('MistVars["sample"] = "First & second <item>"'));
  assert.equal(data.timers.length, 30);
  for (const timer of data.timers) {
    // They are off in the file: they have no enabled attribute.
    assert.equal(timer.enabled, false);
    assert.equal(timer.data, (Number(timer.name.slice("Reminder".length)) + 1) * 60000);
    assert.equal(timer.source, 'send("look", false)');
  }
}
async function check(name) {
  const world = name.endsWith(".mcl");
  const asset = {
    name,
    mimeType: "text/xml",
    buffer: gunzipSync(fs.readFileSync(path.join(import.meta.dirname, "fixtures", name + ".gz"))),
  };
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "mist-profile-"));
  const server = net.createServer();
  let child, socket;
  try {
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    for (const first of [true, false]) {
      const peer = once(server, "connection");
      const env = { ...process.env };
      for (const key of Object.keys(env)) if (key.startsWith("MUD_MCP_")) delete env[key];
      child = spawn(
        binary,
        ["127.0.0.1", String(server.address().port), "--web", "--no-browser", "--home", home],
        { env, stdio: ["ignore", "ignore", "pipe"] },
      );
      let diagnostic = "",
        received = "";
      child.stderr.on("data", (chunk) => (diagnostic += chunk));
      await until(() => /Console: .*#[0-9a-f]{64}/.test(diagnostic), "No web console");
      [socket] = await peer;
      socket.on("data", (chunk) => (received += chunk.toString("latin1")));
      const page = await browser.newPage();
      const errors = [];
      page.on("pageerror", (error) => errors.push(error));
      await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
      const field = page.locator("#line:enabled");
      await field.waitFor();
      if (world) {
        if (first) await importWorld(page, asset, home);
      } else {
        await field.press("Alt+o");
        await page.waitForSelector("#package-manager[open] #pm-content:not([inert])");
        if (first) {
          const review = page.waitForResponse((r) => r.url().includes("/package-review?"));
          await page.locator("#pm-file").setInputFiles(asset);
          const response = await review;
          assert.ok(response.ok(), "Review failed " + response.status());
          await page.waitForSelector("#pm-trust");
          const totals =
            name === "Large.xml"
              ? "1 scripts · 1501 triggers · 1501 aliases"
              : "2 scripts · 4 triggers · 4 aliases";
          assert.ok((await page.innerText("#package-manager")).includes(totals + " · 1 timers · 1 keys"));
          assert.ok(await page.isDisabled("#pm-install"));
          await page.check("#pm-trust");
          await Promise.all([page.waitForEvent("load"), page.click("#pm-install")]);
        }
        await page.waitForSelector("#pm-results button");
        console.log(first ? "Installed" : "Restarted", await page.innerText("#pm-name"));
        await page.click("#pm-close");
      }
      if (world) {
        for (const input of ["trade ring for bad;target", "trade ring for " + "x".repeat(257),
          "missing sword", "trade red gem for Ada", "nine a b c d e f g h ninth"]) {
          await field.fill(input);
          await field.press("Enter");
        }
        await until(() => received.includes("say ninth\r\n"), "Missing ninth capture");
        assert.ok(received.includes("inspect red gem\r\ngive red gem to Ada\r\nsay Ada Ada\r\nsay ninth\r\n"));
        assert.doesNotMatch(received, /ring|bad;target|start\r\n|missing sword/);
      }
      const command = world ? "qafast" : "qa-mist";
      await field.fill(command);
      await field.press("Enter");
      if (world) socket.write("Room 999: spear;drop all\r\nRoom 999: fine sword-1\r\n");
      socket.write(world ? "Mist QA probe\r\n" : "MIST-QA-TRIGGER\r\n");
      for (const msg of world
        ? ["inventory", "look", "examine fine sword-1"]
        : ["say mist-alias-ok", "say mist-trigger-ok"]) {
        await until(() => received.includes(msg + "\r\n"), "No response for " + msg);
        assert.equal(received.split(msg + "\r\n").length, 2);
      }
      assert.ok(!received.includes(command));
      assert.ok(!received.includes("spear") && !received.includes("drop all"));
      assert.deepEqual(errors, []);
      const exited = once(child, "exit");
      await quit(diagnostic);
      await exited;
      await page.close();
      child = null;
    }
  } finally {
    socket?.destroy();
    child?.kill();
    server.close();
    fs.rmSync(home, { recursive: true });
  }
}
try {
  for (const file of ["QATest.mcl", "Edge.xml", "Large.xml"]) await check(file);
} finally {
  await browser.close();
}
