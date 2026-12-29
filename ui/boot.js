"use strict";
// Starts the page: draws each new snapshot, and the keys that work everywhere.

function drawAll() {
  if (!snap) return;
  drawJira();
  drawBar();
  drawNote();
  drawLanes();
}

document.addEventListener("click", (e) => {
  const link = e.target.closest("[data-url]");
  if (link && !Drag.moved) return openUrl(link.dataset.url);
  if (e.target.closest(".jira [data-act=side]")) toggleSide();
});
document.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b" && !$("#layer").firstChild) {
    e.preventDefault();
    toggleSide();
  } else if (e.key === "Escape") {
    if (Drag.on) letGo(false);
    else closeCardMenu() || closeMenu();
  }
});

drawPanel();
wearTheme();
listen(() => {
  backendToasts();
  drawAll();
});
call("agents").then((list) => {
  agents = list;
  drawAll();
}, () => {});
// The times on the cards.
setInterval(drawLanes, 30000);
document.addEventListener("visibilitychange", () => !document.hidden && drawAll());
