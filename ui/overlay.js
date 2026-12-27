(() => {
  const root = document.getElementById("overlay-root");

  function send(payload) {
    window.chrome.webview.postMessage(payload);
  }

  function renderMenu(items, onSelect) {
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
      btn.addEventListener("click", () => onSelect(item.action));
      card.appendChild(btn);
    }
    root.appendChild(card);
  }

  function renderBookmarkPopover(msg) {
    root.textContent = "";
    const card = document.createElement("form");
    card.className = "popover-card";

    const heading = document.createElement("div");
    heading.className = "popover-title";
    heading.textContent = "Bookmark saved";
    card.appendChild(heading);

    const nameLabel = document.createElement("label");
    nameLabel.className = "popover-label";
    nameLabel.textContent = "Name";
    const nameInput = document.createElement("input");
    nameInput.className = "popover-input";
    nameInput.type = "text";
    nameInput.value = msg.title || msg.url || "";
    nameLabel.appendChild(nameInput);
    card.appendChild(nameLabel);

    const folderLabel = document.createElement("label");
    folderLabel.className = "popover-label";
    folderLabel.textContent = "Folder";
    const folderSelect = document.createElement("select");
    folderSelect.className = "popover-select";
    const rootOpt = document.createElement("option");
    rootOpt.value = "";
    rootOpt.textContent = "Bookmarks Root";
    folderSelect.appendChild(rootOpt);
    for (const f of msg.folders || []) {
      const opt = document.createElement("option");
      opt.value = String(f.id);
      opt.textContent = f.title;
      if (msg.parent_id === f.id) opt.selected = true;
      folderSelect.appendChild(opt);
    }
    folderLabel.appendChild(folderSelect);
    card.appendChild(folderLabel);

    const actions = document.createElement("div");
    actions.className = "popover-actions";

    if (msg.bookmark_id != null) {
      const removeBtn = document.createElement("button");
      removeBtn.type = "button";
      removeBtn.className = "pop-btn danger";
      removeBtn.textContent = "Remove";
      removeBtn.addEventListener("click", () => {
        send({ type: "bookmark_remove", bookmark_id: msg.bookmark_id });
      });
      actions.appendChild(removeBtn);
    }

    const doneBtn = document.createElement("button");
    doneBtn.type = "submit";
    doneBtn.className = "pop-btn primary";
    doneBtn.textContent = "Done";
    actions.appendChild(doneBtn);
    card.appendChild(actions);

    card.addEventListener("submit", (e) => {
      e.preventDefault();
      const parentId = folderSelect.value ? Number(folderSelect.value) : null;
      send({
        type: "bookmark_save",
        bookmark_id: msg.bookmark_id ?? null,
        title: nameInput.value,
        parent_id: parentId,
      });
    });

    root.appendChild(card);
    nameInput.focus();
    nameInput.select();
  }

  function renderSuggestions(items, highlighted) {
    root.textContent = "";
    const card = document.createElement("div");
    card.className = "menu-card";
    card.setAttribute("role", "listbox");

    items.forEach((item, idx) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "suggestion-row" + (idx === highlighted ? " highlighted" : "");
      btn.setAttribute("role", "option");

      const top = document.createElement("div");
      top.className = "suggestion-top";
      const title = document.createElement("span");
      title.className = "suggestion-title";
      title.textContent = item.title || item.url;
      const badge = document.createElement("span");
      badge.className = "suggestion-badge";
      badge.textContent = item.source === "bookmark" ? "Bookmark" : "History";
      top.appendChild(title);
      top.appendChild(badge);

      const url = document.createElement("div");
      url.className = "suggestion-url";
      url.textContent = item.url;

      btn.appendChild(top);
      btn.appendChild(url);
      btn.addEventListener("mousedown", (e) => {
        e.preventDefault();
        send({ type: "select_suggestion", url: item.url });
      });
      card.appendChild(btn);
    });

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
      renderMenu(msg.items, (action) =>
        send({ type: "menu_action", action, tab_id: msg.tab_id })
      );
    } else if (msg.type === "app_menu" && Array.isArray(msg.items)) {
      renderMenu(msg.items, (action) => send({ type: "app_menu_action", action }));
    } else if (msg.type === "bookmark_popover") {
      renderBookmarkPopover(msg);
    } else if (msg.type === "suggestions" && Array.isArray(msg.items)) {
      renderSuggestions(msg.items, msg.highlighted ?? -1);
    }
  });

  document.addEventListener("DOMContentLoaded", () => send({ type: "ready" }));
})();
