(() => {
  const SVG_NS = "http://www.w3.org/2000/svg";

  const btnSidebar = document.getElementById("btn-sidebar");
  const btnBack = document.getElementById("btn-back");
  const btnForward = document.getElementById("btn-forward");
  const btnRefresh = document.getElementById("btn-refresh");
  const iconRefresh = document.getElementById("icon-refresh");
  const iconStop = document.getElementById("icon-stop");
  const btnHome = document.getElementById("btn-home");
  const btnNewTab = document.getElementById("btn-new-tab");
  const form = document.getElementById("omnibox-form");
  const addressBar = document.getElementById("address-bar");
  const sidebar = document.getElementById("sidebar");
  const tabList = document.getElementById("tab-list");

  let currentUrl = "";
  let isLoading = false;
  let editing = false;
  let draggedTabId = null;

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
      // Plain text only — never innerHTML.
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

  document.addEventListener("mousedown", (e) => {
    if (e.button === 0) {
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

  addressBar.addEventListener("focus", () => {
    editing = true;
    addressBar.select();
  });

  addressBar.addEventListener("blur", () => {
    editing = false;
    addressBar.value = currentUrl;
  });

  addressBar.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      editing = false;
      addressBar.value = currentUrl;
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

    if (msg.type !== "state") return;

    currentUrl = typeof msg.url === "string" ? msg.url : "";
    isLoading = Boolean(msg.is_loading);

    btnBack.disabled = !msg.can_go_back;
    btnForward.disabled = !msg.can_go_forward;
    iconRefresh.hidden = isLoading;
    iconStop.hidden = !isLoading;
    btnRefresh.title = isLoading ? "Stop" : "Refresh (F5)";
    btnRefresh.setAttribute("aria-label", isLoading ? "Stop" : "Refresh");

    const collapsed = Boolean(msg.sidebar_collapsed);
    sidebar.classList.toggle("collapsed", collapsed);
    btnSidebar.setAttribute("aria-expanded", collapsed ? "false" : "true");

    if (!editing) {
      addressBar.value = currentUrl;
    }

    if (Array.isArray(msg.tabs)) {
      renderTabs(msg.tabs, msg.active_tab_id);
    }
  });

  document.addEventListener("DOMContentLoaded", () => send({ type: "ready" }));
})();
