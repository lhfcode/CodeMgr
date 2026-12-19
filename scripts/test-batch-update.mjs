// node --test scripts/test-batch-update.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';
import * as Vue from 'vue';
import { compileScript, parse } from 'vue/compiler-sfc';

// Mount the real SFC (including its template and named v-model) without a
// browser, Tauri, or a checkout. UI stubs forward slots, props and events.
const filename = 'BatchUpdateDialog.vue';
const source = readFileSync(new URL('../src/components/' + filename, import.meta.url), 'utf8');
const { descriptor } = parse(source, { filename });
const { content } = compileScript(descriptor, { id: 'batch', inlineTemplate: true });
const { outputText } = ts.transpileModule(content, { compilerOptions: {
  module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022,
}});
const node = (type, text = '') => ({ type, text, children: [], props: {} });
function remove(el) {
  if (el.parent) el.parent.children.splice(el.parent.children.indexOf(el), 1);
  el.parent = null;
}
const renderer = Vue.createRenderer({
  createElement: nodeType => node(nodeType), createText: t => node('text', t), createComment: () => node('comment'),
  patchProp: (el, key, _, value) => { el.props[key] = value; },
  setText: (el, t) => { el.text = t; }, setElementText: (el, t) => { el.text = t; el.children = []; },
  parentNode: el => el.parent, nextSibling: el => el.parent?.children[el.parent.children.indexOf(el) + 1],
  remove, insert(el, parent, before) {
    remove(el);
    parent.children.splice(before ? parent.children.indexOf(before) : parent.children.length, 0, el);
    el.parent = parent;
  },
});
const flush = () => new Promise(resolve => setImmediate(resolve));
function mount(t, paths, api) {
  const exports = {};
  const refreshed = [];
  new Function('exports', 'require', outputText)(exports, id => {
    if (id === 'vue') return Vue;
    if (id === '../api') return { api };
    if (id === '../stores/projects') return { useProjectStore: () => ({ refreshStatus: p => refreshed.push(p) }) };
    throw Error('Unexpected dependency: ' + id);
  });
  const visible = Vue.ref(false);
  const projects = paths.map(path => ({ path, name: path, vcs: 'git' }));
  const app = renderer.createApp({ setup: () => () => Vue.h(exports.default, {
    show: visible.value, 'onUpdate:show': v => { visible.value = v; }, projects,
  }) });
  for (const type of source.matchAll(/<(n-[\w-]+)/g)) {
    const name = type[1];
    if (app.component(name)) continue;
    app.component(name, { inheritAttrs: false, setup: (_, { attrs, slots }) => () =>
      name === 'n-modal' && !attrs.show ? null : Vue.h(name, attrs, Object.values(slots).flatMap(slot => slot())),
    });
  }
  const root = node('root');
  app.mount(root);
  t.after(() => app.unmount());
  const flat = n => [n, ...n.children.flatMap(flat)];
  const text = n => flat(n).map(el => el.text).join('');
  const find = (type, label = '') => flat(root).find(n => n.type === type && text(n).includes(label));
  return { visible, refreshed, find, text: () => text(root) };
}
function deferred() {
  let resolve;
  const promise = new Promise(r => { resolve = r; });
  return { resolve, promise };
}

test('打开、区分预判结果、选择、执行与关闭；连击不重复执行或预判', async t => {
  const paths = ['unknown', 'clean', 'conflict', 'error'];
  const predicted = [], pulled = [];
  const gate = deferred();
  const ui = mount(t, paths, {
    predictPullConflicts: async path => {
      predicted.push(path);
      await gate.promise;
      if (path === 'error') throw Error('unavailable');
      return { unknown: null, clean: [], conflict: ['a', 'b'] }[path];
    },
    pull: async path => { pulled.push(path); return { ok: true, output: 'OK', has_conflict: false }; },
    appendAutoLog: async () => {},
  });
  assert.equal(ui.find('n-card'), undefined);
  ui.visible.value = true;
  await flush();
  assert.equal(ui.find('n-modal').props['close-on-esc'], false);
  assert.equal(ui.find('n-button', '执行更新'), undefined);
  gate.resolve();
  await flush();
  assert.match(ui.text(), /unknown无法预判clean预计无冲突conflict预计 2 个冲突文件error无法预判/);
  assert.deepEqual(predicted, paths);
  ui.find('n-checkbox', 'conflict').props['onUpdate:checked'](false);
  await flush();
  const run = ui.find('n-button', '执行更新（3）').props.onClick;
  run(); run();
  await flush();
  assert.deepEqual(pulled, ['unknown', 'clean', 'error']);
  assert.deepEqual(ui.refreshed, pulled);
  assert.match(ui.text(), /完成：成功 3，失败 0/);
  const retry = ui.find('n-button', '重新预判').props.onClick;
  retry(); retry();
  await flush();
  assert.deepEqual(predicted, [...paths, ...paths]);
  ui.find('n-button', '关闭').props.onClick();
  await flush();
  assert.equal(ui.visible.value, false);
  assert.equal(ui.find('n-card'), undefined);
});

test('更新成功但辅助记录保存失败，不误报仓库更新失败',async t=>{
  const messages=[];
  const old=globalThis.window;globalThis.window={$message:{warning:m=>messages.push(m)}};
  t.after(()=>{if(old===undefined)delete globalThis.window;else globalThis.window=old;});
  const ui=mount(t,['demo'],{
    predictPullConflicts:async()=>[],pull:async()=>({ok:true,has_conflict:false,output:'updated',record_warning:'disk full'}),
    appendAutoLog:async()=>{throw Error('log read-only');},
  });
  ui.visible.value=true;await flush();ui.find('n-button','执行更新').props.onClick();await flush();
  assert.match(ui.text(),/成功 1，失败 0/);assert.match(ui.text(),/更新时间未保存：disk full/);assert.match(messages[0],/更新日志未保存/);
});

test('外部关闭再打开：旧 IPC 结果不能覆盖新一轮', async t => {
  const first = deferred();
  let calls = 0;
  const ui = mount(t, ['repo'], { predictPullConflicts: () => ++calls === 1 ? first.promise : Promise.resolve(null) });
  ui.visible.value = true; await flush();
  ui.visible.value = false; await flush();
  ui.visible.value = true; await flush();
  first.resolve([]); await flush();
  assert.equal(calls, 2);
  assert.match(ui.text(), /repo无法预判/);
});
