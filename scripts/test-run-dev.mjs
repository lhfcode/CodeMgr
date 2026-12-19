// Windows regression: exercise only the preflight, never the launcher or a server.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';

const batch = readFileSync(new URL('../run-dev.bat', import.meta.url), 'utf8');
assert.doesNotMatch(batch, /\b(taskkill|tasklist|stop-process|codemgr\.exe)\b/i);
const guard = batch.match(/^powershell\.exe [^\r\n]* -Command "([^"\r\n]+)"\r?\nif errorlevel 1 exit \/b 1\s+where pnpm/im);
assert.ok(guard, 'an unsuccessful preflight must exit before launching pnpm');
assert.match(batch.slice(guard.index + guard[0].length), /^call pnpm tauri dev\s*$/im);

const query = '[System.Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners()';
assert.ok(guard[1].includes(query));
for (const [fixture, code, diagnostic] of [
  ['@()', 0],
  ['@([pscustomobject]@{Port=14200})', 0],
  ['@([pscustomobject]@{Port=80}, [pscustomobject]@{Port=1420})', 1, /1420.*in use/i],
  ["$(throw 'query failed')", 1, /query failed/i],
]) {
  const result = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', guard[1].replace(query, () => fixture)], { encoding: 'utf8' });
  if (result.error) throw result.error;
  assert.equal(result.status, code, result.stderr);
  if (diagnostic) assert.match(result.stdout + result.stderr, diagnostic);
}
console.log('PASS: free, unrelated listener, occupied, and failed lookup; no dev server launched.');
