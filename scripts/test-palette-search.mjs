import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { compileScript,parse } from 'vue/compiler-sfc';
import * as vue from 'vue';
import ts from 'typescript';
const filename='CommandPalette.vue';
const {descriptor}=parse(readFileSync(new URL('../src/components/'+filename,import.meta.url),'utf8'),{filename});
const js=ts.transpileModule(compileScript(descriptor,{id:'palette'}).content,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText;
function fixture(t){
 const exports={};const projects=[{path:'/one',name:'FooBar',group:''},{path:'/two',name:'FooBar',group:''},{path:'/other',name:'Other',group:'FooBar'}];
 new Function('exports','require',js)(exports,id=>id==='vue'?{...vue,useModel:()=>vue.ref(false)}: {useProjectStore:()=>({projects,displayName:p=>p.name})});
 const scope=vue.effectScope();t.after(()=>scope.stop());return scope.run(()=>exports.default.setup({},{emit(){},expose(){}}));
}
test('空查询保持原序，无匹配时为空；子序列须按顺序且重复字符不能复用',t=>{
 const s=fixture(t);s.query.value='  ';assert.deepEqual(s.filtered.value,s.items.value);
 s.query.value='@@@';assert.deepEqual(s.filtered.value,[]);assert.equal(s.fuzzyScore('文档','档文'),null);assert.equal(s.fuzzyScore('aba','aaa'),null);assert.equal(s.fuzzyScore('abc',''),0);
 assert.equal(s.fuzzyScore('FooBar','FB'),s.fuzzyScore('foobar','fb'));
});
test('连续命中优先于间隔命中；标题优先于仅关键词，同分维持清单顺序',t=>{
 const s=fixture(t);assert.ok(s.fuzzyScore('abc','ab')>s.fuzzyScore('a-b','ab'));
 s.query.value='FOOBAR';assert.deepEqual(s.filtered.value.filter(x=>x.type==='repo').map(x=>x.id),['repo:/one','repo:/two','repo:/other']);
 s.query.value='设置';assert.ok(s.filtered.value.some(x=>x.title==='打开设置'));
});
