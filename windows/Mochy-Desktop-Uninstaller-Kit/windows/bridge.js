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
  window.mochyUninstallerBridge=Object.freeze({
    getContext:()=>call("context"), startUninstall:req=>call("remove",req), review:()=>call("review"), back:()=>call("back"),
    cancelUninstall:operationId=>call("cancel",{operationId}),
    closeUninstaller:()=>call("close"),
    onProgress(fn){listeners.add(fn);return ()=>listeners.delete(fn)}
  });
  document.addEventListener("DOMContentLoaded",()=>{
    const bar=document.querySelector(".titlebar");
    bar.onmousedown=e=>{if(e.button===0&&!e.target.closest(".window-controls"))call("drag")};
    bar.ondblclick=()=>call("maximize");
    bar.querySelectorAll("span[aria-hidden]").forEach((s,i)=>{
      s.style.cursor="pointer";s.onclick=()=>call(i?"maximize":"minimize");
    });
  });})();
