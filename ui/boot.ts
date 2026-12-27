// Run before any deferred scripts. Keep the bearer out of history.state.
interface Window {
  mistBoot?: { token: string; packages: boolean };
}
Object.defineProperty(window, "mistBoot", {
  configurable: true,
  value: { token: location.hash.slice(1), packages: history.state?.packages === true },
});
history.replaceState(null, "", "/");
