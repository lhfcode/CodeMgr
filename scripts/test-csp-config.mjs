import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { resolveConfig } from 'vite';
import ts from 'typescript';

const root = new URL('../', import.meta.url);
const { csp } = JSON.parse(readFileSync(new URL('src-tauri/tauri.conf.json', root), 'utf8')).app.security;
const sources = value => value.split(/\s+/);
const release = 'https://api.github.com/repos/lhfcode/CodeMgr/releases/latest';

test('生产策略仅允许应用资源、IPC 与更新检查；不放行开发服务器', () => {
  assert.equal(csp['default-src'], "'none'");
  assert.equal(csp['script-src'], "'self'");
  assert.deepEqual(sources(csp['connect-src']).sort(), ["'self'", 'ipc:', 'http://ipc.localhost', release].sort());
  for (const key of ['base-uri','form-action','object-src','frame-ancestors','frame-src']) assert.equal(csp[key], "'none'");
});

test('Vite 实际开发响应头只在连接指令追加本地 HMR，不放宽脚本', async () => {
  const dev = await resolveConfig({}, 'serve');
  const header = dev.server.headers['Content-Security-Policy'];
  const directives = Object.fromEntries(header.split(';').map(s => {const [key,...values]=s.trim().split(/\s+/);return [key,values];}));
  const ws = 'ws://' + (process.env.TAURI_DEV_HOST ? new URL('http://'+process.env.TAURI_DEV_HOST).hostname + ':1421' : 'localhost:1420');
  for (const [key,value] of Object.entries(csp)) assert.deepEqual(directives[key], [...sources(value), ...(key === 'connect-src' ? [ws] : [])]);
});

test('真实更新逻辑访问策略允许的精确 URL 并使用本地版本 IPC', async () => {
  const src = readFileSync(new URL('src/version.ts',root),'utf8');
  const js = ts.transpileModule(src,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText;
  const exports={}, urls=[]; let versions=0;
  new Function('exports','require','fetch',js)(exports,id=>{
    assert.equal(id,'@tauri-apps/api/app');return {getVersion:async()=>{versions++;return '0.2.2';}};
  }, async url=>{urls.push(url);return {ok:true,json:async()=>({tag_name:'v0.2.3'})};});
  assert.equal((await exports.checkNewVersion()).hasUpdate,true);
  assert.deepEqual(urls,[release]); assert.ok(sources(csp['connect-src']).includes(urls[0]));assert.equal(versions,1);
});
