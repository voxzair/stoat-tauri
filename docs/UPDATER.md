# Автообновление Windows-клиента (Stoat)

Клиент сам проверяет обновления при запуске и тихо обновляется (NSIS passive).
Обновления раздаются с вашего HTTPS-хоста по пути `/desktop/updates/`.

## Как это устроено

- Клиент (Tauri v2) при старте запрашивает манифест
  `https://<your-domain>/desktop/updates/latest.json`.
- Если в манифесте версия новее — скачивает подписанный установщик
  (`*.exe`), проверяет подпись (minisign), запускает NSIS в passive-режиме и
  перезапускается.
- Подпись нельзя отключить: установится только артефакт, подписанный нашим
  закрытым ключом.

## Где задаётся адрес обновлений

В репозитории `src-tauri/tauri.conf.json` → `plugins.updater.endpoints`
содержит плейсхолдер `https://example.com/...`. Реальный адрес для конкретного
деплоя кладётся в **неотслеживаемый git** файл
`src-tauri/tauri.windows.conf.json` (Linux — `tauri.linux.conf.json`), который
Tauri автоматически мержит поверх основного конфига:

```json
{
  "plugins": {
    "updater": {
      "endpoints": ["https://<your-domain>/desktop/updates/latest.json"]
    }
  }
}
```

Там же можно задать приватный origin веб-приложения (inline capability
`instance` с `remote.urls`) и при необходимости свой `STOAT_APP_URL`.
Эти файлы перечислены в `.gitignore` — не коммитьте их.

## Ключи подписи (генерируются один раз)

- Закрытый ключ: `~/.tauri/stoat-update.key`
- Публичный ключ: `~/.tauri/stoat-update.key.pub` (вшит в `tauri.conf.json` → `plugins.updater.pubkey`)
- Пароль ключа: `~/.tauri/stoat-update.password`

Потеря закрытого ключа или пароля = больше не сможешь публиковать обновления
(придётся всем переустанавливаться вручную). Храни их надёжно и не коммить.

## Сборка и публикация (на Windows)

1. Подними версию в `src-tauri/tauri.conf.json` и `src-tauri/Cargo.toml`
   (одинаково, строго больше установленной у клиентов).

2. Собери установщик с переменными подписи:

   ```powershell
   cd src-tauri
   $env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content -Raw "C:\path\to\stoat-update.key").Trim()
   $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = (Get-Content -Raw "C:\path\to\stoat-update.password").Trim()
   cargo tauri build
   ```

   Результат: `src-tauri/target/release/bundle/nsis/stoat-tauri_<версия>_x64-setup.exe`
   и рядом `.exe.sig`.

3. Сгенерируй манифест и залей на сервер:

   ```powershell
   cd ..
   $env:UPDATE_BASE_URL = "https://<your-domain>/desktop/updates"
   $env:UPDATE_SSH_TARGET = "<user>@<host>:<webroot>/desktop/updates"
   node scripts/publish-update.js 0.2.0 "changelog"
   ```

   `UPDATE_BASE_URL` попадает в `url` манифеста; `UPDATE_SSH_TARGET` включает
   автоматическую заливку по scp (без него скрипт только создаст `latest.json`
   и напечатает команды `scp`).

   Заливаются два файла в webroot `desktop/updates/`:
   - `stoat-tauri_<версия>_x64-setup.exe`
   - `latest.json`

## Статическая раздача на сервере (один раз)

Нужен HTTPS-роут `/desktop/updates/*`, отдающий каталог с файлами.

**Caddy:**

```
<your-domain> {
    # ...существующая настройка...
    handle_path /desktop/updates/* {
        root * <webroot>/desktop/updates
        file_server
    }
}
```

**Nginx Proxy Manager** (сам статику не отдаёт): поднять отдельный nginx-контейнер
с томом на каталог обновлений и добавить Custom Location `/desktop/updates`
(scheme http, forward host/port этого контейнера). Путь не обрезается, поэтому
файлы должны лежать в `<volume>/desktop/updates/`.

## Проверка

- `curl https://<your-domain>/desktop/updates/latest.json` → должен отдать JSON
  с актуальной версией и подписью.
- `curl -I <url установщика из манифеста>` → 200.
- Поставь старую версию клиента — при старте в логе появится
  `[updater] downloading v...`, затем установка и рестарт.
