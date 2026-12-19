import {resolveAppLocale} from "./locale.mjs";
/** Explicit demo only; absolutely no filesystem/network/OS installation operations. */
export function createDemoAdapter({duration=7380}={}){
  return {
    mode:"demo",
    async getDefaults(){return {installDir:"C:\\Program Files\\Mochy",desktopShortcut:true}},
    startInstall(request,{signal,onProgress}){
      return new Promise(resolve=>{
        let finished=false,timer;
        const finish=result=>{
          if(finished)return;finished=true;clearInterval(timer);
          signal.removeEventListener("abort",onAbort);resolve(result);
        };
        const onAbort=()=>finish({status:"cancelled",rolledBack:true});
        if(signal.aborted){onAbort();return}
        signal.addEventListener("abort",onAbort,{once:true});
        let begin=Date.now();
        const tick=()=>{
          const t=Math.min(1,(Date.now()-begin)/duration);
          const p=Math.floor(t*t*(3-2*t)*100);
          onProgress({operationId:request.operationId,percent:Math.min(99,p),
            phase:p<8?"prepare":p<65?"copy":p<90?"configure":"finalize",cancellable:p<97});
          if(t>=1)finish({status:"success",localeApplied:resolveAppLocale(null,request.locale),existingPreferencePreserved:false});
        };
        timer=setInterval(tick,50);tick();
      });
    },
    async launchApp(){},async closeInstaller(){}
  };
}
