// Run with: node --test scripts/test-large-conflict.mjs
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import ts from 'typescript';
import { compileScript, parse } from 'vue/compiler-sfc';
import { createRenderer, h, nextTick, shallowReactive } from 'vue';

const filename = 'SideBySideCompare.vue';
const source = readFileSync(new URL('../src/components/' + filename, import.meta.url), 'utf8');
const { descriptor } = parse(source, { filename });
const script = compileScript(descriptor, { id: filename, inlineTemplate: true });
const { outputText } = ts.transpileModule(script.content, { compilerOptions: {
  module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022,
}});
const exports = {};
new Function('exports', 'require', outputText)(exports, createRequire(import.meta.url));
const Compare = exports.default;

// Mount the real template and drive its events, counting mounted host nodes (not VNodes).
function mount(t, data) {
  const props = shallowReactive({ ...data, choices: {}, onChoose: (key, value) => {
    props.choices = { ...props.choices, [key]: value };
  }});
  const flat = n => [n, ...n.children.flatMap(flat)];
  const scrolls = [];
  const node = (tag, text = '') => ({ tag, text, children: [], attrs: {}, events: {}, parent: null,
    getRootNode() { return document; },
    addEventListener(key, f) { this.events[key] = f; },
    querySelector(sel) { return flat(this).find(n => sel === '[data-row="' + n.attrs['data-row'] + '"]'); },
    scrollIntoView() { scrolls.push(this); },
  });
  const remove = n => {
    if (n.parent) n.parent.children.splice(n.parent.children.indexOf(n), 1);
    n.parent = null;
  };
  const renderer = createRenderer({
    createElement: node, createText: s => node('#text', s), createComment: () => node('#comment'),
    setText: (n, text) => n.text = text, setElementText: (n, text) => { n.text = text; n.children = []; },
    patchProp: (n, k, _, v) => n.attrs[k] = v, parentNode: n => n.parent,
    nextSibling: n => n.parent?.children[n.parent.children.indexOf(n) + 1],
    remove, insert(n, parent, anchor) {
      remove(n);
      parent.children.splice(anchor ? parent.children.indexOf(anchor) : parent.children.length, 0, n);
      n.parent = parent;
    },
  });
  const root = node('root');
  const app = renderer.createApp({ setup: () => () => h(Compare, props) });
  for (const tag of ['n-radio-group', 'n-radio-button']) {
    app.component(tag, { setup: (_, { slots }) => () => h(tag, null, slots.default?.()) });
  }
  // v-model on native number inputs checks the focused element during updates.
  globalThis.Document = class Document {};
  globalThis.document = new Document();
  t.after(() => { app.unmount(); delete globalThis.document; delete globalThis.Document; });
  app.mount(root);
  const all = () => flat(root);
  const tag = name => all().find(n => n.tag === name);
  const cls = name => all().filter(n => n.attrs.class?.split(' ').includes(name));
  return { props, all, cls, scrolls, groups: () => all().filter(n => n.tag === 'n-radio-group'),
    page: async label => { const b = all().find(n => n.tag === 'button' && n.text === label);
      assert.ok(b && !b.attrs.disabled); await b.attrs.onClick(); await nextTick(); },
    jump: async number => { const input = tag('input'); input.value = String(number); input.events.input({target: input});
      await nextTick(); tag('form').attrs.onSubmit({ preventDefault() {} }); await nextTick(); },
  };
}

function fixture(length, spans, prefix = 'A') {
  const rows = Array.from({ length }, (_, i) => ({ local: i + 1, remote: i + 1, block: null }));
  const blocks = spans.map(([start, end]) => {
    const key = start + 1;
    for (let i = start; i <= end; i++) rows[i].block = key;
    return { start_line: key, end_line: end + 3, ours: Array(end-start+1), theirs: Array(end-start+1) };
  });
  let reads = 0;
  const text = rows.map((_, i) => prefix + ':' + i);
  const local = new Proxy(text, { get(arr, key) {
    if (typeof key === 'string' && /^\d+$/.test(key)) reads++;
    return arr[key];
  }});
  return { blocks, compare: { rows, local, remote: text }, reads: () => reads };
}

test('小文件保留原交互；多行文本不截断', async t => {
  const data = fixture(2, [[0,0]]);
  const multi = 'long'.repeat(400) + '\n第二行';
  data.compare.local[0] = multi;
  const ui = mount(t, data);
  assert.equal(ui.cls('cmp-pages').length, 0);
  assert.equal(ui.cls('cmp-row').length, 2);
  assert.equal(ui.cls('tx')[0].text, multi);
  assert.equal(ui.groups()[0].attrs.value, null);
  ui.groups()[0].attrs['onUpdate:value']('ours'); await nextTick();
  assert.equal(ui.groups()[0].attrs.value, 'ours');
  assert.equal(ui.cls('kept').length, 1);
});

test('巨大单块每页均能操作，切换 choices 不重新读取行文本', async t => {
  const data = fixture(5001, [[0,5000]]);
  const ui = mount(t, data);
  assert.equal(data.reads(), 120, 'initial render only reads visible lines');
  for (const label of ['下一页','下一页','上一页']) {
    await ui.page(label);
    assert.equal(ui.cls('cmp-row').length, 120);
    assert.ok(ui.all().length < 1500);
    assert.equal(ui.groups().length, 1);
    const before = data.reads();
    ui.groups()[0].attrs['onUpdate:value']('theirs'); await nextTick();
    assert.equal(ui.props.choices[1], 'theirs');
    assert.equal(ui.cls('dropped').length, 120);
    ui.props.choices = {1: 'both'}; await nextTick();
    assert.equal(ui.cls('kept').length, 240);
    assert.equal(data.reads(), before, 'choice changes must not rebuild row views');
  }
});

test('大量冲突的跳转、尾页和文件切换维持渲染上限与正确块号', async t => {
  const spans = Array.from({length: 3001}, (_, i) => [2*i, 2*i]);
  const ui = mount(t, fixture(6001, spans));
  assert.ok(ui.all().length < 2500, 'navigation must not render one option per block');
  assert.equal(ui.cls('cmp-row').length, 120);
  await ui.jump(3000);
  assert.equal(ui.scrolls.at(-1).attrs.class, 'cmp-bar');
  assert.equal(ui.scrolls.at(-1).attrs['data-row'], 5998);
  ui.groups().at(-1).attrs['onUpdate:value']('ours'); await nextTick();
  assert.deepEqual(ui.props.choices, {5999:'ours'});
  await ui.page('下一页');
  assert.equal(ui.cls('cmp-row').length, 1);
  assert.equal(ui.groups()[0].attrs.value, null);
  await ui.page('上一页');
  assert.ok(ui.all().length < 2500);
  assert.equal(ui.groups().at(-1).attrs.value, 'ours');
  Object.assign(ui.props, fixture(121, [[0,0]], 'B'), {choices: {1:'theirs'}}); await nextTick();
  assert.equal(ui.cls('tx')[0].text, 'B:0');
  assert.equal(ui.cls('cmp-row').length, 120);
  assert.equal(ui.groups()[0].attrs.value, 'theirs');
  assert.equal(ui.all().find(n => n.tag === 'input').value, 1);
});
