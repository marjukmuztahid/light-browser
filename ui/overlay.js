(() => {
  const root = document.getElementById("overlay-root");

  function send(payload) {
    window.chrome.webview.postMessage(payload);
  }

  function renderTabMenu(tabId, items) {
    root.textContent = "";
    const card = document.createElement("div");
    card.className = "menu-card";
    card.setAttribute("role", "menu");

    for (const item of items) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "menu-item";
      btn.setAttribute("role", "menuitem");
      btn.disabled = Boolean(item.disabled);
      btn.textContent = item.label;
      btn.addEventListener("click", () => {
        send({ type: "menu_action", action: item.action, tab_id: tabId });
      });
      card.appendChild(btn);
    }

    root.appendChild(card);
  }

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      send({ type: "close" });
    }
  });

  window.chrome.webview.addEventListener("message", (event) => {
    const msg = event.data;
    if (!msg || typeof msg !== "object") return;
    if (msg.type === "tab_menu" && Array.isArray(msg.items)) {
      renderTabMenu(msg.tab_id, msg.items);
    }
  });

  document.addEventListener("DOMContentLoaded", () => send({ type: "ready" }));
})();
