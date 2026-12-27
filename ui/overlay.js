(() => {
  const SVG_NS = "http://www.w3.org/2000/svg";
  const root = document.getElementById("overlay-root");
  let activeModalKind = null;

  const COLOR_HEX = {
    blue: "#3b82f6",
    green: "#22c55e",
    amber: "#f59e0b",
    coral: "#ef4444",
  };

  function send(payload) {
    window.chrome.webview.postMessage(payload);
  }

  function clearRoot(isModal) {
    root.textContent = "";
    root.classList.toggle("modal-mode", Boolean(isModal));
    activeModalKind = isModal ? "focus_unlock" : null;
  }

  function isSafeFaviconUrl(url) {
    if (typeof url !== "string" || !url) return false;
    return (
      url.startsWith("https://") ||
      url.startsWith("http://") ||
      url.startsWith("data:image/")
    );
  }

  function makeShapeSvg(shape, colorName) {
    const stroke = COLOR_HEX[colorName] || "#60a5fa";
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");

    const add = (tag, attrs) => {
      const el = document.createElementNS(SVG_NS, tag);
      for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
      svg.appendChild(el);
    };

    const base = {
      fill: "none",
      stroke,
      "stroke-width": "2",
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
    };

    switch (shape) {
      case "triangle":
        add("polygon", { ...base, points: "12,3 21,19 3,19", fill: stroke, "fill-opacity": "0.18" });
        break;
      case "hexagon":
        add("polygon", {
          ...base,
          points: "12,2.5 20,7.25 20,16.75 12,21.5 4,16.75 4,7.25",
          fill: stroke,
          "fill-opacity": "0.18",
        });
        break;
      case "star":
        add("polygon", {
          ...base,
          points: "12,2.5 14.9,8.4 21.4,9.3 16.7,13.9 17.8,20.4 12,17.3 6.2,20.4 7.3,13.9 2.6,9.3 9.1,8.4",
          fill: stroke,
          "fill-opacity": "0.2",
        });
        break;
      case "moon":
        add("path", {
          ...base,
          d: "M19.5 14.5A7.5 7.5 0 0 1 9.5 4.5a7.5 7.5 0 1 0 10 10z",
          fill: stroke,
          "fill-opacity": "0.2",
        });
        break;
      case "key":
        add("circle", { ...base, cx: "8", cy: "15", r: "4", fill: stroke, "fill-opacity": "0.18" });
        add("path", { ...base, d: "M11 12l8.5-8.5M17 6l2.5 2.5M14.5 8.5L17 11" });
        break;
      case "lock":
        add("rect", { ...base, x: "5", y: "11", width: "14", height: "9", rx: "2", fill: stroke, "fill-opacity": "0.18" });
        add("path", { ...base, d: "M8 11V7.5a4 4 0 0 1 8 0V11" });
        break;
      case "clock":
        add("circle", { ...base, cx: "12", cy: "12", r: "8.5", fill: stroke, "fill-opacity": "0.15" });
        add("path", { ...base, d: "M12 7v5l3.5 2" });
        break;
      case "shield":
        add("path", {
          ...base,
          d: "M12 3l7.5 3v5.5c0 4.5-3.2 7.8-7.5 9.5-4.3-1.7-7.5-5-7.5-9.5V6L12 3z",
          fill: stroke,
          "fill-opacity": "0.18",
        });
        break;
      case "arrow":
        add("path", { ...base, d: "M4 12h15M13 6l6 6-6 6" });
        break;
      default:
        add("circle", { ...base, cx: "12", cy: "12", r: "7" });
        break;
    }
    return svg;
  }

  function renderMenu(items, onSelect) {
    clearRoot(false);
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
    clearRoot(false);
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

  function renderAppMenu(msg) {
    clearRoot(false);
    const card = document.createElement("div");
    card.className = "menu-card";
    card.setAttribute("role", "menu");

    const addItem = (label, shortcut, action, isDanger) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "menu-item" + (isDanger ? " danger" : "");
      btn.setAttribute("role", "menuitem");
      const lbl = document.createElement("span");
      lbl.textContent = label;
      btn.appendChild(lbl);
      if (shortcut) {
        const sc = document.createElement("span");
        sc.className = "menu-item-shortcut";
        sc.textContent = shortcut;
        btn.appendChild(sc);
      }
      btn.addEventListener("click", () => send({ type: "app_menu_action", action }));
      card.appendChild(btn);
    };

    const addDivider = () => {
      const div = document.createElement("div");
      div.className = "menu-divider";
      card.appendChild(div);
    };

    addItem("New Tab", "Ctrl+T", "new_tab", false);
    addItem("New Private Window", "Ctrl+Shift+N", "new_private_window", false);
    addDivider();
    addItem("Bookmarks", "Ctrl+Shift+O", "bookmarks", false);
    addItem("History", "Ctrl+H", "history", false);
    addItem("Downloads", "Ctrl+J", "downloads", false);
    addDivider();

    // Zoom controls row
    const zoomRow = document.createElement("div");
    zoomRow.className = "zoom-row";
    const zoomLbl = document.createElement("span");
    zoomLbl.textContent = "Zoom";
    const zoomCtrls = document.createElement("div");
    zoomCtrls.className = "zoom-controls";

    const zoomOut = document.createElement("button");
    zoomOut.type = "button";
    zoomOut.className = "zoom-btn";
    zoomOut.title = "Zoom out";
    zoomOut.textContent = "−";
    zoomOut.addEventListener("click", () => send({ type: "app_menu_zoom", action: "out" }));

    const zoomPct = document.createElement("button");
    zoomPct.type = "button";
    zoomPct.className = "zoom-pct";
    zoomPct.title = "Reset zoom to 100%";
    zoomPct.textContent = `${msg.zoom_percent || 100}%`;
    zoomPct.addEventListener("click", () => send({ type: "app_menu_zoom", action: "reset" }));

    const zoomIn = document.createElement("button");
    zoomIn.type = "button";
    zoomIn.className = "zoom-btn";
    zoomIn.title = "Zoom in";
    zoomIn.textContent = "+";
    zoomIn.addEventListener("click", () => send({ type: "app_menu_zoom", action: "in" }));

    zoomCtrls.appendChild(zoomOut);
    zoomCtrls.appendChild(zoomPct);
    zoomCtrls.appendChild(zoomIn);
    zoomRow.appendChild(zoomLbl);
    zoomRow.appendChild(zoomCtrls);
    card.appendChild(zoomRow);

    addItem("Print...", "Ctrl+P", "print", false);
    addDivider();
    addItem("Focus Mode settings", "", "focus", false);
    addItem("Settings", "", "settings", false);
    addDivider();
    addItem("Exit", "", "exit", true);

    root.appendChild(card);
  }

  function renderProfileMenu(msg) {
    clearRoot(false);
    const card = document.createElement("div");
    card.className = "menu-card";
    card.setAttribute("role", "menu");

    const hdr = document.createElement("div");
    hdr.className = "menu-section-label";
    hdr.textContent = msg.is_private ? "Private Window · Profiles" : "Profiles";
    card.appendChild(hdr);

    for (const p of msg.profiles || []) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "menu-item" + (p.active ? " active-profile" : "");
      btn.setAttribute("role", "menuitem");
      const nameSpan = document.createElement("span");
      nameSpan.textContent = p.name;
      btn.appendChild(nameSpan);
      if (p.active) {
        const mark = document.createElement("span");
        mark.className = "menu-item-shortcut";
        mark.textContent = "Active";
        btn.appendChild(mark);
      }
      btn.addEventListener("click", () => {
        send({ type: "profile_menu_action", action: "switch_profile", profile_id: p.id });
      });
      card.appendChild(btn);
    }

    const div1 = document.createElement("div");
    div1.className = "menu-divider";
    card.appendChild(div1);

    const addForm = document.createElement("form");
    addForm.className = "inline-add-form";
    const addInput = document.createElement("input");
    addInput.className = "popover-input";
    addInput.type = "text";
    addInput.placeholder = "New profile name...";
    const addSubmit = document.createElement("button");
    addSubmit.type = "submit";
    addSubmit.className = "pop-btn primary";
    addSubmit.textContent = "Add";
    addForm.appendChild(addInput);
    addForm.appendChild(addSubmit);
    addForm.addEventListener("submit", (e) => {
      e.preventDefault();
      const val = addInput.value.trim();
      if (!val) return;
      send({ type: "profile_create_and_switch", name: val });
    });
    card.appendChild(addForm);

    const div2 = document.createElement("div");
    div2.className = "menu-divider";
    card.appendChild(div2);

    const privBtn = document.createElement("button");
    privBtn.type = "button";
    privBtn.className = "menu-item";
    const privLbl = document.createElement("span");
    privLbl.textContent = "Open Private Window";
    const privSc = document.createElement("span");
    privSc.className = "menu-item-shortcut";
    privSc.textContent = "Ctrl+Shift+N";
    privBtn.appendChild(privLbl);
    privBtn.appendChild(privSc);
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
    clearRoot(false);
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
    clearRoot(false);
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
    clearRoot(false);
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

  function renderBookmarkBarRename(msg) {
    clearRoot(false);
    const card = document.createElement("form");
    card.className = "popover-card";

    const heading = document.createElement("div");
    heading.className = "popover-title";
    heading.textContent = "Rename bookmark";
    card.appendChild(heading);

    const input = document.createElement("input");
    input.className = "popover-input";
    input.type = "text";
    input.value = msg.title || "";
    card.appendChild(input);

    const actions = document.createElement("div");
    actions.className = "popover-actions";
    const cancelBtn = document.createElement("button");
    cancelBtn.type = "button";
    cancelBtn.className = "pop-btn";
    cancelBtn.textContent = "Cancel";
    cancelBtn.addEventListener("click", () => send({ type: "close" }));

    const saveBtn = document.createElement("button");
    saveBtn.type = "submit";
    saveBtn.className = "pop-btn primary";
    saveBtn.textContent = "Save";

    actions.appendChild(cancelBtn);
    actions.appendChild(saveBtn);
    card.appendChild(actions);

    card.addEventListener("submit", (e) => {
      e.preventDefault();
      const val = input.value.trim();
      if (!val) return;
      send({ type: "bookmark_bar_rename_save", bookmark_id: msg.bookmark_id, title: val });
    });

    root.appendChild(card);
    input.focus();
    input.select();
  }

  function renderBookmarksOverflow(items) {
    clearRoot(false);
    const card = document.createElement("div");
    card.className = "menu-card overflow-card";
    card.setAttribute("role", "menu");

    for (const bm of items) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "overflow-item";
      btn.title = bm.url;

      if (isSafeFaviconUrl(bm.favicon_url)) {
        const img = document.createElement("img");
        img.className = "overflow-favicon";
        img.referrerPolicy = "no-referrer";
        img.alt = "";
        img.src = bm.favicon_url;
        btn.appendChild(img);
      }

      const label = document.createElement("span");
      label.className = "overflow-label";
      label.textContent = bm.title || bm.url;
      btn.appendChild(label);

      btn.addEventListener("click", () => {
        send({ type: "open_overflow_bookmark", url: bm.url, background: false });
      });
      btn.addEventListener("auxclick", (e) => {
        if (e.button === 1) {
          e.preventDefault();
          send({ type: "open_overflow_bookmark", url: bm.url, background: true });
        }
      });
      card.appendChild(btn);
    }

    root.appendChild(card);
  }

  function renderFocusUnlockModal(modal) {
    clearRoot(true);
    const backdrop = document.createElement("div");
    backdrop.className = "modal-backdrop";

    const card = document.createElement("div");
    card.className = "modal-card";
    card.setAttribute("role", "dialog");
    card.setAttribute("aria-modal", "true");

    const stepBadge = document.createElement("div");
    stepBadge.className = "modal-step-badge";
    if (modal.stage === "grid") {
      stepBadge.textContent = "Step 1 of 3 · Robot Verification";
    } else if (modal.stage === "typing") {
      stepBadge.textContent = "Step 2 of 3 · Anti-Impulse Typing Check";
    } else {
      stepBadge.textContent = "Step 3 of 3 · 30s Mandatory Cooldown";
    }
    card.appendChild(stepBadge);

    const title = document.createElement("div");
    title.className = "modal-title";
    title.textContent = modal.description || "Unlock Focus Mode";
    card.appendChild(title);

    if (modal.error) {
      const err = document.createElement("div");
      err.className = "modal-error";
      err.textContent = modal.error;
      card.appendChild(err);
    }

    if (modal.stage === "grid") {
      const sub = document.createElement("div");
      sub.className = "modal-sub";
      sub.textContent =
        "Select every matching tile below. Picking a wrong tile immediately generates a new grid.";
      card.appendChild(sub);

      const prompt = document.createElement("div");
      prompt.className = "captcha-prompt";
      const promptLeft = document.createElement("span");
      promptLeft.textContent = `Target: ${modal.target_color} ${modal.target_shape}s`;
      const promptRight = document.createElement("span");
      promptRight.textContent = `${modal.selected_count} / ${modal.target_count}`;
      prompt.appendChild(promptLeft);
      prompt.appendChild(promptRight);
      card.appendChild(prompt);

      const grid = document.createElement("div");
      grid.className = "captcha-grid";
      for (const tile of modal.grid || []) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "captcha-tile" + (tile.selected ? " selected" : "");
        btn.setAttribute("aria-pressed", tile.selected ? "true" : "false");
        btn.appendChild(makeShapeSvg(tile.shape, tile.color));
        btn.addEventListener("click", () => {
          send({ type: "focus_unlock_pick_tile", id: modal.id, index: tile.index });
        });
        grid.appendChild(btn);
      }
      card.appendChild(grid);

      const acts = document.createElement("div");
      acts.className = "popover-actions";
      const cancelBtn = document.createElement("button");
      cancelBtn.type = "button";
      cancelBtn.className = "pop-btn";
      cancelBtn.textContent = "Stay Focused (Cancel)";
      cancelBtn.addEventListener("click", () => send({ type: "focus_unlock_cancel" }));
      acts.appendChild(cancelBtn);
      card.appendChild(acts);
    } else if (modal.stage === "typing") {
      const sub = document.createElement("div");
      sub.className = "modal-sub";
      sub.textContent =
        "Type the exact 20-character code below manually with zero mistakes (copy/paste is disabled).";
      card.appendChild(sub);

      const codeBox = document.createElement("div");
      codeBox.className = "typing-code-box";
      codeBox.textContent = modal.typing_prompt || "";
      codeBox.addEventListener("copy", (e) => e.preventDefault());
      codeBox.addEventListener("contextmenu", (e) => e.preventDefault());
      card.appendChild(codeBox);

      const form = document.createElement("form");
      form.style.display = "flex";
      form.style.flexDirection = "column";
      form.style.gap = "10px";

      const input = document.createElement("input");
      input.type = "text";
      input.className = "typing-input";
      input.autocomplete = "off";
      input.spellcheck = false;
      input.placeholder = "Type code manually...";
      for (const evName of ["paste", "copy", "cut", "drop", "dragover", "contextmenu"]) {
        input.addEventListener(evName, (e) => e.preventDefault());
      }
      input.addEventListener("beforeinput", (e) => {
        if (
          e.inputType === "insertFromPaste" ||
          e.inputType === "insertFromDrop" ||
          e.inputType === "insertFromYank"
        ) {
          e.preventDefault();
        }
      });
      input.addEventListener("keydown", (e) => {
        const lower = (e.key || "").toLowerCase();
        if (
          ((e.ctrlKey || e.metaKey) && (lower === "v" || lower === "c" || lower === "x")) ||
          (e.shiftKey && e.key === "Insert")
        ) {
          e.preventDefault();
        }
      });
      form.appendChild(input);

      const acts = document.createElement("div");
      acts.className = "popover-actions";
      const cancelBtn = document.createElement("button");
      cancelBtn.type = "button";
      cancelBtn.className = "pop-btn";
      cancelBtn.textContent = "Stay Focused (Cancel)";
      cancelBtn.addEventListener("click", () => send({ type: "focus_unlock_cancel" }));

      const submitBtn = document.createElement("button");
      submitBtn.type = "submit";
      submitBtn.className = "pop-btn primary";
      submitBtn.textContent = "Verify Code";
      acts.appendChild(cancelBtn);
      acts.appendChild(submitBtn);
      form.appendChild(acts);

      form.addEventListener("submit", (e) => {
        e.preventDefault();
        send({ type: "focus_unlock_submit_typing", id: modal.id, typed: input.value });
      });

      card.appendChild(form);
      setTimeout(() => input.focus(), 0);
    } else {
      const sub = document.createElement("div");
      sub.className = "modal-sub";
      sub.textContent =
        "Keep Light Browser focused until the cooldown finishes. Closing this modal resets verification.";
      card.appendChild(sub);

      const box = document.createElement("div");
      box.className = "cooldown-box";
      const rem = Number(modal.remaining_secs || 0);
      const total = Math.max(1, Number(modal.total_secs || 30));

      const timerEl = document.createElement("div");
      timerEl.className = "cooldown-timer";
      timerEl.textContent = `00:${String(rem).padStart(2, "0")}`;
      box.appendChild(timerEl);

      const track = document.createElement("div");
      track.className = "cooldown-track";
      const fill = document.createElement("div");
      fill.className = "cooldown-fill";
      const pct = Math.min(100, Math.round(((total - rem) / total) * 100));
      fill.style.width = `${pct}%`;
      track.appendChild(fill);
      box.appendChild(track);

      const statusEl = document.createElement("div");
      statusEl.className = "cooldown-status" + (modal.paused ? " paused" : "");
      if (modal.ready) {
        statusEl.textContent = "Cooldown complete. You may confirm unlocking now.";
      } else if (modal.paused) {
        statusEl.textContent = "Paused — keep Light Browser focused to continue countdown.";
      } else {
        statusEl.textContent = "Waiting before unlocking...";
      }
      box.appendChild(statusEl);
      card.appendChild(box);

      const acts = document.createElement("div");
      acts.className = "popover-actions";
      const cancelBtn = document.createElement("button");
      cancelBtn.type = "button";
      cancelBtn.className = "pop-btn";
      cancelBtn.textContent = "Stay Focused (Cancel)";
      cancelBtn.addEventListener("click", () => send({ type: "focus_unlock_cancel" }));

      const confirmBtn = document.createElement("button");
      confirmBtn.type = "button";
      confirmBtn.className = "pop-btn danger";
      confirmBtn.textContent = modal.ready ? "Confirm Unlock" : `Wait (${rem}s)`;
      confirmBtn.disabled = !modal.ready;
      confirmBtn.addEventListener("click", () => {
        send({ type: "focus_unlock_confirm", id: modal.id });
      });

      acts.appendChild(cancelBtn);
      acts.appendChild(confirmBtn);
      card.appendChild(acts);
    }

    backdrop.appendChild(card);
    root.appendChild(backdrop);
  }

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      if (activeModalKind === "focus_unlock") {
        send({ type: "focus_unlock_cancel" });
      } else {
        send({ type: "close" });
      }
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
    } else if (msg.type === "app_menu") {
      renderAppMenu(msg);
    } else if (msg.type === "profile_menu") {
      renderProfileMenu(msg);
    } else if (msg.type === "permission_prompt") {
      renderPermissionPrompt(msg);
    } else if (msg.type === "adblock_popover") {
      renderAdblockPopover(msg);
    } else if (msg.type === "bookmark_popover") {
      renderBookmarkPopover(msg);
    } else if (msg.type === "bookmark_bar_menu" && Array.isArray(msg.items)) {
      renderMenu(msg.items, (action) =>
        send({ type: "bookmark_bar_menu_action", action, bookmark_id: msg.bookmark_id })
      );
    } else if (msg.type === "bookmark_bar_rename") {
      renderBookmarkBarRename(msg);
    } else if (msg.type === "bookmarks_overflow" && Array.isArray(msg.items)) {
      renderBookmarksOverflow(msg.items);
    } else if (msg.type === "focus_unlock_modal" && msg.modal) {
      renderFocusUnlockModal(msg.modal);
    } else if (msg.type === "suggestions" && Array.isArray(msg.items)) {
      renderSuggestions(msg.items, msg.highlighted ?? -1);
    }
  });

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", () => send({ type: "ready" }));
  } else {
    send({ type: "ready" });
  }
})();
