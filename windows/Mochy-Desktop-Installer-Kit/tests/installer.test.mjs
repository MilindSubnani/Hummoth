import test from "node:test";
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {DEFAULT_LOCALE,SUPPORTED_LOCALES,canonicalLocale,resolveAppLocale,initializeAppLocale,changeAppLocale} from "../src/locale.mjs";
import {MESSAGES} from "../src/messages.mjs";
import {InstallerSession} from "../src/session.mjs";
import {createHostAdapter} from "../src/adapter-host.mjs";
import {createDemoAdapter} from "../src/adapter-demo.mjs";

const deferred=()=>{let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b});return{promise,resolve,reject}};
function rig(){
  let current,launches=0,starts=0;
  const adapter={mode:"test",getDefaults:async()=>({installDir:"test-path",desktopShortcut:true}),
    startInstall(req,callbacks){starts++;const d=deferred();current={req,...callbacks,...d};return d.promise},
    async launchApp(){launches++},async closeInstaller(){}};
  return {adapter,get current(){return current},get launches(){return launches},get starts(){return starts}};
}
async function ready(r=rig(),locale="en"){
  const session=new InstallerSession(r.adapter);await session.initialize();session.setLocale(locale);session.continue();
  return {session,r};
}
test("five complete locale dictionaries and JSON exports are synchronized",async()=>{
  assert.equal(DEFAULT_LOCALE,"en");assert.equal(SUPPORTED_LOCALES.length,5);
  const keys=Object.keys(MESSAGES.en).sort();
  for(const {code,name} of SUPPORTED_LOCALES){
    assert.equal(MESSAGES[code].name,name);
    assert.deepEqual(Object.keys(MESSAGES[code]).sort(),keys);
    assert.equal(MESSAGES[code].steps.length,4);assert.equal(MESSAGES[code].statuses.length,4);
    assert.deepEqual(JSON.parse(await readFile(new URL("../locales/"+code+".json",import.meta.url),"utf8")),MESSAGES[code]);
  }
});
test("canonical locales, explicit aliases and unsupported values",()=>{
  for(const {code} of SUPPORTED_LOCALES)assert.equal(canonicalLocale(code.toLowerCase()),code);
  assert.equal(canonicalLocale("pt"),"pt-BR");assert.equal(canonicalLocale("es"),"es-419");assert.equal(canonicalLocale("ja"),null);
  assert.equal(resolveAppLocale(null,"ko"),"ko");assert.equal(resolveAppLocale("fr","ko"),"fr");assert.equal(resolveAppLocale(null,"invalid"),"en");
});
test("first-launch installs seed, subsequent startup preserves settings",async()=>{
  let stored=null,writes=0,applied=null,seeds=0;
  const io={readPreference:async()=>stored,readInstallerSeed:async()=>{seeds++;return"ko"},
    writePreference:async v=>{stored=v;writes++},applyLocale:async v=>applied=v};
  assert.equal(await initializeAppLocale(io),"ko");assert.equal(stored,"ko");assert.equal(applied,"ko");
  await changeAppLocale("fr",io);assert.equal(stored,"fr");assert.equal(applied,"fr");
  assert.equal(await initializeAppLocale(io),"fr");assert.equal(writes,2);assert.equal(seeds,1);
  await assert.rejects(changeAppLocale("xx",io));assert.equal(stored,"fr");
});
test("unknown future setting is preserved rather than overwritten",async()=>{
  let writes=0;const locale=await initializeAppLocale({readPreference:async()=>"ja",readInstallerSeed:async()=>"en",writePreference:async()=>writes++,applyLocale:async()=>{}});
  assert.equal(locale,"en");assert.equal(writes,0);
});
for(const {code} of SUPPORTED_LOCALES)test("installation flow and preference handoff: "+code,async()=>{
  const {session,r}=await ready(rig(),code);
  assert.equal(session.state.stage,"setup");assert.equal(session.state.locale,code);
  session.setDesktopShortcut(false);session.setInstallDir("  chosen-path  ");
  assert.equal(await session.launch(),false);
  const p=session.start();assert.equal(session.state.stage,"progress");
  assert.equal(r.current.req.locale,code);assert.equal(r.current.req.installDir,"chosen-path");assert.equal(r.current.req.desktopShortcut,false);
  assert.equal(await session.start(),false);assert.equal(r.starts,1);
  r.current.onProgress({phase:"copy",percent:55,cancellable:true});assert.equal(session.state.percent,55);
  r.current.onProgress({phase:"copy",percent:30,cancellable:true});assert.equal(session.state.percent,55);
  r.current.onProgress({phase:"finalize",percent:100,cancellable:false});assert.equal(session.state.percent,99);
  r.current.resolve({status:"success",localeApplied:code,existingPreferencePreserved:false});assert.equal(await p,true);
  assert.equal(session.state.stage,"finish");assert.equal(session.state.percent,100);
  assert.equal(await session.launch(),true);assert.equal(r.launches,1);assert.equal(await session.launch(),false);
});
test("installer language starts in English even with existing platform defaults",async()=>{
  const r=rig();r.adapter.getDefaults=async()=>({installDir:"x",existingLocale:"ko"});const s=new InstallerSession(r.adapter);await s.initialize();assert.equal(s.state.locale,"en");
});
test("unknown progress remains indeterminate and no premature success",async()=>{
  const {session,r}=await ready();const p=session.start();assert.equal(session.state.percent,null);
  r.current.onProgress({phase:"copy",percent:null,cancellable:true});assert.equal(session.state.percent,null);
  r.current.onProgress({phase:"copy",percent:NaN,cancellable:true});assert.equal(session.state.percent,null);
  r.current.resolve({status:"failed",code:"installError"});assert.equal(await p,false);assert.equal(session.state.stage,"error");assert.equal(await session.launch(),false);
});
test("cancel awaits real confirmation and rollback before returning",async()=>{
  const {session,r}=await ready();const p=session.start();assert.equal(session.cancel(),false);
  r.current.onProgress({phase:"copy",percent:22,cancellable:true});assert.equal(session.cancel(),true);
  assert.equal(r.current.signal.aborted,true);assert.equal(session.state.stage,"progress");assert.equal(session.state.cancelPending,true);
  assert.equal(await session.close(),false);r.current.resolve({status:"cancelled",rolledBack:true});await p;
  assert.equal(session.state.stage,"setup");assert.equal(session.state.notice,"cancelledNotice");
});
test("late cancel cannot erase a completed installation",async()=>{
  const {session,r}=await ready();const p=session.start();r.current.onProgress({phase:"finalize",percent:96,cancellable:true});session.cancel();
  r.current.resolve({status:"success",localeApplied:"en",existingPreferencePreserved:false});await p;
  assert.equal(session.state.stage,"finish");
});
test("failed rollback cannot be retried blindly",async()=>{
  const {session,r}=await ready();const p=session.start();r.current.onProgress({phase:"copy",percent:40,cancellable:true});session.cancel();
  r.current.resolve({status:"cancelled",rolledBack:false});await p;
  assert.equal(session.state.stage,"error");assert.equal(session.state.error,"rollbackFailed");session.retry();assert.equal(session.state.stage,"error");
});
test("failed cancellation request remains in progress with localized error",async()=>{
  const {session,r}=await ready();const p=session.start();r.current.onProgress({phase:"copy",percent:25,cancellable:true});session.cancel();
  r.current.onCancelError();assert.equal(session.state.error,"cancelFailed");assert.equal(session.state.stage,"progress");
  r.current.resolve({status:"success",localeApplied:"en"});await p;assert.equal(session.state.stage,"finish");
});
test("failed installation, reset to setup and stale event ignores",async()=>{
  const {session,r}=await ready();let p=session.start(),old=r.current;old.reject(new Error("native error"));await p;
  assert.equal(session.state.error,"installError");session.retry();assert.equal(session.state.stage,"setup");
  p=session.start();old.onProgress({phase:"copy",percent:99,cancellable:true});assert.equal(session.state.percent,null);
  r.current.resolve({status:"success",localeApplied:"en"});await p;assert.equal(session.state.stage,"finish");
});
test("empty destination blocks start without calling native adapter",async()=>{
  const {session,r}=await ready();session.setInstallDir(" ");assert.equal(await session.start(),false);assert.equal(r.starts,0);assert.equal(session.state.error,"pathRequired");
});
test("host mode fails closed if native bridge missing",async()=>{
  const s=new InstallerSession(createHostAdapter(undefined));await s.initialize();assert.equal(s.state.stage,"initError");assert.equal(await s.start(),false);
});
test("host adapter filters foreign operation progress and forwards cancellation",async()=>{
  let listener,unsub=false,cancelled=null;const d=deferred();
  const bridge={getDefaults:async()=>({installDir:"path"}),startInstall:()=>d.promise,
    onProgress(f){listener=f;return()=>{unsub=true}},async cancelInstall(id){cancelled=id},async launchApp(){},async closeInstaller(){}};
  const s=new InstallerSession(createHostAdapter(bridge));await s.initialize();s.continue();const p=s.start();
  listener({operationId:"other",percent:90,cancellable:true});assert.equal(s.state.percent,null);
  // Adapter captures operation ID through startInstall's request; use a separate rig below for exact ID.
  d.resolve({status:"cancelled",rolledBack:true});await p;assert.equal(unsub,true);assert.equal(cancelled,null);
  let sent;
  const d2=deferred();bridge.startInstall=req=>{sent=req.operationId;return d2.promise};const s2=new InstallerSession(createHostAdapter(bridge));await s2.initialize();s2.continue();
  const p2=s2.start();listener({operationId:sent,percent:23,cancellable:true});assert.equal(s2.state.percent,23);s2.cancel();
  await Promise.resolve();await Promise.resolve();assert.equal(cancelled,sent);d2.resolve({status:"cancelled",rolledBack:true});await p2;
});
test("demo adapter never invokes native installation and can finish",async()=>{
  const s=new InstallerSession(createDemoAdapter({duration:1}));await s.initialize();s.setLocale("ko");s.continue();
  await s.start();assert.equal(s.state.stage,"finish");assert.equal(s.state.result.localeApplied,"ko");
});
