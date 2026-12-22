import test from "node:test";
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import vm from "node:vm";
import {MESSAGES} from "../src/messages.mjs";
function rig(savedLocale){
 const els=new Map();
 function el(id){
  if(id==="language")throw new Error("Uninstaller must not access a language selector");
  if(els.has(id))return els.get(id);
  const cls={add(){},remove(){},toggle(){}};
  const e={id,value:"",style:{},classList:cls,checked:false,hidden:false,disabled:false,offsetWidth:520,
    focus(){},setAttribute(k,v){this[k]=v},removeAttribute(k){delete this[k]},play(){return Promise.resolve()},pause(){},load(){this.onloadeddata?.()}};
  Object.defineProperty(e,"innerHTML",{set(v){this.markup=v;for(const m of v.matchAll(/id="([^"]+)"/g))el(m[1])},get(){return this.markup??""}});
  els.set(id,e);return e;
 }
 let clock=0;
 const FakeDate=class extends Date{static now(){return(clock+=8000)}};
 const context=vm.createContext({URL,AbortController,Date:FakeDate,Math,Promise,Set,Map,Object,Array,
   document:{getElementById:el,documentElement:{}},location:{href:"file:///demo.html?locale="+savedLocale},
   globalThis:null,matchMedia:()=>({matches:true}),setInterval,clearInterval,setTimeout,console});
 vm.runInContext("globalThis=this",context);
 return {el,context};
}
test("modular UI inherits every simulated Settings locale, no language selector, confirms data and completes",async()=>{
 const html=await readFile(new URL("../index.html",import.meta.url),"utf8");
 assert(!/<select\b/i.test(html));assert(!/id="language"/i.test(html));
 const modules = ["locale","messages","session","adapter-demo","adapter-host","ui"];
 const sources = await Promise.all(modules.map(name=>readFile(new URL("../src/"+name+".mjs",import.meta.url),"utf8")));
 const script = sources.map(source=>source.replace(/^import .*$/gm,"").replace(/^export /gm,"")).join("\n");
 for(const locale of ["en","pt-BR","fr","ko","es-419"]){
   const {el,context}=rig(locale);vm.runInContext(script,context);
   await Promise.resolve();await Promise.resolve();await new Promise(r=>setTimeout(r,0));
   assert.equal(context.document.documentElement.lang,locale);
   assert(el("content").innerHTML.includes(MESSAGES[locale].title));assert.equal(el("purge").checked,false);
   el("purge").onchange({target:{checked:true}});el("uninstall").onclick();
   assert(el("footer").innerHTML.includes('id="confirmPurge"'));el("back").onclick();assert.equal(el("purge").checked,false);
   el("uninstall").onclick();await new Promise(r=>setTimeout(r,100));
   assert(el("content").innerHTML.includes(MESSAGES[locale].done));
   assert(el("content").innerHTML.includes(MESSAGES[locale].kept));
   assert.equal(context.document.documentElement.lang,locale);
 }
});
