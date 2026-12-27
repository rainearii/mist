import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  for (const width of [880,420]) {
    const page = await browser.newPage({viewport:{width,height:width===880 ? 710 : 540}});
    page.setDefaultTimeout(5000);
    page.on("dialog", dialog => dialog.accept());
    await page.addInitScript(() => {
      const key = (profile,p) => [profile,p.kind,p.host,p.port].join("|");
      window.profiles = [
        {name:"Direct",host:"game.example",port:443,transport:"tls"},
        {name:"Hidden",host:"game.example",port:23,transport:"tcp",
          proxy:{kind:"socks5",host:"proxy.example",port:1080,login:true}}];
      window.store = {"Hidden|socks5|proxy.example|1080":"Mira"};
      window.pins = {"game.example:443":"AA:BB:CC"};
      window.calls = [];
      window.supported = true;
      window.__TAURI_INTERNALS__ = {invoke: async (name,args) => {
        if (name === "profiles") return structuredClone(window.profiles);
        if (name === "sessions") return {};
        if (name === "profile_opened") return false;
        if (name === "saved_login") return {supported:window.supported,name:null};
        if (name === "saved_proxy_login") return window.store[key(args.profile,args.proxy)] ?? null;
        if (name === "trusted_certificate") return window.pins[args.host + ":" + args.port] ?? null;
        if (name === "portable_data" || name === "requested_profile") return null;
        if (["save_proxy_login","forget_certificate","update_profile","connect"].includes(name)) window.calls.push([name,args]);
        if (name === "save_proxy_login") {
          if (window.refuse) throw "Windows refused the password.";
          window.store[key(args.profile,args.proxy)] = args.login;
        }
        if (name === "forget_certificate") delete window.pins[args.host + ":" + args.port];
        if (name === "update_profile") {
          window.profiles = window.profiles.filter(p => p.name !== args.old?.name);
          if (args.new) window.profiles.push(args.new);
          return structuredClone(window.profiles);
        }
        return [];
      }};
    });
    await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
    const calls = () => page.evaluate(() => window.calls.splice(0));
    const open = async name => {
      if (width === 420) await page.click("#profiles-toggle");
      await page.locator("#list button").filter({hasText:name}).click();
    };
    const advanced = () => page.click("#advanced summary");

    // The trusted certificate of this server can be seen and removed.
    await open("Direct");
    assert.ok(await page.isHidden("#proxy-kind"));
    await advanced();
    await page.getByText("AA:BB:CC").waitFor();
    await page.click("#certificate-forget");
    await page.getByText("Trusted certificate removed.").waitFor();
    assert.deepEqual(await calls(),[["forget_certificate",{host:"game.example",port:443}]]);
    assert.ok(await page.isHidden("#trusted-certificate"));

    // Without a proxy the profile says nothing about one.
    assert.ok(await page.isHidden("#proxy-host"));
    await page.click("#connect");
    await page.waitForFunction(() => window.calls.length === 1);
    assert.ok(!("proxy" in (await calls())[0][1].profile));

    // A chosen proxy needs an address, even while the section is closed.
    await page.selectOption("#proxy-kind","http");
    assert.equal(await page.inputValue("#proxy-port"),"8080");
    await page.getByText("never goes around the proxy").waitFor();
    await advanced();
    await page.click("#connect");
    assert.deepEqual(await calls(),[]);
    assert.ok(await page.isVisible("#proxy-host"));
    await page.fill("#proxy-host","corp.example");
    await page.click("#connect");
    await page.waitForFunction(() => window.calls.length === 1);
    assert.deepEqual((await calls())[0][1].profile.proxy,{kind:"http",host:"corp.example",port:8080});

    // Its password goes to the credential store only, and must arrive there first.
    await page.check("#proxy-login");
    await page.waitForFunction(() => document.querySelector("#proxy-password").required);
    await page.fill("#proxy-user","robin");
    await page.fill("#proxy-password","secret words");
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await page.evaluate(() => { window.refuse = true; });
    await page.click("#connect");
    await page.getByText("Windows refused the password.").waitFor();
    assert.deepEqual((await calls()).map(c => c[0]),["update_profile","save_proxy_login"]);
    assert.equal(await page.inputValue("#proxy-password"),"");
    await page.evaluate(() => { window.refuse = false; });
    await page.fill("#proxy-password","secret words");
    await page.click("#connect");
    await page.waitForFunction(() => window.calls.some(c => c[0] === "connect"));
    const made = await calls();
    const proxy = {kind:"http",host:"corp.example",port:8080,login:true};
    assert.deepEqual(made.map(c => c[0]),["update_profile","save_proxy_login","connect"]);
    assert.deepEqual(made[1][1],{profile:"Direct",proxy,login:"robin",password:"secret words"});
    assert.deepEqual(made[2][1].profile.proxy,proxy);
    assert.ok(!JSON.stringify([made[0],made[2]]).includes("secret"));

    // A saved proxy is shown at once and connects without asking again.
    await open("Hidden");
    await page.getByText("Saved for Mira.").waitFor();
    assert.equal(await page.inputValue("#proxy-host"),"proxy.example");
    await page.click("#connect");
    await page.waitForFunction(() => window.calls.length === 1);
    assert.equal((await calls())[0][0],"connect");
    // Another proxy has no login yet.
    await page.fill("#proxy-port","1081");
    await page.waitForFunction(() => document.querySelector("#proxy-password").required);
    await page.click("#connect");
    assert.deepEqual(await calls(),[]);
    await page.close();
  }
  console.log("Proxy settings, proxy password and trusted certificate checks passed");
} finally {
  await browser.close();
}
