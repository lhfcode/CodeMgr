// Run with: node --test scripts/test-conflict-view.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import ts from 'typescript';
import * as vue from 'vue';
import { compileScript, parse } from 'vue/compiler-sfc';

// Run the actual compiled setup scripts with Vue refs/watchers; mock only IPC and store.
const require = createRequire(import.meta.url);
function compile(name, api, store, inlineTemplate = false) {
  const filename = name + '.vue';
  const source = readFileSync(new URL('../src/components/' + filename, import.meta.url), 'utf8');
  const { descriptor } = parse(source, { filename });
  const script = compileScript(descriptor, { id: name, inlineTemplate });
  const { outputText } = ts.transpileModule(script.content, { compilerOptions: {
    module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022,
  }});
  const exports = {};
  new Function('exports', 'require', outputText)(exports, id => {
    if (id.endsWith('/api')) return { api };
    if (id.endsWith('/projects')) return { useProjectStore: () => store };
    if (inlineTemplate && id.endsWith('/SideBySideCompare.vue')) return compile('SideBySideCompare', api, store, true);
    if (id.endsWith('.vue')) return {};
    return require(id);
  });
  return exports.default;
}
function setup(name, props, api, store, emit = () => {}) {
  const component = compile(name, api, store);
  const scope = vue.effectScope();
  const state = scope.run(() => component.setup(props, { emit, expose() {} }));
  return { state, stop: () => scope.stop() };
}
function deferred() {
  let resolve, reject;
  const promise = new Promise((a, b) => { resolve = a; reject = b; });
  return { resolve, reject, promise };
}
const project = { path: '/p', vcs: 'git' };
const flush = () => new Promise(resolve => setImmediate(resolve));
function conflict(path) {
  return { path, snapshot: path + '\r\n', blocks: [{ start_line: 1, end_line: 5, ours: ['1'], theirs: ['2'] }], compare: { local: [], remote: [], rows: [] } };
}

test('单文件回退不覆盖用户的双栏偏好；显式切换才持久化',async t=>{
  const old=Object.getOwnPropertyDescriptor(globalThis,'localStorage');const writes=[];
  Object.defineProperty(globalThis,'localStorage',{configurable:true,value:{getItem:()=> 'compare',setItem:(_,v)=>writes.push(v)}});
  t.after(()=>{if(old)Object.defineProperty(globalThis,'localStorage',old);else delete globalThis.localStorage;});
  const props=vue.reactive({project,file:'A'});
  const viewer=setup('ConflictViewer',props,{getConflict:async(_,file)=>{
    const data=conflict(file);if(file==='B')data.compare.rows.push({local:1,remote:1,block:1});return data;
  }});t.after(viewer.stop); await flush();assert.deepEqual(writes,[]); assert.equal(viewer.state.viewMode.value,'blocks');
  props.file='B';await flush();assert.equal(viewer.state.viewMode.value,'compare');
  viewer.state.viewMode.value='blocks';await flush();assert.deepEqual(writes,['blocks']);
  props.file='A';await flush();props.file='B';await flush();assert.equal(viewer.state.viewMode.value,'blocks');assert.deepEqual(writes,['blocks']);
});

test('late load of A must not replace B', async t => {
  const props = vue.reactive({ project, file: 'A' });
  const a = deferred();
  const { state, stop } = setup('ConflictViewer', props, { getConflict: (_, f) => f === 'A' ? a.promise : Promise.resolve(conflict(f)) });
  t.after(stop);
  props.file = 'B';
  await flush();
  a.resolve(conflict('A'));
  await flush();
  assert.equal(state.conflict.value.path, 'B');
});

test('writing A while selecting B only marks and refreshes A', async t => {
  const a = deferred(), calls = [], refreshed = [];
  const api = {
    getConflict: async (_, f) => conflict(f),
    resolveAndMark: (...args) => { calls.push(args); return a.promise; },
  };
  const store = { statuses: {}, refreshStatus: path => refreshed.push(path) };
  const parent = setup('tabs/ConflictTab', vue.reactive({ project }), api, store);
  t.after(parent.stop);
  const tab = parent.state;
  tab.selectedFile.value = 'A';
  const notify = (...args) => (tab.onResolvedRefresh ?? tab.onResolved)(...args);
  const props = vue.reactive({ project, file: 'A', onResolved: notify });
  const viewer = setup('ConflictViewer', props, api, store, (_, ...args) => notify(...args));
  t.after(viewer.stop);
  await flush();
  viewer.state.setAll('ours');
  const writing = viewer.state.resolveAndMark();
  props.file = tab.selectedFile.value = 'B';
  await flush();
  a.resolve({ status: 'resolved' });
  await writing;
  assert.deepEqual(calls, [['/p', 'git', 'A', [{ start_line: 1, choice: 'ours' }], 'A\r\n']]);
  assert.deepEqual(tab.resolvedFiles.value, ['A']);
  assert.deepEqual(refreshed, ['/p']);
  assert.equal(viewer.state.message.value, null);
});

test('completed write after unmount updates its original project only', async t => {
  const write = deferred(), refreshed = [];
  const api = { getConflict: async (_, f) => conflict(f), resolveAndMark: () => write.promise };
  const props = vue.reactive({ project });
  const parent = setup('tabs/ConflictTab', props, api, { statuses: {}, refreshStatus: p => refreshed.push(p) });
  t.after(parent.stop);
  const viewer = setup('ConflictViewer', { project, file: 'A', onResolved: parent.state.onResolved }, api);
  await flush();
  viewer.state.setAll('ours');
  const done = viewer.state.resolveAndMark();
  viewer.stop();
  props.project = { ...project, path: '/other' };
  await flush();
  write.resolve({ status: 'resolved' });
  await done;
  assert.deepEqual(refreshed, ['/p']);
  assert.deepEqual(parent.state.resolvedFiles.value, []);
  props.project = project;
  assert.deepEqual(parent.state.resolvedFiles.value, ['A']);
});

test('stale write or incomplete read clears blocks and offers refresh', async t => {
  let data = conflict('A');
  const api = { getConflict: async () => data, resolveAndMark: async () => { throw new Error('快照已过期'); } };
  const viewer = setup('ConflictViewer', { project, file: 'A', onResolved: assert.fail }, api);
  t.after(viewer.stop);
  await flush();
  viewer.state.setAll('ours');
  await viewer.state.resolveAndMark();
  assert.equal(viewer.state.pendingMark.value, null);
  assert.equal(viewer.state.conflict.value, null);
  assert.match(viewer.state.message.value.text, /快照已过期.*刷新/);
  data = { ...data, snapshot: undefined };
  await viewer.state.load();
  assert.equal(viewer.state.conflict.value, null);
  assert.match(viewer.state.message.value.text, /不完整.*刷新/);
});

test('partial auto-resolution reloads selected file without recording success', async t => {
  const row = { path: 'A', conflict_kind: 'text', conflict: true };
  let data = conflict('A');
  const api = { getConflict: async () => data, autoResolveConflicts: async () => {
    data = { ...data, snapshot: 'changed', blocks: [{ ...data.blocks[0], start_line: 7 }] };
    return [{ file: 'A', resolved_blocks: 1, skipped: true }];
  }};
  const store = { statuses: { '/p': { changes: [row] } }, refreshStatus() {} };
  const parent = setup('tabs/ConflictTab', { project }, api, store);
  parent.state.selectedFile.value = 'A';
  const props = { project, file: 'A', get revision() { return parent.state.viewRevision.value; } };
  const viewer = setup('ConflictViewer', props, api);
  t.after(() => { viewer.stop(); parent.stop(); });
  await flush();
  viewer.state.setAll('theirs');
  globalThis.window = {};
  try { await parent.state.autoResolveAll(); } finally { delete globalThis.window; }
  await flush();
  assert.deepEqual(parent.state.resolvedFiles.value, []);
  assert.equal(viewer.state.conflict.value.snapshot, 'changed');
  assert.deepEqual(viewer.state.choices, {});
});

// Mount the compiled SFC templates. Use a tiny in-memory host, forwarding widget
// events and attributes rather than bringing a browser into the node:test suite.
function mountViewer(props, api) {
  const node = (tag, text = '') => ({ tag, text, props: {}, children: [], parent: null });
  function remove(n) {
    if (n.parent) n.parent.children.splice(n.parent.children.indexOf(n), 1);
    n.parent = null;
  }
  const renderer = vue.createRenderer({
    createElement: node, createText: text => node('#text', text), createComment: () => node('#comment'),
    setText: (n, text) => n.text = text, setElementText: (n, text) => { n.text = text; n.children = []; },
    parentNode: n => n.parent, nextSibling: n => n.parent?.children[n.parent.children.indexOf(n) + 1],
    patchProp: (n, key, _, value) => n.props[key] = value,
    remove, insert(n, parent, anchor) {
      remove(n);
      parent.children.splice(anchor ? parent.children.indexOf(anchor) : parent.children.length, 0, n);
      n.parent = parent;
    },
  });
  const app = renderer.createApp(compile('ConflictViewer', api, null, true), props);
  for (const tag of ['n-spin','n-button','n-radio-group','n-radio-button','n-alert','n-empty','n-space']) {
    app.component(tag, { setup: (_, { slots }) => () => vue.h(tag, null, slots.default?.()) });
  }
  const root = node('root');
  app.mount(root);
  const flat = n => [n, ...n.children.flatMap(flat)];
  const text = n => n.text + n.children.map(text).join('');
  return {
    all: () => flat(root), text: () => text(root), stop: () => app.unmount(),
    button: label => flat(root).find(n => n.tag === 'n-button' && text(n).includes(label)),
  };
}

function twoBlocks() {
  const a = conflict('A');
  return { ...a, blocks: [...a.blocks, { ...a.blocks[0], start_line: 9, end_line: 13 }],
    compare: { local: ['a','b'], remote: ['c','d'], rows: [1,9].map((block, i) => ({ block, local: i+1, remote: i+1 })) } };
}

test('rendered comparison stays neutral until chosen; write requires all blocks across both views', async t => {
  const data = twoBlocks(), calls = [];
  const ui = mountViewer({ project, file: 'A', onResolved() {} }, {
    getConflict: async () => data, resolveAndMark: async (...args) => { calls.push(args); return { status: 'resolved' }; },
  });
  t.after(ui.stop);
  await flush();
  const groups = () => ui.all().filter(n => n.tag === 'n-radio-group');
  const styled = () => ui.all().filter(n => /kept|dropped/.test(n.props.class ?? ''));
  const write = () => ui.button('写入并标记已解决');
  assert.ok(ui.text().includes('已选择 0 / 2'));
  assert.deepEqual(groups().map(n => n.props.value), ['compare', null, null]);
  assert.equal(styled().length, 0);
  assert.equal(write().props.disabled, true);
  await write().props.onClick();
  groups()[1].props['onUpdate:value']('both');
  await flush();
  assert.equal(styled().length, 2);
  assert.ok(ui.text().includes('已选择 1 / 2'));
  assert.equal(write().props.disabled, true);
  await write().props.onClick();
  assert.deepEqual(calls, []);
  groups()[0].props['onUpdate:value']('blocks');
  await flush();
  assert.deepEqual(groups().map(n => n.props.value), ['blocks', 'both', null]);
  for (const [label, choice] of [['全部保留本地', 'ours'], ['全部保留传入', 'theirs']]) {
    ui.button(label).props.onClick();
    await flush();
    assert.ok(ui.text().includes('已选择 2 / 2'));
    assert.deepEqual(groups().map(n => n.props.value), ['blocks', choice, choice]);
    assert.equal(write().props.disabled, false);
  }
  await write().props.onClick();
  assert.deepEqual(calls, [['/p', 'git', 'A', [{ start_line: 1, choice: 'theirs' }, { start_line: 9, choice: 'theirs' }], data.snapshot]]);
});

test('mark failure offers only mark retry, never repeats write, and notifies only after success', async t => {
  const writes = [], retries = [], resolved = [];
  const pending = { status: 'mark_pending', token: 'receipt-A', message: 'index.lock' };
  const ui = mountViewer({ project, file: 'A', onResolved: (...args) => resolved.push(args) }, {
    getConflict: async () => conflict('A'),
    resolveAndMark: async (...args) => { writes.push(args); return pending; },
    retryMarkResolved: async (...args) => { retries.push(args); return retries.length === 1 ? pending : { status: 'resolved' }; },
  });
  t.after(ui.stop);
  await flush();
  ui.button('全部保留本地').props.onClick();
  await flush();
  await ui.button('写入并标记已解决').props.onClick();
  for (let i = 0; i < 2; i++) {
    await flush();
    assert.deepEqual(resolved, []);
    assert.match(ui.text(), /文件内容已写入/);
    assert.match(ui.text(), /index.lock/);
    assert.equal(ui.button('写入并标记已解决'), undefined);
    await ui.button('仅重试标记').props.onClick();
  }
  assert.deepEqual(resolved, [['/p', 'A']]);
  assert.deepEqual(retries, Array(2).fill(['/p', 'git', 'A', 'receipt-A']));
  assert.equal(writes.length, 1);
});

test('written but stale cannot retry, rewrite, or report resolved', async t => {
  const ui = mountViewer({ project, file: 'A', onResolved: assert.fail }, {
    getConflict: async () => conflict('A'),
    resolveAndMark: async () => ({ status: 'written_stale', message: '外部编辑' }),
  });
  t.after(ui.stop);
  await flush();
  ui.button('全部保留传入').props.onClick();
  await flush();
  await ui.button('写入并标记已解决').props.onClick();
  await flush();
  assert.match(ui.text(), /已写入.*外部编辑.*刷新/);
  assert.equal(ui.button('仅重试标记'), undefined);
  assert.equal(ui.button('写入并标记已解决'), undefined);
});

test('pending receipt lookup and delayed retry cannot attach to a new file or project', async t => {
  const lookup = deferred(), retry = deferred(), notified = [], queries = [], calls = [];
  const props = vue.reactive({ project, file: 'A', onResolved: (...args) => notified.push(args) });
  const { state, stop } = setup('ConflictViewer', props, {
    getConflict: async (_, file) => file === 'A' ? { ...conflict(file), blocks: [] } : conflict(file),
    getPendingMark: (...args) => { queries.push(args); return queries.length === 1 ? lookup.promise : 'receipt'; },
    retryMarkResolved: (...args) => { calls.push(args); return retry.promise; },
  });
  t.after(stop);
  await flush();
  props.file = 'B';
  lookup.resolve('obsolete');
  await flush();
  assert.equal(state.pendingMark.value, null);
  await state.retryMark();
  assert.deepEqual(calls, []);
  props.file = 'A';
  await flush();
  assert.equal(state.pendingMark.value, 'receipt');
  const done = state.retryMark();
  await state.retryMark(); // double-click
  props.project = { ...project, path: '/other', vcs: 'svn' };
  props.file = 'B';
  await flush();
  retry.resolve({ status: 'mark_pending', token: 'obsolete', message: 'old failure' });
  await done;
  assert.deepEqual(queries, Array(2).fill(['/p','git','A']));
  assert.deepEqual(calls, [['/p','git','A','receipt']]);
  assert.deepEqual(notified, []);
  assert.equal(state.pendingMark.value, null);
  assert.equal(state.message.value, null);
  assert.equal(state.conflict.value.path, 'B');
});
