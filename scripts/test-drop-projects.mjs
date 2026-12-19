import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import ts from 'typescript';
import * as Vue from 'vue';
import {compileScript,parse} from 'vue/compiler-sfc';
const filename='MainWindow.vue';
const {descriptor}=parse(readFileSync(new URL('../src/components/'+filename,import.meta.url),'utf8'),{filename});
const src=ts.transpileModule(compileScript(descriptor,{id:'main'}).content,{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
function deferred(){let resolve;const promise=new Promise(r=>resolve=r);return {resolve,promise};}
function mount(t,api,store,drag){
  const hooks={},listeners=new Map(),notes=[];
  const message=Object.fromEntries(['warning','error','info','success'].map(k=>[k,v=>notes.push([k,v])]));
  const el=class {closest(){return true;}};
  const win={addEventListener:(k,v)=>listeners.set(k,v),removeEventListener:(k,v)=>{assert.equal(listeners.get(k),v);listeners.delete(k);}};
  const ex={};new Function('exports','require','window','HTMLElement',src)(ex,id=>{
    if(id==='vue')return {...Vue,onMounted:fn=>hooks.init=fn,onUnmounted:fn=>hooks.dispose=fn};
    if(id==='naive-ui')return {useMessage:()=>message}; if(id.endsWith('/webviewWindow'))return {getCurrentWebviewWindow:()=>({onDragDropEvent:drag})};
    if(id.endsWith('/api'))return {api};if(id.endsWith('/projects'))return {useProjectStore:()=>store};if(id.endsWith('/settings'))return {useSettingsStore:()=>({load:async()=>{},settings:{}})};
    if(id.endsWith('/polling'))return {createPoller:()=>()=>{}};return {};
  },win,el);
  const scope=Vue.effectScope();const state=scope.run(()=>ex.default.setup({}, {expose(){}}));t.after(()=>scope.stop());return {state,hooks,notes,listeners,el};
}
test('一次检测及登记；新增、全部重复、没有仓库和失败不是同一结果',async t=>{
  const paths=['a','b','c'];let n=0, batches=0, hits=[{root:'repo/a',vcs:'git'},{root:'repo/a',vcs:'git'},null];let outcome={added:1,duplicates:1};
  const {state,notes}=mount(t,{detectManyVcs:async p=>{assert.deepEqual(p,paths);n++;return hits;}},{addProjects:async projects=>{batches++;assert.deepEqual(projects.map(p=>p.name),['a','a']);if(!outcome)throw Error('只读');return outcome;}});
  await state.handleDropPaths(paths); assert.deepEqual([n,batches],[1,1]); assert.match(notes.at(-1)[1],/已添加 1.*重复 1.*未识别 1/);
  outcome={added:0,duplicates:2};await state.handleDropPaths(paths);assert.match(notes.at(-1)[1],/未新增项目.*重复 2/);
  outcome=null;await state.handleDropPaths(paths);assert.equal(notes.at(-1)[0],'error');assert.match(notes.at(-1)[1],/只读/);
  hits=[null,null,null];await state.handleDropPaths(paths);assert.equal(batches,3);assert.match(notes.at(-1)[1],/没有发现/);
});
test('首次刷新未完成即可使用快捷键；在输入控件不拦截，卸载清理迟到的拖放监听',async t=>{
  const refresh=deferred(),drag=deferred();let stops=0;
  const {hooks,state,listeners,el}=mount(t,{}, {load:async()=>{},refreshAll:()=>refresh.promise},()=>drag.promise);
  const task=hooks.init();await new Promise(r=>setImmediate(r));const key=listeners.get('keydown');assert.equal(typeof key,'function');
  const event={ctrlKey:true,key:'k',preventDefault(){this.prevented=true;},target:new el()};key(event);assert.ok(!event.prevented);event.target=null;key(event);assert.ok(event.prevented);assert.ok(state.paletteShow.value);
  hooks.dispose();assert.equal(listeners.size,0);drag.resolve(()=>stops++);refresh.resolve();await task;assert.equal(stops,1);
});
