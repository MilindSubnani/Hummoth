import {canonicalLocale,DEFAULT_LOCALE} from "./locale.mjs";
export const PHASES=Object.freeze(["prepare","removeFiles","removeShortcuts","finalize"]);
const errors=new Set(["locked","unsafeData","error","initError","notInstalled","running","dataIncomplete","cancelFailed"]);
function id(){return globalThis.crypto?.randomUUID?.()??"uninstall-"+Date.now()+"-"+Math.random().toString(36).slice(2)}
export class UninstallSession {
  #adapter; #listeners=new Set(); #operation=null; #generation=0; #capturedLocale=null;
  #state=Object.freeze({stage:"loading",locale:DEFAULT_LOCALE,purge:false,canPurge:false,
     percent:null,phase:"prepare",cancellable:false,cancelPending:false,error:null,notice:null,result:null});
  constructor(adapter){
    if(!adapter||typeof adapter.getContext!=="function"||typeof adapter.startUninstall!=="function")throw new TypeError("INVALID_ADAPTER");
    this.#adapter=adapter;
  }
  get state(){return this.#state}
  get mode(){return this.#adapter.mode}
  subscribe(fn){this.#listeners.add(fn);fn(this.state);return()=>this.#listeners.delete(fn)}
  #patch(p){this.#state=Object.freeze({...this.#state,...p});for(const fn of this.#listeners)fn(this.state)}
  async initialize(){
    if(this.#operation)return false;
    const gen=++this.#generation;
    this.#patch({stage:"loading",locale:this.#capturedLocale??DEFAULT_LOCALE,purge:false,canPurge:false,error:null,notice:null,result:null,
      percent:null,phase:"prepare",cancelPending:false,cancellable:false});
    try{
      const ctx=await this.#adapter.getContext();
      if(gen!==this.#generation)return false;
      const l=this.#capturedLocale??canonicalLocale(ctx?.locale)??DEFAULT_LOCALE;
      this.#capturedLocale=l; // Snapshot the saved app preference before any data can be removed.
      if(ctx?.installed!==true){this.#patch({stage:"blocked",locale:l,error:"notInstalled"});return false}
      if(ctx?.appRunning===true){this.#patch({stage:"blocked",locale:l,error:"running"});return false}
      this.#patch({stage:"options",locale:l,canPurge:ctx.canPurge===true});
      return true;
    }catch{if(gen===this.#generation)this.#patch({stage:"blocked",error:"initError"});return false}
  }
  setPurge(value){
    if(this.state.stage!=="options"||this.state.canPurge!==true)return false;
    this.#patch({purge:value===true,error:null,notice:null});return true;
  }
  back(){
    if(this.state.stage==="confirm"){this.#patch({stage:"options",purge:false});return true}return false;
  }
  async requestUninstall(){
    if(this.state.stage!=="options"||this.#operation)return false;
    if(this.state.purge){this.#patch({stage:"confirm"});return false}
    return this.#start(false);
  }
  async confirmPurge(){
    if(this.state.stage!=="confirm"||!this.state.purge||!this.state.canPurge||this.#operation)return false;
    return this.#start(true);
  }
  async #start(purge){
    const operation={id:id(),controller:new AbortController(),cancelRequested:false,canCancel:false,percentMax:0,removalStarted:false};
    this.#operation=operation;
    this.#patch({stage:"progress",percent:null,phase:"prepare",cancellable:false,cancelPending:false,error:null,notice:null,result:null});
    try{
      const result=await this.#adapter.startUninstall({operationId:operation.id,locale:this.state.locale,removeAppData:purge},{
        signal:operation.controller.signal,onProgress:event=>this.#progress(operation,event),
        onCancelError:()=>this.#cancelError(operation)
      });
      if(this.#operation!==operation)return false;
      const confirmedMusic=result?.musicPreserved===true;
      const expectedData=purge?"removed":"kept";
      const correctData=result?.dataOutcome===expectedData;
      if(result?.status==="cancelled"&&result.unchanged===true&&!operation.removalStarted){
        this.#patch({stage:"options",purge:false,percent:null,cancellable:false,cancelPending:false,notice:"cancelled",error:null});
        return false;
      }
      if(result?.status==="success"&&confirmedMusic&&correctData){
        this.#patch({stage:"finish",percent:100,cancellable:false,cancelPending:false,error:null,result:Object.freeze({...result})});return true;
      }
      if(result?.status==="rebootRequired"&&confirmedMusic&&correctData){
        this.#patch({stage:"reboot",cancellable:false,cancelPending:false,error:null,result:Object.freeze({...result})});return true;
      }
      this.#patch({stage:"error",cancellable:false,cancelPending:false,error:confirmedMusic&&purge&&result?.dataOutcome==="partial"?"dataIncomplete":errors.has(result?.code)?result.code:"error",result:null});
      return false;
    }catch{
      if(this.#operation===operation)this.#patch({stage:"error",cancellable:false,cancelPending:false,error:"error"});
      return false;
    }finally{if(this.#operation===operation)this.#operation=null}
  }
  #progress(op,event){
    if(this.#operation!==op||this.state.stage!=="progress"||!event||event.operationId!==op.id)return;
    const patch={};
    const phase=PHASES.indexOf(event.phase);const current=PHASES.indexOf(this.state.phase);
    if(phase>=current){patch.phase=event.phase;if(phase>0)op.removalStarted=true}
    if(event.removalStarted===true)op.removalStarted=true;
    if(event.percent===null)patch.percent=null;
    else if(typeof event.percent==="number"&&Number.isFinite(event.percent)){
      op.percentMax=Math.max(op.percentMax,Math.min(99,Math.max(0,Math.floor(event.percent))));patch.percent=op.percentMax;
    }
    if(typeof event.cancellable==="boolean")op.canCancel=event.cancellable;
    // Once destructive work begins there is no promise of rollback in this design.
    patch.cancellable=op.canCancel&&!op.removalStarted&&!op.cancelRequested;
    this.#patch(patch);
  }
  #cancelError(op){
    if(this.#operation===op)this.#patch({cancelPending:false,cancellable:false,error:"cancelFailed"});
  }
  cancel(){
    const op=this.#operation;
    if(!op||!this.state.cancellable||op.removalStarted||op.cancelRequested)return false;
    op.cancelRequested=true;this.#patch({cancelPending:true,cancellable:false,error:null});op.controller.abort();return true;
  }
  async retry(){if(this.state.stage!=="blocked")return false;return this.initialize()}
  async close(){if(this.#operation)return false;await this.#adapter.closeUninstaller?.();return true}
}
