import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import test from 'node:test';
import { createPinia } from 'pinia';
import ts from 'typescript';

const require = createRequire(import.meta.url);
const source = readFileSync(new URL('../src/stores/projects.ts', import.meta.url), 'utf8');
const js = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;
const project = (path, vcs = 'git') => ({ path, name: path, vcs, group: '', alias: '', color: '', auto_update: false });
const status = branch => ({ vcs: 'git', branch, ahead: 0, behind: 0, changes: [], conflict_count: 0, clean: true, last_fetched: null });

// Run the actual TS store with a fresh Pinia; only the native API boundary is replaced.
async function fixture(paths = ['A']) {
  const statuses = [], remotes = [];
  const capture = calls => (path, vcs) => new Promise((resolve, reject) => calls.push({ path, vcs, resolve, reject }));
  const api = {
    loadProjects: async () => paths.map(path => project(path)), saveProjects: async () => {},
    getStatus: capture(statuses), getRemoteUrl: capture(remotes),
  };
  const exports = {};
  new Function('exports', 'require', js)(exports, id => id === '../api' ? { api } : require(id));
  const store = exports.useProjectStore(createPinia());
  await store.load();
  return { store, api, statuses, remotes };
}

for (const late of ['success', 'failure']) {
  test('写操作后显式刷新发起新读，忽略迟到的 ' + late, async () => {
    const { store, statuses } = await fixture();
    const old = store.refreshAll();
    await store.setMeta('A', { alias: 'updated' });
    const fresh = store.refreshStatus('A');
    assert.deepEqual(statuses.map(r => r.path), ['A', 'A']);
    statuses[1].resolve(status('after write'));
    await fresh;
    if (late === 'failure') statuses[0].reject(Error('old failure'));
    else statuses[0].resolve(status('before write'));
    await old;
    assert.deepEqual(store.statuses.A, status('after write'));
  });
}

test('最新读取失败应可见，旧成功不能清掉错误', async () => {
  const { store, statuses } = await fixture();
  const old = store.refreshStatus('A'), fresh = store.refreshStatus('A');
  statuses[1].reject(Error('current failure'));
  await fresh;
  statuses[0].resolve(status('stale'));
  await old;
  assert.match(store.statuses.A.error, /current failure/);
  assert.equal(store.statuses.A.clean, false);
});

test('不同仓库并行读取；迟到响应不会更改选择或写到其他仓库', async () => {
  const { store, statuses } = await fixture(['A', 'B']);
  store.batchMode = true;
  store.select('A');
  const all = store.refreshAll();
  store.select('B');
  assert.deepEqual(statuses.map(r => r.path), ['A', 'B']);
  statuses[1].resolve(status('branch B'));
  await Promise.resolve();
  assert.equal(store.statuses.B.branch, 'branch B');
  assert.equal(store.statuses.A, undefined);
  statuses[0].resolve(status('branch A'));
  await all;
  assert.equal(store.selectedPath, 'B');
  assert.equal(store.statuses[store.selectedPath].branch, 'branch B');
  assert.equal(store.statuses.A.branch, 'branch A');
});

test('删除后迟到响应不重建缓存，删除重加后旧响应不污染新项目', async () => {
  const { store, statuses, remotes } = await fixture();
  store.select('A');
  const beforeRemoval = store.refreshStatus('A');
  await store.removeProject('A');
  statuses[1].reject(Error('removed'));
  await beforeRemoval;
  assert.equal(store.statuses.A, undefined);
  assert.equal(store.selectedPath, null);
  store.select('A'); // stale UI event
  assert.equal(store.selectedPath, null);
  await store.addProject(project('A'));
  statuses[2].resolve(status('new project'));
  remotes[1].resolve('new remote');
  await Promise.resolve();
  statuses[0].resolve(status('old project'));
  remotes[0].resolve('old remote');
  await Promise.resolve();
  assert.equal(store.statuses.A.branch, 'new project');
  assert.equal(store.remoteUrls.A, 'new remote');
  assert.equal(store.selectedPath, null);
});

test('只改元数据不影响读取归属；重新加载同路径不同 VCS 则作废在途读取', async () => {
  const { store, api, statuses, remotes } = await fixture();
  const first = store.refreshStatus('A');
  await store.setGroup('A', 'team');
  statuses[0].resolve(status('same project'));
  await first;
  assert.equal(store.statuses.A.branch, 'same project');
  store.select('A');
  api.loadProjects = async () => [project('A', 'svn')];
  await store.load();
  statuses[1].reject(Error('old Git status'));
  remotes[0].resolve('old Git remote');
  await Promise.resolve();
  assert.equal(store.statuses.A, undefined);
  assert.equal(store.remoteUrls.A, undefined);
  assert.equal(store.selectedProject.vcs, 'svn');
});
