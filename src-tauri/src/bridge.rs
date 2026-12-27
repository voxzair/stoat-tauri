use crate::config::Config;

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
    format!(
        r#"
(function () {{
  if (window.__stoatBridge) return;
  window.__stoatBridge = true;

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
