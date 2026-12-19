// Run with: node --test scripts/test-scan-dialog.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';
import * as vue from 'vue';
import { compileScript, parse } from 'vue/compiler-sfc';

const filename = 'ScanDialog.vue';
const source = readFileSync(new URL('../src/components/' + filename, import.meta.url), 'utf8');
const script = compileScript(parse(source, { filename }).descriptor, { id: 'scan' });
function load(code, imports) {
  const { outputText } = ts.transpileModule(code, { compilerOptions: {
    module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022,
  } });
  const exports = {};
  new Function('exports', 'require', outputText)(exports, id => {
    assert.ok(id in imports, 'unexpected import: ' + id);
    return imports[id];
  });
  return exports;
}
const { projectPathKey } = load(readFileSync(new URL('../src/stores/projects.ts', import.meta.url), 'utf8'), {
  vue, pinia: { defineStore: () => {} }, '../api': {},
});
function deferredCalls() {
  const calls = [];
  return Object.assign((...args) => new Promise((resolve, reject) => calls.push({ args, resolve, reject })), { calls });
}
function mount(t) {
  const api = { scanRepositories: deferredCalls(), detectVcs: deferredCalls() };
  const store = { projects: vue.reactive([]), addProjects: deferredCalls(), addProject: deferredCalls() };
  const messages = [];
  const original = globalThis.window;
  globalThis.window = { $message: Object.fromEntries(['error', 'info', 'success', 'warning'].map(
    kind => [kind, message => messages.push([kind, message])])) };
  const component = load(script.content, {
    vue, '../api': { api }, '../stores/projects': { projectPathKey, useProjectStore: () => store },
    '../stores/settings': { useSettingsStore: () => ({ settings: { scan_depth: 2 } }) },
  }).default;
  // Mount the real setup/watch/defineModel against a controlled parent and async IPC.
  component.render = () => null;
  const show = vue.ref(true);
  const app = vue.createRenderer({
    createComment: () => ({}), insert: (n, parent) => { n.parent = parent; }, remove() {},
    parentNode: n => n.parent, nextSibling: () => null,
  }).createApp({
    render: () => vue.h(component, { show: show.value, 'onUpdate:show': value => { show.value = value; } }),
  });
  const state = app.mount({}).$.subTree.component.setupState;
  t.after(() => { app.unmount(); if (original === undefined) delete globalThis.window; else globalThis.window = original; });
  async function toggle(value) { show.value = value; await vue.nextTick(); }
  async function scan(...paths) {
    const pending = state.doScan();
    api.scanRepositories.calls.at(-1).resolve(paths.map(hit));
    await pending;
  }
  return { api, store, state, messages, show, toggle, scan };
}
const hit = path => ({ path, name: path.split('/').pop(), vcs: 'git' });

test('distinguish an empty directory from all registered; reopen resets form defaults', async t => {
  const { state, store, scan, toggle } = mount(t);
  await scan(); assert.equal(state.emptyScanMessage, '未发现 Git 或 SVN 仓库');
  store.projects.push(hit('/already')); await scan('/already');
  assert.deepEqual(state.hits, []); assert.match(state.emptyScanMessage, /均已登记/);
  state.manualPath = '/draft'; state.tab = 'manual'; state.group = 'previous';
  state.root = '/custom'; state.depth = 4;
  await toggle(false); await toggle(true);
  assert.deepEqual([state.tab, state.manualPath, state.group, state.emptyScanMessage], ['scan', '', null, '']);
  assert.deepEqual([state.root, state.depth], ['/custom', 4]);
});

test('external registration prunes rows and checks without restoring unchecked items', async t => {
  const { store, scan, state } = mount(t);
  await scan('D:/One', 'D:/Two', 'D:/Three'); state.checkedPaths = ['D:/One', 'D:/Three'];
  store.projects.push(hit('d:/ONE/'));
  assert.deepEqual(state.hits.map(h => h.path), ['D:/Two', 'D:/Three']);
  assert.deepEqual(state.checkedPaths, ['D:/Three']);
  store.projects.push(hit('d:/two'), hit('d:/three'));
  assert.deepEqual([state.hits, state.checkedPaths], [[], []]); assert.match(state.emptyScanMessage, /均已登记/);
  await state.addChecked(); assert.equal(store.addProjects.calls.length, 0);
});

for (const outcome of ['resolve', 'reject']) {
  test('close/reopen isolates old scan ' + outcome, async t => {
    const { api, state, messages, toggle, scan } = mount(t);
    await scan('/previous');
    assert.deepEqual(state.checkedPaths, ['/previous']);
    await toggle(false);
    assert.deepEqual([state.scanned, state.hits, state.checkedPaths], [false, [], []]);
    await toggle(true);
    const old = state.doScan();
    await toggle(false); await toggle(true);
    const current = state.doScan();
    api.scanRepositories.calls[1][outcome](outcome === 'resolve' ? [hit('/late')] : Error('obsolete'));
    await old;
    assert.deepEqual([state.scanned, state.scanning, state.hits, state.checkedPaths, messages], [false, true, [], [], []]);
    api.scanRepositories.calls[2].resolve([hit('/fresh')]); await current;
    assert.deepEqual(state.checkedPaths, ['/fresh']);
  });
}

test('normalized scan, selected-only single bulk write, and authoritative add/duplicate counts', async t => {
  const { store, state, messages, show, scan } = mount(t);
  store.projects.push(hit('D:/Existing'));
  await scan('d:\\EXISTING/', 'D:/First', 'd:/FIRST/', 'D:/Second', 'D:/Other');
  assert.deepEqual(state.checkedPaths, ['D:/First', 'D:/Second', 'D:/Other']);
  state.checkedPaths = ['D:/First', 'D:/Second']; state.group = 'team';
  const pending = state.addChecked(); await state.addChecked();
  assert.equal(store.addProjects.calls.length, 1);
  const [candidates] = store.addProjects.calls[0].args;
  assert.deepEqual(candidates.map(p => [p.path, p.group]), [['D:/First', 'team'], ['D:/Second', 'team']]);
  assert.equal(store.addProject.calls.length, 0);
  store.addProjects.calls[0].resolve({ added: 1, duplicates: 1 }); await pending;
  assert.deepEqual(messages, [['success', '已添加 1 个项目，跳过重复 1 个']]);
  assert.equal(show.value, false);
});

test('failed write keeps selection for retry; all duplicates do not claim new projects', async t => {
  const { store, state, messages, show, scan } = mount(t);
  await scan('/a');
  const first = state.addChecked(); store.addProjects.calls[0].reject(Error('disk full')); await first;
  assert.equal(messages[0][0], 'error'); assert.match(messages[0][1], /未新增.*disk full/);
  assert.deepEqual(state.checkedPaths, ['/a']); assert.equal(show.value, true);
  const retry = state.addChecked(); store.addProjects.calls[1].resolve({ added: 0, duplicates: 1 }); await retry;
  assert.deepEqual(messages[1], ['info', '已添加 0 个项目，跳过重复 1 个']);
  assert.deepEqual(state.checkedPaths, []); assert.equal(show.value, true);
});

test('reopen cannot resubmit outstanding write or be closed by its result', async t => {
  const { store, api, state, messages, show, toggle, scan } = mount(t);
  await scan('/a'); const pending = state.addChecked();
  await toggle(false); await toggle(true);
  state.manualPath = '/a'; await state.addManual(); assert.equal(api.detectVcs.calls.length, 0);
  store.addProjects.calls[0].resolve({ added: 1, duplicates: 0 }); await pending;
  assert.equal(show.value, true); assert.deepEqual(messages, []);
  assert.equal(state.submitting, false); assert.deepEqual(state.checkedPaths, []);
});

test('obsolete manual detection is ignored; new manual add uses detected root once', async t => {
  const { store, api, state, messages, toggle, show } = mount(t);
  state.manualPath = '/old'; const old = state.addManual();
  await toggle(false); await toggle(true);
  state.manualPath = ' D:/repo/src '; const current = state.addManual(); await state.addManual();
  api.detectVcs.calls[0].resolve({ root: '/old', vcs: 'git' }); await old;
  assert.equal(store.addProject.calls.length, 0); assert.equal(state.submitting, true);
  assert.deepEqual(api.detectVcs.calls.map(c => c.args), [['/old'], ['D:/repo/src']]);
  api.detectVcs.calls[1].resolve({ root: 'D:\\repo', vcs: 'svn' }); await Promise.resolve();
  assert.deepEqual(store.addProject.calls[0].args[0], {
    name: 'repo', path: 'D:\\repo', vcs: 'svn', group: '', alias: '', color: '', auto_update: false,
  });
  store.addProject.calls[0].resolve(true); await current;
  assert.equal(show.value, false); assert.deepEqual(messages, [['success', '已添加 repo']]);
});
