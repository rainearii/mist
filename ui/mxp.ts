// MXP SEND is a server suggestion, never a trusted Lua link. Review the
// exact text locally. Even a single choice requires a separate user action.
namespace MxpReview {
  type Suggestion = [number, (string | LookChoice)[]];
  const dialog = document.createElement("dialog");
  dialog.id = "mxp-review";
  dialog.setAttribute("aria-labelledby", "mxp-title");
  document.body.append(dialog);
  let selected: Suggestion | undefined;
  let selectedLook: LinkLook | undefined;

  // `look` names an OSC 8 link, which numbers its commands apart from MXP.
  function available([id]: Suggestion, look?: LinkLook) {
    return connected && !current?.secret && !current?.replay && !field.disabled &&
      shownRows().some(row => row.some(span => look ? span.look?.id === look.id && !!span.look.commands?.length :
        span.suggestion?.[0] === id));
  }

  function close() {
    selected = undefined;
    dialog.close();
    dialog.replaceChildren();
  }
  dialog.oncancel = close;

  export function refresh() {
    if (selected && !available(selected, selectedLook)) close();
  }

  function review(suggestion: Suggestion, look?: LinkLook) {
    if (!available(suggestion, look) || document.querySelector("dialog[open]")) return;
    selected = suggestion;
    selectedLook = look;
    const original = field.value;
    const heading = document.createElement("h2");
    heading.id = "mxp-title";
    heading.textContent = "Suggested by the game";
    const note = document.createElement("p");
    note.textContent = (original ? "Choosing a command replaces your draft. " : "Choose a command to edit. ") +
      "Nothing is sent until you submit it.";
    dialog.append(heading);
    if (look?.title) {
      const title = document.createElement("h3");
      title.dir = "auto";
      title.textContent = look.title[0];
      LinkLooks.title(title, look.title[1]);
      dialog.append(title);
    }
    dialog.append(note);
    for (const item of suggestion[1]) {
      const {text, label, web, divided} = typeof item === "string" ? {text:item} as LookChoice : item;
      const site = web ? GameUrl.parse(text) : undefined;
      if (web && !site) continue;
      if (divided) dialog.append(document.createElement("hr"));
      const choice = document.createElement("button");
      choice.type = "button";
      choice.dir = "auto";
      // The game's name for a choice never stands without what it does.
      if (label) {
        const name = document.createElement("span");
        name.textContent = label;
        const exact = document.createElement("code");
        exact.textContent = site ? site.href : text;
        choice.append(name, " ", exact);
      } else choice.textContent = site ? site.href : text;
      choice.onclick = () => {
        if (selected !== suggestion || !available(suggestion, look)) return close();
        close();
        if (site) return GameUrl.review(text, site, look?.id);
        if (field.value !== original) return notice("The command line changed. Your draft was kept.");
        LinkLooks.used(look?.id);
        field.value = text;
        walk.index = commands.length;
        field.dispatchEvent(new Event("input", {bubbles:true}));
        field.focus();
        field.setSelectionRange(text.length, text.length);
      };
      dialog.append(choice);
    }
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.textContent = "Cancel";
    cancel.autofocus = true;
    cancel.onclick = close;
    dialog.append(cancel);
    dialog.showModal();
    cancel.focus();
  }

  export function button(suggestion: Suggestion, look?: LinkLook) {
    const button = document.createElement("button");
    button.type = "button";
    button.title = "Review game commands";
    button.setAttribute("aria-haspopup", "dialog");
    button.className = "mxp-suggestion";
    button.onclick = () => review(suggestion, look);
    return button;
  }
}

// Render the destination separately from the server-controlled label.
// Even a valid URL remains inert until the user reviews it.
namespace GameUrl {
  const dialog = document.createElement("dialog");
  dialog.id = "game-url";
  dialog.setAttribute("aria-labelledby","url-title");
  dialog.innerHTML = `
    <h2 id="url-title">Website suggested by the game</h2>
    <strong id="url-origin"></strong>
    <p>Check the destination before visiting. The game controls the link text.</p>
    <textarea readonly aria-label="Website address" rows="4"></textarea>
    <p role="status"></p>
    <button id="url-cancel" autofocus>Cancel</button>
    <button id="url-copy">Copy address</button>
    <button id="url-open">Open in new tab ↗</button>`;
  document.body.append(dialog);
  const address = dialog.querySelector("textarea")!;
  const feedback = dialog.querySelector<HTMLElement>("[role=status]")!;
  const open = dialog.querySelector<HTMLButtonElement>("#url-open")!;
  const cancel = dialog.querySelector<HTMLButtonElement>("#url-cancel")!;
  let selected: string | undefined;

  function live(raw: string) {
    return connected && current?.connected && !current.secret && !current.replay &&
      shownRows().some(row => row.some(span => span.uri === raw ||
        span.look?.commands?.some(choice => choice.web && choice.text === raw)));
  }
  function close() {
    selected = undefined;
    dialog.close();
    address.value = feedback.textContent = "";
    dialog.querySelector("#url-origin")!.textContent = "";
  }
  cancel.onclick = close;
  dialog.oncancel = close;
  export function refresh() {
    if (selected && !live(selected)) close();
  }
  export function parse(raw:string):URL | undefined {
    if (!/^https?:\/\//i.test(raw) || /[\s\\\p{Cc}\p{Cf}]/u.test(raw)) return;
    let url: URL;
    try { url = new URL(raw); } catch { return; }
    return url.username || url.password || url.origin === location.origin ? undefined : url;
  }
  export function label(raw:string, look?:number):HTMLElement {
    const url = parse(raw);
    if (!url) return document.createElement("span");
    const button = document.createElement("button");
    button.type = "button";
    button.className = "game-url";
    button.title = url.href;
    button.setAttribute("aria-haspopup","dialog");
    button.onclick = () => review(raw, url, look);
    return button;
  }
  export function review(raw:string, url:URL, look?:number) {
    if (!live(raw) || document.querySelector("dialog[open]")) return;
    selected = raw;
    dialog.querySelector("#url-origin")!.textContent = url.origin;
    address.value = url.href;
    feedback.textContent = url.protocol === "http:" ? "Unencrypted HTTP address" : "";
    open.hidden = "__TAURI_INTERNALS__" in window;
    open.onclick = event => {
      if (!event.isTrusted || !dialog.open || selected !== raw || !live(raw) || open.hidden) return;
      window.open(url.href, "_blank", "noopener,noreferrer");
      LinkLooks.used(look);
      feedback.textContent = "If no tab opened, copy the address into your browser.";
    };
    dialog.querySelector<HTMLButtonElement>("#url-copy")!.onclick = async () => {
      if (!dialog.open || selected !== raw || !live(raw)) return;
      address.select();
      try {
        await navigator.clipboard.writeText(url.href);
        if (selected === raw) feedback.textContent = "Address copied.";
        LinkLooks.used(look);
      } catch {
        if (selected === raw) feedback.textContent = "Use Copy on the selected text.";
      }
    };
    dialog.showModal();
    cancel.focus();
  }
}

// How a game asked an OSC 8 link to look. Only colours and text decoration
// are applied, and what the link offers is still reviewed before use.
namespace LinkLooks {
  const colour = (value?: string) => value && /^#[0-9a-f]{6}$/.test(value) ? value : undefined;
  const lines = new Set(["solid","wavy","dotted","dashed"]);

  /** Tell the client a link was used, so one-shot and visited looks follow. */
  export function used(id?: number) {
    if (id) post({type:"linkclick", id}).catch(() => {});
  }

  export function spoiler(look: LinkLook) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "link-spoiler";
    button.setAttribute("aria-label", "Hidden text. Activate to reveal.");
    button.onclick = () => used(look.id);
    return button;
  }

  function paint(node: HTMLElement, base: Span, own: {color:string; background:string}, style: LookStyle) {
    node.style.color = colour(style.fg) ?? own.color;
    node.style.backgroundColor = colour(style.bg) ?? own.background;
    node.style.fontWeight = style.bold ?? base.bold ? "bold" : "";
    node.style.fontStyle = style.italic ?? base.italic ? "italic" : "";
    const under = style.underline === "none" ? "" : lines.has(style.underline ?? "") ? style.underline! :
      base.underline || node.className === "mxp-suggestion" ? "solid" : "";
    node.style.textDecorationLine = [under ? "underline" : "", style.strike ?? base.strike ? "line-through" : "",
      style.overline ? "overline" : ""].filter(Boolean).join(" ") || "none";
    node.style.textDecorationStyle = under;
    const line = colour(style.decoration);
    node.style.textDecorationColor = line ? ColorVision.mark(line) : "";
    ColorVision.paint(node, "console", {fg: colour(style.fg) ?? base.fg, bg: colour(style.bg) ?? base.bg,
      defaultFg: !colour(style.fg) && base.defaultFg, defaultBg: !colour(style.bg) && base.defaultBg});
  }

  /** A game's own heading in the review dialog. */
  export function title(node: HTMLElement, style: LookStyle) {
    node.style.color = colour(style.fg) ?? "";
    node.style.backgroundColor = colour(style.bg) ?? "";
    node.style.fontWeight = style.bold === undefined ? "" : style.bold ? "bold" : "normal";
    node.style.fontStyle = style.italic ? "italic" : "";
  }

  /** Call after the span's own style is set. */
  export function apply(node: HTMLElement, look: LinkLook, base: Span) {
    const own = {color: node.style.color, background: node.style.backgroundColor};
    const on = {active:false, hover:false, focus:false};
    const update = () => paint(node, base, own,
      on.active && look.active || on.hover && look.hover || on.focus && look.focus || look.rest);
    const watch = (event: string, key: keyof typeof on, value: boolean | (() => boolean)) =>
      node.addEventListener(event, () => { on[key] = typeof value === "function" ? value() : value; update(); });
    if (look.hover) { watch("pointerenter", "hover", true); watch("pointerleave", "hover", false); }
    if (look.active) {
      watch("pointerdown", "active", true);
      for (const end of ["pointerup", "pointerleave", "pointercancel"]) watch(end, "active", false);
    }
    if (look.focus) { watch("focus", "focus", () => node.matches(":focus-visible")); watch("blur", "focus", false); }
    update();
    // A game tooltip never replaces the destination shown for a web link.
    if (look.tooltip) node.title = node.title ? look.tooltip + "\n" + node.title : look.tooltip;
    if (look.disabled) node.setAttribute("aria-disabled", "true");
    if (look.selected !== undefined && node instanceof HTMLButtonElement)
      node.setAttribute("aria-pressed", String(look.selected));
  }
}
