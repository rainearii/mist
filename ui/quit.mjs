import assert from "node:assert/strict";

// Ends a console session the way its Close button does. The client stays open
// when only the game disconnects.
export async function quit(diagnostics) {
  const url = new URL(diagnostics.match(/Console: (\S+)/)[1]);
  const response = await fetch(new URL("input", url), {
    method: "POST",
    headers: { Authorization: "Bearer " + url.hash.slice(1), "Content-Type": "application/json" },
    body: JSON.stringify({ type: "quit" }),
  });
  assert.equal(response.status, 204);
}
