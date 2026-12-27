# Сборка Windows-клиента Stoat с автообновлением

Кратко: обновления раздаются с вашего HTTPS-хоста по пути `/desktop/updates/`,
установщик подписывается minisign-ключом, клиент проверяет манифест при старте
и ставит новую версию в passive-режиме NSIS.

## 0. Что уже есть в коде

- `src-tauri/src/updater.rs` — при старте (только Windows) в фоне запрашивает
  манифест, скачивает и ставит обновление. Ошибки не блокируют запуск.
- `src-tauri/src/main.rs` — `updater::spawn()` под `#[cfg(target_os = "windows")]`,
  регистрация `tauri_plugin_updater`.
- `src-tauri/tauri.conf.json`:
  - `bundle.createUpdaterArtifacts: true` — при сборке рядом с exe появляется `.exe.sig`;
  - `plugins.updater.pubkey` — публичный ключ подписи;
  - `plugins.updater.endpoints` — плейсхолдер; реальный адрес задаётся локальным
    `tauri.windows.conf.json` (см. ниже);
  - `plugins.updater.windows.installMode: "passive"` — тихая установка NSIS;
  - NSIS `installMode: "currentUser"` — установка в профиль пользователя, без UAC.
- `src-tauri/capabilities/default.json` — разрешение `updater:default`.
- `src-tauri/Cargo.toml` — зависимость `tauri-plugin-updater = "2"`.
- `scripts/publish-update.js` — генерирует `latest.json` и (опционально) заливает
  установщик + манифест по scp.
- `docs/UPDATER.md` — механизм, ключи, публикация.

Поток: клиент стартует → GET `latest.json` → сравнивает semver → качает
`*-setup.exe` → проверяет подпись вшитым pubkey → запускает NSIS passive →
установщик закрывает приложение и перезапускает его.

## 1. Приватный конфиг деплоя (не в git)

Репозиторий хранит только generic-значения (`https://stoat.chat`, плейсхолдер
endpoint). Для своего инстанса создай на Windows
`src-tauri/tauri.windows.conf.json` (он в `.gitignore`, Tauri мержит его
автоматически):

```json
{
  "app": {
    "security": {
      "capabilities": [
        "default",
        {
          "identifier": "instance",
          "description": "Remote app origin for the private instance.",
          "windows": ["main"],
          "permissions": [
            "core:default",
            "updater:default",
            "allow-get-config",
            "allow-set-config",
            "allow-get-autostart",
            "allow-set-autostart",
            "allow-get-versions",
            "allow-minimise",
            "allow-maximise",
            "allow-close",
            "allow-set-badge-count"
          ],
          "remote": { "urls": ["https://<your-domain>/*"] }
        }
      ]
    }
  },
  "plugins": {
    "updater": {
      "endpoints": ["https://<your-domain>/desktop/updates/latest.json"]
    }
  }
}
```

На Linux аналог — `src-tauri/tauri.linux.conf.json`. Если приложение должно по
умолчанию открывать ваш инстанс, поменяйте дефолт в `src-tauri/src/window.rs`
(`app_url()`) и `src-tauri/src/rpc.rs` локально, не коммитя.

## 2. Ключи подписи (секрет, не в git)

- `~/.tauri/stoat-update.key` — закрытый ключ (нужен при каждой сборке);
- `~/.tauri/stoat-update.password` — пароль ключа;
- `~/.tauri/stoat-update.key.pub` — публичный ключ (уже вшит в `tauri.conf.json`).

Скопируй `.key` и `.password` на Windows отдельно от исходников
(scp/sftp/USB), например в `C:\stoat-keys\`. Не клади их в git, архивы и чат.

Потеря ключа или пароля = новые обновления выпускать нельзя, всем придётся
переустанавливать клиент вручную.

## 3. Что установить на Windows

- Windows 10/11 x64.
- **Visual Studio Build Tools** («Desktop development with C++» — MSVC и Windows SDK).
- **Rust** через rustup (toolchain `stable-x86_64-pc-windows-msvc`).
- **Tauri CLI v2**: `cargo install tauri-cli --version "^2" --locked`
- **Node.js LTS** — для `scripts/publish-update.js`.
- OpenSSH-клиент (`ssh`/`scp`) — в Windows 10/11 уже есть.
- Интернет при первой сборке (Tauri скачает NSIS и WebView2 bootstrapper).

## 4. Сборка установщика

1. Подними версию **в двух местах** до одинакового значения (например `0.2.0`):
   - `src-tauri/tauri.conf.json` → `"version"`;
   - `src-tauri/Cargo.toml` → `version`.
   Манифест `latest.json` должен содержать ту же версию. Версия должна быть
   строго больше установленной у клиентов, иначе обновление не сработает.

2. В PowerShell:

   ```powershell
   cd C:\src\stoat-tauri\src-tauri
   $env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content -Raw "C:\stoat-keys\stoat-update.key").Trim()
   $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = (Get-Content -Raw "C:\stoat-keys\stoat-update.password").Trim()
   cargo tauri build
   ```

   Переменная называется именно `TAURI_SIGNING_PRIVATE_KEY` (путь или
   содержимое ключа); `TAURI_SIGNING_PRIVATE_KEY_PATH` Tauri не читает.

3. Результат:

   - `src-tauri\target\release\bundle\nsis\stoat-tauri_<версия>_x64-setup.exe`;
   - `...setup.exe.sig` — если `.sig` нет, подпись не подхватилась.

## 5. Публикация обновления

Сервер (один раз): HTTPS-роут `/desktop/updates/*` на каталог с файлами
(примеры для Caddy и Nginx Proxy Manager — в `docs/UPDATER.md`).

На Windows:

```powershell
cd C:\src\stoat-tauri
$env:UPDATE_BASE_URL = "https://<your-domain>/desktop/updates"
$env:UPDATE_SSH_TARGET = "<user>@<host>:<webroot>/desktop/updates"
node scripts/publish-update.js 0.2.0 "что нового"
```

Скрипт создаст `latest.json` в корне репозитория и через `scp` зальёт
установщик и манифест. Без `UPDATE_SSH_TARGET` только напечатает команды.
Первый scp может спросить пароль/подтвердить host key.

Проверка:

```powershell
curl.exe https://<your-domain>/desktop/updates/latest.json
curl.exe -I https://<your-domain>/desktop/updates/stoat-tauri_0.2.0_x64-setup.exe
```

В манифесте `version` = новая версия, `signature` = содержимое `.sig`,
`url` открывается с кодом 200.

## 6. Как проверить автообновление

1. Установи старую версию (собранную с апдейтером). Клиенты, собранные до
   появления апдейтера, сами не обновятся — нужна одна ручная установка.
2. Опубликуй новую версию.
3. Полностью выйди из клиента (включая трей) и запусти снова. В логе (stderr)
   будет `[updater] downloading v...`, затем окно NSIS passive и перезапуск.
4. Лог можно снять так:

   ```powershell
   & "$env:LOCALAPPDATA\stoat-tauri\stoat-tauri.exe" 2> "$env:TEMP\stoat-updater.log"
   Get-Content "$env:TEMP\stoat-updater.log"
   ```

   Нет строк `[updater]` → в сборке отсутствует проводка апдейтера (проверь
   `Select-String src-tauri\src\main.rs -Pattern updater` — должно быть 3
   совпадения: `mod updater`, `tauri_plugin_updater::Builder`, `updater::spawn`).
   `check failed` → сеть/сертификат/URL манифеста.
   `install failed` → запуск NSIS.

## 7. Ограничения

- Проверка обновлений только на Windows и только при запуске (нет периодического
  опроса и UI-кнопки «проверить обновления»).
- Linux-сборки апдейтер не проверяют.
