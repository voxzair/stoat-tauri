use crate::config::Config;

/// Default screen-share capture cap on Windows/WebView2. A 4K BGRA frame is
/// ~33 MB and Chromium keeps several in flight for capture, preview rendering
/// and encoding; 1080p30 cuts that by ~4-8x with plenty of quality for chat.
const WINDOWS_SHARE_CAP: (u32, u32, u32) = (1920, 1080, 30);

/// JavaScript injected into the page when a screen-share cap is configured.
/// The placeholder is replaced with the numeric cap object (see below).
const SHARE_CAP_JS: &str = r#"
  // Windows/WebView2: getDisplayMedia captures at the selected display's
  // native resolution and Chromium keeps several raw frames in flight for
  // capture, preview rendering and encoding. Cap the requested track so screen
  // sharing does not balloon msedgewebview2.exe memory. Override with
  // STOAT_SCREEN_SHARE_CAP=1280x720@24 (or =off to disable the cap).
  (function () {
    const cap = __STOAT_SHARE_CAP__;
    const md = navigator.mediaDevices;
    const proto = (typeof MediaDevices !== "undefined" && MediaDevices.prototype) ||
      (md && Object.getPrototypeOf(md));
    if (!proto || typeof proto.getDisplayMedia !== "function") return;
    const original = proto.getDisplayMedia;
    const capAxis = (value, limit) => {
      if (value === undefined) return { max: limit };
      if (typeof value === "number") return { ideal: Math.min(value, limit), max: limit };
      if (value && typeof value === "object") {
        const out = Object.assign({}, value);
        // Never break an explicit min/exact request that exceeds the cap.
        if ((typeof out.exact === "number" && out.exact > limit) ||
            (typeof out.min === "number" && out.min > limit)) return out;
        out.max = typeof out.max === "number" ? Math.min(out.max, limit) : limit;
        if (typeof out.ideal === "number" && out.ideal > limit) out.ideal = limit;
        return out;
      }
      return { max: limit };
    };
    const capOptions = (options) => {
      const opts = options && typeof options === "object" ? Object.assign({}, options) : {};
      if (opts.video !== false) {
        let video = opts.video;
        if (video === undefined || video === true) video = {};
        if (video && typeof video === "object") {
          const out = Object.assign({}, video);
          out.width = capAxis(out.width, cap.width);
          out.height = capAxis(out.height, cap.height);
          out.frameRate = capAxis(out.frameRate, cap.frameRate);
          opts.video = out;
        }
      }
      return opts;
    };
    const wrapped = function (options) {
      return original.call(this, capOptions(options)).catch((err) => {
        if (err && err.name === "OverconstrainedError") return original.call(this, options);
        throw err;
      });
    };
    try {
      Object.defineProperty(proto, "getDisplayMedia", {
        configurable: true,
        writable: true,
        value: wrapped,
      });
    } catch (_) {
      try { if (md) md.getDisplayMedia = wrapped; } catch (_) {}
    }
  })();
"#;

/// Parses `WIDTHxHEIGHT[@FPS]` from STOAT_SCREEN_SHARE_CAP. Returns None for
/// "off" and for invalid values.
fn parse_share_cap(spec: &str) -> Option<(u32, u32, u32)> {
    let spec = spec.trim().to_ascii_lowercase();
    if spec.is_empty() || matches!(spec.as_str(), "off" | "none" | "false" | "0") {
        return None;
    }
    let (size, fps) = match spec.split_once('@') {
        Some((size, fps)) => (size, fps.parse::<u32>().ok()?),
        None => (spec.as_str(), WINDOWS_SHARE_CAP.2),
    };
    let (width, height) = size.split_once('x')?;
    let width: u32 = width.trim().parse().ok()?;
    let height: u32 = height.trim().parse().ok()?;
    if !(320..=7680).contains(&width)
        || !(240..=4320).contains(&height)
        || !(1..=120).contains(&fps)
    {
        return None;
    }
    Some((width, height, fps))
}

/// Screen-share cap for this platform. Defaults to 1080p30 on Windows
/// (WebView2) and is opt-in elsewhere; `STOAT_SCREEN_SHARE_CAP` overrides it
/// (`WIDTHxHEIGHT@FPS` or `off`) on every platform.
fn screen_share_cap() -> Option<(u32, u32, u32)> {
    if let Ok(raw) = std::env::var("STOAT_SCREEN_SHARE_CAP") {
        let raw = raw.trim();
        if raw.eq_ignore_ascii_case("off") {
            return None;
        }
        if let Some(cap) = parse_share_cap(raw) {
            return Some(cap);
        }
    }
    if cfg!(target_os = "windows") {
        Some(WINDOWS_SHARE_CAP)
    } else {
        None
    }
}

/// Builds the initialization script that shims the Electron preload globals
/// (`window.desktopConfig` and `window.native`) onto the Tauri IPC bridge, so
/// the remote Stoat web app can keep using the same API surface.
///
/// The current config is embedded into the script because the web app reads
/// `window.desktopConfig.get()` synchronously while booting (e.g. for
/// `windowState`/`customFrame`). Waiting for the async `config` event leaves
/// it `null` at that moment and crashes the app on startup.
pub fn init_script(config: &Config, desktop_version: &str, is_wayland: bool) -> String {
    let config_json = serde_json::to_string(config).unwrap_or_else(|_| "{}".to_string());
    let share_cap_js = match screen_share_cap() {
        Some((width, height, frame_rate)) => SHARE_CAP_JS.replace(
            "__STOAT_SHARE_CAP__",
            &format!("{{ width: {width}, height: {height}, frameRate: {frame_rate} }}"),
        ),
        None => String::new(),
    };
    format!(
        r#"
(function () {{
  if (window.__stoatBridge) return;
  window.__stoatBridge = true;
{share_cap_js}
  const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
  let cachedConfig = {config_json};

  const whenTauri = (cb) => {{
    if (window.__TAURI__) {{ cb(); return; }}
    let tries = 0;
    const timer = setInterval(() => {{
      if (window.__TAURI__) {{ clearInterval(timer); cb(); }}
      else if (++tries > 400) clearInterval(timer);
    }}, 25);
  }};

  whenTauri(() => {{
    try {{
      const pending = window.__TAURI__.event.listen("config", (e) => {{ cachedConfig = e.payload; }});
      if (pending && pending.catch) pending.catch(() => {{}});
    }} catch (_) {{}}
  }});

  window.desktopConfig = {{
    get: () => cachedConfig,
    set: (config) => {{
      cachedConfig = {{ ...cachedConfig, ...config }};
      return invoke("set_config", {{ config }}).then((updated) => {{
        cachedConfig = updated;
        return updated;
      }});
    }},
    getAutostart: () => invoke("get_autostart"),
    setAutostart: (state) => invoke("set_autostart", {{ state }}),
  }};

  window.native = {{
    versions: {{
      node: () => "",
      chrome: () => "",
      electron: () => "tauri",
      desktop: () => "{desktop_version}",
    }},
    minimise: () => invoke("minimise"),
    maximise: () => invoke("maximise"),
    close: () => invoke("close"),
    setBadgeCount: (count) => invoke("set_badge_count", {{ count }}),
    onceScreenPicker: () => {{}},
    screenPickerCallback: () => {{}},
    isWayland: async () => {is_wayland},
  }};
}})();
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_share_cap_specs() {
        assert_eq!(parse_share_cap("1920x1080@30"), Some((1920, 1080, 30)));
        assert_eq!(parse_share_cap(" 1280X720 "), Some((1280, 720, 30)));
        assert_eq!(parse_share_cap("640x480@15"), Some((640, 480, 15)));
        assert_eq!(parse_share_cap("off"), None);
        assert_eq!(parse_share_cap("0"), None);
        assert_eq!(parse_share_cap("1920x1080@0"), None);
        assert_eq!(parse_share_cap("100x100"), None);
        assert_eq!(parse_share_cap("nonsense"), None);
    }
}

