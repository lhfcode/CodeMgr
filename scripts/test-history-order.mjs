// Run with: node --test scripts/test-history-order.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';
import * as vue from 'vue';
import { compileScript, compileTemplate, parse } from 'vue/compiler-sfc';

const filename = 'HistoryTab.vue';
const source = readFileSync(new URL('../src/components/tabs/' + filename, import.meta.url), 'utf8');
const { descriptor } = parse(source, { filename });
const script = compileScript(descriptor, { id: 'history' });
const template = compileTemplate({
  source: descriptor.template.content, filename, id: 'history',
  compilerOptions: { bindingMetadata: script.bindings },
});
assert.deepEqual(template.errors, []);
function compile(code) {
  const { outputText } = ts.transpileModule(code, { compilerOptions: {
    module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022,
  }});
  return new Function('exports', 'require', outputText);
}
const setupModule = compile(script.content), renderModule = compile(template.code);

// Vue mounts/unmounts the real SFC, including its select event binding, without a browser.
const node = tag => ({ tag, children: [], props: {} });
function remove(n) {
  if (n.parent) n.parent.children.splice(n.parent.children.indexOf(n), 1);
  n.parent = null;
}
const renderer = vue.createRenderer({
  createElement: node, createText: node, createComment: node,
  setText: (n, text) => { n.text = text; }, setElementText: (n, text) => { n.text = text; },
  patchProp: (n, key, _prev, value) => { n.props[key] = value; },
  insert(n, parent, anchor) {
    remove(n);
    parent.children.splice(anchor ? parent.children.indexOf(anchor) : parent.children.length, 0, n);
    n.parent = parent;
  },
  remove, parentNode: n => n.parent, nextSibling: n => n.parent?.children[n.parent.children.indexOf(n) + 1],
});
function find(n, tag) {
  if (n.tag === tag) return n;
  for (const child of n.children) { const match = find(child, tag); if (match) return match; }
}
function mount(t) {
  const calls = [];
  const api = { getLog: (...args) => new Promise((resolve, reject) => { calls.push({ args, resolve, reject }); }) };
  const exports = {};
  const load = id => { if (id === '../../api') return { api }; assert.equal(id, 'vue'); return vue; };
  setupModule(exports, load);
  renderModule(exports, load);
  const History = Object.assign(exports.default, { render: exports.render });
  const project = vue.ref({ path: '/A', vcs: 'git' });
  const root = node('root');
  const app = renderer.createApp({ render: () => vue.h(History, { project: project.value }) });
  for (const name of ['n-space', 'n-select', 'n-alert', 'n-spin', 'n-empty', 'n-tag']) {
    app.component(name, (_props, { attrs, slots }) => vue.h(name, attrs, slots.default?.()));
  }
  const vm = app.mount(root);
  const state = vm.$.subTree.component.setupState;
  t.after(() => { if (root.children.length) app.unmount(); });
  return { calls, project, state, app, setLimit: n => {
    const handler = find(root, 'n-select').props['onUpdate:value'];
    for (const update of [handler].flat()) update(n);
  } };
}
const log = message => [{ hash: message, author: 'me', date: 'today', message }];
const flush = () => new Promise(resolve => setImmediate(resolve));
function expectState(state, entries, error, loading) {
  assert.deepEqual([state.entries, state.error, state.loading], [entries, error, loading]);
}

test('old project success cannot stop loading or replace a newer same-path query', async t => {
  const { calls, project, state } = mount(t);
  project.value = { path: '/B', vcs: 'git' };
  await vue.nextTick();
  project.value = { path: '/A', vcs: 'git' };
  await vue.nextTick();
  assert.deepEqual(calls.map(c => c.args), [['/A','git',50], ['/B','git',50], ['/A','git',50]]);
  calls[1].resolve(log('B'));
  await flush();
  expectState(state, [], null, true);
  calls[2].resolve(log('new A'));
  await flush();
  calls[0].resolve(log('old A'));
  await flush();
  expectState(state, log('new A'), null, false);
});

test('select and VCS changes reset the view; obsolete errors cannot clear newer results', async t => {
  const { calls, project, state, setLimit } = mount(t);
  calls[0].resolve(log('old'));
  await flush();
  setLimit(20);
  await vue.nextTick();
  expectState(state, [], null, true);
  setLimit(100);
  await vue.nextTick();
  project.value = { path: '/A', vcs: 'svn' };
  await vue.nextTick();
  assert.deepEqual(calls.map(c => c.args), [['/A','git',50], ['/A','git',20], ['/A','git',100], ['/A','svn',100]]);
  calls[1].reject('obsolete limit');
  await flush();
  expectState(state, [], null, true);
  calls[3].resolve(log('svn'));
  await flush();
  calls[2].reject('obsolete git');
  await flush();
  expectState(state, log('svn'), null, false);
  setLimit(50);
  await vue.nextTick();
  calls[4].reject('current error');
  await flush();
  expectState(state, [], 'current error', false);
  setLimit(20);
  await vue.nextTick();
  expectState(state, [], null, true);
});

for (const method of ['resolve', 'reject']) {
  test('unmounted request cannot change state: ' + method, async t => {
    const { calls, state, app } = mount(t);
    app.unmount();
    const snapshot = [state.entries, state.error, state.loading];
    calls[0][method](method === 'resolve' ? log('late') : 'late error');
    await flush();
    expectState(state, ...snapshot);
  });
}
