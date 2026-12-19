// Fixture only: never invoke a project build or publish an archive.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), 'CodeMgr release '));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(join(root, 'scripts'));
  mkdirSync(join(root, 'src-tauri'));
  for (const name of ['check-versions.mjs', 'build-portable.ps1']) {
    copyFileSync(new URL(name, import.meta.url), join(root, 'scripts', name));
  }
  const write = (path, text) => writeFileSync(join(root, path), text);
  const version = '1.2.3-rc.1+fixture';
  write('package.json', JSON.stringify({version}));
  write('src-tauri/tauri.conf.json', JSON.stringify({version}));
  write('src-tauri/Cargo.toml', '[package]\nversion = "' + version + '" # release\n[dependencies.foo]\nversion = "0.0.1"');
  const run = (exe, args) => {
    const r = spawnSync(exe, args, { cwd: root, encoding: 'utf8' });
    if (r.error) throw r.error;
    return {status: r.status, output: r.stdout + r.stderr};
  };
  return {root, write, version, run};
}

test('three literal versions must be valid and identical', t => {
  const {write, version, run} = fixture(t);
  const check = () => run(process.execPath, ['scripts/check-versions.mjs']);
  assert.deepEqual(check(), {status: 0, output: version + '\n'});
  for (const text of ['{}', '{', '{"version":2}', '{"version":"../escape"}', '{"version":"1.0.0-01"}', '{"version":"2.0.0"}']) {
    write('src-tauri/tauri.conf.json', text);
    const r = check();
    assert.equal(r.status, 1); assert.match(r.output, /tauri.conf.json/);
  }
  write('src-tauri/tauri.conf.json', JSON.stringify({version}));
  write('src-tauri/Cargo.toml', '[package]\n[dependencies.foo]\nversion = "' + version + '"');
  assert.equal(check().status, 1);
});

test('PowerShell 5.1: dry run and failed publications preserve previous bytes', {skip: process.platform !== 'win32'}, t => {
  const {root, write, version, run} = fixture(t);
  const release = 'src-tauri/target/release';
  const out = join(release, 'bundle/portable');
  const name = 'CodeMgr_' + version + '_x64-portable.zip';
  mkdirSync(join(root, out), {recursive: true});
  write(join(out, name), 'previous package');
  const ps = (...args) => run('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', ...args]);
  const script = 'scripts/build-portable.ps1';
  function preserved() {
    assert.deepEqual(readdirSync(join(root, out)), [name]);
    assert.equal(readFileSync(join(root, out, name), 'utf8'), 'previous package');
  }
  write(join(release, 'codemgr.exe'), '');
  let r = ps('-File', script);
  assert.notEqual(r.status, 0); assert.match(r.output, /Missing or empty release executable/); preserved();
  write(join(release, 'codemgr.exe'), 'fixture, not an executable');
  r = ps('-File', script, '-DryRun');
  assert.equal(r.status, 0, r.output); assert.match(r.output, /dry run/); preserved();
  // Force a failure at the last step, after candidate ZIP contents are read back.
  const relZip = join(out, name);
  r = ps('-Command', "$lock = [IO.File]::OpenRead('" + relZip + "'); try { & './" + script + "' } finally { $lock.Dispose() }");
  assert.notEqual(r.status, 0); assert.match(r.output, /::Replace/); preserved();
});
