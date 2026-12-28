// Run against the bundled launcher, simulating only the native Tauri boundary.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
const browser = await chromium.launch({ executablePath:process.env.CHROMIUM });
try {
  const page = await browser.newPage({ viewport:{width:420,height:540} });
  page.setDefaultTimeout(6000);
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  await page.addInitScript(() => {
    window.__TAURI_INTERNALS__ = {invoke:async (name,args) => {
      switch(name) {
        case "has_picker": return true;
        case "profiles": case "encodings": return [];
        case "sessions": return {};
        case "pick_path": return args.field==="identity" ? "/tmp/test key" : "/tmp/new";
        case "generate_ssh_key":
          if (args.path!=="/tmp/new" || args.passphrase!=="example only") throw "Wrong settings";
          if (!window.retry) { window.retry=true; throw "Already exists"; }
          return "ssh-ed25519 MOCK Mist";
        case "update_profile": window.saved=args.new;return [args.new];
        case "connect": window.launch=args.profile;break;
        default:return null;
      }
    }};
  });
  await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
  await page.waitForSelector("#name:focus");
  await page.fill("#name","Tsunami SSH");
  await page.fill("#host","thebigwave.net");
  await page.fill("#port","22");
  assert.ok(await page.isHidden("#auth"));
  await page.selectOption("#transport","ssh");
  await page.fill("#user","character@account");
  assert.ok(await page.isHidden("#identity"));
  await page.selectOption("#auth","file");
  await page.click("#choose-identity");
  assert.equal(await page.inputValue("#identity"),"/tmp/test key");
  await page.fill("#identity","/tmp/test.pub");
  await page.click("#save");
  assert.match(await page.innerText("#status"),/private key/);
  const path = String.raw`\\wsl.localhost\Ubuntu\home\example\keys\game`;
  await page.fill("#identity",path);
  await page.click("#save");
  assert.equal(await page.evaluate(()=>window.saved.identity),path);
  assert.equal(await page.inputValue("#auth"),"file");
  const copied = String.raw`C:\Users\example\AppData\Roaming\keys\game key`;
  await page.fill("#identity",`"${copied}"`);
  await page.click("#save");
  assert.equal(await page.evaluate(()=>window.saved.identity),copied);
  await page.fill("#identity",`"${copied}.pub"`);
  await page.click("#save");
  assert.match(await page.innerText("#status"),/private key/);
  await page.fill("#identity",path);
  await page.click("#save");
  await page.click("#connect");
  assert.equal(await page.evaluate(()=>window.launch.identity),path);
  await page.click("#generate-key");
  await page.click("#choose-newkey");
  await page.fill("#key-pass","example only");
  await page.fill("#key-confirm","different");
  await page.click("#key-create");
  assert.match(await page.innerText("#key-message"),/match/);
  await page.fill("#key-confirm","example only");
  await page.click("#key-create");
  assert.match(await page.innerText("#key-message"),/Already exists/);
  assert.equal(await page.inputValue("#key-pass"),"");
  assert.equal(await page.inputValue("#identity"),path);
  await page.fill("#key-pass","example only");
  await page.fill("#key-confirm","example only");
  await page.click("#key-create");
  await page.waitForSelector("#public-key");
  assert.equal(await page.inputValue("#public-key"),"ssh-ed25519 MOCK Mist");
  assert.equal(await page.inputValue("#key-confirm"),"");
  assert.ok(await page.evaluate(()=>document.querySelector("#key-dialog").scrollWidth<=document.querySelector("#key-dialog").clientWidth));
  await page.click("#key-cancel");
  await page.click("#save");
  assert.equal(await page.evaluate(()=>window.saved.identity),"/tmp/new");
  assert.doesNotMatch(await page.evaluate(()=>JSON.stringify(window.saved)),/example only|MOCK/);
  await page.selectOption("#auth","agent");
  await page.click("#save");
  assert.equal(await page.evaluate(()=>window.saved.identity),undefined);
  await page.selectOption("#auth","file");
  await page.fill("#identity",path);
  await page.selectOption("#transport","tls");
  await page.click("#save");
  assert.equal(await page.evaluate(()=>window.saved.identity),undefined);
  assert.deepEqual(errors,[]);
  console.log("SSH agent, WSL key path, generation, validation, save and transport isolation passed");
} finally {
  await browser.close();
}
