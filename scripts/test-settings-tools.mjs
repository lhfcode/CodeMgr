import assert from 'node:assert/strict';
import test from 'node:test';
import {readFileSync} from 'node:fs';
import {compileScript,parse} from 'vue/compiler-sfc';
import ts from 'typescript';
import * as Vue from 'vue';
const filename='SettingsDialog.vue';
const {descriptor}=parse(readFileSync(new URL('../src/components/'+filename,import.meta.url),'utf8'),{filename});
const compiled=ts.transpileModule(compileScript(descriptor,{id:'settings'}).content,{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
const deferred=()=>{let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b;});return {promise,resolve,reject};};
const flush=()=>new Promise(r=>setImmediate(r));
function mount(t) {
  const logs=[],probes=[],updates=[],ex={};
  const api={getAutoLog(){const p=deferred();logs.push(p);return p.promise;},detectTools(){const p=deferred();probes.push(p);return p.promise;}};
  const show=Vue.ref(false);const scope=Vue.effectScope();t.after(()=>scope.stop());
  new Function('exports','require',compiled)(ex,id=>id==='vue'?{...Vue,useModel:()=>show,onMounted:()=>{}}:id.endsWith('/api')?{api}:id.endsWith('/version')?{checkNewVersion(){const p=deferred();updates.push(p);return p.promise;}}:id.endsWith('/settings')?{useSettingsStore:()=>({settings:{svn_path:null,vscode_path:null}})}:{});
  const state=scope.run(()=>ex.default.setup({}, {emit(){},expose(){}}));return {state,logs,probes,updates,show};
}
test('每次打开读取最新记录，慢请求不能覆盖新会话；日期使用本地时区',async t=>{
  const {show,state,logs}=mount(t); assert.equal(logs.length,0);
  show.value=true;await flush();show.value=false;await flush();show.value=true;await flush();assert.equal(logs.length,2);
  logs[1].resolve([{project:'new'}]);await flush();logs[0].reject(Error('old'));await flush();assert.equal(state.autoLog.value[0].project,'new');assert.equal(state.logError.value,'');
  const iso='2026-12-01T19:20:31Z';assert.equal(state.logTime(iso),new Intl.DateTimeFormat(undefined,{dateStyle:'short',timeStyle:'medium'}).format(new Date(iso))); assert.equal(state.logTime('invalid'),'未知时间');
});
test('检查更新超时解除 loading，旧结果不覆盖重开后的窗口',async t=>{
  const {show,state,updates}=mount(t),notes=[];const old=globalThis.window;
  globalThis.window={$message:{error:m=>notes.push(m),success:m=>notes.push(m)}};
  t.after(()=>{if(old===undefined)delete globalThis.window;else globalThis.window=old;});
  show.value=true;await flush();const first=state.checkUpdate();await state.checkUpdate();assert.equal(updates.length,1);
  updates[0].reject(Error('检查更新超时（8 秒）'));await first;assert.equal(state.checking.value,false);assert.match(notes[0],/超时/);
  const second=state.checkUpdate();show.value=false;await flush();show.value=true;await flush();const current=state.checkUpdate();
  updates[1].resolve({hasUpdate:true,latest:'v9.0.0'});await second;assert.equal(state.checking.value,true);assert.equal(notes.length,1);
  updates[2].resolve({hasUpdate:true,latest:'v1.2.3'});await current;assert.equal(notes[1],'发现新版本 v1.2.3');assert.equal(state.updateResult.value.latest,'v1.2.3');
});

test('探测连击不重复；不覆盖手动输入，旧探测不会回填重开的表单',async t=>{
  const {show,state,probes}=mount(t);const old=globalThis.window;globalThis.window={};t.after(()=>{if(old===undefined)delete globalThis.window;else globalThis.window=old;});
  show.value=true;await flush();const first=state.detect();await state.detect();assert.equal(probes.length,1);
  show.value=false;await flush();show.value=true;await flush();const second=state.detect();state.form.svn_path='manual';
  probes[0].resolve({svn_path:'old',vscode_path:'old'});await first;assert.equal(state.form.vscode_path,null);assert.equal(state.detecting.value,true);
  probes[1].resolve({svn_path:'svn',vscode_path:'Code.exe'});await second;assert.equal(state.form.vscode_path,'Code.exe');assert.equal(state.form.svn_path,'manual');
});
