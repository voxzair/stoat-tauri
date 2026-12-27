#!/usr/bin/env node
// Publish a Windows auto-update for Stoat (Tauri v2).
//
// Flow: build the installer on Windows (with signing env vars set), then run
// this script on that machine. It picks the fresh NSIS updater artifact + its
// signature, writes the manifest (latest.json) and uploads both to the update
// server so clients can pull the update.
//
// Usage:
//   node scripts/publish-update.js [version] [notes]
//
// Environment:
//   UPDATE_BASE_URL   Public base URL that serves the updates directory
//                     (e.g. "https://your-domain.example/desktop/updates").
//                     Used in the generated manifest; defaults to
//                     "https://example.com/desktop/updates".
//   UPDATE_SSH_TARGET Optional scp destination for the updates directory
//                     ("user@host:/path/to/desktop/updates"). When set, the
//                     installer and latest.json are uploaded automatically;
//                     otherwise the exact scp commands are printed.

const fs = require('fs');
const path = require('path');
const { spawnSync } = require('child_process');

const root = path.resolve(__dirname, '..');
const nsisDir = path.join(root, 'src-tauri', 'target', 'release', 'bundle', 'nsis');
const remoteDirPath = 'desktop/updates';
const baseUrl = (process.env.UPDATE_BASE_URL || 'https://example.com/' + remoteDirPath).replace(/\/+$/, '');

let [version, notes] = process.argv.slice(2);

if (!version) {
  const cargo = fs.readFileSync(path.join(root, 'src-tauri', 'Cargo.toml'), 'utf8');
  const m = cargo.match(/^version\s*=\s*"([^"]+)"/m);
  version = m ? m[1] : null;
  if (!version) { console.error('Could not determine version.'); process.exit(1); }
}
if (!notes) notes = 'Release ' + version;

function listFiles() {
  if (!fs.existsSync(nsisDir)) return [];
  return fs.readdirSync(nsisDir);
}

// NSIS updater artifact: "<product>_<version>_x64-setup.exe".
// Prefer the file matching the requested version (lexicographic sort would
// pick 0.2.0 over 0.10.0); fall back to the newest file otherwise.
const candidates = listFiles().filter((f) => f.endsWith('-setup.exe') && !f.endsWith('.sig'));
const exact = candidates.find((f) => f.includes('_' + version + '_'));
const exe = exact || candidates.sort().pop();
if (!exe) {
  console.error('No NSIS updater artifact found in ' + nsisDir);
  console.error('');
  console.error('Build it on Windows first, with the signing env vars set:');
  console.error('  $env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content -Raw "C:\\path\\to\\stoat-update.key").Trim()');
  console.error('  $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = "<password>"');
  console.error('  cargo tauri build   # or: npx tauri build');
  process.exit(1);
}

const sigPath = path.join(nsisDir, exe + '.sig');
if (!fs.existsSync(sigPath)) {
  console.error('Missing signature file: ' + sigPath);
  console.error('Sign it manually: tauri signer sign --app-version ' + version + ' "' + exe + '"');
  process.exit(1);
}

const signature = fs.readFileSync(sigPath, 'utf8').trim();
const manifest = {
  version,
  notes,
  pub_date: new Date().toISOString(),
  platforms: {
    'windows-x86_64': {
      signature,
      url: baseUrl + '/' + exe,
    },
  },
};

const out = path.join(root, 'latest.json');
fs.writeFileSync(out, JSON.stringify(manifest, null, 2) + '\n');

const exeLocal = path.join(nsisDir, exe);
const target = process.env.UPDATE_SSH_TARGET || '';

console.log('Artifact : ' + exeLocal);
console.log('Manifest : ' + out);
console.log('Version  : ' + version);
console.log('Base URL : ' + baseUrl);
console.log('');

if (target) {
  console.log('Uploading to ' + target + ' ...');
  for (const [local, remote] of [
    [exeLocal, exe],
    [out, 'latest.json'],
  ]) {
    const res = spawnSync('scp', [local, target.replace(/\/$/, '') + '/' + remote], {
      stdio: 'inherit',
      shell: process.platform === 'win32',
    });
    if (res.status !== 0) {
      console.error('scp failed for ' + local);
      process.exit(res.status || 1);
    }
  }
  console.log('Done. Clients will see the update on their next check.');
} else {
  console.log('No UPDATE_SSH_TARGET set — nothing uploaded. Run these to publish:');
  console.log('');
  console.log('  scp "' + exeLocal + '" <user>@<host>:<webroot>/' + remoteDirPath + '/');
  console.log('  scp "' + out + '" <user>@<host>:<webroot>/' + remoteDirPath + '/latest.json');
  console.log('');
  console.log('Or set UPDATE_SSH_TARGET="<user>@<host>:<webroot>/' + remoteDirPath + '"');
  console.log('and re-run to upload automatically.');
}
