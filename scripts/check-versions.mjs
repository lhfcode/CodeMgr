// No build or dependencies required. Print only the checked version for packagers.
import { readFileSync } from 'node:fs';

function read(path) {
  return readFileSync(new URL('../' + path, import.meta.url), 'utf8').replace(/^\uFEFF/, '');
}
function jsonVersion(path) {
  try { return JSON.parse(read(path)).version; }
  catch (err) { throw new Error(path + ': ' + err.message); }
}
// Our Cargo manifest uses a literal [package].version. Never fall back to a
// dependency's version or silently accept a workspace-inherited version.
function cargoVersion() {
  let inPackage = false;
  const found = [];
  for (const line of read('src-tauri/Cargo.toml').split(/\r?\n/)) {
    if (/^\s*\[/.test(line)) inPackage = /^\s*\[package\]\s*(?:#.*)?$/.test(line);
    if (!inPackage) continue;
    const m = line.match(/^\s*version\s*=\s*(["'])([^"']*)\1\s*(?:#.*)?$/);
    if (m) found.push(m[2]);
  }
  return found.length === 1 ? found[0] : undefined;
}
const semver = /^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;
try {
  const versions = {
    'package.json': jsonVersion('package.json'),
    'src-tauri/tauri.conf.json': jsonVersion('src-tauri/tauri.conf.json'),
    'src-tauri/Cargo.toml': cargoVersion(),
  };
  for (const [path, version] of Object.entries(versions)) {
    const match = typeof version === 'string' && semver.exec(version);
    if (!match || match[0] !== version || match[1]?.split('.').some(id => /^0\d+$/.test(id))) {
      throw new Error(path + ': expected a literal SemVer version, got ' + JSON.stringify(version));
    }
  }
  if (new Set(Object.values(versions)).size !== 1) throw new Error('Version mismatch: ' + JSON.stringify(versions));
  console.log(versions['package.json']);
} catch (err) {
  console.error(err.message);
  process.exitCode = 1;
}
