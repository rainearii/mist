import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  for (const width of [880,420]) {
    const page = await browser.newPage({viewport:{width,height:width===880 ? 710 : 540}});
    page.setDefaultTimeout(5000);
    page.on("dialog", dialog => dialog.accept());
    await page.addInitScript(() => {
      // One credential per profile, host, port and transport, as on Windows.
      const key = s => [s.name,s.host,s.port,s.transport].join("|");
      window.profiles = [{name:"Old",host:"old.example",port:443,transport:"tls",sign_in:"saved"},
        {name:"Pass",host:"pass.example",port:4000,transport:"tls",sign_in:"browser",passkey_site:"https://play.example/"},
        {name:"Key",host:"ssh.example",port:22,transport:"ssh",user:"pilot"}];
      window.store = {"Old|old.example|443|tls":"Mira","Old|slow.example|443|tls":"Slow"};
      window.calls = [];
      window.supported = true;
      window.__TAURI_INTERNALS__ = {invoke: async (name,args) => {
        if (name === "profiles") return structuredClone(window.profiles);
        if (name === "sessions") return {};
        if (name === "profile_opened") return window.opened ?? false;
        if (name === "saved_login" && args.server.host === "slow.example") await new Promise(done => { window.answerSlow = done; });
        if (name === "saved_login") return {supported:window.supported,name:window.store[key(args.server)] ?? null};
        if (name === "portable_data" || name === "requested_profile") return null;
        if (["save_login","forget_login","update_profile","connect"].includes(name)) window.calls.push([name,args]);
        if (name === "save_login") {
          if (window.refuse) throw "Windows refused the password.";
          window.store[key(args.server)] = args.login;
        }
        if (name === "forget_login") delete window.store[key(args.server)];
        if (name === "update_profile") {
          window.profiles = window.profiles.filter(p => p.name !== args.old?.name);
          if (args.new) window.profiles.push(args.new);
          if (window.locked) throw "The profile was saved, but its login could not be updated.";
          return structuredClone(window.profiles);
        }
        return [];
      }};
    });
    await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
    const calls = () => page.evaluate(() => window.calls.splice(0));
    const names = list => list.map(call => call[0]);
    const open = async name => {
      if (width === 420) await page.click("#profiles-toggle");
      if (name) await page.locator("#list button").filter({hasText:name}).click();
      else await page.click("#add");
    };
    const offered = () => page.evaluate(() => [...document.querySelectorAll("#sign-in option")]
      .filter(o => !o.hidden).map(o => o.value));

    // A saved login connects without asking for the password again.
    await open("Old");
    await page.getByText("Saved for Mira.").waitFor();
    assert.equal(await page.inputValue("#sign-in"),"saved");
    assert.equal(await page.inputValue("#login-name"),"Mira");
    assert.equal(await page.inputValue("#login-password"),"");
    await page.click("#connect");
    await page.waitForFunction(() => window.calls.length === 1);
    let made = await calls();
    assert.deepEqual([made[0][0],made[0][1].profile.sign_in],["connect","saved"]);
    assert.ok(!("pickBrowser" in made[0][1]));

    // Another server has no login, so the form asks for one.
    await page.click("#tab-connection");
    await page.fill("#host","other.example");
    await page.waitForFunction(() => document.querySelector("#login-password").required);
    await page.click("#connect");
    assert.deepEqual(await calls(),[]);
    await page.fill("#host","old.example");
    await page.getByText("Saved for Mira.").waitFor();
    // A late answer about an earlier host does not replace the current one.
    await page.fill("#host","slow.example");
    await page.waitForFunction(() => window.answerSlow);
    await page.fill("#host","old.example");
    await page.getByText("Saved for Mira.").waitFor();
    await page.evaluate(() => new Promise(done => { window.answerSlow(); setTimeout(done,50); }));
    assert.ok(await page.getByText("Saved for Mira.").isVisible());
    // Another name for the same server needs its own password.
    await page.fill("#login-name","Tarn");
    assert.ok(await page.evaluate(() => document.querySelector("#login-password").required));
    await page.click("#login-forget");
    await page.getByText("Password forgotten.").waitFor();
    assert.deepEqual(names(await calls()),["forget_login"]);
    assert.ok(await page.isHidden("#login-forget"));

    // SSH signs in with a key and offers none of this.
    await open("Key");
    assert.ok(await page.isHidden("#sign-in-label"));
    assert.ok(await page.isHidden("#saved-login"));

    // A new Telnet game needs the warning ticked, and is saved before its password.
    await open(null);
    assert.equal(await page.inputValue("#sign-in"),"typed");
    assert.deepEqual(await offered(),["typed","saved","browser"]);
    await page.fill("#name","New");
    await page.fill("#host","new.example");
    await page.selectOption("#transport","tcp");
    assert.deepEqual(await offered(),["typed","saved"]);
    await page.selectOption("#sign-in","saved");
    await page.fill("#login-name","Mira");
    await page.fill("#login-password","secret words");
    assert.ok(await page.isVisible("#login-plain"));
    await page.click("#connect");
    assert.deepEqual(await calls(),[]);
    await page.check("#login-plain");
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    // A password Windows did not keep must not open the game without it.
    await page.evaluate(() => { window.refuse = true; });
    await page.click("#connect");
    await page.getByText("Windows refused the password.").waitFor();
    assert.deepEqual(names(await calls()),["update_profile","save_login"]);
    assert.equal(await page.inputValue("#login-password"),"");
    await page.evaluate(() => { window.refuse = false; });
    await page.fill("#login-password","secret words");
    await page.check("#login-plain");
    await page.click("#connect");
    await page.waitForFunction(() => window.calls.some(c => c[0] === "connect"));
    made = await calls();
    assert.deepEqual(names(made),["update_profile","save_login","connect"]);
    assert.deepEqual(made[1][1],{server:{name:"New",host:"new.example",port:23,transport:"tcp"},
      login:"Mira",password:"secret words",unencrypted:true});
    assert.ok(!JSON.stringify([made[0],made[2]]).includes("secret"));
    assert.equal(await page.inputValue("#login-password"),"");
    // Opening the game once brings its other settings.
    await page.waitForFunction(() => !document.querySelector("#tab-scripts").hidden);

    // Where nothing can keep a password, only typing is left.
    await page.evaluate(() => { window.supported = false; });
    await open(null);
    await page.waitForFunction(() => document.querySelector("#sign-in option[value=saved]").hidden);
    assert.deepEqual(await offered(),["typed","browser"]);

    // Another game signs in at the site that the player typed, and the form names it.
    await page.fill("#name","Web");
    await page.fill("#host","web.example");
    assert.ok(await page.isHidden("#passkey-site"));
    await page.selectOption("#sign-in","browser");
    await page.waitForSelector("#passkey-site:focus");
    const site = page.getByLabel("Sign-in site"), opens = () => page.innerText("#passkey-opens");
    assert.match(await opens(),/^The game’s website tells you this address/);
    await page.click("#connect");
    assert.deepEqual(await calls(),[]);
    await site.fill("signin.web.example:8443/mist");
    assert.match(await opens(),/^Opens signin\.web\.example:8443 in your browser .*M\*st cannot reconnect by itself this way\.$/);
    assert.equal(await page.isVisible("#pick-browser"),false);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await page.click("#connect");
    await page.waitForFunction(() => window.calls.some(c => c[0] === "connect"));
    made = await calls();
    assert.deepEqual(names(made),["update_profile","connect"]);
    assert.deepEqual([made[1][1].profile.sign_in,made[1][1].profile.passkey_site,made[1][1].pickBrowser],
      ["browser","signin.web.example:8443/mist",false]);
    assert.equal(await page.innerText("#status"),"Complete sign-in at signin.web.example:8443 in your browser.");

    // A saved site stays with its server. Coming back restores it.
    await open("Pass");
    assert.deepEqual([await page.inputValue("#sign-in"),await site.inputValue()],["browser","https://play.example/"]);
    for (const [id,other,own] of [["host","other.example","pass.example"],["port","4001","4000"]]) {
      await page.fill("#" + id,other);
      assert.equal(await site.inputValue(),"");
      await page.click("#connect");
      assert.deepEqual(await calls(),[]);
      await page.fill("#" + id,own);
      assert.equal(await site.inputValue(),"https://play.example/");
    }
    // The player's own new address is kept.
    await site.fill("https://new.example/");
    await page.fill("#host","other.example");
    assert.equal(await site.inputValue(),"https://new.example/");
    await open("Pass");
    await page.selectOption("#transport","tcp");
    assert.equal(await page.inputValue("#sign-in"),"typed");
    assert.ok(await page.isHidden("#passkey-site"));
    await page.selectOption("#transport","tls");
    assert.equal(await page.inputValue("#sign-in"),"typed");
    await page.click("#connect");
    await page.waitForFunction(() => window.calls.some(c => c[0] === "connect"));
    made = await calls();
    assert.ok(!("passkey_site" in made[0][1].profile));
    // A login that could not follow its profile is an error, and the list shows the change.
    await page.evaluate(() => { window.locked = true; });
    await open("Pass");
    await page.fill("#name","Passed");
    await page.click("#save");
    await page.getByText("its login could not be updated").waitFor();
    assert.equal(await page.locator("#list button").filter({hasText:"Passed"}).count(),1);
    assert.equal(await page.inputValue("#name"),"Passed");
    await page.evaluate(() => document.querySelector("#forget").click());
    await page.waitForFunction(() => window.calls.length === 2);
    await page.waitForFunction(() => !document.querySelector("#list").textContent.includes("Pass"));
    await page.evaluate(() => { window.locked = false; window.calls.length = 0; });

    await page.close();
  }
  console.log("Saved login, Telnet consent, refused storage, sign-in sites and choices passed");
} finally {
  await browser.close();
}
