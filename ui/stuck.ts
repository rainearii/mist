// The bar that names the script keeping M*st busy, and afterwards what was
// switched off. Names are player or package text, so they are only ever text.
namespace StuckBar {
  export interface Running {call:number; kind:string; name:string; package:string; place:string}
  const bar = document.getElementById("stuck-bar")!;
  const text = document.getElementById("stuck-text")!;
  const button = (id:string) => document.getElementById(id) as HTMLButtonElement;
  const stop = button("stuck-stop"), emergency = button("stuck-emergency"), on = button("stuck-on"), close = button("stuck-close");
  const kinds:Record<string,string> = {
    trigger:"Trigger", alias:"Alias", timer:"Timer", key:"Key", button:"Button", script:"Script", "event handler":"Event handler",
  };
  let running:Running|null = null, busy = false, asked = 0, offered = 0;
  // The call that ignored a stop, and when the player was told so.
  let endless = 0, told = 0;
  // Stopped, but there was no item to switch off.
  let ended:Running|null = null;
  const last = "The script does not stop. Emergency stop now ends M*st for this game. You lose what was not saved since the last autosave.";
  const dismissed = new Set<number>();

  export const focused = () => bar.contains(document.activeElement);

  /** The value of the busy header: JSON, or "1" when nothing is known. */
  export function report(header:string|null) {
    busy = header !== null;
    const known = header && header !== "1" ? JSON.parse(header) as Running & {unstoppable?:number} : null;
    const next = known?.call === undefined ? null : known;
    if (endless !== (known?.unstoppable ?? 0)) {
      endless = known?.unstoppable ?? 0;
      told = performance.now();
    }
    if (asked && next?.call !== asked) {
      if (running?.call === asked) ended = running;
      asked = 0;
    }
    running = next;
    update(false);
  }
  /** The call that a further emergency stop ends with the whole of M*st. Not
   *  before the player had a moment to read that it will. */
  export const doomed = () => endless && performance.now() - told > 1000 ? endless : 0;
  function describe(what:Running):(string|Node)[] {
    const t = MenuLanguage.text;
    const quoted = (value:string) => {
      const name = document.createElement("bdi");
      name.textContent = value;
      return name;
    };
    const parts:(string|Node)[] = [];
    if (what.kind) parts.push(t(kinds[what.kind] ?? "Script")," “",quoted(what.name),"”");
    if (what.place) parts.push(what.kind ? ", " : "",quoted(what.place));
    if (what.package) parts.push(" (",t("Package")," ",quoted(what.package),")");
    return parts;
  }
  export function update(offline:boolean) {
    const t = MenuLanguage.text, had = focused();
    const held = current?.secret ? undefined : current?.switchedOff?.filter(item => !dismissed.has(item.call)).at(-1);
    if (ended && current?.switchedOff?.some(item => item.call === ended!.call)) ended = null;
    const after = busy ? undefined : held ?? ended ?? undefined;
    bar.hidden = offline || !(busy || after);
    if (!bar.hidden) {
      const line = document.createElement("span");
      if (after) {
        line.append(t("Stopped:")," ",...describe(after),". ",
          t(held ? "It stays off until you turn it on again or restart M*st." : "It can start again."));
      } else if (running && (running.kind || running.place)) {
        line.append(t("Scripts are busy:")," ",...describe(running),".");
        if (endless) line.append(" ",t(last));
      } else if (endless) line.append(t(last));
      else line.append(t("Scripts are busy. Emergency stop ends them."));
      // The same words again would be read out again.
      if (text.textContent !== line.textContent) text.replaceChildren(...line.childNodes);
      stop.textContent = t(asked ? "Stopping…" : "Stop this script");
      stop.setAttribute("aria-disabled",String(!!asked));
      emergency.textContent = t("Emergency stop");
      on.textContent = t("Turn on again");
      close.textContent = t("Dismiss");
      stop.hidden = !busy || !running?.call || !!endless;
      emergency.hidden = !busy;
      on.hidden = busy || !held;
      close.hidden = busy;
    } else text.replaceChildren();
    offered = held?.call ?? 0;
    // The browser may take the focus from a hidden control only later.
    if (had && (!focused() || bar.hidden || (document.activeElement as HTMLElement).hidden) &&
        !matchMedia("(pointer:coarse)").matches) field.focus();
  }
  // Skips the queue of commands, like the emergency stop. The call's number
  // keeps a late click from ending another script.
  stop.onclick = async () => {
    if (!running?.call || asked) return;
    const call = asked = running.call;
    update(false);
    try {
      const result = await sendNow({type:"stopscript",call});
      if (result.ok) return;
      if (result.status !== 409) throw Error("Command rejected");
      notice("That script has already ended.");
    } catch {
      notice("Could not stop the script. Emergency stop ends all scripts.");
    }
    if (asked === call) asked = 0;
    update(false);
  };
  emergency.onclick = () => foot("foot-stop").click();
  on.onclick = () => {
    void post({type:"switchon",call:offered}).catch(() => notice("Automation change unconfirmed."));
  };
  close.onclick = () => {
    for (const item of current?.switchedOff ?? []) dismissed.add(item.call);
    ended = null;
    update(false);
  };
}
