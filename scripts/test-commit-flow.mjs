// node --test scripts/test-commit-flow.mjs — no Git, SVN, DOM, or filesystem fixtures.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import ts from 'typescript';
import * as vue from 'vue';
import { compileScript, parse } from 'vue/compiler-sfc';

const require = createRequire(import.meta.url);
const renderer = vue.createRenderer({
  insert() {}, remove() {}, patchProp() {}, createElement: () => ({}), createText: () => ({}),
  createComment: () => ({}), setText() {}, setElementText() {}, parentNode: () => null, nextSibling: () => null,
});
function mount(name, props, api, store) {
  const filename = name + '.vue';
  const source = readFileSync(new URL('../src/components/' + filename, import.meta.url), 'utf8');
  const { descriptor } = parse(source, { filename });
  const script = compileScript(descriptor, { id: name });
  const { outputText } = ts.transpileModule(script.content, { compilerOptions: {
    module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022,
  }});
  const exports = {};
  new Function('exports', 'require', outputText)(exports, id => {
    if (id.endsWith('/api')) return { api };
    if (id.endsWith('/projects')) return { useProjectStore: () => store };
    if (id.endsWith('.vue')) return {};
    return require(id);
  });
  const component = exports.default;
  component.render = () => null;
  const app = renderer.createApp({ render: () => vue.h(component, { ...props }) });
  const root = app.mount({});
  return { state: root.$.subTree.component.setupState, stop: () => app.unmount() };
}
const project = { path: '/A', vcs: 'git' }, other = { ...project, path: '/B' };
const oid = 'a'.repeat(40);
const success = { ok: true, output: 'done', has_conflict: false, commit_oid: oid };
function deferred() { let resolve; const promise = new Promise(r => { resolve = r; }); return { promise, resolve }; }
function fixture(t, overrides = {}) {
  const pushed = [], undone = [], refreshed = [], messages = [];
  globalThis.window = { $message: { error: s => messages.push(s), success: s => messages.push(s), warning: s => messages.push(s) } };
  t.after(() => { delete globalThis.window; });
  const api = { commit: async () => success, push: async (...args) => { pushed.push(args); return success; },
    undoLastCommit: async (...args) => undone.push(args), ...overrides };
  const store = vue.reactive({ statuses: { '/A': { changes: [{ path: 'x', status: 'modified' }] } }, refreshStatus: p => refreshed.push(p) });
  const repo = vue.reactive({ project });
  const parent = mount('tabs/ChangesTab', repo, api, store);
  const tab = parent.state;
  tab.checked = ['x'];
  const props = vue.reactive({ get project() { return repo.project; }, files: ['x'], untrackedFiles: [], show: true,
    get blocked() { return tab.commitBlocked; }, get onDone() { return tab.onCommitDone; } });
  const dialog = mount('CommitDialog', props, api, store);
  t.after(() => { if (!closed) dialog.stop(); parent.stop(); });
  let closed = false;
  dialog.state.message = 'msg';
  return { repo, tab, props, dialog: dialog.state, store, pushed, undone, refreshed, messages,
    close: () => { dialog.stop(); closed = true; } };
}
test('unsent commit can only undo its exact OID once', async t => {
  const f = fixture(t); f.dialog.doPush = false;
  await f.dialog.run(); assert.ok(f.tab.undoBanner);
  await f.tab.undoCommit(); await f.tab.undoCommit();
  assert.deepEqual(f.undone, [['/A', 'git', oid]]);
});
for (const [label, result] of [['returned failure', { ...success, ok: false }], ['rejected commit', null]]) {
  test(label + ' never pushes or offers undo', async t => {
    const f = fixture(t, { commit: async () => { if (!result) throw Error('failed'); return result; } });
    await f.dialog.run(); assert.deepEqual(f.pushed, []); assert.ok(!f.tab.undoBanner);
  });
}
for (const mode of ['pushed', 'failed', 'unknown']) test(mode + ' push never offers undo', async t => {
  const f = fixture(t, { push: async () => { if (mode === 'unknown') throw Error('timeout'); return { ok: mode === 'pushed', output: mode }; } });
  await f.dialog.run(); assert.ok(!f.tab.undoBanner); assert.deepEqual(f.refreshed, ['/A']);
  if (mode !== 'pushed') assert.match(f.messages.join(), /已提交|提交成功/);
});
test('missing identity cannot offer undo', async t => {
  const f = fixture(t, { commit: async () => ({ ...success, commit_oid: null }) });
  f.dialog.doPush = false; await f.dialog.run(); assert.ok(!f.tab.undoBanner);
});
for (const unmount of [false, true]) test('switch during commit, unmount=' + unmount, async t => {
  const write = deferred(); const f = fixture(t, { commit: () => write.promise });
  const pending = f.dialog.run(); if (unmount) f.close();
  f.repo.project = other; await vue.nextTick(); write.resolve(success); await pending;
  assert.deepEqual(f.pushed, []); assert.deepEqual(f.refreshed, ['/A']); assert.ok(!f.tab.undoBanner);
  await f.tab.undoCommit(); assert.deepEqual(f.undone, []);
});
test('submission snapshots file selection and requested push', async t => {
  const write = deferred(), calls = [];
  const f = fixture(t, { commit: (...args) => { calls.push(args); return write.promise; } });
  f.dialog.doPush = false;
  const pending = f.dialog.run(); f.props.files.splice(0, 1, 'y'); f.tab.checked = ['x', 'y']; f.dialog.doPush = true;
  write.resolve(success); await pending;
  assert.deepEqual(calls, [['/A', 'git', 'msg', ['x']]]); assert.deepEqual(f.pushed, []); assert.deepEqual(f.tab.checked, ['y']);
});
test('undo completion after a project switch refreshes only its original repository', async t => {
  const undo = deferred(); const calls = [];
  const f = fixture(t, { undoLastCommit: (...args) => { calls.push(args); return undo.promise; } });
  f.dialog.doPush = false; await f.dialog.run(); const pending = f.tab.undoCommit();
  f.repo.project = other; await vue.nextTick(); undo.resolve(); await pending;
  assert.deepEqual(calls, [['/A', 'git', oid]]); assert.deepEqual(f.refreshed, ['/A', '/A']);
  assert.ok(!f.tab.undoBanner); assert.doesNotMatch(f.messages.join(), /已撤销/);
});
test('changing project invalidates undo and dismisses dialog', async t => {
  const f = fixture(t); f.dialog.doPush = false; await f.dialog.run(); f.tab.commitShow = true;
  f.repo.project = other; await vue.nextTick(); assert.ok(!f.tab.undoBanner); assert.equal(f.tab.commitShow, false);
  await f.tab.undoCommit(); assert.deepEqual(f.undone, []);
});
test('conflict exclusions apply both to select-all and submission', async t => {
  const commits = []; const f = fixture(t, { commit: async (...a) => { commits.push(a); return success; } });
  f.store.statuses['/A'].changes.push({ path: 'y', status: 'conflict' }, { path: 'z', status: 'modified', conflict: true });
  f.tab.checkAllTracked(true); assert.deepEqual(f.tab.checked, ['x']);
  await vue.nextTick(); await f.dialog.run(); assert.deepEqual(commits, []);
});
test('late diff cannot overwrite selection in a different file or project', async t => {
  const a = deferred(); const f = fixture(t, { getDiff: async (_, __, file) => file === 'x' ? a.promise : { file } });
  const pending = f.tab.clickFile({ path: 'x' }); await f.tab.clickFile({ path: 'y' });
  a.resolve({ file: 'x' }); await pending; assert.equal(f.tab.diff.file, 'y');
  f.repo.project = other; await vue.nextTick(); assert.equal(f.tab.diff, null);
});
