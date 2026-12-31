// Exercise adding a game by its address, without listed games. launcher-find-test.mjs has those.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  for (const width of [880,420]) {
    const page=await browser.newPage({viewport:{width,height:width===880 ? 710 : 540}});
    page.setDefaultTimeout(5000);
    await page.addInitScript(() => {
      Object.defineProperty(navigator,"userAgent",{value:"Windows NT 10.0"});
      const profiles=[];
      window.calls=[];
      window.__TAURI_INTERNALS__={invoke:async(name,args)=>{
        if(name==="profiles") return profiles;
        if(name==="encodings") return [];
        if(name==="sessions") return {};
        if(name==="saved_login") return {supported:true,name:null};
        if(name==="profile_opened") return false;
        if(name==="update_profile") {window.calls.push(args);if(args.new)profiles.push(args.new);return profiles;}
        if(name==="connect") window.calls.push(args);
        return null;
      }};
    });
    await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
    await page.waitForSelector("#name:focus");
    const mode=value=>page.selectOption("#transport",value);
    const check=async(host,port,transport,subsystem="")=>{
      assert.deepEqual(await page.evaluate(()=>["host","port","transport","subsystem"].map(id=>
        document.getElementById(id).value)),[host,String(port),transport,subsystem]);
    };
    // Nothing is offered, by name or address.
    assert.equal(await page.locator("#all-games, #game-list, #list button").count(),0);
    // The Tsunami sign-in help stays hidden until its address is typed.
    assert.doesNotMatch(await page.innerText("body"),/tsunami|batmud|thebigwave/i);
    if(width===420) await page.click("#profiles-toggle");
    assert.ok(await page.isVisible("#empty"));
    assert.ok(await page.isVisible("#my-games"));
    assert.ok(await page.isHidden("#find-games"));
    if(width===420) await page.click("#profiles-toggle");
    await check("",443,"tls");
    await page.fill("#name","Mine");
    await page.fill("#host","game.example");
    await mode("tcp");
    await check("game.example",23,"tcp");
    await page.fill("#port","4000");
    await mode("ssh");
    await check("game.example",22,"ssh");
    await page.selectOption("#auth","file");
    await page.fill("#port","2222");
    await page.fill("#subsystem","play");
    await mode("tls");
    await check("game.example",443,"tls");
    // Each transport keeps what was entered for this host.
    await mode("tcp");
    await check("game.example",4000,"tcp");
    await mode("ssh");
    await check("game.example",2222,"ssh","play");
    // Another host keeps the port on screen, and forgets the rest.
    await page.fill("#host","other.example");
    await check("other.example",2222,"ssh","play");
    await mode("tcp");
    await check("other.example",23,"tcp");
    await mode("tls");
    await check("other.example",443,"tls");
    // The browser signs in over TLS only. One known address needs no sign-in site.
    const browserSignIn=()=>page.evaluate(()=>{
      const option=document.querySelector("#sign-in option[value=browser]");
      return !!option && !option.hidden && !option.disabled;
    });
    assert.equal(await browserSignIn(),true);
    await mode("tcp");
    assert.equal(await browserSignIn(),false);
    await mode("tls");
    await page.fill("#host","tsunami.thebigwave.net");
    await check("tsunami.thebigwave.net",443,"tls");
    await page.fill("#port","8023");
    assert.ok(await page.isHidden("#pick-browser"));
    await page.selectOption("#sign-in","browser");
    assert.ok(await page.isVisible("#pick-browser"));
    assert.ok(await page.isHidden("#passkey-site"));
    assert.match(await page.innerText("#passkey-opens"),/^Opens client\.thebigwave\.net /);
    if(width===420) await page.check("#pick-browser");
    await page.fill("#port","8024");
    assert.ok(await page.isVisible("#passkey-site"));
    await page.fill("#port","8023");
    assert.ok(await page.isHidden("#passkey-site"));
    assert.ok(await page.evaluate(()=>document.querySelector("#tab-map").hidden));
    assert.deepEqual(await page.evaluate(()=>window.calls),[]);
    await page.click("#connect");
    await page.waitForFunction(()=>window.calls.some(c=>c.profile?.sign_in==="browser"));
    // The first connection saves the game, and opening it shows the other tabs.
    assert.deepEqual(await page.evaluate(()=>window.calls.map(c=>[c.new?.sign_in??null,c.pickBrowser??null])),
      [["browser",null],[null,width===420]]);
    await page.waitForFunction(()=>!document.querySelector("#tab-map").hidden);
    assert.ok(await page.evaluate(()=>window.calls.every(c=>!("passkey_site" in (c.new??c.profile)))));
    assert.equal(await page.innerText("#status"),"Complete sign-in at client.thebigwave.net in your browser.");
    assert.equal(await page.locator("#list button").count(),1);
    assert.equal(await page.locator("#empty").isVisible(),false);
    await check("tsunami.thebigwave.net",8023,"tls");
    await page.close();
  }
  console.log("Adding a game, remembered ports, first save and compact launcher passed");
} finally {
  await browser.close();
}
