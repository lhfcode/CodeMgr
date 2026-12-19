import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import ts from 'typescript';
import { createPinia, setActivePinia } from 'pinia';
const require = createRequire(import.meta.url);
function loadStore(file, name, api) {
  setActivePinia(createPinia());
  const src = readFileSync(new URL('../src/stores/' + file + '.ts', import.meta.url), 'utf8');
  const js = ts.transpileModule(src, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText;
  const exp = {};
  new Function('exports', 'require', js)(exp, id => id === '../api' ? { api } : require(id));
  return exp[name]();
}
const project = path => ({ path, name: path, vcs: 'git', group: '', alias: '', color: '', auto_update: false });
test('坏清单不允许用空列表保存，修复后可重新读取', async () => {
  let bad = true, writes = 0;
  const store = loadStore('projects','useProjectStore',{
    loadProjects: async () => { if(bad) throw Error('坏清单'); return [project('A')]; },
    saveProjects: async () => { writes++; },
  });
  await assert.rejects(store.load());
  await assert.rejects(store.addProject(project('B')));
  assert.equal(writes,0);
  bad=false; await store.load(); assert.deepEqual(store.projects.map(p=>p.path), ['A']);
});
test('保存失败不更改可见清单，也不阻断下一次独立保存',async()=>{
  let fail=true; const writes=[];
  const store=loadStore('projects','useProjectStore',{
    loadProjects:async()=>[project('A')], saveProjects:async list=>{ if(fail){fail=false; throw Error('readonly');} writes.push(list.map(p=>p.path)); },
    getStatus:async()=>({}), getRemoteUrl:async()=>'',
  });
  await store.load(); await assert.rejects(store.removeProject('A')); assert.equal(store.projects[0].path,'A');
  await Promise.all([store.addProject(project('B')),store.addProject(project('C'))]);
  assert.deepEqual(writes,[['A','B'],['A','B','C']]);
});
test('设置未加载或保存失败时不生效',async()=>{
  let n=0;
  const store=loadStore('settings','useSettingsStore',{ loadSettings:async()=>({auto_refresh_secs:0}), saveSettings:async()=>{n++;throw Error('readonly');} });
  const next={...store.settings,auto_refresh_secs:20}; await assert.rejects(store.save(next)); assert.equal(n,0);
  await store.load(); await assert.rejects(store.save(next)); assert.equal(n,1);assert.equal(store.settings.auto_refresh_secs,0);
});
