(() => {
  const SVG_NS = "http://www.w3.org/2000/svg";

  const btnSidebar = document.getElementById("btn-sidebar");
  const btnBack = document.getElementById("btn-back");
  const btnForward = document.getElementById("btn-forward");
  const btnRefresh = document.getElementById("btn-refresh");
  const iconRefresh = document.getElementById("icon-refresh");
  const iconStop = document.getElementById("icon-stop");
  const btnHome = document.getElementById("btn-home");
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
  const securityBadge = document.getElementById("security-badge");
  const iconLock = document.getElementById("icon-lock");
  const iconWarn = document.getElementById("icon-warn");
  const securityText = document.getElementById("security-text");
  const addressBar = document.getElementById("address-bar");
  const sidebar = document.getElementById("sidebar");
  const tabList = document.getElementById("tab-list");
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
      item.className = "tab-item" + (tab.id === activeTabId ? " active" : "");
      item.setAttribute("role", "tab");
      item.setAttribute("aria-selected", tab.id === activeTabId ? "true" : "false");
      item.draggable = true;
      item.dataset.tabId = String(tab.id);
      item.title = tab.title || tab.url || "New Tab";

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

  // ---- Built-in Panel Renderers (all plain-text via textContent) ----

  function renderBookmarksPanel(items, status) {
    panelTitle.textContent = "Bookmarks";
    panelBody.textContent = "";

    if (status) {
      const banner = document.createElement("div");
      banner.className = "status-banner";
      banner.textContent = status;
      panelBody.appendChild(banner);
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
    panelBody.appendChild(controls);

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
      panelBody.appendChild(backBar);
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
        title.textContent = bm.is_folder ? `📁 ${bm.title}` : bm.title;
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

    panelBody.appendChild(card);
  }

  function renderHistoryPanel(items, status, isPrivate) {
    panelTitle.textContent = "History";
    panelBody.textContent = "";

    if (isPrivate) {
      const banner = document.createElement("div");
      banner.className = "status-banner";
      banner.textContent = "Private window: browsing history is not saved.";
      panelBody.appendChild(banner);
    }

    if (status) {
      const banner = document.createElement("div");
      banner.className = "status-banner";
      banner.textContent = status;
      panelBody.appendChild(banner);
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
    panelBody.appendChild(searchRow);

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
    panelBody.appendChild(clearRow);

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

    panelBody.appendChild(card);
  }

  function renderDownloadsPanel(items) {
    panelTitle.textContent = "Downloads";
    panelBody.textContent = "";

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

    panelBody.appendChild(card);
  }

  function renderSettingsPanel(msg) {
    const settings = msg.settings;
    const profiles = msg.profiles || [];
    const permissions = msg.permissions || [];
    const activeProfileId = msg.active_profile_id;
    const isPrivate = Boolean(msg.is_private);
    const status = msg.status || null;

    panelTitle.textContent = "Settings";
    panelBody.textContent = "";

    if (status) {
      const banner = document.createElement("div");
      banner.className = "status-banner";
      banner.textContent = status;
      panelBody.appendChild(banner);
    }

    // Profiles
    const profGroup = document.createElement("div");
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
    panelBody.appendChild(profGroup);

    // Privacy & Passwords
    const passGroup = document.createElement("div");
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
    panelBody.appendChild(passGroup);

    // Site Permissions
    const permGroup = document.createElement("div");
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
    panelBody.appendChild(permGroup);

    // Search engine
    const searchGroup = document.createElement("div");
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
    panelBody.appendChild(searchGroup);

    // Appearance
    const themeGroup = document.createElement("div");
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
    panelBody.appendChild(themeGroup);

    // Feature switches
    const featGroup = document.createElement("div");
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
    panelBody.appendChild(featGroup);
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
    if (e.button === 0 && e.target !== addressBar) {
      send({ type: "dismiss_overlay" });
    }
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

    const collapsed = Boolean(msg.sidebar_collapsed);
    sidebar.classList.toggle("collapsed", collapsed);
    btnSidebar.setAttribute("aria-expanded", collapsed ? "false" : "true");

    panelView.hidden = activePanel === null;

    if (!editing) {
      addressBar.value = currentUrl;
    }

    if (Array.isArray(msg.tabs)) {
      renderTabs(msg.tabs, msg.active_tab_id);
    }
  });

  document.addEventListener("DOMContentLoaded", () => send({ type: "ready" }));
})();
