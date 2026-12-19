// node --test scripts/test-diff-viewer.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import ts from 'typescript';
import { compileScript, parse } from 'vue/compiler-sfc';
import { createSSRApp } from 'vue';
import { renderToString } from 'vue/server-renderer';

const require = createRequire(import.meta.url);
const filename = 'DiffViewer.vue';
const { descriptor } = parse(readFileSync(new URL('../src/components/' + filename, import.meta.url), 'utf8'), { filename });
const script = compileScript(descriptor, { id: filename, inlineTemplate: true });
const compiled = ts.transpileModule(script.content, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } });
const exports = {};
new Function('exports', 'require', compiled.outputText)(exports, require);
const render = diff => renderToString(createSSRApp(exports.default, { diff }));

test('headers outside hunks are skipped; header-like content inside hunks is preserved with numbers', async () => {
  const html = await render({ text: '--- a/file\n+++ b/file\n@@ -2 +3 @@\n--- deleted\n+++ added\n\\ No newline at end of file\n' });
  assert.doesNotMatch(html, /a\/file|b\/file/);
  assert.match(html, /k-del.*?>2<.*?-- deleted/s);
  assert.match(html, /k-add.*?>3<.*?\+\+ added/s);
  assert.equal((html.match(/class="diff-line /g) ?? []).length, 4);
  assert.match(html, /k-warn.*?No newline at end of file/s);
});

test('untracked and tracked row caps preserve notices; long lines avoid lone surrogates', async () => {
  for (const untracked of [true, false]) {
    const text = 'x'.repeat(4095) + '😀' + 'not-rendered\n' + 'a\n'.repeat(2000);
    const html = await render({ untracked, text, full_content: text, truncated: true });
    assert.equal((html.match(/class="diff-line /g) ?? []).length, 2000);
    assert.match(html, /预览已截断/);
    assert.match(html, /256 KiB/);
    assert.match(html, /2000 行/);
    assert.match(html, /4096 个/);
    assert.doesNotMatch(html, /not-rendered|[\ud800-\udfff]/u);
  }
});

test('exact row limit and empty files do not imply truncation', async () => {
  const html = await render({ untracked: true, full_content: 'a\n'.repeat(2000) });
  assert.doesNotMatch(html, /已截断/);
  assert.match(await render({ untracked: true, full_content: '' }), /空文件/);
});
