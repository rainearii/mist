// The launcher window: the list of game profiles and the form that edits one.
//
// It keeps no files itself. invoke() calls the commands in desktop/src, which
// check, save and start profiles. saved holds the profiles as last read,
// current the one in the form and states what became of each game: poll() asks
// for that every 1.2 seconds. run() does one action at a time and shows its
// error in the status line.
//
// Order below: server fields, saved logins, scripts, tabs, the form, saving and
// connecting, snapshots, profile requests and polling, file pickers, web links, updates,
// world and preset import, the automation editor, map preview, shortcuts.
"use strict";
const byId = id => document.getElementById(id);
const invoke = (name, args) => window.__TAURI_INTERNALS__.invoke(name, args);
const fields = ["name", "host", "port", "transport", "user", "subsystem",
  "map", "room", "automation", "history", "character", "encoding", "transcript", "wrap_width"];
let saved = [], current = null, states = {}, busy = false;
function status(text, error = false) {
  byId("status").textContent = text;
  byId("status").classList.toggle("error", error);
}
const defaultPorts = {tls:443, tcp:23, ssh:22};
const hostName = () => byId("host").value.trim().toLowerCase();
// The listed game that filled in the form, until its address is changed.
let listed = null;
function showListing(game) {
  listed = game;
  for (const row of byId("found").querySelectorAll(".game")) {
    row.setAttribute("aria-current", String(row.dataset.id === game?.id));
  }
}
function countedPlayers(count, said) {
  if (!Number.isInteger(count)) return "";
  return count + (count === 1 ? " player" : " players") + (said ? ", by the game’s own count" : "");
}
function information() {
  const listing = listed?.host === hostName() ? listed : null;
  byId("listing").hidden = !listing || Boolean(listing.slug);
  byId("index-game").hidden = !listing?.slug;
  // Under a listing stands what its owner sent in, and the player count of MUIndex.
  byId("game-tip").hidden = Boolean(listing && !listing.slug);
  if (listing) {
    byId("title").textContent = listing.name;
    byId("game-about").textContent = listing.about;
    if (listing.slug) return;
    byId("listing-badge").hidden = !listing.picture;
    if (listing.picture) byId("listing-badge").src = listing.picture;
    byId("listing-site").textContent = listing.website + " ↗";
    const players = countedPlayers(listing.players, listing.playersSaid);
    byId("listing-players").hidden = !players;
    byId("listing-players").firstElementChild.textContent = players;
    return;
  }
  byId("title").textContent = current?.name || "Getting started";
  byId("game-about").textContent = current
    ? "Choose Connect to open the game. Save remembers any changes to this profile."
    : "A MUD is a multiplayer game you play by typing commands. Enter the server address and port from the game’s website above.";
}
// Names from elsewhere may have what a folder name cannot, such as "Star Wars: Dawn". Rust checks again.
function folderName(text) {
  let name = text.replace(/[\/\\:<>"|?*\p{C}]+/gu, " ").replace(/\s+/g, " ").replace(/^[\s-]+|[\s.]+$/g, "");
  if (/^(con|prn|aux|nul|conin\$|conout\$|com[0-9¹²³]|lpt[0-9¹²³])( *\.|$)/i.test(name)) name = "Game " + name;
  // Rust allows 120 bytes, and a number may follow.
  while (new TextEncoder().encode(name).length > 100) name = [...name].slice(0, -1).join("").replace(/[\s.]+$/, "");
  return name;
}
function freshProfileName(base) {
  let name = base;
  for (let i = 2; saved.some(p => p.name.toLowerCase() === name.toLowerCase()); i++) name = base + " " + i;
  return name;
}
let endpointHost, endpointMode;
const remembered = new Map();
function resetEndpoints() {
  remembered.clear();
  endpointHost = hostName();
  endpointMode = byId("transport").value;
}
function updateEndpoint() {
  const mode = byId("transport").value, port = byId("port"), subsystem = byId("subsystem");
  if (hostName() !== endpointHost) remembered.clear();
  // Returning to a transport restores what was entered for it.
  if (endpointMode !== mode) {
    remembered.set(endpointMode, {port:port.value, subsystem:subsystem.value});
    const previous = remembered.get(mode);
    port.value = previous?.port || defaultPorts[mode];
    subsystem.value = previous?.subsystem ?? "";
  }
  endpointMode = mode;
  endpointHost = hostName();
  siteFollowsServer();
  transport();
}

const signIn = byId("sign-in");
// loginName is undefined until the credential store has answered.
let loginRequest = 0, loginStore = false, loginProblem = null, loginName;
const onWindows = /Windows/i.test(navigator.userAgent);
function loginServer(profile) {
  const {name, host, port, transport} = profile;
  return {name, host, port, transport};
}
function draftServer() {
  return {name:byId("name").value.trim(), host:byId("host").value.trim(),
    port:Number(byId("port").value), transport:byId("transport").value};
}
// The client knows the sign-in site of this game. Other games need theirs typed.
const siteBuiltIn = ({host, port}) => host.toLowerCase() === "tsunami.thebigwave.net" && port === 8023;
// The site that the browser opens, or "" while it is not a web address. Rust checks the rest.
function siteHost(profile) {
  if (siteBuiltIn(profile)) return "client.thebigwave.net";
  const text = profile.passkey_site?.trim() ?? "";
  try { return new URL(text.includes("://") ? text : "https://" + text).host; }
  catch { return ""; }
}
// A saved site belongs to its server. Another address needs its own, and going back restores it.
function siteFollowsServer() {
  const kept = current?.passkey_site, field = byId("passkey-site"), draft = draftServer();
  if (!kept) return;
  const same = draft.host.toLowerCase() === current.host.toLowerCase() &&
    draft.port === current.port && draft.transport === current.transport;
  if (same) field.value ||= kept;
  else if (field.value === kept) field.value = "";
}
function siteChoices(browser) {
  const server = draftServer(), typed = browser && !siteBuiltIn(server);
  byId("browser-login").hidden = !browser;
  byId("passkey-site-row").hidden = !typed;
  byId("passkey-site").required = typed;
  const host = siteHost({...server, passkey_site:byId("passkey-site").value});
  byId("passkey-opens").textContent = host
    ? "Opens " + host + " in your browser to sign in, and again each time you reconnect. M*st cannot reconnect by itself this way."
    : "The game’s website tells you this address, if the game offers it.";
}
// Offer only what works for this server, and fall back to typing.
function signInChoices() {
  const mode = byId("transport").value;
  byId("sign-in-label").hidden = mode === "ssh";
  const offered = {saved:loginStore && mode !== "ssh", browser:mode === "tls" && ["","UTF-8"].includes(byId("encoding").value)};
  for (const option of signIn.options) {
    if (option.value === "typed") continue;
    option.hidden = option.disabled = !offered[option.value];
    if (option.disabled && option.selected) signIn.value = "typed";
  }
  const saving = signIn.value === "saved" && mode !== "ssh";
  byId("saved-login").hidden = !saving;
  siteChoices(signIn.value === "browser");
  byId("login-plain-row").hidden = mode !== "tcp";
  byId("login-forget").hidden = !loginName;
  byId("login-status").textContent = loginProblem ?? (loginName ? "Saved for " + loginName + "." : "");
  byId("login-password").placeholder = loginName ? "Saved · type to replace" : "";
  // Nothing saved yet, or a replacement was started.
  const needed = saving && (loginName === null || Boolean(byId("login-password").value) ||
    loginName !== undefined && byId("login-name").value.trim() !== loginName);
  byId("login-name").required = byId("login-password").required = needed;
  byId("login-plain").required = needed && mode === "tcp";
}
async function readLogin() {
  const request = ++loginRequest, server = draftServer();
  let view = null;
  try { view = await invoke("saved_login", {server}); }
  catch (error) { if (request === loginRequest) status(String(error), true); }
  if (request !== loginRequest) return;
  loginStore = view?.supported ?? loginStore;
  loginProblem = view?.problem ?? null;
  if (view?.place) for (const place of document.querySelectorAll(".login-place")) place.textContent = view.place;
  loginName = view?.name ?? null;
  if (loginName && !byId("login-name").value) byId("login-name").value = loginName;
  signInChoices();
  proxyChoices();
}
// proxyName is undefined until the credential store has answered.
let proxyRequest = 0, proxyName;
function draftProxy() {
  const kind = byId("proxy-kind").value;
  if (!kind) return null;
  return {kind, host:byId("proxy-host").value.trim(), port:Number(byId("proxy-port").value),
    ...(byId("proxy-login").checked ? {login:true} : {})};
}
function proxyChoices() {
  const used = Boolean(byId("proxy-kind").value), login = byId("proxy-login");
  byId("proxy-settings").hidden = !used;
  byId("proxy-host").required = byId("proxy-port").required = used;
  // A profile from another computer can still turn its login off.
  byId("proxy-login-row").hidden = !loginStore && !login.checked;
  const saving = used && login.checked && loginStore;
  byId("proxy-login-fields").hidden = !saving;
  byId("proxy-login-status").textContent = proxyName ? "Saved for " + proxyName + "." : "";
  byId("proxy-password").placeholder = proxyName ? "Saved · type to replace" : "";
  const needed = saving && (proxyName === null || Boolean(byId("proxy-password").value) ||
    proxyName !== undefined && byId("proxy-user").value.trim() !== proxyName);
  byId("proxy-user").required = byId("proxy-password").required = needed;
}
async function readProxyLogin() {
  const request = ++proxyRequest, proxy = draftProxy();
  let name = null;
  try {
    if (proxy?.login) name = await invoke("saved_proxy_login", {profile:byId("name").value.trim(), proxy});
  } catch (error) { if (request === proxyRequest) status(String(error), true); }
  if (request !== proxyRequest) return;
  proxyName = name ?? null;
  if (proxyName && !byId("proxy-user").value) byId("proxy-user").value = proxyName;
  proxyChoices();
}
byId("proxy-kind").onchange = () => {
  if (byId("proxy-kind").value && !byId("proxy-port").value)
    byId("proxy-port").value = byId("proxy-kind").value === "http" ? 8080 : 1080;
  readProxyLogin();
};
for (const id of ["proxy-host", "proxy-port", "proxy-login"])
  byId(id).addEventListener("input", () => { readProxyLogin(); });
for (const id of ["proxy-user", "proxy-password"])
  byId(id).addEventListener("input", proxyChoices);
let certificateRequest = 0;
async function readCertificate() {
  const request = ++certificateRequest, {host, port, transport} = draftServer();
  let fingerprint = null;
  try {
    if (transport === "tls" && host && port) fingerprint = await invoke("trusted_certificate", {host, port});
  } catch (error) { if (request === certificateRequest) status(String(error), true); }
  if (request !== certificateRequest) return;
  byId("trusted-certificate").hidden = !fingerprint;
  byId("trusted-fingerprint").textContent = fingerprint || "";
  byId("no-certificate").hidden = transport !== "tls" || Boolean(fingerprint);
}
byId("advanced").ontoggle = () => { if (byId("advanced").open) readCertificate(); };
byId("certificate-forget").onclick = () => run(async () => {
  const {host, port} = draftServer();
  if (!confirm("Stop trusting this certificate?")) return;
  await invoke("forget_certificate", {host, port});
  await readCertificate();
  status("Trusted certificate removed.");
});
byId("port").addEventListener("input", siteFollowsServer);
// What is saved for the server in the form, after it became another one.
function readServer() {
  readLogin();
  readProxyLogin();
  if (byId("advanced").open) readCertificate();
}
for (const id of ["name", "host", "port", "transport"]) byId(id).addEventListener("input", readServer);
for (const id of ["login-name", "login-password", "passkey-site", "encoding"])
  byId(id).addEventListener("input", signInChoices);
signIn.onchange = () => {
  signInChoices();
  if (signIn.value === "saved" && !loginName) byId("login-name").focus();
  if (byId("passkey-site").required && !byId("passkey-site").value) byId("passkey-site").focus();
};
byId("login-forget").onclick = () => run(async () => {
  await invoke("forget_login", {server:draftServer()});
  byId("login-name").value = byId("login-password").value = "";
  await readLogin();
  status("Password forgotten.");
});
// The profile must be saved first, because the login belongs to it.
async function storeLogin(profile) {
  if (byId("proxy-password").required) {
    const args = {profile:profile.name, proxy:profile.proxy, login:byId("proxy-user").value.trim(),
      password:byId("proxy-password").value};
    byId("proxy-password").value = "";
    await invoke("save_proxy_login", args);
    await readProxyLogin();
  }
  if (!byId("login-password").required) return;
  const args = {server:loginServer(profile), login:byId("login-name").value.trim(),
    password:byId("login-password").value, unencrypted:byId("login-plain").checked};
  byId("login-password").value = "";
  await invoke("save_login", args);
  await readLogin();
}
function transport() {
  signInChoices();
  information();
  const mode = byId("transport").value;
  byId("ssh").hidden = mode !== "ssh";
  byId("user").required = mode === "ssh";
  byId("auth-label").hidden = mode !== "ssh";
  const direct = mode === "ssh" && byId("auth").value === "file";
  byId("identity-options").hidden = !direct;
  byId("identity").required = direct;
  byId("hint").classList.toggle("plain", mode === "tcp");
  byId("hint").textContent = {
    tls: "TLS encrypts your connection to the game.",
    tcp: "This connection is unencrypted. Others on the network can read what you type.",
    ssh: direct ? "Choose your private key. Only the file path is saved."
      : "Uses keys loaded in your local SSH agent.",
  }[mode];
}
function render() {
  byId("list").replaceChildren();
  tiles.clear();
  byId("empty").hidden = saved.length > 0;
  for (const profile of saved) {
    const button = document.createElement("button");
    button.setAttribute("aria-current", String(profile === current));
    button.textContent = profile.name;
    button.dataset.mark = Array.from(profile.name)[0].toUpperCase();
    const hint = document.createElement("small");
    hint.textContent = (states[profile.name] === null ? "Open · " : "") +
      profile.transport.toUpperCase() + " · " + profile.host + " " + profile.port;
    button.title = profile.name + "\n" + hint.textContent;
    if (states[profile.name] === null) button.dataset.open = "true";
    button.onclick = () => edit(profile);
    byId("list").append(button);
    tiles.set(profile.name, button);
    showLook(profile.name);
  }
}
// Counts up when another profile is shown, so that late answers for the last one are dropped.
let selection = 0;
// The picture and colour of each saved game, by name.
const looks = new Map(), lookRequests = new Map(), tiles = new Map();
async function loadLook({name}) {
  const request = {};
  lookRequests.set(name, request);
  const [data, colour, background] = await Promise.all(
    ["profile_icon", "profile_colour", "profile_background"].map(command => invoke(command, {name})));
  const look = {colour:typeof colour === "string" ? colour : "", layout:background === true ? "background" : "icon"};
  if (data?.byteLength) {
    const image = new Image();
    image.src = URL.createObjectURL(new Blob([data], {type:"image/png"}));
    await image.decode().then(() => { look.picture = image.src; }, () => URL.revokeObjectURL(image.src));
  }
  if (lookRequests.get(name) !== request) {
    if (look.picture) URL.revokeObjectURL(look.picture);
    return;
  }
  const old = looks.get(name)?.picture;
  looks.set(name, look);
  showLook(name);
  if (old) URL.revokeObjectURL(old);
}
// The badges of listed games, by address. find-games.js loads them.
const badges = new Map();
function showLook(name) {
  const look = looks.get(name) ?? {colour:""}, tile = tiles.get(name);
  if (tile) {
    // The player's own picture comes first, so wait until it is known whether there is one.
    const badge = looks.has(name) ? badges.get(saved.find(game => game.name === name)?.host.toLowerCase()) : null;
    const picture = look.picture ?? badge;
    tile.dataset.colour = look.colour;
    tile.dataset.picture = look.picture ? look.layout : badge ? "badge" : "";
    tile.style.setProperty("--picture", picture ? 'url("' + picture + '")' : "none");
  }
  if (name === current?.name) showCurrentLook();
}
function showCurrentLook() {
  const look = looks.get(current?.name) ?? {colour:""};
  for (const image of [byId("profile-icon"), byId("look-picture")]) {
    image.hidden = !look.picture;
    if (look.picture) image.src = look.picture;
    else image.removeAttribute("src");
  }
  byId("remove-picture").hidden = byId("picture-layout").hidden = !look.picture;
  for (const choice of document.getElementsByName("picture-layout")) choice.checked = choice.value === look.layout;
  byId("look").disabled = !current;
  byId("look-note").textContent = current
    ? "Changes show in the list at once."
    : "Save this game first. Then you can give it a picture and a colour.";
  for (const choice of document.getElementsByName("tile-colour")) choice.checked = choice.value === look.colour;
}
// Any picture that the page can show becomes a small PNG, which is all that Rust accepts.
async function pictureData(file) {
  const bitmap = await createImageBitmap(file).catch(() => { throw "M*st cannot read this picture. Try a PNG or JPEG file."; });
  const scale = Math.min(1, 512 / bitmap.width, 512 / bitmap.height);
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(bitmap.width * scale));
  canvas.height = Math.max(1, Math.round(bitmap.height * scale));
  const context = canvas.getContext("2d");
  context.imageSmoothingQuality = "high";
  context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  bitmap.close();
  const png = await new Promise(resolve => canvas.toBlob(resolve, "image/png"));
  return Array.from(new Uint8Array(await png.arrayBuffer()));
}
// One after the other, in the order chosen. The last one shows what was really saved.
let lookSaves = Promise.resolve(), waiting = 0;
function saveLook(command, change) {
  const profile = current;
  waiting++;
  lookSaves = lookSaves.then(async () => {
    try { await invoke(command, {name:profile.name, ...await change()}); }
    catch (error) { status(String(error), true); }
    if (!--waiting) await loadLook(profile).catch(() => {});
  });
}
byId("choose-picture").onclick = () => byId("picture-file").click();
byId("picture-file").onchange = event => {
  const [file] = event.target.files;
  if (file) saveLook("set_profile_icon", async () => ({image:await pictureData(file)}));
  event.target.value = "";
};
byId("remove-picture").onclick = () => saveLook("set_profile_icon", async () => ({image:null}));
for (const choice of document.getElementsByName("picture-layout")) {
  choice.onchange = () => saveLook("set_profile_background", async () => ({background:choice.value === "background"}));
}
for (const choice of document.getElementsByName("tile-colour")) {
  choice.onchange = () => saveLook("set_profile_colour", async () => ({colour:choice.value || null}));
}
function logOptions() {
  const times = byId("timestamps");
  times.disabled = !byId("transcript").value;
  if (times.disabled) times.checked = false;
}
byId("transcript").onchange = logOptions;
let trustedScript = null;
function scriptSelection(script) {
  trustedScript = script;
  byId("script-status").textContent = script ? "Trusted SHA-256 " + script.revision
    : byId("script").value.trim() ? "Review the script before saving or launching." : "";
}
byId("script").oninput = () => scriptSelection(null);
byId("script").onkeydown = event => {
  if (event.key === "Enter") {
    event.preventDefault();
    byId("review-script").click();
  }
};
byId("review-script").onclick = () => run(async () => {
  const request = selection;
  const input = byId("script").value.trim();
  scriptSelection(null);
  if (!input) return status("Choose a startup script first.",true);
  const view = await invoke("review_script",{input});
  if (request !== selection || input !== byId("script").value.trim()) return;
  const dialog = byId("script-dialog");
  byId("script-path").textContent = input;
  byId("script-digest").textContent = view.bytes + " bytes · SHA-256 " + view.script.revision;
  dialog.returnValue = "";
  const accepted = new Promise(resolve => dialog.addEventListener("close", () => resolve(dialog.returnValue === "trust"), {once:true}));
  dialog.showModal();
  if (await accepted && request === selection && input === byId("script").value.trim()) {
    scriptSelection(view.script);
    status("Script trusted. Save the connection to remember it.");
  }
});
const tabs = [byId("tab-connection"), ...document.querySelectorAll(".tabs [role=tab]")];
const optionsTab = byId("options");
// A game opened once has something to script, map and replay.
const laterTabs = ["tab-scripts", "tab-map", "tab-replay"].map(byId);
const openedProfiles = new Set();
function showLater(yes) {
  for (const tab of laterTabs) tab.hidden = !yes;
  byId("later-note").hidden = yes;
}
async function laterOptions(profile) {
  const inUse = profile && (profile.automation || profile.script || profile.map ||
    profile.room || profile.packages || profile.assets);
  showLater(Boolean(inUse) || openedProfiles.has(profile?.name));
  if (!profile || inUse || openedProfiles.has(profile.name)) return;
  if (await invoke("profile_opened", {name:profile.name})) openedProfiles.add(profile.name);
  if (profile === current) showLater(openedProfiles.has(profile.name));
}
optionsTab.onclick = () => switchTab(tabs[1], true);
optionsTab.onkeydown = event => {
  if (["ArrowLeft", "ArrowRight", "Home"].includes(event.key)) {
    event.preventDefault();
    switchTab(tabs[0], true);
  }
};
function switchTab(tab, focus = false) {
  const advanced = tab !== tabs[0];
  byId("option-tabs").hidden = !advanced;
  optionsTab.setAttribute("aria-selected", String(advanced));
  optionsTab.tabIndex = advanced ? 0 : -1;
  for (const item of tabs) {
    const active = item === tab;
    item.setAttribute("aria-selected", String(active));
    item.tabIndex = active ? 0 : -1;
    byId(item.getAttribute("aria-controls")).hidden = !active;
  }
  byId("files").scrollTop = 0;
  if (tab === tabs[0]) startupNote();
  if (focus) tab.focus();
}
tabs.forEach(tab => {
  tab.onclick = () => switchTab(tab);
  tab.onkeydown = event => {
    const shown = tabs.filter(item => !item.hidden), index = shown.indexOf(tab);
    const next = {ArrowRight:index+1, ArrowLeft:index-1, Home:0, End:shown.length-1}[event.key];
    if (next === undefined) return;
    event.preventDefault();
    switchTab(shown[(next + shown.length) % shown.length], true);
  };
});
function reveal(field) {
  const panel = field.closest("[role=tabpanel]");
  if (panel?.hidden) switchTab(byId(panel.getAttribute("aria-labelledby")));
  const details = field.closest("details");
  if (details) details.open = true;
}
byId("editor").addEventListener("invalid", event => {
  if (event.target === byId("editor").querySelector(":invalid")) reveal(event.target);
}, true);
function startupNote() {
  const choices = [
    ["automation","automation"],["script","Lua script"],
    ["map","map"],["transcript","logging"],["record","recording"]
  ].filter(([id]) => byId(id).value.trim()).map(([,label]) => label);
  if (current?.packages && !byId("skip-legacy").checked) choices.unshift("legacy packages");
  const note = byId("startup-note"), safe = byId("safe-start").checked;
  note.hidden = !choices.length && !safe;
  note.textContent = safe ? "Safe start · Scripts, triggers and packages do not run this time. You can still open and change them in the game." :
    "On connect · " + choices.join(" · ");
}
byId("editor").addEventListener("input", startupNote);

function edit(profile) {
  showProfiles(false);
  byId("map-preview").hidden = !profile?.map;
  current = profile;
  selection++;
  showListing(null);
  showCurrentLook();
  // A script can change the picture too, so read the shown game again.
  for (const item of saved) if (item === profile || !looks.has(item.name)) loadLook(item).catch(() => {});
  laterOptions(profile).catch(() => {});
  byId("editor").reset();
  clearRecentSnapshots();
  if (profile) {
    for (const id of fields) byId(id).value = profile[id] ?? "";
    byId("reconnect").checked = profile.reconnect;
    byId("open-at-start").checked = !!profile.open_at_start;
  }
  byId("identity").value = profile?.identity ?? "";
  byId("auth").value = profile?.identity ? "file" : "agent";
  byId("timestamps").checked = !!profile?.timestamps;
  byId("legacy-startup").hidden = !profile?.packages && !profile?.assets;
  byId("legacy-wrap").hidden = !profile?.wrap_width;
  byId("automatic-logs").open = !!profile?.transcript;
  byId("record-panel").open = byId("snapshot-panel").open = false;
  byId("script").value = profile?.script?.path ?? "";
  byId("script-panel").open = !!profile?.script;
  scriptSelection(profile?.script ?? null);
  logOptions();
  switchTab(tabs[0]);
  byId("logs-open").hidden = byId("preset-export").hidden = byId("forget").hidden = byId("duplicate").hidden = !profile;
  resetEndpoints();
  loginName = undefined;
  byId("login-name").value = byId("login-password").value = "";
  byId("login-plain").checked = false;
  loginStore ||= profile?.sign_in === "saved";
  const proxy = profile?.proxy;
  proxyName = undefined;
  byId("proxy-kind").value = proxy?.kind ?? "";
  byId("proxy-host").value = proxy?.host ?? "";
  byId("proxy-port").value = proxy?.port ?? "";
  byId("proxy-login").checked = !!proxy?.login;
  byId("proxy-user").value = byId("proxy-password").value = "";
  byId("advanced").open = !!proxy;
  signIn.value = profile?.sign_in ?? "typed";
  byId("passkey-site").value = profile?.passkey_site ?? "";
  transport();
  readLogin();
  readProxyLogin();
  if (byId("advanced").open) readCertificate();
  render();
  status("");
  byId(profile ? "host" : "name").focus();
}
function values() {
  const p = Object.fromEntries(fields.map(id => [id, byId(id).value.trim()]));
  // Carry legacy paths through edits to this connection only. Package
  // settings belong to the in-game manager, never to a new draft.
  const skipLegacy = byId("skip-legacy").checked;
  p.packages = skipLegacy ? "" : current?.packages ?? "";
  p.assets = skipLegacy ? "" : current?.assets ?? "";
  p.port = Number(p.port);
  p.room = p.room ? Number(p.room) : null;
  p.wrap_width = p.wrap_width ? Number(p.wrap_width) : null;
  p.timestamps = byId("timestamps").checked;
  p.lua_compat = !!current?.lua_compat;
  if (byId("script").value.trim()) {
    if (trustedScript?.path !== byId("script").value.trim()) {
      reveal(byId("script"));
      throw Error("Review the Lua startup script first.");
    }
    p.script = trustedScript;
  }
  p.reconnect = byId("reconnect").checked;
  if (byId("open-at-start").checked) p.open_at_start = true;
  if (p.transport !== "ssh" && signIn.value !== "typed") p.sign_in = signIn.value;
  if (p.sign_in === "browser" && !siteBuiltIn(p)) p.passkey_site = byId("passkey-site").value.trim();
  const proxy = draftProxy();
  if (proxy) p.proxy = proxy;
  if (p.transport !== "ssh") p.user = p.subsystem = "";
  else if (byId("auth").value === "file") {
    // "Copy as path" in Windows puts quotes around the path.
    p.identity = byId("identity").value.trim().replace(/^"(.*)"$/, "$1").trim();
    if (!p.identity || /\.pub$/i.test(p.identity)) {
      reveal(byId("identity"));
      byId("identity").focus();
      throw Error("Choose the SSH private key file. The .pub file is for the server.");
    }
  }
  return p;
}
async function run(action) {
  if (busy) return;
  busy = true;
  try { await action(); }
  catch (error) { status(String(error), true); }
  finally { busy = false; }
}
function reload() {
  return run(async () => {
    saved = await invoke("profiles");
    for (const look of looks.values()) if (look.picture) URL.revokeObjectURL(look.picture);
    looks.clear();
    edit(saved[0] ?? null);
  });
}
const copyDialog = byId("copy-dialog");
byId("duplicate").onclick = () => {
  if (!current || busy) return;
  byId("copy-form").reset();
  byId("copy-error").textContent = "";
  byId("copy-source").textContent = current.name + " · " + current.host + " " + current.port;
  byId("copy-ssh").hidden = byId("copy-ssh-note").hidden = current.transport !== "ssh";
  byId("copy-user").required = current.transport === "ssh";
  byId("copy-map-option").hidden = !current.map;
  byId("copy-map-path").textContent = current.map;
  byId("copy-warning").hidden = !current.map;
  copyDialog.showModal();
};
byId("copy-cancel").onclick = () => copyDialog.close();
copyDialog.oncancel = event => { if (busy) event.preventDefault(); };
byId("copy-form").onsubmit = event => {
  event.preventDefault();
  run(async () => {
    const settings = {
      name: byId("copy-name").value.trim(),
      user: byId("copy-user").value.trim(),
      map: byId("copy-map").checked,
      packages: false,
    };
    byId("copy-save").disabled = byId("copy-cancel").disabled = true;
    try {
      saved = await invoke("duplicate_profile", { source: current, settings });
      copyDialog.close();
      edit(saved.find(item => item.name === settings.name));
      status("Connection copied. Review the settings before connecting.");
    } catch (error) {
      byId("copy-error").textContent = String(error);
    } finally {
      byId("copy-save").disabled = byId("copy-cancel").disabled = false;
    }
  });
};
const moreGames = byId("more-games");
document.addEventListener("click", event => {
  if (!moreGames.contains(event.target) || event.target.closest("button")) moreGames.open = false;
});
moreGames.onkeydown = event => {
  if (event.key === "Escape" && moreGames.open) {
    event.stopPropagation();
    moreGames.open = false;
    moreGames.querySelector("summary").focus();
  }
};
byId("add").onclick = () => edit(null);
byId("refresh").onclick = reload;
byId("auth").onchange = transport;
byId("transport").onchange = updateEndpoint;
byId("host").oninput = updateEndpoint;
/** The profile can be saved although its login could not follow. Then the error comes with the new list. */
async function change(old, profile) {
  const before = JSON.stringify(saved);
  try {
    saved = await invoke("update_profile", { old, new: profile });
  } catch (error) {
    saved = await invoke("profiles");
    if (JSON.stringify(saved) !== before) edit(saved.find(item => item.name === profile?.name) ?? null);
    throw error;
  }
}
async function saveProfile() {
  const profile = values();
  await change(current, profile);
  const stored = saved.find(item => item.name === profile.name);
  if (!stored || stored.port !== profile.port || stored.transport !== profile.transport) {
    throw Error("Could not verify the saved server settings. Reload the list and try again.");
  }
  await storeLogin(stored);
  return stored;
}
byId("save").onclick = () => run(async () => {
  if (!byId("editor").reportValidity()) return;
  const stored = await saveProfile();
  edit(stored);
  status("Connection saved · " + stored.transport.toUpperCase() + " · " + stored.host + ":" + stored.port);
});
byId("forget").onclick = () => run(async () => {
  if (!current || !confirm("Forget this connection? Profile files will stay on disk.")) return;
  await change(current, null);
  edit(null);
  status("Connection forgotten.");
});
byId("replay").onkeydown = event => {
  if (event.key === "Enter") {
    event.preventDefault();
    byId("play-replay").click();
  }
};
byId("play-replay").onclick = () => run(async () => {
  if (!byId("name").reportValidity() || !byId("wrap_width").reportValidity()) return;
  const profile=values();
  const replay=byId("replay").value.trim();
  if (!replay) return status("Enter the absolute path to a replay file.",true);
  await invoke("connect",{profile,replay,record:null});
  states[profile.name]=null;
  render();
  status("Opening the replay in a separate window…");
  poll();
});
byId("pick-browser-row").hidden = !onWindows;
async function connectLive(profile, record, snapshot, safe) {
  const browser = profile.sign_in === "browser";
  await invoke("connect", { profile, replay: null, record, snapshot, ...(browser ? {pickBrowser: byId("pick-browser").checked} : {}), ...(safe ? {safe} : {}) });
  if (byId("record").value.trim() === record) byId("record").value = "";
  if (snapshot) byId("snapshot").value = "";
  if (safe) byId("safe-start").checked = false;
  startupNote();
  openedProfiles.add(profile.name);
  if (current?.name === profile.name) showLater(true);
  states[profile.name] = null;
  render();
  status(browser ? "Complete sign-in at " + siteHost(profile) + " in your browser." : "Opening " + profile.name + "…");
  // The game can have ended already, before this page knew that it had started.
  poll();
}
byId("editor").onsubmit = event => {
  event.preventDefault();
  run(async () => {
    const record = byId("record").value.trim() || null, safe = byId("safe-start").checked;
    let profile = values();
    // The first connection remembers the profile, and so does a new password.
    if (!current || byId("login-password").required || byId("proxy-password").required) {
      const pick = byId("pick-browser").checked;
      profile = await saveProfile();
      edit(profile);
      // Choices for this launch only are not part of the profile.
      byId("pick-browser").checked = pick;
      byId("record").value = record ?? "";
      byId("safe-start").checked = safe;
    }
    await connectLive(profile, record, undefined, safe);
  });
};
// The same limits as Connect: a login that is not saved yet is typed in the form first.
async function openMarked(profile) {
  if (profile.sign_in === "saved") {
    const login = await invoke("saved_login", {server:loginServer(profile)});
    // With a store that cannot be used now, the game window says why and the player types.
    if (login?.supported && !login.name && !login.problem) throw "Enter your password, then select Connect.";
    if (!login?.supported) profile = {...profile, sign_in:"typed"};
  }
  if (profile.proxy?.login && !await invoke("saved_proxy_login", {profile:profile.name, proxy:profile.proxy}))
    throw "Enter the proxy password, then select Connect.";
  await connectLive(profile, null);
}
// Any web page can send a link, so it only fills in the form.
function showLink({host, port}) {
  const where = host + " port " + port;
  const game = saved.find(p => p.host.toLowerCase() === host && p.port === port);
  edit(game ?? null);
  if (game) return status("A web link chose this saved game at " + where + ". Select Connect to play.");
  // A name cannot hold the colons of an IPv6 address.
  byId("name").value = freshProfileName(host.includes(":") ? "New game" : host);
  byId("host").value = host;
  byId("port").value = port;
  byId("transport").value = "tcp";
  resetEndpoints();
  transport();
  readLogin();
  status("A web link filled in " + where + ". Check that you trust it, then select Connect.");
}
// The launcher answers this once per start of the app, not once per page.
function appStart() {
  return run(async () => {
    const start = await invoke("started");
    if (start === "refused")
      return status("That web link is not a valid telnet:// address. Nothing was opened.", true);
    if (start?.link) return showLink(start.link);
    const failed = [];
    for (const name of start?.games ?? []) {
      const profile = saved.find(p => p.name === name);
      if (!profile) { failed.push([null, `There is no saved game named "${name}".`]); continue; }
      try { await openMarked(profile); }
      catch (error) { failed.push([profile, name + ": " + String(error)]); }
    }
    if (!failed.length) return;
    const first = failed.find(([profile]) => profile);
    if (first) edit(first[0]);
    status(failed.map(([, text]) => text).join("\n"), true);
  });
}
function clearRecentSnapshots() {
  const list = byId("snapshot-list");
  list.hidden = true;
  list.replaceChildren();
}
byId("name").addEventListener("input", clearRecentSnapshots);
byId("recent-snapshots").onclick = () => run(async () => {
  if (!byId("editor").reportValidity()) return;
  clearRecentSnapshots();
  const profile = values(), request = selection;
  const files = await invoke("recent_snapshots", {profile});
  if (request !== selection || profile.name !== values().name) return;
  if (!files.length) return status("No snapshots found in this profile’s snapshots folder.");
  const list = byId("snapshot-list");
  list.replaceChildren(new Option("Choose a snapshot…", ""));
  for (const path of files) list.add(new Option(path.split(/[\\/]/).pop(), path));
  list.hidden = false;
  list.onchange = () => {
    if (list.value) byId("snapshot").value = list.value;
  };
});
byId("snapshot").onkeydown = event => {
  if (event.key === "Enter") {
    event.preventDefault();
    byId("review-snapshot").click();
  }
};
byId("review-snapshot").onclick = () => run(async () => {
  if (!byId("editor").reportValidity()) return;
  const input = byId("snapshot").value.trim();
  if (!input) return status("Enter the path to a saved profile snapshot.", true);
  const request = selection;
  const profile = values();
  const record = byId("record").value.trim() || null;
  const view = await invoke("review_snapshot", {input, profile});
  if (request !== selection || input !== byId("snapshot").value.trim() ||
      JSON.stringify(profile) !== JSON.stringify(values()) || record !== (byId("record").value.trim() || null)) {
    return status("Connection details changed. Review the snapshot again.", true);
  }
  const dialog = byId("snapshot-dialog");
  byId("snapshot-destination").textContent =
    profile.name + " · " + profile.transport.toUpperCase() + " · " + profile.host + " " + profile.port;
  byId("snapshot-source").textContent = view.selection.path;
  byId("snapshot-summary").textContent =
    ["settings", "triggers", "aliases", "timers", "keys", "buttons", "scripts", "stopwatches"]
      .map(key => {
        const singular = {aliases:"alias", stopwatches:"stopwatch"}[key] ?? key.slice(0, -1);
        return view[key] + " " + (view[key] === 1 ? singular : key);
      }).join(" · ");
  const parts = byId("snapshot-parts");
  parts.querySelectorAll("label, details").forEach(row => row.remove());
  const categories = ["settings","scripts","triggers","aliases","timers","keys","buttons","stopwatches"];
  const changed = view.changed && new Set(view.changed);
  let stale = false;
  const selectChanged = byId("snapshot-changed");
  const additions = new Set(categories.filter(key => {
    const delta = view.changes?.[key];
    return key !== "settings" && changed?.has(key) && delta?.added > 0 &&
      delta.removed === 0 && delta.edited === 0 && delta.reordered === false;
  }));
  const selectAdditions = byId("snapshot-additions");
  selectAdditions.disabled = !additions.size;
  selectChanged.disabled = !changed?.size;
  byId("snapshot-comparison").textContent = !changed
    ? "Usual automation unavailable for comparison."
    : changed.size
      ? "Additions only selects whole categories with new entries and no edits, removals or reordering. Both comparison shortcuts skip settings."
      : "Automation matches the usual file. Settings are separate.";
  function selectCategories(keys) {
    for (const box of parts.querySelectorAll("input")) {
      box.checked = box.value !== "settings" && keys.has(box.value);
    }
    describe();
  }
  selectChanged.onclick = () => selectCategories(changed);
  selectAdditions.onclick = () => selectCategories(additions);
  const selected = () => Array.from(parts.querySelectorAll("input:checked"), box => box.value);
  function describe() {
    const chosen = selected();
    byId("restore-snapshot").disabled = stale || !chosen.length;
    if (stale) {
      const message = byId("snapshot-effect");
      message.classList.add("warning");
      message.textContent = "Files changed. Close and review the snapshot again.";
      return;
    }
    const empty = chosen.filter(key => !view[key] && (view.current?.[key] ?? 1) > 0 && key !== "settings");
    const effect = byId("snapshot-effect");
    const selectedRules = chosen.filter(key => key !== "settings");
    const summary = [];
    let warning = empty.length > 0;
    if (!chosen.length) summary.push("Select at least one category.");
    else if (!selectedRules.length) summary.push("No scripts or rules from the snapshot will load.");
    else {
      summary.push(chosen.length + " of " + categories.length + " categories selected.");
      const changes = selectedRules.filter(key => changed?.has(key)).map(key => view.changes?.[key]);
      if (!changed || changes.some(delta => !delta)) {
        warning = true;
        summary.push("Cannot verify which usual entries will be replaced.");
      } else if (changes.length) {
        warning ||= changes.some(delta => delta.removed || delta.edited || delta.reordered);
        const total = field => changes.reduce((n, delta) => n + delta[field], 0);
        summary.push("This session only · " + total("added") + " added · " + total("edited") +
          " edited · " + total("removed") + " omitted" + (changes.some(delta => delta.reordered) ? " · order changed" : ""));
      }
      if (empty.length) summary.push("These categories will be empty for this session — " + empty.join(", ") + ".");
    }
    effect.classList.toggle("warning", warning);
    effect.textContent = summary.join(" ");
  }
  for (const key of categories) {
    const row = document.createElement("label");
    const box = document.createElement("input");
    box.type = "checkbox";
    box.checked = true;
    box.value = key;
    const caption = key[0].toUpperCase()+key.slice(1) + (changed?.has(key) ? " (changed)" : "");
    const normal = view.current?.[key] ?? "—";
    box.setAttribute("aria-label",caption + ", snapshot " + view[key] + (normal === "—" ? "" : ", usual " + normal));
    const name = document.createElement("span");
    name.append(box,caption);
    row.append(name);
    for (const count of [normal,view[key]]) {
      const cell = document.createElement("span");
      cell.textContent = count;
      row.append(cell);
    }
    const delta = view.changes?.[key];
    if (delta && changed?.has(key)) {
      const detail = document.createElement("small");
      detail.textContent = [delta.added+" added",delta.removed+" removed",delta.edited+" edited",
        ...(delta.reordered ? ["order changed"] : [])].join(" · ");
      box.setAttribute("aria-label",box.getAttribute("aria-label")+", "+detail.textContent);
      row.append(detail);
    }
    parts.append(row);
    if (!delta || !changed?.has(key)) continue;
    const panel = document.createElement("details");
    const summary = document.createElement("summary");
    summary.textContent = "Review " + key + " by name";
    const content = document.createElement("div");
    content.setAttribute("aria-live","polite");
    panel.append(summary,content);
    parts.append(panel);
    let ticket = 0;
    panel.ontoggle = async () => {
      const turn = ++ticket;
      content.replaceChildren();
      if (!panel.open || !dialog.open) return;
      content.textContent = "Loading names…";
      const active = () => turn === ticket && panel.open && panel.isConnected && dialog.open;
      try {
        const review = await invoke("review_snapshot", {input, profile, detail:key});
        if (!active()) return;
        if (review.selection.revision !== view.selection.revision ||
            review.baseline_revision !== view.baseline_revision) {
          stale = true;
          content.replaceChildren();
          describe();
          return;
        }
        const result = review.changes?.[key];
        if (!result?.entries?.length) {
          content.textContent = "Name comparison unavailable.";
          return;
        }
        const list = document.createElement("ul");
        list.tabIndex = 0;
        list.setAttribute("aria-label","Changes to " + key);
        for (const item of result.entries) {
          const line = document.createElement("li");
          const name = document.createElement("bdi");
          name.textContent = item.name.trim() ? item.name : "(unnamed)";
          const position = n => n == null ? "—" : "#" + n;
          line.append(item.kind + " · " + position(item.usual) + " → " + position(item.snapshot) + " · ",name);
          if (item.fields?.length) line.append(" · " + item.fields.join(", "));
          list.append(line);
        }
        content.replaceChildren("Positions in usual file → snapshot",list);
        if (result.truncated) content.append("Showing the first 100 changes. Totals include all changes.");
      } catch {
        if (active()) content.textContent = "Could not load names. Close and review the snapshot again.";
      }
    };
  }
  parts.onchange = describe;
  for (const action of ["all","none"]) byId("snapshot-"+action).onclick = () => {
    for (const box of parts.querySelectorAll("input")) box.checked = action === "all";
    describe();
  };
  describe();
  dialog.returnValue = "";
  const confirmed = new Promise(resolve => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "restore"), {once:true});
  });
  dialog.showModal();
  const restore = await confirmed;
  parts.querySelectorAll("details").forEach(panel => panel.remove());
  if (restore && !stale) {
    const chosen = selected();
    if (!chosen.length) return;
    if (chosen.length !== categories.length) view.selection.scope = chosen;
    await connectLive(profile, record, view.selection);
  }
});
async function profileRequest() {
  const box = byId("request");
  const pending = await invoke("requested_profile", {available:box.hidden});
  window.pollSsh?.(pending?.ssh);
  if (!box.hidden) return;
  const request = Array.isArray(pending) ? pending : pending?.profile;
  if (!request || request.length !== 2) return;
  const [from, target] = request;
  byId("request-text").textContent = from + " asked to open " + target + ". Review its settings before connecting.";
  byId("dismiss-request").onclick = () => { box.hidden = true; };
  byId("review-profile").onclick = () => run(async () => {
    const profiles = await invoke("profiles");
    const profile = profiles.find(p => p.name === target);
    box.hidden = true;
    if (!profile) return status("This profile is no longer available.", true);
    saved = profiles;
    edit(profile);
    status("Check the settings and select Connect to open " + target + ".");
  });
  box.hidden = false;
}
// The host calls when a game started, ended or asks something. The slow timer is only in case
// a call got lost.
let polling = false, pollAgain = false;
async function poll() {
  // One at a time, so that an older answer never comes last.
  if (polling) { pollAgain = true; return; }
  polling = true;
  pollAgain = false;
  try {
    const next = await invoke("sessions");
    await profileRequest();
    for (const [name, result] of Object.entries(next)) {
      if (states[name] === null && result !== null) {
        status(result ? name + " closed." : name + " failed. Check the server, transport and file paths.", !result);
      }
    }
    if (JSON.stringify(next) !== JSON.stringify(states)) {
      states = next;
      render();
    }
  } catch (error) { status(String(error), true); }
  polling = false;
  if (pollAgain) poll();
}
function enablePickers() {
  for (const field of ["identity", "newkey", "history", "map", "automation", "record", "replay", "snapshot", "script"]) {
    const input = byId(field);
    const label = input.parentElement;
    const group = document.createElement("div");
    group.className = "file-field";
    label.replaceWith(group);
    label.htmlFor = field;
    const row = document.createElement("div");
    row.className = "file-choice";
    const button = document.createElement("button");
    button.id = "choose-" + field;
    button.type = "button";
    button.textContent = "Browse…";
    button.setAttribute("aria-label", "Browse for " + label.textContent.toLowerCase());
    row.append(input, button);
    group.append(label, row);
    button.onclick = () => run(async () => {
      const request = selection;
      let path;
      try { path = await invoke("pick_path", { field }); }
      catch (error) {
        if (field !== "newkey") throw error;
        byId("key-message").textContent = String(error);
        return;
      }
      if (field === "newkey" && !byId("key-dialog").open) return;
      if (request !== selection) return;
      if (path !== null) {
        if (field === "map") byId("map-preview").hidden = !path;
        input.value = path;
        if (field === "script") scriptSelection(null);
        status("");
      }
      input.focus();
    });
  }
}
transport();
invoke("has_picker").then(enabled => {
  if (enabled === true) { enablePickers(); byId("preset-browse").hidden = false; }
}).catch(() => {}); // Manual paths work on every platform.
Promise.all([invoke("encodings"), invoke("portable_data")]).then(([names, directory]) => {
  if (directory) {
    byId("mode").hidden = false;
    byId("mode").textContent = "Portable mode";
    enableUpdates();
    byId("mode").title = directory;
    byId("path-hint").textContent = "Paths can be relative to " + directory +
      ". Files outside that folder may be unavailable after moving.";
    byId("history").placeholder = "history.json";
    byId("record").placeholder = "New .dat file (optional)";
    byId("replay").placeholder = "Mudlet replay (.dat)";
  }
  for (const name of names) byId("encoding").add(new Option(name, name));
  return reload();
}).then(appStart).then(() => {
  addEventListener("mist-sessions", poll);
  setInterval(poll, 30000);
  return poll();
}).catch(error => status(String(error), true));

// The answer is on or off, or nothing where the system has no such setting.
async function systemSwitch(command, panel, box, change = null) {
  const message = byId(`${panel.id}-message`);
  box.disabled = true;
  message.textContent = "";
  try {
    const on = await invoke(command, {change});
    if (typeof on !== "boolean") return;
    panel.hidden = false;
    box.checked = on;
  } catch (error) {
    if (change !== null) box.checked = !change;
    message.textContent = String(error);
  } finally {
    box.disabled = false;
  }
}
byId("windows-links").hidden = !onWindows;
for (const [command, panel, box] of [["telnet_links", "web-links", "telnet-links"],
  ["debug_console", "troubleshooting", "debug-console"]]) {
  const run = change => systemSwitch(command, byId(panel), byId(box), change);
  byId(box).onchange = event => run(event.target.checked);
  run();
}

// Keep update work independent of profile editing and open game windows.
function enableUpdates() {
  const panel = byId("updates");
  panel.hidden = false;

  const actions = byId("update-actions");
  const confirm = byId("confirm-rollback");
  const confirmRestart = byId("confirm-restart");
  const restartNow = byId("restart-now");
  const message = byId("update-message");
  const check = byId("check-update");
  const install = byId("install-update");
  const rollback = byId("rollback");
  const auto = byId("auto-update");
  const removeOld = byId("remove-old");
  const autoRemove = byId("auto-remove");
  let running = false;
  let view;
  let old;
  function ask(yes) {
    confirm.hidden = !yes;
    confirmRestart.hidden = true;
    actions.hidden = yes;
  }
  function renderView() {
    check.disabled = install.disabled = running || !view?.configured;
    rollback.hidden = !view?.previous;
    rollback.disabled = running;
    auto.hidden = !view?.configured;
    auto.disabled = running;
    byId("old-versions").hidden = !old;
    removeOld.hidden = !old?.count;
    removeOld.disabled = autoRemove.disabled = running;
    autoRemove.checked = Boolean(old?.automatic);
    byId("old-size").textContent = !old?.count ? "" : old.count === 1 ?
      "1 old version uses " + size(old.bytes) + "." : old.count + " old versions use " + size(old.bytes) + ".";
    auto.textContent = view?.automatic ? "Disable automatic updates" : "Enable automatic updates";
    if (!view) return;
    byId("release").textContent = "· " + view.running;
    byId("selection").textContent = "Running release " + view.running +
      (view.running === view.selected ? "." : ". Selected release " + view.selected + ".");
    const waiting = view.running !== view.selected;
    byId("restart").hidden = !waiting;
    restartNow.hidden = !waiting && !view.available;
    restartNow.disabled = running;
    restartNow.textContent = waiting ? "Restart now" : "Apply update and restart now";
    byId("feed").textContent = view.configured ? "" : "Updates need a trusted updates.json file in the portable folder.";
    if (view.previous) rollback.textContent = "Roll back to " + view.previous;
  }
  function size(bytes) {
    const mb = bytes / 1024 / 1024;
    return mb < 1000 ? Math.ceil(mb) + " MB" : (mb / 1024).toFixed(1) + " GB";
  }
  // Removes, reads or changes what is kept. The page asks for "start" once, when it has opened.
  async function oldVersions(action) {
    if (running) return;
    running = true;
    renderView();
    const before = old;
    const asked = action !== "start" && action !== "status";
    if (asked) {
      message.classList.remove("error");
      message.textContent = action === "remove" ? "Removing old versions…" : "";
    }
    try {
      old = await invoke("old_versions", {action});
      if (action === "remove") {
        message.textContent = (before.count > old.count ? "Freed " + size(before.bytes - old.bytes) + "." : "") +
          (old.count ? " The rest is still in use. Close all games and try again." : "");
      }
    } catch (error) {
      message.classList.add("error");
      message.textContent = String(error);
    } finally {
      running = false;
      renderView();
      // The button is gone when nothing is left to remove.
      if (asked) (action === "remove" && old?.count ? removeOld : autoRemove).focus();
    }
  }
  async function update(action) {
    if (running) return;
    running = true;
    ask(false);
    renderView();
    const before = view?.selected;
    message.classList.remove("error");
    message.textContent = {enable:"Enabling automatic updates…", disable:"Disabling automatic updates…", status:"Reading release…", check:"Checking signed feed…",
      install:"Checking and installing…", rollback:"Restoring previous release…"}[action];
    try {
      view = await invoke("portable_updates", {action});
      if (action === "check") {
        message.textContent = view.available ? "Release " + view.available + " is available." : "No newer release.";
      } else if (action === "install") {
        message.textContent = before === view.selected ? "No newer release." : "Installed release " + view.selected + ".";
      } else if (action === "rollback") {
        message.textContent = "Restored release " + view.selected + ".";
      } else {
        message.textContent = "";
      }
    } catch (error) {
      message.classList.add("error");
      message.textContent = String(error);
    } finally {
      running = false;
      renderView();
    }
  }
  // Games in tabs end with this window, so the player decides first.
  async function restart(close) {
    if (running) return;
    running = true;
    ask(false);
    renderView();
    message.classList.remove("error");
    message.textContent = "Restarting…";
    let open = 0, unsaved = 0;
    try {
      [open, unsaved] = await invoke("restart", {close});
      if (open) message.textContent = "";
    } catch (error) {
      message.classList.add("error");
      message.textContent = String(error);
    } finally {
      running = false;
      renderView();
    }
    if (!open) return;
    byId("restart-games").textContent = (open === 1 ? "1 game is open in a tab." : open + " games are open in tabs.") +
      " Restarting closes " + (open === 1 ? "it" : "them") + "." +
      (!unsaved ? "" : open === 1 ? " Changes in Files are not saved." :
        " Changes in Files are not saved in " + unsaved + " of them.");
    ask(true);
    confirm.hidden = true;
    confirmRestart.hidden = false;
    byId("cancel-restart").focus();
  }
  restartNow.onclick = async () => {
    if (view.running === view.selected) await update("install");
    if (view.running !== view.selected) await restart(false);
  };
  byId("cancel-restart").onclick = () => {
    ask(false);
    restartNow.focus();
  };
  byId("close-restart").onclick = () => restart(true);
  auto.onclick = () => update(view.automatic ? "disable" : "enable");
  removeOld.onclick = () => oldVersions("remove");
  autoRemove.onchange = () => oldVersions(autoRemove.checked ? "enable" : "disable");
  check.onclick = () => update("check");
  install.onclick = () => update("install").then(() => oldVersions("status"));
  rollback.onclick = () => {
    ask(true);
    byId("cancel-rollback").focus();
  };
  byId("cancel-rollback").onclick = () => {
    ask(false);
    rollback.focus();
  };
  byId("restore").onclick = () => update("rollback").then(() => oldVersions("status"));
  panel.ontoggle = () => {
    if (panel.open) update("status").then(() => oldVersions("status"));
    else ask(false);
  };
  // The start can add a release to go back to, so read the state again.
  update("status").then(() => oldVersions("start")).then(() => update("status"));
}

// A world can contain credentials and executable code. Project just three
// attributes into a draft. Only the reviewed endpoint crosses the IPC boundary.
function worldDraft(bytes) {
  const {xml} = AutomationEditor.decodeMush(bytes);
  const root = AutomationEditor.parseMushXml(xml);
  const worlds = [...root.children].filter(node => node.nodeName === "world" && !node.namespaceURI);
  if (root.nodeName !== "muclient" || worlds.length !== 1)
    throw Error("Choose a MUSHclient file containing one world.");
  const world = worlds[0];
  const host = world.getAttribute("site")?.trim() || "";
  const port = world.getAttribute("port")?.trim() || "";
  // Disallow URL credentials, paths and schemes even in preview. The server
  // preset importer performs the final hostname and IP checks on save.
  const hostname = host.replace(/\.$/,"").split(".").every(label =>
    /^[a-z0-9-]{1,63}$/i.test(label) && !label.startsWith("-") && !label.endsWith("-"));
  const ipv6 = /^[a-f0-9.:]+$/i.test(host) && host.includes(":") && new URL("http://["+host+"]/").hostname;
  if (host.length > 255 || (!hostname && !ipv6)
      || !/^\d+$/.test(port) || Number(port) < 1 || Number(port) > 65535)
    throw Error("Expected a server hostname or IP address and a port from 1 to 65535.");
  let base = world.getAttribute("name")?.trim() || "";
  if (!base || /[\p{Cc}\p{Cf}\\/:*?"<>|]|^--|\.$/u.test(base) || new TextEncoder().encode(base).length > 110)
    base = "Imported world";
  return {name:freshProfileName(base),host,port:Number(port)};
}

const worldDialog = byId("world-dialog");
const worldFile = byId("world-file");
function clearWorldReview() {
  byId("world-review").hidden = byId("world-save").disabled = true;
  byId("world-error").textContent = "";
  for (const field of ["name","host","port","mode"]) byId("world-"+field).value = "";
}
byId("world-import").onclick = () => {
  if (busy) return;
  clearWorldReview();
  worldDialog.showModal();
};
byId("world-cancel").onclick = () => worldDialog.close();
worldDialog.oncancel = event => { if (busy) event.preventDefault(); };
worldDialog.onclose = () => {
  worldFile.value = "";
  clearWorldReview();
};
worldFile.onchange = async () => {
  clearWorldReview();
  const file = worldFile.files[0];
  if (!file) return;
  if (file.size > AutomationEditor.mushLimit) {
    byId("world-error").textContent = "Choose a world up to 2 MiB.";
    return;
  }
  try {
    const bytes = await file.arrayBuffer();
    if (!worldDialog.open || worldFile.files[0] !== file) return;
    const draft = worldDraft(bytes);
    for (const [field,value] of Object.entries(draft)) byId("world-"+field).value = value;
    byId("world-review").hidden = byId("world-save").disabled = false;
  } catch {
    if (worldFile.files[0] === file)
      byId("world-error").textContent = "Could not read a single MUSHclient world with a valid server and port.";
  }
};
byId("world-form").onsubmit = event => {
  event.preventDefault();
  if (byId("world-review").hidden) return;
  const name = byId("world-name").value.trim();
  const preset = {version:1,host:byId("world-host").value.trim(),port:Number(byId("world-port").value),
    transport:byId("world-mode").value};
  run(async () => {
    const controls = [...event.target.elements];
    controls.forEach(control => control.disabled = true);
    try {
      saved = await invoke("import_preset",{name,user:"",preset});
      worldDialog.close();
      edit(saved.find(profile => profile.name === name));
      status("World connection saved. Review settings before connecting.");
    } catch (error) {
      byId("world-error").textContent = String(error);
    } finally {
      controls.forEach(control => control.disabled = false);
    }
  });
};

// Review the exact endpoint to be saved. Never reopen the preset at confirmation.
const presetDialog = byId("preset-dialog");
let exportSource = null, reviewedServer = null;
function endpoint(server) {
  return server.transport.toUpperCase() + " · " + server.host + " · port " + server.port;
}
function openPreset(source) {
  if (busy) return;
  exportSource = source;
  reviewedServer = null;
  byId("preset-form").reset();
  byId("preset-error").textContent = "";
  byId("preset-title").textContent = source ? "Export saved server" : "Import server";
  byId("preset-note").textContent = source ?
    "Shares the saved host, port and transport only. Choose a new file. Private server addresses may be sensitive." :
    "Review a server preset and choose a new profile name. Importing saves the address without connecting.";
  byId("preset-summary").textContent = source ? endpoint(source) : "";
  byId("preset-review").hidden = true;
  byId("preset-location").hidden = false;
  byId("preset-name").required = byId("preset-user").required = false;
  byId("preset-action").textContent = source ? "Export" : "Review";
  presetDialog.showModal();
}
byId("preset-import").onclick = () => openPreset(null);
byId("preset-export").onclick = () => { if (current) openPreset(current); };
byId("preset-cancel").onclick = () => presetDialog.close();
presetDialog.oncancel = event => { if (busy) event.preventDefault(); };
function presetAction(action) {
  return run(async () => {
    byId("preset-error").textContent = "";
    const buttons = presetDialog.querySelectorAll("button");
    buttons.forEach(button => button.disabled = true);
    try { await action(); }
    catch (error) { byId("preset-error").textContent = String(error); }
    finally { buttons.forEach(button => button.disabled = false); }
  });
}
byId("preset-browse").onclick = () => presetAction(async () => {
  const path = await invoke("pick_path", {field:exportSource ? "export" : "import"});
  if (path !== null) byId("preset-path").value = path;
  byId("preset-path").focus();
});
byId("preset-form").onsubmit = event => {
  event.preventDefault();
  presetAction(async () => {
    const path = byId("preset-path").value.trim();
    if (exportSource) {
      await invoke("export_preset", {path, source:exportSource});
      presetDialog.close();
      status("Server preset saved to " + path);
    } else if (!reviewedServer) {
      reviewedServer = await invoke("review_preset", {path});
      const mode = reviewedServer.transport;
      byId("preset-summary").textContent = endpoint(reviewedServer);
      byId("preset-hint").classList.toggle("plain", mode === "tcp");
      byId("preset-hint").textContent = {
        tcp:"Unencrypted connection. Do not send passwords.",
        tls:"Check that you trust this address before connecting.",
        ssh:"Choose your SSH agent or private key file after importing.",
      }[mode];
      byId("preset-location").hidden = true;
      byId("preset-review").hidden = false;
      byId("preset-name").required = true;
      byId("preset-ssh").hidden = mode !== "ssh";
      byId("preset-user").required = mode === "ssh";
      byId("preset-action").textContent = "Save connection";
      byId("preset-name").focus();
    } else {
      const name = byId("preset-name").value.trim();
      const user = byId("preset-user").value.trim();
      saved = await invoke("import_preset", {name, user, preset:reviewedServer});
      presetDialog.close();
      edit(saved.find(profile => profile.name === name));
      status("Server imported. Review settings before connecting.");
    }
  });
};

byId("edit-automation").onclick = () => {
  const path = byId("automation").value.trim();
  if (!path) {
    status("Choose an existing automation file or enter a new .json path.", true);
    byId("automation").focus();
    return;
  }
  AutomationEditor.open(path, invoke);
};

// An offline inspection never starts the game or updates the source map.
const mapDialog = byId("map-dialog"), mapQuery = byId("map-query");
const roomOptions = byId("map-results"), mapSummary = byId("map-summary");
let mapRequest=0, mapSource=null;
function clearMapReview() {
  ++mapRequest;
  roomOptions.replaceChildren();
  byId("map-location").disabled = byId("map-pick").disabled = true;
  mapSummary.textContent="";
}
byId("map").addEventListener("input",()=>{
  byId("map-preview").hidden = !byId("map").value.trim();
  clearMapReview();
});
mapDialog.onclose=clearMapReview;
mapQuery.oninput=clearMapReview;
byId("map-cancel").onclick=()=>mapDialog.close();
byId("map-preview").onclick=()=>{
  mapSource={input:byId("map").value.trim(),profile:byId("name").value.trim(),generation:selection};
  byId("map-filename").textContent=mapSource.input;
  mapQuery.value=byId("room").value;
  mapDialog.showModal();
  byId("map-search").requestSubmit();
};
byId("map-search").onsubmit=async event=>{
  event.preventDefault();
  clearMapReview();
  const request=mapRequest;
  mapSummary.textContent="Reading map…";
  try {
    const {input,profile}=mapSource;
    const view=await invoke("inspect_map",{input,profile,query:mapQuery.value.trim()});
    if (request!==mapRequest || !mapDialog.open) return;
    mapSummary.textContent=view.format.toUpperCase()+" · "+view.rooms+" rooms · "+view.areas+" areas · "+
      (view.player ? "Saved room #"+view.player : "No saved room")+" · "+view.rows.length+" of "+view.matches+" matches";
    for (const row of view.rows) {
      const title="#"+row.id+"  "+(row.name||"Unnamed")+" · "+(row.area||"No area")+" ("+row.coordinates.join(", ")+")";
      roomOptions.add(new Option(title,String(row.id)));
    }
    if (view.rows.length) roomOptions.selectedIndex=0;
    byId("map-pick").disabled=!view.rows.length;
    byId("map-location").disabled=false;
  } catch(error) {
    if (request===mapRequest) mapSummary.textContent=String(error);
  }
};
function applyLocation(value) {
  if (mapSource.generation!==selection || mapSource.input!==byId("map").value.trim() ||
      mapSource.profile!==byId("name").value.trim()) {
    clearMapReview();
    mapSummary.textContent="Profile changed. Reopen the map preview.";
    return;
  }
  byId("room").value=value;
  mapDialog.close();
}
byId("map-location").onclick=()=>applyLocation("");
byId("map-pick").onclick=()=>{if (roomOptions.value) applyLocation(roomOptions.value);};

const profilesToggle = byId("profiles-toggle");
function showProfiles(open) {
  profilesToggle.setAttribute("aria-expanded", String(open));
  byId("profiles").classList.toggle("expanded", open);
  byId("editor").inert = open;
}
profilesToggle.onclick = () => showProfiles(profilesToggle.getAttribute("aria-expanded") !== "true");
matchMedia("(max-width:740px)").addEventListener("change", () => showProfiles(false));
document.addEventListener("keydown", event => {
  if (event.key === "Escape" && !event.defaultPrevented && byId("editor").inert && !document.querySelector("dialog[open]")) {
    showProfiles(false);
    profilesToggle.focus();
  }
});
document.addEventListener("keydown", event => {
  if (!event.ctrlKey || event.altKey || event.shiftKey || document.querySelector("dialog[open]")) return;
  const tab = tabs[Number(event.key)-1];
  if (tab && !tab.hidden) {
    event.preventDefault();
    showProfiles(false);
    switchTab(tab, true);
  } else if (event.key === "s" || event.key === "Enter") {
    event.preventDefault();
    if (!byId("editor").inert && !busy && !event.repeat) byId(event.key === "s" ? "save" : "connect").click();
  }
});
// Tab goes from the last control to the first and back. By itself it stops outside the page, where a screen reader is silent.
document.addEventListener("keydown", event => {
  if (event.key !== "Tab" || event.ctrlKey || event.altKey || event.metaKey || event.defaultPrevented) return;
  const active = document.activeElement;
  const root = active.closest("dialog:modal") ?? document.body;
  const stops = [...root.querySelectorAll("*")].filter(item => item.tabIndex >= 0 && !item.matches(":disabled") &&
    !item.closest("[inert]") && item.checkVisibility({visibilityProperty:true}));
  // The browser also stops at a text that scrolls and has no control in it.
  const scrolls = item => item.scrollHeight > item.clientHeight && /auto|scroll/.test(getComputedStyle(item).overflowY);
  const end = event.shiftKey ? stops[0] : stops.at(-1);
  if (active !== end || [...root.querySelectorAll("*")].some(item => scrolls(item) && !stops.some(stop => item.contains(stop)) &&
      end.compareDocumentPosition(item) & (event.shiftKey ? Node.DOCUMENT_POSITION_PRECEDING : Node.DOCUMENT_POSITION_FOLLOWING))) return;
  event.preventDefault();
  (event.shiftKey ? stops.at(-1) : stops[0]).focus();
});
{
  // A game can change it too, so it is read again whenever the player comes back to this window.
  const box = byId("screen-reader");
  let choices = 0;
  const check = async () => {
    const before = choices;
    try {
      const on = await invoke("reader");
      if (before === choices) box.checked = on === true;
    } catch { /* The next check may succeed. */ }
  };
  box.onchange = async () => {
    choices++;
    try { await invoke("set_reader", {on:box.checked}); }
    catch (error) { box.checked = !box.checked; status(String(error), true); }
    // A check that began meanwhile may have read the old choice.
    choices++;
  };
  addEventListener("focus", check);
  check();
}
