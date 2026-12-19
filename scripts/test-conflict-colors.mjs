import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import ts from 'typescript';
import {compileScript,parse} from 'vue/compiler-sfc';
import {createSSRApp,defineComponent,h} from 'vue';
import {renderToString} from 'vue/server-renderer';
const require=createRequire(import.meta.url);
const filename='SideBySideCompare.vue';
const {descriptor}=parse(readFileSync(new URL('../src/components/'+filename,import.meta.url),'utf8'),{filename});
const {content}=compileScript(descriptor,{id:filename,inlineTemplate:true});
const {outputText}=ts.transpileModule(content,{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}});
const exports={}; new Function('exports','require',outputText)(exports,require);
const fixture={ blocks:[{start_line:1,end_line:5,ours:['left'],theirs:['right']}], compare:{local:['left'],remote:['right'],rows:[{local:1,remote:1,block:1}]} };
async function render(choices){
  const app=createSSRApp(exports.default,{...fixture,choices});
  for(const c of ['n-radio-group','n-radio-button']) app.component(c,defineComponent({setup:(_,ctx)=>()=>h('span',ctx.slots.default?.())}));
  return renderToString(app);
}
test('未选择时两侧都不表现为保留或丢弃，显式选择后才着色',async()=>{
  const classes=async choices=>Array.from((await render(choices)).matchAll(/class="(cmp-cell[^"]*)"/g),m=>m[1]);
  const neutral=await classes({});assert.equal(neutral.length,2);assert.ok(neutral.every(c=>!/kept|dropped/.test(c)));
  const right=await classes({1:'theirs'});assert.match(right[0],/dropped/);assert.match(right[1],/kept/);
  const both=await classes({1:'both'});assert.ok(both.every(c=>c.includes('kept')));
});
