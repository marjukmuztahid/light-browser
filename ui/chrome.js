(() => {
  const btnBack = document.getElementById("btn-back");
  const btnForward = document.getElementById("btn-forward");
  const btnRefresh = document.getElementById("btn-refresh");
  const iconRefresh = document.getElementById("icon-refresh");
  const iconStop = document.getElementById("icon-stop");
  const btnHome = document.getElementById("btn-home");
  const form = document.getElementById("omnibox-form");
  const addressBar = document.getElementById("address-bar");

  let currentUrl = "";
  let isLoading = false;
  let editing = false;

  function send(payload) {
    window.chrome.webview.postMessage(payload);
  }

  btnBack.addEventListener("click", () => send({ type: "back" }));
  btnForward.addEventListener("click", () => send({ type: "forward" }));
  btnRefresh.addEventListener("click", () => {
    send({ type: isLoading ? "stop" : "refresh" });
  });
  btnHome.addEventListener("click", () => send({ type: "home" }));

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
    const state = event.data;
    if (!state || typeof state !== "object") return;

    currentUrl = typeof state.url === "string" ? state.url : "";
    isLoading = Boolean(state.is_loading);

    btnBack.disabled = !state.can_go_back;
    btnForward.disabled = !state.can_go_forward;
    iconRefresh.hidden = isLoading;
    iconStop.hidden = !isLoading;
    btnRefresh.title = isLoading ? "Stop" : "Refresh";
    btnRefresh.setAttribute("aria-label", isLoading ? "Stop" : "Refresh");

    // Plain text assignment via .value avoids HTML interpretation and respects active typing.
    if (!editing) {
      addressBar.value = currentUrl;
    }
  });

  document.addEventListener("DOMContentLoaded", () => send({ type: "ready" }));
})();
