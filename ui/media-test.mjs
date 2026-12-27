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
    if (predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for loopback client");
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-console-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "actions.lua");
  fs.mkdirSync(path.join(home,"media"));
  const wav=Buffer.alloc(44+3200,128);
  wav.write("RIFF",0); wav.writeUInt32LE(wav.length-8,4); wav.write("WAVEfmt ",8);
  wav.writeUInt32LE(16,16); wav.writeUInt16LE(1,20); wav.writeUInt16LE(1,22);
  wav.writeUInt32LE(8000,24); wav.writeUInt32LE(8000,28); wav.writeUInt16LE(1,32);
  wav.writeUInt16LE(8,34); wav.write("data",36); wav.writeUInt32LE(wav.length-44,40);
  for(let i=44;i<wav.length;i++) wav[i]=128+Math.round(64*Math.sin(i*Math.PI/10));
  fs.writeFileSync(path.join(home,"media","tone.wav"),wav);
  // Generate a genuine VP8 clip in Chromium without external codecs or assets.
  const studio=await browser.newPage();
  const clip=await studio.evaluate(async()=>{
    const canvas=document.createElement("canvas");
    canvas.width=64; canvas.height=48;
    const ctx=canvas.getContext("2d");
    const recorder=new MediaRecorder(canvas.captureStream(15),{mimeType:"video/webm;codecs=vp8"});
    const result=new Promise(resolve=>recorder.ondataavailable=async e=>resolve(Array.from(new Uint8Array(await e.data.arrayBuffer()))));
    recorder.start();
    for(let i=0;i<10;i++){
      ctx.fillStyle=i%2?"blue":"green";
      ctx.fillRect(0,0,64,48);
      await new Promise(resolve=>setTimeout(resolve,80));
    }
    recorder.stop();
    return result;
  });
  await studio.close();
  fs.writeFileSync(path.join(home,"media","scene.webm"),Buffer.from(clip));
  fs.writeFileSync(script,`
    local screen=Geyser.Label:new{name="screen",x=10,y=20,width=160,height=120}
    assert(loadVideoFile{name="scene.webm"})
    assert(not playVideoFile{name="scene.webm"})
    assert(not playVideoFile{name="tone.wav",key="screen"})
    assert(not playMusicFile("scene.webm"))
    tempExactMatchTrigger("video",function()
      assert(playVideoFile{name="scene.webm",key="screen",tag="test"})
    end)
    tempExactMatchTrigger("bad target",function()
      assert(playVideoFile{name="scene.webm",key="missing"})
    end)
    registerAnonymousEventHandler("sysMediaError",function(_,name,path,kind,key)
      assert(kind=="video" and key=="missing" and #getPlayingVideos()==0)
      send("missing",false)
    end)
    tempExactMatchTrigger("resume",function()
      assert(playVideoFile{name="scene.webm",key="screen"})
      assert(#getPlayingVideos()==1 and #getPausedVideos()==0)
    end)
    assert(loadSoundFile("tone.wav"))
    assert(not playMusicFile("missing.wav"))
    assert(not playSoundFile{name="tone.wav",url="https://example.invalid/"})
    registerAnonymousEventHandler("sysMediaStarted",function(_,name,path,kind,key,tag)
      if kind=="video" then
        assert(name=="scene.webm" and key=="screen" and tag=="test")
        assert(pauseVideos{tag="test"})
        assert(#getPausedVideos{key="screen"}==1 and #getPlayingVideos()==0)
        send("screening",false)
        return
      end
      if key=="compass" then return end
      if tag=="weather" then
        assert(name=="tone.wav" and kind=="sound" and getPlayingSounds{tag="weather"}[1].volume==25)
        send("weather playing",false)
        return
      end
      assert(name=="tone.wav" and kind=="sound" and key=="tone" and tag=="alerts")
      send("playing",false)
    end)
    registerAnonymousEventHandler("sysMediaFinished",function(_,name,path,kind)
      if kind=="video" then
        assert(#getPlayingVideos()==0 and stopVideos())
        send("screened",false)
        return
      end
      assert(#getPlayingSounds()==0)
      send("finished",false)
    end)
    tempExactMatchTrigger("place",function()
      assert(playSoundFile{name="tone.wav",key="compass",direction="east",loops=-1})
    end)
    tempExactMatchTrigger("mute script",function() setConfig("muteMediaAPI",true) end)
    tempExactMatchTrigger("unmute script",function() setConfig("muteMediaAPI",false) end)
    tempExactMatchTrigger("turn",function()
      assert(setMediaListener{facing=180})
    end)
    tempExactMatchTrigger("move",function()
      assert(updateSounds{key="compass",pan=100,duration=120})
    end)
    tempExactMatchTrigger("silence",function() stopSounds() end)
    tempExactMatchTrigger("start",function()
      assert(playSoundFile{name="tone.wav",key="tone",tag="alerts",volume=30})
      assert(updateSounds{key="tone",volume=20})
      assert(getPlayingSounds{key="tone"}[1].volume==20)
    end)
  `);
  let socket, diagnostics="", received="";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString());
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--home",home,"--script",script],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page=await browser.newPage({viewport:{width:1180,height:760}});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  // Tap the real stereo graph, observing decoded samples on each channel.
  await page.addInitScript(()=>{
    const AudioConstructor = window.Audio;
    window.audioClips = [];
    window.Audio = class extends AudioConstructor {
      constructor() { super(); window.audioClips.push(this); }
    };
    const create=AudioContext.prototype.createStereoPanner;
    AudioContext.prototype.createStereoPanner=function(){
      const pan=create.call(this), split=this.createChannelSplitter(2);
      pan.connect(split);
      const levels=[0,1].map(i=>{
        const analyser=this.createAnalyser();
        split.connect(analyser,i);
        const samples=new Float32Array(analyser.fftSize);
        return ()=>{
          analyser.getFloatTimeDomainData(samples);
          return Math.max(...samples);
        };
      });
      window.louder=side=>levels[side]()>0.05 && levels[1-side]()<0.005;
      return pan;
    };
  });
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  await page.click("#line");
  const response=page.waitForResponse(r=>r.url().includes("/audio?id="));
  socket.write("start\r\n");
  const audio=await response;
  assert.equal(audio.status(),200);
  assert.deepEqual(await audio.body(),wav);
  assert.equal((await page.request.get(audio.url())).status(),401);
  await until(()=>received.includes("finished\r\n"));
  assert.ok(received.includes("playing\r\n"));
  // Script mute must not affect MSP. It must apply to a new Lua
  // video, then follow setting changes on an already playing sound.
  socket.write("mute script\r\n");
  socket.write(Buffer.from([255,251,90]));
  socket.write("!!SOUND(tone.wav V=25 T=Weather)\r\n");
  await until(()=>received.includes("weather playing\r\n") && received.split("finished\r\n").length===3);
  assert.equal(await page.getByText("!!SOUND", {exact:false}).count(),0);
  assert.equal(await page.evaluate(()=>window.audioClips.at(-1).muted), false);
  socket.write("video\r\n");
  const video=page.locator('.label[data-name="screen"] video');
  await video.waitFor();
  await until(()=>received.includes("screening\r\n"));
  assert.equal(await video.evaluate(v=>v.videoWidth),64);
  assert.equal(await video.evaluate(v=>v.muted),true);
  socket.write("unmute script\r\n");
  await page.waitForFunction(()=>document.querySelector("video")?.muted===false);
  await page.waitForFunction(()=>document.querySelector("video")?.paused);
  socket.write("resume\r\n");
  await until(()=>received.includes("screened\r\n"));
  await video.waitFor({state:"detached"});
  socket.write("bad target\r\n");
  await until(()=>received.includes("missing\r\n"));
  socket.write("place\r\n");
  await page.waitForFunction(()=>window.louder?.(1));
  socket.write("mute script\r\n");
  await page.waitForFunction(()=>window.audioClips.at(-1)?.muted);
  await page.waitForFunction(()=>!window.louder(1));
  socket.write("unmute script\r\n");
  await page.waitForFunction(()=>window.louder(1));
  socket.write("turn\r\n");
  await page.waitForFunction(()=>window.louder(0));
  socket.write("move\r\n");
  await page.waitForFunction(()=>window.louder(1));
  socket.write("silence\r\n");
  await page.waitForFunction(()=>!window.louder(1));
  assert.deepEqual(errors,[]);
  console.log("Authenticated WAV fetch, listener rotation, stereo output, negotiated MSP, WebM label playback, pause, resume and Lua completion passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
