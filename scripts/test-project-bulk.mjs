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
const project = path => ({ path, name: path, vcs: 'git', group: '', alias: '', color: '', auto_update: false });
const paths = projects => projects.map(p => p.path);

async function fixture(initial = []) {
  const saves = [], statuses = [], remotes = [];
  const api = {
    loadProjects: async () => initial.map(project),
    saveProjects: next => new Promise((resolve, reject) => saves.push({ paths: paths(next), resolve, reject })),
    getStatus: async path => { statuses.push(path); return {}; },
    getRemoteUrl: async path => { remotes.push(path); return ''; },
  };
  const exports = {};
  new Function('exports', 'require', js)(exports, id => id === '../api' ? { api } : require(id));
  const store = exports.useProjectStore(createPinia());
  await store.load();
  return { store, saves, statuses, remotes, key: exports.projectPathKey };
}

const tick = () => new Promise(resolve => setImmediate(resolve));

test('Windows separator and case aliases preserve drive, UNC and component boundaries', async () => {
  const { key } = await fixture();
  for (const [a, b] of [ ['C:/', 'c:\\\\'], ['D:/Work//X/', 'd:\\work\\x'],
    ['//Server/Share/', '\\\\server\\share'], ['/', '\\'] ]) assert.equal(key(a), key(b));
  for (const [a, b] of [ ['C:', 'C:/'], ['C:repo', 'C:/repo'], ['/', ''],
    ['//server/share', '/server/share'], ['//server/share', '//other/share'],
    ['D:/a/bc', 'D:/ab/c'], ['D:/a', 'D:/a2'], ['D:/a', 'C:/a'] ]) assert.notEqual(key(a), key(b));
});

test('one save for unique candidates, no publication or refresh before success', async () => {
  const initial = 'C:\\Old', first = 'C:\\Work\\Repo/', second = '//Server/Share';
  const { store, saves, statuses, remotes } = await fixture([initial]);
  const result = store.addProjects(['c:/OLD', first, 'c:/work/repo', second, '//SERVER/Share/'].map(project));
  await tick();
  assert.deepEqual(saves.map(s => s.paths), [[initial, first, second]]);
  assert.deepEqual(paths(store.projects), [initial]);
  assert.deepEqual([statuses, remotes], [[], []]);
  saves[0].resolve();
  assert.deepEqual(await result, { added: 2, duplicates: 3 });
  assert.deepEqual(paths(store.projects), [initial, first, second]);
  assert.deepEqual([statuses, remotes], [[first, second], [first, second]]);
  assert.equal(await store.addProject(project('C:/Work/Repo')), false);
  assert.deepEqual(await store.addProjects([]), { added: 0, duplicates: 0 });
  assert.equal(saves.length, 1);
});

test('overlapping calls serialize and derive their keys from the last committed batch', async () => {
  const { store, saves } = await fixture();
  const a = store.addProject(project('D:/A'));
  const b = store.addProjects(['d:/a', 'D:/AB'].map(project));
  await tick();
  assert.equal(saves.length, 1);
  saves[0].resolve();
  assert.equal(await a, true);
  await tick();
  assert.deepEqual(saves.map(s => s.paths), [['D:/A'], ['D:/A', 'D:/AB']]);
  assert.deepEqual(paths(store.projects), ['D:/A']);
  saves[1].resolve();
  assert.deepEqual(await b, { added: 1, duplicates: 1 });
  assert.deepEqual(paths(store.projects), ['D:/A', 'D:/AB']);
});

test('failed batch leaves existing state intact; queued retry can add the same path', async () => {
  const { store, saves, statuses, remotes } = await fixture(['old']);
  const before = store.projects;
  const batch = store.addProjects(['A', 'B'].map(project));
  const retry = store.addProject(project('a'));
  await tick();
  saves[0].reject(Error('disk full'));
  await assert.rejects(batch, /disk full/);
  await tick();
  assert.equal(store.projects, before);
  assert.deepEqual(paths(store.projects), ['old']);
  assert.deepEqual([statuses, remotes], [[], []]);
  assert.deepEqual(saves.map(s => s.paths), [['old', 'A', 'B'], ['old', 'a']]);
  saves[1].resolve();
  assert.equal(await retry, true);
  assert.deepEqual(paths(store.projects), ['old', 'a']);
});
