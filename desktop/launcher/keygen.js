"use strict";
(() => {
  const dialog = byId("key-dialog"), form = byId("key-form");
  const pass = byId("key-pass"), confirm = byId("key-confirm");
  const cancel = byId("key-cancel"), create = byId("key-create");
  const message = byId("key-message"), output = byId("public-key");
  let pending = false;
  byId("generate-key").onclick = () => {
    if (busy || pending) return;
    form.reset();
    message.textContent = "";
    byId("key-settings").hidden = false;
    byId("key-result").hidden = byId("key-copy").hidden = true;
    create.hidden = false;
    cancel.textContent = "Cancel";
    dialog.showModal();
    byId("newkey").focus();
  };
  dialog.oncancel = event => { if (pending) event.preventDefault(); };
  dialog.onclose = () => form.reset();
  cancel.onclick = () => { if (!pending) dialog.close(); };
  form.onsubmit = async event => {
    event.preventDefault();
    if (pending || create.hidden || busy) return;
    const path = byId("newkey").value.trim();
    if (!path || /\.pub$/i.test(path)) {
      message.textContent = "Choose a new private key filename without the .pub suffix.";
      return;
    }
    if (Array.from(pass.value).length < 12 || !pass.value.trim()) {
      message.textContent = "Enter a passphrase of at least 12 characters.";
      pass.focus();
      return;
    }
    if (pass.value !== confirm.value) {
      message.textContent = "Passphrases don’t match.";
      confirm.focus();
      return;
    }
    pending = true;
    for (const control of form.elements) control.disabled = true;
    message.textContent = "Generating an encrypted key pair…";
    try {
      const task = invoke("generate_ssh_key", {path, passphrase:pass.value});
      pass.value = confirm.value = "";
      output.value = await task;
      byId("identity").value = path;
      byId("key-settings").hidden = create.hidden = true;
      byId("key-result").hidden = byId("key-copy").hidden = false;
      byId("key-location").textContent = "Public key saved to " + path + ".pub";
      cancel.textContent = "Done";
      message.textContent = "";
    } catch (e) {
      message.textContent = String(e);
    } finally {
      pass.value = confirm.value = "";
      for (const control of form.elements) control.disabled = false;
      pending = false;
      (create.hidden ? byId("key-copy") : byId("newkey")).focus();
    }
  };
  byId("key-copy").onclick = async () => {
    output.select();
    try {
      await navigator.clipboard.writeText(output.value);
      message.textContent = "Public key copied.";
    } catch {
      message.textContent = "Use your system copy shortcut to copy the selected public key.";
    }
  };
})();
