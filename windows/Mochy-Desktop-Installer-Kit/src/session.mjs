import {canonicalLocale, DEFAULT_LOCALE} from "./locale.mjs";
export const PHASES=Object.freeze(["prepare","copy","configure","finalize"]);
const knownErrorCodes=new Set(["initError","installError","rollbackFailed","cancelFailed","launchFailed","pathRequired"]);
function failure(code,fallback="installError"){return knownErrorCodes.has(code)?code:fallback}
function opId(){return globalThis.crypto?.randomUUID?.() ?? "mochy-"+Date.now()+"-"+Math.random().toString(36).slice(2)}

/**
 * Installer state machine, independent of the UI and packaging technology.
 * No timers simulate progress here. Only adapter events and authoritative results may advance installation.
 */
export class InstallerSession {
  #adapter; #listeners=new Set(); #operation=null; #generation=0;
  #state=Object.freeze({
    stage:"loading",locale:DEFAULT_LOCALE,installDir:"",desktopShortcut:true,
    phase:"prepare",percent:null,cancellable:false,cancelPending:false,error:null,
    notice:null,launched:false,result:null
  });
  constructor(adapter){
    if(!adapter || typeof adapter.getDefaults!=="function" || typeof adapter.startInstall!=="function")
      throw new TypeError("INVALID_INSTALLER_ADAPTER");
    this.#adapter=adapter;
  }
  get state(){return this.#state}
  get mode(){return this.#adapter.mode}
  subscribe(listener){this.#listeners.add(listener);listener(this.state);return()=>this.#listeners.delete(listener)}
  #patch(x){
    this.#state=Object.freeze({...this.#state,...x});
    for(const f of this.#listeners) f(this.#state);
  }
  async initialize(){
    if(this.#operation)return;
    const gen=++this.#generation;
    this.#patch({stage:"loading",locale:DEFAULT_LOCALE,error:null,notice:null,result:null,launched:false,
      phase:"prepare",percent:null,cancellable:false,cancelPending:false});
    try{
      const d=await this.#adapter.getDefaults();
      if(gen!==this.#generation)return;
      if(!d||typeof d.installDir!=="string"||!d.installDir.trim())throw new Error("NO_DEFAULT_INSTALL_DIR");
      this.#patch({stage:"language",installDir:d.installDir,desktopShortcut:d.desktopShortcut!==false});
    }catch{
      if(gen===this.#generation)this.#patch({stage:"initError",error:"initError"});
    }
  }
  setLocale(value){
    if(this.state.stage!=="language")return false;
    const locale=canonicalLocale(value);
    if(!locale)return false;this.#patch({locale});return true;
  }
  setInstallDir(value){
    if(this.state.stage==="setup"&&typeof value==="string")this.#patch({installDir:value,error:null});
  }
  setDesktopShortcut(value){
    if(this.state.stage==="setup")this.#patch({desktopShortcut:!!value});
  }
  continue(){
    if(this.state.stage==="language")this.#patch({stage:"setup",error:null,notice:null});
  }
  back(){
    if(this.state.stage==="setup")this.#patch({stage:"language",error:null,notice:null});
  }
  retry(){
    if(this.state.stage==="initError")return this.initialize();
    if(this.state.stage==="error"&&this.state.error!=="rollbackFailed")this.#patch({stage:"setup",error:null,notice:null,result:null});
  }
  async start(){
    if(this.state.stage!=="setup"||this.#operation)return false;
    const {locale,installDir,desktopShortcut}=this.state;
    if(!installDir.trim()){this.#patch({error:"pathRequired"});return false}
    const id=opId(),controller=new AbortController();
    const op={id,controller,cancelRequested:false};this.#operation=op;
    this.#patch({stage:"progress",phase:"prepare",percent:null,cancellable:false,cancelPending:false,error:null,notice:null,result:null});
    try{
      const result=await this.#adapter.startInstall({operationId:id,locale,installDir:installDir.trim(),desktopShortcut},{
        signal:controller.signal,
        onProgress:e=>this.#progress(op,e),
        onCancelError:()=>this.#cancelError(op)
      });
      if(this.#operation!==op)return false;
      // Success is authoritative, even if a cancel request arrived too late to stop commit.
      if(result?.status==="success"){
        this.#patch({stage:"finish",percent:100,cancellable:false,cancelPending:false,error:null,notice:null,result:Object.freeze({...result})});
        return true;
      }
      if(result?.status==="cancelled"&&result.rolledBack===true){
        this.#patch({stage:"setup",percent:null,cancellable:false,cancelPending:false,notice:"cancelledNotice",error:null});
      }else if(result?.status==="cancelled"){
        this.#patch({stage:"error",error:"rollbackFailed",cancellable:false,cancelPending:false});
      }else{
        this.#patch({stage:"error",error:failure(result?.code),cancellable:false,cancelPending:false});
      }
      return false;
    }catch{
      if(this.#operation===op)this.#patch({stage:"error",error:"installError",cancellable:false,cancelPending:false});
      return false;
    }finally{if(this.#operation===op)this.#operation=null}
  }
  #progress(op,event){
    if(this.#operation!==op||this.state.stage!=="progress"||!event)return;
    const next={};
    if(PHASES.includes(event.phase))next.phase=event.phase;
    if(event.percent===null)next.percent=null;
    else if(typeof event.percent==="number"&&Number.isFinite(event.percent)){
      next.percent=Math.max(this.state.percent??0,Math.min(99,Math.max(0,Math.floor(event.percent))));
    }
    if(typeof event.cancellable==="boolean")next.cancellable=event.cancellable;
    this.#patch(next);
  }
  #cancelError(op){
    if(this.#operation!==op||this.state.stage!=="progress")return;
    // Never pretend cancellation happened. A failed send cannot be retried with the already-aborted signal.
    this.#patch({cancelPending:false,cancellable:false,error:"cancelFailed"});
  }
  cancel(){
    const op=this.#operation;
    if(!op||this.state.stage!=="progress"||!this.state.cancellable||op.cancelRequested)return false;
    op.cancelRequested=true;this.#patch({cancelPending:true,cancellable:false,error:null});op.controller.abort();return true;
  }
  async launch(){
    if(this.state.stage!=="finish"||this.state.launched)return false;
    this.#patch({launched:true,error:null});
    try{await this.#adapter.launchApp?.(this.state.result);return true}
    catch{this.#patch({launched:false,error:"launchFailed"});return false}
  }
  async close(){
    if(this.#operation)return false;
    await this.#adapter.closeInstaller?.();return true;
  }
}
