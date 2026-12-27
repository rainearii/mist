"use strict";
Object.defineProperty(window, "mistBoot", {
    configurable: true,
    value: { token: location.hash.slice(1), packages: history.state?.packages === true },
});
history.replaceState(null, "", "/");
