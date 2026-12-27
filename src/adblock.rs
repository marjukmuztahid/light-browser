use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use adblock::Engine;
use serde::{Deserialize, Serialize};
use url::Url;

pub const MAX_COSMETIC_MSG_BYTES: usize = 32 * 1024;
pub const MAX_COSMETIC_TOKENS: usize = 256;
pub const MAX_TOKEN_LEN: usize = 128;

const REFRESH_INTERVAL_SECS: i64 = 3 * 24 * 3600;
const FILTER_LIST_URLS: &[&str] = &[
    "https://easylist.to/easylist/easylist.txt",
    "https://easylist.to/easylist/easyprivacy.txt",
    "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt",
    "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/quick-fixes.txt",
];

/// Baseline rules active immediately before the first EasyList/EasyPrivacy download finishes.
const BASELINE_RULES: &str = "\
||doubleclick.net^
||googlesyndication.com^
||googleadservices.com^
||google-analytics.com^
||googletagmanager.com^
||adservice.google.com^
||pagead2.googlesyndication.com^
||amazon-adsystem.com^
||taboola.com^
||outbrain.com^
||scorecardresearch.com^
||quantserve.com^
youtube.com##+js(json-prune, adPlacements playerAds adSlots)
youtube.com##.ytp-ad-module
youtube.com##ytd-ad-slot-renderer
";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FilterStatus {
    pub lists_loaded: bool,
    pub last_updated: i64,
    pub updating: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PageCosmeticPlan {
    pub injected_script: String,
    pub hide_css: String,
    pub exceptions: HashSet<String>,
    pub generichide: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CosmeticProbeMessage {
    #[serde(default)]
    pub classes: Vec<String>,
    #[serde(default)]
    pub ids: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CacheMeta {
    last_updated: i64,
}

pub struct AdBlocker {
    engine: RwLock<Engine>,
    enabled: AtomicBool,
    whitelist: RwLock<HashSet<String>>,
    status: RwLock<FilterStatus>,
    cache_dir: PathBuf,
}

impl AdBlocker {
    pub fn new(cache_dir: PathBuf, enabled: bool, whitelist: HashSet<String>) -> Arc<Self> {
        let baseline = build_engine_from_lists(&[BASELINE_RULES.to_string()]);
        let blocker = Arc::new(Self {
            engine: RwLock::new(baseline),
            enabled: AtomicBool::new(enabled),
            whitelist: RwLock::new(whitelist),
            status: RwLock::new(FilterStatus::default()),
            cache_dir,
        });

        let bg = Arc::clone(&blocker);
        let _ = thread::Builder::new()
            .name("adblock-loader".to_string())
            .spawn(move || bg.init_and_refresh_if_needed());

        blocker
    }

    #[cfg(test)]
    pub fn from_rules_for_test(rules: &str, enabled: bool, whitelist: HashSet<String>) -> Self {
        let engine = build_engine_from_lists(&[rules.to_string()]);
        Self {
            engine: RwLock::new(engine),
            enabled: AtomicBool::new(enabled),
            whitelist: RwLock::new(whitelist),
            status: RwLock::new(FilterStatus {
                lists_loaded: true,
                last_updated: unix_now(),
                updating: false,
                last_error: None,
            }),
            cache_dir: std::env::temp_dir(),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn is_host_whitelisted(&self, host: &str) -> bool {
        let norm = host.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return false;
        }
        self.whitelist
            .read()
            .map(|w| w.contains(&norm))
            .unwrap_or(false)
    }

    pub fn set_host_whitelisted(&self, host: &str, disabled: bool) {
        let norm = host.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return;
        }
        if let Ok(mut w) = self.whitelist.write() {
            if disabled {
                w.insert(norm);
            } else {
                w.remove(&norm);
            }
        }
    }

    pub fn status(&self) -> FilterStatus {
        self.status
            .read()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    pub fn trigger_refresh(self: &Arc<Self>) {
        {
            let Ok(mut st) = self.status.write() else {
                return;
            };
            if st.updating {
                return;
            }
            st.updating = true;
            st.last_error = None;
        }

        let bg = Arc::clone(self);
        let _ = thread::Builder::new()
            .name("adblock-refresh".to_string())
            .spawn(move || bg.download_and_swap());
    }

    fn init_and_refresh_if_needed(&self) {
        let dat_path = self.cache_dir.join("engine.dat");
        let meta_path = self.cache_dir.join("meta.json");

        let mut loaded_cache = false;
        let mut last_updated = 0i64;

        if let Ok(bytes) = fs::read(&dat_path) {
            let mut engine = Engine::default();
            if engine.deserialize(&bytes).is_ok() {
                engine.use_resources(core_scriptlet_resources());
                if let Ok(mut guard) = self.engine.write() {
                    *guard = engine;
                    loaded_cache = true;
                }
            }
        }

        if let Ok(meta_text) = fs::read_to_string(&meta_path) {
            if let Ok(meta) = serde_json::from_str::<CacheMeta>(&meta_text) {
                last_updated = meta.last_updated;
            }
        }

        let now = unix_now();
        let needs_refresh = !loaded_cache || (now - last_updated) >= REFRESH_INTERVAL_SECS;

        if let Ok(mut st) = self.status.write() {
            st.lists_loaded = loaded_cache;
            st.last_updated = last_updated;
            st.updating = needs_refresh;
        }

        if needs_refresh {
            self.download_and_swap();
        }
    }

    fn download_and_swap(&self) {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(25)))
            .build()
            .into();

        let mut downloaded = Vec::new();
        let mut errors = Vec::new();

        for &url in FILTER_LIST_URLS {
            match agent.get(url).call() {
                Ok(mut resp) => match resp
                    .body_mut()
                    .with_config()
                    .limit(20 * 1024 * 1024)
                    .read_to_string()
                {
                    Ok(text) if !text.is_empty() => downloaded.push(text),
                    Ok(_) => errors.push(format!("{url}: empty response")),
                    Err(e) => errors.push(format!("{url}: {e}")),
                },
                Err(e) => errors.push(format!("{url}: {e}")),
            }
        }

        if downloaded.is_empty() {
            if let Ok(mut st) = self.status.write() {
                st.updating = false;
                st.last_error = Some(errors.join("; "));
            }
            return;
        }

        let engine = build_engine_from_lists(&downloaded);
        let serialized = engine.serialize();
        let now = unix_now();

        if fs::create_dir_all(&self.cache_dir).is_ok() {
            let tmp_path = self.cache_dir.join("engine.dat.tmp");
            let dat_path = self.cache_dir.join("engine.dat");
            if fs::write(&tmp_path, &serialized).is_ok() {
                let _ = fs::rename(&tmp_path, &dat_path);
            }
            if let Ok(meta_json) = serde_json::to_string(&CacheMeta { last_updated: now }) {
                let _ = fs::write(self.cache_dir.join("meta.json"), meta_json);
            }
        }

        if let Ok(mut guard) = self.engine.write() {
            *guard = engine;
        }
        if let Ok(mut st) = self.status.write() {
            st.lists_loaded = true;
            st.last_updated = now;
            st.updating = false;
            st.last_error = if errors.is_empty() {
                None
            } else {
                Some(format!("Partial update ({} list error(s))", errors.len()))
            };
        }
    }

    /// Fast network filter check with immediate short-circuit for non-network/internal/whitelisted URLs.
    pub fn should_block_request(
        &self,
        request_url: &str,
        source_url: &str,
        resource_type: &str,
    ) -> bool {
        if !self.enabled.load(Ordering::Relaxed) {
            return false;
        }
        if resource_type == "document" || is_short_circuit_url(request_url) {
            return false;
        }
        if is_internal_url(source_url) {
            return false;
        }

        if let Some(host) = extract_host(source_url).or_else(|| extract_host(request_url)) {
            if self.is_host_whitelisted(&host) {
                return false;
            }
        }

        let effective_source = if source_url.starts_with("http://") || source_url.starts_with("https://") {
            source_url
        } else {
            request_url
        };

        let Ok(req) = Request::new(request_url, effective_source, resource_type, "get") else {
            return false;
        };
        let Ok(guard) = self.engine.read() else {
            return false;
        };
        guard.check_network_request(&req).should_block()
    }

    pub fn cosmetic_plan_for_url(&self, url: &str) -> Option<PageCosmeticPlan> {
        if !self.enabled.load(Ordering::Relaxed) {
            return None;
        }
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return None;
        }
        if is_internal_url(url) {
            return None;
        }
        if let Some(host) = extract_host(url) {
            if self.is_host_whitelisted(&host) {
                return None;
            }
        }

        let guard = self.engine.read().ok()?;
        let res = guard.url_cosmetic_resources(url);

        let mut selectors: Vec<&str> = res.hide_selectors.iter().map(String::as_str).collect();
        selectors.sort_unstable();
        let hide_css = format_hide_css(&selectors);

        Some(PageCosmeticPlan {
            injected_script: res.injected_script,
            hide_css,
            exceptions: res.exceptions,
            generichide: res.generichide,
        })
    }

    /// Security boundary: strictly deserializes only `{ classes, ids }` within hard caps
    /// and passes sanitized tokens exclusively to `adblock`'s cosmetic filter API.
    pub fn parse_and_match_cosmetic_message(
        &self,
        page_url: &str,
        raw_json: &str,
        exceptions: &HashSet<String>,
        generichide: bool,
    ) -> Option<String> {
        if !self.enabled.load(Ordering::Relaxed) || generichide {
            return None;
        }
        if raw_json.len() > MAX_COSMETIC_MSG_BYTES || is_internal_url(page_url) {
            return None;
        }
        if let Some(host) = extract_host(page_url) {
            if self.is_host_whitelisted(&host) {
                return None;
            }
        }

        let probe: CosmeticProbeMessage = serde_json::from_str(raw_json).ok()?;

        let classes: Vec<String> = probe
            .classes
            .into_iter()
            .take(MAX_COSMETIC_TOKENS)
            .filter(|t| is_safe_css_token(t))
            .collect();
        let ids: Vec<String> = probe
            .ids
            .into_iter()
            .take(MAX_COSMETIC_TOKENS)
            .filter(|t| is_safe_css_token(t))
            .collect();

        if classes.is_empty() && ids.is_empty() {
            return None;
        }

        let guard = self.engine.read().ok()?;
        let selectors = guard.hidden_class_id_selectors(&classes, &ids, exceptions);
        if selectors.is_empty() {
            return None;
        }
        let refs: Vec<&str> = selectors.iter().map(String::as_str).collect();
        Some(format_hide_css(&refs))
    }
}

pub fn build_document_start_script(plan: &PageCosmeticPlan) -> String {
    let mut out = String::new();

    if !plan.injected_script.is_empty() {
        out.push_str("(function(){try{\n");
        out.push_str(&plan.injected_script);
        out.push_str("\n}catch(_){}})();\n");
    }

    let css_json = serde_json::to_string(&plan.hide_css).unwrap_or_else(|_| "\"\"".to_string());
    let observe = if plan.generichide { "false" } else { "true" };

    out.push_str(&format!(
        r#"(function(){{
  const initialCss = {css_json};
  const shouldObserve = {observe};
  function injectStyle(id, css) {{
    if (!css) return;
    const attach = () => {{
      const root = document.head || document.documentElement;
      if (!root) return false;
      let el = document.getElementById(id);
      if (!el) {{
        el = document.createElement("style");
        el.id = id;
        root.appendChild(el);
      }}
      el.textContent += (el.textContent ? "\n" : "") + css;
      return true;
    }};
    if (!attach()) {{
      document.addEventListener("DOMContentLoaded", attach, {{ once: true }});
    }}
  }}
  if (initialCss) injectStyle("__lb_cosmetic_static", initialCss);
  if (!shouldObserve || !window.chrome || !window.chrome.webview) return;

  const seenC = new Set();
  const seenI = new Set();
  let pendingC = [];
  let pendingI = [];
  let timer = null;

  function flush() {{
    timer = null;
    if (pendingC.length === 0 && pendingI.length === 0) return;
    const classes = pendingC.splice(0, 256);
    const ids = pendingI.splice(0, 256);
    try {{
      window.chrome.webview.postMessage({{ classes, ids }});
    }} catch (_) {{}}
  }}

  function scanNode(node) {{
    if (!node || node.nodeType !== 1) return;
    if (node.id && typeof node.id === "string" && node.id.length <= 128 && !seenI.has(node.id)) {{
      seenI.add(node.id);
      if (pendingI.length < 256) pendingI.push(node.id);
    }}
    const cl = node.classList;
    if (cl && cl.length) {{
      for (let i = 0; i < cl.length; i++) {{
        const c = cl[i];
        if (c && c.length <= 128 && !seenC.has(c)) {{
          seenC.add(c);
          if (pendingC.length < 256) pendingC.push(c);
        }}
      }}
    }}
  }}

  function scheduleFlush() {{
    if (!timer && (pendingC.length > 0 || pendingI.length > 0)) {{
      timer = setTimeout(flush, 250);
    }}
  }}

  function startObserver() {{
    const target = document.documentElement;
    if (!target) return;
    const all = target.querySelectorAll("[id],[class]");
    for (let i = 0; i < all.length && (pendingC.length < 256 || pendingI.length < 256); i++) {{
      scanNode(all[i]);
    }}
    scheduleFlush();
    const obs = new MutationObserver((mutations) => {{
      for (const m of mutations) {{
        for (const n of m.addedNodes) {{
          if (n.nodeType !== 1) continue;
          scanNode(n);
          if (n.querySelectorAll) {{
            const kids = n.querySelectorAll("[id],[class]");
            for (let i = 0; i < kids.length && pendingC.length < 256; i++) scanNode(kids[i]);
          }}
        }}
      }}
      scheduleFlush();
    }});
    obs.observe(target, {{ childList: true, subtree: true }});
  }}

  if (document.readyState === "loading") {{
    document.addEventListener("DOMContentLoaded", startObserver, {{ once: true }});
  }} else {{
    startObserver();
  }}
}})();"#
    ));

    out
}

pub fn extract_host(url: &str) -> Option<String> {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

fn is_short_circuit_url(url: &str) -> bool {
    url.starts_with("data:")
        || url.starts_with("blob:")
        || url.starts_with("about:")
        || is_internal_url(url)
}

fn is_internal_url(url: &str) -> bool {
    url.starts_with("https://appassets.lightbrowser/")
        || url.starts_with("https://newtab.lightbrowser/")
        || url.starts_with("https://wallpapers.lightbrowser.local/")
        || extract_host(url).is_some_and(|h| h.ends_with(".lightbrowser.local"))
}

fn is_safe_css_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= MAX_TOKEN_LEN
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn format_hide_css(selectors: &[&str]) -> String {
    if selectors.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for chunk in selectors.chunks(200) {
        out.push_str(&chunk.join(", "));
        out.push_str(" { display: none !important; }\n");
    }
    out
}

fn build_engine_from_lists(lists: &[String]) -> Engine {
    let mut filter_set = FilterSet::new(false);
    for text in lists {
        filter_set.add_filter_list(text.clone(), ParseOptions::default());
    }
    let mut engine = Engine::new_with_filter_set(filter_set);
    engine.use_resources(core_scriptlet_resources());
    engine
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn make_js_resource(name: &str, aliases: &[&str], js_src: &str) -> Resource {
    Resource {
        name: name.to_string(),
        aliases: aliases.iter().map(|s| (*s).to_string()).collect(),
        kind: ResourceType::Mime(MimeType::ApplicationJavascript),
        content: base64_encode(js_src.as_bytes()),
        dependencies: Vec::new(),
        permission: PermissionMask::default(),
    }
}

/// Core uBlock-compatible scriptlet implementations used for anti-adblock and video ad rules.
fn core_scriptlet_resources() -> Vec<Resource> {
    vec![
        make_js_resource(
            "set-constant.js",
            &["set.js", "set-constant", "set"],
            r#"(function(){
const chain='{{1}}', cValue='{{2}}';
if(!chain||chain.startsWith('{{'))return;
let val;
if(cValue==='undefined')val=undefined;
else if(cValue==='false')val=false;
else if(cValue==='true')val=true;
else if(cValue==='null')val=null;
else if(cValue==="''")val='';
else if(cValue==='noopFunc')val=function(){};
else if(cValue==='trueFunc')val=function(){return true;};
else if(cValue==='falseFunc')val=function(){return false;};
else if(cValue==='emptyObj')val={};
else if(cValue==='emptyArr')val=[];
else if(/^-?\d+$/.test(cValue))val=parseInt(cValue,10);
else val=cValue;
const props=chain.split('.');
let owner=window;
for(let i=0;i<props.length-1;i++){
  if(owner==null||typeof owner!=='object')return;
  if(!(props[i] in owner))owner[props[i]]={};
  owner=owner[props[i]];
}
const prop=props[props.length-1];
try{Object.defineProperty(owner,prop,{get(){return val;},set(){},configurable:true});}catch(_){}
})();"#,
        ),
        make_js_resource(
            "abort-on-property-read.js",
            &["aopr.js", "abort-on-property-read", "aopr"],
            r#"(function(){
const chain='{{1}}';
if(!chain||chain.startsWith('{{'))return;
const magic=String.fromCharCode(Date.now()%26+97)+Math.random().toString(36).slice(2);
const abort=()=>{throw new ReferenceError(magic);};
const props=chain.split('.');
let owner=window;
for(let i=0;i<props.length-1;i++){
  if(owner==null||typeof owner!=='object')return;
  if(!(props[i] in owner))owner[props[i]]={};
  owner=owner[props[i]];
}
try{Object.defineProperty(owner,props[props.length-1],{get:abort,set(){},configurable:true});}catch(_){}
})();"#,
        ),
        make_js_resource(
            "abort-on-property-write.js",
            &["aopw.js", "abort-on-property-write", "aopw"],
            r#"(function(){
const chain='{{1}}';
if(!chain||chain.startsWith('{{'))return;
const magic=String.fromCharCode(Date.now()%26+97)+Math.random().toString(36).slice(2);
const abort=()=>{throw new ReferenceError(magic);};
const props=chain.split('.');
let owner=window;
for(let i=0;i<props.length-1;i++){
  if(owner==null||typeof owner!=='object')return;
  if(!(props[i] in owner))owner[props[i]]={};
  owner=owner[props[i]];
}
let cur=owner[props[props.length-1]];
try{Object.defineProperty(owner,props[props.length-1],{get(){return cur;},set:abort,configurable:true});}catch(_){}
})();"#,
        ),
        make_js_resource(
            "abort-current-inline-script.js",
            &["acis.js", "abort-current-inline-script", "acis"],
            r#"(function(){
const target='{{1}}', needle='{{2}}';
if(!target||target.startsWith('{{'))return;
const re=needle&&!needle.startsWith('{{')?new RegExp(needle):null;
const props=target.split('.');
let owner=window;
for(let i=0;i<props.length-1;i++){
  if(owner==null)return;
  owner=owner[props[i]];
}
const prop=props[props.length-1];
let cur=owner[prop];
try{
  Object.defineProperty(owner,prop,{
    get(){
      const s=document.currentScript;
      if(s&&(!re||re.test(s.textContent||'')))throw new ReferenceError('lb-acis');
      return cur;
    },
    set(v){cur=v;},
    configurable:true
  });
}catch(_){}
})();"#,
        ),
        make_js_resource(
            "json-prune.js",
            &["json-prune"],
            r#"(function(){
const rawPaths='{{1}}';
if(!rawPaths||rawPaths.startsWith('{{'))return;
const paths=rawPaths.split(/\s+/).filter(Boolean).map(p=>p.split('.'));
function prune(obj){
  if(!obj||typeof obj!=='object')return obj;
  for(const path of paths){
    let cur=obj;
    for(let i=0;i<path.length-1;i++){
      if(!cur||typeof cur!=='object')break;
      cur=cur[path[i]];
    }
    if(cur&&typeof cur==='object')delete cur[path[path.length-1]];
  }
  return obj;
}
const origParse=JSON.parse;
JSON.parse=function(...args){return prune(origParse.apply(this,args));};
const origJson=Response.prototype.json;
Response.prototype.json=function(){return origJson.apply(this,arguments).then(prune);};
})();"#,
        ),
        make_js_resource("noopjs", &["noop.js", "noopfn", "noop-func.js"], "(function(){})();"),
        make_js_resource("nobab.js", &["bab-defuser.js"], "(function(){})();"),
    ]
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RULES: &str = "\
||ads.example.net^
||tracker.test/pixel.js
##.ad-banner
###sponsored-box
example.com##.site-specific-ad
video.test##+js(set-constant, ytInitialPlayerResponse.adPlacements, undefined)
";

    #[test]
    fn blocks_ads_and_short_circuits_special_and_whitelisted_urls() {
        let mut wl = HashSet::new();
        wl.insert("allowed.test".to_string());
        let blocker = AdBlocker::from_rules_for_test(SAMPLE_RULES, true, wl);

        assert!(blocker.should_block_request(
            "https://ads.example.net/banner.js",
            "https://news.test/article",
            "script"
        ));
        assert!(!blocker.should_block_request(
            "https://news.test/app.js",
            "https://news.test/article",
            "script"
        ));

        // Short-circuit data:, blob:, about:, and internal URLs
        assert!(!blocker.should_block_request(
            "data:image/png;base64,abc",
            "https://news.test/",
            "image"
        ));
        assert!(!blocker.should_block_request(
            "blob:https://news.test/123",
            "https://news.test/",
            "media"
        ));
        assert!(!blocker.should_block_request(
            "about:blank",
            "https://news.test/",
            "document"
        ));
        assert!(!blocker.should_block_request(
            "https://wallpapers.lightbrowser.local/ws_1_1798389918194.jpg",
            "https://newtab.lightbrowser/index.html",
            "image"
        ));

        // Whitelisted host short-circuits before querying engine
        assert!(!blocker.should_block_request(
            "https://ads.example.net/banner.js",
            "https://allowed.test/page",
            "script"
        ));

        // Global toggle disables blocking
        blocker.set_enabled(false);
        assert!(!blocker.should_block_request(
            "https://ads.example.net/banner.js",
            "https://news.test/article",
            "script"
        ));
    }

    #[test]
    fn generates_cosmetic_css_and_scriptlets() {
        let blocker = AdBlocker::from_rules_for_test(SAMPLE_RULES, true, HashSet::new());

        let plan = blocker
            .cosmetic_plan_for_url("https://example.com/page")
            .unwrap();
        assert!(plan.hide_css.contains(".site-specific-ad"));

        let video_plan = blocker
            .cosmetic_plan_for_url("https://video.test/watch?v=1")
            .unwrap();
        assert!(video_plan.injected_script.contains("ytInitialPlayerResponse.adPlacements"));
    }

    #[test]
    fn strictly_validates_and_caps_cosmetic_messages() {
        let blocker = AdBlocker::from_rules_for_test(SAMPLE_RULES, true, HashSet::new());
        let empty_exc = HashSet::new();

        // Valid cosmetic probe returns hiding CSS
        let css = blocker
            .parse_and_match_cosmetic_message(
                "https://news.test/",
                r#"{"classes":["ad-banner","normal"],"ids":["sponsored-box"]}"#,
                &empty_exc,
                false,
            )
            .unwrap();
        assert!(css.contains(".ad-banner"));
        assert!(css.contains("#sponsored-box"));

        // Any extra/unknown command field is strictly rejected
        assert!(blocker
            .parse_and_match_cosmetic_message(
                "https://news.test/",
                r#"{"type":"navigate","classes":["ad-banner"],"ids":[]}"#,
                &empty_exc,
                false,
            )
            .is_none());

        // Oversized payload rejected
        let huge = format!(r#"{{"classes":["{}"],"ids":[]}}"#, "a".repeat(MAX_COSMETIC_MSG_BYTES));
        assert!(blocker
            .parse_and_match_cosmetic_message("https://news.test/", &huge, &empty_exc, false)
            .is_none());
    }

    #[test]
    fn serializes_and_deserializes_engine_cache() {
        let engine = build_engine_from_lists(&[SAMPLE_RULES.to_string()]);
        let bytes = engine.serialize();
        let mut restored = Engine::default();
        restored.deserialize(&bytes).unwrap();
        let req = Request::new(
            "https://ads.example.net/ad.js",
            "https://news.test/",
            "script",
            "get",
        )
        .unwrap();
        assert!(restored.check_network_request(&req).should_block());
    }
}
