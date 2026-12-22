/** Native bridge. No fallback demo in host mode and no arbitrary file paths from UI. */
export function createHostAdapter(bridge){
  const required=["getContext","startUninstall","onProgress","cancelUninstall","closeUninstaller"];
  if(!bridge||required.some(k=>typeof bridge[k]!=="function")){
    return{mode:"host",async getContext(){throw new Error("BRIDGE_UNAVAILABLE")},async startUninstall(){return{status:"failed",code:"initError"}},async closeUninstaller(){}};
  }
  return {
    mode:"host",getContext:()=>bridge.getContext(),
    async startUninstall(request,{signal,onProgress,onCancelError}){
      let unsubscribe;
      const cancel=()=>Promise.resolve().then(()=>bridge.cancelUninstall(request.operationId)).catch(()=>onCancelError?.());
      try{
        unsubscribe=bridge.onProgress(e=>{if(e?.operationId===request.operationId)onProgress(e)});
        signal.addEventListener("abort",cancel,{once:true});
        if(signal.aborted)return{status:"cancelled",unchanged:true};
        return await bridge.startUninstall(request);
      }finally{signal.removeEventListener("abort",cancel);if(typeof unsubscribe==="function")unsubscribe()}
    },
    closeUninstaller:()=>bridge.closeUninstaller()
  }
}
