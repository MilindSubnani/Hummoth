/* Lightweight DOM contract smoke test — not a browser rendering/layout test. */
import test from "node:test";
import assert from "node:assert/strict";

test("modular UI can show five languages, navigate, finish and change demo app language",async()=>{
  const map=new Map(),prefs=new Map();
  const cl={add(){},remove(){},toggle(){}};
  function el(id){
    if(map.has(id))return map.get(id);
    const e={id,value:"",style:{},classList:cl,clientWidth:550,clientHeight:500,offsetWidth:550,
      checked:false,hidden:false,focus(){},setAttribute(k,v){this[k]=v},removeAttribute(k){delete this[k]},
      play(){return Promise.resolve()},pause(){},load(){this.onloadeddata?.()},getContext(){return {clearRect(){}}}};
    Object.defineProperty(e,"innerHTML",{set(v){
      this.markup=v;
      for(const match of v.matchAll(/id="([^"]+)"/g))el(match[1]);
      if(v.includes('id="language"'))el("language").value=v.match(/value="([^"]+)" selected/)[1];
    },get(){return this.markup??""}});
    map.set(id,e);return e;
  }
  const prior={};
  const globals={
    location:{href:"http://127.0.0.1:8765/"},
    document:{getElementById:el,documentElement:{}},
    matchMedia:()=>({matches:true}),
    requestAnimationFrame:()=>1,cancelAnimationFrame:()=>{},devicePixelRatio:1,
    localStorage:{setItem(k,v){prefs.set(k,v)}}
  };
  try{
    for(const [k,v] of Object.entries(globals)){prior[k]=Object.getOwnPropertyDescriptor(globalThis,k);Object.defineProperty(globalThis,k,{value:v,writable:true,configurable:true})}
    await import("../src/ui.mjs?smoke");await Promise.resolve();await Promise.resolve();
    assert.equal(el("language").value,"en");
    for(const code of ["pt-BR","fr","ko","es-419","en"]){
      el("language").onchange({target:{value:code}});assert.equal(el("language").value,code);
      el("next").onclick();assert(el("content").innerHTML.includes('id="path"'));
      el("back").onclick();
    }
    el("language").onchange({target:{value:"ko"}});el("next").onclick();
    // Advance the demo adapter clock; do not wait for a real simulated installation.
    const originalNow=Date.now;let clock=0;Date.now=()=>{clock+=8000;return clock};
    try{el("install").onclick();await new Promise(resolve=>setTimeout(resolve,100));assert(el("footer").innerHTML.includes('id="open"'))}
    finally{Date.now=originalNow}
    el("open").onclick();await Promise.resolve();await Promise.resolve();await Promise.resolve();
    assert.equal(el("language").value,"ko");await el("language").onchange({target:{value:"fr"}});
    assert.equal(el("language").value,"fr");assert.equal(prefs.get("mochy.desktop.preview.locale"),"fr");
    el("restart").onclick();await Promise.resolve();await Promise.resolve();
    assert.equal(el("language").value,"en");
    // Explicit host mode with no bridge must render an error, not simulate.
    globalThis.location={href:"http://127.0.0.1:8765/?mode=host"};
    await import("../src/ui.mjs?hostsmoke");await Promise.resolve();await Promise.resolve();
    assert.match(el("content").innerHTML,/Installation could not be completed/);
    assert(!el("footer").innerHTML.includes('id="install"'));
  }finally{for(const [k,desc] of Object.entries(prior))if(desc)Object.defineProperty(globalThis,k,desc);else delete globalThis[k]}
});
