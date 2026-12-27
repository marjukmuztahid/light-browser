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

  function renderProfileMenu(msg) {
    root.textContent = "";
    const card = document.createElement("div");
    card.className = "menu-card";
    card.setAttribute("role", "menu");

    for (const p of msg.profiles || []) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "menu-item";
      btn.setAttribute("role", "menuitem");
      btn.textContent = p.active ? `✓ ${p.name}` : p.name;
      btn.addEventListener("click", () => {
        send({ type: "profile_menu_action", action: "open_profile", profile_id: p.id });
      });
      card.appendChild(btn);
    }

    const div = document.createElement("div");
    div.className = "menu-divider";
    card.appendChild(div);

    const privBtn = document.createElement("button");
    privBtn.type = "button";
    privBtn.className = "menu-item";
    privBtn.textContent = "New private window (Ctrl+Shift+N)";
    privBtn.addEventListener("click", () => {
      send({ type: "profile_menu_action", action: "new_private_window", profile_id: null });
    });
    card.appendChild(privBtn);

    const manageBtn = document.createElement("button");
    manageBtn.type = "button";
    manageBtn.className = "menu-item";
    manageBtn.textContent = "Manage profiles...";
    manageBtn.addEventListener("click", () => {
      send({ type: "profile_menu_action", action: "manage_profiles", profile_id: null });
    });
    card.appendChild(manageBtn);

    root.appendChild(card);
  }

  function renderPermissionPrompt(msg) {
    root.textContent = "";
    const card = document.createElement("div");
    card.className = "popover-card";
    card.setAttribute("role", "dialog");

    const originEl = document.createElement("div");
    originEl.className = "perm-origin";
    originEl.textContent = msg.origin || "This site";
    card.appendChild(originEl);

    const kindNames = {
      camera: "camera",
      microphone: "microphone",
      location: "location",
      notifications: "notifications",
    };
    const desc = document.createElement("div");
    desc.className = "perm-desc";
    desc.textContent = `Wants to use your ${kindNames[msg.kind] || msg.kind}.`;
    card.appendChild(desc);

    const actions = document.createElement("div");
    actions.className = "popover-actions";

    const blockBtn = document.createElement("button");
    blockBtn.type = "button";
    blockBtn.className = "pop-btn danger";
    blockBtn.textContent = "Block";
    blockBtn.addEventListener("click", () => {
      send({ type: "permission_decision", allow: false });
    });

    const allowBtn = document.createElement("button");
    allowBtn.type = "button";
    allowBtn.className = "pop-btn primary";
    allowBtn.textContent = "Allow";
    allowBtn.addEventListener("click", () => {
      send({ type: "permission_decision", allow: true });
    });

    actions.appendChild(blockBtn);
    actions.appendChild(allowBtn);
    card.appendChild(actions);
    root.appendChild(card);
  }

  function renderAdblockPopover(msg) {
    root.textContent = "";
    const card = document.createElement("div");
    card.className = "popover-card";

    const heading = document.createElement("div");
    heading.className = "popover-title";
    heading.textContent = "Ad & Tracker Blocker";
    card.appendChild(heading);

    const hostLine = document.createElement("div");
    hostLine.className = "perm-desc";
    hostLine.textContent = msg.host
      ? `Site: ${msg.host} · Blocked on tab: ${msg.blocked_count || 0}`
      : `Blocked on tab: ${msg.blocked_count || 0}`;
    card.appendChild(hostLine);

    if (msg.host) {
      const toggleBtn = document.createElement("button");
      toggleBtn.type = "button";
      toggleBtn.className = msg.site_disabled ? "pop-btn" : "pop-btn primary";
      toggleBtn.textContent = msg.site_disabled
        ? "Enable blocking on this site"
        : "Disable blocking on this site";
      toggleBtn.addEventListener("click", () => {
        send({ type: "toggle_adblock_site", host: msg.host });
      });
      card.appendChild(toggleBtn);
    }

    const st = msg.status || {};
    const statusLine = document.createElement("div");
    statusLine.className = "perm-desc";
    if (!msg.global_enabled) {
      statusLine.textContent = "Blocker is turned off in Settings.";
    } else if (st.updating) {
      statusLine.textContent = "Updating EasyList & EasyPrivacy...";
    } else if (st.last_updated > 0) {
      const d = new Date(st.last_updated * 1000).toLocaleDateString();
      statusLine.textContent = `Filter lists updated ${d}`;
    } else {
      statusLine.textContent = "Baseline rules active";
    }
    card.appendChild(statusLine);

    const actions = document.createElement("div");
    actions.className = "popover-actions";
    const refreshBtn = document.createElement("button");
    refreshBtn.type = "button";
    refreshBtn.className = "pop-btn";
    refreshBtn.textContent = "Update lists";
    refreshBtn.disabled = Boolean(st.updating);
    refreshBtn.addEventListener("click", () => send({ type: "refresh_adblock_lists" }));
    actions.appendChild(refreshBtn);
    card.appendChild(actions);

    root.appendChild(card);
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
    if (msg.type === "theme") {
      document.documentElement.dataset.theme = msg.theme || "system";
      return;
    }
    if (msg.type === "tab_menu" && Array.isArray(msg.items)) {
      renderMenu(msg.items, (action) =>
        send({ type: "menu_action", action, tab_id: msg.tab_id })
      );
    } else if (msg.type === "app_menu" && Array.isArray(msg.items)) {
      renderMenu(msg.items, (action) => send({ type: "app_menu_action", action }));
    } else if (msg.type === "profile_menu") {
      renderProfileMenu(msg);
    } else if (msg.type === "permission_prompt") {
      renderPermissionPrompt(msg);
    } else if (msg.type === "adblock_popover") {
      renderAdblockPopover(msg);
    } else if (msg.type === "bookmark_popover") {
      renderBookmarkPopover(msg);
    } else if (msg.type === "suggestions" && Array.isArray(msg.items)) {
      renderSuggestions(msg.items, msg.highlighted ?? -1);
    }
  });

  document.addEventListener("DOMContentLoaded", () => send({ type: "ready" }));
})();
