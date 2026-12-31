import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  const page = await browser.newPage({viewport:{width:420,height:540}});
  page.setDefaultTimeout(12000);
  await page.addInitScript(() => {
    window.answers = [];
    // The host calls while a question waits, and once more after its end.
    let asked = false;
    setInterval(() => {
      if (window.pending || asked) window.dispatchEvent(new Event("mist-sessions"));
      asked = !!window.pending;
    },200);
    window.__TAURI_INTERNALS__ = {invoke: async (name,args) => {
      if (name === "profiles" || name === "encodings") return [];
      if (name === "sessions") return {Test:null};
      if (name === "requested_profile") return {ssh:window.pending};
      if (name === "answer_ssh") {
        window.pending = null;
        window.answers.push(args);
      }
      return null;
    }};
  });
  await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
  const next = (id, fingerprint) => page.evaluate(([id,fingerprint]) => {
    window.pending = ["Test",{id,address:"gateway",fingerprint}];
  },[id,fingerprint]);
  await next("one","SHA256:xyz");
  await page.waitForSelector("#ssh-decline:focus");
  assert.equal(await page.textContent("#ssh-fingerprint"),"SHA256:xyz");
  assert.ok(await page.isHidden("#ssh-passphrase"));
  await page.keyboard.press("Escape");
  await page.waitForFunction(()=>answers.length===1);
  await next("two","SHA256:xyz");
  await page.click("#ssh-confirm");
  await page.waitForFunction(()=>answers.length===2);
  await next("three",null);
  await page.waitForSelector("#ssh-passphrase:focus");
  assert.equal(await page.getAttribute("#ssh-passphrase","type"),"password");
  await page.fill("#ssh-passphrase","mock phrase");
  await page.keyboard.press("Enter");
  await page.waitForFunction(()=>answers.length===3);
  assert.equal(await page.inputValue("#ssh-passphrase"),"");
  assert.deepEqual(await page.evaluate(()=>answers),[
    {name:"Test",id:"one",answer:null},
    {name:"Test",id:"two",answer:"trust"},
    {name:"Test",id:"three",answer:"mock phrase"},
  ]);
  // A certificate question names its reasons as plain text and starts on Cancel.
  const ask = prompt => page.evaluate(prompt => { window.pending = ["Test",prompt]; },prompt);
  const certificate = {reasons:["It is self-signed.","<b>It expired.</b>"],dates:["2020-01-01","2021-01-01"]};
  await ask({id:"four",address:"game.example:443",fingerprint:"AA:BB",certificate});
  await page.waitForSelector("#ssh-decline:focus");
  assert.equal(await page.textContent("#ssh-question"),"Trust this certificate?");
  assert.deepEqual(await page.locator("#certificate-reasons li").allTextContents(),certificate.reasons);
  assert.equal(await page.textContent("#certificate-dates"),"Valid from 2020-01-01 to 2021-01-01.");
  assert.equal(await page.textContent("#ssh-fingerprint"),"AA:BB");
  assert.ok(await page.isHidden("#ssh-advice"));
  assert.ok(await page.isHidden("#ssh-passphrase"));
  await page.keyboard.press("Enter");
  await page.waitForFunction(()=>answers.length===4);
  await ask({id:"five",address:"game.example:443",fingerprint:"AA:BB",certificate});
  await page.click("#ssh-confirm");
  await page.waitForFunction(()=>answers.length===5);
  // A failure is shown, and nothing about it can be approved.
  await ask({id:"six",address:"game.example",fingerprint:"AA:BB",problem:"The proxy did not answer."});
  await page.getByText("The proxy did not answer.").waitFor();
  for (const id of ["#ssh-confirm","#ssh-trust","#ssh-passphrase"]) assert.ok(await page.isHidden(id));
  await page.evaluate(() => document.querySelector("#ssh-prompt form").requestSubmit());
  await page.waitForFunction(()=>answers.length===6);
  assert.deepEqual((await page.evaluate(()=>answers)).slice(3).map(a => a.answer),[null,"trust",null]);
  // An ordinary host key question shows none of this afterwards.
  await next("seven","SHA256:xyz");
  await page.waitForSelector("#ssh-decline:focus");
  assert.ok(await page.isVisible("#ssh-advice"));
  assert.ok(await page.isHidden("#certificate-facts"));
  assert.ok(await page.isHidden("#ssh-problem"));
  console.log("SSH fingerprint confirmation, certificate, failure and masked passphrase checks passed");
} finally {
  await browser.close();
}
