import {MESSAGES} from "./messages.mjs";
import {DEFAULT_LOCALE,SUPPORTED_LOCALES,resolveAppLocale,changeAppLocale} from "./locale.mjs";
import {InstallerSession,PHASES} from "./session.mjs";
import {createDemoAdapter} from "./adapter-demo.mjs";
import {createHostAdapter} from "./adapter-host.mjs";

const $=id=>document.getElementById(id);
const mode=new URL(location.href).searchParams.get("mode")==="host" || globalThis.mochyInstallerBridge!=null ? "host" : "demo";
const adapter=mode==="host"?createHostAdapter(globalThis.mochyInstallerBridge):createDemoAdapter();
const session=new InstallerSession(adapter);
const systemReduced=matchMedia("(prefers-reduced-motion: reduce)").matches;
const reduced=mode!=="host" && systemReduced;
let renderKey="",clipKey="",activeVideo=-1,clipGen=0,confettiRAF=0,settingsPreview=false,appLocale=DEFAULT_LOCALE;
const clips={
 language:"greet-loop.mp4",setup:"setup-loop.mp4",progress:"progress-loop.mp4",finish:"finish.mp4",
 loading:"greet-loop.mp4",initError:"setup-loop.mp4",error:"setup-loop.mp4",settings:"greet-loop.mp4"
};
const globe='<svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.4"><circle cx="10" cy="10" r="8.5"/><ellipse cx="10" cy="10" rx="4" ry="8.5"/><path d="M1.5 10h17"/></svg>';
const folder='<svg width="22" height="20" viewBox="0 0 22 20" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M1 5V3h7l3 3h10v11H1z" stroke-linejoin="round"/></svg>';
const check='<svg viewBox="0 0 32 32" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 17 7 7L27 8"/></svg>';
const alertIcon='<svg viewBox="0 0 32 32" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M16 7v13m0 5v.2"/></svg>';
const spacer='<span class="spacer"></span>';
function btn(id,label,primary=false){return '<button type="button" id="'+id+'" class="btn'+(primary?' primary':'')+'">'+label+'</button>'}
function selectMarkup(l,locale){return '<label class="fieldLabel" for="language">'+l.appLanguage+'</label><div class="field">'+globe+'<select id="language">'+SUPPORTED_LOCALES.map(({code,name})=>'<option lang="'+code+'" value="'+code+'"'+(code===locale?' selected':'')+'>'+name+'</option>').join("")+'</select></div>'}
function showClip(stage){
  if(reduced)return;
  const key=clips[stage]??clips.language;if(clipKey===key)return;clipKey=key;
  const gen=++clipGen,videos=[$("mascotA"),$("mascotB")],next=activeVideo<0?0:1-activeVideo,v=videos[next];
  const previous=activeVideo>=0?videos[activeVideo]:null;
  v.loop=stage!=="finish";v.muted=true;
  const reveal=()=>{
    if(gen!==clipGen)return;
    v.play().catch(()=>{});
    v.classList.add("visible");previous?.classList.remove("visible");activeVideo=next;
    if(previous)setTimeout(()=>{if(videos[activeVideo]!==previous)previous.pause()},220);
  };
  v.onloadeddata=reveal;v.onerror=()=>{ /* Poster remains visible; do not block installation. */ };
  v.src="assets/mascot/"+key;v.load();
}
function clearConfetti(){
  cancelAnimationFrame(confettiRAF);const c=$("confetti");c.getContext("2d").clearRect(0,0,c.width,c.height);
}
function celebrate(){
  clearConfetti();if(systemReduced)return;
  const canvas=$("confetti"),ctx=canvas.getContext("2d"),w=canvas.clientWidth,h=canvas.clientHeight;
  canvas.width=w*devicePixelRatio;canvas.height=h*devicePixelRatio;ctx.scale(devicePixelRatio,devicePixelRatio);
  const colors=["#d0d7d1","#bdc9cf","#9fbdb9","#c4c9b4"];
  const parts=Array.from({length:56},()=>({x:w*(.4+.5*Math.random()),vx:70*(Math.random()-.65),vy:240+130*Math.random(),d:Math.random()*.65,s:3+3*Math.random(),a:Math.random()*6,spin:(Math.random()-.5)*9,col:colors[Math.floor(Math.random()*4)]}));
  const start=performance.now();
  function tick(now){
    if(settingsPreview||session.state.stage!=="finish")return;
    const t=(now-start)/1000;ctx.clearRect(0,0,w,h);
    for(const p of parts){
      const z=t-p.d;if(z<0)continue;const y=h+15-p.vy*z+95*z*z;if(y<0||y>h+10)continue;
      ctx.save();ctx.translate(p.x+p.vx*z,y);ctx.rotate(p.a+p.spin*z);ctx.fillStyle=p.col;
      ctx.fillRect(-p.s/2,-p.s/3,p.s*Math.max(.2,Math.abs(Math.cos(p.spin*z))),p.s*.7);ctx.restore();
    }
    if(t<4)confettiRAF=requestAnimationFrame(tick);else clearConfetti();
  }
  confettiRAF=requestAnimationFrame(tick);
}
function resetDemo(){settingsPreview=false;renderKey="";clearConfetti();void session.initialize()}
async function closeWindow(){
  if(session.state.stage==="progress"){session.cancel();return}
  if(mode==="demo")resetDemo();else try{await session.close()}catch{}
}
async function openApp(){
  if(!(await session.launch()))return;
  if(mode==="demo"){
    appLocale=resolveAppLocale(null,session.state.result?.localeApplied??session.state.locale);
    settingsPreview=true;renderKey="";render(session.state);
  }
}
function showMessage(id,key,l){
  const e=$(id);if(e){e.textContent=key?(l[key]??l.installError):"";e.hidden=!key}
}
function render(s){
  const stage=settingsPreview?"settings":s.stage, locale=settingsPreview?appLocale:s.locale, l=MESSAGES[locale]??MESSAGES.en;
  document.documentElement.lang=locale;document.title="Mochy Desktop — "+(stage==="settings"?l.settings:l.installer);
  $("titleLabel").textContent=stage==="settings"?l.settings:l.installer;
  $("windowClose").setAttribute("aria-label",l.close);$("windowClose").title=l.close;
  $("windowClose").disabled=stage==="progress"&&(!s.cancellable||s.cancelPending);
  $("meta").hidden=mode==="host";$("demo").textContent=l.demo;$("restart").textContent=l.restart;
  $("restart").disabled=stage==="progress";
  const key=stage+"|"+locale;
  if(renderKey!==key){
    const previousStage=renderKey.split("|")[0];renderKey=key;
    const i=["language","setup","progress","finish"].indexOf(stage);
    $("steps").style.display=i>=0?"grid":"none";
    $("steps").innerHTML=i<0?"":l.steps.map((x,j)=>'<div class="step '+(j===i?'active':j<i?'passed':'')+'"'+(j===i?' aria-current="step"':'')+'><i></i>'+x+'</div>').join("");
    const c=$("content"),f=$("footer");c.className="content";c.style.animation="none";
    if(stage==="language"){
      c.innerHTML='<h1>'+l.choose+'</h1><p>'+l.choose1+'</p><p>'+l.choose2+'</p>'+selectMarkup(l,locale);
      f.innerHTML=btn("cancel",l.cancel)+spacer+btn("next",l.next,true);
      $("language").onchange=e=>{session.setLocale(e.target.value);$("language")?.focus()};
      $("next").onclick=()=>session.continue();$("cancel").onclick=closeWindow;
    }else if(stage==="setup"){
      c.innerHTML='<h1>'+l.installTitle+'</h1><p>'+l.ready+'</p><label class="fieldLabel pathLabel" for="path">'+l.location+'</label><div class="field">'+folder+'<input type="text" id="path" autocomplete="off"></div><label class="checkRow"><input type="checkbox" id="shortcut">'+l.shortcut+'</label><p>'+l.startMenu+'</p><p id="notice" class="notice" role="status" hidden></p><p id="error" class="alert" role="alert" hidden></p>';
      f.innerHTML=btn("back",l.back)+spacer+btn("cancel",l.cancel)+btn("install",l.install,true);
      $("path").value=s.installDir;$("shortcut").checked=s.desktopShortcut;
      $("path").oninput=e=>session.setInstallDir(e.target.value);$("shortcut").onchange=e=>session.setDesktopShortcut(e.target.checked);
      $("back").onclick=()=>session.back();$("cancel").onclick=closeWindow;$("install").onclick=()=>void session.start();
    }else if(stage==="progress"){
      c.innerHTML='<h1>'+l.progressTitle+'</h1><p>'+l.wait+'</p><div id="pct" class="percent">—</div><div class="track" role="progressbar" aria-label="'+l.progressTitle+'" aria-valuemin="0" aria-valuemax="100" id="track"><div class="fill" id="fill"></div></div><p class="status" id="status"></p><p class="hint">'+l.canCancel+'</p><p id="error" class="alert" role="alert" hidden></p>';
      f.innerHTML=spacer+btn("cancel",l.cancel);$("cancel").onclick=()=>session.cancel();
    }else if(stage==="finish"){
      c.classList.add("success");
      c.innerHTML='<div class="doneIcon">'+check+'</div><h1>'+l.done+'</h1><p>'+l.success+'</p><p>'+l.listen+'</p><p id="error" class="alert" role="alert" hidden></p>';
      f.innerHTML=btn("close",l.close)+spacer+btn("open",l.open,true);
      $("close").onclick=closeWindow;$("open").onclick=()=>void openApp();
    }else if(stage==="settings"){
      c.innerHTML='<h1 class="settingsTop">'+l.settings+'</h1><p>'+l.settingNote+'</p>'+selectMarkup(l,locale)+'<p id="error" class="alert" role="alert" hidden></p>';
      f.innerHTML=spacer+btn("restartIn",l.restart);$("restartIn").onclick=resetDemo;
      $("language").onchange=async e=>{
        try{
          await changeAppLocale(e.target.value,{
            writePreference:async value=>{try{localStorage.setItem("mochy.desktop.preview.locale",value)}catch{}},
            applyLocale:async value=>{appLocale=value;render(s)}
          });$("language")?.focus();
        }catch{showMessage("error","settingsSaveError",l)}
      };
    }else if(stage==="loading"){
      c.innerHTML='<h1>'+l.loading+'</h1>';f.innerHTML="";
    }else{
      c.innerHTML='<div class="doneIcon errorIcon">'+alertIcon+'</div><h1>'+l.errorTitle+'</h1><p id="error" class="alert" role="alert"></p>';
      f.innerHTML=btn("close",l.close)+spacer+btn("retry",l.retry,true);
      $("close").onclick=closeWindow;$("retry").onclick=()=>void session.retry();
    }
    showClip(stage);
    if(stage==="finish"&&previousStage!=="finish")celebrate();
    if(stage!=="finish")clearConfetti();
    void c.offsetWidth;c.style.animation="enter .23s ease both";
  }
  showMessage("error",s.error,l);showMessage("notice",s.notice,l);
  if(stage==="progress"){
    const p=s.percent;
    $("pct").textContent=p===null?"—":p+"%";$("track").classList.toggle("indeterminate",p===null);
    if(p===null){$("track").removeAttribute("aria-valuenow");$("fill").style.width="30%"}
    else{$("track").setAttribute("aria-valuenow",String(p));$("fill").style.width=p+"%"}
    $("status").textContent=s.cancelPending?l.cancelling:l.statuses[Math.max(0,PHASES.indexOf(s.phase))];
    $("cancel").disabled=!s.cancellable||s.cancelPending;
  }
  if(stage==="finish")$("open").disabled=s.launched;
  if(stage==="error"&&$("retry"))$("retry").hidden=s.error==="rollbackFailed";
}
$("windowClose").onclick=()=>void closeWindow();
$("restart").onclick=()=>{if(session.state.stage!=="progress")resetDemo()};
session.subscribe(render);
void session.initialize();
