import assert from 'node:assert/strict';
import test from 'node:test';
import {readFileSync} from 'node:fs';
import {compileScript,compileTemplate,parse} from 'vue/compiler-sfc';
import {createSSRApp,h} from 'vue';
import * as Vue from 'vue';
import {renderToString} from 'vue/server-renderer';
import ts from 'typescript';
const filename='DiagnosisDialog.vue';
const {descriptor}=parse(readFileSync(new URL('../src/components/'+filename,import.meta.url),'utf8'),{filename});
const {bindings}=compileScript(descriptor,{id:'diagnosis'});
const template=compileTemplate({source:descriptor.template.content,filename,id:'diagnosis',compilerOptions:{bindingMetadata:bindings}});
assert.deepEqual(template.errors,[]);
const ex={};new Function('exports','require',ts.transpileModule(template.code,{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText)(ex,()=>Vue);
async function render(vcs){
 const app=createSSRApp({props:['project'],setup:()=>({show:true,loading:false,revision:0,result:{size_mb:2,last_commit_date:'today',inactive_branches:[],duplicate_branches:[]}}),render:ex.render},{project:{name:'Demo',vcs}});
 for(const name of new Set(descriptor.template.content.match(/n-[a-z-]+/g)))app.component(name,(_,{attrs,slots})=>h('div',{},[attrs.label,attrs.description,slots.default?.()]));
 return renderToString(app);
}
test('SVN 无分支检查时不展示健康结论；Git 正常展示分支统计',async()=>{
 const svn=await render('svn');assert.match(svn,/2.00 MB/);assert.match(svn,/today/);assert.match(svn,/分支分析仅支持 Git/);assert.doesNotMatch(svn,/分支状态良好|远程重名分支/);
 const git=await render('git');assert.match(git,/分支状态良好/);assert.match(git,/不活跃分支/);assert.doesNotMatch(git,/分支分析仅支持 Git/);
});
