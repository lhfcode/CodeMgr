import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {compileScript,parse} from 'vue/compiler-sfc';
import ts from 'typescript';
import * as Vue from 'vue';
import {renderToString} from 'vue/server-renderer';
const filename='OverviewTab.vue';
const {descriptor}=parse(readFileSync(new URL('../src/components/tabs/'+filename,import.meta.url),'utf8'),{filename});
const js=ts.transpileModule(compileScript(descriptor,{id:'overview',inlineTemplate:true}).content,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText;
async function render(status){
  const ex={};new Function('exports','require',js)(ex,id=>id==='vue'?Vue:id.endsWith('/projects')?{useProjectStore:()=>({statuses:{repo:status}})}:id.endsWith('.vue')?{render:()=>null}:{});
  const app=Vue.createSSRApp(ex.default,{project:{path:'repo',vcs:'git',name:'repo'}});
  for(const name of new Set(descriptor.template.content.match(/n-[a-z-]+/g))) app.component(name,(_,{slots})=>Vue.h('div',slots.default?.()));
  return renderToString(app);
}
test('明确确认干净才显示干净；记录读取失败不丢失仓库状态',async()=>{
 const good={changes:[],clean:true,ahead:0,behind:0,conflict_count:0};
 for(const status of [undefined,{...good,clean:false,error:'status failed'}])assert.doesNotMatch(await render(status),/工作区干净/);
 const time=Date.parse('2026-12-01T19:20:31Z');const html=await render({...good,last_fetched:time});assert.match(html,/工作区干净/);
 assert.ok(html.includes(new Intl.DateTimeFormat(undefined,{dateStyle:'short',timeStyle:'medium'}).format(new Date(time))));
 const warn=await render({...good,last_fetched_error:'bad time file'});assert.match(warn,/更新时间读取失败：bad time file/);assert.match(warn,/工作区干净/);
});
