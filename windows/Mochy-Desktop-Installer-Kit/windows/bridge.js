(() => {
  const api=window.chrome.webview, pending=new Map(), listeners=new Set();
  let seq=0;
  function call(method,data={}) {
    return new Promise((resolve,reject)=>{
      const id=++seq;
      pending.set(id,{resolve,reject});
      api.postMessage({id,method,data});
    });
  }
  api.addEventListener("message",({data:m})=>{
    if(m.progress){ for(const f of listeners) f(m.progress); return; }
    const p=pending.get(m.id);
    if(!p)return;
    pending.delete(m.id);
    if(m.ok)p.resolve(m.value);else p.reject(Error("HOST_ERROR"));
  });
  window.mochyInstallerBridge=Object.freeze({
    getDefaults:()=>call("defaults"), startInstall:req=>call("install",req),
    cancelInstall:operationId=>call("cancel",{operationId}),
    launchApp:()=>call("launch"),closeInstaller:()=>call("close"),
    onProgress(fn){listeners.add(fn);return ()=>listeners.delete(fn)}
  });
  document.addEventListener("DOMContentLoaded",()=>{
    const bar=document.querySelector(".titlebar");
    bar.onmousedown=e=>{if(e.button===0&&!e.target.closest(".window-controls"))call("drag")};
    bar.ondblclick=()=>call("maximize");
    bar.querySelectorAll("span[aria-hidden]").forEach((s,i)=>{
      s.style.cursor="pointer";s.onclick=()=>call(i?"maximize":"minimize");
    });
    document.addEventListener("click",async e=>{
      if(!e.target.closest(".pathLabel + .field svg"))return;
      const input=document.querySelector("#path"), result=await call("folder");
      if(result&&input?.isConnected){input.value=result;input.dispatchEvent(new Event("input"))}
    });
  });
})();
