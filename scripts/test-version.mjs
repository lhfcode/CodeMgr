import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import ts from 'typescript';
const src = readFileSync(new URL('../src/version.ts',import.meta.url),'utf8');
const js = ts.transpileModule(src,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText;
function fixture(fetch, current='0.2.2', signals=AbortSignal) {
  const exports={};
  new Function('exports','require','fetch','AbortSignal',js)(exports,()=>({getVersion:async()=>current}),fetch,signals);
  return exports;
}
const {compareVersions:cmp,displayVersion}=fixture();
test('比较数值、缺段、历史 v 标签与构建元数据',()=>{
  for(const [a,b] of [['1','1.0.0'],[' v1.2 ','1.2.0'],['V1.2.0+win','1.2+local']])assert.equal(cmp(a,b),0);
  for(const [a,b] of [['1.10','1.2.99'],['2.0','1.999.99'],['9007199254740993','9007199254740992']]){assert.equal(cmp(a,b),1);assert.equal(cmp(b,a),-1);}
  for(const v of ['0.2.3','v0.2.3','V0.2.3'])assert.equal(displayVersion(v),'v0.2.3');assert.equal(displayVersion(''),'—');
});
test('预发布按标识排序，非法标签不会被解释成旧版本或新版本',()=>{
  const vs=['1.0.0-alpha','1.0.0-alpha.1','1.0.0-alpha.beta','1.0.0-beta','1.0.0-beta.2','1.0.0-beta.11','1.0.0-rc.1','1.0.0'];
  vs.slice(1).forEach((v,i)=>assert.equal(cmp(vs[i],v),-1));
  for(const v of ['', 'vv1.0.0', '01.2.3', '1.2.3.4','1.2.x','1.2.3-01','1..2','release-2'])assert.throws(()=>cmp(v,'1.0.0'),/版本格式/);
});
test('发布数据有或没有 v 前缀都只显示一个，服务器失败不报最新',async()=>{
  for(const tag_name of ['0.2.3','v0.2.3']){
    const r=await fixture(async()=>({ok:true,json:async()=>({tag_name})}),'v0.2.2').checkNewVersion();
    assert.deepEqual([r.hasUpdate,r.current,r.latest],[true,'v0.2.2','v0.2.3']);
  }
  await assert.rejects(fixture(async()=>({ok:false,status:503})).checkNewVersion(),/503/);
  await assert.rejects(fixture(async()=>({ok:true,json:async()=>({})})).checkNewVersion(),/未返回版本号/);
});
for(const where of ['request','body']) test('8 秒信号中止挂起的 '+where,async()=>{
  const controller=new AbortController();let received;
  const hang=()=>new Promise((_,reject)=>controller.signal.addEventListener('abort',()=>reject(controller.signal.reason),{once:true}));
  const api=fixture(async(_,options)=>{received=options.signal;return where==='request'?hang():{ok:true,json:hang};},'1.0.0',{timeout(ms){assert.equal(ms,8000);return controller.signal;}});
  const check=api.checkNewVersion();await new Promise(r=>setImmediate(r));assert.equal(received,controller.signal);
  controller.abort();await assert.rejects(check,/超时（8 秒）/);
});
