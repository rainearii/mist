"use strict";
(() => {
  const get = name => byId("logs-" + name);
  const dialog = get("dialog"), list = get("list"), preview = get("preview");
  let profile, entries, filtered, page, generation = 0;
  let newer = [], hits = [], index = 0;
  const bytes = n => n.toLocaleString() + " B";
  function reset(message) {
    page = null;
    hits = [];
    preview.replaceChildren();
    get("count").textContent = "";
    get("info").textContent = message;
    for (const id of ["back", "forward", "prev", "next", "query"]) get(id).disabled = true;
  }
  function show(delta) {
    if (!page) return;
    const text = page.text;
    const n = hits.length;
    get("back").disabled = get("forward").disabled = n < 2;
    if (!n) {
      preview.textContent = text;
      get("count").textContent = get("query").value ? "No match" : "";
      return;
    }
    index = (index + n + delta) % n;
    const hit = hits[index];
    const mark = document.createElement("mark");
    mark.textContent = hit[0];
    // Only text nodes and our own marker. Never parse session output as HTML.
    preview.replaceChildren(text.slice(0,hit.index), mark, text.slice(hit.index + hit[0].length));
    mark.scrollIntoView({block:"center"});
    get("count").textContent = (index + 1) + "/" + n + (n === 1000 ? "+" : "");
  }
  function find() {
    if (!page) return;
    const q = get("query").value;
    hits = [];
    index = 0;
    if (q) {
      const pattern = new RegExp(q.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"),"giu");
      for (const match of page.text.matchAll(pattern)) {
        hits.push(match);
        if (hits.length === 1000) break;
      }
    }
    show(0);
  }
  async function read(before, history) {
    const request = ++generation;
    const file = list.value;
    reset(file ? "Reading…" : "No matching transcripts");
    if (!file) return;
    try {
      const result = await invoke("transcript_page", {profile,file,before});
      if (request !== generation) return;
      page = result;
      newer = history;
      get("info").textContent = page.size ?
        (page.start+1).toLocaleString() + "–" + page.end.toLocaleString() + " of " + bytes(page.size) : "Empty file";
      get("prev").disabled = page.start === 0;
      get("next").disabled = !newer.length;
      get("query").disabled = false;
      find();
      if (!hits.length) preview.scrollTop = preview.scrollHeight;
    } catch (error) {
      if (request === generation) reset(String(error));
    }
  }
  function filter(selected) {
    const phrase = get("filter").value.toLowerCase().trim();
    filtered = entries.filter(entry => entry.label.toLowerCase().includes(phrase));
    list.replaceChildren(...filtered.map(item => new Option(item.label, item.file)));
    list.disabled = !filtered.length;
    if (filtered.some(item => item.file === selected)) list.value = selected;
    read(null, []);
  }
  async function refresh() {
    const request = ++generation;
    const selected = list.value;
    reset("Listing transcripts…");
    list.replaceChildren();
    get("filter").disabled = list.disabled = true;
    try {
      const records = await invoke("transcripts",{profile});
      if (request !== generation) return;
      entries = records.map(item => {
        const time = new Date(item.modified * 1000);
        const local = new Date(time.getTime() - time.getTimezoneOffset() * 60000);
        const when = local.toISOString().slice(0,19).replace("T"," ");
        return {file:item.file, label:[when, bytes(item.bytes),item.file].join(" · ")};
      });
      get("filter").disabled = !entries.length;
      if (entries.length) filter(selected);
      else reset("No transcripts. Start one from the Log menu while connected.");
    } catch (error) {
      if (request === generation) reset(String(error));
    }
  }
  get("open").onclick = () => {
    if (!current || busy) return;
    profile = current.name;
    get("title").textContent = "Transcripts · " + profile;
    dialog.showModal();
    refresh();
  };
  get("close").onclick = () => dialog.close();
  dialog.onclose = () => {
    generation++;
    entries = filtered = newer = [];
    profile = null;
    get("title").textContent = "Transcripts";
    get("filter").value = get("query").value = "";
    list.replaceChildren();
    reset("");
  };
  get("filter").oninput = () => filter(list.value);
  list.onchange = () => read(null, []);
  get("refresh").onclick = refresh;
  get("prev").onclick = () => read(page.start, [...newer,page.end]);
  get("next").onclick = () => read(newer.at(-1),newer.slice(0,-1));
  get("query").oninput = find;
  get("query").onkeydown = event => {
    if (event.key === "Enter" && !event.isComposing) {
      event.preventDefault();
      show(event.shiftKey ? -1 : 1);
    }
  };
  get("back").onclick = () => show(-1);
  get("forward").onclick = () => show(1);
})();
