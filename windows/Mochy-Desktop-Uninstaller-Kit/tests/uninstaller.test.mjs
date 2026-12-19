import test from "node:test";
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {SUPPORTED_LOCALES} from "../src/locale.mjs";
import {MESSAGES} from "../src/messages.mjs";
import {UninstallSession} from "../src/session.mjs";
import {createHostAdapter} from "../src/adapter-host.mjs";
import {createDemoAdapter} from "../src/adapter-demo.mjs";
import {planRemoval,validateRelativeFile} from "../src/removal-policy.mjs";
const defer=()=>{let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b});return{promise,resolve,reject}};
function rig(context={installed:true,locale:"es-419",canPurge:true,appRunning:false}){
 let active,calls=0;
 const adapter={mode:"test",getContext:async()=>context,startUninstall(req,callbacks){calls++;active={req,...callbacks,...defer()};return active.promise},async closeUninstaller(){}};
 return {adapter,get active(){return active},get calls(){return calls}};
}
async function ready(r=rig()){const s=new UninstallSession(r.adapter);await s.initialize();return{s,r}}
const success=(dataOutcome="kept")=>({status:"success",musicPreserved:true,dataOutcome});
const event=(a,phase,percent,cancellable,removalStarted=false)=>({operationId:a.req.operationId,phase,percent,cancellable,removalStarted});
test("five dictionaries contain all keys and match JSON",async()=>{
 const keys=Object.keys(MESSAGES.en).sort();
 for(const {code,name} of SUPPORTED_LOCALES){
  const l=MESSAGES[code];assert.equal(l.name,name);assert.deepEqual(Object.keys(l).sort(),keys);
  assert.equal(l.steps.length,3);assert.equal(l.statuses.length,4);
  assert.deepEqual(l,JSON.parse(await readFile(new URL("../locales/"+code+".json",import.meta.url),"utf8")));
 }
});
for(const {code} of SUPPORTED_LOCALES)test("default preserve + locale "+code,async()=>{
 const {s,r}=await ready(rig({installed:true,locale:code,canPurge:true,appRunning:false}));
 assert.equal(s.state.locale,code);assert.equal(s.state.purge,false);assert.equal(s.state.stage,"options");
 const p=s.requestUninstall();assert.equal(r.active.req.removeAppData,false);assert.equal(r.active.req.locale,code);assert(!("path" in r.active.req));
 r.active.onProgress(event(r.active,"removeFiles",100,false,true));assert.equal(s.state.percent,99);assert.equal(s.state.stage,"progress");
 r.active.resolve(success());assert.equal(await p,true);assert.equal(s.state.stage,"finish");assert.equal(s.state.percent,100);
});
test("unsupported inherited locale falls back to English",async()=>{
 const {s}=await ready(rig({installed:true,locale:"ja",canPurge:true}));assert.equal(s.state.locale,"en");
 assert.equal(typeof s.setLocale,"undefined");
});
test("only explicit second confirmation requests data removal",async()=>{
 const {s,r}=await ready();assert.equal(await s.confirmPurge(),false);
 assert.equal(s.setPurge(true),true);await s.requestUninstall();assert.equal(s.state.stage,"confirm");assert.equal(r.calls,0);
 s.back();assert.equal(s.state.purge,false);s.setPurge(true);await s.requestUninstall();const p=s.confirmPurge();
 assert.equal(r.active.req.removeAppData,true);r.active.resolve(success("removed"));await p;assert.equal(s.state.stage,"finish");
});
test("data purge disabled if native context cannot separate files",async()=>{
 const {s,r}=await ready(rig({installed:true,locale:"en",canPurge:false}));
 assert.equal(s.setPurge(true),false);const p=s.requestUninstall();assert.equal(r.active.req.removeAppData,false);r.active.resolve(success());await p;
});
test("app running or registered install missing blocks removal",async()=>{
 for(const ctx of [{installed:false},{installed:true,appRunning:true}]){
  const {s,r}=await ready(rig(ctx));assert.equal(s.state.stage,"blocked");assert.equal(await s.requestUninstall(),false);assert.equal(r.calls,0);
 }
});
test("cancel only before irreversible removal, await authoritative result",async()=>{
 const {s,r}=await ready();const p=s.requestUninstall();assert.equal(s.cancel(),false);
 r.active.onProgress(event(r.active,"prepare",10,true));assert.equal(s.cancel(),true);assert(r.active.signal.aborted);assert.equal(s.state.stage,"progress");
 r.active.resolve({status:"cancelled",unchanged:true});assert.equal(await p,false);assert.equal(s.state.stage,"options");assert.equal(s.state.purge,false);
});
test("once removal begins, later events cannot re-enable cancellation",async()=>{
 const {s,r}=await ready();const p=s.requestUninstall();
 r.active.onProgress(event(r.active,"removeFiles",20,true));assert.equal(s.cancel(),false);
 r.active.onProgress(event(r.active,"prepare",5,true));assert.equal(s.state.cancellable,false);assert.equal(s.state.percent,20);assert.equal(s.state.phase,"removeFiles");
 assert.equal(await s.close(),false);r.active.resolve(success());await p;assert.equal(s.state.stage,"finish");
});
test("late cancellation result after removals does not claim unchanged",async()=>{
 const {s,r}=await ready();const p=s.requestUninstall();r.active.onProgress(event(r.active,"prepare",10,true));s.cancel();
 r.active.onProgress(event(r.active,"removeFiles",30,false,true));r.active.resolve({status:"cancelled",unchanged:true});await p;assert.equal(s.state.stage,"error");
});
test("result must verify protected media and match consent",async()=>{
 for(const result of [{status:"success",dataOutcome:"kept"},success("removed"),{status:"success",musicPreserved:false,dataOutcome:"kept"}]){
  const {s,r}=await ready();const p=s.requestUninstall();r.active.resolve(result);assert.equal(await p,false);assert.equal(s.state.stage,"error");
 }
});
test("partial data removal gets its own error and no blind retry",async()=>{
 const {s,r}=await ready();s.setPurge(true);await s.requestUninstall();const p=s.confirmPurge();
 r.active.resolve(success("partial"));await p;assert.equal(s.state.error,"dataIncomplete");assert.equal(await s.retry(),false);
});
test("reboot-required is distinct from completed removal",async()=>{
 const {s,r}=await ready();const p=s.requestUninstall();r.active.resolve({status:"rebootRequired",musicPreserved:true,dataOutcome:"kept"});await p;
 assert.equal(s.state.stage,"reboot");assert.notEqual(s.state.percent,100);
});
test("duplicate start, foreign events and invalid percent ignored",async()=>{
 const {s,r}=await ready();const p=s.requestUninstall();assert.equal(await s.requestUninstall(),false);assert.equal(r.calls,1);
 r.active.onProgress({operationId:"wrong",phase:"removeFiles",percent:99});assert.equal(s.state.phase,"prepare");
 r.active.onProgress(event(r.active,"prepare",NaN,true));assert.equal(s.state.percent,null);
 r.active.onProgress(event(r.active,"prepare",20,true));r.active.onProgress(event(r.active,"prepare",null,true));r.active.onProgress(event(r.active,"prepare",10,true));assert.equal(s.state.percent,20);
 r.active.resolve(success());await p;
});
test("host missing bridge fails closed",async()=>{
 const s=new UninstallSession(createHostAdapter(null));await s.initialize();assert.equal(s.state.stage,"blocked");assert.equal(await s.requestUninstall(),false);
});
test("host adapter filters progress and forwards cancellation",async()=>{
 const d=defer();let f,request,cancelled,unsub=false;
 const bridge={getContext:async()=>({installed:true,locale:"fr",canPurge:true}),startUninstall:r=>{request=r;return d.promise},
 onProgress(fn){f=fn;return()=>{unsub=true}},async cancelUninstall(id){cancelled=id},async closeUninstaller(){}};
 const s=new UninstallSession(createHostAdapter(bridge));await s.initialize();const p=s.requestUninstall();
 f({operationId:"wrong",phase:"prepare",percent:50,cancellable:true});assert.equal(s.state.percent,null);
 f({operationId:request.operationId,phase:"prepare",percent:5,cancellable:true});s.cancel();await Promise.resolve();await Promise.resolve();
 assert.equal(cancelled,request.operationId);d.resolve({status:"cancelled",unchanged:true});await p;assert(unsub);
});
test("demo adapter is safe and reaches success",async()=>{
 const s=new UninstallSession(createDemoAdapter({duration:1}));await s.initialize();await s.requestUninstall();assert.equal(s.state.stage,"finish");
});
const file=(scope,kind,relativeFile)=>({scope,kind,relativeFile,owned:true,type:"file"});
const entries=[file("install","executable","mochy.exe"),file("shortcut","shortcut","Mochy.lnk"),file("appData","preference","preferences.json"),file("appData","libraryMetadata","playlists.db"),file("appData","cacheNonMedia","images/art.png"),file("appData","userMusic","downloads/song.mp3"),file("install","unknown","notes.txt"),{scope:"appData",kind:"cacheNonMedia",relativeFile:"cache",owned:true,type:"directory"}];
test("plan excludes personal files, user music and all directories; data kept by default",()=>{
 const p=planRemoval(entries);assert.equal(p.selected.length,2);assert.equal(p.preserved.length,6);
 const purge=planRemoval(entries,{purgeAppData:true,confirmedPurge:true});
 assert.equal(purge.selected.length,5);assert(purge.preserved.some(e=>e.kind==="userMusic"));assert(purge.preserved.some(e=>e.type==="directory"));
});
test("planner rejects purge without confirmation",()=>assert.throws(()=>planRemoval(entries,{purgeAppData:true}),/PURGE_NOT_CONFIRMED/));
test("planner rejects unsafe relative paths",()=>{
 for(const path of ["../foo","a/../b","/root/file","C:/test","a\\b","a:stream","a//b","a/CON.txt","LPT1","a. ","a/..","a/"]){assert.equal(validateRelativeFile(path),false,path)}
 assert(validateRelativeFile("dir/file.txt"));assert.throws(()=>planRemoval([file("install","executable","../foo")]),/UNSAFE/);
});
test("unowned or wrong-scope file excluded; duplicate rejected",()=>{
 const p=planRemoval([{...file("install","executable","a"),owned:false},file("appData","executable","a")]);assert.equal(p.selected.length,0);
 assert.throws(()=>planRemoval([file("install","packageFile","file.txt"),file("install","packageFile","FILE.TXT")]),/DUPLICATE/);
});
test("media flagged within a cache category is still protected",()=>{
 const entry={...file("appData","cacheNonMedia","downloads/sound.mp3"),containsUserMedia:true};
 assert.equal(planRemoval([entry],{purgeAppData:true,confirmedPurge:true}).selected.length,0);
});

test("saved Settings language is captured and stays fixed after purging; a new session inherits the new preference",async()=>{
 const ctx={installed:true,locale:"fr",canPurge:true,appRunning:false};
 const r=rig(ctx);const s=new UninstallSession(r.adapter);await s.initialize();
 assert.equal(s.state.locale,"fr");s.setPurge(true);await s.requestUninstall();
 ctx.locale="ko";const p=s.confirmPurge();assert.equal(r.active.req.locale,"fr");
 ctx.locale=undefined;r.active.resolve(success("removed"));await p;
 assert.equal(s.state.stage,"finish");assert.equal(s.state.locale,"fr");
 ctx.locale="ko";const another=new UninstallSession(r.adapter);await another.initialize();assert.equal(another.state.locale,"ko");
});
