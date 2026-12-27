"use strict";
// Everything is loaded, so the page can begin.
paint();
draw();
// Only now, so that the marker starts in its place.
requestAnimationFrame(() => document.body.classList.add("begun"));
ask("drives");
ask("tags");
if (settings.updates) ask("check", { now: false });
