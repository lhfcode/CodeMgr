import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
const source = readFileSync(new URL('../src/polling.ts', import.meta.url), 'utf8');
function clock() {
  const jobs = new Map(); let id = 0;
  const ctx = { exports: {}, setTimeout(fn, ms) {jobs.set(++id,{fn,ms});return id;}, clearTimeout(id){jobs.delete(id);} };
  vm.runInNewContext(ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,ctx);
  return { poll: ctx.exports.createPoller, jobs, tick() {const [key, job] = jobs.entries().next().value; jobs.delete(key); return job.fn();} };
}
test('慢任务不会叠加，设置变化从下一轮开始生效，关闭不会复活',async()=>{
  const c=clock(); let release; let calls=0;
  const set=c.poll(()=>{calls++;return new Promise(r=>release=r);}, assert.fail);
  set(50); const first=c.tick(); set(100);set(200);
  assert.equal(c.jobs.size,0); assert.equal(calls,1);
  release();await first; assert.deepEqual([...c.jobs.values()].map(x=>x.ms),[200]);
  const last=c.tick();set(0);release();await last;assert.equal(c.jobs.size,0);assert.equal(calls,2);
});
test('一次调用失败后仍按间隔继续，不积压',async()=>{
  const c=clock(), errors=[]; const set=c.poll(async()=>{throw Error('offline');},e=>errors.push(e.message));
  set(50);await c.tick();assert.deepEqual(errors,['offline']);assert.equal(c.jobs.size,1);set(0);assert.equal(c.jobs.size,0);
});
