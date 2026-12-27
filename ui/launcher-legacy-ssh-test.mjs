// Model the legacy connections.json + SSH identity returned by the launcher.
// Keep an independent persisted copy to catch mutation of the stale-edit guard.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  const page = await browser.newPage({viewport:{width:880,height:710}});
  page.setDefaultTimeout(5000);
  const profile = {name:"Tsunami",host:"tsunami.thebigwave.net",port:8023,transport:"ssh",
    user:"pilot@account",subsystem:"",identity:String.raw`\\wsl.localhost\Ubuntu\home\pilot\keys\tsunami`,
    map:"",room:null,history:"",automation:"",packages:"",assets:"",encoding:"",character:"",reconnect:false};
  let persisted=profile, writes=0;
  await page.exposeFunction("storage", (op,args)=>{
    if(op==="update_profile"){
      assert.deepEqual(args.old,persisted);
      persisted=args.new;
      writes++;
    }
    return [persisted];
  });
  await page.addInitScript(()=>{
    window.__TAURI_INTERNALS__={invoke:async(name,args)=>{
      if (name==="profiles" || name==="update_profile") return window.storage(name,args);
      if (name==="encodings") return [];
      if (name==="sessions") return {};
      if (name==="connect") window.connected=args.profile;
      return null;
    }};
  });
  const open = async () => {
    await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
    await page.waitForSelector("#host:focus");
  };
  await open();
  // The profile is shown as saved, and a transport change does not lose its port.
  assert.equal(await page.inputValue("#port"),"8023");
  assert.equal(await page.inputValue("#subsystem"),"");
  await page.selectOption("#transport","tls");
  assert.equal(await page.inputValue("#port"),"443");
  await page.selectOption("#transport","ssh");
  assert.equal(await page.inputValue("#port"),"8023");
  assert.equal(writes,0);
  await page.fill("#port","22");
  await page.fill("#subsystem","telnet@thebigwave.net");
  await page.click("#save");
  await page.waitForFunction(()=>document.querySelector("#status").textContent.includes("saved"));
  assert.equal(persisted.port,22);
  await page.click("#connect");
  await page.waitForFunction(()=>window.connected);
  assert.equal(await page.evaluate(()=>window.connected.port),22);
  await page.reload();
  await page.waitForSelector("#host:focus");
  assert.equal(await page.inputValue("#port"),"22");
  assert.equal(await page.inputValue("#identity"),profile.identity);
  assert.equal(await page.inputValue("#subsystem"),"telnet@thebigwave.net");
  assert.equal(writes,1);
  await page.fill("#port","2222");
  await page.fill("#subsystem","");
  await page.click("#save");
  await page.waitForFunction(()=>document.querySelector("#status").textContent.includes("saved"));
  await page.reload();
  await page.waitForSelector("#host:focus");
  assert.equal(await page.inputValue("#port"),"2222");
  assert.equal(await page.inputValue("#subsystem"),"");
  assert.equal(writes,2);
  console.log("Legacy profile edit, save, restart and connect passed");
} finally {
  await browser.close();
}
