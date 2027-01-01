import assert from "node:assert/strict";

// Ends a console session the way its Close button does. The client stays open
// when only the game disconnects. It may be gone before its answer arrives: wait
// for the process to exit, which shows that it got this.
export async function quit(diagnostics) {
  const url = new URL(diagnostics.match(/Console: (\S+)/)[1]);
  let response;
  try {
    response = await fetch(new URL("input", url), {
      method: "POST",
      headers: { Authorization: "Bearer " + url.hash.slice(1), "Content-Type": "application/json" },
      body: JSON.stringify({ type: "quit" }),
    });
  } catch (error) {
    if (["ECONNRESET", "UND_ERR_SOCKET"].includes(error.cause?.code)) return;
    throw error;
  }
  assert.equal(response.status, 204);
}
