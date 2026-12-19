import {MESSAGES} from "./messages.mjs";
import {UninstallSession,PHASES} from "./session.mjs";
import {createDemoAdapter} from "./adapter-demo.mjs";
import {createHostAdapter} from "./adapter-host.mjs";

const $=id=>document.getElementById(id);
const query=new URL(location.href).searchParams;
const mode=query.get("mode")==="host"||globalThis.mochyUninstallerBridge!=null?"host":"demo";
const adapter=mode==="host"?createHostAdapter(globalThis.mochyUninstallerBridge):createDemoAdapter({locale:query.get("locale")??"es-419",scenario:query.get("scenario")??"success"});
const session=new UninstallSession(adapter);
const reduced=mode!=="host"&&matchMedia("(prefers-reduced-motion: reduce)").matches;
const media=globalThis.MOCHY_UNINSTALL_MEDIA??{};
let renderKey="",clipKey="",activeVideo=-1,clipGen=0;
const clips={options:"greet-loop.mp4",confirm:"greet-loop.mp4",progress:"progress-loop.mp4",finish:"farewell.mp4",reboot:"greet-loop.mp4",loading:"greet-loop.mp4",blocked:"greet-loop.mp4",error:"greet-loop.mp4"};
const shield='<svg class="shield" width="24" height="26" viewBox="0 0 24 26" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2 3 6v6c0 5.4 4.3 9.7 9 12 4.7-2.3 9-6.6 9-12V6z"/><path d="m8 12 3 3 5-6"/></svg>';
const tick='<svg viewBox="0 0 32 32" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 17 7 7L27 8"/></svg>';
const clockIcon='<svg viewBox="0 0 32 32" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="16" cy="16" r="11"/><path d="M16 9v7l5 3"/></svg>';
const alertIcon='<svg viewBox="0 0 32 32" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M16 7v13m0 5v.2"/></svg>';
const spacer='<span class="spacer"></span>';
function btn(name,label,kind=""){return '<button type="button" id="'+name+'" class="btn '+kind+'">'+label+'</button>'}
function showClip(stage){
  const key=clips[stage]??clips.options;if(clipKey===key)return;clipKey=key;
  const gen=++clipGen,vs=[$("mascotA"),$("mascotB")],next=activeVideo<0?0:1-activeVideo,v=vs[next],prev=activeVideo>=0?vs[activeVideo]:null;
  v.loop=stage!=="finish";v.muted=true;
  v.onloadeddata=()=>{
    if(gen!==clipGen)return;
    if(!reduced)v.play().catch(()=>{});else v.pause();
    v.classList.add("visible");prev?.classList.remove("visible");activeVideo=next;
    if(prev)setTimeout(()=>{if(vs[activeVideo]!==prev)prev.pause()},220)
  };
  v.onerror=()=>{};v.src=media[key]??"assets/mascot/"+key;v.load();
}
function msg(el,key,l){const e=$(el);if(e){e.textContent=key?l[key]??l.error:"";e.hidden=!key}}
async function closeOrReset(){
  if(session.state.stage==="progress"){session.cancel();return}
  if(mode==="demo")await session.initialize();else try{await session.close()}catch{}
}
function render(s){
  if(s.stage!=="loading"&&mode==="host")document.body?.classList?.add("ready");
  const l=MESSAGES[s.locale]??MESSAGES.en;
  document.documentElement.lang=s.locale;document.title="Mochy Desktop — "+l.window;
  $("titleLabel").textContent=l.window;
  $("windowClose").title=l.close;$("windowClose").setAttribute("aria-label",l.close);
  $("windowClose").disabled=s.stage==="progress"&&(!s.cancellable||s.cancelPending);
  $("meta").hidden=mode==="host";$("demo").textContent=l.demo;$("restart").textContent=l.restartDemo;$("restart").disabled=s.stage==="progress";
  const key=s.stage+"|"+s.locale;
  if(renderKey!==key){
    const stage=s.stage;renderKey=key;
    const step=stage==="options"||stage==="confirm"?0:stage==="progress"?1:stage==="finish"||stage==="reboot"?2:-1;
    $("steps").style.display=step>=0?"grid":"none";
    $("steps").innerHTML=step<0?"":l.steps.map((x,i)=>'<div class="step '+(i===step?"active":i<step?"passed":"")+'"'+(i===step?' aria-current="step"':'')+'><i></i>'+x+'</div>').join("");
    const c=$("content"),f=$("footer");c.className="content";c.style.animation="none";
    if(stage==="options"){
      globalThis.mochyUninstallerBridge?.back?.();
      c.innerHTML='<h1>'+l.title+'</h1><p>'+l.intro+'</p><div class="safety">'+shield+'<div><strong>'+l.musicTitle+'</strong><p>'+l.musicBody+'</p></div></div><label class="purge"><input id="purge" type="checkbox"><span><strong>'+l.purge+'</strong><small>'+l.purgeDetail+'</small></span></label><p id="keepNote" class="keepNote">'+(s.canPurge?l.keepNote:l.purgeUnavailable)+'</p><p id="notice" class="notice" role="status" hidden></p>';
      f.innerHTML=btn("cancel",l.cancel)+spacer+btn("uninstall",l.uninstall,"destructive");
      $("purge").checked=s.purge;$("purge").disabled=!s.canPurge;$("purge").onchange=e=>session.setPurge(e.target.checked);
      $("cancel").onclick=closeOrReset;$("uninstall").onclick=()=>void session.requestUninstall();
    }else if(stage==="confirm"){
      globalThis.mochyUninstallerBridge?.review?.();
      c.innerHTML='<div class="result-icon errorIcon">'+alertIcon+'</div><h1 class="narrow">'+l.confirmTitle+'</h1><div class="warning"><p>'+l.confirmText+'</p></div>';
      f.innerHTML=btn("back",l.back)+spacer+btn("confirmPurge",l.confirm,"destructive");
      $("back").onclick=()=>session.back();$("confirmPurge").onclick=()=>void session.confirmPurge();
    }else if(stage==="progress"){
      c.innerHTML='<h1>'+l.progressTitle+'</h1><p>'+l.wait+'</p><div id="pct" class="percent">—</div><div class="track" role="progressbar" aria-label="'+l.progressTitle+'" aria-valuemin="0" aria-valuemax="100" id="track"><div class="fill" id="fill"></div></div><p class="status" id="phaseText"></p><p class="hint" id="cancelHint"></p><p id="error" class="alert" role="alert" hidden></p>';
      f.innerHTML=spacer+btn("cancel",l.cancel);$("cancel").onclick=()=>session.cancel();
    }else if(stage==="finish"){
      c.innerHTML='<div class="result-icon">'+tick+'</div><h1>'+l.done+'</h1><p>'+l.success+'</p><p class="result-text">'+(s.result?.dataOutcome==="removed"?l.purged:l.kept)+'</p><p class="thanks">'+l.thanks+'</p>';
      f.innerHTML=spacer+btn("close",l.close,"primary");$("close").onclick=closeOrReset;
    }else if(stage==="reboot"){
      c.innerHTML='<div class="result-icon neutral">'+clockIcon+'</div><h1>'+l.restartTitle+'</h1><p>'+l.restartText+'</p>';
      f.innerHTML=spacer+btn("close",l.close,"primary");$("close").onclick=closeOrReset;
    }else if(stage==="loading"){
      c.innerHTML='<h1>'+l.loading+'</h1>';f.innerHTML="";
    }else{
      c.innerHTML='<div class="result-icon errorIcon">'+alertIcon+'</div><h1 class="narrow">'+l.errorTitle+'</h1><p id="error" class="alert" role="alert"></p>';
      f.innerHTML=btn("close",l.close)+spacer+(stage==="blocked"?btn("retry",l.retry,"primary"):"");
      $("close").onclick=closeOrReset;if(stage==="blocked")$("retry").onclick=()=>void session.retry();
    }
    showClip(stage);void c.offsetWidth;c.style.animation="enter .23s ease both";
  }
  if(s.stage==="options"){
    $("purge").checked=s.purge;
    $("keepNote").textContent=!s.canPurge?l.purgeUnavailable:s.purge?l.reviewData:l.keepNote;
    msg("notice",s.notice,l);
  }
  if(s.stage==="progress"){
    const p=s.percent;$("pct").textContent=p===null?"—":p+"%";$("track").classList.toggle("indeterminate",p===null);
    if(p===null){$("track").removeAttribute("aria-valuenow");$("fill").style.width="30%"}
    else{$("track").setAttribute("aria-valuenow",String(p));$("fill").style.width=p+"%"}
    $("phaseText").textContent=s.cancelPending?l.cancelling:l.statuses[Math.max(0,PHASES.indexOf(s.phase))];
    $("cancelHint").textContent=s.cancellable||s.cancelPending?l.cancelSafe:l.cannotCancel;$("cancel").disabled=!s.cancellable||s.cancelPending;
  }
  msg("error",s.error,l);
}
$("windowClose").onclick=()=>void closeOrReset();
$("restart").onclick=()=>{if(session.state.stage!=="progress")void closeOrReset()};
session.subscribe(render);void session.initialize();
