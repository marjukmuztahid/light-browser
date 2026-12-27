# Light Browser

A fast, lightweight Windows desktop browser built in Rust and Microsoft Edge WebView2 with an ultra-minimal Frosted Glass interface.

## Highlights

- **Vertical Tabs & Smart Workspaces:** Collapsible sidebar with drag-to-reorder, pinned tabs, tab audio mute, reopen closed tabs (`Ctrl+Shift+T`), and isolated workspaces (`Study`, `Work`, `Coding`, `Personal`, plus custom ones) with their own tabs, bookmarks bar, and homescreen shortcuts.
- **Custom Wallpaper Homescreen:** Dark frosted-glass New Tab dashboard with a live clock, per-workspace Speed Dial tiles, local PC wallpaper picker (`PNG`/`JPG`/`WEBP`), and background dim control.
- **Built-in Ad & Tracker Blocker:** Automatically fetches and caches EasyList, EasyPrivacy, and uBlock filter lists with service-worker blocking, cosmetic element hiding, and a per-site Shield toggle.
- **Hard-to-Disable Focus Mode:** One-click Focus Mode toggle next to the address bar to block Shorts/Reels/Explore feeds, custom domains, scheduled blocks, and foreground-tracked daily site time limits. Turning off active blocks requires a 3-step anti-impulse unlock (visual robot grid, exact typing check, and a focused 30-second cooldown) enforced across all profiles and Private windows.
- **Fast & Memory-Light:** Shared WebView2 environment, true lazy session restore, native sleeping tabs (suspend after 10 min, unload after 1 hour), and non-blocking SQLite WAL storage.
- **Private & Local:** All profiles, bookmarks, history, wallpapers, and settings stay strictly on your PC inside `%LOCALAPPDATA%\LightBrowser\`.

---

## Download & Install

Grab the latest Windows release from the **[GitHub Releases](https://github.com/marjukmuztahid/light-browser/releases/latest)** page:

1. **Standard Installer (Recommended):** Download **`LightBrowser-Setup.exe`** and run it.
   - Installs for your user account (`%LOCALAPPDATA%\Programs\Light Browser`) — no administrator privileges required.
   - Creates Start Menu and optional Desktop shortcuts with the app icon.
   - Includes a clean uninstaller in Windows **Installed apps / Add or Remove Programs** (preserves your data on upgrades and asks whether to keep or remove data on uninstall).
2. **Portable Edition (No Install):** Download **`LightBrowser-Windows-Portable.zip`**, extract anywhere, and run `light-browser.exe`.

> **Windows SmartScreen Note**
> Because Light Browser is an independent, unsigned open-source app, Windows Defender SmartScreen may show **"Windows protected your PC"** the first time you run the installer or `.exe`.
> Click **More info** → **Run anyway** to proceed.

---

## Requirements

- **Windows 10** (64-bit) or **Windows 11**
- **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 11 and up-to-date Windows 10 PCs). If missing, Light Browser will detect it on launch and offer a direct link to Microsoft's official WebView2 download page.

---

## Building from Source

Requires Rust (MSVC toolchain) and Visual Studio C++ Build Tools on Windows:

```powershell
cargo build --release
```

The release binary is created at `target\release\light-browser.exe`.
