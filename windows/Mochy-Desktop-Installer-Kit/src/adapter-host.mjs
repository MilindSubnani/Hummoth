/**
 * Native-host adapter. This is a protocol, not an executable installer.
 * The eventual desktop packaging process exposes this narrow object to the UI.
 * It must validate destination and package, keep privilege/file operations native,
 * and only report success after verified commit + language handoff.
 */
export function createHostAdapter(bridge) {
  const required=["getDefaults","startInstall","onProgress","cancelInstall","launchApp","closeInstaller"];
  if(!bridge||required.some(name=>typeof bridge[name]!=="function")){
    return {
      mode:"host",
      async getDefaults(){throw new Error("BRIDGE_UNAVAILABLE")},
      async startInstall(){return {status:"failed",code:"initError"}},
      async launchApp(){throw new Error("BRIDGE_UNAVAILABLE")},
      async closeInstaller(){}
    };
  }
  return {
    mode:"host",
    getDefaults:()=>bridge.getDefaults(),
    async startInstall(request,{signal,onProgress,onCancelError}){
      let unsubscribe;
      const onAbort=()=>{Promise.resolve().then(()=>bridge.cancelInstall(request.operationId)).catch(()=>onCancelError?.())};
      try{
        unsubscribe=bridge.onProgress(event=>{
          if(event?.operationId===request.operationId)onProgress(event);
        });
        signal.addEventListener("abort",onAbort,{once:true});
        // A signal already aborted before native start means no files were touched.
        if(signal.aborted)return {status:"cancelled",rolledBack:true};
        return await bridge.startInstall(request);
      }finally{
        signal.removeEventListener("abort",onAbort);
        if(typeof unsubscribe==="function")unsubscribe();
      }
    },
    launchApp:()=>bridge.launchApp(),
    closeInstaller:()=>bridge.closeInstaller()
  };
}
