// Served synchronously before the stylesheets. The host supplies the mode to
// start with, and whether it is the setting that the connection manager and
// its games share. A game started on its own has one mode for each profile.
type AppearanceMode = "auto" | "light" | "dark";
declare const launchTheme:AppearanceMode, themeIsShared:boolean;
const initialMode:AppearanceMode = typeof launchTheme==="undefined" ? "auto" : launchTheme;
let sharedMode:AppearanceMode|undefined = typeof themeIsShared!=="undefined" && themeIsShared ? initialMode : undefined;
const systemTheme = matchMedia("(prefers-color-scheme: light)");
function resolveTheme(mode:AppearanceMode) {
  return mode==="auto" ? (systemTheme.matches ? "light" : "dark") : mode;
}
document.documentElement.dataset.theme=resolveTheme(initialMode);
