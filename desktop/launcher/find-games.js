// The "Find games" tab: games whose owners asked to be listed with M*st, and the games of
// MUIndex (https://mu-index.com, CC BY 4.0), which is asked when the player opens the tab.
// Choosing one fills in the form. Nothing is saved or opened until the player does that.
"use strict";
{
  const gameTabs = [byId("my-games"), byId("find-games")], found = byId("found"), search = byId("find-search");
  const language = byId("find-language"), indexAddress = "https://mu-index.com/api/games";
  const key = "mist.favorites", indexKey = "mist.favorites.muindex", languageKey = "mist.find-language";
  let games = [], favorites = new Set(), indexed = [], indexFavorites = [], asked = 0, chosen = 0, typed = 0, loading = null, unsaved = false;
  for (const place of [byId("editor"), search]) place.addEventListener("input", () => { typed++; });
  // MUIndex is another program, so one odd entry must not take the others away.
  const proper = game => [game?.id, game?.slug, game?.name].every(value => typeof value === "string") &&
    /^[\w-]{1,100}$/.test(game.id) && /^[a-z0-9-]{1,200}$/.test(game.slug) && /\S/.test(game.name) && game.name.length <= 200;
  function readFavorites() {
    try { favorites = new Set(JSON.parse(localStorage.getItem(key)) ?? []); } catch { /* Storage is optional. */ }
    // Kept whole, because MUIndex may be out of reach, or the game not in the chosen language.
    try { indexFavorites = (JSON.parse(localStorage.getItem(indexKey)) ?? []).filter(proper); } catch { /* Storage is optional. */ }
  }
  readFavorites();
  // The language the player chose last. Before that the one of the system, if MUIndex has games in it.
  let guessed = false;
  {
    let wanted = null;
    try { wanted = localStorage.getItem(languageKey); } catch { /* Storage is optional. */ }
    if (wanted === null) {
      try { wanted = new Intl.DisplayNames(["en"], {type:"language"}).of(new Intl.Locale(navigator.language).language); } catch { wanted = "English"; }
      guessed = wanted !== "English";
    }
    selectLanguage(wanted);
  }
  function selectLanguage(value) {
    if (![...language.options].some(option => option.value === value)) language.add(new Option(value));
    language.value = value;
  }

  function showTab(tab, focus = false) {
    for (const item of gameTabs) {
      const active = item === tab;
      item.setAttribute("aria-selected", String(active));
      item.tabIndex = active ? 0 : -1;
      byId(item.getAttribute("aria-controls")).hidden = !active;
    }
    if (focus) tab.focus();
    if (tab === gameTabs[1] && !asked) loadIndex();
  }
  for (const [index, tab] of gameTabs.entries()) {
    tab.onclick = () => showTab(tab);
    tab.onkeydown = event => {
      if (!["ArrowLeft", "ArrowRight"].includes(event.key) || gameTabs[1].hidden) return;
      event.preventDefault();
      showTab(gameTabs[1 - index], true);
    };
  }

  function choose(game, row) {
    if (busy) return;
    chosen++;
    const mode = game.tls ? "tls" : "tcp";
    const own = saved.find(p => p.host.toLowerCase() === game.host && p.port === game.port && p.transport === mode);
    edit(own ?? null);
    if (!own) {
      byId("name").value = freshProfileName(folderName(game.name) || folderName(game.host) || "New game");
      byId("host").value = game.host;
      byId("port").value = game.port;
      byId("transport").value = mode;
      resetEndpoints();
      readLogin();
    }
    showListing(game);
    transport();
    status(own ? "You saved this game as “" + own.name + "”." : "");
    // In a narrow window the form now covers the list.
    if (row.checkVisibility()) row.focus();
  }

  function favorite(game) {
    const on = !favorites.has(game.id);
    // Another window of M*st may have changed them since. What could not be saved is only here.
    if (!unsaved) readFavorites();
    if (on) favorites.add(game.id);
    else favorites.delete(game.id);
    if (game.slug) {
      indexFavorites = indexFavorites.filter(item => item.id !== game.id);
      if (on) indexFavorites.push({id:game.id, slug:game.slug, name:game.name, language:game.language});
    }
    try {
      localStorage.setItem(key, JSON.stringify([...favorites]));
      localStorage.setItem(indexKey, JSON.stringify(indexFavorites));
      unsaved = false;
    } catch { unsaved = true; }
    list();
    found.querySelector('.star[data-id="' + game.id + '"]')?.focus();
  }

  // A game without a badge gets one like the tiles of the player's own games. The colour comes from
  // the game's id, so it stays the same when the list changes.
  const colours = ["teal", "purple", "green", "orange", "blue", "red"];
  function plainBadge(game) {
    const badge = document.createElement("span"), name = document.createElement("span");
    badge.className = "plain-badge";
    badge.setAttribute("aria-hidden", "true"); // The name follows as text.
    badge.dataset.mark = (game.name.match(/[\p{L}\p{N}]/u)?.[0] ?? "?").toUpperCase();
    badge.dataset.colour = colours[[...game.id].reduce((sum, letter) => sum * 31 + letter.charCodeAt(0) >>> 0, 0) % colours.length];
    name.textContent = game.name;
    badge.append(name);
    return badge;
  }
  function rowFor(game) {
    const row = document.createElement("div"), button = document.createElement("button");
    const name = document.createElement("b"), details = document.createElement("small");
    const flag = document.createElement("span"), side = document.createElement("div");
    const star = document.createElement("button"), on = favorites.has(game.id);
    button.type = star.type = "button";
    button.className = "game";
    star.className = "star";
    button.dataset.id = star.dataset.id = game.id;
    button.setAttribute("aria-current", String(listed?.id === game.id));
    if (game.picture) {
      const badge = document.createElement("img");
      badge.alt = "";
      badge.width = 240;
      badge.height = 60;
      badge.src = game.picture;
      button.append(badge);
    } else button.append(plainBadge(game));
    name.textContent = game.name;
    details.textContent = [game.language, countedPlayers(game.players)].filter(Boolean).join(" · ");
    button.append(name, details);
    button.onclick = () => game.slug ? chooseIndexed(game, button) : choose(game, button);
    star.textContent = on ? "★" : "☆";
    star.title = "Favorite";
    star.setAttribute("aria-label", "Favorite: " + game.name);
    star.setAttribute("aria-pressed", String(on));
    star.onclick = () => favorite(game);
    // Beside the badge and never on it: the badge is the game's own.
    flag.className = "flag";
    const mark = document.createElement("i");
    mark.textContent = "*";
    if (game.slug) {
      flag.classList.add("index-flag");
      flag.append("mu", mark, "index");
      flag.setAttribute("role", "img");
      flag.setAttribute("aria-label", "MUIndex");
      flag.title = "Provided by MUIndex";
    } else {
      const rust = document.createElement("span");
      rust.textContent = "st";
      flag.append("M", mark, rust);
      flag.title = "Curated by M*st";
    }
    side.append(flag, star);
    row.append(button, side);
    return row;
  }
  function list() {
    const words = search.value.toLowerCase().split(/\s+/);
    // A game listed with M*st is shown once, with what its owner sent in.
    const own = new Set(games.map(game => plainName(game.name))), loaded = new Set(indexed.map(game => game.id));
    const others = [...indexed, ...indexFavorites.filter(game => !loaded.has(game.id))].filter(game => !own.has(plainName(game.name)));
    const hits = [...games, ...others].filter(game => {
      const text = [game.name, game.about, game.language, game.host].join(" ").toLowerCase();
      return words.every(word => text.includes(word));
    });
    found.replaceChildren();
    const groups = [["Favorites", game => favorites.has(game.id)],
      ["Listed with M*st", game => !favorites.has(game.id) && !game.slug],
      ["More games", game => !favorites.has(game.id) && game.slug]];
    for (const [title, wanted] of groups) {
      const group = hits.filter(wanted);
      if (!group.length) continue;
      const heading = document.createElement("h3");
      heading.textContent = title;
      found.append(heading, ...group.map(rowFor));
    }
    byId("found-none").textContent = hits.length ? "" : "No game matches.";
  }

  const plainName = name => name.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

  // `cancel`, an AbortSignal, ends it early.
  async function ask(path, cancel, again = true) {
    const stop = new AbortController(), end = () => stop.abort(), timer = setTimeout(end, 15000);
    if (cancel?.aborted) end();
    cancel?.addEventListener("abort", end);
    try {
      const answer = await fetch(indexAddress + path, {credentials:"omit", referrerPolicy:"no-referrer", signal:stop.signal})
        .catch(error => { if (!again || stop.signal.aborted) throw error; });
      if (answer?.ok) return JSON.parse(await textOf(answer));
      if (answer && (answer.status !== 429 || !again)) throw Error("MUIndex answered with error " + answer.status);
    } finally {
      clearTimeout(timer);
      cancel?.removeEventListener("abort", end);
    }
    // Too many questions at once, for it allows two a second, or the connection failed for a moment.
    await new Promise(resolve => setTimeout(resolve, 2500));
    return ask(path, cancel, false);
  }
  // Their longest answer has 0.4 MB. A compressed one could be small and still fill the memory.
  async function textOf(answer) {
    const reader = answer.body.getReader(), decoder = new TextDecoder();
    let text = "", size = 0;
    for (;;) {
      const {done, value} = await reader.read();
      if (done) return text + decoder.decode();
      size += value.length;
      if (size > 5e6) {
        reader.cancel().catch(() => {});
        throw Error("The answer of MUIndex is too long");
      }
      text += decoder.decode(value, {stream:true});
    }
  }
  // Complete answers are kept for an hour, for every window, so that MUIndex is not asked again for the same.
  const answersKey = "mist.muindex-answers", hour = 3600 * 1000;
  function savedAnswers() {
    try {
      const now = Date.now();
      return Object.fromEntries(Object.entries(JSON.parse(localStorage.getItem(answersKey)) ?? {})
        .filter(([, answer]) => answer.at <= now && now - answer.at < hour && Array.isArray(answer.games)));
    } catch { return {}; }
  }
  function saveAnswer(question, games, facets) {
    const facet = Array.isArray(facets) ? facets.filter(facet => facet?.key === "language") : [];
    try { localStorage.setItem(answersKey, JSON.stringify({...savedAnswers(), [question]:{at:Date.now(), games, facets:facet}})); }
    catch { /* Storage is optional. */ }
  }
  // Adds the games to `all` page by page, so that those stay if a later question fails.
  async function askAll(wanted, all, cancel, {more = "", keep = () => true} = {}) {
    const question = (wanted ?? "") + more, before = savedAnswers()[question], complete = [];
    if (before) {
      if (!more) addLanguages(before.facets);
      all.push(...before.games.filter(proper).filter(keep));
      return all;
    }
    const lastWeek = Date.now() - 7 * 24 * 3600 * 1000;
    let offset = 0;
    // At most 10 pages: their list has 3 today.
    for (let page = 0; page < 10; page++) {
      const answer = await ask("?limit=500&offset=" + offset + (wanted ? "&language=" + encodeURIComponent(wanted) : "") + more, cancel);
      if (!more) addLanguages(answer.facets);
      offset += answer.games.length;
      const games = answer.games.slice(0, 500).filter(game => proper(game) && Date.parse(game.lastReachableAt) > lastWeek)
        .map(game => ({id:game.id, slug:game.slug, name:game.name, players:Number.isInteger(game.playersNow) ? game.playersNow : null,
          said:game.playersNowState === "declared", language:wanted === "~unknown" ? "" : wanted, codebase:game.codebase}));
      complete.push(...games);
      all.push(...games.filter(keep));
      if (!answer.games.length || offset >= answer.total) {
        saveAnswer(question, complete, answer.facets);
        break;
      }
    }
    return all;
  }
  // A game may state several: "English, German". It counts for each of them and is no choice of its own.
  const eachOf = value => value.split(/[,;/]/).map(part => part.trim()).filter(Boolean);
  let several = [];
  function addLanguages(facets) {
    const facet = Array.isArray(facets) ? facets.find(facet => facet?.key === "language") : null;
    const values = (Array.isArray(facet?.values) ? facet.values : []).filter(item => typeof item?.value === "string" && !item.unknown);
    const known = new Set([...language.options].map(option => option.value)), counts = new Map();
    several = values.map(item => item.value).filter(value => eachOf(value).length > 1);
    for (const {value, count} of values) for (const part of eachOf(value)) counts.set(part, (counts.get(part) ?? 0) + count);
    // One game alone is mostly a typing mistake.
    for (const [value, count] of counts) if (count > 1 && !known.has(value)) language.add(new Option(value));
  }
  async function askLanguage(wanted, all, cancel) {
    await askAll(wanted, all, cancel);
    // Two are enough today, and MUIndex allows only a few questions at once.
    if (wanted) for (const value of several.filter(value => eachOf(value).includes(wanted)).slice(0, 2)) await askAll(value, all, cancel);
  }
  async function loadIndex() {
    const turn = ++asked, all = [];
    let wanted = language.value, failed = false;
    loading?.abort();
    loading = new AbortController();
    const cancel = loading.signal;
    byId("index-retry").hidden = true;
    byId("index-status").textContent = "Loading more games from MUIndex…";
    indexed = [];
    list();
    try {
      await askLanguage(wanted, all, cancel);
      if (turn !== asked) return;
      if (guessed && !all.length) {
        language.selectedOptions[0].remove();
        language.value = wanted = "English";
        await askLanguage(wanted, all, cancel);
      }
      // Two thirds of the games state no language. Their name shows the ones that are surely in another,
      // unless the chosen language is written in such letters too.
      const foreign = game => /[^\p{Script=Latin}\P{L}]/u.test(game.name);
      if (wanted) {
        const either = wanted !== "English" && all.some(foreign);
        await askAll("~unknown", all, cancel, {keep:game => either || !foreign(game)});
      }
    } catch { failed = true; }
    if (turn !== asked) return;
    guessed &&= failed;
    // Among hundreds that state none, the few games in another language than English come first.
    const last = game => wanted && wanted !== "English" && !game.language;
    indexed = all.sort((a, b) => last(a) - last(b) || (b.players ?? -1) - (a.players ?? -1) || a.name.localeCompare(b.name));
    byId("index-status").textContent = !failed ? "" : all.length ? "Some games from MUIndex could not be loaded."
      : "The games from MUIndex could not be loaded.";
    byId("index-retry").hidden = !failed;
    countOwn(all);
    // The ones in another language are looked up by name: a few, for MUIndex allows two questions a second.
    if (!failed) for (const game of games.filter(game => !game.page).slice(0, 3)) {
      countOwn(await askAll(null, [], cancel, {more:"&q=" + encodeURIComponent(game.name)}).catch(() => []));
      if (turn !== asked) return;
    }
  }
  // A game listed with M*st gets its count from MUIndex. It keeps it when the player looks at another language.
  function countOwn(entries) {
    for (const game of games) {
      const entry = entries.find(item => plainName(item.name) === plainName(game.name));
      if (entry) Object.assign(game, {players:entry.players, playersSaid:entry.said, page:entry.slug});
    }
    // The player may be in the list already.
    const at = found.contains(document.activeElement) ? document.activeElement : null;
    list();
    if (at) found.querySelector("." + at.className + '[data-id="' + at.dataset.id + '"]')?.focus();
    if (listed?.page) information();
  }
  // The list has no addresses, so the chosen game is asked for.
  async function chooseIndexed(game, row) {
    if (busy) return;
    const turn = ++chosen, shown = selection, before = typed, notice = "Looking up " + game.name + "…";
    // The player may have gone on to another game, or typed or searched, while the answer was on its way.
    const late = () => {
      if (turn === chosen && shown === selection && before === typed && !busy) return false;
      if (turn === chosen && byId("status").textContent === notice) status("");
      return true;
    };
    status(notice);
    try {
      const full = await ask("/" + encodeURIComponent(game.id));
      if (late()) return;
      const plain = full.endpoints.filter(place => place.kind === "telnet" && /^[a-z0-9.:-]+$/i.test(place.host) && place.port > 0 && place.port < 65536);
      const place = plain.find(item => item.tlsMeasured) ?? plain.find(item => item.state === "active") ?? plain[0];
      if (!place) return status("MUIndex has no address for " + game.name + " that M*st can use.", true);
      const field = name => full.fields?.[name]?.value;
      // Many say 1 there, for yes.
      const said = ["tls", "ssl"].map(name => Number(field(name))).find(port => Number.isInteger(port) && port > 1 && port < 65536 && port !== place.port);
      choose({...game, host:place.host.toLowerCase(), port:place.port, tls:place.tlsMeasured,
        about:[full.tagline ?? full.description, field("genre"), field("subgenre"), field("language"), full.codebase,
          countedPlayers(full.playersNow, full.playersNowState === "declared")].filter(Boolean).join(" · ")}, row);
      const tls = byId("index-tls");
      tls.hidden = place.tlsMeasured || !said;
      tls.textContent = "Use TLS port " + said;
      tls.title = "The game says it has this port. Nobody has tested it.";
      tls.onclick = () => {
        byId("transport").value = "tls";
        byId("port").value = said;
        resetEndpoints();
        siteFollowsServer();
        transport();
        readServer();
        tls.hidden = true;
      };
    } catch {
      if (!late()) status("MUIndex could not be reached for the address of " + game.name + ".", true);
    }
  }

  async function picture(game) {
    const data = await invoke("listed_badge", {id:game.id});
    if (!data?.byteLength) return;
    const image = new Image();
    image.src = URL.createObjectURL(new Blob([data], {type:"image/png"}));
    await image.decode();
    game.picture = image.src;
    badges.set(game.host.toLowerCase(), game.picture);
  }
  async function load() {
    games = await invoke("listed_games") ?? [];
    if (!games.length) return;
    games.sort((a, b) => a.name.localeCompare(b.name));
    // A game whose badge does not load is listed like one without a badge.
    await Promise.allSettled(games.filter(game => game.badge).map(picture));
    for (const name of tiles.keys()) showLook(name);
    list();
    gameTabs[1].hidden = false;
  }
  const open = id => invoke("open_listing_site", {id}).catch(error => status(String(error), true));
  const openIndex = page => invoke("open_muindex", {page}).catch(error => status(String(error), true));
  search.oninput = list;
  byId("index-retry").onclick = loadIndex;
  language.onchange = () => {
    guessed = false;
    try { localStorage.setItem(languageKey, language.value); } catch { /* Storage is optional. */ }
    loadIndex();
  };
  byId("index-home").onclick = () => openIndex("");
  byId("index-licence").onclick = () => openIndex("licence");
  byId("index-page").onclick = () => { if (listed?.slug) openIndex("g/" + listed.slug); };
  byId("listing-index").onclick = () => { if (listed?.page) openIndex("g/" + listed.page); };
  byId("list-yours").onclick = () => open(null);
  byId("listing-site").onclick = () => { if (listed) open(listed.id); };
  load().catch(() => {}); // Without the list, the player still types an address.
}
