/** Safe demo: all operations are simulated; no file/registry/process operations. */
export function createDemoAdapter({duration=7000,locale="en",scenario="success"}={}){
  return {
    mode:"demo",async getContext(){return{installed:true,locale,canPurge:true,appRunning:false}},
    startUninstall(request,{signal,onProgress}){
      return new Promise(resolve=>{
        let timer,done=false,started=false;const begin=Date.now();
        const end=result=>{if(done)return;done=true;clearInterval(timer);signal.removeEventListener("abort",abort);resolve(result)};
        const abort=()=>{if(!started)end({status:"cancelled",unchanged:true});};
        if(signal.aborted){abort();return}
        signal.addEventListener("abort",abort,{once:true});
        const tick=()=>{
          const t=Math.min(1,(Date.now()-begin)/Math.max(1,duration));
          const percent=Math.min(99,Math.floor(t*100));started=t>=.19;
          onProgress({operationId:request.operationId,phase:t<.19?"prepare":t<.67?"removeFiles":t<.85?"removeShortcuts":"finalize",
                        percent,cancellable:!started,removalStarted:started});
          if(t>=1){
            if(scenario==="error")end({status:"failed",code:"error"});
            else end({status:scenario==="reboot"?"rebootRequired":"success",musicPreserved:true,dataOutcome:request.removeAppData?"removed":"kept"});
          }
        };
        timer=setInterval(tick,50);tick();
      });
    },async closeUninstaller(){}
  };
}
