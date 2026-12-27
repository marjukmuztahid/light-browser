(() => {
  const SVG_NS = "http://www.w3.org/2000/svg";

  const btnSidebar = document.getElementById("btn-sidebar");
  const btnBack = document.getElementById("btn-back");
  const btnForward = document.getElementById("btn-forward");
  const btnRefresh = document.getElementById("btn-refresh");
  const iconRefresh = document.getElementById("icon-refresh");
  const iconStop = document.getElementById("icon-stop");
  const btnHome = document.getElementById("btn-home");
  const btnFocus = document.getElementById("btn-focus");
  const focusDot = document.getElementById("focus-dot");
  const focusLabel = document.getElementById("focus-label");
  const btnAdblock = document.getElementById("btn-adblock");
  const adblockCount = document.getElementById("adblock-count");
  const btnBookmark = document.getElementById("btn-bookmark");
  const btnProfile = document.getElementById("btn-profile");
  const profileLabel = document.getElementById("profile-label");
  const btnMenu = document.getElementById("btn-menu");
  const downloadsDot = document.getElementById("downloads-dot");
  const btnNewTab = document.getElementById("btn-new-tab");
  const form = document.getElementById("omnibox-form");
  const omniboxWrap = form.querySelector(".omnibox-wrap");
  const omniboxProgress = document.getElementById("omnibox-progress");
  const securityBadge = document.getElementById("security-badge");
  const iconLock = document.getElementById("icon-lock");
  const iconWarn = document.getElementById("icon-warn");
  const securityText = document.getElementById("security-text");
  const addressBar = document.getElementById("address-bar");
  const sidebar = document.getElementById("sidebar");
  const workspaceBar = document.getElementById("workspace-bar");
  const tabList = document.getElementById("tab-list");
  const bookmarksBar = document.getElementById("bookmarks-bar");
  const bookmarksBarItems = document.getElementById("bookmarks-bar-items");
  const btnBookmarksOverflow = document.getElementById("btn-bookmarks-overflow");
  const panelView = document.getElementById("panel-view");
  const panelTitle = document.getElementById("panel-title");
  const panelBody = document.getElementById("panel-body");
  const btnClosePanel = document.getElementById("btn-close-panel");
  const importInput = document.getElementById("bookmark-import-input");

  let currentUrl = "";
  let isLoading = false;
  let editing = false;
  let draggedTabId = null;
  let activePanel = null;
  let bookmarkSearch = "";
  let historySearch = "";
  let currentBookmarkFolderId = null;
  let activeWorkspaceId = 1;
  let activeWorkspaceProfileId = 1;
  let focusMasterEnabled = false;
  let currentBookmarksBar = [];
  let overflowStartIndex = 0;

  function send(payload) {
    window.chrome.webview.postMessage(payload);
  }

  function makeSvg(paths, className) {
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", "0 0 16 16");
    svg.setAttribute("aria-hidden", "true");
    if (className) svg.setAttribute("class", className);
    for (const def of paths) {
      const el = document.createElementNS(SVG_NS, def.tag || "path");
      for (const [k, v] of Object.entries(def)) {
        if (k !== "tag") el.setAttribute(k, v);
      }
      svg.appendChild(el);
    }
    return svg;
  }

  function isSafeFaviconUrl(url) {
    if (typeof url !== "string" || !url) return false;
    return (
      url.startsWith("https://") ||
      url.startsWith("http://") ||
      url.startsWith("data:image/")
    );
  }

  function makeFallbackIcon() {
    return makeSvg(
      [
        {
          tag: "circle",
          cx: "8",
          cy: "8",
          r: "5.5",
          fill: "none",
          stroke: "currentColor",
          "stroke-width": "1.3",
        },
        {
          d: "M2.8 8h10.4M8 2.5c1.8 1.6 1.8 9.4 0 11M8 2.5c-1.8 1.6-1.8 9.4 0 11",
          fill: "none",
          stroke: "currentColor",
          "stroke-width": "1.1",
        },
      ],
      "tab-favicon-fallback"
    );
  }

  function makePinIcon() {
    return makeSvg(
      [
        {
          d: "M5.5 2.5h5l-.8 4.2 1.8 1.8v1H8.6v4l-.6.8-.6-.8v-4H4.5v-1l1.8-1.8z",
          fill: "currentColor",
        },
      ],
      "tab-pin-badge"
    );
  }

  function makeSpeakerIcon(muted) {
    if (muted) {
      return makeSvg([
        {
          d: "M3 6.2h2.4L8.5 3.5v9l-3.1-2.7H3z",
          fill: "none",
          stroke: "currentColor",
          "stroke-width": "1.3",
          "stroke-linejoin": "round",
        },
        {
          d: "M10.8 6l3 4m0-4l-3 4",
          fill: "none",
          stroke: "currentColor",
          "stroke-width": "1.4",
          "stroke-linecap": "round",
        },
      ]);
    }
    return makeSvg([
      {
        d: "M3 6.2h2.4L8.5 3.5v9l-3.1-2.7H3z",
        fill: "none",
        stroke: "currentColor",
        "stroke-width": "1.3",
        "stroke-linejoin": "round",
      },
      {
        d: "M10.8 5.5a3.5 3.5 0 0 1 0 5M12.5 3.8a6 6 0 0 1 0 8.4",
        fill: "none",
        stroke: "currentColor",
        "stroke-width": "1.3",
        "stroke-linecap": "round",
      },
    ]);
  }

  function makeCloseIcon() {
    return makeSvg([
      {
        d: "M4.5 4.5l7 7m0-7l-7 7",
        fill: "none",
        stroke: "currentColor",
        "stroke-width": "1.5",
        "stroke-linecap": "round",
      },
    ]);
  }

  function formatBytes(n) {
    if (!Number.isFinite(n) || n < 0) return "";
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
    if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
    return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }

  function formatTime(unixSec) {
    if (!unixSec) return "";
    return new Date(unixSec * 1000).toLocaleString();
  }

  function makeBookmarkFallbackIcon() {
    return makeSvg(
      [
        {
          tag: "circle",
          cx: "8",
          cy: "8",
          r: "5.5",
          fill: "none",
          stroke: "currentColor",
          "stroke-width": "1.35",
        },
        {
          d: "M2.8 8h10.4M8 2.5c1.8 1.6 1.8 9.4 0 11M8 2.5c-1.8 1.6-1.8 9.4 0 11",
          fill: "none",
          stroke: "currentColor",
          "stroke-width": "1.1",
        },
      ],
      "bm-favicon-fallback"
    );
  }

  function layoutBookmarksBar() {
    if (bookmarksBar.hidden) return;
    const buttons = Array.from(bookmarksBarItems.querySelectorAll(".bm-item"));
    if (buttons.length === 0) {
      btnBookmarksOverflow.hidden = true;
      overflowStartIndex = 0;
      return;
    }
    for (const btn of buttons) {
      btn.hidden = false;
    }
    btnBookmarksOverflow.hidden = true;

    const containerRight = bookmarksBarItems.getBoundingClientRect().right;
    let firstOverflow = -1;
    for (let i = 0; i < buttons.length; i++) {
      if (buttons[i].getBoundingClientRect().right > containerRight + 1) {
        firstOverflow = i;
        break;
      }
    }
    if (firstOverflow === -1) {
      overflowStartIndex = buttons.length;
      return;
    }

    btnBookmarksOverflow.hidden = false;
    const adjustedRight = bookmarksBarItems.getBoundingClientRect().right;
    firstOverflow = buttons.length;
    for (let i = 0; i < buttons.length; i++) {
      if (buttons[i].getBoundingClientRect().right > adjustedRight + 1) {
        firstOverflow = i;
        break;
      }
    }
    for (let i = firstOverflow; i < buttons.length; i++) {
      buttons[i].hidden = true;
    }
    overflowStartIndex = firstOverflow;
    btnBookmarksOverflow.hidden = firstOverflow >= buttons.length;
  }

  function renderBookmarksBar(items, showBar) {
    bookmarksBar.hidden = !showBar;
    currentBookmarksBar = Array.isArray(items) ? items : [];
    if (!showBar) return;

    bookmarksBarItems.textContent = "";
    if (currentBookmarksBar.length === 0) {
      const hint = document.createElement("span");
      hint.className = "bm-empty-hint";
      hint.textContent = "Press Ctrl+D to add bookmarks to this workspace";
      bookmarksBarItems.appendChild(hint);
      btnBookmarksOverflow.hidden = true;
      overflowStartIndex = 0;
      return;
    }

    for (const bm of currentBookmarksBar) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "bm-item";
      btn.title = bm.title ? `${bm.title}\n${bm.url}` : bm.url;

      const favWrap = document.createElement("span");
      favWrap.className = "bm-favicon-wrap";
      if (isSafeFaviconUrl(bm.favicon_url)) {
        const img = document.createElement("img");
        img.className = "bm-favicon";
        img.referrerPolicy = "no-referrer";
        img.alt = "";
        img.src = bm.favicon_url;
        img.addEventListener("error", () => {
          favWrap.textContent = "";
          favWrap.appendChild(makeBookmarkFallbackIcon());
        });
        favWrap.appendChild(img);
      } else {
        favWrap.appendChild(makeBookmarkFallbackIcon());
      }
      btn.appendChild(favWrap);

      const titleEl = document.createElement("span");
      titleEl.className = "bm-title";
      titleEl.textContent = bm.title || bm.url;
      btn.appendChild(titleEl);

      btn.addEventListener("click", () => {
        send({ type: "open_bookmark_bar_item", url: bm.url, background: false });
      });
      btn.addEventListener("auxclick", (e) => {
        if (e.button === 1) {
          e.preventDefault();
          send({ type: "open_bookmark_bar_item", url: bm.url, background: true });
        }
      });
      btn.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        send({
          type: "open_bookmark_bar_menu",
          bookmark_id: bm.id,
          x: e.clientX,
          y: e.clientY,
        });
      });

      bookmarksBarItems.appendChild(btn);
    }

    requestAnimationFrame(layoutBookmarksBar);
  }

  if (typeof ResizeObserver === "function") {
    const bmObs = new ResizeObserver(() => layoutBookmarksBar());
    bmObs.observe(bookmarksBar);
  }

  function renderWorkspaces(workspaces, currentWsId, isPrivate) {
    if (isPrivate || !Array.isArray(workspaces) || workspaces.length === 0) {
      workspaceBar.hidden = true;
      return;
    }
    workspaceBar.hidden = false;
    workspaceBar.textContent = "";

    for (const ws of workspaces) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "ws-pill" + (ws.id === currentWsId ? " active" : "");
      btn.textContent = ws.name;
      btn.title = `${ws.name} (Profile: ${ws.profile_name})`;
      btn.setAttribute("aria-pressed", ws.id === currentWsId ? "true" : "false");
      if (ws.id === currentWsId) {
        activeWorkspaceProfileId = ws.profile_id || 1;
      }
      btn.addEventListener("click", () => {
        if (ws.id !== currentWsId) {
          send({ type: "switch_workspace", workspace_id: ws.id });
        }
      });
      workspaceBar.appendChild(btn);
    }

    const addBtn = document.createElement("button");
    addBtn.type = "button";
    addBtn.className = "ws-add-btn";
    addBtn.title = "New workspace";
    addBtn.setAttribute("aria-label", "New workspace");
    addBtn.textContent = "+";
    addBtn.addEventListener("click", () => {
      const name = window.prompt("New workspace name:");
      if (name && name.trim()) {
        send({
          type: "create_workspace",
          name: name.trim(),
          profile_id: activeWorkspaceProfileId,
        });
      }
    });
    workspaceBar.appendChild(addBtn);
  }

  function renderTabs(tabs, activeTabId) {
    tabList.textContent = "";
    let seenPinned = false;
    let addedDivider = false;

    for (const tab of tabs) {
      if (tab.pinned) {
        seenPinned = true;
      } else if (seenPinned && !addedDivider) {
        const divider = document.createElement("div");
        divider.className = "tab-divider";
        tabList.appendChild(divider);
        addedDivider = true;
      }

      const item = document.createElement("div");
      item.className =
        "tab-item" +
        (tab.id === activeTabId ? " active" : "") +
        (tab.is_sleeping ? " sleeping" : "");
      item.setAttribute("role", "tab");
      item.setAttribute("aria-selected", tab.id === activeTabId ? "true" : "false");
      item.draggable = true;
      item.dataset.tabId = String(tab.id);
      const baseTitle = tab.title || tab.url || "New Tab";
      item.title = tab.is_sleeping ? `${baseTitle} (Sleeping)` : baseTitle;

      const favWrap = document.createElement("span");
      favWrap.className = "tab-favicon-wrap";
      if (isSafeFaviconUrl(tab.favicon_url)) {
        const img = document.createElement("img");
        img.className = "tab-favicon";
        img.referrerPolicy = "no-referrer";
        img.alt = "";
        img.src = tab.favicon_url;
        img.addEventListener("error", () => {
          favWrap.textContent = "";
          favWrap.appendChild(makeFallbackIcon());
        });
        favWrap.appendChild(img);
      } else {
        favWrap.appendChild(makeFallbackIcon());
      }
      item.appendChild(favWrap);

      if (tab.pinned) {
        item.appendChild(makePinIcon());
      }

      const titleEl = document.createElement("span");
      titleEl.className = "tab-title";
      titleEl.textContent = tab.title || "New Tab";
      item.appendChild(titleEl);

      if (tab.is_playing_audio || tab.is_muted) {
        const audioBtn = document.createElement("button");
        audioBtn.type = "button";
        audioBtn.className =
          "tab-action-btn tab-audio-btn" + (tab.is_muted ? " muted" : "");
        audioBtn.title = tab.is_muted ? "Unmute tab" : "Mute tab";
        audioBtn.setAttribute("aria-label", audioBtn.title);
        audioBtn.appendChild(makeSpeakerIcon(tab.is_muted));
        audioBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          send({ type: "toggle_mute", tab_id: tab.id });
        });
        item.appendChild(audioBtn);
      }

      const closeBtn = document.createElement("button");
      closeBtn.type = "button";
      closeBtn.className = "tab-action-btn tab-close-btn";
      closeBtn.title = "Close tab (Ctrl+W)";
      closeBtn.setAttribute("aria-label", "Close tab");
      closeBtn.appendChild(makeCloseIcon());
      closeBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        send({ type: "close_tab", tab_id: tab.id });
      });
      item.appendChild(closeBtn);

      item.addEventListener("click", () => {
        send({ type: "activate_tab", tab_id: tab.id });
      });

      item.addEventListener("auxclick", (e) => {
        if (e.button === 1) {
          e.preventDefault();
          send({ type: "close_tab", tab_id: tab.id });
        }
      });

      item.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        send({
          type: "open_tab_menu",
          tab_id: tab.id,
          x: e.clientX,
          y: e.clientY,
        });
      });

      item.addEventListener("dragstart", (e) => {
        draggedTabId = tab.id;
        item.classList.add("dragging");
        if (e.dataTransfer) {
          e.dataTransfer.effectAllowed = "move";
          e.dataTransfer.setData("text/plain", String(tab.id));
        }
      });

      item.addEventListener("dragover", (e) => {
        if (draggedTabId === null || draggedTabId === tab.id) return;
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
        item.classList.add("drag-over");
      });

      item.addEventListener("dragleave", () => {
        item.classList.remove("drag-over");
      });

      item.addEventListener("drop", (e) => {
        e.preventDefault();
        item.classList.remove("drag-over");
        if (draggedTabId !== null && draggedTabId !== tab.id) {
          send({
            type: "reorder_tab",
            dragged_id: draggedTabId,
            target_id: tab.id,
          });
        }
        draggedTabId = null;
      });

      item.addEventListener("dragend", () => {
        draggedTabId = null;
        item.classList.remove("dragging");
        for (const el of tabList.querySelectorAll(".drag-over")) {
          el.classList.remove("drag-over");
        }
      });

      tabList.appendChild(item);
    }
  }

  function makeFolderIcon() {
    return makeSvg([
      {
        d: "M2.25 4.25A1.25 1.25 0 0 1 3.5 3h2.9l1.35 1.5h4.75a1.25 1.25 0 0 1 1.25 1.25v6a1.25 1.25 0 0 1-1.25 1.25h-9A1.25 1.25 0 0 1 2.25 11.75z",
        fill: "none",
        stroke: "currentColor",
        "stroke-width": "1.75",
        "stroke-linecap": "round",
        "stroke-linejoin": "round",
      },
    ]);
  }

  function createPanelContainer() {
    const wrap = document.createElement("div");
    wrap.className = "panel-container";
    panelBody.appendChild(wrap);
    return wrap;
  }

  // ---- Built-in Panel Renderers (all plain-text via textContent) ----

  function renderBookmarksPanel(items, status) {
    panelTitle.textContent = "Bookmarks";
    panelBody.textContent = "";
    const host = createPanelContainer();

    if (status) {
      const banner = document.createElement("div");
      banner.className = "status-banner";
      banner.textContent = status;
      host.appendChild(banner);
    }

    const controls = document.createElement("div");
    controls.className = "panel-controls";

    const searchInput = document.createElement("input");
    searchInput.className = "field-input grow";
    searchInput.type = "search";
    searchInput.placeholder = "Search bookmarks...";
    searchInput.value = bookmarkSearch;
    searchInput.addEventListener("input", () => {
      bookmarkSearch = searchInput.value;
      send({ type: "query_bookmarks", query: bookmarkSearch });
    });
    controls.appendChild(searchInput);

    const folderInput = document.createElement("input");
    folderInput.className = "field-input";
    folderInput.type = "text";
    folderInput.placeholder = "New folder name";
    controls.appendChild(folderInput);

    const addFolderBtn = document.createElement("button");
    addFolderBtn.type = "button";
    addFolderBtn.className = "btn";
    addFolderBtn.textContent = "+ Folder";
    addFolderBtn.addEventListener("click", () => {
      const title = folderInput.value.trim();
      if (!title) return;
      send({
        type: "create_bookmark_folder",
        parent_id: currentBookmarkFolderId,
        title,
      });
      folderInput.value = "";
    });
    controls.appendChild(addFolderBtn);

    const importBtn = document.createElement("button");
    importBtn.type = "button";
    importBtn.className = "btn";
    importBtn.textContent = "Import HTML";
    importBtn.addEventListener("click", () => {
      importInput.value = "";
      importInput.click();
    });
    controls.appendChild(importBtn);
    host.appendChild(controls);

    // Folder breadcrumb when not searching
    if (!bookmarkSearch.trim() && currentBookmarkFolderId !== null) {
      const backBar = document.createElement("div");
      backBar.className = "panel-controls";
      const upBtn = document.createElement("button");
      upBtn.type = "button";
      upBtn.className = "btn";
      const curFolder = items.find((b) => b.id === currentBookmarkFolderId);
      upBtn.textContent = "← Up";
      upBtn.addEventListener("click", () => {
        currentBookmarkFolderId = curFolder ? curFolder.parent_id : null;
        renderBookmarksPanel(items, null);
      });
      const label = document.createElement("span");
      label.className = "setting-hint";
      label.textContent = curFolder ? `Folder: ${curFolder.title}` : "Folder";
      backBar.appendChild(upBtn);
      backBar.appendChild(label);
      host.appendChild(backBar);
    }

    const visible = bookmarkSearch.trim()
      ? items
      : items.filter((b) => (b.parent_id ?? null) === currentBookmarkFolderId);

    const card = document.createElement("div");
    card.className = "list-card";

    if (visible.length === 0) {
      const empty = document.createElement("div");
      empty.className = "empty-state";
      empty.textContent = bookmarkSearch.trim()
        ? "No matching bookmarks."
        : "No bookmarks in this folder yet. Press Ctrl+D on any page to bookmark it.";
      card.appendChild(empty);
    } else {
      for (const bm of visible) {
        const row = document.createElement("div");
        row.className = "list-row";

        const main = document.createElement("div");
        main.className = "row-main";

        const title = document.createElement("div");
        title.className = "row-title link";
        if (bm.is_folder) {
          title.appendChild(makeFolderIcon());
          const span = document.createElement("span");
          span.textContent = bm.title;
          title.appendChild(span);
        } else {
          title.textContent = bm.title;
        }
        title.addEventListener("click", () => {
          if (bm.is_folder) {
            currentBookmarkFolderId = bm.id;
            renderBookmarksPanel(items, null);
          } else {
            send({ type: "open_url_from_panel", url: bm.url, new_tab: false });
          }
        });
        main.appendChild(title);

        if (!bm.is_folder) {
          const sub = document.createElement("div");
          sub.className = "row-sub";
          sub.textContent = bm.url;
          main.appendChild(sub);
        }
        row.appendChild(main);

        const actions = document.createElement("div");
        actions.className = "row-actions";

        if (!bm.is_folder) {
          const newTabBtn = document.createElement("button");
          newTabBtn.type = "button";
          newTabBtn.className = "btn";
          newTabBtn.textContent = "New tab";
          newTabBtn.addEventListener("click", () => {
            send({ type: "open_url_from_panel", url: bm.url, new_tab: true });
          });
          actions.appendChild(newTabBtn);
        }

        const renameBtn = document.createElement("button");
        renameBtn.type = "button";
        renameBtn.className = "btn";
        renameBtn.textContent = "Rename";
        renameBtn.addEventListener("click", () => {
          const updated = window.prompt("Rename:", bm.title);
          if (updated && updated.trim()) {
            send({ type: "rename_bookmark", id: bm.id, title: updated.trim() });
          }
        });
        actions.appendChild(renameBtn);

        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn btn-danger";
        delBtn.textContent = "Delete";
        delBtn.addEventListener("click", () => {
          if (bm.id === currentBookmarkFolderId) currentBookmarkFolderId = null;
          send({ type: "delete_bookmark", id: bm.id });
        });
        actions.appendChild(delBtn);

        row.appendChild(actions);
        card.appendChild(row);
      }
    }

    host.appendChild(card);
  }

  function renderHistoryPanel(items, status, isPrivate) {
    panelTitle.textContent = "History";
    panelBody.textContent = "";
    const host = createPanelContainer();

    if (isPrivate) {
      const banner = document.createElement("div");
      banner.className = "status-banner";
      banner.textContent = "Private window: browsing history is not saved.";
      host.appendChild(banner);
    }

    if (status) {
      const banner = document.createElement("div");
      banner.className = "status-banner";
      banner.textContent = status;
      host.appendChild(banner);
    }

    const searchRow = document.createElement("div");
    searchRow.className = "panel-controls";
    const searchInput = document.createElement("input");
    searchInput.className = "field-input grow";
    searchInput.type = "search";
    searchInput.placeholder = "Search history by title or URL...";
    searchInput.value = historySearch;
    searchInput.addEventListener("input", () => {
      historySearch = searchInput.value;
      send({ type: "query_history", query: historySearch });
    });
    searchRow.appendChild(searchInput);
    host.appendChild(searchRow);

    const clearRow = document.createElement("div");
    clearRow.className = "panel-controls";

    const rangeSelect = document.createElement("select");
    rangeSelect.className = "field-select";
    for (const [val, label] of [
      ["hour", "Last hour"],
      ["day", "Last 24 hours"],
      ["week", "Last 7 days"],
      ["month", "Last 30 days"],
      ["all", "All time"],
      ["custom", "Custom date range"],
    ]) {
      const opt = document.createElement("option");
      opt.value = val;
      opt.textContent = label;
      rangeSelect.appendChild(opt);
    }
    clearRow.appendChild(rangeSelect);

    const startDate = document.createElement("input");
    startDate.type = "date";
    startDate.className = "field-input";
    startDate.hidden = true;
    clearRow.appendChild(startDate);

    const endDate = document.createElement("input");
    endDate.type = "date";
    endDate.className = "field-input";
    endDate.hidden = true;
    clearRow.appendChild(endDate);

    rangeSelect.addEventListener("change", () => {
      const isCustom = rangeSelect.value === "custom";
      startDate.hidden = !isCustom;
      endDate.hidden = !isCustom;
    });

    const cookieLabel = document.createElement("label");
    cookieLabel.className = "checkbox-label";
    const cookieCheck = document.createElement("input");
    cookieCheck.type = "checkbox";
    cookieCheck.className = "lb-switch";
    cookieLabel.appendChild(cookieCheck);
    cookieLabel.appendChild(document.createTextNode("Also clear cookies and cache"));
    clearRow.appendChild(cookieLabel);

    const clearBtn = document.createElement("button");
    clearBtn.type = "button";
    clearBtn.className = "btn btn-danger";
    clearBtn.textContent = "Clear";
    clearBtn.addEventListener("click", () => {
      const nowSec = Math.floor(Date.now() / 1000);
      let startTs = null;
      let endTs = null;
      switch (rangeSelect.value) {
        case "hour":
          startTs = nowSec - 3600;
          break;
        case "day":
          startTs = nowSec - 86400;
          break;
        case "week":
          startTs = nowSec - 7 * 86400;
          break;
        case "month":
          startTs = nowSec - 30 * 86400;
          break;
        case "custom":
          if (startDate.value) {
            startTs = Math.floor(new Date(startDate.value + "T00:00:00").getTime() / 1000);
          }
          if (endDate.value) {
            endTs = Math.floor(new Date(endDate.value + "T23:59:59").getTime() / 1000);
          }
          break;
        default:
          break;
      }
      send({
        type: "clear_history",
        start_ts: startTs,
        end_ts: endTs,
        clear_cookies_cache: cookieCheck.checked,
      });
    });
    clearRow.appendChild(clearBtn);
    host.appendChild(clearRow);

    const card = document.createElement("div");
    card.className = "list-card";

    if (items.length === 0) {
      const empty = document.createElement("div");
      empty.className = "empty-state";
      empty.textContent = "No history entries found.";
      card.appendChild(empty);
    } else {
      for (const h of items) {
        const row = document.createElement("div");
        row.className = "list-row";

        const main = document.createElement("div");
        main.className = "row-main";

        const title = document.createElement("div");
        title.className = "row-title link";
        title.textContent = h.title || h.url;
        title.addEventListener("click", () => {
          send({ type: "open_url_from_panel", url: h.url, new_tab: false });
        });
        main.appendChild(title);

        const sub = document.createElement("div");
        sub.className = "row-sub";
        sub.textContent = `${h.url} · ${formatTime(h.visited_at)}`;
        main.appendChild(sub);
        row.appendChild(main);

        const actions = document.createElement("div");
        actions.className = "row-actions";
        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn btn-danger";
        delBtn.textContent = "Delete";
        delBtn.addEventListener("click", () => {
          send({ type: "delete_history_entry", id: h.id });
        });
        actions.appendChild(delBtn);
        row.appendChild(actions);

        card.appendChild(row);
      }
    }

    host.appendChild(card);
  }

  function renderDownloadsPanel(items) {
    panelTitle.textContent = "Downloads";
    panelBody.textContent = "";
    const host = createPanelContainer();

    const card = document.createElement("div");
    card.className = "list-card";

    if (items.length === 0) {
      const empty = document.createElement("div");
      empty.className = "empty-state";
      empty.textContent = "No downloads yet.";
      card.appendChild(empty);
    } else {
      for (const dl of items) {
        const row = document.createElement("div");
        row.className = "list-row";

        const main = document.createElement("div");
        main.className = "row-main";

        const title = document.createElement("div");
        title.className = "row-title";
        // Plain text filename only.
        title.textContent = dl.file_name;
        main.appendChild(title);

        const sub = document.createElement("div");
        sub.className = "row-sub";
        const sizeText =
          dl.total_bytes > 0
            ? `${formatBytes(dl.received_bytes)} / ${formatBytes(dl.total_bytes)}`
            : formatBytes(dl.received_bytes);
        const stateLabel =
          dl.state === "completed"
            ? "Completed"
            : dl.state === "in_progress"
              ? "Downloading"
              : "Interrupted";
        sub.textContent = `${stateLabel}${sizeText ? " · " + sizeText : ""} · ${dl.url}`;
        main.appendChild(sub);

        if (dl.state === "in_progress" && dl.total_bytes > 0) {
          const track = document.createElement("div");
          track.className = "progress-track";
          const fill = document.createElement("div");
          fill.className = "progress-fill";
          const pct = Math.min(100, Math.round((dl.received_bytes / dl.total_bytes) * 100));
          fill.style.width = `${pct}%`;
          track.appendChild(fill);
          main.appendChild(track);
        }

        row.appendChild(main);

        const actions = document.createElement("div");
        actions.className = "row-actions";

        if (dl.state === "in_progress") {
          const cancelBtn = document.createElement("button");
          cancelBtn.type = "button";
          cancelBtn.className = "btn btn-danger";
          cancelBtn.textContent = "Cancel";
          cancelBtn.addEventListener("click", () => {
            send({ type: "cancel_download", id: dl.id });
          });
          actions.appendChild(cancelBtn);
        } else if (dl.state === "completed") {
          const openBtn = document.createElement("button");
          openBtn.type = "button";
          openBtn.className = "btn";
          openBtn.textContent = "Open file";
          openBtn.addEventListener("click", () => {
            send({ type: "open_download", path: dl.file_path });
          });
          actions.appendChild(openBtn);

          const folderBtn = document.createElement("button");
          folderBtn.type = "button";
          folderBtn.className = "btn";
          folderBtn.textContent = "Show in folder";
          folderBtn.addEventListener("click", () => {
            send({ type: "show_download_in_folder", path: dl.file_path });
          });
          actions.appendChild(folderBtn);
        }

        row.appendChild(actions);
        card.appendChild(row);
      }
    }

    host.appendChild(card);
  }

  function formatMinutesTime(totalMin) {
    const h = Math.floor(totalMin / 60) % 24;
    const m = totalMin % 60;
    return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
  }

  function parseMinutesTime(hhmm) {
    const parts = String(hhmm || "09:00").split(":");
    const h = Math.max(0, Math.min(23, Number(parts[0]) || 0));
    const m = Math.max(0, Math.min(59, Number(parts[1]) || 0));
    return h * 60 + m;
  }

  function formatDurationMMSS(secs) {
    const m = Math.floor(secs / 60);
    const s = secs % 60;
    return `${m}:${String(s).padStart(2, "0")}`;
  }

  function renderFocusPanel(msg) {
    panelTitle.textContent = "Focus Mode & Time Limits";
    panelBody.textContent = "";
    const host = createPanelContainer();

    const cfg = msg.config || {};
    const rules = msg.rules || [];
    const toggles = cfg.toggles || {};

    if (msg.status) {
      const banner = document.createElement("div");
      banner.className = "status-banner";
      banner.textContent = msg.status;
      host.appendChild(banner);
    }

    // Master switch + External Rules JSON
    const masterGroup = document.createElement("div");
    masterGroup.className = "setting-group";
    const mh = document.createElement("h2");
    mh.textContent = "Master Switch";
    masterGroup.appendChild(mh);

    const mRow = document.createElement("div");
    mRow.className = "setting-row";
    const mLeft = document.createElement("div");
    const mLbl = document.createElement("div");
    mLbl.className = "setting-label";
    mLbl.textContent = "Enable Focus Mode";
    const mHint = document.createElement("div");
    mHint.className = "setting-hint";
    mHint.textContent =
      "Applies to every profile and private window. Turning off any active block or raising a limit requires the visual robot grid, exact typing check, and a 30-second focused cooldown.";
    mLeft.appendChild(mLbl);
    mLeft.appendChild(mHint);

    const mToggle = document.createElement("input");
    mToggle.type = "checkbox";
    mToggle.className = "lb-switch";
    mToggle.checked = Boolean(cfg.master_enabled);
    mToggle.addEventListener("change", () => {
      send({ type: "focus_set_master", enabled: mToggle.checked });
    });
    mRow.appendChild(mLeft);
    mRow.appendChild(mToggle);
    masterGroup.appendChild(mRow);

    const rulesRow = document.createElement("div");
    rulesRow.className = "setting-row";
    const rLeft = document.createElement("div");
    const rLbl = document.createElement("div");
    rLbl.className = "setting-label";
    rLbl.textContent = "Updatable rules JSON";
    const rHint = document.createElement("div");
    rHint.className = "setting-hint";
    rHint.textContent = msg.rules_path || "";
    rLeft.appendChild(rLbl);
    rLeft.appendChild(rHint);
    const reloadBtn = document.createElement("button");
    reloadBtn.type = "button";
    reloadBtn.className = "btn";
    reloadBtn.textContent = "Reload rules JSON";
    reloadBtn.addEventListener("click", () => send({ type: "focus_reload_rules" }));
    rulesRow.appendChild(rLeft);
    rulesRow.appendChild(reloadBtn);
    masterGroup.appendChild(rulesRow);
    host.appendChild(masterGroup);

    // Platform rules grouped by platform
    const byPlatform = new Map();
    for (const r of rules) {
      if (!byPlatform.has(r.platform)) byPlatform.set(r.platform, []);
      byPlatform.get(r.platform).push(r);
    }

    const platGroup = document.createElement("div");
    platGroup.className = "setting-group";
    const plh = document.createElement("h2");
    plh.textContent = "Platform Controls";
    platGroup.appendChild(plh);

    for (const [platform, pRules] of byPlatform.entries()) {
      for (const r of pRules) {
        const row = document.createElement("div");
        row.className = "setting-row";
        const left = document.createElement("div");
        const lbl = document.createElement("div");
        lbl.className = "setting-label";
        lbl.textContent = `${platform} — ${r.label}`;
        const hint = document.createElement("div");
        hint.className = "setting-hint";
        const parts = [];
        if (r.block_whole_site) parts.push("Blocks whole site");
        if (r.block_paths && r.block_paths.length) {
          parts.push(`Blocks ${r.block_paths.join(", ")}`);
        }
        if (r.hide_selectors && r.hide_selectors.length) {
          parts.push(`Hides ${r.hide_selectors.length} page element(s)`);
        }
        if (r.disable_autoplay) parts.push("Stops autoplay");
        hint.textContent = parts.join(" · ");
        left.appendChild(lbl);
        left.appendChild(hint);

        const cb = document.createElement("input");
        cb.type = "checkbox";
        cb.className = "lb-switch";
        cb.checked = Boolean(toggles[r.id]);
        cb.addEventListener("change", () => {
          send({ type: "focus_set_rule", rule_id: r.id, enabled: cb.checked });
        });
        row.appendChild(left);
        row.appendChild(cb);
        platGroup.appendChild(row);
      }
    }
    host.appendChild(platGroup);

    // Daily Time Limits
    const limGroup = document.createElement("div");
    limGroup.className = "setting-group";
    const lh = document.createElement("h2");
    lh.textContent = "Daily Time Limits";
    limGroup.appendChild(lh);

    const limForm = document.createElement("div");
    limForm.className = "panel-controls";
    const limHost = document.createElement("input");
    limHost.className = "field-input grow";
    limHost.type = "text";
    limHost.placeholder = "Website (e.g. youtube.com)";
    const limMins = document.createElement("input");
    limMins.className = "field-input";
    limMins.type = "number";
    limMins.min = "1";
    limMins.max = "1440";
    limMins.value = "30";
    limMins.style.width = "88px";
    const limBtn = document.createElement("button");
    limBtn.type = "button";
    limBtn.className = "btn btn-primary";
    limBtn.textContent = "Set limit (min/day)";
    limBtn.addEventListener("click", () => {
      const host = limHost.value.trim();
      const minutes = Math.max(1, Number(limMins.value) || 1);
      if (!host) return;
      send({ type: "focus_set_time_limit", host, minutes });
      limHost.value = "";
    });
    limForm.appendChild(limHost);
    limForm.appendChild(limMins);
    limForm.appendChild(limBtn);
    limGroup.appendChild(limForm);

    const limits = cfg.time_limits || [];
    if (limits.length === 0) {
      const empty = document.createElement("div");
      empty.className = "setting-hint";
      empty.textContent = "No daily time limits set. Counts only while visible in the focused window and resets at midnight.";
      limGroup.appendChild(empty);
    } else {
      for (const l of limits) {
        const row = document.createElement("div");
        row.className = "setting-row";
        const left = document.createElement("div");
        const lbl = document.createElement("div");
        lbl.className = "setting-label";
        lbl.textContent = l.host;
        const hint = document.createElement("div");
        hint.className = "setting-hint";
        hint.textContent = `Used today: ${formatDurationMMSS(l.used_seconds)} / ${l.daily_limit_minutes}:00`;
        left.appendChild(lbl);
        left.appendChild(hint);

        const acts = document.createElement("div");
        acts.className = "row-actions";
        const editBtn = document.createElement("button");
        editBtn.type = "button";
        editBtn.className = "btn";
        editBtn.textContent = "Change min";
        editBtn.addEventListener("click", () => {
          const val = window.prompt(`Daily minutes for ${l.host}:`, String(l.daily_limit_minutes));
          const mins = Number(val);
          if (Number.isFinite(mins) && mins >= 1) {
            send({ type: "focus_set_time_limit", host: l.host, minutes: Math.floor(mins) });
          }
        });
        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn btn-danger";
        delBtn.textContent = "Remove";
        delBtn.addEventListener("click", () => {
          send({ type: "focus_remove_time_limit", host: l.host });
        });
        acts.appendChild(editBtn);
        acts.appendChild(delBtn);

        row.appendChild(left);
        row.appendChild(acts);
        limGroup.appendChild(row);
      }
    }
    host.appendChild(limGroup);

    // Custom Blocklist
    const custGroup = document.createElement("div");
    custGroup.className = "setting-group";
    const ch = document.createElement("h2");
    ch.textContent = "Custom Blocklist";
    custGroup.appendChild(ch);

    const custForm = document.createElement("div");
    custForm.className = "panel-controls";
    const custInput = document.createElement("input");
    custInput.className = "field-input grow";
    custInput.type = "text";
    custInput.placeholder = "Domain or URL pattern (e.g. twitch.tv, reddit.com/r/all, *games*)";
    const custBtn = document.createElement("button");
    custBtn.type = "button";
    custBtn.className = "btn btn-primary";
    custBtn.textContent = "Add block";
    custBtn.addEventListener("click", () => {
      const pattern = custInput.value.trim();
      if (!pattern) return;
      send({ type: "focus_add_custom", pattern });
      custInput.value = "";
    });
    custForm.appendChild(custInput);
    custForm.appendChild(custBtn);
    custGroup.appendChild(custForm);

    const customs = cfg.custom_blocklist || [];
    if (customs.length === 0) {
      const empty = document.createElement("div");
      empty.className = "setting-hint";
      empty.textContent = "No custom websites or URL patterns added.";
      custGroup.appendChild(empty);
    } else {
      for (const pat of customs) {
        const row = document.createElement("div");
        row.className = "setting-row";
        const lbl = document.createElement("div");
        lbl.className = "setting-label";
        lbl.textContent = pat;
        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn btn-danger";
        delBtn.textContent = "Remove";
        delBtn.addEventListener("click", () => {
          send({ type: "focus_remove_custom", pattern: pat });
        });
        row.appendChild(lbl);
        row.appendChild(delBtn);
        custGroup.appendChild(row);
      }
    }
    host.appendChild(custGroup);

    // Schedules
    const schedGroup = document.createElement("div");
    schedGroup.className = "setting-group";
    const sch = document.createElement("h2");
    sch.textContent = "Schedules";
    schedGroup.appendChild(sch);

    const schedForm = document.createElement("div");
    schedForm.className = "panel-controls";
    const schedName = document.createElement("input");
    schedName.className = "field-input grow";
    schedName.type = "text";
    schedName.placeholder = "Schedule name (e.g. Study time)";
    const schedStart = document.createElement("input");
    schedStart.className = "field-input";
    schedStart.type = "time";
    schedStart.value = "09:00";
    const schedEnd = document.createElement("input");
    schedEnd.className = "field-input";
    schedEnd.type = "time";
    schedEnd.value = "17:00";
    const addSchedBtn = document.createElement("button");
    addSchedBtn.type = "button";
    addSchedBtn.className = "btn btn-primary";
    addSchedBtn.textContent = "Add schedule";

    const dayBoxes = [];
    const dayRow = document.createElement("div");
    dayRow.className = "day-chips";
    dayRow.style.marginBottom = "10px";
    for (const dName of ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]) {
      const lbl = document.createElement("label");
      lbl.className = "day-chip";
      const box = document.createElement("input");
      box.type = "checkbox";
      box.checked = true;
      dayBoxes.push(box);
      lbl.appendChild(box);
      lbl.appendChild(document.createTextNode(dName));
      dayRow.appendChild(lbl);
    }

    addSchedBtn.addEventListener("click", () => {
      const enabledRuleIds = rules.filter((r) => toggles[r.id]).map((r) => r.id);
      send({
        type: "focus_add_schedule",
        name: schedName.value.trim() || "Study time",
        start_minute: parseMinutesTime(schedStart.value),
        end_minute: parseMinutesTime(schedEnd.value),
        days: dayBoxes.map((b) => b.checked),
        rule_ids: enabledRuleIds,
        include_custom_blocklist: true,
      });
      schedName.value = "";
    });

    schedForm.appendChild(schedName);
    schedForm.appendChild(schedStart);
    schedForm.appendChild(schedEnd);
    schedForm.appendChild(addSchedBtn);
    schedGroup.appendChild(schedForm);
    schedGroup.appendChild(dayRow);

    const schedules = cfg.schedules || [];
    if (schedules.length === 0) {
      const empty = document.createElement("div");
      empty.className = "setting-hint";
      empty.textContent = "No schedules yet. Schedules automatically activate your chosen blocks during set hours.";
      schedGroup.appendChild(empty);
    } else {
      const dayLabels = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
      for (const s of schedules) {
        const row = document.createElement("div");
        row.className = "setting-row";
        const left = document.createElement("div");
        const lbl = document.createElement("div");
        lbl.className = "setting-label";
        lbl.textContent = s.name;
        const activeDays = s.days
          .map((on, i) => (on ? dayLabels[i] : null))
          .filter(Boolean)
          .join(", ");
        const hint = document.createElement("div");
        hint.className = "setting-hint";
        hint.textContent = `${formatMinutesTime(s.start_minute)}–${formatMinutesTime(s.end_minute)} · ${activeDays} · ${s.rule_ids.length} rule(s)`;
        left.appendChild(lbl);
        left.appendChild(hint);

        const acts = document.createElement("div");
        acts.className = "row-actions";
        const toggle = document.createElement("input");
        toggle.type = "checkbox";
        toggle.className = "lb-switch";
        toggle.checked = Boolean(s.enabled);
        toggle.addEventListener("change", () => {
          send({ type: "focus_toggle_schedule", schedule_id: s.id, enabled: toggle.checked });
        });
        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn btn-danger";
        delBtn.textContent = "Delete";
        delBtn.addEventListener("click", () => {
          send({ type: "focus_delete_schedule", schedule_id: s.id });
        });
        acts.appendChild(toggle);
        acts.appendChild(delBtn);

        row.appendChild(left);
        row.appendChild(acts);
        schedGroup.appendChild(row);
      }
    }
    host.appendChild(schedGroup);
  }

  function renderSettingsPanel(msg) {
    const settings = msg.settings;
    const profiles = msg.profiles || [];
    const workspaces = msg.workspaces || [];
    const permissions = msg.permissions || [];
    const activeProfileId = msg.active_profile_id;
    const isPrivate = Boolean(msg.is_private);
    const defaultBrowserRegistered = Boolean(msg.default_browser_registered);
    const status = msg.status || null;

    panelTitle.textContent = "Settings";
    panelBody.textContent = "";

    const shell = document.createElement("div");
    shell.className = "settings-shell";
    const nav = document.createElement("nav");
    nav.className = "settings-nav";
    nav.setAttribute("aria-label", "Settings sections");
    const content = document.createElement("div");
    content.className = "settings-content";

    const navSections = [
      ["sec-profiles", "Profiles"],
      ["sec-workspaces", "Workspaces"],
      ["sec-default", "Default Browser"],
      ["sec-privacy", "Passwords & Privacy"],
      ["sec-permissions", "Site Permissions"],
      ["sec-search", "Search Engine"],
      ["sec-appearance", "Appearance"],
      ["sec-features", "Features"],
    ];
    const navBtns = [];
    navSections.forEach(([secId, label], idx) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "settings-nav-btn" + (idx === 0 ? " active" : "");
      btn.textContent = label;
      btn.addEventListener("click", () => {
        for (const b of navBtns) b.classList.remove("active");
        btn.classList.add("active");
        const el = document.getElementById(secId);
        if (el) el.scrollIntoView({ behavior: "smooth", block: "start" });
      });
      navBtns.push(btn);
      nav.appendChild(btn);
    });

    shell.appendChild(nav);
    shell.appendChild(content);
    panelBody.appendChild(shell);

    if (status) {
      const banner = document.createElement("div");
      banner.className = "status-banner";
      banner.textContent = status;
      content.appendChild(banner);
    }

    // Profiles
    const profGroup = document.createElement("div");
    profGroup.id = "sec-profiles";
    profGroup.className = "setting-group";
    const ph = document.createElement("h2");
    ph.textContent = "Profiles";
    profGroup.appendChild(ph);

    const addProfRow = document.createElement("div");
    addProfRow.className = "panel-controls";
    const profInput = document.createElement("input");
    profInput.className = "field-input grow";
    profInput.type = "text";
    profInput.placeholder = "New profile name (e.g. Work, Study)";
    const addProfBtn = document.createElement("button");
    addProfBtn.type = "button";
    addProfBtn.className = "btn btn-primary";
    addProfBtn.textContent = "Add profile";
    addProfBtn.addEventListener("click", () => {
      const name = profInput.value.trim();
      if (!name) return;
      send({ type: "create_profile", name });
      profInput.value = "";
    });
    const privBtn = document.createElement("button");
    privBtn.type = "button";
    privBtn.className = "btn";
    privBtn.textContent = "New private window";
    privBtn.addEventListener("click", () => send({ type: "open_private_window" }));
    addProfRow.appendChild(profInput);
    addProfRow.appendChild(addProfBtn);
    addProfRow.appendChild(privBtn);
    profGroup.appendChild(addProfRow);

    for (const p of profiles) {
      const row = document.createElement("div");
      row.className = "setting-row";

      const left = document.createElement("div");
      const lbl = document.createElement("div");
      lbl.className = "setting-label";
      lbl.textContent =
        !isPrivate && p.id === activeProfileId ? `${p.name} (Active)` : p.name;
      left.appendChild(lbl);

      const acts = document.createElement("div");
      acts.className = "row-actions";

      const openWinBtn = document.createElement("button");
      openWinBtn.type = "button";
      openWinBtn.className = "btn";
      openWinBtn.textContent = "Open window";
      openWinBtn.addEventListener("click", () => {
        send({ type: "open_profile_window", profile_id: p.id });
      });
      acts.appendChild(openWinBtn);

      if (!isPrivate && p.id !== activeProfileId) {
        const switchBtn = document.createElement("button");
        switchBtn.type = "button";
        switchBtn.className = "btn";
        switchBtn.textContent = "Switch here";
        switchBtn.addEventListener("click", () => {
          send({ type: "switch_profile", profile_id: p.id });
        });
        acts.appendChild(switchBtn);
      }

      const renameBtn = document.createElement("button");
      renameBtn.type = "button";
      renameBtn.className = "btn";
      renameBtn.textContent = "Rename";
      renameBtn.addEventListener("click", () => {
        const next = window.prompt("Rename profile:", p.name);
        if (next && next.trim()) {
          send({ type: "rename_profile", id: p.id, name: next.trim() });
        }
      });
      acts.appendChild(renameBtn);

      if (profiles.length > 1 && p.id !== activeProfileId) {
        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn btn-danger";
        delBtn.textContent = "Delete";
        delBtn.addEventListener("click", () => {
          send({ type: "delete_profile", id: p.id });
        });
        acts.appendChild(delBtn);
      }

      row.appendChild(left);
      row.appendChild(acts);
      profGroup.appendChild(row);
    }
    content.appendChild(profGroup);

    // Smart Workspaces
    const wsGroup = document.createElement("div");
    wsGroup.id = "sec-workspaces";
    wsGroup.className = "setting-group";
    const wsh = document.createElement("h2");
    wsh.textContent = "Smart Workspaces";
    wsGroup.appendChild(wsh);

    const addWsRow = document.createElement("div");
    addWsRow.className = "panel-controls";
    const wsNameInput = document.createElement("input");
    wsNameInput.className = "field-input grow";
    wsNameInput.type = "text";
    wsNameInput.placeholder = "New workspace name (e.g. Research)";
    const wsProfSel = document.createElement("select");
    wsProfSel.className = "field-select";
    for (const p of profiles) {
      const opt = document.createElement("option");
      opt.value = String(p.id);
      opt.textContent = p.name;
      if (p.id === activeProfileId) opt.selected = true;
      wsProfSel.appendChild(opt);
    }
    const addWsBtn = document.createElement("button");
    addWsBtn.type = "button";
    addWsBtn.className = "btn btn-primary";
    addWsBtn.textContent = "Add workspace";
    addWsBtn.addEventListener("click", () => {
      const name = wsNameInput.value.trim();
      if (!name) return;
      send({
        type: "create_workspace",
        name,
        profile_id: Number(wsProfSel.value) || activeProfileId,
      });
      wsNameInput.value = "";
    });
    addWsRow.appendChild(wsNameInput);
    addWsRow.appendChild(wsProfSel);
    addWsRow.appendChild(addWsBtn);
    wsGroup.appendChild(addWsRow);

    for (const ws of workspaces) {
      const row = document.createElement("div");
      row.className = "setting-row";

      const left = document.createElement("div");
      const lbl = document.createElement("div");
      lbl.className = "setting-label";
      lbl.textContent =
        !isPrivate && ws.id === activeWorkspaceId ? `${ws.name} (Active)` : ws.name;
      left.appendChild(lbl);

      const acts = document.createElement("div");
      acts.className = "row-actions";

      const pSel = document.createElement("select");
      pSel.className = "field-select";
      pSel.title = "Profile for this workspace";
      for (const p of profiles) {
        const opt = document.createElement("option");
        opt.value = String(p.id);
        opt.textContent = p.name;
        if (p.id === ws.profile_id) opt.selected = true;
        pSel.appendChild(opt);
      }
      pSel.addEventListener("change", () => {
        send({
          type: "set_workspace_profile",
          id: ws.id,
          profile_id: Number(pSel.value),
        });
      });
      acts.appendChild(pSel);

      const renBtn = document.createElement("button");
      renBtn.type = "button";
      renBtn.className = "btn";
      renBtn.textContent = "Rename";
      renBtn.addEventListener("click", () => {
        const next = window.prompt("Rename workspace:", ws.name);
        if (next && next.trim()) {
          send({ type: "rename_workspace", id: ws.id, name: next.trim() });
        }
      });
      acts.appendChild(renBtn);

      if (workspaces.length > 1 && (isPrivate || ws.id !== activeWorkspaceId)) {
        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn btn-danger";
        delBtn.textContent = "Delete";
        delBtn.addEventListener("click", () => {
          send({ type: "delete_workspace", id: ws.id });
        });
        acts.appendChild(delBtn);
      }

      row.appendChild(left);
      row.appendChild(acts);
      wsGroup.appendChild(row);
    }
    content.appendChild(wsGroup);

    // Default Browser
    const defGroup = document.createElement("div");
    defGroup.id = "sec-default";
    defGroup.className = "setting-group";
    const dh = document.createElement("h2");
    dh.textContent = "Default Browser";
    defGroup.appendChild(dh);

    const defRow = document.createElement("div");
    defRow.className = "setting-row";
    const defLeft = document.createElement("div");
    const defLbl = document.createElement("div");
    defLbl.className = "setting-label";
    defLbl.textContent = defaultBrowserRegistered
      ? "Registered with Windows for HTTP, HTTPS, and HTML links"
      : "Not yet registered with Windows Default Apps";
    const defHint = document.createElement("div");
    defHint.className = "setting-hint";
    defHint.textContent =
      "Register Light Browser in your user profile, then choose it as default in Windows Default Apps. Links clicked in other apps will open here.";
    defLeft.appendChild(defLbl);
    defLeft.appendChild(defHint);

    const defActs = document.createElement("div");
    defActs.className = "row-actions";
    const regBtn = document.createElement("button");
    regBtn.type = "button";
    regBtn.className = "btn";
    regBtn.textContent = defaultBrowserRegistered ? "Re-register" : "Register with Windows";
    regBtn.addEventListener("click", () => send({ type: "register_default_browser" }));
    const openAppsBtn = document.createElement("button");
    openAppsBtn.type = "button";
    openAppsBtn.className = "btn btn-primary";
    openAppsBtn.textContent = "Open Windows Default Apps";
    openAppsBtn.addEventListener("click", () => send({ type: "open_default_apps_settings" }));
    defActs.appendChild(regBtn);
    defActs.appendChild(openAppsBtn);

    defRow.appendChild(defLeft);
    defRow.appendChild(defActs);
    defGroup.appendChild(defRow);
    content.appendChild(defGroup);

    // Privacy & Passwords
    const passGroup = document.createElement("div");
    passGroup.id = "sec-privacy";
    passGroup.className = "setting-group";
    const passH = document.createElement("h2");
    passH.textContent = "Passwords & Privacy";
    passGroup.appendChild(passH);

    const passRow = document.createElement("div");
    passRow.className = "setting-row";
    const passLeft = document.createElement("div");
    const passLbl = document.createElement("div");
    passLbl.className = "setting-label";
    passLbl.textContent = "WebView2 password saving";
    const passHint = document.createElement("div");
    passHint.className = "setting-hint";
    passHint.textContent = isPrivate
      ? "Disabled in Private mode."
      : "Enabled for standard profiles. Clear all saved passwords for this profile at any time.";
    passLeft.appendChild(passLbl);
    passLeft.appendChild(passHint);

    const clearPassBtn = document.createElement("button");
    clearPassBtn.type = "button";
    clearPassBtn.className = "btn btn-danger";
    clearPassBtn.textContent = "Clear saved passwords";
    clearPassBtn.disabled = isPrivate;
    clearPassBtn.addEventListener("click", () => send({ type: "clear_saved_passwords" }));
    passRow.appendChild(passLeft);
    passRow.appendChild(clearPassBtn);
    passGroup.appendChild(passRow);
    content.appendChild(passGroup);

    // Site Permissions
    const permGroup = document.createElement("div");
    permGroup.id = "sec-permissions";
    permGroup.className = "setting-group";
    const permH = document.createElement("h2");
    permH.textContent = "Site Permissions";
    permGroup.appendChild(permH);

    const permNote = document.createElement("div");
    permNote.className = "setting-hint";
    permNote.style.marginBottom = "10px";
    permNote.textContent =
      "Camera, microphone, location, and notifications ask before allowing. Push notifications are not supported by WebView2.";
    permGroup.appendChild(permNote);

    if (permissions.length === 0) {
      const empty = document.createElement("div");
      empty.className = "setting-hint";
      empty.textContent = "No site permissions saved for this profile yet.";
      permGroup.appendChild(empty);
    } else {
      for (const perm of permissions) {
        const row = document.createElement("div");
        row.className = "setting-row";

        const left = document.createElement("div");
        const lbl = document.createElement("div");
        lbl.className = "setting-label";
        lbl.textContent = perm.origin;
        const hint = document.createElement("div");
        hint.className = "setting-hint";
        hint.textContent = perm.kind.charAt(0).toUpperCase() + perm.kind.slice(1);
        left.appendChild(lbl);
        left.appendChild(hint);

        const acts = document.createElement("div");
        acts.className = "row-actions";
        const sel = document.createElement("select");
        sel.className = "field-select";
        for (const [val, text] of [
          ["allow", "Allow"],
          ["deny", "Block"],
        ]) {
          const opt = document.createElement("option");
          opt.value = val;
          opt.textContent = text;
          if (perm.decision === val) opt.selected = true;
          sel.appendChild(opt);
        }
        sel.addEventListener("change", () => {
          send({
            type: "set_site_permission",
            origin: perm.origin,
            kind: perm.kind,
            decision: sel.value,
          });
        });
        acts.appendChild(sel);

        const resetBtn = document.createElement("button");
        resetBtn.type = "button";
        resetBtn.className = "btn btn-danger";
        resetBtn.textContent = "Reset";
        resetBtn.addEventListener("click", () => {
          send({
            type: "delete_site_permission",
            origin: perm.origin,
            kind: perm.kind,
          });
        });
        acts.appendChild(resetBtn);

        row.appendChild(left);
        row.appendChild(acts);
        permGroup.appendChild(row);
      }
    }
    content.appendChild(permGroup);

    // Search engine
    const searchGroup = document.createElement("div");
    searchGroup.id = "sec-search";
    searchGroup.className = "setting-group";
    const sh = document.createElement("h2");
    sh.textContent = "Search Engine";
    searchGroup.appendChild(sh);

    const engineRow = document.createElement("div");
    engineRow.className = "setting-row";
    const engineLabel = document.createElement("div");
    engineLabel.className = "setting-label";
    engineLabel.textContent = "Address bar search engine";
    const engineSelect = document.createElement("select");
    engineSelect.className = "field-select";
    for (const [val, label] of [
      ["google", "Google"],
      ["duckduckgo", "DuckDuckGo"],
      ["bing", "Bing"],
      ["brave", "Brave Search"],
      ["custom", "Custom URL"],
    ]) {
      const opt = document.createElement("option");
      opt.value = val;
      opt.textContent = label;
      if (settings.search_engine === val) opt.selected = true;
      engineSelect.appendChild(opt);
    }
    engineSelect.addEventListener("change", () => {
      send({ type: "update_setting", key: "search_engine", value: engineSelect.value });
    });
    engineRow.appendChild(engineLabel);
    engineRow.appendChild(engineSelect);
    searchGroup.appendChild(engineRow);

    if (settings.search_engine === "custom") {
      const customRow = document.createElement("div");
      customRow.className = "setting-row";
      const customInput = document.createElement("input");
      customInput.className = "field-input grow";
      customInput.type = "text";
      customInput.placeholder = "https://example.com/search?q={}";
      customInput.value = settings.custom_search_url || "";
      const saveCustomBtn = document.createElement("button");
      saveCustomBtn.type = "button";
      saveCustomBtn.className = "btn btn-primary";
      saveCustomBtn.textContent = "Save";
      saveCustomBtn.addEventListener("click", () => {
        send({
          type: "update_setting",
          key: "custom_search_url",
          value: customInput.value.trim(),
        });
      });
      customRow.appendChild(customInput);
      customRow.appendChild(saveCustomBtn);
      searchGroup.appendChild(customRow);
    }
    content.appendChild(searchGroup);

    // Appearance
    const themeGroup = document.createElement("div");
    themeGroup.id = "sec-appearance";
    themeGroup.className = "setting-group";
    const th = document.createElement("h2");
    th.textContent = "Appearance";
    themeGroup.appendChild(th);

    const themeRow = document.createElement("div");
    themeRow.className = "setting-row";
    const themeLabel = document.createElement("div");
    themeLabel.className = "setting-label";
    themeLabel.textContent = "Theme";
    const themeSelect = document.createElement("select");
    themeSelect.className = "field-select";
    for (const [val, label] of [
      ["system", "Follow Windows"],
      ["light", "Light"],
      ["dark", "Dark"],
    ]) {
      const opt = document.createElement("option");
      opt.value = val;
      opt.textContent = label;
      if (settings.theme === val) opt.selected = true;
      themeSelect.appendChild(opt);
    }
    themeSelect.addEventListener("change", () => {
      send({ type: "update_setting", key: "theme", value: themeSelect.value });
    });
    themeRow.appendChild(themeLabel);
    themeRow.appendChild(themeSelect);
    themeGroup.appendChild(themeRow);

    const bmBarRow = document.createElement("div");
    bmBarRow.className = "setting-row";
    const bmBarLeft = document.createElement("div");
    const bmBarLbl = document.createElement("div");
    bmBarLbl.className = "setting-label";
    bmBarLbl.textContent = "Show bookmarks bar";
    const bmBarHint = document.createElement("div");
    bmBarHint.className = "setting-hint";
    bmBarHint.textContent = "Per-workspace bookmarks bar below the address bar";
    bmBarLeft.appendChild(bmBarLbl);
    bmBarLeft.appendChild(bmBarHint);
    const bmBarToggle = document.createElement("input");
    bmBarToggle.type = "checkbox";
    bmBarToggle.className = "lb-switch";
    bmBarToggle.checked = settings.show_bookmarks_bar !== false;
    bmBarToggle.addEventListener("change", () => {
      send({
        type: "update_setting",
        key: "show_bookmarks_bar",
        value: bmBarToggle.checked ? "true" : "false",
      });
    });
    bmBarRow.appendChild(bmBarLeft);
    bmBarRow.appendChild(bmBarToggle);
    themeGroup.appendChild(bmBarRow);
    content.appendChild(themeGroup);

    // Feature switches
    const featGroup = document.createElement("div");
    featGroup.id = "sec-features";
    featGroup.className = "setting-group";
    const fh = document.createElement("h2");
    fh.textContent = "Features";
    featGroup.appendChild(fh);

    for (const [key, label, hint, checked] of [
      [
        "adblock_enabled",
        "Ad and tracker blocker",
        "Block ads, trackers, and empty ad spaces",
        settings.adblock_enabled,
      ],
      [
        "focus_mode_enabled",
        "Focus Mode",
        "Distraction blocks and daily site time limits",
        settings.focus_mode_enabled,
      ],
      [
        "sleeping_tabs_enabled",
        "Sleeping tabs",
        "Suspend hidden tabs after 10 minutes and unload after 1 hour",
        settings.sleeping_tabs_enabled,
      ],
    ]) {
      const row = document.createElement("div");
      row.className = "setting-row";
      const left = document.createElement("div");
      const lbl = document.createElement("div");
      lbl.className = "setting-label";
      lbl.textContent = label;
      const hnt = document.createElement("div");
      hnt.className = "setting-hint";
      hnt.textContent = hint;
      left.appendChild(lbl);
      left.appendChild(hnt);

      const toggle = document.createElement("input");
      toggle.type = "checkbox";
      toggle.className = "lb-switch";
      toggle.checked = Boolean(checked);
      toggle.addEventListener("change", () => {
        send({
          type: "update_setting",
          key,
          value: toggle.checked ? "true" : "false",
        });
      });

      row.appendChild(left);
      row.appendChild(toggle);
      featGroup.appendChild(row);
    }
    content.appendChild(featGroup);
  }

  importInput.addEventListener("change", () => {
    const file = importInput.files && importInput.files[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") {
        send({ type: "import_bookmarks_html", html: reader.result });
      }
    };
    reader.readAsText(file);
  });

  document.addEventListener("mousedown", (e) => {
    if (e.button !== 0 || e.target === addressBar) return;
    if (
      e.target &&
      typeof e.target.closest === "function" &&
      e.target.closest("#btn-profile, #btn-menu, #btn-adblock, #btn-bookmark, #btn-bookmarks-overflow")
    ) {
      return;
    }
    send({ type: "dismiss_overlay" });
  });

  btnSidebar.addEventListener("click", () => send({ type: "toggle_sidebar" }));
  btnBack.addEventListener("click", () => send({ type: "back" }));
  btnForward.addEventListener("click", () => send({ type: "forward" }));
  btnRefresh.addEventListener("click", () => {
    send({ type: isLoading ? "stop" : "refresh" });
  });
  btnHome.addEventListener("click", () => send({ type: "home" }));
  btnNewTab.addEventListener("click", () => send({ type: "new_tab" }));
  btnClosePanel.addEventListener("click", () => send({ type: "close_panel" }));

  btnFocus.addEventListener("click", () => {
    send({ type: "focus_set_master", enabled: !focusMasterEnabled });
  });

  btnFocus.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    send({ type: "open_focus_panel" });
  });

  btnBookmarksOverflow.addEventListener("click", () => {
    const r = btnBookmarksOverflow.getBoundingClientRect();
    send({
      type: "open_bookmarks_overflow",
      start_index: overflowStartIndex,
      x: r.right,
      y: r.bottom + 4,
    });
  });

  btnAdblock.addEventListener("click", () => {
    const r = btnAdblock.getBoundingClientRect();
    send({ type: "open_adblock_popover", x: r.right, y: r.bottom + 4 });
  });

  btnBookmark.addEventListener("click", () => {
    const r = btnBookmark.getBoundingClientRect();
    send({ type: "open_bookmark_popover", x: r.right, y: r.bottom + 4 });
  });

  btnProfile.addEventListener("click", () => {
    const r = btnProfile.getBoundingClientRect();
    send({ type: "open_profile_menu", x: r.right, y: r.bottom + 4 });
  });

  securityBadge.addEventListener("click", () => {
    send({ type: "open_permissions_settings" });
  });

  btnMenu.addEventListener("click", () => {
    const r = btnMenu.getBoundingClientRect();
    send({ type: "open_app_menu", x: r.right, y: r.bottom + 4 });
  });

  addressBar.addEventListener("focus", () => {
    editing = true;
    addressBar.select();
  });

  addressBar.addEventListener("input", () => {
    const r = omniboxWrap.getBoundingClientRect();
    send({
      type: "omnibox_query",
      text: addressBar.value,
      left: r.left,
      top: r.bottom + 4,
      width: r.width,
    });
  });

  addressBar.addEventListener("blur", () => {
    editing = false;
    addressBar.value = currentUrl;
    setTimeout(() => {
      if (document.activeElement !== addressBar) {
        send({ type: "dismiss_overlay" });
      }
    }, 120);
  });

  addressBar.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      send({ type: "omnibox_highlight", delta: 1 });
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      send({ type: "omnibox_highlight", delta: -1 });
    } else if (e.key === "Escape") {
      e.preventDefault();
      editing = false;
      addressBar.value = currentUrl;
      send({ type: "dismiss_overlay" });
      addressBar.blur();
    }
  });

  form.addEventListener("submit", (e) => {
    e.preventDefault();
    const input = addressBar.value;
    if (!input.trim()) return;
    editing = false;
    addressBar.blur();
    send({ type: "navigate", input });
  });

  window.chrome.webview.addEventListener("message", (event) => {
    const msg = event.data;
    if (!msg || typeof msg !== "object") return;

    if (msg.type === "focus_address_bar") {
      addressBar.focus();
      addressBar.select();
      return;
    }

    if (msg.type === "bookmarks_data") {
      if (activePanel === "bookmarks") renderBookmarksPanel(msg.items || [], msg.status || null);
      return;
    }

    if (msg.type === "history_data") {
      if (activePanel === "history") {
        renderHistoryPanel(msg.items || [], msg.status || null, Boolean(msg.is_private));
      }
      return;
    }

    if (msg.type === "downloads_data") {
      if (activePanel === "downloads") renderDownloadsPanel(msg.items || []);
      return;
    }

    if (msg.type === "settings_data") {
      if (activePanel === "settings" && msg.settings) renderSettingsPanel(msg);
      return;
    }

    if (msg.type === "focus_data") {
      if (activePanel === "focus") renderFocusPanel(msg);
      return;
    }

    if (msg.type !== "state") return;

    currentUrl = typeof msg.url === "string" ? msg.url : "";
    isLoading = Boolean(msg.is_loading);
    activePanel = msg.active_panel || null;

    document.documentElement.dataset.theme = msg.theme || "system";
    document.documentElement.dataset.private = msg.is_private ? "true" : "false";

    profileLabel.textContent = msg.profile_name || "Default";
    btnProfile.classList.toggle("private", Boolean(msg.is_private));

    const sec = msg.security_state || "internal";
    securityBadge.classList.remove("secure", "not-secure", "cert-warning");
    if (sec === "secure") {
      securityBadge.hidden = false;
      securityBadge.classList.add("secure");
      securityBadge.title = "Connection is secure (HTTPS)";
      iconLock.hidden = false;
      iconWarn.hidden = true;
      securityText.textContent = "";
    } else if (sec === "not_secure") {
      securityBadge.hidden = false;
      securityBadge.classList.add("not-secure");
      securityBadge.title = "Connection is not secure (HTTP)";
      iconLock.hidden = true;
      iconWarn.hidden = false;
      securityText.textContent = "Not secure";
    } else if (sec === "cert_warning") {
      securityBadge.hidden = false;
      securityBadge.classList.add("cert-warning");
      securityBadge.title = "Certificate error";
      iconLock.hidden = true;
      iconWarn.hidden = false;
      securityText.textContent = "Not secure · Certificate";
    } else {
      securityBadge.hidden = true;
    }

    btnBack.disabled = !msg.can_go_back;
    btnForward.disabled = !msg.can_go_forward;
    iconRefresh.hidden = isLoading;
    iconStop.hidden = !isLoading;
    omniboxProgress.hidden = !isLoading;
    btnRefresh.title = isLoading ? "Stop" : "Refresh (F5)";
    btnRefresh.setAttribute("aria-label", isLoading ? "Stop" : "Refresh");

    btnBookmark.classList.toggle("bookmarked", Boolean(msg.is_bookmarked));
    btnBookmark.disabled = Boolean(msg.is_newtab);
    downloadsDot.hidden = !(msg.active_downloads_count > 0);

    const blocked = Number(msg.blocked_count || 0);
    const abActive = Boolean(msg.adblock_enabled) && !Boolean(msg.adblock_site_disabled);
    btnAdblock.classList.toggle("active", abActive);
    btnAdblock.classList.toggle("paused", !abActive);
    adblockCount.hidden = blocked <= 0 || !abActive;
    adblockCount.textContent = blocked > 99 ? "99+" : String(blocked);

    focusMasterEnabled = Boolean(msg.focus_master_enabled);
    const focusOn = focusMasterEnabled || Boolean(msg.focus_active);
    btnFocus.classList.toggle("active", focusOn);
    btnFocus.setAttribute("aria-pressed", focusMasterEnabled ? "true" : "false");
    focusDot.hidden = !focusOn;
    focusLabel.textContent = focusOn ? "Focus ON" : "Focus";

    const collapsed = Boolean(msg.sidebar_collapsed);
    sidebar.classList.toggle("collapsed", collapsed);
    btnSidebar.setAttribute("aria-expanded", collapsed ? "false" : "true");

    panelView.hidden = activePanel === null;

    if (!editing) {
      addressBar.value = currentUrl;
    }

    if (typeof msg.active_workspace_id === "number") {
      activeWorkspaceId = msg.active_workspace_id;
    }
    renderWorkspaces(msg.workspaces || [], activeWorkspaceId, Boolean(msg.is_private));
    renderBookmarksBar(msg.bookmarks_bar || [], msg.show_bookmarks_bar !== false);

    if (Array.isArray(msg.tabs)) {
      renderTabs(msg.tabs, msg.active_tab_id);
    }
  });

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", () => send({ type: "ready" }));
  } else {
    send({ type: "ready" });
  }
})();
