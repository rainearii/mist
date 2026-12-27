// The webview never sees a pairing secret. Access changes require their own
// explicit action, independent of saving unrelated display preferences.
namespace McpSettings {
  type Bridge = { program:string; args:string[] };
  type Status = { supported:boolean; source:"off"|"local"|"device"|"cli"|"tailscale"; lua:boolean;
    port:number|null; remember:boolean; error:string|null; peer?:string|null;
    /** The profile that the start command was for, if it is not this one. */
    launch?:string|null;
    /** Runs the bridge of this installation. */
    command?:Bridge|null;
    /** Only in the answer to the first request after the dialog opens. */
    devices?:{ installed:boolean; running:boolean; own:string|null; list:{address:string; name:string|null}[] } };
  const dialog = document.getElementById("display") as HTMLDialogElement;
  const element = (id:string) => document.getElementById("mcp-"+id)!;
  const mode = element("mode") as HTMLSelectElement;
  const start = element("start") as HTMLButtonElement;
  const stop = element("stop") as HTMLButtonElement;
  const port = element("port") as HTMLInputElement;
  const peer = element("peer") as HTMLSelectElement;
  const remember = element("remember") as HTMLInputElement;
  const app = element("app") as HTMLSelectElement;
  const confirmation = element("confirm") as HTMLInputElement;
  let sequence = 0;
  let busy = false;
  let active = false;
  let command:Bridge|null = null;
  let devices:Status["devices"];
  const DEFAULT_PORT = "47652";
  const windows = (path:string) => /^([a-z]:|\\\\)/i.test(path);
  /** One word for a shell: PowerShell and cmd for a Windows path, otherwise sh. */
  function quoted(word:string) {
    if (/^[\w./:\\+-]+$/.test(word) && (windows(word) || !word.includes("\\"))) return word;
    if (!windows(word)) return `'${word.replaceAll("'",String.raw`'\'`+"'")}'`;
    // Both shells know double quotes, but in them PowerShell still reads these characters.
    // Only its own single quotes are safe then, and cmd has no equivalent.
    return /[$`“”„]/.test(word) ? `'${word.replace(/['‘’‚‛]/g,"$&$&")}'` : `"${word}"`;
  }
  /** What the player copies for the chosen assistant. */
  function setup({program,args}:Bridge) {
    if (app.value==="desktop") return JSON.stringify({mcpServers:{mist:{command:program,args}}},null,2);
    const line = [program,...args].map(quoted).join(" ");
    // The quotes stop PowerShell from swallowing the dashes when the assistant is a script, as npm installs it.
    return (app.value==="claude" ? 'claude mcp add --scope user mist "--" ' : app.value==="codex" ? 'codex mcp add mist "--" ' : "")+line;
  }
  function showDevices(data:Status) {
    devices = data.devices ?? devices;
    const list = [...devices?.list ?? []];
    if (data.peer && !list.some(d=>d.address===data.peer)) list.push({address:data.peer,name:null});
    peer.length = 1;
    for (const d of list) peer.add(new Option(d.name ? `${d.name.replace(/\.$/,"")} (${d.address})` : d.address,d.address));
    element("devices").textContent = !devices ? "" : MenuLanguage.text(
      !devices.installed ? "Tailscale is not installed on this computer. You need it for an assistant on another device." :
      !devices.running ? "Tailscale is not running. Start it to use an assistant on another device." :
      !devices.list.length ? "No other device is paired yet. See “Pair another device” below." : "");
    const program = !command?.args.includes("--terminal") ? "mist-client" :
      windows(command.program) ? ".\\mist.exe --terminal" : "./mist --terminal";
    element("pair").textContent = program+" --mcp-pair ASSISTANT_IP generate";
    element("import").textContent = `mist-client --mcp-pair ${devices?.own ?? "PLAYER_IP"} import`;
  }
  function update() {
    const lua = mode.value === "lua";
    element("warning").hidden = !lua;
    const remote = peer.value !== "";
    const valid = remote || /^\d{1,5}$/.test(port.value) && +port.value > 0 && +port.value <= 65535;
    start.disabled = busy || !valid || (lua && confirmation.value !== "LUA");
    stop.disabled = busy;
    start.textContent = MenuLanguage.text(!active ? "Start MCP" : remote ? "Apply" : "Apply and rotate key");
    for (const id of ["local-port","trust-local"]) element(id).hidden = remote;
    for (const id of ["trust-device","where-device"]) element(id).hidden = !remote;
    element("paste-terminal").hidden = app.value!=="claude" && app.value!=="codex";
    for (const id of ["desktop","other"]) element("paste-"+id).hidden = app.value!==id;
    const local = command ?? {program:"mist-client",args:["--mcp-bridge"]};
    element("command").textContent = setup(
      remote ? {program:"mist-client",args:["--mcp-bridge","--tailscale",devices?.own ?? "PLAYER_IP"]} :
      valid && +port.value !== +DEFAULT_PORT ? {...local,args:[...local.args,"--port",String(+port.value)]} : local);
    element("copy").textContent = MenuLanguage.text("Copy");
  }
  function render(data:Status) {
    active = data.source !== "off";
    command = data.command ?? null;
    const cli = data.source === "tailscale" || data.source === "cli";
    const access = MenuLanguage.text(data.lua ? "Lua enabled" : "Read only");
    element("state").textContent = !active ? MenuLanguage.text("MCP is off") :
      (data.peer ? "Tailscale "+data.peer : MenuLanguage.text("Local port")+" "+data.port)+" · "+access;
    element("origin").textContent = MenuLanguage.text(cli ? "Enabled by the launch command. Stopping disconnects the assistant for this launch." :
      data.peer ? "Only this paired device can connect. Use the MCP buttons to change access." :
      data.supported ? "Only connections from this PC are accepted. Use the MCP buttons to change access." :
      "Open this game from the M*st launcher to use MCP.");
    element("launch").textContent = data.launch ? MenuLanguage.text("The start command was for “{name}”. It gives no access to this profile.").replace("{name}",()=>data.launch!) : "";
    showDevices(data);
    peer.value = data.peer ?? "";
    port.value = String(data.port || DEFAULT_PORT);
    mode.value = data.lua ? "lua" : "read";
    confirmation.value = "";
    remember.checked = data.remember;
    element("controls").hidden = start.hidden = cli || !data.supported;
    stop.hidden = !active && !data.remember;
    element("result").textContent = data.error || "";
  }
  async function request(enabled?:boolean) {
    if (!dialog.open || !current || current.secret || !connected || current.replay) return;
    const id = ++sequence;
    const generation = current.profileGeneration;
    busy = true;
    update();
    element("result").textContent = "";
    const lua = enabled && mode.value === "lua";
    const settings = enabled === undefined ? undefined : {enabled,lua:!!lua,port:enabled && !peer.value ? +port.value : +DEFAULT_PORT,
      remember:enabled && remember.checked,peer:enabled && peer.value || undefined};
    element("controls").inert = true;
    try {
      const response = await fetch("/mcp-settings",{method:"POST",headers:{...auth,"Content-Type":"application/json"},
        body:JSON.stringify({generation,settings,confirmation:lua ? confirmation.value : undefined}),signal:AbortSignal.timeout(16000)});
      if (!response.ok) throw Error(response.status===409 ? await response.text() : MenuLanguage.text("Reopen preferences to check MCP status."));
      const data:Status = await response.json();
      if (id===sequence && current?.profileGeneration===generation) render(data);
    } catch (error) {
      if (id===sequence) {
        element("state").textContent = MenuLanguage.text("Could not confirm access");
        element("result").textContent = error instanceof Error ? error.message : MenuLanguage.text("Reopen preferences to check MCP status.");
      }
    } finally {
      if (id===sequence) {
        element("controls").inert = busy = false;
        confirmation.value = "";
        update();
      }
    }
  }
  start.onclick = () => void request(true);
  stop.onclick = () => void request(false);
  port.oninput = confirmation.oninput = app.onchange = update;
  element("copy").onclick = async () => {
    try {
      await navigator.clipboard.writeText(element("command").textContent!);
      element("copy").textContent = MenuLanguage.text("Copied");
    } catch {
      // The text is there to copy by hand.
      getSelection()?.selectAllChildren(element("command"));
    }
  };
  // Lua is confirmed for one assistant at a time.
  peer.onchange = mode.onchange = () => { confirmation.value = ""; update(); };
  for (const input of [port,confirmation]) input.onkeydown = e=>{ if (e.key==="Enter") e.preventDefault(); };
  new MutationObserver(()=>{
    sequence++;
    confirmation.value = "";
    if (!dialog.open) return;
    element("state").textContent = MenuLanguage.text("Checking access…");
    element("origin").textContent = element("launch").textContent = element("result").textContent = "";
    start.hidden = stop.hidden = element("controls").hidden = true;
    if (current?.replay) element("state").textContent = MenuLanguage.text("MCP is unavailable during replay.");
    else void request();
  }).observe(dialog,{attributes:true,attributeFilter:["open"]});
}
