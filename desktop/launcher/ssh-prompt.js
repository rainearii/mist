"use strict";
(() => {
  const dialog = document.createElement("dialog");
  // Also asks about TLS certificates and tells why a connection failed.
  dialog.id = "ssh-prompt";
  dialog.setAttribute("aria-labelledby", "ssh-question");
  dialog.innerHTML = `
    <form autocomplete="off">
      <h2 id="ssh-question"></h2>
      <p id="ssh-endpoint"></p>
      <div id="ssh-trust">
        <p id="ssh-advice">Compare this fingerprint with the one provided by the game operator.
        Trust this host for this profile only if they match.</p>
        <div id="certificate-facts">
          <p>M*st could not confirm that this is the real game server:</p>
          <ul id="certificate-reasons"></ul>
          <p id="certificate-dates"></p>
          <p>Nothing has been sent to the game yet. Small games often use a certificate like this.
          It can also mean that somebody is posing as the game. Ask the game’s staff if this fingerprint
          (SHA-256) is theirs. If you trust it, M*st accepts only this certificate, and only for this server.</p>
        </div>
        <code id="ssh-fingerprint"></code>
      </div>
      <p id="ssh-problem"></p>
      <label id="ssh-secret">Private key passphrase
        <input id="ssh-passphrase" type="password" autocomplete="off" maxlength="4096" required>
      </label>
      <div class="row actions"><button id="ssh-decline" type="button">Cancel</button>
        <button class="primary" id="ssh-confirm" type="submit"></button></div>
    </form>`;
  document.body.append(dialog);
  const input = byId("ssh-passphrase");
  let active = null, sending = false;
  function clear() {
    active = null;
    input.value = "";
    dialog.close();
  }
  async function reply(ok) {
    if (!active || sending) return;
    sending = true;
    const {name, id, fingerprint, problem} = active;
    const answer = ok && !problem ? (fingerprint ? "trust" : input.value) : null;
    clear();
    try {
      await invoke("answer_ssh", {name, id, answer});
    } catch (error) {
      status(String(error), true);
    } finally {
      sending = false;
    }
  }
  dialog.oncancel = event => { event.preventDefault(); reply(false); };
  byId("ssh-decline").onclick = () => reply(false);
  dialog.querySelector("form").onsubmit = event => { event.preventDefault(); reply(true); };
  window.pollSsh = request => {
    if (sending) return;
    if (active && request?.[1]?.id !== active.id) {
      clear();
      status("The question was closed. Check the connection and try again.", true);
    }
    if (active || !request?.[1]?.id || document.querySelector("dialog[open]")) return;
    const [name, {id, address, fingerprint, certificate, problem}] = request;
    active = {name, id, fingerprint, problem};
    // A failure is only shown. It offers nothing to approve.
    const trust = !!fingerprint && !problem;
    byId("ssh-question").textContent = problem ? "Could not connect"
      : certificate ? "Trust this certificate?" : fingerprint ? "Verify SSH host" : "Unlock SSH key";
    byId("ssh-endpoint").textContent = name + " · " + address;
    byId("ssh-trust").hidden = !trust;
    byId("ssh-advice").hidden = !!certificate;
    byId("certificate-facts").hidden = !certificate;
    byId("certificate-reasons").replaceChildren(...(certificate?.reasons ?? []).map(reason => {
      const item = document.createElement("li");
      item.textContent = reason;
      return item;
    }));
    byId("certificate-dates").textContent = certificate?.dates
      ? "Valid from " + certificate.dates[0] + " to " + certificate.dates[1] + "." : "";
    byId("ssh-problem").hidden = !problem;
    byId("ssh-problem").textContent = problem || "";
    byId("ssh-fingerprint").textContent = fingerprint || "";
    byId("ssh-secret").hidden = input.disabled = trust || !!problem;
    byId("ssh-confirm").hidden = !!problem;
    byId("ssh-decline").textContent = problem ? "Close" : "Cancel";
    byId("ssh-confirm").textContent = fingerprint ? "Trust and connect" : "Unlock";
    dialog.showModal();
    (input.disabled ? byId("ssh-decline") : input).focus();
  };
})();
