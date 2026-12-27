// Served synchronously before the stylesheets. Only the launcher mode is
// supplied by the host, with no network or local storage dependency.
type AppearanceMode = "auto" | "light" | "dark";
declare const launchTheme:AppearanceMode;
const initialMode:AppearanceMode = typeof launchTheme==="undefined" ? "auto" : launchTheme;
const systemTheme = matchMedia("(prefers-color-scheme: light)");
function resolveTheme(mode:AppearanceMode) {
  return mode==="auto" ? (systemTheme.matches ? "light" : "dark") : mode;
}
document.documentElement.dataset.theme=resolveTheme(initialMode);
