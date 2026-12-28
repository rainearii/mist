"use strict";
const initialMode = typeof launchTheme === "undefined" ? "auto" : launchTheme;
let sharedMode = typeof themeIsShared !== "undefined" && themeIsShared ? initialMode : undefined;
const systemTheme = matchMedia("(prefers-color-scheme: light)");
function resolveTheme(mode) {
    return mode === "auto" ? (systemTheme.matches ? "light" : "dark") : mode;
}
document.documentElement.dataset.theme = resolveTheme(initialMode);
