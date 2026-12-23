const $=id=>document.getElementById(id);
const PIN_ANGLE_SVG='<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" fill="currentColor" class="bi bi-pin-angle" viewBox="0 0 16 16" aria-hidden="true"><path d="M9.828.722a.5.5 0 0 1 .354.146l4.95 4.95a.5.5 0 0 1 0 .707c-.48.48-1.072.588-1.503.588-.177 0-.335-.018-.46-.039l-3.134 3.134a6 6 0 0 1 .16 1.013c.046.702-.032 1.687-.72 2.375a.5.5 0 0 1-.707 0l-2.829-2.828-3.182 3.182c-.195.195-1.219.902-1.414.707s.512-1.22.707-1.414l3.182-3.182-2.828-2.829a.5.5 0 0 1 0-.707c.688-.688 1.673-.767 2.375-.72a6 6 0 0 1 1.013.16l3.134-3.133a3 3 0 0 1-.04-.461c0-.43.108-1.022.589-1.503a.5.5 0 0 1 .353-.146m.122 2.112v-.002zm0-.002v.002a.5.5 0 0 1-.122.51L6.293 6.878a.5.5 0 0 1-.511.12H5.78l-.014-.004a5 5 0 0 0-.288-.076 5 5 0 0 0-.765-.116c-.422-.028-.836.008-1.175.15l5.51 5.509c.141-.34.177-.753.149-1.175a5 5 0 0 0-.192-1.054l-.004-.013v-.001a.5.5 0 0 1 .12-.512l3.536-3.535a.5.5 0 0 1 .532-.115l.096.022c.087.017.208.034.344.034q.172.002.343-.04L9.927 2.028q-.042.172-.04.343a1.8 1.8 0 0 0 .062.46z"/></svg>';
const PAUSE_SVG='<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" fill="currentColor" class="bi bi-pause" viewBox="0 0 16 16" aria-hidden="true"><path d="M6 3.5a.5.5 0 0 1 .5.5v8a.5.5 0 0 1-1 0V4a.5.5 0 0 1 .5-.5m4 0a.5.5 0 0 1 .5.5v8a.5.5 0 0 1-1 0V4a.5.5 0 0 1 .5-.5"/></svg>';
const PLAY_SVG='<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" fill="currentColor" class="bi bi-play" viewBox="0 0 16 16" aria-hidden="true"><path d="M10.804 8 5 4.633v6.734zm.792-.696a.802.802 0 0 1 0 1.392l-6.363 3.692C4.713 12.69 4 12.345 4 11.692V4.308c0-.653.713-.998 1.233-.696z"/></svg>';
const GEAR_SVG='<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" fill="currentColor" class="bi bi-gear" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 4.754a3.246 3.246 0 1 0 0 6.492 3.246 3.246 0 0 0 0-6.492M5.754 8a2.246 2.246 0 1 1 4.492 0 2.246 2.246 0 0 1-4.492 0"/><path d="M9.796 1.343c-.527-1.79-3.065-1.79-3.592 0l-.094.319a.873.873 0 0 1-1.255.52l-.292-.16c-1.64-.892-3.433.902-2.54 2.541l.159.292a.873.873 0 0 1-.52 1.255l-.319.094c-1.79.527-1.79 3.065 0 3.592l.319.094a.873.873 0 0 1 .52 1.255l-.16.292c-.892 1.64.901 3.434 2.541 2.54l.292-.159a.873.873 0 0 1 1.255.52l.094.319c.527 1.79 3.065 1.79 3.592 0l.094-.319a.873.873 0 0 1 1.255-.52l.292.16c1.64.893 3.434-.902 2.54-2.541l-.159-.292a.873.873 0 0 1 .52-1.255l.319-.094c1.79-.527 1.79-3.065 0-3.592l-.319-.094a.873.873 0 0 1-.52-1.255l.16-.292c.893-1.64-.902-3.433-2.541-2.54l-.292.159a.873.873 0 0 1-1.255-.52zm-2.633.283c.246-.835 1.428-.835 1.674 0l.094.319a1.873 1.873 0 0 0 2.693 1.115l.291-.16c.764-.415 1.6.42 1.184 1.185l-.159.292a1.873 1.873 0 0 0 1.116 2.692l.318.094c.835.246.835 1.428 0 1.674l-.319.094a1.873 1.873 0 0 0-1.115 2.693l.16.291c.415.764-.42 1.6-1.185 1.184l-.291-.159a1.873 1.873 0 0 0-2.693 1.116l-.094.318c-.246.835-1.428.835-1.674 0l-.094-.319a1.873 1.873 0 0 0-2.692-1.115l-.292.16c-.764.415-1.6-.42-1.184-1.185l.159-.291A1.873 1.873 0 0 0 1.945 8.93l-.319-.094c-.835-.246-.835-1.428 0-1.674l.319-.094A1.873 1.873 0 0 0 3.06 4.377l-.16-.292c-.415-.764.42-1.6 1.185-1.184l.292.159a1.873 1.873 0 0 0 2.692-1.115z"/></svg>';
const FULLSCREEN_SVG='<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" fill="currentColor" class="bi bi-fullscreen" viewBox="0 0 16 16" aria-hidden="true"><path d="M1.5 1a.5.5 0 0 0-.5.5v4a.5.5 0 0 1-1 0v-4A1.5 1.5 0 0 1 1.5 0h4a.5.5 0 0 1 0 1zM10 .5a.5.5 0 0 1 .5-.5h4A1.5 1.5 0 0 1 16 1.5v4a.5.5 0 0 1-1 0v-4a.5.5 0 0 0-.5-.5h-4a.5.5 0 0 1-.5-.5M.5 10a.5.5 0 0 1 .5.5v4a.5.5 0 0 0 .5.5h4a.5.5 0 0 1 0 1h-4A1.5 1.5 0 0 1 0 14.5v-4a.5.5 0 0 1 .5-.5m15 0a.5.5 0 0 1 .5.5v4a1.5 1.5 0 0 1-1.5 1.5h-4a.5.5 0 0 1 0-1h4a.5.5 0 0 0 .5-.5v-4a.5.5 0 0 1 .5-.5"/></svg>';
const FULLSCREEN_EXIT_SVG='<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" fill="currentColor" class="bi bi-fullscreen-exit" viewBox="0 0 16 16" aria-hidden="true"><path d="M5.5 0a.5.5 0 0 1 .5.5v4A1.5 1.5 0 0 1 4.5 6h-4a.5.5 0 0 1 0-1h4a.5.5 0 0 0 .5-.5v-4a.5.5 0 0 1 .5-.5m5 0a.5.5 0 0 1 .5.5v4a.5.5 0 0 0 .5.5h4a.5.5 0 0 1 0 1h-4A1.5 1.5 0 0 1 10 4.5v-4a.5.5 0 0 1 .5-.5M0 10.5a.5.5 0 0 1 .5-.5h4A1.5 1.5 0 0 1 6 11.5v4a.5.5 0 0 1-1 0v-4a.5.5 0 0 0-.5-.5h-4a.5.5 0 0 1-.5-.5m10 1a1.5 1.5 0 0 1 1.5-1.5h4a.5.5 0 0 1 0 1h-4a.5.5 0 0 0-.5.5v4a.5.5 0 0 1-1 0z"/></svg>';
const CLOSE_SVG='<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" fill="currentColor" class="bi bi-x-lg" viewBox="0 0 16 16" aria-hidden="true"><path d="M2.146 2.854a.5.5 0 1 1 .708-.708L8 7.293l5.146-5.147a.5.5 0 0 1 .708.708L8.707 8l5.147 5.146a.5.5 0 0 1-.708.708L8 8.707l-5.146 5.147a.5.5 0 0 1-.708-.708L7.293 8z"/></svg>';
const MCP_FOLDER_ID='mcp-catalog';
const MCP_FOLDER_SVG='<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" fill="currentColor" class="bi bi-folder" viewBox="0 0 16 16"><path d="M.54 3.87.5 3a2 2 0 0 1 2-2h3.672a2 2 0 0 1 1.414.586l.828.828A2 2 0 0 0 9.828 3h3.982a2 2 0 0 1 1.992 2.181l-.637 7A2 2 0 0 1 13.174 14H2.826a2 2 0 0 1-1.991-1.819l-.637-7a2 2 0 0 1 .342-1.31zM2.19 4a1 1 0 0 0-.996 1.09l.637 7a1 1 0 0 0 .995.91h10.348a1 1 0 0 0 .995-.91l.637-7A1 1 0 0 0 13.81 4zm4.69-1.707A1 1 0 0 0 6.172 2H2.5a1 1 0 0 0-1 .981l.006.139q.323-.119.684-.12h5.396z"/></svg>';
const CARET_DOWN_SVG='<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" fill="currentColor" class="bi bi-caret-down-fill" viewBox="0 0 16 16"><path d="M7.247 11.14 2.451 5.658C1.885 5.013 2.345 4 3.204 4h9.592a1 1 0 0 1 .753 1.659l-4.796 5.48a1 1 0 0 1-1.506 0z"/></svg>';
const CARET_RIGHT_SVG='<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" fill="currentColor" class="bi bi-caret-right-fill" viewBox="0 0 16 16"><path d="m12.14 8.753-5.482 4.796c-.646.566-1.658.106-1.658-.753V3.204a1 1 0 0 1 1.659-.753l5.48 4.796a1 1 0 0 1 0 1.506z"/></svg>';
// HiDPI guest panels: QEMU virtio-vga reports scale=1 with a panel-sized
// framebuffer (e.g. 3024x1900), so 1 CSS px would be one device px and the UI
// looks tiny. Browsers on Retina report devicePixelRatio=2 and are left alone.
function applyDisplayScale(){
  const needsScale=window.devicePixelRatio===1&&window.innerWidth>=2400;
  document.documentElement.style.zoom=needsScale?'2':'';
}
applyDisplayScale();
window.addEventListener('resize',applyDisplayScale);
function el(tag,cls,text){const e=document.createElement(tag);if(cls)e.className=cls;if(text!==undefined)e.textContent=text;return e}
function stat(k,v,cls){const r=el('div','stat');r.append(el('span','k',k),el('span','v'+(cls?' '+cls:''),v));return r}
function row(name,state){const r=el('div','row');const l=el('span');const d=el('span','dot '+(state||''));l.append(d,el('span','',name));r.append(l,el('span','pill',state||'?'));return r}
function show(id,node){const n=$(id);n.replaceChildren(node)}
function errText(e){return 'error: '+e}
function contextWindowExceeded(message){
  const text=String(message||'').toLowerCase();
  if(text.indexOf('context window exceeded')>=0)return true;
  return text.indexOf('context')>=0&&(
    text.indexOf('exceed')>=0||text.indexOf('maximum')>=0||
    text.indexOf('length')>=0||text.indexOf('too long')>=0||
    text.indexOf('too many tokens')>=0
  );
}

// ---------- first boot screen ----------
// The desktop is revealed only after harnessd reports ready, the local model
// self-test passed, model profiles (local + configured cloud) are loaded and
// the default agent is running. Until then the branded splash stays on screen.
const BOOT_CORE_SERVICES=['llama-server','llmgw','toold','harnessui-broker','harnessui'];
let bootDone=false;
let bootRetryTimer=null;
let bootLastPct=0;
let bootLastError='';

function bootChecks(d){
  const h=(d&&d.harness&&!d.harness.error)?d.harness:{};
  const services=Array.isArray(h.services)?h.services:[];
  const servicesReady=!services.length||BOOT_CORE_SERVICES.every(name=>{
    const svc=services.find(item=>item&&item.name===name);
    return !svc||svc.state==='running';
  });
  const harnessReady=h.ready===true;
  const localReady=!!(h.llm&&h.llm.ready===true);
  const models=(d&&d.models&&!d.models.error)?d.models:{};
  const profiles=Array.isArray(models.profiles)?models.profiles:[];
  const profileErrors=Array.isArray(models.profiles_error)?models.profiles_error:[];
  const localProfiles=profiles.filter(item=>item&&(item.kind==='local'||item.protocol==='local'));
  const cloudProfiles=profiles.filter(item=>item&&!(item.kind==='local'||item.protocol==='local'));
  const localFiles=Array.isArray(models.local_models)?models.local_models:[];
  const activeProfile=profiles.find(item=>item&&item.name===models.active)||profiles[0]||null;
  const localProfileReady=localProfiles.length===0||localReady||localFiles.length>0;
  const activeReady=!activeProfile||((activeProfile.kind==='local'||activeProfile.protocol==='local')
    ?(localReady||localFiles.length>0)
    :activeProfile.key_present===true);
  const profilesReady=profiles.length>0&&profileErrors.length===0&&localProfileReady&&activeReady;
  const cloudReady=cloudProfiles.length===0||cloudProfiles.some(item=>item&&item.key_present===true);
  const steps=[
    {weight:10,ok:harnessReady,label:I18N.t('Запуск harnessd…')},
    {weight:15,ok:servicesReady,label:I18N.t('Запуск сервисов…')},
    {weight:30,ok:localReady,label:I18N.t('Загрузка локальной модели…')},
    {weight:15,ok:profilesReady,label:I18N.t('Загрузка профилей моделей…')},
    {weight:15,ok:cloudReady,label:I18N.t('Проверка облачной модели…')}
  ];
  const pending=steps.find(step=>!step.ok);
  const ready=!pending;
  const totalWeight=steps.reduce((sum,step)=>sum+step.weight,0)||1;
  const pct=steps.reduce((sum,step)=>sum+(step.ok?step.weight:0),0)/totalWeight*100;
  return {
    ready,pct,
    status:ready?I18N.t('Система готова'):pending.label,
    localReady,cloudReady,profilesReady,
    modelName:(h.model&&h.model.name)||'local model',
    cloudName:(cloudProfiles[0]&&cloudProfiles[0].name)||'cloud model',
    error:(h.llm&&h.llm.last_error)||''
  };
}

function applyBootSplash(pct,status,meta,barTitle){
  const fill=$('bootBarFill'), bar=$('bootBar'), percent=$('bootPercent'), text=$('bootStatus'), metaNode=$('bootMeta');
  const clamped=Math.max(0,Math.min(100,Math.round(pct||0)));
  if(fill)fill.style.width=clamped+'%';
  if(bar)bar.setAttribute('aria-valuenow',String(clamped));
  if(percent)percent.textContent=clamped+'%';
  if(text)text.textContent=status;
  if(metaNode&&meta)metaNode.textContent=meta;
  if(bar&&barTitle)bar.title=barTitle;
  bootLastPct=clamped;
}

function finishBoot(){
  if(bootDone)return;
  bootDone=true;
  if(bootRetryTimer){clearTimeout(bootRetryTimer);bootRetryTimer=null;}
  const splash=$('bootSplash');
  if(splash)splash.hidden=true;
  document.body.dataset.boot='ready';
  layoutDesktopWindows();
  try{loadSessions();}catch(_){/* reloaded after the splash */ }
}

function scheduleBootRetry(){
  if(bootDone||bootRetryTimer)return;
  bootRetryTimer=setTimeout(()=>{
    bootRetryTimer=null;
    if(!bootDone)load();
  },1500);
}

function updateBootSplash(d,error){
  if(bootDone)return;
  const splash=$('bootSplash');
  if(!splash)return;
  if(error){
    const message=String(error&&error.message||error);
    bootLastError=message;
    applyBootSplash(bootLastPct,I18N.t('Нет связи с harnessd — повторяем…'),null,message);
    scheduleBootRetry();
    return;
  }
  if(!d){
    applyBootSplash(0,I18N.t('Подключение к harnessd…'),null,'');
    scheduleBootRetry();
    return;
  }
  bootLastError='';
  const checks=bootChecks(d);
  const meta=['kernel 7.1.8','slot A',checks.modelName,checks.cloudName,'audit OK'].join(' · ');
  const status=checks.status+(checks.error?' · '+checks.error:'');
  applyBootSplash(checks.pct,status,meta,checks.error||status);
  if(checks.ready)finishBoot();
  else scheduleBootRetry();
}

let statusLoadController=null;
let statusLoadQueued=false;
async function load(){
 // Never pile status requests on top of each other while harnessd is still
 // starting: one in-flight GET with a hard deadline is enough, later callers
 // are coalesced into one follow-up refresh. Promise.race is deliberate: some
 // WebViews ignore AbortSignal while a response is pending, and the splash
 // must still move to the retry state at the deadline.
 if(statusLoadController){statusLoadQueued=true;return;}
 if(bootRetryTimer){clearTimeout(bootRetryTimer);bootRetryTimer=null;}
 let controller=null;
 try{if(typeof AbortController==='function')controller=new AbortController();}catch(_){/* older WebView */}
 let deadline=null;
 const timeoutPromise=new Promise((_,reject)=>{
  deadline=setTimeout(()=>{
   try{if(controller)controller.abort();}catch(_){/* ignore */}
   const error=new Error('timeout');error.name='TimeoutError';
   reject(error);
  },4000);
 });
 statusLoadController=controller||true;
 try{
  const opts={cache:'no-store'};
  if(controller)opts.signal=controller.signal;
  const request=fetch('/api/status?t='+Date.now(),opts).then(async r=>{
   if(!r.ok)throw new Error('http '+r.status);
   return await r.json();
  });
  const d=await Promise.race([request,timeoutPromise]);
  lastKey=stableKey(d);
  render(d);
  loadGrants();
 }catch(e){
  $('health').textContent='health: error'; const rh=$('railHealth'); if(rh)rh.textContent='health: error';
  $('runtime').replaceChildren(el('span','err',errText(e)));
  const reason=e&&(e.name==='AbortError'||e.name==='TimeoutError')?new Error('timeout'):e;
  updateBootSplash(null,reason);
 }finally{
  clearTimeout(deadline);
  statusLoadController=null;
  if(statusLoadQueued){
   statusLoadQueued=false;
   load();
  }
 }
}
// The status stream ticks about once a second. Re-rendering every tick replaced
// the DOM under the pointer, so buttons in the cards were impossible to click.
// Render only when something meaningful changed, and keep the uptime live.
let lastKey='';
let renderTimer=null;
let pendingStatus=null;
// Keep the last good slices so a transient broker RPC error does not blank the
// system/model panels with '?' and '—' while a chat generation is running.
const lastGood={};
let lastConfig=null;
let lastStatus=null;
const appWidgets=new Map();
// Right-dock widgets are opt-in: only applications pinned by the operator are
// rendered as compact widgets. The application window itself always mounts
// its own A2UI surface from the manifest.
const PINNED_WIDGETS_KEY='harnessui.pinned.widgets';
const pinnedWidgets=new Set();
try{
  const stored=JSON.parse(localStorage.getItem(PINNED_WIDGETS_KEY)||'[]');
  if(Array.isArray(stored))for(const id of stored)if(typeof id==='string'&&/^[A-Za-z0-9_.-]{1,128}$/.test(id))pinnedWidgets.add(id);
}catch(_){/* storage disabled */}
function savePinnedWidgets(){
  try{localStorage.setItem(PINNED_WIDGETS_KEY,JSON.stringify([...pinnedWidgets]));}catch(_){/* ignore */}
}
function widgetPinned(id){return pinnedWidgets.has(id);}
function stableKey(d){
  try{
    const copy=JSON.parse(JSON.stringify(d));
    const scrub=node=>{
      if(!node||typeof node!=='object')return;
      for(const k of Object.keys(node)){
        if(k==='uptime_s'||k==='updated_ms'||k==='sample')node[k]=0;
        else scrub(node[k]);
      }
    };
    scrub(copy);
    return JSON.stringify(copy);
  }catch(e){return String(Math.random())}
}
function scheduleRender(d){
  pendingStatus=d;
  if(renderTimer)return;
  renderTimer=setTimeout(()=>{
    renderTimer=null;
    const next=pendingStatus; pendingStatus=null; if(!next)return;
    const key=stableKey(next);
    if(key===lastKey){const u=$('uptime'); if(u&&next.harness)u.textContent=(next.harness.uptime_s??0)+' s'; return;}
    lastKey=key;
    render(next);
  },500);
}
function statusHarness(){
  const d=lastStatus&&lastStatus.harness&&!lastStatus.harness.error?lastStatus.harness:(lastGood.harness||{});
  return d;
}
function statusModels(){
  const d=lastStatus&&lastStatus.models&&!lastStatus.models.error?lastStatus.models:(lastGood.models||{});
  return d;
}
function agentResolution(agentId){
  const h=statusHarness();
  return ((h.model_resolutions)||[]).find(r=>r&&r.agent===agentId)||null;
}
function agentModelRecord(agentId){
  const h=statusHarness();
  return ((h.agent_models)||[]).find(r=>r&&r.agent===agentId)||null;
}
function agentDefaultModel(agentId){
  const res=agentResolution(agentId);
  const record=agentModelRecord(agentId);
  return (res&&(res.default_profile||res.profile))||(record&&(record.default_model||record.manifest_profile))||'';
}
function availableModelProfiles(agentId,models){
  const m=models||statusModels();
  let profiles=(m.profiles||[]).slice();
  const record=agentModelRecord(agentId);
  const allowedList=(record&&Array.isArray(record.allowed_profiles)&&record.allowed_profiles.length)
    ?record.allowed_profiles
    :null;
  if(allowedList){
    const allowed=new Set(allowedList);
    const filtered=profiles.filter(p=>allowed.has(p.name));
    if(filtered.length)profiles=filtered;
  }
  const localAllowed=!allowedList||allowedList.includes('local');
  if(localAllowed){
    (m.local_models||[]).forEach(file=>{
      if(file.active)return;
      const name=file.display_name||String(file.name||'').replace(/\.gguf$/,'');
      profiles.push({
        name:'local-file:'+file.name,
        value:'local-file:'+file.name,
        type:'local',
        display_name:name,
        file:file.name,
        data_egress:false
      });
    });
  }
  return profiles;
}
function modelType(profile){
  if(profile&&profile.type)return profile.type;
  const protocol=String((profile&&(profile.protocol||profile.kind))||'');
  if(protocol==='local')return 'local';
  if(protocol==='dmr')return 'dmr';
  return 'cloud';
}
function modelDisplayName(profile){
  if(profile&&profile.name==='local'){
    const hm=lastStatus&&lastStatus.harness&&lastStatus.harness.model;
    if(hm&&hm.name)return hm.name+' (local)';
  }
  return (profile&&(profile.display_name||profile.name)?(profile.display_name||profile.name):'?')+' ('+modelType(profile)+')';
}
function fillModelSelect(select,profiles,selected,disabled,title){
  if(!select)return;
  const shown=profiles.slice();
  if(selected&&!shown.some(p=>p.name===selected))shown.push({name:selected,data_egress:false});
  const sig=JSON.stringify([shown.map(p=>[p.value||p.name,modelType(p)]),selected,disabled,title||'']);
  if(select.dataset.sig!==sig){
    select.replaceChildren();
    shown.forEach(profile=>{
      const option=el('option',null,modelDisplayName(profile));
      option.value=profile.value||profile.name; select.append(option);
    });
    if(!shown.length){const option=el('option',null,I18N.t('модели не заданы'));option.value='';select.append(option);}
    select.dataset.sig=sig;
  }
  select.value=selected||'';
  select.disabled=!!disabled||!shown.length;
  select.title=title||'';
}
function syncComposerModels(m){
  const select=$('composerModel'); if(!select)return;
  const agentId=(typeof defaultAssistantId==='function')?defaultAssistantId():'a-assistant';
  const models=(m&&m.profiles)?m:(lastStatus&&lastStatus.models)||lastGood.models||{};
  const profiles=availableModelProfiles(agentId,models);
  const selected=(chatState&&chatState.model)||agentDefaultModel(agentId)||'';
  const source=chatState&&chatState.modelSource;
  const prefix=source==='user'?I18N.t('Модель сессии: '):I18N.t('Модель по умолчанию агента: ');
  fillModelSelect(select,profiles,selected,!!(chatState&&chatState.controller),prefix+(selected||'—'));
}
async function ensureChatSession(){
  if(chatState.thread)return {session:chatState.thread,profile:chatState.model,source:chatState.modelSource||'agent_default'};
  const agent=defaultAssistantId();
  const r=await fetch('/api/sessions/create',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({agent})});
  const text=await r.text(); let data={}; try{data=JSON.parse(text)}catch(_){}
  if(!r.ok)throw new Error(data.error||text);
  chatState.thread=data.session;
  chatState.model=data.profile||agentDefaultModel(agent)||'';
  chatState.modelSource=data.source||'agent_default';
  return data;
}
async function resolveModelChoice(choice){
  if(choice&&choice.startsWith('local-file:')){
    const file=choice.slice('local-file:'.length);
    await postModel({kind:'local',file});
    return 'local';
  }
  return choice;
}
async function setChatSessionModel(profile){
  if(!profile||chatState.controller){syncComposerModels(statusModels());return;}
  try{
    profile=await resolveModelChoice(profile);
    const created=await ensureChatSession();
    if(created.profile!==profile||chatState.model!==profile||chatState.modelSource!=='user'){
      const r=await fetch('/api/sessions/model',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({agent:defaultAssistantId(),session:chatState.thread,profile})});
      const text=await r.text(); let data={}; try{data=JSON.parse(text)}catch(_){}
      if(!r.ok)throw new Error(data.error||text);
      chatState.model=data.profile;
      chatState.modelSource='user';
    }
  }catch(e){banner('err',I18N.t('Не удалось сменить модель сессии: ')+e);}
  syncComposerModels(statusModels());
}
const ACCESS_MODES=[
  {id:'read-only',label:'Только чтение'},
  {id:'workspace',label:'Запись в рабочей области'},
  {id:'full',label:'Полный доступ'}
];
function accessLabel(mode){
  if(mode==='read-only')return I18N.t('Только чтение');
  if(mode==='full')return I18N.t('Полный доступ');
  return I18N.t('Запись в рабочей области');
}
function updateComposerMode(){
  const chip=$('composerMode'), label=$('composerModeLabel'); if(!chip||!label)return;
  label.textContent=accessLabel(chatState.accessMode);
  chip.dataset.mode=chatState.accessMode;
  chip.title=I18N.t('Режим доступа: ')+accessLabel(chatState.accessMode)+' · '+
    (chatState.accessMode==='full'?I18N.t('без подтверждений (sandbox сохраняется)'):
     chatState.accessMode==='workspace'?I18N.t('запись в /work без подтверждения; остальное — approval'):
     I18N.t('только чтение; запись и выполнение запрещены'));
}
function closeAccessMenu(){
  const menu=$('accessMenu'); if(menu)menu.remove();
  const chip=$('composerMode'); if(chip)chip.setAttribute('aria-expanded','false');
}
function openAccessMenu(){
  closeAccessMenu();
  const chip=$('composerMode'); if(!chip)return;
  const menu=el('div','access-menu'); menu.id='accessMenu'; menu.setAttribute('role','menu');
  ACCESS_MODES.forEach(mode=>{
    const item=el('button','access-item'+(mode.id===chatState.accessMode?' is-active':''));
    item.type='button'; item.setAttribute('role','menuitemradio'); item.setAttribute('aria-checked',mode.id===chatState.accessMode?'true':'false');
    item.append(el('span','access-item-label',I18N.t(mode.label)));
    if(mode.id===chatState.accessMode)item.append(el('span','access-check','✓'));
    item.addEventListener('click',()=>setAccessMode(mode.id));
    menu.append(item);
  });
  document.body.append(menu);
  const rect=chip.getBoundingClientRect();
  const height=menu.offsetHeight;
  menu.style.left=Math.max(8,Math.min(rect.left,window.innerWidth-menu.offsetWidth-8))+'px';
  menu.style.top=Math.max(8,rect.top-height-8)+'px';
  chip.setAttribute('aria-expanded','true');
}
async function syncAccess(){
  if(!chatState.thread)return;
  try{
    const r=await fetch('/api/access',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({session:chatState.thread,access:chatState.accessMode})});
    if(!r.ok)throw new Error(await r.text());
  }catch(e){banner('warn',I18N.t('Режим применён локально; сервер ответит при следующем сообщении: ')+e);}
}
async function setAccessMode(mode){
  if(!ACCESS_MODES.some(item=>item.id===mode))return;
  chatState.accessMode=mode;
  try{localStorage.setItem('harnessui.access',mode)}catch(_){}
  updateComposerMode(); closeAccessMenu();
  if(typeof syncWindowComposerControlsAll==='function')syncWindowComposerControlsAll();
  await syncAccess();
}
try{const saved=localStorage.getItem('harnessui.access');if(ACCESS_MODES.some(item=>item.id===saved))chatState.accessMode=saved;}catch(_){}

function updateComposerStats(){
  const box=$('composerStats'); if(!box)return;
  const parts=[I18N.t('шагов: ')+(chatState.steps||0)];
  if(chatState.tokensIn||chatState.tokensOut)parts.push(I18N.t('токены: ')+chatState.tokensIn+'→'+chatState.tokensOut);
  else parts.push(I18N.t('токены: —'));
  if(chatState.thread)parts.push('thread: '+chatState.thread);
  box.textContent=parts.join(' · ');
}
// Session grants ("allow for session"): a chip in the composer shows active
// grants of the current thread; clicking it lists them with a revoke button.
function grantSession(){return chatState.thread||''}
function updateGrantsChip(){
  const chip=$('composerGrants'), label=$('composerGrantsLabel'); if(!chip||!label)return;
  const list=chatState.grants||[];
  const names=[...new Set(list.map(g=>g.tool))];
  chip.hidden=!names.length;
  if(!names.length)return;
  label.textContent=I18N.t('гранты: ')+names.join(', ');
  chip.title=I18N.t('Разрешения для сессии (24 ч): ')+names.join(', ')+I18N.t(' · клик — список и отзыв');
}
async function loadGrants(){
  try{
    const target=grantSession();
    const r=await fetch('/api/grants'+(target?'?session='+encodeURIComponent(target):''),{cache:'no-store'});
    if(!r.ok)return;
    const d=await r.json();
    chatState.grants=Array.isArray(d.grants)?d.grants:[];
  }catch(_){return}
  updateGrantsChip();
}
function grantsPanel(){
  const card=el('div','approval-card');
  const head=el('div','approval-head'); head.append(el('span','','✓'),el('span','',I18N.t('Разрешения для сессии')));
  card.append(head);
  const list=chatState.grants||[];
  if(!list.length)card.append(el('div','muted',I18N.t('активных разрешений нет')));
  list.forEach(g=>{
    const row=el('div','approval-actions');
    const mins=Math.max(0,Math.round((g.expires_in_ms||0)/60000));
    const scope=[g.host?'host '+g.host:'',g.path?'path '+g.path:'',
      g.remaining!=null?I18N.t('осталось ')+g.remaining+I18N.t(' вызовов'):'',
      g.budget!=null?I18N.t('бюджет ')+g.used+'/'+g.budget:''
    ].filter(Boolean).join(' · ');
    row.append(el('div','approval-note mono',String(g.session)+' · '+String(g.tool)+(scope?' · '+scope:'')+I18N.t(' · ещё ')+mins+I18N.t(' мин')));
    const btn=el('button','danger',I18N.t('Отозвать')); btn.type='button';
    btn.addEventListener('click',async()=>{
      btn.disabled=true;
      try{
        const r=await fetch('/api/grants/revoke',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({session:g.session,tool:g.tool})});
        const text=await r.text(); if(!r.ok)throw new Error(text);
        await loadGrants(); grantsPanel();
      }catch(e){banner('err',I18N.t('Не удалось отозвать: ')+e); btn.disabled=false;}
    });
    row.append(btn);
    card.append(row);
  });
  if(list.length){
    const revokeAll=el('button','danger',I18N.t('Отозвать всё')); revokeAll.type='button';
    revokeAll.addEventListener('click',async()=>{
      revokeAll.disabled=true;
      try{
        const sessions=[...new Set(list.map(g=>g.session))];
        for(const session of sessions){
          const r=await fetch('/api/grants/revoke',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({session})});
          if(!r.ok)throw new Error(await r.text());
        }
        await loadGrants(); grantsPanel();
      }catch(e){banner('err',I18N.t('Не удалось отозвать: ')+e); revokeAll.disabled=false;}
    });
    card.append(revokeAll);
  }
  const close=el('button','',I18N.t('Закрыть')); close.type='button';
  close.addEventListener('click',()=>$('approval').replaceChildren());
  card.append(close);
  $('approval').replaceChildren(card);
}
function appError(body,error){
  body.replaceChildren(el('div','a2ui-missing','UI: '+error));
}
function uiActionLabel(value){
  if(value==null)return '—';
  if(typeof value==='string'){
    const text=value.trim();
    if(text.startsWith('{')||text.startsWith('[')){
      try{return uiActionLabel(JSON.parse(text))}catch(_){/* keep text */}
    }
    return value;
  }
  if(typeof value==='object'){
    const pretty=JSON.stringify(value,null,2);
    const summary=value.summary||value.observation;
    return summary?(String(summary)+'\n'+pretty):pretty;
  }
  return String(value);
}
function uiActionSummary(value){
  let parsed=value;
  if(typeof parsed==='string'){
    const text=parsed.trim();
    if(text.startsWith('{')||text.startsWith('[')){
      try{parsed=JSON.parse(text)}catch(_){return text}
    }else return text;
  }
  if(parsed&&typeof parsed==='object'){
    if(parsed.summary)return String(parsed.summary);
    if(parsed.observation)return String(parsed.observation);
    if(parsed.message)return String(parsed.message);
    return 'ok';
  }
  return parsed==null?'ok':String(parsed);
}
function uiSurfaceId(ui){
  const created=(ui.messages||[]).find(m=>m&&m.createSurface);
  return (created&&created.createSurface&&created.createSurface.surfaceId)||'main';
}
function uiDataFromPaths(paths){
  const data={};
  for(const [path,value] of Object.entries(paths||{})){
    const parts=String(path).replace(/^\//,'').split('/').filter(Boolean);
    let cur=data;
    for(let i=0;i<parts.length-1;i++){
      if(!cur[parts[i]]||typeof cur[parts[i]]!=='object')cur[parts[i]]={};
      cur=cur[parts[i]];
    }
    if(parts.length)cur[parts[parts.length-1]]=value;
  }
  return data;
}
// The rail card and each agent window mount the same A2UI manifest as
// independent surfaces. Keep their data in sync without duplicating auto
// actions: one timer on the master entry fans updates out to every view.
function appViews(entry){
  if(!entry)return [];
  const views=[];
  if(entry.a2ui)views.push(entry);
  if(Array.isArray(entry.views))for(const view of entry.views)if(view&&view.a2ui)views.push(view);
  return views;
}
function a2uiMessageSurfaceId(message){
  if(!message||typeof message!=='object')return '';
  for(const key of ['createSurface','updateComponents','updateDataModel','deleteSurface']){
    if(message[key]&&typeof message[key]==='object'&&message[key].surfaceId)return String(message[key].surfaceId);
  }
  return '';
}
function applyAppMessages(entry,messages){
  const list=Array.isArray(messages)?messages:[];
  for(const view of appViews(entry)){
    const filtered=list.filter(message=>{
      const surfaceId=a2uiMessageSurfaceId(message);
      return !surfaceId||!view.surfaceId||surfaceId===view.surfaceId;
    });
    if(!filtered.length)continue;
    try{view.a2ui.apply(filtered);}catch(_){/* keep last good surface */}
  }
}
function applyActionResult(entry,ui,ok){
  if(!entry||!ui||!ui.auto)return;
  const data=uiDataFromPaths(ok?ui.auto.success:ui.auto.failure);
  data.checked=new Date().toLocaleTimeString((I18N.getLang&&I18N.getLang()==='en')?'en-US':'ru-RU',{hour:'2-digit',minute:'2-digit',second:'2-digit'});
  applyAppMessages(entry,[{version:'1.0',updateDataModel:{surfaceId:uiSurfaceId(ui),data}}]);
}
const uiPendingApprovals=new Map();
function clearUiPending(key){
  const pending=uiPendingApprovals.get(key);
  if(!pending)return;
  if(pending.timer)clearInterval(pending.timer);
  uiPendingApprovals.delete(key);
}
function uiActionResultApply(entry,ui,item,res,resultEl,opts){
  const silent=!!(opts&&opts.silent);
  if(res&&res.status==='ok'){
    if(res.data&&entry){
      const surfaceId=(opts&&opts.surfaceId)||(entry&&entry.surfaceId)||uiSurfaceId(ui);
      applyAppMessages(entry,[{version:'1.0',updateDataModel:{surfaceId,data:res.data}}]);
    }
    applyActionResult(entry,ui,true);
    if(!silent&&resultEl)resultEl.textContent=I18N.t('готово: ')+uiActionSummary(res.observation||res.result||'');
    return;
  }
  if(res&&res.status==='denied'){
    applyActionResult(entry,ui,false);
    if(!silent&&resultEl)resultEl.textContent=I18N.t('действие отклонено');
    return;
  }
  applyActionResult(entry,ui,false);
  if(!silent&&resultEl)resultEl.textContent=uiActionSummary((res&&(res.observation||res.message||res))||'');
}
function showUiActionApproval(item,actionName,context,result,entry,ui,approval,opts){
  const session=String(approval.session||'');
  const digest=String(approval.state_digest||'');
  const key=item.id+'|'+actionName+'|'+session+'|'+digest;
  clearUiPending(key);
  if(!result)return;
  const card=el('div','approval-card');
  const head=el('div','approval-head');
  head.append(el('span','','⚠'),el('span','',I18N.t('Ожидает подтверждения')));
  card.append(head);
  const target=approval.tool||approval.target||'action';
  card.append(el('div','approval-target',I18N.t('Действие: ')+String(actionName)+' · '+I18N.t('Инструмент: ')+String(target)));
  if(approval.question)card.append(el('div','approval-note',String(approval.question)));
  const actions=el('div','approval-actions');
  const approve=el('button','primary',I18N.t('Подтвердить действие')); approve.type='button';
  const deny=el('button','danger',I18N.t('Отклонить')); deny.type='button';
  let busy=false;
  const finish=()=>{busy=false;approve.disabled=false;deny.disabled=false;};
  const decide=async(allow)=>{
    if(busy)return;
    busy=true;approve.disabled=true;deny.disabled=true;
    const old=result.textContent;
    try{
      const r=await fetch('/api/approvals',{
        method:'POST',
        headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},
        body:JSON.stringify({session,allow,state_digest:digest,scope:'once',agent:item.id})
      });
      const text=await r.text();
      let data={}; try{data=JSON.parse(text)}catch(_){data={error:text}}
      if(!r.ok){result.textContent=I18N.t('Не удалось ')+(allow?I18N.t('подтвердить'):I18N.t('отклонить'))+': '+(data.error||text);finish();return;}
      if(data.status==='action_result'){
        clearUiPending(key);
        const res=data.result||data;
        result.textContent='';
        uiActionResultApply(entry,ui,item,res,result,opts);
      }else if(data.status==='approval_required'){
        showUiActionApproval(item,actionName,context,result,entry,ui,data,opts);
      }else if(data.status==='error'){
        result.textContent=I18N.t('Агент не завершил действие: ')+(data.message||I18N.t('ошибка без текста'));
        finish();
      }else{
        clearUiPending(key);
        result.textContent=I18N.t(allow?'Действие подтверждено.':'Действие отклонено.');
      }
    }catch(e){
      result.textContent=I18N.t('Не удалось ')+(allow?I18N.t('подтвердить'):I18N.t('отклонить'))+': '+e;
    }finally{finish();}
  };
  approve.addEventListener('click',()=>decide(true));
  deny.addEventListener('click',()=>decide(false));
  actions.append(approve,deny);
  card.append(actions);
  if(session)card.append(el('div','approval-note mono','session: '+session));
  if(digest)card.append(el('div','approval-note mono','state_digest: '+digest));
  if(approval.arguments)card.append(el('pre','approval-args',JSON.stringify(approval.arguments,null,2)));
  result.replaceChildren(card);
  const timer=setInterval(async()=>{
    if(!result.isConnected){clearUiPending(key);return;}
    try{
      const q=new URLSearchParams({agent:item.id,session});
      const r=await fetch('/api/approvals/pending?'+q.toString(),{cache:'no-store'});
      if(!r.ok)return;
      const pending=await r.json();
      if(pending&&pending[session])return;
      // Approval was decided outside the card (console/harnessctl). Pick up
      // the result persisted by agentd instead of re-running the action.
      const ev=await fetch('/api/sessions/events?id='+encodeURIComponent(item.id)+'&session='+encodeURIComponent(session)+'&limit=100',{cache:'no-store'});
      if(!ev.ok)return;
      const data=await ev.json();
      const events=(data.events||[]).filter(e=>e.type==='action.result'&&e.data&&e.data.action===actionName&&e.data.result);
      const last=events[events.length-1];
      if(!last)return;
      clearUiPending(key);
      uiActionResultApply(entry,ui,item,last.data.result,result,opts);
    }catch(_){/* keep polling while card is visible */}
  },2000);
  uiPendingApprovals.set(key,{timer,result,entry,ui,item,actionName,digest});
}
async function executeUiAction(item,actionName,context,result,entry,ui,opts){
  const session=(entry&&entry.uiSession)||('ui-'+item.id);
  try{
    const r=await fetch('/api/agents/ui/action',{
      method:'POST',
      headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},
      body:JSON.stringify({id:item.id,action:actionName,session,context:context||{}})
    });
    const text=await r.text();
    let data={}; try{data=JSON.parse(text)}catch(_){data={error:text}}
    if(!r.ok){
      applyActionResult(entry,ui,false);
      if(!(opts&&opts.silent))result.textContent=I18N.t('действие отклонено: ')+(data.error||text);
      return data;
    }
    const res=data.result||{};
    if(res.status==='approval_required'){
      showUiActionApproval(item,actionName,context,result,entry,ui,res,opts);
    }else if(res.status==='ok'||res.status==='denied'||res.status==='error'){
      uiActionResultApply(entry,ui,item,res,result,opts);
    }else{
      applyActionResult(entry,ui,false);
      if(!(opts&&opts.silent))result.textContent=uiActionSummary(res);
    }
    return data;
  }catch(e){
    result.textContent=I18N.t('ошибка действия: ')+e;
    return null;
  }
}

function stopAuto(entry){
  if(entry&&entry.autoTimer){clearInterval(entry.autoTimer);entry.autoTimer=null;}
}
function startAuto(entry,item,ui,result){
  stopAuto(entry);
  if(!entry||!ui||!ui.auto||!entry.running)return;
  const auto=ui.auto;
  const tick=()=>{
    if(document.hidden||!entry.running)return;
    executeUiAction(item,auto.action,auto.context||{},result,entry,ui,{silent:true,surfaceId:entry.surfaceId});
  };
  const every=Math.max(30,Number(auto.every_s)||60);
  entry.autoTimer=setInterval(tick,every*1000);
  setTimeout(tick,1200);
}
function mountAgentApp(item,body,result){
  const current=appWidgets.get(item.id);
  if(current&&current.railMounting)return;
  if(current)current.railMounting=true;
  fetch('/api/agents/ui?id='+encodeURIComponent(item.id),{cache:'no-store'})
    .then(r=>r.ok?r.json():Promise.reject(new Error('http '+r.status)))
    .then(payload=>{
      const active=appWidgets.get(item.id);
      if(active)active.railMounting=false;
      const ui=payload.ui;
      const entry=appWidgets.get(item.id);
      if(!ui){
        if(item.has_ui){
          appError(body,I18N.t('манифест без интерфейса'));
        }else if(entry){
          entry.railProbed=true;
        }
        return;
      }
      if(ui.protocol==='a2ui/1.0'){
        const widgetMessages=Array.isArray(ui.widget_messages)?ui.widget_messages:[];
        const messages=widgetMessages.length?widgetMessages:(ui.messages||[]);
        const surfaceId=widgetMessages.length?(a2uiMessageSurfaceId(widgetMessages[0])||'widget'):uiSurfaceId(ui);
        try{
          const state=A2UI.mount(body,{
            messages,
            agentId:item.id,
            onAction:act=>executeUiAction(item,act.name,act.context,result,entry,ui,{surfaceId})
          });
          if(entry){
            entry.a2ui=state;
            entry.surfaceId=surfaceId;
            entry.ui=ui;
            entry.running=item.running;
            startAuto(entry,item,ui,result);
          }
        }catch(e){appError(body,e.message||e)}
        return;
      }
      if(ui.protocol==='mcp-app/1'){
        fetch('/api/ui/cap',{cache:'no-store'}).then(r=>r.json()).then(cap=>{
          const iframe=el('iframe','agent-app-frame');
          iframe.setAttribute('sandbox','allow-scripts');
          iframe.setAttribute('referrerpolicy','no-referrer');
          iframe.title=item.name||item.id;
          iframe.src=payload.asset_base+'/'+ui.entry+'?cap='+encodeURIComponent(cap.cap||'');
          iframe.style.width='100%'; iframe.style.height='320px'; iframe.style.border='0';
          body.replaceChildren(iframe);
          const active=appWidgets.get(item.id); if(active)active.iframe=iframe;
        }).catch(e=>appError(body,I18N.t('нет capability: ')+e));
        return;
      }
      appError(body,I18N.t('неизвестный протокол UI: ')+ui.protocol);
    }).catch(e=>{const active=appWidgets.get(item.id); if(active)active.railMounting=false; appError(body,e.message||e);});
}

function ensureStartButton(entry,item){
  let start=entry.card.querySelector('.agent-app-start');
  if(item.running){
    if(start)start.remove();
    return;
  }
  if(start)return;
  start=el('button','mini agent-app-start',I18N.t('запустить'));
  start.type='button';
  start.addEventListener('click',async()=>{
    start.disabled=true;
    try{await agentAction('/api/agents/spawn',{manifest:item.id},I18N.t('Агент запущен: ')+(item.name||item.id));load()}
    catch(e){entry.result.textContent=I18N.t('Не удалось запустить: ')+e;start.disabled=false}
  });
  entry.card.querySelector('.agent-app-head').append(start);
}
function renderFallbackWidget(entry,item){
  const wrap=el('div','agent-app-fallback');
  const name=el('div','agent-app-fallback-name',item.name||item.id);
  name.setAttribute('data-no-i18n','1');
  const open=el('button','mini','');
  open.type='button';
  open.textContent=I18N.t('Открыть окно');
  open.addEventListener('click',()=>openDesktopIcon(item.id));
  wrap.append(name,open);
  entry.body.replaceChildren(wrap);
}
function renderApps(catalogData){
  const rail=$('appRail'), box=$('agentApps');
  if(!rail||!box)return;
  const aside=$('contextRail');
  const allItems=(catalogData.manifests||[]).filter(item=>item&&item.id);
  const allIds=new Set(allItems.map(item=>item.id));
  for(const id of [...pinnedWidgets]){
    if(!allIds.has(id)){pinnedWidgets.delete(id);savePinnedWidgets();}
  }
  const items=allItems.filter(item=>pinnedWidgets.has(item.id));
  for(const [id,entry] of appWidgets){
    if(!allIds.has(id)){stopAuto(entry);entry.card.remove();appWidgets.delete(id);}
  }
  // The widget dock is always available; with no pinned items it shows an
  // empty block instead of disappearing.
  rail.hidden=false;
  if(aside)aside.hidden=false;
  document.body.dataset.context='on';
  const empty=$('widgetsEmpty');
  if(empty)empty.hidden=items.length>0;
  const count=$('appCount'); if(count)count.textContent=String(items.length);
  for(const item of allItems){
    let entry=appWidgets.get(item.id);
    if(!entry){
      const card=el('section','agent-app');
      const head=el('div','agent-app-head');
      const dot=el('span','agent-app-state'+(item.running?' running':''));
      const title=el('span','agent-app-title',item.name||item.id);
      const pill=el('span','pill',item.ui_protocol==='mcp-app/1'?'MCP':(item.has_ui?'A2UI':I18N.t('Агент')));
      head.append(dot,title,pill);

      const body=el('div','agent-app-body');
      const result=el('div','agent-app-result');
      card.append(head,body,result);
      entry={card,body,result,a2ui:null,iframe:null,agentId:item.id,running:item.running,ui:null,autoTimer:null,views:[],railMounting:false,railProbed:false,hasUi:!!item.has_ui};
      appWidgets.set(item.id,entry);
      ensureStartButton(entry,item);
      if(!item.has_ui)renderFallbackWidget(entry,item);
    }else{
      const dot=entry.card.querySelector('.agent-app-state');
      if(dot)dot.className='agent-app-state'+(item.running?' running':'');
      ensureStartButton(entry,item);
      entry.running=item.running;
      if(!item.running)stopAuto(entry);
      else if(entry.ui&&!entry.autoTimer)startAuto(entry,item,entry.ui,entry.result);
      if(!item.has_ui&&!entry.a2ui&&!entry.iframe&&!entry.body.querySelector('.agent-app-fallback'))renderFallbackWidget(entry,item);
    }
    const pinned=pinnedWidgets.has(item.id);
    if(pinned){
      if(entry.card.parentElement!==box)box.append(entry.card);
      if(!entry.a2ui&&!entry.iframe&&!entry.railMounting&&(item.has_ui||!entry.railProbed))mountAgentApp(item,entry.body,entry.result);
    }else if(entry.card.parentElement===box){
      entry.card.remove();
    }
  }
  if(!items.length)box.replaceChildren();
  syncContextDock();
}
function mcpReply(source,id,result,error){
  const msg=error?{jsonrpc:'2.0',id,error:{code:-32000,message:String(error)}}:{jsonrpc:'2.0',id,result};
  try{source.postMessage(msg,'*')}catch(_){/* host frame gone */}
}
window.addEventListener('message',ev=>{
  let entry=null;
  for(const value of appWidgets.values()){
    if(value.iframe&&value.iframe.contentWindow===ev.source){entry=value;break;}
    if(Array.isArray(value.views)&&value.views.some(view=>view&&view.iframe&&view.iframe.contentWindow===ev.source)){entry=value;break;}
  }
  if(!entry)return;
  const msg=ev.data;
  if(!msg||msg.jsonrpc!=='2.0'||typeof msg.method!=='string')return;
  if(msg.method==='ui/initialize'){
    mcpReply(ev.source,msg.id,{theme:'dark',locale:(I18N.getLang&&I18N.getLang())||'ru',agent:{id:entry.agentId||''},tools:[]});
    return;
  }
  if(msg.method==='ui/notifications/initialized')return;
  if(msg.method==='ui/openLink'){
    const url=String((msg.params&&msg.params.url)||'');
    try{const u=new URL(url);if(u.protocol==='http:'||u.protocol==='https:')window.open(u.href,'_blank','noopener,noreferrer');}catch(_){}
    mcpReply(ev.source,msg.id,{});
    return;
  }
  if(msg.method==='ui/resize'){
    const height=Math.max(120,Math.min(720,Number(msg.params&&msg.params.height)||320));
    if(entry.iframe)entry.iframe.style.height=height+'px';
    mcpReply(ev.source,msg.id,{});
    return;
  }
  if(msg.method==='tools/call'){
    const params=msg.params||{};
    const tool=String(params.name||'');
    const args=(params.arguments&&typeof params.arguments==='object')?params.arguments:{};
    const session=chatState.thread||('ui-'+entry.agentId);
    fetch('/api/agents/ui/tool',{
      method:'POST',
      headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},
      body:JSON.stringify({id:entry.agentId,session,tool,arguments:args})
    }).then(async r=>{
      const text=await r.text();
      let data={};try{data=JSON.parse(text)}catch(_){data={error:text}}
      if(!r.ok){mcpReply(ev.source,msg.id,null,data.error||text);return;}
      const result=(data.result&&data.result.result)||data.result||data;
      mcpReply(ev.source,msg.id,{content:[{type:'text',text:typeof result==='string'?result:JSON.stringify(result)}]});
    }).catch(e=>mcpReply(ev.source,msg.id,null,e.message||e));
    return;
  }
  mcpReply(ev.source,msg.id,null,'unsupported ui method');
});
function applyAgentUi(agentId,messages){
  const entry=appWidgets.get(agentId);
  if(!entry)return;
  applyAppMessages(entry,messages||[]);
}

// ---------- desktop: agent windows + bottom taskbar ----------
// The desktop is the main screen: every running agent gets a window, the
// bottom bar lists the running agents (like an OS taskbar) and can restore,
// focus or hide their windows. Window geometry survives reloads in
// localStorage; the data itself still comes only from the fixed broker API.
const DESKTOP_LAYOUT_KEY='harnessui.desktop.windows';
const desktopWindows=new Map();
const closedDesktopWindows=new Set();
// Agents whose close was just requested. A stale SSE/status snapshot may still
// report them as running for a moment; never let that recreate the window.
const closingAgents=new Map();
function markAgentClosing(id){closingAgents.set(id,Date.now()+30000);}
function isAgentClosing(id){
  const until=closingAgents.get(id);
  if(!until)return false;
  if(Date.now()>until){closingAgents.delete(id);return false;}
  return true;
}
function reconcileClosingAgents(h,catalogData){
  const agents=(h&&h.agents)||[];
  const manifests=(catalogData&&catalogData.manifests)||[];
  for(const id of [...closingAgents.keys()]){
    if(!isAgentClosing(id))continue;
    const rec=agents.find(item=>item&&item.acb&&item.acb.id===id);
    const manifest=manifests.find(item=>item&&item.id===id);
    const running=rec?rec.acb.state==='running':!!(manifest&&manifest.running===true);
    if(!running)closingAgents.delete(id);
  }
}
const WINDOW_SIDEBAR_KEY='harnessui.window.sidebar';
let windowSidebarPrefs={};
try{
  const raw=JSON.parse(localStorage.getItem(WINDOW_SIDEBAR_KEY)||'{}');
  if(raw&&typeof raw==='object'&&!Array.isArray(raw))windowSidebarPrefs=raw;
}catch(_){/* storage disabled */}
function saveWindowSidebarPrefs(){
  try{localStorage.setItem(WINDOW_SIDEBAR_KEY,JSON.stringify(windowSidebarPrefs));}catch(_){/* ignore */}
}
function windowSidebarPref(id){
  const raw=(windowSidebarPrefs&&windowSidebarPrefs[id])||{};
  return {pinned:raw.pinned===true,collapsed:raw.collapsed===true};
}
function setWindowSidebarPref(id,patch){
  const current=windowSidebarPref(id);
  windowSidebarPrefs[id]={pinned:current.pinned,collapsed:current.collapsed,...patch};
  saveWindowSidebarPrefs();
}
function applyWindowSidebar(entry){
  if(!entry||!entry.sidebar)return;
  const pref=windowSidebarPref(entry.agent.id);
  const collapsed=pref.collapsed&&!pref.pinned;
  entry.sidebar.classList.toggle('is-collapsed',collapsed);
  entry.sidebar.classList.toggle('is-pinned',pref.pinned);
  if(entry.sidebarPin){
    const label=pref.pinned?I18N.t('Открепить панель'):I18N.t('Закрепить панель');
    entry.sidebarPin.setAttribute('aria-pressed',pref.pinned?'true':'false');
    entry.sidebarPin.title=label;
    entry.sidebarPin.setAttribute('aria-label',label);
  }
  if(entry.sidebarCollapse){
    const label=I18N.t('Свернуть панель');
    entry.sidebarCollapse.title=label;
    entry.sidebarCollapse.setAttribute('aria-label',label);
  }
  if(entry.sidebarExpand){
    const label=I18N.t('Развернуть панель');
    entry.sidebarExpand.title=label;
    entry.sidebarExpand.setAttribute('aria-label',label);
  }
}
function toggleWindowSidebarCollapse(entry){
  if(!entry)return;
  const id=entry.agent.id;
  const pref=windowSidebarPref(id);
  if(pref.collapsed){
    setWindowSidebarPref(id,{collapsed:false});
    loadWindowSessions(entry);
  }else{
    setWindowSidebarPref(id,{collapsed:true,pinned:false});
  }
  applyWindowSidebar(entry);
}
function toggleWindowSidebarPin(entry){
  if(!entry)return;
  const id=entry.agent.id;
  const pref=windowSidebarPref(id);
  const pinned=!pref.pinned;
  setWindowSidebarPref(id,{pinned,collapsed:pinned?false:pref.collapsed});
  applyWindowSidebar(entry);
  if(pinned)loadWindowSessions(entry);
}
const taskbarItems=new Map();
const desktopIcons=new Map();
let lastDesktopIcons=[];
const desktopLaunching=new Set();
let selectedDesktopIcon=null;
let desktopNoticeTimer=null;
let lastRunningAgents=[];
let desktopLayout={windows:{},focused:null,z:10};

(function loadDesktopLayout(){
  try{
    const raw=JSON.parse(localStorage.getItem(DESKTOP_LAYOUT_KEY)||'{}');
    if(!raw||typeof raw!=='object'||!raw.windows||typeof raw.windows!=='object')return;
    const num=(value,min,max,fallback)=>{
      const n=Number(value); return Number.isFinite(n)?Math.max(min,Math.min(max,n)):fallback;
    };
    const windows={};
    for(const [id,rec] of Object.entries(raw.windows)){
      if(!/^[A-Za-z0-9_.-]{1,128}$/.test(id)||!rec||typeof rec!=='object')continue;
      const restore=rec.restore&&typeof rec.restore==='object'?{
        x:num(rec.restore.x,0,100000,24), y:num(rec.restore.y,0,100000,24),
        w:num(rec.restore.w,200,10000,440), h:num(rec.restore.h,160,10000,360)
      }:null;
      windows[id]={
        x:num(rec.x,0,100000,24), y:num(rec.y,0,100000,24),
        w:num(rec.w,200,10000,440), h:num(rec.h,160,10000,360),
        minimized:rec.minimized===true, maximized:rec.maximized===true,
        restore:restore, z:num(rec.z,1,1000000,++desktopLayout.z)
      };
    }
    desktopLayout={windows,focused:typeof raw.focused==='string'?raw.focused:null,
      z:num(raw.z,10,1000000,Object.keys(windows).length+10)};
  }catch(_){/* localStorage is best effort */}
})();

function saveDesktopLayout(){
  try{
    const entries=Object.entries(desktopLayout.windows);
    if(entries.length>80){
      entries.sort((a,b)=>(b[1].z||0)-(a[1].z||0));
      desktopLayout.windows=Object.fromEntries(entries.slice(0,80));
    }
    localStorage.setItem(DESKTOP_LAYOUT_KEY,JSON.stringify(desktopLayout));
  }catch(_){/* storage disabled or full */}
}

// ---------- right applications dock: hover reveal + optional pin ----------
const CONTEXT_PIN_KEY='harnessui.context.pinned';
let contextPinned=false;
try{contextPinned=localStorage.getItem(CONTEXT_PIN_KEY)==='1';}catch(_){/* storage disabled */}
let contextCloseTimer=null;
function contextAppsAvailable(){return document.body.dataset.context==='on';}
function contextOpen(){return document.body.dataset.contextOpen==='on';}
function syncContextDock(){
  const has=contextAppsAvailable();
  const pinned=has&&contextPinned;
  document.body.dataset.contextPinned=pinned?'on':'off';
  if(!has||pinned)document.body.dataset.contextOpen='off';
  const aside=$('contextRail');
  if(aside&&!has)aside.hidden=true;
  const pin=$('contextPin');
  if(pin){
    pin.setAttribute('aria-pressed',pinned?'true':'false');
    const label=pinned?I18N.t('Открепить'):I18N.t('Закрепить');
    pin.title=label;
    pin.setAttribute('aria-label',label);
  }
  const toggle=$('contextToggle');
  if(toggle){
    const open=has&&!pinned&&contextOpen();
    toggle.setAttribute('aria-expanded',open?'true':'false');
    const label=open?I18N.t('Скрыть приложения'):I18N.t('Показать приложения');
    toggle.title=label;
    toggle.setAttribute('aria-label',label);
    toggle.textContent=open?'›':'‹';
  }
}
function cancelContextClose(){
  if(contextCloseTimer){clearTimeout(contextCloseTimer);contextCloseTimer=null;}
}
function setContextOpen(open){
  if(!contextAppsAvailable()||contextPinned)return;
  document.body.dataset.contextOpen=open?'on':'off';
  syncContextDock();
}
function setContextPinned(pinned){
  contextPinned=!!pinned;
  try{localStorage.setItem(CONTEXT_PIN_KEY,contextPinned?'1':'0');}catch(_){/* ignore */}
  if(contextPinned)cancelContextClose();
  syncContextDock();
  const settle=()=>layoutDesktopWindows();
  requestAnimationFrame(settle);
  setTimeout(settle,200);
}
function scheduleContextClose(){
  if(contextPinned)return;
  cancelContextClose();
  contextCloseTimer=setTimeout(()=>{
    contextCloseTimer=null;
    if(contextPinned)return;
    const aside=$('contextRail');
    const hover=$('contextHover');
    const toggle=$('contextToggle');
    const inside=(aside&&aside.matches(':hover'))||(hover&&hover.matches(':hover'))||(toggle&&toggle.matches(':hover'));
    if(inside)return;
    if(aside&&aside.contains(document.activeElement))return;
    setContextOpen(false);
  },160);
}
(function bindContextDock(){
  const hover=$('contextHover'), aside=$('contextRail'), toggle=$('contextToggle'), pin=$('contextPin');
  if(hover){
    hover.addEventListener('mouseenter',()=>{
      if(!contextAppsAvailable()||contextPinned)return;
      cancelContextClose();
      setContextOpen(true);
    });
    hover.addEventListener('mouseleave',scheduleContextClose);
  }
  if(aside){
    aside.addEventListener('mouseenter',cancelContextClose);
    aside.addEventListener('mouseleave',scheduleContextClose);
    aside.addEventListener('focusin',cancelContextClose);
    aside.addEventListener('focusout',()=>{
      requestAnimationFrame(()=>{ if(!aside.contains(document.activeElement))scheduleContextClose(); });
    });
  }
  if(toggle){
    toggle.addEventListener('click',()=>{
      if(!contextAppsAvailable()||contextPinned)return;
      cancelContextClose();
      setContextOpen(!contextOpen());
    });
  }
  if(pin){
    pin.addEventListener('click',()=>{
      if(!contextAppsAvailable())return;
      setContextPinned(!contextPinned);
    });
  }
  syncContextDock();
})();

function clampNumber(value,min,max){return Math.max(min,Math.min(max,value));}
function desktopViewName(){return document.body.dataset.view||'desktop';}
function effectiveWindowConfig(agent){
  const hasUi=!!(agent&&agent.hasUi);
  const cfg=(agent&&agent.window)||{};
  const fallback=hasUi?false:true;
  return {
    chat:cfg.chat!==undefined?!!cfg.chat:fallback,
    sidebar:cfg.sidebar!==undefined?!!cfg.sidebar:fallback
  };
}
function applyWindowConfig(entry,agent){
  const cfg=effectiveWindowConfig(agent);
  entry.windowConfig=cfg;
  if(entry.sidebar)entry.sidebar.hidden=!cfg.sidebar;
  if(entry.chatBox)entry.chatBox.hidden=!cfg.chat;
  entry.root.classList.toggle('is-app-only',!!(agent&&agent.hasUi)&&!cfg.chat&&!cfg.sidebar);
}
function applyWindowLifecycle(entry,agent){
  const running=!!(agent&&agent.running);
  entry.running=running;
  if(entry.stopBtn)entry.stopBtn.disabled=!running;
  if(entry.startBtn)entry.startBtn.disabled=running;
}

function collectRunningAgents(h,catalogData,da,m){
  const manifests=(catalogData&&catalogData.manifests)||[];
  const byId=new Map(manifests.filter(x=>x&&x.id).map(x=>[x.id,x]));
  const resolutions=new Map(((h&&h.model_resolutions)||[]).filter(r=>r&&r.agent).map(r=>[r.agent,r]));
  const defaultId=(da&&da.id)||'';
  const agents=new Map();
  const add=(id,acb,manifest)=>{
    if(!id||agents.has(id)||isAgentClosing(id))return;
    const record=acb||{};
    const res=resolutions.get(id)||{};
    const profile=res.profile||(record.model&&record.model.profile)||(m&&m.active)||'';
    agents.set(id,{
      id,
      name:(manifest&&manifest.name)||id,
      default:id===defaultId||!!(manifest&&manifest.default),
      live:!!acb,
      state:acb?(record.state||'running'):'running',
      running:acb?(record.state||'running')==='running':true,
      kind:record.kind||'agent',
      trust:record.trust||(manifest&&manifest.trust)||'',
      pid:record.pid!=null?record.pid:null,
      generation:record.generation!=null?record.generation:null,
      parent:record.parent||null,
      modelProfile:profile,
      dataEgress:res.data_egress===true,
      exposure:(manifest&&manifest.exposure)||'',
      lifecycle:(manifest&&manifest.lifecycle)||'',
      hasUi:!!(manifest&&manifest.has_ui),
      window:(manifest&&manifest.window)||null,
      icon:(manifest&&manifest.icon)||null,
      manifest:manifest||null
    });
  };
  const liveIds=new Set();
  for(const rec of (h&&h.agents)||[]){
    const acb=(rec&&rec.acb)||{};
    if(!acb.id)continue;
    liveIds.add(acb.id);
    if(acb.state!=='running')continue;
    add(acb.id,acb,byId.get(acb.id)||null);
  }
  for(const manifest of manifests){
    // A live record is authoritative: a stale manifest.running=true must not
    // resurrect an agent that the supervisor already reports as stopped.
    if(!manifest||!manifest.id||manifest.running!==true||liveIds.has(manifest.id))continue;
    add(manifest.id,null,manifest);
  }
  return [...agents.values()].sort((a,b)=>{
    if(a.default!==b.default)return a.default?-1:1;
    const al=a.live?0:1, bl=b.live?0:1;
    if(al!==bl)return al-bl;
    return String(a.name||a.id).localeCompare(String(b.name||b.id));
  });
}

function collectDesktopIcons(h,catalogData,da,m){
  const manifests=(catalogData&&catalogData.manifests)||[];
  const byId=new Map(manifests.filter(x=>x&&x.id).map(x=>[x.id,x]));
  const live=new Map();
  for(const rec of (h&&h.agents)||[]){
    const acb=(rec&&rec.acb)||{};
    if(acb.id)live.set(acb.id,acb);
  }
  const defaultId=(da&&da.id)||'';
  const icons=new Map();
  const add=(id,acb,manifest)=>{
    if(!id||icons.has(id))return;
    const record=acb||{};
    const running=(acb?record.state==='running':!!(manifest&&manifest.running))&&!isAgentClosing(id);
    icons.set(id,{
      id,
      name:(manifest&&manifest.name)||id,
      default:id===defaultId||!!(manifest&&manifest.default),
      running,
      hasUi:!!(manifest&&manifest.has_ui),
      window:(manifest&&manifest.window)||null,
      icon:(manifest&&manifest.icon)||null,
      manifest:manifest||null
    });
  };
  for(const manifest of manifests){
    if(manifest&&manifest.id)add(manifest.id,live.get(manifest.id)||null,manifest);
  }
  for(const [id,acb] of live){
    // Child workers are ephemeral execution agents, not installed desktop
    // applications; keep them out of the launcher/icons.
    if(!acb.parent&&acb.state==='running'&&!icons.has(id))add(id,acb,byId.get(id)||null);
  }
  const sorted=[...icons.values()].sort((a,b)=>{
    if(a.default!==b.default)return a.default?-1:1;
    if(a.running!==b.running)return a.running?-1:1;
    return String(a.name||a.id).localeCompare(String(b.name||b.id));
  });
  return [{
    id:MCP_FOLDER_ID,
    name:I18N.t('MCP-серверы'),
    default:false,
    running:false,
    hasUi:false,
    window:null,
    icon:null,
    manifest:null,
    kind:'mcp-folder'
  },...sorted];
}

function desktopStateLabel(agent){
  return tr('state.'+(agent.state||'unknown'),{},agent.state||'unknown');
}

function desktopToast(text,kind){
  const box=$('desktopNotice');
  if(!box)return;
  box.className='desktop-notice banner '+(kind||'info');
  box.textContent=text;
  box.hidden=false;
  if(desktopNoticeTimer)clearTimeout(desktopNoticeTimer);
  desktopNoticeTimer=setTimeout(()=>{box.hidden=true;desktopNoticeTimer=null;},5000);
}

function svgToDataUri(svg){
  try{
    const bytes=new TextEncoder().encode(svg);
    let binary='';
    for(const byte of bytes)binary+=String.fromCharCode(byte);
    return 'data:image/svg+xml;base64,'+btoa(binary);
  }catch(_){return '';}
}
function agentIconSrc(agent){
  const icon=agent&&agent.icon;
  if(!icon)return '';
  const dataImage=/^data:image\/(svg\+xml|png|jpeg|webp);base64,/i;
  if(typeof icon==='string')return dataImage.test(icon.trim())?icon.trim():'';
  if(typeof icon==='object'){
    const type=String(icon.type||'').toLowerCase();
    const value=typeof icon.value==='string'?icon.value:'';
    if(type==='data')return dataImage.test(value.trim())?value.trim():'';
    if(type==='svg')return svgToDataUri(value);
    if(type==='png'||type==='jpeg'||type==='jpg'||type==='webp'){
      if(!value)return '';
      return 'data:image/'+(type==='jpg'?'jpeg':type)+';base64,'+value;
    }
  }
  return '';
}
function setIconGlyph(glyph,agent,letter){
  if(!glyph)return;
  const src=agentIconSrc(agent);
  const sig=src?('img:'+src):('letter:'+letter);
  if(glyph.dataset.iconSig===sig)return;
  glyph.dataset.iconSig=sig;
  glyph.replaceChildren();
  if(src){
    const img=el('img','agent-icon-img');
    img.setAttribute('src',src);
    img.setAttribute('alt','');
    img.setAttribute('aria-hidden','true');
    img.draggable=false;
    glyph.append(img);
  }else{
    glyph.textContent=letter;
  }
}

function renderDesktopIcons(icons){
  const box=$('desktopIcons');
  if(!box)return;
  const ids=new Set(icons.map(a=>a.id));
  for(const [id,item] of [...desktopIcons]){
    if(!ids.has(id)){item.btn.remove();desktopIcons.delete(id);if(selectedDesktopIcon===id)selectedDesktopIcon=null;}
  }
  for(const agent of icons){
    let item=desktopIcons.get(agent.id);
    if(!item){
      const btn=el('button','desktop-icon');
      btn.type='button';
      btn.dataset.agentId=agent.id;
      btn.setAttribute('role','listitem');
      const mark=el('span','desktop-icon-mark');
      mark.setAttribute('aria-hidden','true');
      const letter=String(agent.name||agent.id).trim().charAt(0).toUpperCase()||'A';
      const glyph=el('span','desktop-icon-glyph',letter);
      const dot=el('span','desktop-icon-dot'); dot.setAttribute('aria-hidden','true');
      mark.append(glyph,dot);
      const label=el('span','desktop-icon-label',agent.name||agent.id);
      label.setAttribute('data-no-i18n','1');
      btn.append(mark,label);
      btn.addEventListener('click',()=>{
        selectedDesktopIcon=agent.id;
        for(const [id,entry] of desktopIcons)entry.btn.classList.toggle('is-selected',id===agent.id);
      });
      btn.addEventListener('dblclick',()=>openDesktopIcon(agent.id));
      btn.addEventListener('keydown',ev=>{
        if(ev.key==='Enter'||ev.key===' '){ev.preventDefault();openDesktopIcon(agent.id);}
      });
      box.append(btn);
      item={btn,mark,glyph,dot,label,agent};
      desktopIcons.set(agent.id,item);
    }
    item.agent=agent;
    const isFolder=agent.kind==='mcp-folder';
    if(isFolder){
      if(item.glyph.dataset.iconSig!=='mcp-folder'){
        item.glyph.dataset.iconSig='mcp-folder';
        item.glyph.innerHTML=MCP_FOLDER_SVG;
      }
    }else{
      setIconGlyph(item.glyph,agent,String(agent.name||agent.id).trim().charAt(0).toUpperCase()||'A');
    }
    if(item.label.textContent!==(agent.name||agent.id))item.label.textContent=agent.name||agent.id;
    const launching=desktopLaunching.has(agent.id);
    item.btn.classList.toggle('is-folder',isFolder);
    item.btn.classList.toggle('is-running',!!agent.running&&!isFolder);
    item.btn.classList.toggle('is-launching',launching);
    item.btn.classList.toggle('is-selected',selectedDesktopIcon===agent.id);
    item.btn.setAttribute('aria-busy',launching?'true':'false');
    if(isFolder){
      const text=(agent.name||agent.id)+' · '+I18N.t('Двойной клик — открыть каталог');
      item.btn.title=text;
      item.btn.setAttribute('aria-label',text);
    }else{
      const action=agent.running?I18N.t('Двойной клик — открыть окно'):I18N.t('Двойной клик — запустить и открыть');
      item.btn.title=(agent.name||agent.id)+' · '+(agent.running?I18N.t('запущен'):I18N.t('остановлен'))+' · '+action;
      item.btn.setAttribute('aria-label',(agent.name||agent.id)+' · '+(agent.running?I18N.t('запущен'):I18N.t('остановлен'))+' · '+action);
    }
  }
  const order=[...box.children].map(node=>node.dataset.agentId).join('|');
  const wanted=icons.map(a=>a.id).join('|');
  if(order!==wanted){
    for(const agent of icons){const item=desktopIcons.get(agent.id); if(item)box.append(item.btn);}
  }
}

function renderWindowApps(entry,icons){
  const box=entry.windowAppsList;
  if(!box)return;
  const all=Array.isArray(icons)?icons:[];
  // The app-manager installs other applications; it does not list itself or
  // the synthetic MCP catalog folder.
  const list=all.filter(agent=>agent.kind!=='mcp-folder'&&!((entry.agent&&entry.agent.id==='a-app-manager')&&agent.id==='a-app-manager'));
  const sig=list.map(agent=>agent.id+':'+(agent.running?'1':'0')+':'+(agent.name||'')).join('|');
  if(entry.appsSig===sig)return;
  entry.appsSig=sig;
  const frag=document.createDocumentFragment();
  for(const agent of list){
    const btn=el('button','window-app-icon'+(agent.running?' is-running':''));
    btn.type='button';
    btn.dataset.agentId=agent.id;
    btn.setAttribute('role','listitem');
    const mark=el('span','window-app-icon-mark');
    mark.setAttribute('aria-hidden','true');
    const letter=String(agent.name||agent.id).trim().charAt(0).toUpperCase()||'A';
    const glyph=el('span','window-app-icon-glyph',letter);
    const dot=el('span','window-app-icon-dot'); dot.setAttribute('aria-hidden','true');
    mark.append(glyph,dot);
    const label=el('span','window-app-icon-label',agent.name||agent.id);
    label.setAttribute('data-no-i18n','1');
    btn.append(mark,label);
    setIconGlyph(glyph,agent,letter);
    const title=(agent.name||agent.id)+' · '+(agent.running?I18N.t('запущен'):I18N.t('остановлен'))+' · '+I18N.t('Открыть приложение');
    btn.title=title;
    btn.setAttribute('aria-label',title);
    btn.addEventListener('click',()=>openDesktopIcon(agent.id));
    frag.append(btn);
  }
  box.replaceChildren(frag);
}

async function openDesktopIcon(id){
  if(id===MCP_FOLDER_ID){openMcpCatalog();return;}
  if(isAgentClosing(id))return;
  const item=desktopIcons.get(id);
  const agent=(item&&item.agent)||lastDesktopIcons.find(entry=>entry.id===id);
  if(!agent)return;
  if(agent.running){
    if(desktopWindows.has(id)){focusDesktopWindow(id);return;}
    closedDesktopWindows.delete(id);
    const full=(lastRunningAgents||[]).find(item=>item.id===id)||Object.assign({},agent,{running:true,state:'running'});
    createDesktopWindow(full,desktopWindows.size);
    focusDesktopWindow(id);
    return;
  }
  if(desktopLaunching.has(id))return;
  closedDesktopWindows.delete(id);
  desktopLaunching.add(id);
  renderDesktopIcons([...desktopIcons.values()].map(value=>value.agent));
  try{
    const r=await fetch('/api/agents/spawn',{
      method:'POST',
      headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},
      body:JSON.stringify({manifest:id})
    });
    const text=await r.text();
    if(!r.ok){
      let message=text;
      try{const data=JSON.parse(text);message=data.error||text;}catch(_){/* plain text */}
      // A status refresh can race a just-finished restart; the agent may
      // already be running even though the icon was briefly marked stopped.
      if(/already running/i.test(message)){
        await load();
        for(let i=0;i<30&&!desktopWindows.has(id);i++)await new Promise(resolve=>setTimeout(resolve,100));
        if(desktopWindows.has(id))focusDesktopWindow(id);
        return;
      }
      throw new Error(message);
    }
    desktopToast(I18N.t('Агент запущен: ')+(agent.name||id));
    await load();
    if(desktopWindows.has(id))focusDesktopWindow(id);
    else setTimeout(()=>{
      if(desktopWindows.has(id))focusDesktopWindow(id);
      else load();
    },500);
  }catch(err){
    desktopToast(I18N.t('Не удалось запустить: ')+err,'err');
  }finally{
    desktopLaunching.delete(id);
    renderDesktopIcons([...desktopIcons.values()].map(value=>value.agent));
  }
}

function topmostDesktopWindow(){
  let best=null, bestZ=-1;
  for(const [id,rec] of Object.entries(desktopLayout.windows)){
    if(!desktopWindows.has(id)||rec.minimized)continue;
    if((rec.z||0)>bestZ){best=id;bestZ=rec.z||0;}
  }
  return best;
}

function updateTaskbarStates(){
  for(const agent of lastRunningAgents){
    const item=taskbarItems.get(agent.id);
    if(!item)continue;
    const rec=desktopLayout.windows[agent.id]||{};
    const focused=desktopLayout.focused===agent.id&&!rec.minimized;
    item.btn.classList.toggle('is-active',focused);
    item.btn.setAttribute('aria-pressed',focused?'true':'false');
    item.btn.title=I18N.t('Окно агента')+': '+(agent.name||agent.id)+' ('+agent.id+') · '+desktopStateLabel(agent)+I18N.t(' · клик — открыть или скрыть');
  }
}

function renderTaskbar(agents){
  const box=$('taskbarAgents'), label=$('taskbarLabel');
  if(!box)return;
  if(label)label.textContent=I18N.t('Агенты')+': '+agents.length;
  const ids=new Set(agents.map(a=>a.id));
  for(const [id,item] of [...taskbarItems]){
    if(!ids.has(id)){item.item.remove();taskbarItems.delete(id);}
  }
  for(const agent of agents){
    let item=taskbarItems.get(agent.id);
    if(!item){
      const wrap=el('div','taskbar-item');
      wrap.setAttribute('role','listitem');
      wrap.dataset.agentId=agent.id;
      const btn=el('button','taskbar-agent');
      btn.type='button';
      btn.setAttribute('aria-pressed','false');
      const dot=el('span','dot running'); dot.setAttribute('aria-hidden','true');
      const name=el('span','taskbar-agent-name',agent.name||agent.id);
      name.setAttribute('data-no-i18n','1');
      btn.append(dot,name);
      btn.addEventListener('click',()=>onTaskbarAgentClick(agent.id));
      wrap.append(btn);
      box.append(wrap);
      item={item:wrap,btn,dot,name};
      taskbarItems.set(agent.id,item);
    }
    const stateClass='dot '+(agent.state||'running');
    item.dot.className=stateClass;
    if(item.name.textContent!==(agent.name||agent.id))item.name.textContent=agent.name||agent.id;
  }
  const order=[...box.children].map(node=>node.dataset.agentId).join('|');
  const wanted=agents.map(a=>a.id).join('|');
  if(order!==wanted){
    for(const agent of agents){const item=taskbarItems.get(agent.id); if(item)box.append(item.item);}
  }
  updateTaskbarStates();
}

function desktopBounds(){
  const host=$('desktopWindows');
  if(!host)return null;
  const rect=host.getBoundingClientRect();
  if(!rect.width||!rect.height)return null;
  return {width:rect.width,height:rect.height};
}

function applyDesktopGeometry(entry){
  const id=entry.agent.id;
  const rec=desktopLayout.windows[id];
  if(!rec)return;
  const root=entry.root;
  root.style.left=rec.x+'px';
  root.style.top=rec.y+'px';
  root.style.width=rec.w+'px';
  root.style.height=rec.h+'px';
  root.style.zIndex=String(rec.z||1);
  root.hidden=!!rec.minimized;
  root.classList.toggle('is-focused',desktopLayout.focused===id&&!rec.minimized);
  const maximized=!!rec.maximized;
  root.classList.toggle('is-maximized',maximized);
  if(entry.maxBtn){
    const label=maximized?I18N.t('Восстановить размер'):I18N.t('Развернуть на весь экран');
    entry.maxBtn.title=label;
    entry.maxBtn.setAttribute('aria-label',label);
    entry.maxBtn.setAttribute('aria-pressed',maximized?'true':'false');
  }
}

function constrainDesktopWindow(entry,bounds){
  if(!bounds)return;
  const id=entry.agent.id;
  const rec=desktopLayout.windows[id];
  if(!rec)return;
  if(rec.maximized){
    rec.x=0; rec.y=0; rec.w=Math.max(0,bounds.width); rec.h=Math.max(0,bounds.height);
    applyDesktopGeometry(entry);
    return;
  }
  const minW=Math.min(280,Math.max(160,bounds.width-16));
  const minH=Math.min(340,Math.max(200,bounds.height-16));
  rec.w=clampNumber(rec.w,minW,Math.max(minW,bounds.width-8));
  rec.h=clampNumber(rec.h,minH,Math.max(minH,bounds.height-8));
  rec.x=clampNumber(rec.x,0,Math.max(0,bounds.width-rec.w));
  rec.y=clampNumber(rec.y,0,Math.max(0,bounds.height-rec.h));
  applyDesktopGeometry(entry);
}

function layoutDesktopWindows(){
  if(desktopViewName()!=='desktop')return;
  const bounds=desktopBounds();
  if(!bounds)return;
  for(const entry of desktopWindows.values())constrainDesktopWindow(entry,bounds);
}

function focusDesktopWindow(id){
  const entry=desktopWindows.get(id);
  const rec=desktopLayout.windows[id];
  if(!entry||!rec)return;
  if(desktopLayout.focused===id&&!rec.minimized)return;
  rec.minimized=false;
  desktopLayout.z=Math.max(desktopLayout.z||1,rec.z||1)+1;
  rec.z=desktopLayout.z;
  desktopLayout.focused=id;
  applyDesktopGeometry(entry);
  updateTaskbarStates();
  saveDesktopLayout();
  try{entry.root.focus({preventScroll:true})}catch(_){/* ignore */}
}

function minimizeDesktopWindow(id){
  const entry=desktopWindows.get(id);
  const rec=desktopLayout.windows[id];
  if(!entry||!rec)return;
  rec.minimized=true;
  if(desktopLayout.focused===id)desktopLayout.focused=topmostDesktopWindow();
  applyDesktopGeometry(entry);
  updateTaskbarStates();
  saveDesktopLayout();
}

function closeDesktopApplication(id){
  const entry=desktopWindows.get(id);
  if(!entry)return;
  const agent=entry.agent||{};
  const name=agent.name||id;
  closedDesktopWindows.add(id);
  removeDesktopWindow(id);
  desktopToast(I18N.t('Окно закрыто: ')+name+' — '+I18N.t('агент продолжает работать'),'info');
}

async function stopDesktopAgent(id){
  const entry=desktopWindows.get(id);
  if(!entry||!entry.agent)return;
  const agent=entry.agent;
  if(entry.stopBtn){entry.stopBtn.disabled=true;entry.stopBtn.classList.add('is-busy');}
  try{
    const r=await fetch('/api/agents/stop',{
      method:'POST',
      headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},
      body:JSON.stringify({id})
    });
    const text=await r.text(); let data={}; try{data=JSON.parse(text)}catch(_){}
    if(!r.ok)throw new Error(data.error||text);
    entry.agent=Object.assign({},agent,{running:false,state:'stopped'});
    applyWindowLifecycle(entry,entry.agent);
    if(entry.dot)entry.dot.className='dot stopped';
    desktopToast(I18N.t('Агент остановлен: ')+(agent.name||id),'info');
    load();
  }catch(err){
    desktopToast(I18N.t('Не удалось остановить агента: ')+(err&&err.message||err),'error');
  }finally{
    if(entry.stopBtn)entry.stopBtn.classList.remove('is-busy');
    applyWindowLifecycle(entry,entry.agent);
  }
}

async function startDesktopAgent(id){
  const entry=desktopWindows.get(id);
  if(!entry||!entry.agent)return;
  const agent=entry.agent;
  if(entry.startBtn){entry.startBtn.disabled=true;entry.startBtn.classList.add('is-busy');}
  try{
    const r=await fetch('/api/agents/spawn',{
      method:'POST',
      headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},
      body:JSON.stringify({manifest:id})
    });
    const text=await r.text(); let data={}; try{data=JSON.parse(text)}catch(_){}
    if(!r.ok && !/already running/i.test(data.error||text))throw new Error(data.error||text);
    closedDesktopWindows.delete(id);
    desktopToast(I18N.t('Агент запущен: ')+(agent.name||id));
    await load();
  }catch(err){
    desktopToast(I18N.t('Не удалось запустить агента: ')+(err&&err.message||err),'error');
  }finally{
    if(entry.startBtn)entry.startBtn.classList.remove('is-busy');
    if(desktopWindows.has(id))applyWindowLifecycle(entry,entry.agent);
  }
}

function toggleDesktopMaximize(id){
  const entry=desktopWindows.get(id);
  const rec=desktopLayout.windows[id];
  const bounds=desktopBounds();
  if(!entry||!rec||!bounds)return;
  if(rec.maximized){
    const restore=rec.restore||{x:24,y:24,w:Math.min(600,bounds.width-32),h:Math.min(480,bounds.height-32)};
    rec.x=restore.x; rec.y=restore.y; rec.w=restore.w; rec.h=restore.h;
    rec.maximized=false;
    delete rec.restore;
  }else{
    rec.restore={x:rec.x,y:rec.y,w:rec.w,h:rec.h};
    rec.maximized=true;
    rec.x=0; rec.y=0; rec.w=Math.max(0,bounds.width); rec.h=Math.max(0,bounds.height);
  }
  focusDesktopWindow(id);
  constrainDesktopWindow(entry,bounds);
  saveDesktopLayout();
}

function onTaskbarAgentClick(id){
  if(!desktopWindows.has(id)){openDesktopIcon(id);return;}
  const rec=desktopLayout.windows[id];
  if(!rec)return;
  const focused=desktopLayout.focused===id&&!rec.minimized;
  if(focused)minimizeDesktopWindow(id);
  else focusDesktopWindow(id);
}

function updateWindowBadges(entry,agent){
  const sig=[agent.default?'1':'0',agent.trust||'',agent.kind||''].join('|');
  if(entry.badgeSig===sig)return;
  entry.badgeSig=sig;
  const frag=document.createDocumentFragment();
  if(agent.default)frag.append(el('span','pill warn',I18N.t('основной')));
  if(agent.trust)frag.append(el('span','pill',agent.trust));
  if(agent.kind)frag.append(el('span','pill',agent.kind));
  entry.badges.replaceChildren(frag);
}

function updateWindowFacts(entry,agent){
  const sig=[agent.pid,agent.generation,agent.parent||'',agent.lifecycle||'',agent.exposure||''].join('|');
  if(entry.factSig===sig)return;
  entry.factSig=sig;
  const frag=document.createDocumentFragment();
  const fact=(name,value)=>{
    if(value==null||value==='')return;
    const row=el('div','agent-window-fact');
    row.append(el('span',null,name),el('span',null,String(value)));
    frag.append(row);
  };
  fact('PID',agent.pid!=null?agent.pid:'—');
  fact(I18N.t('Поколение'),agent.generation!=null?agent.generation:'—');
  if(agent.parent)fact(I18N.t('Родитель'),agent.parent);
  if(agent.lifecycle)fact(I18N.t('Жизненный цикл'),agent.lifecycle);
  if(agent.exposure)fact(I18N.t('Доступ'),agent.exposure);
  entry.facts.replaceChildren(frag);
}

function updateWindowMeta(entry,agent){
  const sig=[agent.state||'',agent.modelProfile||'',agent.dataEgress?'1':'0'].join('|');
  if(entry.metaSig===sig)return;
  entry.metaSig=sig;
  const frag=document.createDocumentFragment();
  const state=el('span','pill');
  state.append(el('span','dot '+(agent.state||'running')),el('span',null,desktopStateLabel(agent)));
  frag.append(state);
  if(agent.modelProfile)frag.append(el('span','pill','model: '+agent.modelProfile));
  if(agent.modelProfile)frag.append(el('span','pill '+(agent.dataEgress?'err':'local'),agent.dataEgress?'CLOUD':'LOCAL'));
  entry.meta.replaceChildren(frag);
}

function renderWindowSessions(entry){
  const box=entry.sessionList;
  if(!box)return;
  if(!entry.sessionsLoaded&&!entry.sessionError){
    box.replaceChildren(el('div','muted small',I18N.t('загрузка…')));
    return;
  }
  const list=entry.sessions||[];
  if(entry.sessionError&&!list.length){
    box.replaceChildren(el('div','muted small',I18N.t('сессии недоступны')));
    return;
  }
  if(!list.length){
    box.replaceChildren(el('div','muted small',I18N.t('Сессий пока нет')));
    return;
  }
  const frag=document.createDocumentFragment();
  const current=entry.chat&&entry.chat.thread;
  list.slice(0,50).forEach(session=>{
    const title=(session.preview||'').trim()||I18N.t('sessions.untitled');
    const active=current===session.session;
    const row=el('button','agent-window-session'+(active?' is-active':''));
    row.type='button';
    row.dataset.session=session.session;
    if(active)row.setAttribute('aria-current','true');
    row.addEventListener('click',()=>openWindowSession(entry,session.session));
    const when=formatFullDate(session.updated_ms);
    row.title=session.session+' · '+title+' · '+when;
    const preview=el('span','agent-window-session-preview',title);
    preview.setAttribute('data-no-i18n','1');
    const age=el('span','agent-window-session-age',formatAge(session.updated_ms));
    row.append(preview,age);
    frag.append(row);
  });
  box.replaceChildren(frag);
}

// ---------- chat inside an agent window ----------
// The window owns its own chat thread/controller so independent agents can
// stream concurrently. The stream endpoint accepts `agent`, and the broker
// routes it to that agent's own socket; the global Chat tab keeps working.
function windowChatScroll(entry){
  const box=entry.chatThread;
  if(box)box.scrollTop=box.scrollHeight;
}
function windowChatEmpty(entry){
  const box=entry.chatThread;
  if(!box||box.querySelector('.agent-window-chat-empty'))return;
  const isAppManager=!!(entry&&entry.agent&&entry.agent.id==='a-app-manager');
  const wrap=el('div','empty-state agent-window-chat-empty');
  const mark=el('div','empty-mark','H');
  mark.setAttribute('aria-hidden','true');
  const title=isAppManager?'Менеджер приложений готов':'Агент готов к работе';
  const description=isAppManager
    ?'Опишите приложение — app-manager создаст манифест, проверит и установит его, а на опасные шаги запросит подтверждение.'
    :'Опишите задачу — агент покажет план, вызовы инструментов и попросит подтверждение на опасные шаги.';
  wrap.append(mark,el('h2',null,I18N.t(title)),el('p',null,I18N.t(description)));
  const suggestions=el('div','suggestions');
  const prompts=isAppManager?APP_MANAGER_PROMPTS:DEFAULT_PROMPTS;
  for(const prompt of prompts){
    const btn=el('button','suggestion',prompt);
    btn.type='button';
    btn.dataset.prompt=prompt;
    btn.addEventListener('click',()=>{
      const input=entry.chatInput;
      if(!input)return;
      input.value=btn.dataset.prompt||prompt;
      input.focus();
      input.dispatchEvent(new Event('input'));
    });
    suggestions.append(btn);
  }
  wrap.append(suggestions);
  box.append(wrap);
}
function clearWindowChatEmpty(entry){
  const box=entry.chatThread;
  const placeholder=box&&box.querySelector('.agent-window-chat-empty');
  if(placeholder)placeholder.remove();
}
function appendWindowMessage(entry,role,text){
  clearWindowChatEmpty(entry);
  const wrap=el('div','msg '+role);
  const bubble=el('div','bubble',text==null?'':String(text));
  wrap.append(bubble);
  entry.chatThread.append(wrap);
  windowChatScroll(entry);
  return bubble;
}
function updateWindowChatStatus(entry,text){
  if(entry.chatStatus)entry.chatStatus.textContent=text||'';
}
function updateWindowChatBusy(entry){
  const c=entry.chat;
  if(!c||!entry.chatSend)return;
  entry.chatSend.disabled=!!c.busy;
  entry.chatStop.hidden=!c.busy;
  entry.chatThread.setAttribute('aria-busy',c.busy?'true':'false');
  if(c.busy)updateWindowChatStatus(entry,I18N.t('выполняется…'));
  if(typeof syncWindowComposerControls==='function')syncWindowComposerControls(entry);
}
function windowChatNotice(entry,kind,text){
  if(!entry.chatApproval)return;
  entry.chatApproval.replaceChildren(el('div','banner '+kind,text));
}
function windowToolCard(entry,id,name){
  const c=entry.chat;
  let card=c.tools.get(id);
  if(card)return card;
  clearWindowChatEmpty(entry);
  const details=el('details','tool');
  const summary=el('summary','',name||'tool');
  const args=el('div','muted','');
  const body=el('div','muted','');
  details.append(summary,args,body);
  entry.chatThread.append(details);
  card={details,summary,args,body,argsText:''};
  c.tools.set(id,card);
  c.assistant=null;
  windowChatScroll(entry);
  return card;
}
function windowReasoningRow(entry){
  const c=entry.chat;
  if(c.reasoning)return c.reasoning;
  clearWindowChatEmpty(entry);
  const root=el('div','reasoning'); root.dataset.state='running';
  const head=el('button','reasoning-head'); head.type='button'; head.setAttribute('aria-expanded','false');
  const icon=el('img','reasoning-icon'); icon.src='/logo-spin.gif'; icon.alt=''; icon.setAttribute('aria-hidden','true');
  const title=el('span','reasoning-title',I18N.t('Размышление'));
  const dot=el('span','reasoning-dot'); dot.setAttribute('aria-hidden','true');
  const summary=el('span','reasoning-summary');
  const chevron=el('span','reasoning-chevron','›'); chevron.setAttribute('aria-hidden','true');
  head.append(icon,title,dot,summary,chevron);
  const body=el('div','reasoning-body'); body.id='window-reasoning-'+(++reasoningId);
  head.setAttribute('aria-controls',body.id);
  const status=el('span','sr-only');
  root.append(head,body,status);
  head.addEventListener('click',()=>{
    const open=root.dataset.expanded!=='1';
    if(open)root.dataset.expanded='1'; else delete root.dataset.expanded;
    head.setAttribute('aria-expanded',open?'true':'false');
    if(open)body.scrollTop=body.scrollHeight;
  });
  entry.chatThread.append(root);
  c.reasoning={root,head,summary,body,status,icon,text:'',running:true,timer:null};
  windowChatScroll(entry);
  return c.reasoning;
}
function windowRenderReasoning(entry){
  const r=entry&&entry.chat&&entry.chat.reasoning; if(!r)return;
  r.timer=null;
  const summary=reasoningSummary(r.text,r.running);
  r.summary.textContent=summary;
  if(summary)r.root.dataset.preview='1'; else delete r.root.dataset.preview;
  r.body.textContent=r.text;
  r.status.textContent=r.running?I18N.t('размышляет…'):'';
  if(r.root.dataset.expanded==='1')r.body.scrollTop=r.body.scrollHeight;
  windowChatScroll(entry);
}
function windowFinishReasoning(entry){
  const r=entry&&entry.chat&&entry.chat.reasoning; if(!r)return;
  if(r.timer){clearTimeout(r.timer);r.timer=null;}
  r.running=false; r.root.dataset.state='ok';
  if(r.icon)r.icon.src='/logo-spin-frame.png';
  windowRenderReasoning(entry);
}
function windowResetReasoning(entry){
  const r=entry&&entry.chat&&entry.chat.reasoning;
  if(r&&r.timer)clearTimeout(r.timer);
  if(entry&&entry.chat)entry.chat.reasoning=null;
}
function windowApprovalRequired(entry,v){
  clearWindowChatEmpty(entry);
  const card=el('div','approval-card');
  const head=el('div','approval-head');
  head.append(el('span','','⚠'),el('span','',I18N.t('Требуется подтверждение')));
  card.append(head);
  card.append(el('div','approval-target',I18N.t('Инструмент: ')+String(v.tool||'tool')+' · '+(v.question||'')));
  const session=v.session||entry.chat.thread||'';
  const actions=el('div','approval-actions');
  const approve=el('button','primary',I18N.t('Подтвердить действие')); approve.type='button';
  const deny=el('button','danger',I18N.t('Отклонить')); deny.type='button';
  const grantable=GRANTABLE_TOOLS.includes(String(v.tool||''));
  const forSession=grantable?el('button','',I18N.t('Разрешить для сессии')):null;
  if(forSession)forSession.type='button';
  const decide=async(allow,scope)=>{
    if(!session||!v.state_digest){
      windowChatNotice(entry,'err',I18N.t('Нет session/state_digest — обновите approval.'));
      return;
    }
    approve.disabled=true; deny.disabled=true; if(forSession)forSession.disabled=true;
    try{
      const r=await fetch('/api/approvals',{
        method:'POST',
        headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},
        body:JSON.stringify({session,agent:entry.agent.id,allow,state_digest:v.state_digest,scope:scope||'once'})
      });
      const text=await r.text();
      if(!r.ok)throw new Error(text);
      let data={}; try{data=JSON.parse(text)}catch(_){/* keep empty */}
      const status=String(data.status||'');
      if(status==='error'){
        windowChatNotice(entry,'err',I18N.t('Агент не завершил действие: ')+(data.message||I18N.t('ошибка без текста')));
      }else if(status==='approval_required'){
        if(data.session)entry.chat.thread=String(data.session);
        windowApprovalRequired(entry,data);
      }else{
        windowChatNotice(entry,'info',allow
          ?(scope==='session'?I18N.t('Инструмент разрешён для этой сессии.'):I18N.t('Действие подтверждено.'))
          :I18N.t('Действие отклонено.'));
        if(data&&data.answer)appendWindowMessage(entry,'assistant',String(data.answer));
        else await syncWindowThreadAfterApproval(entry,session);
        load();
      }
    }catch(err){
      windowChatNotice(entry,'err',I18N.t('Не удалось ')+(allow?I18N.t('подтвердить'):I18N.t('отклонить'))+': '+err);
    }finally{
      approve.disabled=false; deny.disabled=false; if(forSession)forSession.disabled=false;
    }
  };
  approve.addEventListener('click',()=>decide(true,'once'));
  deny.addEventListener('click',()=>decide(false,'once'));
  if(forSession)forSession.addEventListener('click',()=>decide(true,'session'));
  actions.append(approve);
  if(forSession)actions.append(forSession);
  actions.append(deny);
  card.append(actions);
  if(forSession)card.append(el('div','approval-note',I18N.t('«Для сессии»: инструмент будет выполняться без подтверждения до конца сессии (24 ч) или до отзыва. Решение пишется в audit.')));
  card.append(el('div','approval-note',I18N.t('Решение будет записано в audit и выполнено в песочнице.')));
  if(session)card.append(el('div','approval-note mono','session: '+session));
  if(v.state_digest)card.append(el('div','approval-note mono','state_digest: '+v.state_digest));
  if(v.arguments)card.append(el('pre','approval-args',JSON.stringify(v.arguments,null,2)));
  entry.chatApproval.replaceChildren(card);
  windowChatScroll(entry);
}
// The agent blocks inside ask_user while its stream stays open. The chat
// composer is disabled for the whole run, so the question gets its own answer
// box (with one-click options) that uses the separate /api/answer channel.
function windowQuestionAnswer(entry,v){
  const session=String(v.session||entry.chat.thread||'');
  const options=Array.isArray(v.options)?v.options.map(String).filter(Boolean):[];
  const card=el('div','approval-card question-card');
  const head=el('div','approval-head');
  head.append(el('span','','❓'),el('span','',I18N.t('Вопрос агента')));
  card.append(head);
  card.append(el('div','approval-target',String(v.question||'')));
  const actions=el('div','approval-actions');
  const input=el('input','question-input');
  input.type='text';
  input.placeholder=I18N.t('Ответ…');
  input.setAttribute('aria-label',I18N.t('Ответ на вопрос агента'));
  const sendBtn=el('button','primary',I18N.t('Ответить'));
  sendBtn.type='button';
  const controls=el('div','question-answer');
  controls.append(input,sendBtn);
  const status=el('div','approval-note','');
  const send=async text=>{
    const value=String(text||'').trim();
    if(!value){input.focus();return;}
    if(!session){status.textContent=I18N.t('Нет session для ответа.');return;}
    sendBtn.disabled=true; input.disabled=true;
    actions.querySelectorAll('button').forEach(btn=>{btn.disabled=true;});
    try{
      const r=await fetch('/api/answer',{
        method:'POST',
        headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},
        body:JSON.stringify({session,agent:entry.agent.id,answer:value})
      });
      const raw=await r.text();
      let data={}; try{data=JSON.parse(raw)}catch(_){/* keep empty */}
      if(!r.ok||data.error)throw new Error(typeof data.error==='string'?data.error:(raw||'http '+r.status));
      appendWindowMessage(entry,'user',value);
      entry.chatApproval.replaceChildren(el('div','banner info',I18N.t('Ответ отправлен агенту.')));
    }catch(err){
      status.textContent=I18N.t('Не удалось отправить ответ: ')+err;
      sendBtn.disabled=false; input.disabled=false;
      actions.querySelectorAll('button').forEach(btn=>{btn.disabled=false;});
    }
  };
  options.forEach(option=>{
    const btn=el('button','',option); btn.type='button';
    btn.addEventListener('click',()=>send(option));
    actions.append(btn);
  });
  if(options.length)card.append(actions);
  sendBtn.addEventListener('click',()=>send(input.value));
  input.addEventListener('keydown',ev=>{
    if(ev.key==='Enter'&&!ev.shiftKey){ev.preventDefault();send(input.value);}
  });
  card.append(controls,status);
  entry.chatApproval.replaceChildren(card);
  windowChatScroll(entry);
  input.focus();
}
async function syncWindowThreadAfterApproval(entry,session){
  if(!session)return;
  try{
    const r=await fetch('/api/sessions/events?id='+encodeURIComponent(entry.agent.id)+'&session='+encodeURIComponent(session)+'&limit=100',{cache:'no-store'});
    if(!r.ok)return;
    const data=await r.json();
    const assistants=(data.events||[]).filter(ev=>ev.type==='assistant.message');
    const last=assistants[assistants.length-1];
    const content=last&&last.data&&last.data.content;
    if(!content)return;
    const seen=[...entry.chatThread.querySelectorAll('.msg.assistant .bubble')].some(b=>b.textContent===content);
    if(!seen)appendWindowMessage(entry,'assistant',String(content));
  }catch(_){/* keep the streamed view */}
}
function renderWindowTranscriptEvent(entry,ev,index){
  const type=ev.type||''; const d=ev.data||{};
  if(type==='user.message'){
    appendWindowMessage(entry,'user',d.content||'');
  }else if(type==='assistant.message'){
    appendWindowMessage(entry,'assistant',d.content||'');
  }else if(type==='tool.call'){
    const card=windowToolCard(entry,'hist-'+index+'-'+(d.tool||'tool'),d.tool||'tool');
    card.argsText=JSON.stringify(d.arguments||{});
    card.args.textContent=card.argsText;
  }else if(type==='tool.result'){
    const card=windowToolCard(entry,'hist-'+index+'-'+(d.tool||'tool'),d.tool||'tool');
    card.details.className='tool '+(d.ok?'ok':'err');
    card.body.textContent=String(d.observation||'');
  }else if(type==='approval.request'||type==='approval.denied'||type==='error'){
    clearWindowChatEmpty(entry);
    entry.chatThread.append(el('div','banner warn',type+': '+JSON.stringify(d).slice(0,300)));
  }
}
async function openWindowSession(entry,session){
  const c=entry.chat;
  if(c.controller){try{c.controller.abort()}catch(_){/* ignore */}
    c.controller=null;}
  c.busy=false;
  updateWindowChatBusy(entry);
  c.thread=session; c.assistant=null; c.tools.clear();
  entry.chatApproval.replaceChildren();
  entry.chatThread.replaceChildren();
  updateWindowChatStatus(entry,I18N.t('загрузка…'));
  try{
    const r=await fetch('/api/sessions/events?id='+encodeURIComponent(entry.agent.id)+'&session='+encodeURIComponent(session),{cache:'no-store'});
    if(!r.ok)throw new Error('http '+r.status);
    const data=await r.json();
    (data.events||[]).forEach((ev,index)=>renderWindowTranscriptEvent(entry,ev,index));
    try{
      const mr=await fetch('/api/sessions/model?id='+encodeURIComponent(entry.agent.id)+'&session='+encodeURIComponent(session),{cache:'no-store'});
      if(mr.ok){const md=await mr.json(); c.model=md.profile||null; c.modelSource=md.source||null;}
    }catch(_){/* the selector falls back to the agent default */}
    if(data.truncated)entry.chatThread.append(el('div','muted small',I18N.t('Показаны последние события (история обрезана).')));
    if(!entry.chatThread.childElementCount)windowChatEmpty(entry);
    updateWindowChatStatus(entry,'thread: '+session);
    syncWindowComposerControls(entry);
    windowChatScroll(entry);
    renderWindowSessions(entry);
  }catch(err){
    windowChatEmpty(entry);
    updateWindowChatStatus(entry,'');
    windowChatNotice(entry,'err',I18N.t('Не удалось открыть ')+session+': '+err);
  }
}
function defaultAssistantId(){
  const da=lastStatus&&lastStatus.default_agent;
  return (da&&!da.error&&da.id)||'a-assistant';
}
async function openAssistantSession(session){
  setView('desktop');
  const id=defaultAssistantId();
  let entry=desktopWindows.get(id);
  if(!entry){
    openDesktopIcon(id);
    for(let i=0;i<30&&!desktopWindows.has(id);i++)await new Promise(resolve=>setTimeout(resolve,100));
    entry=desktopWindows.get(id);
  }
  if(!entry)return;
  focusDesktopWindow(id);
  await openWindowSession(entry,session);
}
async function newAssistantChat(){
  setView('desktop');
  const id=defaultAssistantId();
  let entry=desktopWindows.get(id);
  if(!entry){
    await openDesktopIcon(id);
    for(let i=0;i<30&&!desktopWindows.has(id);i++)await new Promise(resolve=>setTimeout(resolve,100));
    entry=desktopWindows.get(id);
  }
  if(!entry)return;
  focusDesktopWindow(id);
  const c=entry.chat;
  if(c.controller){try{c.controller.abort()}catch(_){/* ignore */}
    c.controller=null;}
  c.thread=null; c.model=null; c.modelSource=null; c.busy=false; c.assistant=null; c.tools.clear();
  c.steps=0; c.tokensIn=0; c.tokensOut=0;
  entry.chatApproval.replaceChildren();
  entry.chatThread.replaceChildren();
  windowChatEmpty(entry);
  updateWindowChatBusy(entry);
  updateWindowChatStatus(entry,'');
  entry.chatInput.value='';
  entry.chatInput.style.height='';
  syncWindowComposerControls(entry);
  entry.chatInput.focus();
}

function handleWindowAgui(entry,ev){
  const c=entry.chat;
  const type=ev.type||'';
  if(type==='RUN_STARTED'){
    if(ev.threadId)c.thread=ev.threadId;
    if(!c.model)c.model=agentDefaultModel(entry.agent.id)||null;
    c.busy=true; c.steps=0; c.assistant=null; c.tools.clear();
    windowFinishReasoning(entry); windowResetReasoning(entry);
    entry.chatApproval.replaceChildren();
    updateWindowChatBusy(entry);
    // The transcript exists before start is emitted; show the new session in
    // the sidebar now rather than waiting for the stream to finish.
    if(ev.threadId)loadWindowSessions(entry);
    return;
  }
  if(type==='STEP_STARTED'){
    windowFinishReasoning(entry); windowResetReasoning(entry);
    c.steps=Number(ev.step)||c.steps+1;
    updateWindowChatStatus(entry,I18N.t(' · шаг ')+c.steps);
    return;
  }
  if(type==='TEXT_MESSAGE_CONTENT'){
    clearWindowChatEmpty(entry);
    if(!c.assistant||!c.assistant.isConnected)c.assistant=appendWindowMessage(entry,'assistant','');
    c.assistant.textContent+=String(ev.delta||'');
    windowChatScroll(entry);
    return;
  }
  if(type==='TOOL_CALL_START'){
    windowFinishReasoning(entry); windowResetReasoning(entry);
    windowToolCard(entry,ev.toolCallId||('call-'+(ev.toolCallName||'tool')),ev.toolCallName||'tool');
    return;
  }
  if(type==='TOOL_CALL_ARGS'){
    const card=windowToolCard(entry,ev.toolCallId||'tool','tool');
    card.argsText+=String(ev.delta||'');
    card.args.textContent=card.argsText;
    windowChatScroll(entry);
    return;
  }
  if(type==='TOOL_CALL_RESULT'){
    const card=windowToolCard(entry,ev.toolCallId||'tool','tool');
    if(ev.meta&&ev.meta.title)card.summary.textContent=ev.meta.title;
    card.details.className='tool '+(ev.isError?'err':'ok');
    card.body.textContent=(card.argsText?card.argsText+'\n\n':'')+String(ev.content||'');
    windowChatScroll(entry);
    return;
  }
  if(type==='CUSTOM'){
    if(ev.name==='harness.approval.required'){
      windowApprovalRequired(entry,ev.value||{});
    }else if(ev.name==='harness.user.question'){
      const v=ev.value||{}; const question=String(v.question||'');
      if(question){
        appendWindowMessage(entry,'assistant','❓ '+question);
        windowQuestionAnswer(entry,v);
      }
    }else if(ev.name==='harness.reasoning'){
      const r=windowReasoningRow(entry);
      r.text+=((ev.value&&ev.value.delta)||'');
      if(!r.timer)r.timer=setTimeout(()=>windowRenderReasoning(entry),80);
      windowChatScroll(entry);
    }else if(ev.name==='harness.todos'){
      const items=(ev.value&&ev.value.todos)||[];
      const text=items.map(t=>{const s=(t&&t.status)||'pending';const mark=s==='completed'?'[x]':s==='in_progress'?'[~]':'[ ]';return mark+' '+String((t&&t.content)||'')}).join('\n');
      appendWindowMessage(entry,'assistant',I18N.t('План:\n')+(text||'—'));
    }else if(ev.name==='harness.ui'){
      const messages=(ev.value&&ev.value.messages)||[];
      const app=appWidgets.get(entry.agent.id);
      if((app&&(app.a2ui||appViews(app).length))||(entry.appView&&entry.appView.a2ui)){
        if(app)applyAppMessages(app,messages);
        else if(entry.appView&&entry.appView.a2ui)entry.appView.a2ui.apply(messages);
      }else{
        entry.appProbed=false;
        if(app)app.railProbed=false;
        mountWindowAgentApp(entry);
      }
    }
    return;
  }
  if(type==='RUN_FINISHED'){
    windowFinishReasoning(entry); windowResetReasoning(entry);
    if(entry.chatApproval){const stale=entry.chatApproval.querySelector('.question-card');if(stale)stale.remove();}
    const result=ev.result||{};
    if(typeof result.answer==='string'&&result.answer!==''){
      if(!c.assistant||!c.assistant.isConnected)c.assistant=appendWindowMessage(entry,'assistant','');
      c.assistant.textContent=result.answer;
    }
    if(result.steps!=null)c.steps=Number(result.steps)||0;
    c.tokensIn=Number(result.tokensIn)||0;
    c.tokensOut=Number(result.tokensOut)||0;
    c.busy=false;
    updateWindowChatBusy(entry);
    updateWindowChatStatus(entry,I18N.t('шагов: ')+c.steps+' · '+I18N.t('токены: ')+c.tokensIn+'→'+c.tokensOut);
    return;
  }
  if(type==='RUN_ERROR'){
    windowFinishReasoning(entry); windowResetReasoning(entry);
    if(entry.chatApproval){const stale=entry.chatApproval.querySelector('.question-card');if(stale)stale.remove();}
    c.busy=false;
    updateWindowChatBusy(entry);
    updateWindowChatStatus(entry,'');
    if(contextWindowExceeded(ev.message)){
      windowChatNotice(entry,'warn',I18N.t('Контекст модели превышен. Сократите диалог или начните новый чат.')+' — '+(ev.message||'agent error'));
    }else{
      windowChatNotice(entry,'err',I18N.t('Ошибка выполнения: ')+(ev.message||'agent error'));
    }
  }
}
async function sendWindowMessage(entry){
  const c=entry.chat;
  const input=entry.chatInput;
  const message=(input.value||'').trim();
  if(!message||c.busy)return;
  input.value=''; input.style.height='';
  entry.chatApproval.replaceChildren();
  clearWindowChatEmpty(entry);
  appendWindowMessage(entry,'user',message);
  const controller=new AbortController();
  c.controller=controller;
  c.busy=true; c.steps=0; c.tokensIn=0; c.tokensOut=0; c.assistant=null; c.tools.clear();
  updateWindowChatBusy(entry);
  const payload={message,agent:entry.agent.id};
  if(c.thread)payload.session=c.thread;
  if(chatState&&chatState.accessMode)payload.access=chatState.accessMode;
  try{
    const res=await fetch('/api/agui',{
      method:'POST',
      headers:{'Content-Type':'application/json'},
      body:JSON.stringify(payload),
      signal:controller.signal
    });
    if(!res.ok||!res.body)throw new Error('http '+res.status+(res.status===503?I18N.t(' (модель загружается)'):''));
    const reader=res.body.getReader();
    const dec=new TextDecoder();
    let buf='';
    while(true){
      const {value,done}=await reader.read();
      if(done)break;
      buf+=dec.decode(value,{stream:true});
      let idx;
      while((idx=buf.indexOf('\n\n'))>=0){
        const frame=buf.slice(0,idx); buf=buf.slice(idx+2);
        const line=frame.split('\n').find(x=>x.startsWith('data: '));
        if(!line)continue;
        let parsed; try{parsed=JSON.parse(line.slice(6));}catch(_){continue;}
        handleWindowAgui(entry,parsed);
      }
    }
    c.busy=false;
    updateWindowChatBusy(entry);
  }catch(err){
    if(err.name==='AbortError'){
      windowChatNotice(entry,'info',I18N.t('Отображение остановлено. Агент продолжает работу на сервере, результат останется в журнале сессии.'));
    }else{
      windowChatNotice(entry,'err',I18N.t('Не удалось получить ответ: ')+err);
    }
    c.busy=false;
    updateWindowChatBusy(entry);
  }finally{
    if(c.controller===controller)c.controller=null;
    updateWindowChatBusy(entry);
    loadWindowSessions(entry);
  }
}

function loadWindowSessions(entry){
  if(!entry||entry.sessionBusy)return;
  entry.sessionBusy=true;
  fetch('/api/sessions?id='+encodeURIComponent(entry.agent.id),{cache:'no-store'})
    .then(async r=>{
      if(!r.ok)throw new Error('http '+r.status);
      return r.json();
    })
    .then(data=>{
      entry.sessionBusy=false;
      entry.sessionsLoaded=true;
      entry.sessionError='';
      const list=Array.isArray(data.sessions)?data.sessions:[];
      const sig=JSON.stringify(list.map(s=>[s.session,s.updated_ms,s.events,s.preview]));
      if(sig!==entry.sessionSig){
        entry.sessionSig=sig;
        entry.sessions=list;
        renderWindowSessions(entry);
      }
    })
    .catch(err=>{
      entry.sessionBusy=false;
      entry.sessionsLoaded=true;
      entry.sessionError=String(err&&err.message||err);
      renderWindowSessions(entry);
    });
}

function refreshDesktopSessions(){
  if(document.hidden||desktopViewName()!=='desktop')return;
  const now=Date.now();
  for(const entry of desktopWindows.values()){
    if(entry.root.hidden)continue;
    if(now-(entry.sessionsFetchedAt||0)<4000)continue;
    entry.sessionsFetchedAt=now;
    loadWindowSessions(entry);
  }
}

function unmountWindowAgentApp(entry){
  if(entry.appSidebar){
    entry.appSidebar.replaceChildren();
    entry.appSidebar.hidden=true;
  }
  if(entry.sidebar)entry.sidebar.classList.remove('has-app-sidebar');
  entry.sidebarView=null;
  const view=entry.appView;
  if(!view)return;
  const app=appWidgets.get(entry.agent.id);
  if(app&&Array.isArray(app.views)){
    const index=app.views.indexOf(view);
    if(index>=0)app.views.splice(index,1);
  }
  view.a2ui=null;
  view.iframe=null;
  entry.appView=null;
  entry.appFailed=false;
}

function mountWindowAgentApp(entry){
  const agent=entry.agent;
  if(!agent)return;
  if(entry.appView||entry.appMounting||entry.appFailed||entry.appProbed)return;
  const app=appWidgets.get(agent.id);
  entry.appMounting=true;
  entry.appSlot.hidden=false;
  const box=el('div','agent-window-app-content');
  const body=el('div','agent-app-body');
  const result=el('div','agent-app-result');
  box.append(body,result);
  entry.appSlot.replaceChildren(box);
  const item={id:agent.id,name:agent.name};
  fetch('/api/agents/ui?id='+encodeURIComponent(agent.id),{cache:'no-store'})
    .then(r=>r.ok?r.json():Promise.reject(new Error('http '+r.status)))
    .then(payload=>{
      if(!desktopWindows.has(agent.id)){entry.appMounting=false;return;}
      const ui=payload.ui;
      if(!ui){
        entry.appProbed=true;
        entry.appMounting=false;
        entry.appSlot.hidden=true;
        entry.appSlot.replaceChildren();
        return;
      }
      if(ui.protocol==='a2ui/1.0'){
        const messages=ui.messages||[];
        if(!messages.length&&Array.isArray(ui.widget_messages)&&ui.widget_messages.length){
          entry.appProbed=true;
          entry.appMounting=false;
          entry.appSlot.hidden=true;
          entry.appSlot.replaceChildren();
          return;
        }
        const view={a2ui:null,iframe:null,result,agentId:agent.id,surfaceId:uiSurfaceId(ui)};
        try{
          const state=A2UI.mount(body,{
            messages,
            agentId:agent.id,
            onAction:act=>executeUiAction(item,act.name,act.context,result,app,ui,{surfaceId:view.surfaceId})
          });
          view.a2ui=state;
          view.ui=ui;
          if(app){
            if(!app.ui)app.ui=ui;
            if(!Array.isArray(app.views))app.views=[];
            app.views.push(view);
          }
          if(entry.appSidebar&&Array.isArray(ui.sidebar_messages)&&ui.sidebar_messages.length){
            try{
              entry.sidebarView=A2UI.mount(entry.appSidebar,{
                messages:ui.sidebar_messages,
                agentId:agent.id,
                onAction:act=>executeUiAction(item,act.name,act.context,result,app,ui,{surfaceId:(Array.isArray(ui.sidebar_messages)&&ui.sidebar_messages[0]&&ui.sidebar_messages[0].createSurface&&ui.sidebar_messages[0].createSurface.surfaceId)||'sidebar'})
              });
              entry.appSidebar.hidden=false;
              entry.sidebar.classList.add('has-app-sidebar');
            }catch(e){entry.appSidebar.replaceChildren(el('div','a2ui-missing','ui error: '+e.message));}
          }
          entry.appView=view;
        }catch(e){appError(body,e.message||e);entry.appFailed=true;}
        entry.appMounting=false;
        return;
      }
      if(ui.protocol==='mcp-app/1'){
        fetch('/api/ui/cap',{cache:'no-store'}).then(r=>r.json()).then(cap=>{
          if(!desktopWindows.has(agent.id)){entry.appMounting=false;return;}
          const iframe=el('iframe','agent-app-frame');
          iframe.setAttribute('sandbox','allow-scripts');
          iframe.setAttribute('referrerpolicy','no-referrer');
          iframe.title=agent.name||agent.id;
          iframe.src=payload.asset_base+'/'+ui.entry+'?cap='+encodeURIComponent(cap.cap||'');
          iframe.style.width='100%';
          iframe.style.height='100%';
          iframe.style.minHeight='180px';
          iframe.style.border='0';
          body.replaceChildren(iframe);
          const view={a2ui:null,iframe,result,agentId:agent.id};
          if(app){
            if(!app.ui)app.ui=ui;
            if(!Array.isArray(app.views))app.views=[];
            app.views.push(view);
          }
          entry.appView=view;
          entry.appMounting=false;
        }).catch(e=>{appError(body,I18N.t('нет capability: ')+e);entry.appMounting=false;});
        return;
      }
      appError(body,I18N.t('неизвестный протокол UI: ')+ui.protocol);
      entry.appFailed=true;
      entry.appMounting=false;
    })
    .catch(e=>{appError(body,e.message||e);entry.appFailed=true;entry.appMounting=false;});
}

function togglePinnedWidget(entry,id){
  if(pinnedWidgets.has(id))pinnedWidgets.delete(id);
  else pinnedWidgets.add(id);
  savePinnedWidgets();
  const catalog=(lastStatus&&lastStatus.catalog&&!lastStatus.catalog.error)?lastStatus.catalog:(lastGood.catalog||{});
  renderApps(catalog);
  if(entry&&entry.agent)updateDesktopWindow(entry,entry.agent);
}

function closeWindowPopups(){
  for(const node of document.querySelectorAll('.agent-window-popup'))node.remove();
  for(const btn of document.querySelectorAll('.agent-window-composer [aria-expanded="true"]'))btn.setAttribute('aria-expanded','false');
}
function openWindowPopup(anchor,items){
  closeWindowPopups();
  const menu=el('div','access-menu agent-window-popup');
  for(const item of items){
    const btn=el('button','access-item'+(item.active?' is-active':''));
    btn.type='button';
    btn.setAttribute('role','menuitem');
    btn.append(el('span','access-item-label',item.label));
    if(item.active)btn.append(el('span','access-check','✓'));
    btn.addEventListener('click',()=>{closeWindowPopups();item.action();});
    menu.append(btn);
  }
  document.body.append(menu);
  const rect=anchor.getBoundingClientRect();
  const height=menu.offsetHeight;
  menu.style.left=Math.max(8,Math.min(rect.left,window.innerWidth-menu.offsetWidth-8))+'px';
  menu.style.top=Math.max(8,rect.top-height-8)+'px';
  anchor.setAttribute('aria-expanded','true');
}
function openWindowActionsMenu(entry){
  const isAppManager=!!(entry&&entry.agent&&entry.agent.id==='a-app-manager');
  openWindowPopup(entry.moreBtn,[
    isAppManager
      ? {label:I18N.t('Добавить приложение'),action:()=>openAppBuilder(entry)}
      : {label:I18N.t('Новый диалог'),action:()=>resetWindowChat(entry)},
    ...(isAppManager?[{label:I18N.t('Новый диалог'),action:()=>resetWindowChat(entry)}]:[]),
    {label:I18N.t('Система'),action:()=>setView('system')},
    {label:I18N.t('Настройки моделей'),action:()=>openSettings()},
    {label:I18N.t('Инструменты'),action:()=>{setView('system');document.getElementById('toolName')?.scrollIntoView({block:'center'});}}
  ]);
}
function openWindowAccessMenu(entry){
  openWindowPopup(entry.modeChip,ACCESS_MODES.map(mode=>({
    label:I18N.t(mode.label),
    active:mode.id===chatState.accessMode,
    action:()=>setAccessMode(mode.id)
  })));
}
function syncWindowComposerControls(entry){
  if(!entry)return;
  if(entry.modeChip){
    const label=accessLabel(chatState.accessMode);
    if(entry.modeLabel)entry.modeLabel.textContent=label;
    entry.modeChip.dataset.mode=chatState.accessMode;
    entry.modeChip.title=I18N.t('Режим доступа: ')+label+' · '+
      (chatState.accessMode==='full'?I18N.t('без подтверждений (sandbox сохраняется)'):
       chatState.accessMode==='workspace'?I18N.t('запись в /work без подтверждения; остальное — approval'):
       I18N.t('только чтение; запись и выполнение запрещены'));
  }
  const select=entry.modelSelect;
  if(!select)return;
  const models=statusModels();
  const profiles=availableModelProfiles(entry.agent.id,models);
  const selected=entry.chat.model||agentDefaultModel(entry.agent.id)||'';
  const source=entry.chat.modelSource;
  const prefix=source==='user'?I18N.t('Модель сессии: '):I18N.t('Модель по умолчанию агента: ');
  fillModelSelect(select,profiles,selected,!!entry.chat.busy,prefix+(selected||'—'));
}
function syncWindowComposerControlsAll(){
  for(const entry of desktopWindows.values())syncWindowComposerControls(entry);
}
async function ensureWindowSession(entry){
  const c=entry.chat;
  if(c.thread)return {session:c.thread,profile:c.model,source:c.modelSource||'agent_default'};
  const r=await fetch('/api/sessions/create',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({agent:entry.agent.id})});
  const text=await r.text(); let data={}; try{data=JSON.parse(text)}catch(_){}
  if(!r.ok)throw new Error(data.error||text);
  c.thread=data.session;
  c.model=data.profile||agentDefaultModel(entry.agent.id)||'';
  c.modelSource=data.source||'agent_default';
  return data;
}
async function setWindowSessionModel(entry,profile){
  const c=entry.chat;
  if(!profile||c.busy){syncWindowComposerControls(entry);return;}
  try{
    const created=await ensureWindowSession(entry);
    if(created.profile!==profile||c.model!==profile||c.modelSource!=='user'){
      const r=await fetch('/api/sessions/model',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({agent:entry.agent.id,session:c.thread,profile})});
      const text=await r.text(); let data={}; try{data=JSON.parse(text)}catch(_){}
      if(!r.ok)throw new Error(data.error||text);
      c.model=data.profile;
      c.modelSource='user';
    }
  }catch(e){
    windowChatNotice(entry,'err',I18N.t('Не удалось сменить модель сессии: ')+e);
  }
  syncWindowComposerControls(entry);
}
function resetWindowChat(entry){
  const c=entry.chat;
  if(c.controller){try{c.controller.abort()}catch(_){/* ignore */}
    c.controller=null;}
  c.thread=null; c.busy=false; c.assistant=null; c.tools.clear();
  c.model=null; c.modelSource=null;
  c.steps=0; c.tokensIn=0; c.tokensOut=0;
  entry.chatApproval.replaceChildren();
  entry.chatThread.replaceChildren();
  windowChatEmpty(entry);
  updateWindowChatBusy(entry);
  updateWindowChatStatus(entry,'');
  entry.chatInput.value='';
  entry.chatInput.style.height='';
  syncWindowComposerControls(entry);
}
document.addEventListener('click',ev=>{
  if(ev.target.closest('.agent-window-popup')||ev.target.closest('.agent-window-more')||ev.target.closest('.agent-window-mode'))return;
  closeWindowPopups();
});
document.addEventListener('keydown',ev=>{if(ev.key==='Escape')closeWindowPopups();});

function createDesktopWindow(agent,index){
  const host=$('desktopWindows');
  const area=host.getBoundingClientRect();
  const areaW=area.width||1200, areaH=area.height||600;
  const saved=desktopLayout.windows[agent.id];
  let rec;
  if(saved){
    rec=saved;
    rec.w=clampNumber(rec.w,280,Math.max(280,areaW-16));
    rec.h=clampNumber(rec.h,340,Math.max(340,areaH-16));
  }else{
    const w=Math.round(clampNumber(areaW*0.52,400,680));
    const h=Math.round(clampNumber(areaH*0.82,420,680));
    const iconColumn=document.querySelectorAll('.desktop-icon').length?96:0;
    const x=clampNumber(24+iconColumn+index*30,8,Math.max(8,areaW-w-8));
    const y=clampNumber(24+index*26,8,Math.max(8,areaH-h-8));
    rec={x,y,w,h,minimized:false,z:++desktopLayout.z};
    desktopLayout.windows[agent.id]=rec;
  }
  if(!rec.z)rec.z=++desktopLayout.z;

  const root=el('section','agent-window');
  root.dataset.agentId=agent.id;
  root.setAttribute('role','region');
  root.tabIndex=-1;

  const bar=el('header','agent-window-bar');
  const dot=el('span','dot running');
  const title=el('span','agent-window-title',agent.name||agent.id);
  title.setAttribute('data-no-i18n','1');
  const spacer=el('span','top-spacer');
  const power=el('span','agent-window-lifecycle');
  const stop=el('button','agent-window-lifecycle-stop');
  stop.type='button';
  stop.innerHTML=PAUSE_SVG;
  stop.title=I18N.t('Остановить агента');
  stop.setAttribute('aria-label',stop.title);
  stop.addEventListener('click',ev=>{ev.stopPropagation();stopDesktopAgent(agent.id);});
  const start=el('button','agent-window-lifecycle-start');
  start.type='button';
  start.innerHTML=PLAY_SVG;
  start.title=I18N.t('Запустить агента');
  start.setAttribute('aria-label',start.title);
  start.addEventListener('click',ev=>{ev.stopPropagation();startDesktopAgent(agent.id);});
  power.append(stop,start);
  const pin=el('button','agent-window-pin');
  pin.type='button';
  pin.hidden=true;
  pin.innerHTML=PIN_ANGLE_SVG;
  pin.addEventListener('click',ev=>{ev.stopPropagation();togglePinnedWidget(entry,agent.id);});
  const gear=el('button','agent-window-gear');
  gear.type='button';
  gear.innerHTML=GEAR_SVG;
  gear.title=I18N.t('Настройки агента');
  gear.setAttribute('aria-label',gear.title);
  gear.addEventListener('click',ev=>{ev.stopPropagation();openAgentEdit(agent.id);});
  const max=el('button','agent-window-max');
  max.type='button';
  max.innerHTML=FULLSCREEN_SVG;
  max.setAttribute('aria-pressed','false');
  max.title=I18N.t('Развернуть на весь экран');
  max.setAttribute('aria-label',max.title);
  max.addEventListener('click',ev=>{ev.stopPropagation();toggleDesktopMaximize(agent.id);});
  const min=el('button','agent-window-min');
  min.type='button';
  min.innerHTML=FULLSCREEN_EXIT_SVG;
  min.title=I18N.t('Свернуть');
  min.setAttribute('aria-label',min.title);
  min.addEventListener('click',ev=>{ev.stopPropagation();minimizeDesktopWindow(agent.id);});
  const hide=el('button','agent-window-hide agent-window-close');
  hide.innerHTML=CLOSE_SVG;
  hide.type='button';
  hide.title=I18N.t('Закрыть окно');
  hide.setAttribute('aria-label',hide.title);
  hide.addEventListener('click',ev=>{ev.stopPropagation();closeDesktopApplication(agent.id);});
  bar.append(dot,title,spacer,power,pin,gear,max,min,hide);

  const body=el('div','agent-window-body');
  let windowApps=null;
  let windowAppsList=null;
  let windowAppsAdd=null;
  // The installed-applications list is the app-manager ("Install programs")
  // surface only; regular agent windows are just their app + chat.
  if(agent.id==='a-app-manager'){
    windowApps=el('section','agent-window-apps');
    windowAppsList=el('div','agent-window-apps-list');
    windowAppsList.setAttribute('role','list');
    windowAppsList.setAttribute('aria-label',I18N.t('Установленные приложения'));
    windowAppsAdd=el('button','window-app-add');
    windowAppsAdd.type='button';
    windowAppsAdd.title=I18N.t('Добавить приложение');
    windowAppsAdd.setAttribute('aria-label',I18N.t('Добавить приложение'));
    const addMark=el('span','window-app-icon-mark','+');
    addMark.setAttribute('aria-hidden','true');
    const addLabel=el('span','window-app-add-label',I18N.t('Добавить приложение'));
    windowAppsAdd.append(addMark,addLabel);
    windowApps.append(windowAppsAdd,windowAppsList);
  }
  const appSlot=el('div','agent-window-app-slot'); appSlot.hidden=true;
  const sidebar=el('aside','agent-window-sidebar');
  sidebar.setAttribute('aria-label',I18N.t('Диалоги'));
  const sidebarExpanded=el('div','agent-window-sidebar-expanded');
  const sidebarHead=el('div','agent-window-sidebar-head');
  sidebarHead.append(el('h3',null,I18N.t('Диалоги')));
  const sidebarPin=el('button','agent-window-sidebar-pin');
  sidebarPin.type='button';
  sidebarPin.innerHTML=PIN_ANGLE_SVG;
  sidebarPin.setAttribute('aria-pressed','false');
  const sidebarCollapse=el('button','agent-window-sidebar-collapse','‹');
  sidebarCollapse.type='button';
  sidebarHead.append(sidebarPin,sidebarCollapse);
  const sidebarNew=el('button','new-chat agent-window-sidebar-new','＋ '+I18N.t('Новый диалог'));
  sidebarNew.type='button';
  const sessionList=el('div','agent-window-sidebar-sessions');
  sessionList.setAttribute('aria-label',I18N.t('Диалоги'));
  sidebarExpanded.append(sidebarHead,sidebarNew,sessionList);
  const sidebarCollapsed=el('div','agent-window-sidebar-collapsed');
  const sidebarExpand=el('button','agent-window-sidebar-expand','›');
  sidebarExpand.type='button';
  sidebarCollapsed.append(sidebarExpand);
  sidebar.append(sidebarExpanded,sidebarCollapsed);
  const appSidebar=el('div','agent-window-app-sidebar');
  appSidebar.hidden=true;
  sidebar.append(appSidebar);
  const chatBox=el('section','agent-window-chat');
  const dialogue=el('div','agent-window-dialogue');
  const chatHead=el('div','agent-window-section-head');
  chatHead.append(el('h3',null,I18N.t('Чат')));
  const chatStatus=el('span','agent-window-chat-status muted small');
  chatHead.append(chatStatus);
  const chatThread=el('div','agent-window-thread');
  chatThread.setAttribute('data-no-i18n','1');
  chatThread.setAttribute('aria-live','polite');
  const chatApproval=el('div','agent-window-approval');
  chatApproval.setAttribute('data-no-i18n','1');
  const chatForm=el('form','agent-window-composer agent-window-prompt');
  chatForm.setAttribute('autocomplete','off');
  const chatInput=el('textarea','agent-window-input');
  chatInput.rows=2;
  chatInput.placeholder=I18N.t('Отправьте задачу, /команды, @файлы или сеансы');
  chatInput.setAttribute('aria-label',I18N.t('Сообщение агенту'));
  const chatSend=el('button','send-btn primary agent-window-send','↑');
  chatSend.type='submit';
  chatSend.setAttribute('aria-label',I18N.t('Отправить'));
  const chatStop=el('button','send-btn stop agent-window-stop','■');
  chatStop.type='button';
  chatStop.hidden=true;
  chatStop.setAttribute('aria-label',I18N.t('Остановить'));
  const composerBar=el('div','agent-window-composer-bar');
  const composerLeft=el('div','agent-window-composer-left');
  const moreBtn=el('button','icon-round agent-window-more','＋');
  moreBtn.type='button';
  moreBtn.setAttribute('aria-label',I18N.t('Действия'));
  moreBtn.setAttribute('aria-haspopup','menu');
  moreBtn.setAttribute('aria-expanded','false');
  const modeChip=el('button','mode-chip agent-window-mode');
  modeChip.type='button';
  modeChip.setAttribute('aria-haspopup','menu');
  modeChip.setAttribute('aria-expanded','false');
  const modeLabel=el('span','agent-window-mode-label',accessLabel(chatState.accessMode));
  modeChip.append(el('span',null,'⛨'),modeLabel);
  composerLeft.append(moreBtn,modeChip);
  const composerRight=el('div','agent-window-composer-right');
  const modelSelect=el('select','model-select agent-window-model');
  modelSelect.setAttribute('aria-label',I18N.t('Модель'));
  composerRight.append(modelSelect,chatStop,chatSend);
  composerBar.append(composerLeft,composerRight);
  chatForm.append(chatInput,composerBar);
  dialogue.append(chatHead,chatThread,chatApproval);
  chatBox.append(dialogue,chatForm);
  const mainPane=el('div','agent-window-main');
  if(windowApps)mainPane.append(windowApps);
  mainPane.append(appSlot,chatBox);
  body.append(sidebar,mainPane);
  const resize=el('div','agent-window-resize');
  resize.setAttribute('aria-hidden','true');
  root.append(bar,body,resize);
  host.append(root);

  const entry={root,bar,body,dot,title,pinBtn:pin,maxBtn:max,minBtn:min,windowAppsList,appSlot,appView:null,appMounting:false,appFailed:false,
    agent,windowConfig:null,stopBtn:stop,startBtn:start,appsSig:'',
    sidebar,sidebarPin,sidebarCollapse,sidebarExpand,sidebarNew,sessionList,appSidebar,sidebarView:null,
    sessions:null,sessionsLoaded:false,sessionError:'',sessionBusy:false,sessionSig:'',sessionsFetchedAt:0,
    chatBox,chatStatus,chatThread,chatApproval,chatInput,chatSend,chatStop,
    moreBtn,modeChip,modeLabel,modelSelect,
    chat:{thread:null,model:null,modelSource:null,controller:null,busy:false,assistant:null,tools:new Map(),reasoning:null,steps:0,tokensIn:0,tokensOut:0}};
  desktopWindows.set(agent.id,entry);
  if(!desktopLayout.focused&&!rec.minimized)desktopLayout.focused=agent.id;
  applyWindowConfig(entry,agent);
  applyWindowLifecycle(entry,agent);
  renderWindowApps(entry,lastDesktopIcons);
  windowChatEmpty(entry);
  mountWindowAgentApp(entry);
  sidebarPin.addEventListener('click',ev=>{ev.stopPropagation();toggleWindowSidebarPin(entry);});
  sidebarCollapse.addEventListener('click',ev=>{ev.stopPropagation();toggleWindowSidebarCollapse(entry);});
  sidebarExpand.addEventListener('click',ev=>{ev.stopPropagation();toggleWindowSidebarCollapse(entry);});
  sidebarNew.addEventListener('click',ev=>{
    ev.stopPropagation();
    resetWindowChat(entry);
    renderWindowSessions(entry);
    loadWindowSessions(entry);
    entry.chatInput.focus();
  });
  if(windowAppsAdd)windowAppsAdd.addEventListener('click',ev=>{ev.stopPropagation();openAppBuilder(entry);});
  applyWindowSidebar(entry);
  renderWindowSessions(entry);
  loadWindowSessions(entry);
  entry.sessionsFetchedAt=Date.now();
  chatForm.addEventListener('submit',ev=>{ev.preventDefault();sendWindowMessage(entry);});
  chatInput.addEventListener('keydown',ev=>{
    if(ev.key==='Enter'&&!ev.shiftKey){ev.preventDefault();sendWindowMessage(entry);}
  });
  chatInput.addEventListener('input',()=>{
    chatInput.style.height='auto';
    chatInput.style.height=Math.min(96,chatInput.scrollHeight)+'px';
  });
  chatStop.addEventListener('click',()=>{
    if(entry.chat.controller){try{entry.chat.controller.abort()}catch(_){/* ignore */}}
  });
  moreBtn.addEventListener('click',ev=>{ev.stopPropagation();openWindowActionsMenu(entry);});
  modeChip.addEventListener('click',ev=>{ev.stopPropagation();openWindowAccessMenu(entry);});
  modelSelect.addEventListener('change',()=>{
    if(!modelSelect.value)return;
    setWindowSessionModel(entry,modelSelect.value);
  });
  syncWindowComposerControls(entry);

  root.addEventListener('pointerdown',()=>{
    const active=desktopLayout.windows[agent.id];
    if(active&&(desktopLayout.focused!==agent.id||active.minimized))focusDesktopWindow(agent.id);
  },true);
  bindDesktopWindowDrag(entry);
  bindDesktopWindowResize(entry);
  applyDesktopGeometry(entry);
  updateDesktopWindow(entry,agent);
  return entry;
}

function updateDesktopWindow(entry,agent){
  const previous=entry.agent||{};
  entry.agent=agent;
  applyWindowConfig(entry,agent);
  applyWindowLifecycle(entry,agent);
  if(entry.title.textContent!==(agent.name||agent.id))entry.title.textContent=agent.name||agent.id;
  entry.dot.className='dot '+(agent.state||'running');
  renderWindowApps(entry,lastDesktopIcons);
  if(entry.pinBtn){
    entry.pinBtn.hidden=false;
    const pinned=widgetPinned(agent.id);
    entry.pinBtn.setAttribute('aria-pressed',pinned?'true':'false');
    const label=pinned?I18N.t('Открепить виджет'):I18N.t('Закрепить виджет');
    entry.pinBtn.title=label;
    entry.pinBtn.setAttribute('aria-label',label);
  }
  syncWindowComposerControls(entry);
  const hasApp=!!(agent.hasUi||appWidgets.has(agent.id));
  if(!hasApp){
    if(entry.appView||entry.appMounting){
      unmountWindowAgentApp(entry);
      entry.appSlot.hidden=true;
      entry.appSlot.replaceChildren();
    }
    entry.appFailed=false;
  }else{
    if(previous.hasUi!==agent.hasUi)entry.appFailed=false;
    mountWindowAgentApp(entry);
  }
}

function bindDesktopWindowDrag(entry){
  const bar=entry.bar;
  bar.addEventListener('pointerdown',ev=>{
    if(ev.button!==0||ev.target.closest('button'))return;
    const id=entry.agent.id;
    const rec=desktopLayout.windows[id];
    const bounds=desktopBounds();
    if(!rec||!bounds||rec.maximized)return;
    ev.preventDefault();
    focusDesktopWindow(id);
    const startX=ev.clientX, startY=ev.clientY;
    const startLeft=rec.x, startTop=rec.y;
    entry.root.classList.add('is-dragging');
    try{bar.setPointerCapture(ev.pointerId)}catch(_){/* older engines */}
    const move=e=>{
      const maxX=Math.max(0,bounds.width-entry.root.offsetWidth);
      const maxY=Math.max(0,bounds.height-entry.root.offsetHeight);
      rec.x=Math.round(clampNumber(startLeft+(e.clientX-startX),0,maxX));
      rec.y=Math.round(clampNumber(startTop+(e.clientY-startY),0,maxY));
      entry.root.style.left=rec.x+'px';
      entry.root.style.top=rec.y+'px';
    };
    const up=()=>{
      window.removeEventListener('pointermove',move);
      window.removeEventListener('pointerup',up);
      window.removeEventListener('pointercancel',up);
      entry.root.classList.remove('is-dragging');
      saveDesktopLayout();
    };
    window.addEventListener('pointermove',move);
    window.addEventListener('pointerup',up);
    window.addEventListener('pointercancel',up);
  });
}

function bindDesktopWindowResize(entry){
  const grip=entry.root.querySelector('.agent-window-resize');
  if(!grip)return;
  grip.addEventListener('pointerdown',ev=>{
    if(ev.button!==0)return;
    const id=entry.agent.id;
    const rec=desktopLayout.windows[id];
    const bounds=desktopBounds();
    if(!rec||!bounds||rec.maximized)return;
    ev.preventDefault();
    ev.stopPropagation();
    focusDesktopWindow(id);
    const startX=ev.clientX, startY=ev.clientY;
    const startW=entry.root.offsetWidth, startH=entry.root.offsetHeight;
    try{grip.setPointerCapture(ev.pointerId)}catch(_){/* older engines */}
    const move=e=>{
      const minW=Math.min(280,Math.max(160,bounds.width-rec.x));
      const minH=Math.min(340,Math.max(200,bounds.height-rec.y));
      rec.w=Math.round(clampNumber(startW+(e.clientX-startX),minW,Math.max(minW,bounds.width-rec.x)));
      rec.h=Math.round(clampNumber(startH+(e.clientY-startY),minH,Math.max(minH,bounds.height-rec.y)));
      entry.root.style.width=rec.w+'px';
      entry.root.style.height=rec.h+'px';
    };
    const up=()=>{
      window.removeEventListener('pointermove',move);
      window.removeEventListener('pointerup',up);
      window.removeEventListener('pointercancel',up);
      saveDesktopLayout();
    };
    window.addEventListener('pointermove',move);
    window.addEventListener('pointerup',up);
    window.addEventListener('pointercancel',up);
  });
}

function removeDesktopWindow(id){
  const entry=desktopWindows.get(id);
  if(!entry)return;
  if(entry.chat&&entry.chat.controller){try{entry.chat.controller.abort()}catch(_){/* ignore */}}
  unmountWindowAgentApp(entry);
  entry.root.remove();
  desktopWindows.delete(id);
  if(desktopLayout.focused===id)desktopLayout.focused=topmostDesktopWindow();
  saveDesktopLayout();
}

function renderDesktop(h,catalogData,da,m){
  const host=$('desktopWindows');
  if(!host)return;
  reconcileClosingAgents(h,catalogData);
  const agents=collectRunningAgents(h,catalogData,da,m);
  const icons=collectDesktopIcons(h,catalogData,da,m);
  lastRunningAgents=agents;
  lastDesktopIcons=icons;
  renderDesktopIcons(icons);
  const runningIds=new Set(agents.map(a=>a.id));
  const iconIds=new Set(icons.map(a=>a.id));
  for(const id of [...desktopWindows.keys()]){
    if(!iconIds.has(id)||isAgentClosing(id)){removeDesktopWindow(id);continue;}
    if(!runningIds.has(id)){
      const icon=icons.find(item=>item.id===id);
      if(icon)updateDesktopWindow(desktopWindows.get(id),Object.assign({},icon,{running:false,state:'stopped'}));
    }
  }
  for(const id of [...closedDesktopWindows])if(!iconIds.has(id))closedDesktopWindows.delete(id);
  const bounds=desktopBounds();
  agents.forEach((agent,index)=>{
    if(closedDesktopWindows.has(agent.id))return;
    let entry=desktopWindows.get(agent.id);
    if(!entry)entry=createDesktopWindow(agent,index);
    else updateDesktopWindow(entry,agent);
    if(bounds)constrainDesktopWindow(entry,bounds);
  });
  // A focused window must stay above windows created later in the same
  // status tick (otherwise the first/default agent would be hidden behind
  // its neighbors while the taskbar still marked it active).
  const focusedId=desktopLayout.focused;
  if(focusedId&&desktopWindows.has(focusedId)){
    const focusedRec=desktopLayout.windows[focusedId];
    if(focusedRec&&!focusedRec.minimized){
      let maxZ=0;
      for(const id of desktopWindows.keys()){
        const rec=desktopLayout.windows[id];
        if(rec&&!rec.minimized&&(rec.z||0)>maxZ)maxZ=rec.z||0;
      }
      if((focusedRec.z||0)<maxZ){
        focusedRec.z=++desktopLayout.z;
        applyDesktopGeometry(desktopWindows.get(focusedId));
        saveDesktopLayout();
      }
    }
  }
  const empty=$('desktopEmpty');
  if(empty)empty.hidden=icons.length>0;
  renderTaskbar(agents);
  refreshDesktopSessions();
}

function updateDesktopClock(){
  const clock=$('desktopClock');
  if(!clock)return;
  const lang=(window.I18N&&I18N.getLang)?I18N.getLang():'ru';
  const now=new Date();
  try{clock.textContent=new Intl.DateTimeFormat(lang,{hour:'2-digit',minute:'2-digit'}).format(now);}
  catch(_){clock.textContent='';}
  clock.title=formatFullDate(now.getTime());
}
updateDesktopClock();
setInterval(updateDesktopClock,15000);
window.addEventListener('resize',()=>layoutDesktopWindows());

function render(d){
 try{
  lastStatus=d;
  if(d.harness&&!d.harness.error)lastGood.harness=d.harness;
  if(d.models&&!d.models.error)lastGood.models=d.models;
  if(d.effective_model&&(d.effective_model.selected!=null||d.effective_model.requested!=null))lastGood.effective=d.effective_model;
  if(d.default_agent&&!d.default_agent.error)lastGood.default_agent=d.default_agent;
  if(d.catalog&&!d.catalog.error)lastGood.catalog=d.catalog;
  const h=(d.harness&&!d.harness.error)?d.harness:(lastGood.harness||{});
  const m=(d.models&&!d.models.error)?d.models:(lastGood.models||{});
  const e=(d.effective_model&&(d.effective_model.selected!=null||d.effective_model.requested!=null))?d.effective_model:(lastGood.effective||{});
  const da=(d.default_agent&&!d.default_agent.error)?d.default_agent:(lastGood.default_agent||{});
  const catalogData=(d.catalog&&!d.catalog.error)?d.catalog:(lastGood.catalog||{});
  const active=m.active||'?'; const selected=e.selected||active; const kind=e.kind||'?'; const egress=e.data_egress===true;
  syncComposerModels(m); updateComposerMode(); updateComposerStats();
  const thinkingToggle=$('modelThinking');
  if(thinkingToggle&&document.activeElement!==thinkingToggle)thinkingToggle.checked=!!m.thinking;
  const badge=$('badge'); badge.textContent=(egress?'CLOUD':'LOCAL')+' · '+selected; badge.className='badge '+(egress?'cloud':'local'); badge.dataset.state=egress?'CLOUD':'LOCAL'; badge.title='model: '+(egress?'cloud':'local')+' · '+selected;
  $('agent').textContent='agent: '+(da&&da.id||'—');
  const rt=document.createDocumentFragment();
  const up=stat('uptime',(h.uptime_s??0)+' s'); up.lastChild.id='uptime';
  rt.append(stat('ready',String(h.ready===true),h.ready===true?'ok':'err'),stat('services running',String(h.running??'?')),stat('pid',String(h.pid??'?')),up,stat('llm',h.llm&&h.llm.ready?'ready':'degraded',h.llm&&h.llm.ready?'ok':'err'),stat('model',h.model&&h.model.name||'—'));
  show('runtime',rt);
  const sv=document.createDocumentFragment(); (h.services||[]).forEach(s=>sv.append(row(s.name,s.state))); show('services',sv);
  const ef=document.createDocumentFragment(); ef.append(stat('requested',e.requested||'—'),stat('effective',selected,egress?'':'ok'),stat('source',e.source||'—'),stat('kind',kind),stat('egress',String(egress),egress?'err':'ok'),stat('thinking',String(e.thinking??'default')),stat('max tokens',String(e.max_tokens??'—'))); show('effective',ef);
  renderAgentsTable(h,m,catalogData,da);
  const mv=document.createDocumentFragment();
  const localFiles=(m.local_models||[]);
  const localProfile=(m.profiles||[]).find(p=>p.name==='local');
  localFiles.forEach(file=>{
    const r=el('div','row'); const l=el('span');
    if(file.active)l.append(el('span','dot running'));
    const name=file.display_name||String(file.name||'').replace(/\.gguf$/,'');
    l.append(el('span','',name+' (local)'+(file.active?' (system)':'')));
    const right=el('span');
    if(file.active){
      right.append(el('span','pill','local'));
      if(localProfile){
        const configure=el('button','mini',I18N.t('настроить'));
        configure.type='button'; configure.title=I18N.t('изменить параметры модели');
        configure.addEventListener('click',()=>openModelEdit(localProfile));
        right.append(' ',configure);
      }
    }else{
      const use=el('button','mini',I18N.t('использовать'));
      use.type='button';
      use.addEventListener('click',async()=>{
        try{await postModel({kind:'local',file:file.name});load();}
        catch(e){banner('err',I18N.t('Ошибка: ')+e)}
      });
      right.append(use);
    }
    r.append(l,right); mv.append(r);
  });
  (m.profiles||[]).forEach(p=>{
    if(p.name==='local'&&localFiles.length)return;
    const r=el('div','row'); const l=el('span');
    if(p.name===active)l.append(el('span','dot running'));
    const label=(p.provider?p.provider+' · ':'')+modelDisplayName(p)+(p.name===active?' (system)':'');
    l.append(el('span','',label));
    const flags=(p.model?' · '+p.model:'')+(p.data_egress?' · egress':'');
    const right=el('span');
    right.append(el('span','pill',modelType(p)));
    const configure=el('button','mini',I18N.t('настроить'));
    configure.type='button';
    configure.title=I18N.t('изменить параметры модели');
    configure.addEventListener('click',()=>openModelEdit(p));
    right.append(' ',configure);
    if(p.name!==active){
      const use=el('button','mini',I18N.t('сделать системной'));
      use.type='button';
      use.addEventListener('click',()=>setSystemProfile(p.name));
      right.append(' ',use);
    }
    r.append(l,right); mv.append(r);
  });
  if(!(m.profiles||[]).length&&!localFiles.length)mv.append(el('div','muted',I18N.t('Модели не добавлены. Добавьте профиль: harnessctl llm add-profile <name> --protocol … --base-url … --model …')));
  show('models',mv);
  const cat=document.createDocumentFragment(); const mans=(catalogData.manifests)||[];
  if(!mans.length){cat.append(el('div','muted',I18N.t('Нет установленных manifests')))}
  else{mans.forEach(x=>cat.append(agentRow(x)))}
  show('catalog',cat);
  renderApps(catalogData);
  renderDesktop(h,catalogData,da,m);
  $('health').textContent='health: ok'; $('raw').textContent=JSON.stringify(d,null,2);
  const rh=$('railHealth'); if(rh)rh.textContent='health: ok';
  bindTools(h.tools_enabled||[]);
  loadTraces();
  // Re-render the settings dialog on status changes, but never while the
  // operator is choosing a profile (that would steal focus and the draft).
  const ae=document.activeElement;
  const editing=!!(ae&&ae.tagName==='SELECT'&&ae.closest('#agentModels'));
  if(settingsOpen()&&!editing)renderSettings(d);
 }catch(e){$('health').textContent='health: error'; const rh=$('railHealth'); if(rh)rh.textContent='health: error'; $('runtime').replaceChildren(el('span','err',errText(e)));}
 finally{updateBootSplash(d);}
}
// Agents tab: one row per runtime agent (registry, including tombstones such as
// terminated ephemeral workers) plus installed manifests that have not run yet.
// The model select is per agent; the rail no longer duplicates this list.
const agentModelChoice={};
function renderAgentsTable(h,m,catalogData,da){
  const box=$('agentsTable'); if(!box)return;
  // A status tick must not rebuild the table under an open profile dropdown.
  const ae=document.activeElement;
  if(ae&&ae.tagName==='SELECT'&&ae.closest('#agentsTable'))return;
  const profiles=(m&&m.profiles)||[];
  const active=(m&&m.active)||'';
  const manifests=(catalogData&&catalogData.manifests)||[];
  const byId=new Map(manifests.map(x=>[x.id,x]));
  const resolutions=new Map(((h&&h.model_resolutions)||[]).map(r=>[r.agent,r]));
  const defaults=new Map(((h&&h.agent_models)||[]).map(r=>[r.agent,r]));
  const defaultId=(da&&da.id)||'';
  const records=(h&&h.agents)||[];
  const rows=records.map(rec=>{const acb=(rec&&rec.acb)||{};return {acb,manifest:byId.get(acb.id),live:true}});
  const seen=new Set(rows.map(r=>r.acb.id));
  manifests.forEach(x=>{if(x&&x.id&&!seen.has(x.id))rows.push({acb:{id:x.id,state:'terminated'},manifest:x,live:false})});
  rows.sort((a,b)=>{
    const ad=a.acb.id===defaultId?0:1, bd=b.acb.id===defaultId?0:1;
    if(ad!==bd)return ad-bd;
    const ar=a.acb.state==='running'?0:1, br=b.acb.state==='running'?0:1;
    if(ar!==br)return ar-br;
    return String(a.acb.id).localeCompare(String(b.acb.id));
  });
  const table=el('table');
  const thead=el('thead'), headRow=el('tr');
  [I18N.t('Агент'),I18N.t('Состояние'),I18N.t('Модель'),'PID',I18N.t('Поколение'),'Trust',I18N.t('Действия')].forEach(label=>{
    const th=el('th',null,label); th.scope='col'; headRow.append(th);
  });
  thead.append(headRow); table.append(thead);
  const tbody=el('tbody');
  if(!rows.length){
    const row=el('tr'), td=el('td','muted',I18N.t('агентов нет')); td.colSpan=7; row.append(td); tbody.append(row);
  }
  rows.forEach(({acb,manifest,live})=>{
    const id=acb.id||'?';
    const running=acb.state==='running';
    const state=running?'running':(acb.state||(manifest?'terminated':'unknown'));
    const row=el('tr'); row.dataset.agentId=id;
    const agentCell=el('td','agent-cell');
    const ident=el('span','agent-ident');
    ident.append(el('span','mono agent-id',id));
    agentCell.append(ident);
    if(manifest&&manifest.name&&manifest.name!==id)agentCell.append(el('span','agent-name',manifest.name));
    const badges=el('span','agent-badges');
    if(id===defaultId)badges.append(el('span','pill warn',I18N.t('основной')));
    if(acb.parent)badges.append(el('span','pill','worker'));
    if(manifest)badges.append(el('span','pill',(manifest.origin||'package')+' · '+(manifest.exposure||'?')));
    if(badges.childNodes.length)agentCell.append(badges);
    let hint=id;
    if(acb.parent)hint+=I18N.t(' · родитель: ')+acb.parent;
    if(manifest&&manifest.exposure)hint+=I18N.t(' · доступ: ')+manifest.exposure;
    agentCell.title=hint;
    row.append(agentCell);

    const stateCell=el('td','state-cell');
    stateCell.append(el('span','dot '+state),el('span','',tr('state.'+state,{},state)));
    row.append(stateCell);

    const modelCell=el('td','model-cell');
    // A per-agent profile is only read back when the same id runs again: a
    // live instance, or a launched agent whose manifest has a stable id.
    // Freshly installed (never launched) manifests and ephemeral worker
    // tombstones get a new id on spawn, so the setting would be dead.
    const rowProfiles=availableModelProfiles(id,m);
    if(rowProfiles.length&&live&&(running||manifest)){
      const select=el('select');
      select.setAttribute('aria-label',I18N.t('модель по умолчанию для ')+id);
      rowProfiles.forEach(p=>{const o=el('option',null,modelDisplayName(p));o.value=p.value||p.name;select.append(o)});
      const resolved=resolutions.get(id)||{};
      const def=defaults.get(id)||{};
      const current=def.default_model||resolved.default_profile||resolved.profile||(manifest&&manifest.model_profile)||'';
      if(current&&!rowProfiles.some(p=>(p.value||p.name)===current)){const o=el('option',null,current);o.value=current;select.append(o)}
      select.value=Object.prototype.hasOwnProperty.call(agentModelChoice,id)
        ?agentModelChoice[id]
        :current;
      select.title=I18N.t('модель по умолчанию для новых чатов; текущие сессии сохраняют свой выбор');
      select.addEventListener('change',()=>{agentModelChoice[id]=select.value;applyAgentModel(id,select.value)});
      modelCell.append(select);
    }else{
      modelCell.append(el('span','muted','—'));
    }
    row.append(modelCell);

    row.append(el('td','mono',String(acb.pid??'—')));
    row.append(el('td','mono',String(acb.generation??'—')));
    row.append(el('td','mono',acb.trust||(manifest&&manifest.trust)||'—'));

    const actionsCell=el('td','actions-cell'), actions=el('div','actions');
    const edit=el('button','mini',I18N.t('изменить')); edit.type='button';
    edit.title=I18N.t('настройки агента');
    edit.addEventListener('click',()=>openAgentEdit(id));
    actions.append(edit);
    if(running){
      const restart=el('button','mini',I18N.t('перезапустить')); restart.type='button';
      restart.title=I18N.t('остановить и запустить агента заново: перечитывает профиль модели');
      restart.addEventListener('click',()=>restartAgent(id));
      actions.append(restart);
    }else if(manifest){
      const run=el('button','mini',I18N.t('запустить')); run.type='button';
      run.addEventListener('click',async()=>{
        run.disabled=true;
        try{await agentAction('/api/agents/spawn',{manifest:id},I18N.t('Агент запущен: ')+(manifest.name||id))}
        catch(err){banner('err',I18N.t('Не удалось запустить агента: ')+err)}
        finally{run.disabled=false}
      });
      actions.append(run);
    }
    if(manifest&&manifest.exposure==='user'&&id!==defaultId){
      const use=el('button','mini',I18N.t('сделать основным')); use.type='button';
      use.title=I18N.t('переключить основной агент чата');
      use.addEventListener('click',async()=>{
        use.disabled=true;
        try{await agentAction('/api/agents/use',{id},I18N.t('Основной агент: ')+id)}
        catch(err){banner('err',I18N.t('Не удалось подключить агента: ')+err)}
        finally{use.disabled=false}
      });
      actions.append(use);
    }
    if(manifest&&manifest.origin==='local'&&id!==defaultId){
      const del=el('button','mini',I18N.t('удалить')); del.type='button';
      del.addEventListener('click',async()=>{
        if(!window.confirm(I18N.t('Удалить агента ')+(manifest.name||id)+'?'))return;
        del.disabled=true;
        try{await agentAction('/api/agents/remove',{id},I18N.t('Агент удалён: ')+(manifest.name||id))}
        catch(err){banner('err',I18N.t('Не удалось удалить агента: ')+err)}
        finally{del.disabled=false}
      });
      actions.append(del);
    }
    if(!actions.childNodes.length)actions.append(el('span','muted','—'));
    actionsCell.append(actions);
    row.append(actionsCell);
    tbody.append(row);
  });
  table.append(tbody);
  box.replaceChildren(table);
}async function restartAgent(id){
  try{
    const r=await fetch('/api/agents/restart',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({id})});
    const text=await r.text();
    if(!r.ok)throw new Error(text);
    banner('info',I18N.t('Агент ')+id+I18N.t(' перезапущен: профиль модели перечитан.'));
    load();
  }catch(e){ banner('err',I18N.t('Не удалось перезапустить ')+id+': '+e); }
}
async function setSystemProfile(profile){
  try{
    const r=await fetch('/api/models/active',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({profile})});
    const text=await r.text();
    if(!r.ok)throw new Error(text);
    banner('info',I18N.t('Системная модель для новых агентов: ')+profile+I18N.t('. Уже настроенные агенты сохраняют свою модель.'));
    load();
  }catch(e){ banner('err',I18N.t('Не удалось сменить модель: ')+e); }
}
const settingsState={draft:{}};
function settingsOpen(){const o=$('settingsOverlay');return !!o&&!o.hidden}
function openSettings(){
  const o=$('settingsOverlay'); if(!o)return;
  o.hidden=false;
  if(lastStatus)renderSettings(lastStatus);
  const close=$('settingsClose'); if(close)close.focus();
}
function closeSettings(){
  const o=$('settingsOverlay'); if(!o)return;
  o.hidden=true;
  const open=$('settingsOpen'); if(open)open.focus();
}
function profileLabel(p){
  return [modelType(p),p.model||'',p.data_egress?'egress':'local',p.thinking?'thinking '+p.thinking:'',p.revision?'rev '+p.revision:'',p.scope&&p.scope!=='os'?p.scope:''].filter(Boolean).join(' · ');
}
function renderSettings(d){
  const h=(d.harness&&!d.harness.error)?d.harness:(lastGood.harness||{});
  const m=(d.models&&!d.models.error)?d.models:(lastGood.models||{});
  const active=m.active||'?';
  const profiles=m.profiles||[];
  const sys=document.createDocumentFragment();
  const localFiles=(m.local_models||[]);
  const localProfile=profiles.find(p=>p.name==='local');
  localFiles.forEach(file=>{
    const row=el('div','settings-row');
    const left=el('span');
    if(file.active)left.append(el('span','dot running'));
    const name=file.display_name||String(file.name||'').replace(/\.gguf$/,'');
    left.append(el('span','',name+' (local)'));
    left.append(el('span','muted small','local'+(file.bytes?' · '+fmtBytes(Number(file.bytes)||0):'')));
    const right=el('span','actions');
    if(file.active){
      right.append(el('span','pill',I18N.t('системная')));
      if(localProfile){
        const configure=el('button','mini',I18N.t('настроить'));configure.type='button';
        configure.addEventListener('click',()=>openModelEdit(localProfile));
        right.append(configure);
      }
    }else{
      const use=el('button','mini',I18N.t('использовать'));use.type='button';
      use.addEventListener('click',async()=>{
        try{await postModel({kind:'local',file:file.name});load();}
        catch(e){banner('err',I18N.t('Ошибка: ')+e)}
      });
      right.append(use);
    }
    row.append(left,right);sys.append(row);
  });
  if(!profiles.length&&!localFiles.length)sys.append(el('div','muted',I18N.t('Модели не добавлены: harnessctl llm add-profile <name> --protocol … --base-url … --model …')));
  profiles.forEach(p=>{
    if(p.name==='local'&&localFiles.length)return;
    const row=el('div','settings-row');
    const left=el('span');
    if(p.name===active)left.append(el('span','dot running'));
    left.append(el('span','',(p.provider?p.provider+' · ':'')+modelDisplayName(p)));
    left.append(el('span','muted small',profileLabel(p)));
    const right=el('span','actions');
    if(p.name===active){right.append(el('span','pill',I18N.t('системная')))}
    else{
      const use=el('button','mini',I18N.t('сделать системной'));use.type='button';
      use.title=I18N.t('переключить системный профиль: его получат агенты без персональной настройки');
      use.addEventListener('click',()=>{if(window.confirm(I18N.t('Сделать «')+p.name+I18N.t('» системной моделью?')))setSystemProfile(p.name)});
      right.append(use);
    }
    row.append(left,right);sys.append(row);
  });
  show('systemModels',sys);
  const resolutions=new Map(((h.model_resolutions)||[]).map(r=>[r.agent,r]));
  const defaults=new Map(((h.agent_models)||[]).map(r=>[r.agent,r]));
  const records=(h.agents||[]).map(rec=>({acb:rec.acb||{}}));
  const seen=new Set(records.map(rec=>rec.acb.id));
  ((d.catalog&&d.catalog.manifests)||[]).forEach(manifest=>{
    if(manifest&&manifest.id&&!seen.has(manifest.id)){
      records.push({acb:{id:manifest.id,state:'stopped'}});
      seen.add(manifest.id);
    }
  });
  const box=document.createDocumentFragment();
  records.forEach(rec=>{
    const a=rec.acb||{}; const id=a.id||'?';
    const res=resolutions.get(id)||{};
    const def=defaults.get(id)||{};
    const row=el('div','settings-row');
    const left=el('span');
    left.append(el('span','dot '+(a.state||'')),el('span','',id));
    const src=def.default_model?'agent_default':(res.source||'manifest');
    const current=def.default_model||res.default_profile||res.profile||def.manifest_profile||(a.model&&a.model.profile)||'';
    left.append(el('span','muted small',' state '+(a.state||'?')+I18N.t(' · модель по умолчанию ')+(current||'—')+' ('+src+') · thinking '+String(res.thinking??'default')+(res.data_egress===true?' · egress':'')));
    const available=new Set((def.allowed_profiles&&def.allowed_profiles.length)?def.allowed_profiles:profiles.map(p=>p.name));
    const select=el('select');
    select.setAttribute('aria-label',I18N.t('модель по умолчанию для ')+id);
    profiles.forEach(p=>{if(available.has(p.name)){const o=el('option',null,modelDisplayName(p));o.value=p.value||p.name;select.append(o)}});
    if(current&&![...select.options].some(o=>o.value===current)){const o=el('option',null,current);o.value=current;select.append(o)}
    const draft=Object.prototype.hasOwnProperty.call(settingsState.draft,id)?settingsState.draft[id]:current;
    select.value=draft;
    select.addEventListener('change',()=>{settingsState.draft[id]=select.value});
    const actions=el('span','actions');
    const apply=el('button','mini',I18N.t('применить'));apply.type='button';
    apply.title=I18N.t('сделать моделью по умолчанию для новых чатов агента');
    apply.addEventListener('click',()=>applyAgentModel(id,select.value));
    actions.append(apply);
    const right=el('span','actions'); right.append(select,actions);
    row.append(left,right); box.append(row);
  });
  if(!records.length)box.append(el('div','muted',I18N.t('агентов нет')));
  show('agentModels',box);
}
async function applyAgentModel(id,profile){
  try{
    profile=await resolveModelChoice(profile);
    const r=await fetch('/api/agents/model',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({id,profile})});
    const text=await r.text();
    if(!r.ok)throw new Error(text);
    delete settingsState.draft[id];
    banner('info',I18N.t('Агент ')+id+I18N.t(': модель по умолчанию ')+profile+I18N.t('. Новые чаты используют её; текущие сессии сохраняют свой выбор.'));
    load();
  }catch(e){banner('err',I18N.t('Не удалось изменить модель ')+id+': '+e)}
}
function bindSettings(){
  const open=$('settingsOpen'), close=$('settingsClose'), overlay=$('settingsOverlay');
  if(open)open.addEventListener('click',openSettings);
  if(close)close.addEventListener('click',closeSettings);
  if(overlay)overlay.addEventListener('click',ev=>{if(ev.target===overlay)closeSettings()});
  document.addEventListener('keydown',ev=>{if(ev.key==='Escape'&&settingsOpen())closeSettings()});
}
const traceState={agent:'',session:'',toolsOnly:false,errorsOnly:false};
function spanMs(span){return Math.round((span.duration_ns||0)/1e6)}
function spanAttrs(span){return span.attributes||{}}
function spanOk(span){
  const a=spanAttrs(span);
  if((span.status||{}).code==='ERROR')return false;
  if(a['harness.tool.ok']===false)return false;
  if(a['harness.approval.decision']==='denied')return false;
  return true;
}
async function catalogAction(path,payload,label){
  if(!window.confirm(label+'?'))return;
  try{
    const r=await fetch(path,{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify(payload)});
    const text=await r.text();
    if(!r.ok)throw new Error(text);
    banner('info',label+': '+text);
    loadCatalog();
  }catch(e){banner('err',I18N.t('Не удалось: ')+e)}
}
const catalogState={data:null,query:''};
function catalogMatches(item){
  const q=catalogState.query.trim().toLowerCase();
  if(!q)return true;
  return [item.name,item.version,item.vendor,item.goal,item.description]
    .filter(Boolean).join(' ').toLowerCase().includes(q);
}
function catalogDetails(item){
  const tools=(item.tools||[]).join(', ');
  const paths=(item.paths||[]).map(p=>p.path).join(', ');
  const parts=[];
  if(item.description||item.goal)parts.push(I18N.t('описание')+': '+(item.description||item.goal));
  if(tools)parts.push(I18N.t('инструменты')+': '+tools);
  if(paths)parts.push(I18N.t('пути')+': '+paths);
  if(item.ui_protocol)parts.push('UI: '+item.ui_protocol);
  return parts.join(' · ');
}
function renderCatalog(){
  const data=catalogState.data; if(!data)return;
  const installed=(data.installed||[]).filter(catalogMatches);
  const byName=new Map((data.packages||[]).map(p=>[p.name,p]));
  const available=(data.packages||[]).filter(p=>p.valid!==false&&!p.installed&&catalogMatches(p));
  const invalid=(data.packages||[]).filter(p=>p.valid===false&&catalogMatches(p));
  const box=document.createDocumentFragment();
  box.append(el('div','muted small',I18N.t('установлено')+': '+installed.length+' · '+I18N.t('доступно')+': '+available.length+' · '+I18N.t('обновления')+': '+((data.updates||[]).length)));
  if(!installed.length)box.append(el('div','muted',I18N.t('установленных агентов нет')));
  installed.forEach(item=>{
    const row=el('div','row');
    const left=el('span');
    left.append(el('span','',(item.name||item.id||'?')+' · v'+(item.version||'?')));
    left.append(el('span','muted small',' '+String(item.digest||'').replace('sha256:','').slice(0,12)+' · '+(item.exposure||'?')+(item.ui_protocol?' · '+item.ui_protocol:'')));
    if(item.goal)left.append(el('div','muted small',item.goal));
    const pkg=byName.get(item.name);
    if(pkg&&pkg.tools&&pkg.tools.length)left.append(el('div','muted small',I18N.t('инструменты')+': '+pkg.tools.join(', ')));
    else if(pkg&&pkg.description)left.append(el('div','muted small',pkg.description));
    const right=el('span');
    if(pkg&&pkg.update_available){
      const update=el('button','mini',I18N.t('обновить'));
      update.type='button';
      update.addEventListener('click',()=>catalogAction('/api/catalog/install',{name:pkg.file,mode:'update'},I18N.t('Обновить ')+(item.name||item.id)));
      right.append(update,' ');
    }
    const rollback=el('button','mini',I18N.t('откатить'));
    rollback.type='button';
    rollback.addEventListener('click',()=>catalogAction('/api/catalog/rollback',{id:item.id},I18N.t('Откатить ')+(item.name||item.id)));
    right.append(rollback);
    if(item.id!=='a-assistant'&&item.id!=='a-app-manager'&&!item.default){
      const remove=el('button','mini',I18N.t('удалить'));
      remove.type='button';
      remove.addEventListener('click',()=>catalogAction('/api/catalog/remove',{id:item.id},I18N.t('Удалить ')+(item.name||item.id)));
      right.append(' ',remove);
    }
    row.append(left,right); box.append(row);
  });
  if(available.length){
    box.append(el('div','muted small',I18N.t('пакеты в ')+String(data.package_dir||'')));
    available.forEach(pkg=>{
      const row=el('div','row');
      const left=el('span');
      left.append(el('span','',pkg.name+' · v'+(pkg.version||'?')),el('span','muted small',' '+fmtBytes(pkg.bytes||0)));
      const details=catalogDetails(pkg);
      if(details)left.append(el('div','muted small',details));
      const install=el('button','mini',I18N.t('установить'));
      install.type='button';
      install.addEventListener('click',()=>catalogAction('/api/catalog/install',{name:pkg.file,mode:'install'},I18N.t('Установить ')+pkg.name));
      row.append(left,install); box.append(row);
    });
  }
  invalid.forEach(pkg=>{
    const row=el('div','row');
    row.append(el('span','err',pkg.file+' · '+(pkg.error||I18N.t('недействительный пакет'))));
    box.append(row);
  });
  $('catalogTrust').textContent=data.trust_key?(I18N.t('ключ: ')+data.trust_key):I18N.t('ключ подписи не найден');
  $('catalog').replaceChildren(box);
}
async function loadCatalog(){
  try{
    const r=await fetch('/api/catalog',{cache:'no-store'});
    if(!r.ok)throw new Error('http '+r.status);
    catalogState.data=await r.json();
    renderCatalog();
  }catch(e){$('catalog').replaceChildren(el('span','err',I18N.t('каталог недоступен: ')+e))}
}
async function loadTraces(){
  const params=new URLSearchParams();
  if(traceState.agent)params.set('agent',traceState.agent);
  if(traceState.session)params.set('session',traceState.session);
  params.set('limit','200');
  try{
    const r=await fetch('/api/trace?'+params.toString(),{cache:'no-store'});
    if(!r.ok)throw new Error('http '+r.status);
    renderTraces(await r.json());
  }catch(e){$('traces').replaceChildren(el('span','err',I18N.t('трейсы недоступны: ')+e));}
}
function traceBadge(text,cls){return el('span','pill'+(cls?' '+cls:''),text)}
function fmtBytes(bytes){
  const n=Number(bytes)||0;
  if(n<1024)return n+' B';
  if(n<1048576)return (n/1024).toFixed(1)+' KiB';
  return (n/1048576).toFixed(1)+' MiB';
}
async function loadLogs(){
  try{
    const r=await fetch('/api/logs',{cache:'no-store'});
    if(!r.ok)throw new Error('http '+r.status);
    const data=await r.json();
    const select=$('logName'); const keep=select.value;
    select.replaceChildren();
    (data.logs||[]).forEach(entry=>{
      const option=el('option',null,entry.name+' · '+fmtBytes(entry.bytes));
      option.value=entry.name; select.append(option);
    });
    if(!(data.logs||[]).length){select.append(el('option',null,I18N.t('логов нет')))}
    if(keep&&[...select.options].some(o=>o.value===keep))select.value=keep;
    else if([...select.options].some(o=>o.value==='harnessd.log'))select.value='harnessd.log';
    loadLogTail();
  }catch(e){$('logTail').textContent=I18N.t('логи недоступны: ')+e}
}
async function loadLogTail(){
  const name=$('logName').value; if(!name)return;
  const lines=Math.max(10,Math.min(1000,Number($('logLines').value)||200));
  try{
    const r=await fetch('/api/logs/tail?name='+encodeURIComponent(name)+'&lines='+lines,{cache:'no-store'});
    if(!r.ok)throw new Error('http '+r.status);
    const data=await r.json();
    const pre=$('logTail');
    pre.textContent=data.lines||I18N.t('(пусто)');
    pre.scrollTop=pre.scrollHeight;
    const meta=$('logMeta'); if(meta)meta.textContent=(data.truncated?I18N.t('показан хвост'):I18N.t('полностью'))+' · '+name;
  }catch(e){$('logTail').textContent=I18N.t('не удалось прочитать ')+name+': '+e}
}
async function loadAudit(){
  try{
    const r=await fetch('/api/audit?lines=25',{cache:'no-store'});
    if(!r.ok)throw new Error('http '+r.status);
    const data=await r.json();
    const box=document.createDocumentFragment();
    box.append(stat('hash-chain',data.ok===true?'OK':I18N.t('ОШИБКА'),data.ok===true?'ok':'err'),
               stat(I18N.t('событий'),String(data.events??0)),
               data.error?stat(I18N.t('ошибка'),String(data.error),'err'):stat(I18N.t('ошибка'),'—'));
    const list=el('div','');
    (data.tail||[]).slice().reverse().forEach(event=>{
      const details=el('details','span-row');
      const summary=el('summary','');
      const ts=event.ts?new Date(Number(event.ts)).toLocaleTimeString():'—';
      summary.append(el('span','',(event.seq!=null?'#'+event.seq+' ':'')+ts+' '+(event.type||'?')),
                     el('span','pill',event.session||event.actor||''));
      details.append(summary,el('pre','attrs',JSON.stringify(event.detail||{},null,1).slice(0,800)));
      list.append(details);
    });
    if(!(data.tail||[]).length)list.append(el('div','muted',I18N.t('записей нет')));
    box.append(list);
    $('audit').replaceChildren(box);
  }catch(e){$('audit').replaceChildren(el('span','err',I18N.t('аудит недоступен: ')+e))}
}
async function loadConfig(){
  try{
    const r=await fetch('/api/config',{cache:'no-store'});
    if(!r.ok)throw new Error('http '+r.status);
    const c=await r.json(); lastConfig=c;
    const box=document.createDocumentFragment();
    box.append(stat(I18N.t('источник'),c.source||'—'),stat('autonomy',c.autonomy||'—'),stat('console',c.console||'—'),
               stat('default agent',c.default_agent||'—'),stat('watchdog',String(c.watchdog_s??'—')+' s'));
    const block=(title,items)=>{
      const wrap=el('div','');
      wrap.append(el('div','muted small',title));
      (items||[]).forEach(text=>wrap.append(el('div','small',text)));
      if(!(items||[]).length)wrap.append(el('div','muted small','—'));
      return wrap;
    };
    box.append(block('allow_net (egress)',c.allow_net),
               block('deny_paths',c.deny_paths),
               block('require_approval',c.require_approval),
               block('tools_enabled',c.tools_enabled));
    const model=c.model||{}; const agent=c.agent||{}; const budget=c.budget||{};
    box.append(stat('model',(model.name||'—')+' · ctx '+(model.ctx??'—')+' · '+fmtBytes((model.mem_budget_mb||0)*1048576)+' budget'),
               stat('agent',(agent.max_steps??'—')+I18N.t(' шагов · ')+(agent.max_tool_calls??'—')+' tool · ttl '+(agent.session_ttl_s??'—')+' s'),
               stat('budget','tokens '+(budget.tokens_in??'—')+'/'+(budget.tokens_out??'—')+' · wall '+((budget.wall_ms??0)/1000)+' s'));
    $('config').replaceChildren(box); updateComposerMode();
  }catch(e){$('config').replaceChildren(el('span','err',I18N.t('конфиг недоступен: ')+e))}
}
function bindAdmin(){
  $('logRefresh').addEventListener('click',loadLogTail);
  $('logName').addEventListener('change',loadLogTail);
  $('logLines').addEventListener('change',loadLogTail);
  $('catalogRefresh').addEventListener('click',loadCatalog);
  $('catalogSearch').addEventListener('input',ev=>{ catalogState.query=ev.target.value||''; renderCatalog(); });
  $('toolRun').addEventListener('click',runTool);
  $('memoryRefresh').addEventListener('click',loadMemory);
  $('memoryEvict').addEventListener('click',async()=>{
    const agent=($('memoryAgent').value||'').trim()||'a-assistant';
    const scope=$('memoryScope').value||'session';
    try{
      const r=await fetch('/api/memory/evict',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({agent,scope,keep:50})});
      const data=await r.json();
      if(data.error)throw new Error(String(data.error));
      loadMemory();
    }catch(e){
      $('memoryStats').textContent=I18N.t('Память недоступна: ')+e;
    }
  });
  $('memoryScope').addEventListener('change',loadMemory);
  $('memoryQuery').addEventListener('keydown',ev=>{if(ev.key==='Enter'){ev.preventDefault();loadMemory()}});
  loadLogs(); loadAudit(); loadConfig(); loadCatalog();
}
const memoryState={agent:'a-assistant'};
async function loadMemory(){
  const agent=($('memoryAgent').value||'').trim()||'a-assistant';
  const scope=$('memoryScope').value||'';
  const q=($('memoryQuery').value||'').trim();
  const params=new URLSearchParams({agent,limit:'100'});
  if(scope)params.set('scope',scope);
  if(q)params.set('q',q);
  memoryState.agent=agent;
  $('memoryDetail').hidden=true;
  try{
    const r=await fetch('/api/memory/list?'+params.toString(),{cache:'no-store'});
    if(!r.ok)throw new Error(await r.text());
    const data=await r.json();
    if(data.error)throw new Error(String(data.error));
    const stats=data.stats||{};
    $('memoryStats').textContent=I18N.t('Ячеек: ')+String(stats.cells||0)+' · '+I18N.t('артефактов: ')+String(stats.artifacts||0);
    renderMemoryCells(data.cells||[],agent);
  }catch(e){
    $('memoryStats').textContent='';
    $('memoryCells').replaceChildren(el('div','banner err',I18N.t('Память недоступна: ')+e));
  }
}
function renderMemoryCells(cells,agent){
  const box=$('memoryCells'); box.replaceChildren();
  if(!cells.length){box.append(el('div','muted',I18N.t('Память пуста')));return}
  cells.forEach(cell=>{
    const row=el('button','memory-cell'); row.type='button';
    row.append(el('div','memory-id',String(cell.id||'')));
    row.append(el('div','muted small',String(cell.cell_type||'')+' · '+String(cell.scope||'')+' · '+I18N.t('score')+' '+Number(cell.score||0).toFixed(2)+' · '+String(cell.status||'')));
    row.append(el('div','muted small',JSON.stringify(cell.content||{}).slice(0,160)));
    row.addEventListener('click',()=>showMemoryCell(agent,cell.id));
    box.append(row);
  });
}
async function showMemoryCell(agent,id){
  try{
    const r=await fetch('/api/memory/show?agent='+encodeURIComponent(agent)+'&id='+encodeURIComponent(id),{cache:'no-store'});
    if(!r.ok)throw new Error(await r.text());
    const data=await r.json();
    if(data.error)throw new Error(String(data.error));
    const detail=$('memoryDetail');
    detail.hidden=false;
    detail.textContent=JSON.stringify(data,null,2);
  }catch(e){
    const detail=$('memoryDetail'); detail.hidden=false; detail.textContent=I18N.t('Память недоступна: ')+e;
  }
}
function setSystemTab(name){
  const tabs=[...document.querySelectorAll('[data-sys-tab]')];
  tabs.forEach(tab=>{
    const active=tab.dataset.sysTab===name;
    tab.classList.toggle('is-active',active);
    tab.setAttribute('aria-selected',active?'true':'false');
    tab.tabIndex=active?0:-1;
  });
  const logs=$('sysLogsPane'); if(logs)logs.hidden=name!=='logs';
  const tools=$('sysToolsPane'); if(tools)tools.hidden=name!=='tools';
  const models=$('sysModelsPane'); if(models)models.hidden=name!=='models';
  const services=$('sysServicesPane'); if(services)services.hidden=name!=='services';
  const traces=$('sysTracesPane'); if(traces)traces.hidden=name!=='traces';
  const audit=$('sysAuditPane'); if(audit)audit.hidden=name!=='audit';
  const config=$('sysConfigPane'); if(config)config.hidden=name!=='config';
  const runtime=$('sysRuntimePane'); if(runtime)runtime.hidden=name!=='runtime';
  const profile=$('sysProfilePane'); if(profile)profile.hidden=name!=='profile';
  const agent=$('sysAgentPane'); if(agent)agent.hidden=name!=='agent';
  const sysagents=$('sysSysAgentsPane'); if(sysagents)sysagents.hidden=name!=='sysagents';
  const catalog=$('sysCatalogPane'); if(catalog)catalog.hidden=name!=='catalog';
  const memory=$('sysMemoryPane'); if(memory)memory.hidden=name!=='memory';
  if(name==='memory')loadMemory();
  const debug=$('sysDebugPane'); if(debug)debug.hidden=name!=='debug';
  if(name==='tools'){
    const session=$('toolSession');
    if(session&&!session.value)session.value=chatState.thread||'ui-manual';
  }
}
(function bindSystemTabs(){
  const tabs=[...document.querySelectorAll('[data-sys-tab]')];
  tabs.forEach((tab,index)=>{
    tab.addEventListener('click',()=>setSystemTab(tab.dataset.sysTab));
    tab.addEventListener('keydown',ev=>{
      if(ev.key!=='ArrowRight'&&ev.key!=='ArrowLeft')return;
      ev.preventDefault();
      const delta=ev.key==='ArrowRight'?1:-1;
      const next=tabs[(index+delta+tabs.length)%tabs.length];
      setSystemTab(next.dataset.sysTab);
      next.focus();
    });
  });
})();
function bindTools(options){
  const select=$('toolName');
  const keep=select.value;
  select.replaceChildren();
  (options||[]).forEach(name=>{const opt=el('option',null,name);opt.value=name;select.append(opt)});
  if(keep&&[...select.options].some(o=>o.value===keep))select.value=keep;
  else if([...select.options].some(o=>o.value==='calc'))select.value='calc';
  $('toolSession').placeholder=I18N.t('сессия: ')+(chatState.thread||'ui-manual');
}
async function runTool(){
  const session=($('toolSession').value||'').trim()||chatState.thread||'ui-manual';
  const tool=$('toolName').value;
  let args={};
  try{args=JSON.parse($('toolArgs').value||'{}')}catch(e){banner('err',I18N.t('Аргументы — не JSON: ')+e);return}
  const pre=$('toolResult');
  pre.textContent=I18N.t('выполняется…');
  try{
    const r=await fetch('/api/tool/call',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({session,tool,arguments:args})});
    const text=await r.text();
    if(!r.ok)throw new Error(text);
    const data=JSON.parse(text);
    if(data.status==='approval_required'){
      pre.textContent=I18N.t('требуется подтверждение: ')+data.tool;
      banner('warn',I18N.t('Инструмент ')+data.tool+I18N.t(' требует подтверждения в консоли: ')+String(data.hint||'harnessctl chat → "approve? [y/N]"'));
    }else{
      pre.textContent=(data.status||'?')+' · '+data.tool+'\n\n'+String(data.observation||data.message||'');
      if(data.status!=='ok')banner('err',I18N.t('Инструмент ')+data.tool+': '+String(data.message||'error'));
    }
    loadTraces(); loadSessions();
  }catch(e){pre.textContent=I18N.t('ошибка: ')+e; banner('err',I18N.t('Вызов инструмента не удался: ')+e)}
}
function renderTraces(data){
  const all=data.spans||[];
  const spans=all.filter(s=>{
    if(traceState.toolsOnly&&!s.name.startsWith('execute_tool')&&s.name!=='tool.call.direct')return false;
    if(traceState.errorsOnly&&spanOk(s))return false;
    return true;
  });
  const box=document.createDocumentFragment();
  const meta=el('div','muted small','span: '+spans.length+I18N.t(' из ')+(data.available||all.length)+(data.truncated?I18N.t(' · показаны только последние'):''));
  box.append(meta);
  if(!spans.length){box.append(el('div','muted',I18N.t('трейсов нет')));$('traces').replaceChildren(box);return}
  const groups=new Map();
  spans.forEach(s=>{
    const key=s.trace_id||'—';
    if(!groups.has(key))groups.set(key,[]);
    groups.get(key).push(s);
  });
  const ordered=[...groups.entries()].sort((a,b)=>{
    const first=g=>Math.min(...g.map(s=>s.start_unix_nano||0));
    return first(b[1])-first(a[1]);
  });
  ordered.slice(0,20).forEach(([traceId,group])=>{
    const attrs0=spanAttrs(group[0]);
    const start=Math.min(...group.map(s=>s.start_unix_nano||0));
    const end=Math.max(...group.map(s=>s.end_unix_nano||0));
    const steps=Math.max(...group.map(s=>Number(spanAttrs(s)['harness.step']||0)));
    const tools=group.filter(s=>s.name.startsWith('execute_tool')||s.name==='tool.call.direct').length;
    const errors=group.filter(s=>!spanOk(s)).length;
    const head=el('div','trace-head');
    const title=el('span','');
    title.append(el('span','pill',spanAttrs(group[0])['harness.agent.id']||'agent'));
    const session=spanAttrs(group[0])['harness.session'];
    if(session){
      const open=el('button','mini',session); open.type='button'; open.title=I18N.t('открыть диалог');
      open.addEventListener('click',()=>openAssistantSession(session));
      title.append(' ',open);
    }else{title.append(' ',el('span','muted',I18N.t('без сессии')))}
    const facts=[group.length+' span',Math.round((end-start)/1e6)+' ms'];
    if(steps)facts.push(I18N.t('шагов ')+steps);
    if(tools)facts.push('tool '+tools);
    if(errors)facts.push(I18N.t('ошибок ')+errors);
    head.append(title,traceBadge(facts.join(' · '),errors?'err':''));
    const card=el('div','trace');
    card.append(head,traceBadge(traceId,'muted'));
    const byId=new Map(group.map(s=>[s.span_id,s]));
    const children=new Map();
    const roots=[];
    group.forEach(s=>{
      const parent=s.parent_span_id;
      if(parent&&byId.has(parent)){
        if(!children.has(parent))children.set(parent,[]);
        children.get(parent).push(s);
      }else{roots.push(s)}
    });
    const row=(span,depth)=>{
      const a=spanAttrs(span);
      const details=el('details','span-row');
      if(!spanOk(span))details.className+=' err';
      else if(span.name==='approval.wait'||span.name==='approval.request')details.className+=' warn';
      const summary=el('summary','');
      summary.style.paddingLeft=(depth*14)+'px';
      const label=span.name+(a['harness.tool.name']?' · '+a['harness.tool.name']:'')+(a['harness.step']!=null?I18N.t(' · шаг ')+a['harness.step']:'');
      summary.append(el('span','',label));
      const facts=[spanMs(span)+' ms'];
      if(a['gen_ai.request.model'])facts.push(a['gen_ai.system']||'model');
      if(a['harness.tool.ok']===false)facts.push(I18N.t('ошибка'));
      if(span.name==='approval.wait'&&spanMs(span)>0)facts.push(I18N.t('ожидание'));
      summary.append(' ',el('span','pill'+(spanOk(span)?'':' err'),facts.join(' · ')));
      details.append(summary,el('pre','attrs',JSON.stringify(a,null,1).slice(0,1200)));
      card.append(details);
      (children.get(span.span_id)||[]).forEach(child=>row(child,depth+1));
    };
    roots.forEach(root=>row(root,0));
    box.append(card);
  });
  $('traces').replaceChildren(box);
}
function bindTraces(){
  const agent=$('traceAgent'), session=$('traceSession');
  const apply=()=>{traceState.agent=agent.value.trim();traceState.session=session.value.trim();loadTraces();};
  agent.addEventListener('change',apply);
  session.addEventListener('change',apply);
  $('traceTools').addEventListener('change',ev=>{traceState.toolsOnly=ev.target.checked;loadTraces();});
  $('traceErrors').addEventListener('change',ev=>{traceState.errorsOnly=ev.target.checked;loadTraces();});
  $('traceRefresh').addEventListener('click',apply);
}
// Read-only system agents panel (S7): the broker probes the five role sockets
// and merges harnessd's supervisor view, so the browser never opens a socket.
let systemStatusBusy=false;
async function loadSystemStatus(){
  const box=$('systemAgents'); if(!box||systemStatusBusy)return;
  systemStatusBusy=true;
  try{
    const r=await fetch('/api/system/status',{cache:'no-store'});
    if(!r.ok)throw new Error('http '+r.status);
    renderSystemStatus(await r.json());
  }catch(e){box.replaceChildren(el('span','err',I18N.t('system.status недоступен: ')+e));}
  finally{systemStatusBusy=false;}
}
function renderSystemStatus(data){
  const box=$('systemAgents'); if(!box)return;
  const roles=(data&&data.roles)||[];
  const frag=document.createDocumentFragment();
  roles.forEach(entry=>{
    const role=entry.role||'?';
    const running=entry.available===true;
    const state=running?'running':'unavailable';
    frag.append(row(role,state));
    const health=entry.health;
    if(health&&typeof health==='object'){
      const facts=[];
      if(health.free_bytes!=null)facts.push('free '+fmtBytes(health.free_bytes));
      if(health.total_bytes!=null)facts.push('total '+fmtBytes(health.total_bytes));
      if(health.degraded===true)facts.push('degraded');
      if(health.updated_ms)facts.push(ago(health.updated_ms));
      if(facts.length)frag.append(el('div','muted small',' '+facts.join(' · ')));
    }
    const st=entry.status;
    if(st&&st.pid!=null)frag.append(el('div','muted small',' pid '+st.pid+(st.version?' · '+st.version:'')));
    else if(entry.error)frag.append(el('div','muted small',' '+entry.error));
  });
  if(!roles.length)frag.append(el('div','muted',I18N.t('данных нет')));
  box.replaceChildren(frag);
}
load();
const chatState={thread:null,model:null,modelSource:null,controller:null,assistant:null,assistantBlocks:null,assistantText:null,reasoning:null,turnDone:null,runStarted:0,tools:new Map(),steps:0,tokensIn:0,tokensOut:0,raw:'',grants:[],accessMode:'workspace'};
// Tools the "allow for session" button covers (mirror of agentd's
// GRANTABLE_TOOLS). bash/http.fetch stay approval-only in v1.
const GRANTABLE_TOOLS=['fs.write','fs.edit','fs.mkdir','fs.delete','fs.move','apply_patch'];
const agentId=()=>{
  const raw=($('agent').textContent||'').split(':').slice(1).join(':').trim();
  const match=raw.match(/a-[A-Za-z0-9_-]+/);
  return match?match[0]:'a-assistant';
};
const DEFAULT_PROMPTS=[
  I18N.t('Сколько времени в Москве?'),
  I18N.t('Проверь здоровье системы и расскажи, что работает'),
  I18N.t('Создай файл /work/note.txt с текстом hello')
];
const APP_MANAGER_PROMPTS=[
  I18N.t('Создай приложение для заметок с окном и списком'),
  I18N.t('Установи приложение из каталога'),
  I18N.t('Проверь обновления установленных приложений')
];
function bindSuggestion(btn){
  btn.addEventListener('click',()=>{
    const msg=$('message');
    msg.value=btn.dataset.prompt||btn.textContent||'';
    msg.focus();
    msg.dispatchEvent(new Event('input'));
  });
}
function buildEmptyState(){
  const wrap=el('div','empty-state'); wrap.id='threadEmpty';
  const mark=el('div','empty-mark','H'); mark.setAttribute('aria-hidden','true');
  wrap.append(mark,el('h2','',I18N.t('Агент готов к работе')),
    el('p','',I18N.t('Спросите что угодно или начните с готового сценария. Все действия будут видны в диалоге.')));
  const box=el('div','suggestions');
  DEFAULT_PROMPTS.forEach(prompt=>{
    const btn=el('button','suggestion',prompt); btn.type='button'; btn.dataset.prompt=prompt;
    bindSuggestion(btn); box.append(btn);
  });
  wrap.append(box); return wrap;
}
function setView(view){
  const target=view==='system'?'system':'desktop';
  document.body.dataset.view=target;
  const desktop=$('desktopView');
  if(desktop)desktop.hidden=target!=='desktop';
  const chat=$('chatView');
  if(chat)chat.hidden=true;
  $('systemView').hidden=target!=='system';
  document.querySelectorAll('.view-tab').forEach(tab=>{
    const on=tab.dataset.viewTarget===target;
    tab.classList.toggle('is-active',on);
    tab.setAttribute('aria-selected',on?'true':'false');
  });
  if(target==='system'){loadTraces();loadSessions();loadSystemStatus();}
  else {layoutDesktopWindows();}
}
async function syncThreadAfterApproval(session){
  if(!session)return;
  try{
    const r=await fetch('/api/sessions/events?id='+encodeURIComponent(agentId())+'&session='+encodeURIComponent(session)+'&limit=100',{cache:'no-store'});
    if(!r.ok)return;
    const data=await r.json();
    const assistants=(data.events||[]).filter(ev=>ev.type==='assistant.message');
    const last=assistants[assistants.length-1];
    const content=last&&last.data&&last.data.content;
    if(!content)return;
    const seen=[...document.querySelectorAll('.msg.assistant .bubble')].some(b=>b.textContent===content);
    if(!seen)addMessage('assistant',String(content));
  }catch(_){}
}
// Separate answer box for a blocked ask_user (same contract as the desktop
// window chat): the main composer is disabled while the run is active.
function questionRequired(v){
  const session=String(v.session||chatState.thread||'');
  const options=Array.isArray(v.options)?v.options.map(String).filter(Boolean):[];
  const card=el('div','approval-card question-card');
  const head=el('div','approval-head');
  head.append(el('span','','❓'),el('span','',I18N.t('Вопрос агента')));
  card.append(head);
  card.append(el('div','approval-target',String(v.question||'')));
  const actions=el('div','approval-actions');
  const input=el('input','question-input');
  input.type='text';
  input.placeholder=I18N.t('Ответ…');
  input.setAttribute('aria-label',I18N.t('Ответ на вопрос агента'));
  const sendBtn=el('button','primary',I18N.t('Ответить'));
  sendBtn.type='button';
  const controls=el('div','question-answer');
  controls.append(input,sendBtn);
  const status=el('div','approval-note','');
  const agent=typeof agentId==='function'?agentId():undefined;
  const send=async text=>{
    const value=String(text||'').trim();
    if(!value){input.focus();return;}
    if(!session){status.textContent=I18N.t('Нет session для ответа.');return;}
    sendBtn.disabled=true; input.disabled=true;
    actions.querySelectorAll('button').forEach(btn=>{btn.disabled=true;});
    try{
      const body={session,answer:value};
      if(agent)body.agent=agent;
      const r=await fetch('/api/answer',{
        method:'POST',
        headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},
        body:JSON.stringify(body)
      });
      const raw=await r.text();
      let data={}; try{data=JSON.parse(raw)}catch(_){/* keep empty */}
      if(!r.ok||data.error)throw new Error(typeof data.error==='string'?data.error:(raw||'http '+r.status));
      addMessage('user',value);
      $('approval').replaceChildren(banner('info',I18N.t('Ответ отправлен агенту.')));
    }catch(err){
      status.textContent=I18N.t('Не удалось отправить ответ: ')+err;
      sendBtn.disabled=false; input.disabled=false;
      actions.querySelectorAll('button').forEach(btn=>{btn.disabled=false;});
    }
  };
  options.forEach(option=>{
    const btn=el('button','',option); btn.type='button';
    btn.addEventListener('click',()=>send(option));
    actions.append(btn);
  });
  if(options.length)card.append(actions);
  sendBtn.addEventListener('click',()=>send(input.value));
  input.addEventListener('keydown',ev=>{
    if(ev.key==='Enter'&&!ev.shiftKey){ev.preventDefault();send(input.value);}
  });
  card.append(controls,status);
  $('approval').replaceChildren(card);
  input.focus();
}
function approvalRequired(v){
  const card=el('div','approval-card');
  const head=el('div','approval-head'); head.append(el('span','','⚠'),el('span','',I18N.t('Требуется подтверждение')));
  card.append(head);
  card.append(el('div','approval-target',I18N.t('Инструмент: ')+String(v.tool||'tool')+' · '+(v.question||'')));
  const session=v.session||chatState.thread||'';
  const command=session&&v.state_digest
    ? 'harnessctl approve '+session+' --digest '+v.state_digest
    : 'harnessctl approvals';
  const actions=el('div','approval-actions');
  const approve=el('button','primary',I18N.t('Подтвердить действие')); approve.type='button';
  const deny=el('button','danger',I18N.t('Отклонить')); deny.type='button';
  const grantable=GRANTABLE_TOOLS.includes(String(v.tool||''));
  const forSession=grantable?el('button','',I18N.t('Разрешить для сессии')):null;
  if(forSession)forSession.type='button';
  const decide=async(allow,scope)=>{
    if(!session||!v.state_digest){banner('err',I18N.t('Нет session/state_digest — обновите approval.'));return;}
    approve.disabled=true; deny.disabled=true; if(forSession)forSession.disabled=true;
    try{
      const r=await fetch('/api/approvals',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({session,allow,state_digest:v.state_digest,scope:scope||'once'})});
      const text=await r.text();
      if(!r.ok)throw new Error(text);
      let data={}; try{data=JSON.parse(text)}catch(_){}
      const status=String(data.status||'');
      if(status==='error'){
        $('approval').replaceChildren(banner('err',I18N.t('Агент не завершил действие: ')+(data.message||I18N.t('ошибка без текста'))));
      }else if(status==='approval_required'){
        if(data.session)chatState.thread=String(data.session);
        approvalRequired(data);
        loadTraces();
      }else{
        $('approval').replaceChildren(banner('info',allow?(scope==='session'?I18N.t('Инструмент разрешён для этой сессии.'):I18N.t('Действие подтверждено.')):I18N.t('Действие отклонено.')));
        if(data&&data.answer)addMessage('assistant',String(data.answer));
        else await syncThreadAfterApproval(session);
      }
      load(); loadTraces(); loadSessions(); loadGrants();
    }catch(e){
      banner('err',I18N.t('Не удалось ')+(allow?I18N.t('подтвердить'):I18N.t('отклонить'))+': '+e);
    }finally{approve.disabled=false;deny.disabled=false;if(forSession)forSession.disabled=false;}
  };
  approve.addEventListener('click',()=>decide(true,'once'));
  deny.addEventListener('click',()=>decide(false,'once'));
  if(forSession)forSession.addEventListener('click',()=>decide(true,'session'));
  actions.append(approve);
  if(forSession)actions.append(forSession);
  actions.append(deny);
  card.append(actions);
  if(forSession)card.append(el('div','approval-note',I18N.t('«Для сессии»: инструмент будет выполняться без подтверждения до конца сессии (24 ч) или до отзыва. Решение пишется в audit.')));
  card.append(el('div','approval-note',I18N.t('Решение будет записано в audit и выполнено в песочнице.')));
  if(session)card.append(el('div','approval-note mono','session: '+session));
  if(v.state_digest)card.append(el('div','approval-note mono','state_digest: '+v.state_digest));
  if(v.arguments)card.append(el('pre','approval-args',JSON.stringify(v.arguments,null,2)));
  const secondary=el('div','approval-actions approval-actions--secondary');
  const copy=el('button','',I18N.t('Скопировать команду approve')); copy.type='button';
  copy.addEventListener('click',()=>{
    if(navigator.clipboard&&navigator.clipboard.writeText)navigator.clipboard.writeText(command);
    copy.textContent=I18N.t('Скопировано');
    setTimeout(()=>{copy.textContent=I18N.t('Скопировать команду approve')},1200);
  });
  const refresh=el('button','',I18N.t('Обновить')); refresh.type='button';
  refresh.addEventListener('click',()=>{load();loadTraces();loadSessions();});
  const hide=el('button','',I18N.t('Скрыть')); hide.type='button';
  hide.addEventListener('click',()=>$('approval').replaceChildren());
  secondary.append(copy,refresh,hide); card.append(secondary);
  $('approval').replaceChildren(card);
}

function tr(key,vars,fallback){
  if(window.I18N&&typeof I18N.t==='function')return I18N.t(key,vars);
  return fallback!==undefined?fallback:key;
}
function formatAge(ms){
  if(!ms)return '—';
  const d=Math.max(0,Date.now()-ms);
  if(d<60000)return I18N.t('time.just_now');
  if(d<3600000){const n=Math.round(d/60000);return I18N.t('time.minutes',{n})}
  if(d<86400000){const n=Math.floor(d/3600000);return I18N.t('time.hours',{n})}
  if(d<7*86400000){const n=Math.floor(d/86400000);return I18N.t('time.days',{n})}
  const lang=(window.I18N&&I18N.getLang)?I18N.getLang():'ru';
  return new Intl.DateTimeFormat(lang,{day:'numeric',month:'short'}).format(new Date(ms));
}
function formatFullDate(ms){
  if(!ms)return '—';
  const lang=(window.I18N&&I18N.getLang)?I18N.getLang():'ru';
  return new Intl.DateTimeFormat(lang,{dateStyle:'medium',timeStyle:'short'}).format(new Date(ms));
}
async function loadSessions(){
  try{
    const r=await fetch('/api/sessions?id='+encodeURIComponent(agentId()),{cache:'no-store'});
    const text=await r.text();
    if(!r.ok)throw new Error(text||('http '+r.status));
    const data=JSON.parse(text); const list=data.sessions||[];
    const box=document.createDocumentFragment();
    if(!list.length){box.append(el('div','muted',I18N.t('sessions.empty')))}
    list.forEach(s=>{
      const title=(s.preview||'').trim()||I18N.t('sessions.untitled');
      const row=el('button','session-row');
      row.type='button';
      row.dataset.session=s.session;
      row.title=s.session+' · '+title+' · '+formatFullDate(s.updated_ms);
      row.setAttribute('aria-label',title+', '+formatAge(s.updated_ms));
      row.append(el('span','session-title',title));
      row.append(el('span','session-age',formatAge(s.updated_ms)));
      row.addEventListener('click',()=>openAssistantSession(s.session));
      box.append(row);
    });
    show('sessions',box);
  }catch(e){$('sessions').replaceChildren(el('span','err',I18N.t('история недоступна: ')+e));}
}
function resetThread(){
  if(chatState.reasoning)finishReasoning();
  chatState.thread=null; chatState.model=null; chatState.modelSource=null; chatState.assistant=null; chatState.assistantBlocks=null; chatState.assistantText=null;
  chatState.reasoning=null; chatState.turnDone=null; chatState.runStarted=0;
  chatState.tools.clear(); chatState.steps=0; chatState.tokensIn=0; chatState.tokensOut=0; chatState.raw='';
  $('thread').replaceChildren(buildEmptyState());
  clearApproval(); $('chatStatus').textContent='thread: —';
  const title=$('taskTitle'); if(title)title.textContent=I18N.t('Что сделать?');
  syncComposerModels(statusModels());
}
async function openSession(session){
  try{
    const r=await fetch('/api/sessions/events?id='+encodeURIComponent(agentId())+'&session='+encodeURIComponent(session),{cache:'no-store'});
    if(!r.ok)throw new Error('http '+r.status);
    const data=await r.json();
    resetThread();
    chatState.thread=session;
    const log=$('thread'); log.replaceChildren();
    const tools=new Map();
    (data.events||[]).forEach(ev=>{
      const type=ev.type||''; const d=ev.data||{};
      if(type==='user.message'){
        const wrap=el('div','msg user'); wrap.append(el('div','bubble',d.content||'')); log.append(wrap);
      }else if(type==='assistant.message'){
        const wrap=el('div','msg assistant'); wrap.append(el('div','bubble',d.content||'')); log.append(wrap);
      }else if(type==='tool.call'){
        const details=el('details','tool'); details.open=false;
        details.append(el('summary','',String(d.tool||'tool')));
        details.append(el('div','muted',JSON.stringify(d.arguments||{})));
        log.append(details);
      }else if(type==='tool.result'){
        const details=el('details','tool '+(d.ok?'ok':'err')); details.open=false;
        details.append(el('summary','',String(d.tool||'tool')));
        details.append(el('div','muted',String(d.observation||'')));
        log.append(details);
      }else if(type==='approval.request'||type==='approval.denied'||type==='error'){
        log.append(el('div','banner warn',type+': '+JSON.stringify(d).slice(0,300)));
      }
    });
    if(!log.childElementCount)log.append(el('div','muted',I18N.t('В этом диалоге нет сообщений.')));
    if(data.truncated)log.append(el('div','muted',I18N.t('Показаны последние события (история обрезана).')));
    try{
      const mr=await fetch('/api/sessions/model?id='+encodeURIComponent(agentId())+'&session='+encodeURIComponent(session),{cache:'no-store'});
      if(mr.ok){const md=await mr.json(); chatState.model=md.profile||null; chatState.modelSource=md.source||null;}
    }catch(_){/* selector falls back to the agent default */}
    log.scrollTop=log.scrollHeight;
    $('chatStatus').textContent='thread: '+session+I18N.t(' · история');
    syncComposerModels(statusModels());
    const title=$('taskTitle'); if(title)title.textContent=I18N.t('История диалога');
  }catch(e){ banner('err',I18N.t('Не удалось открыть ')+session+': '+e); }
}
function clearApproval(){$('approval').replaceChildren()}
function banner(kind,text,extra){const b=el('div','banner '+kind,text);if(extra)b.append(extra);$('approval').replaceChildren(b);return b}
function addMessage(role,text){
  const log=$('thread'); const placeholder=log.querySelector('.empty-state'); if(placeholder)placeholder.remove();
  const wrap=el('div','msg '+role); const bubble=el('div','bubble',text); wrap.append(bubble);
  log.append(wrap); log.scrollTop=log.scrollHeight; return bubble;
}
// Assistant bubble = blocks (reasoning disclosures, tool cards) + answer text.
// The text is a child, so streaming the final answer never wipes the blocks.
function ensureAssistant(){
  if(chatState.assistant)return chatState.assistant;
  const log=$('thread'); const placeholder=log.querySelector('.empty-state'); if(placeholder)placeholder.remove();
  const wrap=el('div','msg assistant');
  const bubble=el('div','bubble');
  const blocks=el('div','assistant-blocks');
  const text=el('div','bubble-text');
  bubble.hidden=true; bubble.append(blocks,text); wrap.append(bubble); log.append(wrap);
  chatState.assistant=bubble; chatState.assistantBlocks=blocks; chatState.assistantText=text;
  log.scrollTop=log.scrollHeight;
  return bubble;
}
function refreshAssistant(){
  if(!chatState.assistant)return;
  const text=chatState.assistantText?chatState.assistantText.textContent:'';
  chatState.assistant.hidden=!text&&!chatState.assistantBlocks.childElementCount;
}
// Reasoning disclosure (pattern from deepseek-harness): icon + one-line summary,
// expandable body; hidden reasoning never enters the transcript or history.
let reasoningId=0;
function reasoningFirstLine(text){
  const clean=(text||'').trim();
  if(!clean)return '';
  return clean.split('\n')[0].replace(/\*\*/g,'').trim();
}
function reasoningSummary(text,running){
  const clean=(text||'').trim();
  if(!clean)return '';
  if(!running)return reasoningFirstLine(clean);
  const parts=clean.split(/\r?\n(?:[\t ]*\r?\n)+/);
  const complete=/\r?\n(?:[\t ]*\r?\n)+\s*$/.test(text)?parts:parts.slice(0,-1);
  const last=(complete[complete.length-1]||'').trim();
  return last?last.split('\n')[0].replace(/\*\*/g,'').trim():'';
}
function reasoningRow(){
  if(chatState.reasoning)return chatState.reasoning;
  ensureAssistant();
  const root=el('div','reasoning'); root.dataset.state='running';
  const head=el('button','reasoning-head'); head.type='button'; head.setAttribute('aria-expanded','false');
  const icon=el('img','reasoning-icon'); icon.src='/logo-spin.gif'; icon.alt=''; icon.setAttribute('aria-hidden','true');
  const title=el('span','reasoning-title',I18N.t('Размышление'));
  const dot=el('span','reasoning-dot'); dot.setAttribute('aria-hidden','true');
  const summary=el('span','reasoning-summary');
  const chevron=el('span','reasoning-chevron','›'); chevron.setAttribute('aria-hidden','true');
  head.append(icon,title,dot,summary,chevron);
  const body=el('div','reasoning-body'); body.id='reasoning-'+(++reasoningId);
  head.setAttribute('aria-controls',body.id);
  const status=el('span','sr-only');
  root.append(head,body,status);
  head.addEventListener('click',()=>{
    const open=root.dataset.expanded!=='1';
    if(open)root.dataset.expanded='1'; else delete root.dataset.expanded;
    head.setAttribute('aria-expanded',open?'true':'false');
    if(open)body.scrollTop=body.scrollHeight;
  });
  chatState.assistantBlocks.append(root);
  chatState.reasoning={root,head,summary,body,status,icon,text:'',running:true,timer:null};
  refreshAssistant();
  return chatState.reasoning;
}
function renderReasoning(){
  const r=chatState.reasoning; if(!r)return;
  r.timer=null;
  const summary=reasoningSummary(r.text,r.running);
  r.summary.textContent=summary;
  if(summary)r.root.dataset.preview='1'; else delete r.root.dataset.preview;
  r.body.textContent=r.text;
  r.status.textContent=r.running?I18N.t('размышляет…'):'';
  if(r.root.dataset.expanded==='1')r.body.scrollTop=r.body.scrollHeight;
  refreshAssistant();
}
function finishReasoning(){
  const r=chatState.reasoning; if(!r)return;
  if(r.timer){clearTimeout(r.timer);r.timer=null;}
  r.running=false; r.root.dataset.state='ok';
  // Stop the spinner after the reasoning ends: keep the brand mark as a
  // static first frame instead of the animated GIF.
  if(r.icon)r.icon.src='/logo-spin-frame.png';
  renderReasoning();
}
function formatRunDuration(ms){
  const total=Math.max(1,Math.floor(ms/1000));
  const hours=Math.floor(total/3600), minutes=Math.floor(total/60)%60, seconds=total%60;
  const ru=(window.I18N&&I18N.getLang?I18N.getLang():'ru')==='ru';
  const parts=[];
  if(hours>0)parts.push(hours+(ru?'ч':'h'));
  if(total>=60)parts.push(minutes+(ru?'м':'m'));
  parts.push(seconds+(ru?'с':'s'));
  return parts.join(' ');
}
function turnDoneRow(label,stats,collapsible){
  ensureAssistant();
  const row=el('div','turn-done');
  const head=el('button','turn-done-head'); head.type='button';
  const labelEl=el('span','turn-done-label',label);
  const statsEl=el('span','turn-done-stats',stats);
  head.append(labelEl,statsEl);
  if(collapsible){
    row.dataset.expanded='0';
    head.setAttribute('aria-expanded','false');
    const chevron=el('span','turn-done-chevron','⌄'); chevron.setAttribute('aria-hidden','true');
    head.append(chevron);
    head.addEventListener('click',()=>{
      const open=row.dataset.expanded!=='1';
      row.dataset.expanded=open?'1':'0';
      head.setAttribute('aria-expanded',open?'true':'false');
      chatState.assistantBlocks.hidden=!open;
    });
    chatState.assistantBlocks.hidden=true;
  }else{
    row.dataset.expanded='1';
    head.disabled=true;
    head.setAttribute('aria-expanded','false');
  }
  row.append(head);
  chatState.assistant.insertBefore(row,chatState.assistant.firstChild);
  chatState.turnDone=row;
  refreshAssistant();
}
function finishTurn(kind){
  if(chatState.turnDone||!chatState.assistant)return;
  const elapsed=chatState.runStarted?Date.now()-chatState.runStarted:0;
  const label=kind==='failed'?I18N.t('Не удалось')
    :kind==='stopped'?I18N.t('Остановлено')
      :I18N.t('Завершено в ')+formatRunDuration(elapsed);
  const stats=I18N.t('шагов: ')+(chatState.steps||0)+' · '+I18N.t('токены: ')+chatState.tokensIn+'→'+chatState.tokensOut;
  turnDoneRow(label,stats,!!(chatState.assistantBlocks&&chatState.assistantBlocks.childElementCount));
}
function resetReasoning(){
  const r=chatState.reasoning;
  if(r&&r.timer)clearTimeout(r.timer);
  chatState.reasoning=null;
}
function setRunning(running){
  $('send').disabled=running; $('stop').hidden=!running;
  $('thread').setAttribute('aria-busy',running?'true':'false');
  document.body.classList.toggle('is-running',running);
  if(running)$('chatStatus').textContent='thread: '+(chatState.thread||I18N.t('новая сессия'))+I18N.t(' · выполняется');
  else if(chatState.thread)$('chatStatus').textContent='thread: '+chatState.thread;
  syncComposerModels(statusModels());
}
function toolCard(id,name){
  let card=chatState.tools.get(id); if(card)return card;
  const details=el('details','tool'); details.open=true;
  const summary=el('summary','',name||'tool'); const body=el('div','muted','');
  details.append(summary,body); ensureAssistant(); chatState.assistantBlocks.append(details); refreshAssistant();
  card={details,summary,body,args:''}; chatState.tools.set(id,card); return card;
}
function prettyStream(raw){
  const text=raw.trim();
  if(!text.startsWith('{'))return raw;
  try{
    const o=JSON.parse(text);
    if(o&&typeof o.answer==='string')return o.answer;
    if(o&&o.tool)return '';
    return raw;
  }catch(e){}
  const m=raw.match(/"answer"\s*:\s*"([\s\S]*)$/);
  if(m)return m[1].replace(/"\s*\}?\s*$/,'');
  return '';
}
function handle(ev){
  if(ev.type==='RUN_STARTED'){
    if(ev.threadId)chatState.thread=ev.threadId;
    if(!chatState.model)chatState.model=agentDefaultModel(defaultAssistantId())||null;
    syncAccess();
    finishReasoning(); resetReasoning();
    if(!chatState.runStarted)chatState.runStarted=Date.now();
    setRunning(true); chatState.steps=0; clearApproval();
    if(ev.threadId)loadSessions();
    return;
  }
  if(ev.type==='STEP_STARTED'){
    finishReasoning(); resetReasoning();
    chatState.steps++; chatState.raw='';
    if(chatState.assistantText)chatState.assistantText.textContent='';
    refreshAssistant();
    $('chatStatus').textContent='thread: '+chatState.thread+I18N.t(' · шаг ')+chatState.steps;updateComposerStats();loadTraces();return
  }
  if(ev.type==='TEXT_MESSAGE_CONTENT'){
    chatState.raw=(chatState.raw||'')+(ev.delta||'');
    const streamed=prettyStream(chatState.raw);
    if(streamed){ensureAssistant();chatState.assistantText.textContent=streamed;refreshAssistant();}
    $('thread').scrollTop=$('thread').scrollHeight; return;
  }
  if(ev.type==='CUSTOM'&&ev.name==='harness.reasoning'){
    const r=reasoningRow();
    r.text+=((ev.value&&ev.value.delta)||'');
    if(!r.timer)r.timer=setTimeout(renderReasoning,80);
    $('thread').scrollTop=$('thread').scrollHeight;
    return;
  }
  if(ev.type==='TOOL_CALL_START'){toolCard(ev.toolCallId,ev.toolCallName);return}
  if(ev.type==='TOOL_CALL_ARGS'){const c=toolCard(ev.toolCallId,'tool');c.args+=(ev.delta||'');c.body.textContent=c.args;return}
  if(ev.type==='TOOL_CALL_RESULT'){
    const c=chatState.tools.get(ev.toolCallId)||toolCard(ev.toolCallId,'tool');
    if(ev.meta&&ev.meta.title)c.summary.textContent=ev.meta.title;
    c.details.className='tool '+(ev.isError?'err':'ok');
    c.details.dataset.status=(ev.meta&&ev.meta.status)||(ev.isError?'error':'ok');
    c.body.textContent=(c.args?c.args+'\n\n':'')+(ev.content||''); return;
  }
  if(ev.type==='CUSTOM'&&ev.name==='harness.ui'){
    const da=lastStatus&&lastStatus.default_agent;
    const id=da&&da.id;
    if(id)applyAgentUi(id,(ev.value&&ev.value.messages)||[]);
    return;
  }
  if(ev.type==='CUSTOM'&&ev.name==='harness.todos'){
    const items=(ev.value&&ev.value.todos)||[];
    const text=items.map(t=>{const s=(t&&t.status)||'pending';const mark=s==='completed'?'[x]':s==='in_progress'?'[~]':'[ ]';return mark+' '+String((t&&t.content)||'')}).join('\n');
    addMessage('assistant',I18N.t('План:\n')+(text||'—')); return;
  }
  if(ev.type==='CUSTOM'&&ev.name==='harness.user.question'){
    const v=ev.value||{}; const q=String(v.question||'');
    if(q){ addMessage('assistant','❓ '+q); questionRequired(v); }
    return;
  }
  if(ev.type==='CUSTOM'&&ev.name==='harness.approval.required'){
    const v=ev.value||{};
    // agentd suspends before running the tool, so no TOOL_CALL_START arrives:
    // render the pending call from the approval event itself.
    const card=toolCard('approval-'+(v.state_digest||v.tool),String(v.tool||'tool'));
    card.args=JSON.stringify(v.arguments||{});
    card.body.textContent=card.args;
    card.details.className='tool warn';
    approvalRequired(v);
    loadTraces(); return;
  }
  if(ev.type==='RUN_FINISHED'){
    finishReasoning();
    {const slot=$('approval');const stale=slot&&slot.querySelector('.question-card');if(stale)stale.remove();}
    const r=ev.result||{};
    if(r.tokensIn!=null)chatState.tokensIn=Number(r.tokensIn)||0;
    if(r.tokensOut!=null)chatState.tokensOut=Number(r.tokensOut)||0;
    if(r.steps!=null)chatState.steps=Number(r.steps)||0;
    updateComposerStats();
    if(typeof r.answer==='string'&&r.answer!==''){ensureAssistant();chatState.assistantText.textContent=r.answer;refreshAssistant();}
    finishTurn();
    setRunning(false); loadSessions(); loadTraces(); return;
  }
  if(ev.type==='RUN_ERROR'){
    finishReasoning();
    finishTurn('failed');
    {const slot=$('approval');const stale=slot&&slot.querySelector('.question-card');if(stale)stale.remove();}
    const msg=ev.message||'agent error';
    if(msg.indexOf('unknown session')>=0){chatState.thread=null;banner('err',I18N.t('Сессия не найдена — начат новый диалог, повторите сообщение.'));}
    else if(contextWindowExceeded(msg)) banner('warn',I18N.t('Контекст модели превышен. Сократите диалог или начните новый чат.')+' — '+msg);
    else banner('err',I18N.t('Ошибка выполнения: ')+msg);
    setRunning(false); loadSessions(); loadTraces(); return;
  }
}
$('chat').addEventListener('submit', async ev => {
  ev.preventDefault();
  const message=$('message').value.trim(); if(!message)return;
  const title=$('taskTitle'); if(title)title.textContent=I18N.t('Диалог с агентом');
  clearApproval(); addMessage('user',message); $('message').value=''; $('message').style.height='';
  if(chatState.reasoning)finishReasoning();
  chatState.assistant=null; chatState.assistantBlocks=null; chatState.assistantText=null;
  chatState.reasoning=null; chatState.turnDone=null; chatState.runStarted=Date.now();
  chatState.tools.clear(); chatState.steps=0; chatState.tokensIn=0; chatState.tokensOut=0; chatState.raw='';
  chatState.controller=new AbortController(); setRunning(true);
  const payload={message,access:chatState.accessMode}; if(chatState.thread)payload.session=chatState.thread;
  try{
    const res=await fetch('/api/agui',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload),signal:chatState.controller.signal});
    if(!res.ok||!res.body)throw new Error('http '+res.status+(res.status===503?I18N.t(' (модель загружается)'):''));
    const reader=res.body.getReader(); const dec=new TextDecoder(); let buf='';
    while(true){
      const {value,done}=await reader.read(); if(done)break;
      buf+=dec.decode(value,{stream:true});
      let idx;
      while((idx=buf.indexOf('\n\n'))>=0){
        const frame=buf.slice(0,idx); buf=buf.slice(idx+2);
        const line=frame.split('\n').find(x=>x.startsWith('data: ')); if(!line)continue;
        let parsed; try{parsed=JSON.parse(line.slice(6));}catch(e){continue;}
        handle(parsed);
      }
    }
    setRunning(false);
  }catch(e){
    if(e.name==='AbortError'){finishTurn('stopped');banner('info',I18N.t('Отображение остановлено. Агент продолжает работу на сервере, результат останется в журнале сессии.'));}
    else banner('err',I18N.t('Не удалось получить ответ: ')+e);
    setRunning(false);
  }finally{chatState.controller=null; finishReasoning();}
});
$('stop').addEventListener('click',()=>{if(chatState.controller)chatState.controller.abort()});
$('newChat').addEventListener('click',()=>{
  newAssistantChat();
});
function bindNav(){
  const toggle=$('navToggle'), overlay=$('navOverlay');
  const setOpen=open=>{
    document.body.classList.toggle('nav-open',open);
    overlay.hidden=!open;
    toggle.setAttribute('aria-expanded',open?'true':'false');
  };
  toggle.addEventListener('click',()=>setOpen(!document.body.classList.contains('nav-open')));
  overlay.addEventListener('click',()=>setOpen(false));
  document.addEventListener('keydown',ev=>{if(ev.key==='Escape')setOpen(false)});
  // A desktop window resized back up must not keep a hidden open state.
  window.addEventListener('resize',()=>{if(window.innerWidth>1200)setOpen(false)});
}
function setSendIdle(){$('send').disabled=false;$('stop').hidden=true}
loadSessions();
bindTraces();
bindAdmin();
bindNav();
bindSettings();
document.querySelectorAll('[data-view-target]').forEach(btn=>{
  btn.addEventListener('click',()=>{
    setView(btn.dataset.viewTarget);
    document.body.classList.remove('nav-open');
    $('navOverlay').hidden=true;
    $('navToggle').setAttribute('aria-expanded','false');
  });
});
const chatInput=$('message');
chatInput.addEventListener('keydown',ev=>{
  if(ev.key==='Enter'&&!ev.shiftKey){ev.preventDefault(); $('chat').requestSubmit();}
});
document.querySelectorAll('.suggestion').forEach(bindSuggestion);
$('message').addEventListener('input',()=>{
  const el=$('message'); el.style.height='auto'; el.style.height=Math.min(160,el.scrollHeight)+'px';
});
function renderLocalModelOptions(){
  const select=$('localModelSelect'); if(!select)return;
  const models=(lastStatus&&lastStatus.models&&lastStatus.models.local_models)||[];
  select.replaceChildren();
  if(!models.length){const option=el('option',null,I18N.t('в /models нет .gguf'));option.value='';select.append(option);select.disabled=true;return;}
  select.disabled=false;
  models.forEach(model=>{
    const option=el('option',null,model.name+' · '+fmtBytes(Number(model.bytes)||0));
    option.value=model.name; select.append(option);
  });
}
function setModelKind(kind){
  document.querySelectorAll('[data-model-kind]').forEach(tab=>{
    const active=tab.dataset.modelKind===kind;
    tab.classList.toggle('is-active',active); tab.setAttribute('aria-selected',active?'true':'false');
  });
  $('localModelForm').hidden=kind!=='local';
  $('dmrModelForm').hidden=kind!=='dmr';
  $('providerModelForm').hidden=kind!=='profile';
  $('modelAddStatus').textContent='';
}
function openModelAdd(){
  const overlay=$('modelAddOverlay'); if(!overlay)return;
  overlay.hidden=false; renderLocalModelOptions(); setModelKind('local');
  $('modelAddStatus').textContent='';
  $('modelAddClose').focus();
}
function closeModelAdd(){
  const overlay=$('modelAddOverlay'); if(!overlay)return;
  overlay.hidden=true; const open=$('modelAddOpen'); if(open)open.focus();
}
async function postModel(payload,path='/api/models/add'){
  const r=await fetch(path,{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify(payload)});
  const text=await r.text();
  if(!r.ok){
    let message=text; try{const data=JSON.parse(text); message=data.error||text}catch(_){}
    throw new Error(message);
  }
  try{return JSON.parse(text)}catch(_){return {ok:true};}
}
// ---------- edit an installed profile (cloud endpoint/key or local llama) ----------
const modelEditState={name:'',local:false,dmr:false};
function renderModelEditLocalOptions(current){
  const select=$('modelEditFile'); if(!select)return;
  const models=(lastStatus&&lastStatus.models&&lastStatus.models.local_models)||[];
  const list=models.slice();
  if(current&&!list.some(model=>model.name===current))list.unshift({name:current});
  select.replaceChildren();
  if(!list.length){const option=el('option',null,I18N.t('в /models нет .gguf'));option.value='';select.append(option);select.disabled=true;return;}
  select.disabled=false;
  list.forEach(model=>{
    const label=model.name+(model.bytes?' · '+fmtBytes(Number(model.bytes)||0):'');
    const option=el('option',null,label); option.value=model.name; select.append(option);
  });
  if(current)select.value=current;
}
function openModelEdit(profile){
  const overlay=$('modelEditOverlay'); if(!overlay)return;
  const kind=profile.protocol||profile.kind||'?';
  const local=kind==='local'||profile.name==='local';
  const dmr=!local&&(kind==='dmr'||modelType(profile)==='dmr');
  modelEditState.name=profile.name||''; modelEditState.local=local; modelEditState.dmr=dmr;
  $('modelEditTitle').textContent=I18N.t('Настроить модель')+' · '+modelEditState.name;
  $('modelEditMeta').textContent=(local?I18N.t('локальная llama.cpp'):(dmr?I18N.t('Docker Model Runner'):I18N.t('облачный профиль')))+' · '+modelType(profile);
  $('modelEditCloudFields').hidden=local||dmr;
  $('modelEditDmrFields').hidden=!dmr;
  $('modelEditLocalFields').hidden=!local;
  const egressLabel=$('modelEditEgress').closest('label'); if(egressLabel)egressLabel.hidden=local||dmr;
  $('modelEditStatus').textContent='';
  if(local){
    const hm=(lastStatus&&lastStatus.harness&&lastStatus.harness.model)||{};
    const file=(hm.path||'').split('/').filter(Boolean).pop()||'';
    renderModelEditLocalOptions(file);
    $('modelEditLocalUrl').value=hm.local_url||'http://127.0.0.1:8081';
    $('modelEditExternal').checked=hm.external===true;
    $('modelEditCtx').value=String(hm.ctx??4096);
    $('modelEditThreads').value=String(hm.threads??2);
    $('modelEditMem').value=String(hm.mem_budget_mb??1536);
    const thinking=!!(lastStatus&&lastStatus.models&&lastStatus.models.thinking);
    $('modelEditLocalThinking').value=thinking?'enabled':'disabled';
    $('modelEditTemperature').value=String(hm.temperature??0);
    $('modelEditTopP').value=String(hm.top_p??0.95);
    $('modelEditTopK').value=String(hm.top_k??40);
    $('modelEditRepeatPenalty').value=String(hm.repeat_penalty??1.1);
    $('modelEditRepeatLastN').value=String(hm.repeat_last_n??128);
    $('modelEditSeed').value=String(hm.seed??-1);
    $('modelEditBatch').value=String(hm.batch_size??2048);
    $('modelEditUbatch').value=String(hm.ubatch_size??512);
    $('modelEditParallel').value=String(hm.parallel??4);
    $('modelEditThreadsBatch').value=String(hm.threads_batch??0);
    $('modelEditFlashAttn').value=hm.flash_attn||'auto';
    $('modelEditLoadMode').value=hm.load_mode||'auto';
  }else if(dmr){
    $('modelEditDmrProvider').value=profile.provider||'Docker Model Runner';
    $('modelEditDmrUrl').value=profile.url||profile.base_url||'http://10.0.2.2:12434';
    $('modelEditDmrModel').value=profile.model||'';
    $('modelEditDmrTimeout').value=String(profile.timeout_s??120);
    $('modelEditDmrRetries').value=String(profile.retries??2);
    $('modelEditDmrThinking').value=profile.thinking||'default';
  }else{
    $('modelEditProvider').value=profile.provider||'';
    $('modelEditProtocol').value=kind==='local'?'openai':kind;
    $('modelEditBaseUrl').value=profile.base_url||'';
    $('modelEditModelId').value=profile.model||'';
    $('modelEditApiKey').value='';
    $('modelEditTimeout').value=String(profile.timeout_s??120);
    $('modelEditRetries').value=String(profile.retries??2);
    $('modelEditThinking').value=profile.thinking||'default';
    $('modelEditEgress').checked=profile.data_egress===true;
    $('modelEditOptions').value=profile.options?JSON.stringify(profile.options,null,2):'';
  }
  overlay.hidden=false;
  const first=local?$('modelEditFile'):(dmr?$('modelEditDmrUrl'):$('modelEditBaseUrl'));
  if(first&&first.focus)first.focus();
}
function closeModelEdit(){
  const overlay=$('modelEditOverlay'); if(!overlay)return;
  overlay.hidden=true;
}
function bindModelEdit(){
  const overlay=$('modelEditOverlay'), close=$('modelEditClose');
  if(close)close.addEventListener('click',closeModelEdit);
  if(overlay)overlay.addEventListener('click',ev=>{if(ev.target===overlay)closeModelEdit()});
  document.addEventListener('keydown',ev=>{if(ev.key==='Escape'&&overlay&&!overlay.hidden)closeModelEdit()});
  const form=$('modelEditForm');
  if(!form)return;
  form.addEventListener('submit',async ev=>{
    ev.preventDefault();
    const status=$('modelEditStatus');
    const local=modelEditState.local;
    const dmr=modelEditState.dmr;
    let extraOptions=null;
    if(!local&&!dmr){
      const raw=($('modelEditOptions').value||'').trim();
      if(raw){
        try{
          extraOptions=JSON.parse(raw);
          if(!extraOptions||Array.isArray(extraOptions)||typeof extraOptions!=='object')throw new Error(I18N.t('нужен JSON-объект'));
        }catch(err){
          status.textContent=I18N.t('Неверный JSON доп. параметров: ')+err.message;
          return;
        }
      }
    }
    const payload=local?{
      file:$('modelEditFile').value,
      local_url:$('modelEditLocalUrl').value.trim(),
      external:$('modelEditExternal').checked,
      ctx:Number($('modelEditCtx').value),
      threads:Number($('modelEditThreads').value),
      mem_mb:Number($('modelEditMem').value),
      thinking:$('modelEditLocalThinking').value==='enabled',
      temperature:Number($('modelEditTemperature').value),
      top_p:Number($('modelEditTopP').value),
      top_k:Number($('modelEditTopK').value),
      repeat_penalty:Number($('modelEditRepeatPenalty').value),
      repeat_last_n:Number($('modelEditRepeatLastN').value),
      seed:Number($('modelEditSeed').value),
      batch_size:Number($('modelEditBatch').value),
      ubatch_size:Number($('modelEditUbatch').value),
      parallel:Number($('modelEditParallel').value),
      threads_batch:Number($('modelEditThreadsBatch').value),
      flash_attn:$('modelEditFlashAttn').value,
      load_mode:$('modelEditLoadMode').value
    }:(dmr?{
      name:modelEditState.name,
      provider:$('modelEditDmrProvider').value.trim(),
      protocol:'dmr',
      base_url:$('modelEditDmrUrl').value.trim(),
      model:$('modelEditDmrModel').value.trim(),
      timeout_s:Number($('modelEditDmrTimeout').value),
      retries:Number($('modelEditDmrRetries').value),
      thinking:$('modelEditDmrThinking').value
    }:{
      name:modelEditState.name,
      provider:$('modelEditProvider').value.trim(),
      protocol:$('modelEditProtocol').value,
      base_url:$('modelEditBaseUrl').value.trim(),
      model:$('modelEditModelId').value.trim(),
      api_key:$('modelEditApiKey').value,
      timeout_s:Number($('modelEditTimeout').value),
      retries:Number($('modelEditRetries').value),
      thinking:$('modelEditThinking').value,
      egress:$('modelEditEgress').checked,
      options:extraOptions
    });
    if(local&&!payload.file&&!payload.external){status.textContent=I18N.t('выберите файл модели');return;}
    if(dmr&&(!payload.base_url||!payload.model)){status.textContent=I18N.t('заполните URL DMR и Model ID');return;}
    if(!local&&!dmr&&(!payload.base_url||!payload.model)){status.textContent=I18N.t('заполните Base URL и Model ID');return;}
    status.textContent=I18N.t('сохранение…');
    const button=form.querySelector('button[type=submit]'); if(button)button.disabled=true;
    try{
      await postModel(payload, local?'/api/models/local':'/api/models/profile');
      banner('info',I18N.t('Модель настроена: ')+modelEditState.name+(local?I18N.t(' (применится после перезапуска)'):''));
      closeModelEdit(); load();
    }catch(e){
      status.textContent='error: '+e;
      banner('err',I18N.t('Не удалось настроить модель: ')+e);
    }finally{if(button)button.disabled=false;}
  });
}
bindModelEdit();

if($('modelThinking'))$('modelThinking').addEventListener('change',async ev=>{
  const enabled=ev.target.checked; ev.target.disabled=true;
  try{
    const r=await fetch('/api/models/thinking',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({enabled})});
    const text=await r.text();
    if(!r.ok)throw new Error(text);
    banner('info','Thinking '+(enabled?I18N.t('включён'):I18N.t('выключен'))+I18N.t(' для OpenAI-совместимых профилей. Перезапустите агента, если он уже запущен.'));
    load();
  }catch(e){
    banner('err',I18N.t('Не удалось переключить thinking: ')+e);
    ev.target.checked=!enabled;
  }finally{ev.target.disabled=false;}
});

// ---------- agent forge (create / promote / spawn / remove) ----------
function agentRow(x){
  const row=el('div','settings-row');
  const left=el('span');
  const state=x.running?'running':'terminated';
  left.append(el('span','dot '+state));
  left.append(el('span','',(x.name||x.id||'?')+(x.default?' (default)':'')));
  left.append(el('span','pill',(x.origin||'package')+' · '+(x.exposure||'?')));
  if(x.lifecycle)left.append(el('span','pill',x.lifecycle));
  const actions=el('div','actions');
  if(!x.default){
    const primary=el('button','mini',x.exposure==='user'?I18N.t('сделать основным'):I18N.t('повысить + основным'));
    primary.type='button'; primary.dataset.agentAction='primary'; primary.dataset.id=x.id||'';
    primary.addEventListener('click',async()=>{
      primary.disabled=true;
      try{
        if(x.exposure!=='user'){
          await agentAction('/api/agents/promote',{id:x.id,exposure:'user'});
        }
        await agentAction('/api/agents/use',{id:x.id},I18N.t('Основной агент: ')+(x.name||x.id));
      }catch(e){banner('err',I18N.t('Не удалось подключить агента: ')+e)}
      finally{primary.disabled=false}
    });
    actions.append(primary);
  }
  if(!x.running){
    const run=el('button','mini',I18N.t('запустить'));
    run.type='button'; run.dataset.agentAction='spawn'; run.dataset.id=x.id||'';
    run.addEventListener('click',async()=>{
      run.disabled=true;
      try{await agentAction('/api/agents/spawn',{manifest:x.id},I18N.t('Агент запущен: ')+(x.name||x.id))}
      catch(e){banner('err',I18N.t('Не удалось запустить агента: ')+e)}
      finally{run.disabled=false}
    });
    actions.append(run);
  }
  if(x.origin==='local'&&!x.default){
    const del=el('button','mini',I18N.t('удалить'));
    del.type='button'; del.dataset.agentAction='remove'; del.dataset.id=x.id||'';
    del.addEventListener('click',async()=>{
      if(!confirm(I18N.t('Удалить агента ')+(x.name||x.id)+'?'))return;
      del.disabled=true;
      try{await agentAction('/api/agents/remove',{id:x.id},I18N.t('Агент удалён: ')+(x.name||x.id))}
      catch(e){banner('err',I18N.t('Не удалось удалить агента: ')+e)}
      finally{del.disabled=false}
    });
    actions.append(del);
  }
  row.append(left,actions); return row;
}
async function agentAction(path,payload,label){
  const r=await fetch(path,{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify(payload)});
  const text=await r.text();
  if(!r.ok){
    let message=text; try{const data=JSON.parse(text); message=data.error||text}catch(_){}
    throw new Error(message);
  }
  if(label)banner('info',label);
  load(); loadCatalog(); loadTraces();
  try{return JSON.parse(text)}catch(_){return {ok:true};}
}
const A2UI_TEMPLATES={
  blank:{protocol:'a2ui/1.0',catalog:'harnessos/basic/v1',messages:[
    {version:'1.0',createSurface:{surfaceId:'main',catalogId:'harnessos/basic/v1'}},
    {version:'1.0',updateComponents:{surfaceId:'main',components:[
      {id:'root',component:'Column',children:['title']},
      {id:'title',component:'Text',text:'Agent application',variant:'h2'}
    ]}},
    {version:'1.0',updateDataModel:{surfaceId:'main',data:{}}}
  ],actions:{}},
  form:{protocol:'a2ui/1.0',catalog:'harnessos/basic/v1',messages:[
    {version:'1.0',createSurface:{surfaceId:'main',catalogId:'harnessos/basic/v1'}},
    {version:'1.0',updateComponents:{surfaceId:'main',components:[
      {id:'root',component:'Card',child:'col'},
      {id:'col',component:'Column',children:['title','path','submit']},
      {id:'title',component:'Text',text:'Input',variant:'h2'},
      {id:'path',component:'TextField',label:'Path',value:{'@path':'/path'}},
      {id:'submit',component:'Button',child:'submit_label',action:{event:{name:'run',context:{path:{'@path':'/path'}}}}},
      {id:'submit_label',component:'Text',text:'Run'}
    ]}},
    {version:'1.0',updateDataModel:{surfaceId:'main',data:{path:'/work/in.txt'}}}
  ],actions:{run:{tool:'fs.read',requires_approval:false}}},
  dashboard:{protocol:'a2ui/1.0',catalog:'harnessos/basic/v1',messages:[
    {version:'1.0',createSurface:{surfaceId:'main',catalogId:'harnessos/basic/v1'}},
    {version:'1.0',updateComponents:{surfaceId:'main',components:[
      {id:'root',component:'Column',children:['title','status','progress']},
      {id:'title',component:'Text',text:'Status',variant:'h2'},
      {id:'status',component:'Badge',text:{'@path':'/status'},tone:'accent'},
      {id:'progress',component:'Progress',label:'Done',value:{'@path':'/done'},max:100}
    ]}},
    {version:'1.0',updateDataModel:{surfaceId:'main',data:{status:'ready',done:0}}}
  ],actions:{}}
};
function applyAgentUiTemplate(){
  const mode=$('agentUiMode'); if(!mode)return;
  const editor=$('agentUiJson');
  editor.disabled=mode.value!=='a2ui';
  if(mode.value==='a2ui'&&!editor.value.trim()){
    const tpl=A2UI_TEMPLATES[$('agentUiTemplate').value]||A2UI_TEMPLATES.blank;
    editor.value=JSON.stringify(tpl,null,2);
  }
}
async function validateAgentUi(){
  const status=$('agentUiStatus'), editor=$('agentUiJson');
  if(!status||!editor)return false;
  status.textContent='';
  if($('agentUiMode').value!=='a2ui')return true;
  let ui;
  try{ui=JSON.parse(editor.value)}catch(e){status.textContent=I18N.t('JSON: ')+e.message;return false;}
  const tools=[...$('agentToolList').querySelectorAll('input[type=checkbox]:checked')].map(b=>b.value);
  if(!tools.includes('ui.update'))tools.push('ui.update');
  try{
    const r=await fetch('/api/agents/ui/validate',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({ui,tools})});
    const data=await r.json();
    if(!data.valid){status.textContent=I18N.t('ошибка UI: ')+(data.error||'');return false;}
    status.textContent=I18N.t('интерфейс корректен');
    return true;
  }catch(e){status.textContent=I18N.t('проверка недоступна: ')+e;return false;}
}
function closeAgentCreate(){
  const overlay=$('agentCreateOverlay'); if(!overlay)return;
  overlay.hidden=true; const open=$('agentCreateOpen'); if(open)open.focus();
}
async function openAgentCreate(){
  const overlay=$('agentCreateOverlay'); if(!overlay)return;
  overlay.hidden=false; $('agentCreateStatus').textContent='';
  $('agentName').value=''; $('agentGoal').value=''; $('agentPaths').value='/work';
  $('agentExposure').value='none'; $('agentLifecycle').value='ephemeral';
  const uiMode=$('agentUiMode'); if(uiMode)uiMode.value='none';
  const uiTpl=$('agentUiTemplate'); if(uiTpl)uiTpl.value='blank';
  const uiJson=$('agentUiJson'); if(uiJson){uiJson.value='';uiJson.disabled=true}
  const uiStatus=$('agentUiStatus'); if(uiStatus)uiStatus.textContent='';
  const modelSel=$('agentModel');
  modelSel.replaceChildren();
  modelSel.disabled=false;
  modelSel.removeAttribute('title');
  const list=$('agentToolList'); list.replaceChildren(el('span','muted small','loading…'));
  let profiles=[]; let activeProfile='';
  try{
    const rs=await fetch('/api/status',{cache:'no-store'});
    if(rs.ok){
      const status=await rs.json();
      const models=(status.models&&!status.models.error)?status.models:{};
      profiles=availableModelProfiles('',models);
      activeProfile=models.active||'';
    }
  }catch(_){/* fall back to local below */}
  if(!profiles.length){
    const opt=el('option',null,'local'); opt.value='local';
    modelSel.append(opt); modelSel.value='local';
    modelSel.disabled=true;
    modelSel.title=I18N.t('Профили моделей недоступны — будет использован local');
  }else{
    profiles.forEach(p=>{
      const label=modelDisplayName(p)+(p.model?' · '+p.model:'');
      const opt=el('option',null,label); opt.value=p.value||p.name;
      opt.title=p.data_egress
        ? I18N.t('Запросы уйдут провайдеру ')+(p.provider||'')+I18N.t('; манифест получит egress=allowlist')
        : I18N.t('Локальная модель, egress не нужен');
      modelSel.append(opt);
    });
    modelSel.value=profiles.some(p=>(p.value||p.name)===activeProfile)?activeProfile:(profiles[0].value||profiles[0].name);
    modelSel.disabled=false;
  }
  try{
    const r=await fetch('/api/agents/tools',{cache:'no-store'});
    if(!r.ok)throw new Error('http '+r.status);
    const data=await r.json();
    const denied=['agent.','system.','pkg.','security.','update.','storage.','audit.'];
    const tools=(data.tools||[]).filter(t=>t.enabled&&!denied.some(prefix=>String(t.name||'').startsWith(prefix)));
    list.replaceChildren();
    if(!tools.length)list.append(el('span','muted small',I18N.t('нет доступных инструментов')));
    tools.forEach(t=>{
      const label=el('label','check');
      const box=el('input'); box.type='checkbox'; box.value=t.name;
      box.checked=['fs.read','fs.write','glob','grep'].includes(t.name);
      label.append(box,el('span','',t.name+(t.requires_approval?' ⚠':'')));
      list.append(label);
    });
  }catch(e){list.replaceChildren(el('span','err',I18N.t('инструменты недоступны: ')+e))}
  $('agentCreateClose').focus();
}
function openMcpCatalog(){
  const overlay=$('mcpCatalogOverlay'); if(!overlay)return;
  overlay.hidden=false;
  loadMcpCatalog();
  const close=$('mcpCatalogClose'); if(close)close.focus();
}
function closeMcpCatalog(){
  const overlay=$('mcpCatalogOverlay'); if(!overlay)return;
  overlay.hidden=true;
}
async function loadMcpCatalog(){
  const list=$('mcpCatalogList'); if(!list)return;
  const status=$('mcpCatalogStatus'); if(status)status.textContent='';
  list.replaceChildren(el('span','muted small','loading…'));
  try{
    const r=await fetch('/api/agents/mcp',{cache:'no-store'});
    const text=await r.text(); let data={}; try{data=JSON.parse(text)}catch(_){}
    if(!r.ok)throw new Error(data.error||text);
    const servers=Array.isArray(data.servers)?data.servers:[];
    list.replaceChildren();
    if(!servers.length){list.append(el('span','muted small',I18N.t('MCP не установлены')));return;}
    let toolCount=0;
    for(const server of servers){
      const tools=Array.isArray(server.tools)?server.tools:[];
      toolCount+=tools.length;
      const section=el('div','tool-group');
      section.dataset.mcpServer=server.name;
      const head=el('div','tool-group-head');
      const title=el('span','tool-group-title');
      title.append(el('span','',server.name),el('span','muted small',I18N.t('инструментов: ')+tools.length));
      head.append(title);
      const rows=el('div','mcp-catalog-tools');
      for(const tool of tools){
        const row=el('div','mcp-tool-row');
        row.append(el('span','mcp-tool-name mono',tool.name||''),el('span','muted small',(tool.description||'')+(tool.requires_approval?' ⚠':'')));
        rows.append(row);
      }
      section.append(head,rows);
      list.append(section);
      bindToolGroupCollapse(section,rows,mcpCatalogExpanded,'catalog:'+server.name);
    }
    if(status)status.textContent=I18N.t('серверов: ')+servers.length+' · '+I18N.t('инструментов: ')+toolCount;
  }catch(e){
    list.replaceChildren(el('span','err',I18N.t('MCP недоступны: ')+e));
  }
}
if($('mcpCatalogClose'))$('mcpCatalogClose').addEventListener('click',closeMcpCatalog);
if($('mcpCatalogRefresh'))$('mcpCatalogRefresh').addEventListener('click',loadMcpCatalog);
if($('mcpCatalogOverlay'))$('mcpCatalogOverlay').addEventListener('click',ev=>{if(ev.target===$('mcpCatalogOverlay'))closeMcpCatalog()});
document.addEventListener('keydown',ev=>{if(ev.key==='Escape'&&$('mcpCatalogOverlay')&&!$('mcpCatalogOverlay').hidden)closeMcpCatalog()});
let currentAgentEditId="";
const agentEditPathsRights=new Map();
let agentEditToolsEditable=false;
let agentEditFormEditable=false;
let agentEditToolCatalog=[];
let agentEditMcpCatalog=[];
let agentEditMcpState={global:false,servers:new Map()};
let agentEditPinnedOriginal=null;
let agentEditGlobalPinned=[];
let agentEditPinnedMcpPatterns=[];
let agentEditRolePinned=[];
let agentEditPinnedTouched=false;
const agentEditExpandedGroups=new Set();
const mcpCatalogExpanded=new Set();
const AGENT_TOOL_GROUP_ORDER=['core','files','shell','jobs','web','network','git','memory','skills','team','schedule','goals','todos','session','audit','security','updates','storage','packages','agents','apps','ui','calc'];
function canonicalToolGrant(pattern){
  let p=String(pattern||'').trim();
  if(p.startsWith('mcp.')){
    const rest=p.slice(4);
    if(rest&&rest!=='*'&&!rest.endsWith('.*')&&rest.indexOf('.')<0)return p+'.*';
  }
  return p;
}
function toolGrantMatches(pattern,name){
  const p=canonicalToolGrant(pattern);
  if(p==='*'||p===name)return true;
  if(p.endsWith('.*'))return String(name).startsWith(p.slice(0,-1));
  return false;
}
function compareToolGroups(a,b){
  const ia=AGENT_TOOL_GROUP_ORDER.indexOf(a), ib=AGENT_TOOL_GROUP_ORDER.indexOf(b);
  if(ia!==-1||ib!==-1){
    if(ia===-1)return 1;
    if(ib===-1)return -1;
    return ia-ib;
  }
  return String(a).localeCompare(String(b));
}
function applyToolGroupExpanded(section,button,grid,expanded){
  section.classList.toggle('is-collapsed',!expanded);
  grid.hidden=!expanded;
  button.innerHTML=expanded?CARET_DOWN_SVG:CARET_RIGHT_SVG;
  button.setAttribute('aria-expanded',expanded?'true':'false');
  const label=expanded?I18N.t('Свернуть группу'):I18N.t('Развернуть группу');
  button.title=label;
  button.setAttribute('aria-label',label);
}
function bindToolGroupCollapse(section,grid,expandedSet,key){
  const head=section.querySelector('.tool-group-head'); if(!head)return;
  const button=el('button','tool-group-collapse'); button.type='button';
  head.prepend(button);
  const apply=expanded=>applyToolGroupExpanded(section,button,grid,expanded);
  apply(expandedSet.has(key));
  button.addEventListener('click',()=>{
    const expanded=!expandedSet.has(key);
    if(expanded)expandedSet.add(key);else expandedSet.delete(key);
    apply(expanded);
  });
}
function syncToolGroupHeader(section){
  const boxes=[...section.querySelectorAll('.tool-group-grid input[type=checkbox]')];
  const selectable=boxes.filter(box=>!box.disabled);
  const toggle=section.querySelector('.tool-group-head input[type=checkbox]');
  if(toggle){
    toggle.disabled=selectable.length===0;
    toggle.checked=selectable.length>0&&selectable.every(box=>box.checked);
    toggle.indeterminate=selectable.some(box=>box.checked)&&!toggle.checked;
  }
  const count=section.querySelector('.tool-group-count');
  if(count)count.textContent=boxes.filter(box=>box.checked).length+'/'+boxes.length;
}
function buildGroupedToolList(container,tools,selectedSet,options){
  container.replaceChildren();
  const groups=new Map();
  for(const tool of tools){
    const group=tool.group||'other';
    if(!groups.has(group))groups.set(group,[]);
    groups.get(group).push(tool);
  }
  const groupNames=[...groups.keys()].sort(compareToolGroups);
  const groupEls=new Map();
  if(!groupNames.length){container.append(el('span','muted small',I18N.t('нет доступных инструментов')));return groupEls;}
  for(const group of groupNames){
    const groupTools=groups.get(group).slice().sort((a,b)=>String(a.name).localeCompare(String(b.name)));
    const section=el('div','tool-group'); section.dataset.group=group;
    const head=el('div','tool-group-head');
    const title=el('label','check tool-group-title');
    const toggle=el('input'); toggle.type='checkbox'; toggle.className='tool-group-toggle'; toggle.dataset.toolGroupToggle=group;
    const grid=el('div','tool-group-grid');
    for(const tool of groupTools){
      const label=el('label','check');
      if(tool.description)label.title=tool.description;
      const box=el('input'); box.type='checkbox'; box.value=tool.name; box.dataset.toolGroup=group; box.checked=selectedSet.has(tool.name);
      const roleLocked=!!(options.lockedNames&&options.lockedNames.has(tool.name));
      if(roleLocked)box.checked=true;
      if(!options.editable)box.disabled=true;
      if(options.lockCritical&&tool.critical)box.disabled=true;
      if(roleLocked)box.disabled=true;
      const lockSuffix=(options.lockCritical&&tool.critical)||roleLocked?' 🔒':'';
      const suffix=(tool.requires_approval?' ⚠':'')+lockSuffix;
      label.append(box,el('span','',tool.name+suffix));
      grid.append(label);
    }
    title.append(toggle,el('span','',group),el('span','tool-group-count muted small'));
    head.append(title);
    section.append(head,grid);
    container.append(section);
    groupEls.set(group,section);
    bindToolGroupCollapse(section,grid,agentEditExpandedGroups,(options.collapsePrefix||'tools')+':'+group);
    toggle.addEventListener('change',()=>{
      grid.querySelectorAll('input[type=checkbox]').forEach(box=>{if(!box.disabled)box.checked=toggle.checked});
      syncToolGroupHeader(section);
      if(options.onChange)options.onChange();
    });
    grid.addEventListener('change',ev=>{
      if(!ev.target||ev.target.type!=='checkbox')return;
      syncToolGroupHeader(section);
      if(options.onChange)options.onChange();
    });
    syncToolGroupHeader(section);
  }
  return groupEls;
}
function buildGroupFilter(menu,groupEls){
  if(!menu)return;
  menu.replaceChildren();
  for(const [group,section] of groupEls){
    const label=el('label','check');
    const box=el('input'); box.type='checkbox'; box.checked=true;
    box.addEventListener('change',()=>{section.hidden=!box.checked});
    label.append(box,el('span','',group));
    menu.append(label);
  }
}
function parseMcpGrantState(patterns){
  const state={global:false,servers:new Map()};
  const ensure=server=>{
    if(!state.servers.has(server))state.servers.set(server,{wildcard:false,tools:new Set()});
    return state.servers.get(server);
  };
  for(const raw of patterns||[]){
    let p=canonicalToolGrant(raw);
    if(p==='mcp.*'){state.global=true;continue}
    if(!p.startsWith('mcp.'))continue;
    const rest=p.slice(4);
    if(rest.endsWith('.*')){ensure(rest.slice(0,-2)).wildcard=true;continue}
    const dot=rest.indexOf('.');
    if(dot<0){ensure(rest).wildcard=true;continue}
    const server=rest.slice(0,dot);
    ensure(server).tools.add('mcp.'+rest);
  }
  return state;
}
function collectMcpGrants(){
  if(agentEditMcpState.global)return ['mcp.*'];
  const grants=[];
  for(const [server,entry] of agentEditMcpState.servers){
    if(entry.wildcard){grants.push('mcp.'+server+'.*');continue}
    for(const name of entry.tools){
      if(!grants.includes(name))grants.push(name);
    }
  }
  return grants;
}
function mcpStateSummary(){
  if(agentEditMcpState.global)return {servers:0,tools:0,global:true};
  let servers=0,tools=0;
  for(const entry of agentEditMcpState.servers.values()){
    if(entry.wildcard||entry.tools.size>0)servers++;
    tools+=entry.tools.size;
  }
  return {servers,tools,global:false};
}
function renderAgentEditMcp(){
  const container=$('agentEditMcpList'); if(!container)return;
  const globalBox=$('agentEditMcpGlobal');
  if(globalBox){globalBox.checked=agentEditMcpState.global;globalBox.disabled=!agentEditToolsEditable}
  container.replaceChildren();
  const installed=agentEditMcpCatalog||[];
  const installedNames=new Set(installed.map(server=>server.name));
  const servers=installed.map(server=>({name:server.name,tools:server.tools||[],installed:true}));
  for(const [server,entry] of agentEditMcpState.servers){
    if(installedNames.has(server))continue;
    const tools=[];
    for(const name of entry.tools){
      const prefix='mcp.'+server+'.';
      tools.push({name,tool:name.startsWith(prefix)?name.slice(prefix.length):name,description:'',requires_approval:false,missing:true});
    }
    servers.push({name:server,tools,installed:false});
  }
  if(!servers.length)container.append(el('span','muted small',I18N.t('MCP не установлены')));
  for(const server of servers){
    if(!agentEditMcpState.servers.has(server.name))agentEditMcpState.servers.set(server.name,{wildcard:false,tools:new Set()});
    const entry=agentEditMcpState.servers.get(server.name);
    const section=el('div','tool-group'); section.dataset.mcpServer=server.name;
    const head=el('div','tool-group-head');
    const title=el('label','check tool-group-title');
    const serverBox=el('input'); serverBox.type='checkbox'; serverBox.className='mcp-server-toggle';
    const selectedByServer=agentEditMcpState.global||entry.wildcard;
    serverBox.checked=selectedByServer;
    serverBox.indeterminate=!selectedByServer&&entry.tools.size>0;
    serverBox.disabled=!agentEditToolsEditable||agentEditMcpState.global;
    serverBox.addEventListener('change',()=>{entry.wildcard=serverBox.checked;renderAgentEditMcp()});
    title.append(serverBox,el('span','',server.name),el('span','muted small',(server.installed?'':'('+I18N.t('не установлен')+') ')+I18N.t('инструментов: ')+server.tools.length));
    head.append(title);
    const grid=el('div','tool-group-grid');
    for(const tool of server.tools){
      const fullName=tool.name||('mcp.'+server.name+'.'+tool.tool);
      const label=el('label','check'); if(tool.description)label.title=tool.description;
      if(tool.missing)label.classList.add('tool-missing');
      const box=el('input'); box.type='checkbox'; box.value=fullName;
      box.checked=agentEditMcpState.global||entry.wildcard||entry.tools.has(fullName);
      box.disabled=!agentEditToolsEditable||agentEditMcpState.global||entry.wildcard;
      box.addEventListener('change',()=>{
        if(box.checked)entry.tools.add(fullName);else entry.tools.delete(fullName);
        renderAgentEditMcp();
      });
      label.append(box,el('span','',fullName+(tool.requires_approval?' ⚠':'')));
      grid.append(label);
    }
    section.append(head,grid);
    container.append(section);
    bindToolGroupCollapse(section,grid,agentEditExpandedGroups,'mcp:'+server.name);
  }
  const status=$('agentEditMcpStatus');
  if(status){
    const summary=mcpStateSummary();
    if(summary.global)status.textContent=I18N.t('все MCP (mcp.*)');
    else status.textContent=I18N.t('подключено серверов: ')+summary.servers+' · '+I18N.t('инструментов: ')+summary.tools;
  }
}
function agentEditAllPinnableTools(){
  return agentEditToolCatalog.map(tool=>({
    name:tool.name,group:tool.group||'other',description:tool.description||'',
    requires_approval:!!tool.requires_approval,critical:!!tool.critical
  }));
}
function updatePinnedHint(){
  const hint=$('agentEditPinnedHint'); if(!hint)return;
  const effective=agentEditPinnedOriginal!==null?agentEditPinnedOriginal:agentEditGlobalPinned;
  const prefix=agentEditPinnedOriginal===null?I18N.t('Глобальный pinned: '):I18N.t('Персональный pinned (заменяет глобальный): ');
  const roleText=agentEditRolePinned.length?I18N.t(' · всегда видны для роли: ')+agentEditRolePinned.join(', '):'';
  hint.textContent=prefix+(effective.length?effective.join(', '):I18N.t('(пусто)'))+roleText;
}
function renderAgentEditPinned(){
  const list=$('agentEditPinnedList'); if(!list)return;
  const tools=agentEditAllPinnableTools();
  const effective=agentEditPinnedOriginal!==null?agentEditPinnedOriginal:agentEditGlobalPinned;
  const rolePinned=agentEditRolePinned||[];
  const lockedNames=new Set(tools.filter(tool=>rolePinned.some(pattern=>toolGrantMatches(pattern,tool.name))).map(tool=>tool.name));
  const selected=new Set(tools.filter(tool=>lockedNames.has(tool.name)||effective.some(pattern=>toolGrantMatches(pattern,tool.name))).map(tool=>tool.name));
  const groupEls=buildGroupedToolList(list,tools,selected,{
    editable:agentEditToolsEditable,lockCritical:false,lockedNames,
    collapsePrefix:'pinned',
    onChange:()=>{agentEditPinnedTouched=true;updatePinnedHint()}
  });
  buildGroupFilter($('agentEditPinnedGroupsList'),groupEls);
  updatePinnedHint();
}
function fillAgentEditTools(manifest,data,editable,lockCritical){
  const list=$('agentEditToolList'); if(!list)return;
  agentEditToolsEditable=!!editable;
  const selectedCaps=(manifest.spec.capabilities||[]).filter(c=>c.type==='tool').map(c=>c.name);
  const selectedRegular=new Set(selectedCaps.filter(name=>!String(name).startsWith('mcp.')));
  const mcpGrants=selectedCaps.filter(name=>String(name).startsWith('mcp.'));
  agentEditPinnedOriginal=data&&Object.prototype.hasOwnProperty.call(data,'pinned')&&Array.isArray(data.pinned)?data.pinned:null;
  agentEditGlobalPinned=data&&Array.isArray(data.global_pinned)?data.global_pinned:[];
  agentEditRolePinned=data&&Array.isArray(data.role_pinned)?data.role_pinned.slice():[];
  const effectivePinned=agentEditPinnedOriginal!==null?agentEditPinnedOriginal:agentEditGlobalPinned;
  agentEditPinnedMcpPatterns=effectivePinned.filter(pattern=>String(pattern||'').trim().startsWith('mcp.'));
  agentEditPinnedTouched=false;
  list.replaceChildren(el('span','muted small','loading…'));
  const loadTools=fetch('/api/agents/tools',{cache:'no-store'})
    .then(r=>r.ok?r.json():Promise.reject(new Error('http '+r.status)))
    .catch(e=>({error:String(e),tools:[]}));
  const loadMcp=fetch('/api/agents/mcp',{cache:'no-store'})
    .then(r=>r.ok?r.json():Promise.reject(new Error('http '+r.status)))
    .catch(e=>({error:String(e),servers:[]}));
  Promise.all([loadTools,loadMcp]).then(([toolData,mcpData])=>{
    const tools=(toolData.tools||[]).filter(tool=>tool.name!=='mcp.*');
    agentEditToolCatalog=tools;
    agentEditMcpCatalog=mcpData.servers||[];
    agentEditMcpState=parseMcpGrantState(mcpGrants);
    const groupEls=buildGroupedToolList(list,tools,selectedRegular,{
      editable,lockCritical,onChange:null
    });
    buildGroupFilter($('agentEditToolGroupsList'),groupEls);
    renderAgentEditPinned();
    renderAgentEditMcp();
    if(mcpData.error)$('agentEditMcpStatus').textContent=I18N.t('MCP недоступны: ')+mcpData.error;
    if(toolData.error)list.replaceChildren(el('span','err',I18N.t('инструменты недоступны: ')+toolData.error));
  }).catch(e=>list.replaceChildren(el('span','err',I18N.t('инструменты недоступны: ')+e)));
}
function setAgentEditReadonly(editable,toolsEditable){
  const form=$('agentEditForm'); if(!form)return;
  agentEditFormEditable=!!editable;
  agentEditToolsEditable=!!toolsEditable;
  form.querySelectorAll('input,select,textarea').forEach(node=>{
    if(node.id==='agentEditModel')return; // default model is mutable for every agent
    node.disabled=!editable;
  });
  const canSave=!!(editable||toolsEditable);
  for(const id of ['agentEditToolsAll','agentEditToolsNone','agentEditPinnedAll','agentEditPinnedNone','agentEditPinnedReset','agentEditMcpConnect','agentEditMcpDisconnect']){
    const button=$(id); if(button)button.disabled=!toolsEditable;
  }
  const save=$('agentEditSave'); if(save)save.hidden=!canSave;
  const note=$('agentEditReadonly'); if(note)note.hidden=canSave;
}
function setAgentEditListAll(containerId,checked,onChanged){
  const list=$(containerId); if(!list)return;
  list.querySelectorAll('.tool-group-grid input[type=checkbox]').forEach(box=>{if(!box.disabled)box.checked=checked});
  list.querySelectorAll('.tool-group').forEach(syncToolGroupHeader);
  if(onChanged)onChanged();
}
async function openAgentEdit(id){
  const overlay=$('agentEditOverlay'); if(!overlay)return;
  overlay.hidden=false; currentAgentEditId=id; $('agentEditStatus').textContent='';
  $('agentEditMeta').textContent=I18N.t('загрузка…');
  for(const listId of ['agentEditToolList','agentEditPinnedList','agentEditMcpList']){
    const list=$(listId);
    if(list)list.replaceChildren(el('span','muted small','loading…'));
  }
  try{
    const r=await fetch('/api/agents/settings?id='+encodeURIComponent(id),{cache:'no-store'});
    const text=await r.text(); let data={}; try{data=JSON.parse(text)}catch(_){}
    if(!r.ok)throw new Error(data.error||text);
    const manifest=data.manifest||{};
    const spec=manifest.spec||{};
    const editable=!!data.editable;
    const toolsEditable=!!data.tools_editable;
    setAgentEditReadonly(editable,toolsEditable);
    const meta=(manifest.metadata||{});
    $('agentEditTitle').textContent=I18N.t('Настроить агента')+' · '+id;
    $('agentEditMeta').textContent=[id,meta.name,meta.vendor,meta.origin,spec.trust,data.running?I18N.t('запущен'):I18N.t('остановлен')].filter(Boolean).join(' · ');
    const modelSel=$('agentEditModel'); modelSel.replaceChildren();
    const profiles=editable?availableModelProfiles('',statusModels()):availableModelProfiles(id);
    const current=data.default_model||(spec.model&&spec.model.profile)||'local';
    if(!profiles.some(p=>p.name===current))profiles.push({name:current,data_egress:false});
    profiles.forEach(p=>{
      const opt=el('option',null,modelDisplayName(p)); opt.value=p.value||p.name; modelSel.append(opt);
    });
    modelSel.value=current;
    modelSel.onchange=()=>{
      if(!modelSel.value)return;
      if(editable&&!modelSel.value.startsWith('local-file:'))return;
      applyAgentModel(id,modelSel.value);
    };
    $('agentEditMaxTokens').value=String((spec.model&&spec.model.max_tokens)||8192);
    $('agentEditExposure').value=spec.exposure||'none';
    $('agentEditLifecycle').value=spec.lifecycle||'ephemeral';
    $('agentEditThinking').value=spec.thinking===true?'enabled':(spec.thinking===false?'disabled':'default');
    $('agentEditGoal').value=spec.goal||'';
    const accessSelect=$('agentEditAccess'); if(accessSelect)accessSelect.value=spec.access||'';
    const windowSpec=spec.window||{};
    if($('agentEditChat'))$('agentEditChat').checked=!!windowSpec.chat;
    if($('agentEditSidebar'))$('agentEditSidebar').checked=!!windowSpec.sidebar;
    agentEditPathsRights.clear();
    const paths=(spec.capabilities||[]).filter(c=>c.type==='path');
    paths.forEach(p=>agentEditPathsRights.set(p.path,p));
    $('agentEditPaths').value=paths.map(p=>p.path).join(', ');
    $('agentEditCpu').value=String((spec.resources&&spec.resources.cpu_ms)||120000);
    $('agentEditMem').value=String((spec.resources&&spec.resources.mem_mb)||512);
    $('agentEditPids').value=String((spec.resources&&spec.resources.pids)||64);
    $('agentEditTokensIn').value=String((spec.resources&&spec.resources.tokens_in)||200000);
    $('agentEditTokensOut').value=String((spec.resources&&spec.resources.tokens_out)||20000);
    $('agentEditWall').value=String((spec.resources&&spec.resources.wall_ms)||600000);
    $('agentEditToolCalls').value=String((spec.resources&&spec.resources.tool_calls)||50);
    fillAgentEditTools(manifest,data,editable||toolsEditable,!editable&&toolsEditable);
  }catch(e){
    $('agentEditMeta').textContent=I18N.t('Не удалось загрузить настройки: ')+e;
  }
  $('agentEditClose').focus();
}
function closeAgentEdit(){
  const overlay=$('agentEditOverlay'); if(!overlay)return;
  overlay.hidden=true; const open=$('agentEditOpen'); if(open)open.focus();
}
function setAgentEditAllTools(checked){
  setAgentEditListAll('agentEditToolList',checked);
}
if($('agentEditToolsAll'))$('agentEditToolsAll').addEventListener('click',()=>setAgentEditAllTools(true));
if($('agentEditToolsNone'))$('agentEditToolsNone').addEventListener('click',()=>setAgentEditAllTools(false));
if($('agentEditPinnedAll'))$('agentEditPinnedAll').addEventListener('click',()=>setAgentEditListAll('agentEditPinnedList',true,()=>{agentEditPinnedTouched=true;updatePinnedHint()}));
if($('agentEditPinnedNone'))$('agentEditPinnedNone').addEventListener('click',()=>setAgentEditListAll('agentEditPinnedList',false,()=>{agentEditPinnedTouched=true;updatePinnedHint()}));
if($('agentEditPinnedReset'))$('agentEditPinnedReset').addEventListener('click',()=>{agentEditPinnedOriginal=null;agentEditPinnedTouched=false;renderAgentEditPinned()});
if($('agentEditMcpGlobal'))$('agentEditMcpGlobal').addEventListener('change',ev=>{agentEditMcpState.global=!!ev.target.checked;renderAgentEditMcp()});
if($('agentEditMcpConnect'))$('agentEditMcpConnect').addEventListener('click',()=>{
  if(!agentEditToolsEditable)return;
  agentEditMcpState.global=false;
  for(const server of agentEditMcpCatalog||[]){
    if(!agentEditMcpState.servers.has(server.name))agentEditMcpState.servers.set(server.name,{wildcard:false,tools:new Set()});
    agentEditMcpState.servers.get(server.name).wildcard=true;
  }
  renderAgentEditMcp();
});
if($('agentEditMcpDisconnect'))$('agentEditMcpDisconnect').addEventListener('click',()=>{agentEditMcpState={global:false,servers:new Map()};renderAgentEditMcp()});
if($('agentEditClose'))$('agentEditClose').addEventListener('click',closeAgentEdit);
if($('agentEditOverlay'))$('agentEditOverlay').addEventListener('click',ev=>{if(ev.target===$('agentEditOverlay'))closeAgentEdit()});
document.addEventListener('keydown',ev=>{if(ev.key==='Escape'&&$('agentEditOverlay')&&!$('agentEditOverlay').hidden)closeAgentEdit()});
// ---------- visual application builder (app-manager) ----------
const APP_BUILDER_CATALOG='harnessos/basic/v1';
const APP_BUILDER_PALETTE=[
  ['heading','Заголовок'],
  ['text','Текст'],
  ['metric','Показатель'],
  ['table','Таблица'],
  ['list','Список'],
  ['form','Форма'],
  ['button','Кнопка'],
  ['progress','Прогресс'],
  ['image','Изображение'],
  ['divider','Разделитель']
];
const APP_BUILDER_TOOLS=['http.fetch','fs.read','fs.write','fs.edit','ui.update','bash','calc'];
let appBuilderState=null;
let appBuilderEntry=null;

function builderClone(value){return JSON.parse(JSON.stringify(value));}
function builderNewBlock(type){
  switch(type){
    case 'heading': return {type,text:'Заголовок'};
    case 'text': return {type,text:'Текст'};
    case 'metric': return {type,label:'Показатель',value:'—'};
    case 'table': return {type,caption:'',columns:['Колонка 1','Колонка 2'],rows:[['—','—']]};
    case 'list': return {type,items:['Пункт 1','Пункт 2']};
    case 'form': return {type,label:'Поле',placeholder:'',action:'submit',tool:'http.fetch',requires_approval:false,buttonLabel:'Отправить'};
    case 'button': return {type,label:'Кнопка',action:'run',tool:'http.fetch',requires_approval:false};
    case 'progress': return {type,label:'Прогресс',value:50,max:100};
    case 'image': return {type,src:'',alt:''};
    default: return {type:'divider'};
  }
}
function builderNextBlockId(bp){
  let index=1;
  while((bp.blocks||[]).concat(bp.sidebar||[],bp.widget||[]).some(block=>block.id==='block'+index))index++;
  return 'block'+index;
}
function builderDefaultBlueprint(){
  return {version:1,window:{chat:false,sidebar:false},blocks:[
    {id:'block1',type:'heading',text:'Новое приложение'},
    {id:'block2',type:'text',text:'Опишите содержимое приложения.'}
  ],sidebar:[],widget:[]};
}
function appBuilderFillModels(selected){
  const select=$('appBuilderModel'); if(!select)return;
  const profiles=availableModelProfiles('a-app-manager');
  const current=selected||select.value||'';
  select.replaceChildren();
  if(!profiles.length){
    const option=el('option',null,'local'); option.value='local'; select.append(option);
    select.value='local'; return;
  }
  profiles.forEach(p=>{
    const option=el('option',null,modelDisplayName(p)); option.value=p.value||p.name; select.append(option);
  });
  if(current&&!profiles.some(p=>(p.value||p.name)===current)){
    const option=el('option',null,current); option.value=current; select.append(option);
  }
  const fallback=current||agentDefaultModel('a-app-manager')||statusModels().active||'local';
  select.value=profiles.some(p=>(p.value||p.name)===fallback)?fallback:(profiles[0].value||profiles[0].name);
}
function builderNormalizeBlueprint(value){
  const bp=(value&&typeof value==='object'&&!Array.isArray(value))?builderClone(value):builderDefaultBlueprint();
  bp.version=1;
  bp.window=Object.assign({chat:false,sidebar:false},(bp.window&&typeof bp.window==='object')?bp.window:{});
  bp.blocks=Array.isArray(bp.blocks)?bp.blocks:[];
  bp.sidebar=Array.isArray(bp.sidebar)?bp.sidebar:[];
  bp.widget=Array.isArray(bp.widget)?bp.widget:[];
  return bp;
}
function builderSyncActions(bp){
  const actions={};
  for(const block of (bp.blocks||[]).concat(bp.sidebar||[],bp.widget||[])){
    if((block.type==='button'||block.type==='form')&&block.action){
      actions[block.action]={tool:block.tool||'http.fetch',requires_approval:!!block.requires_approval};
    }
  }
  bp.actions=actions;
  return bp;
}
function builderCompile(bp,region){
  const sidebar=region==='sidebar';
  const widget=region==='widget';
  const comps=[];
  const rootChildren=[];
  const surfaceId=widget?'builder_widget':(sidebar?'builder_sidebar':'builder');
  const rootId=widget?'builder_widget_root':(sidebar?'builder_sidebar_root':'builder_root');
  const add=(component)=>comps.push(component);
  const text=(id,value,variant)=>{const c={id,component:'Text',text:String(value??'')}; if(variant)c.variant=variant; add(c);};
  const action=(block)=>block.action?{event:{name:String(block.action),context:{}}}:null;
  for(const block of (widget?(bp.widget||[]):(sidebar?(bp.sidebar||[]):(bp.blocks||[])))){
    const raw=String(block.id||'block');
    const base=(widget?'wg_':(sidebar?'sb_':'blk_'))+raw.replace(/[^A-Za-z0-9_-]/g,'_');
    const children=base+'_children';
    switch(block.type){
      case 'heading':
        text(base,block.text||'', 'h2'); rootChildren.push(base); break;
      case 'text':
        text(base,block.text||''); rootChildren.push(base); break;
      case 'metric': {
        const label=base+'_label',value=base+'_value',col=base+'_col';
        add({id:base,component:'Card',child:col});
        add({id:col,component:'Column',children:[label,value]});
        text(label,block.label||'', 'muted'); text(value,block.value||'', 'h2');
        rootChildren.push(base); break;
      }
      case 'table':
        add({id:base,component:'Table',columns:block.columns||[],rows:block.rows||[],caption:block.caption||undefined});
        rootChildren.push(base); break;
      case 'list': {
        const items=Array.isArray(block.items)?block.items:[];
        const itemIds=[];
        for(let i=0;i<items.length;i++){const id=base+'_item'+i; text(id,items[i]); itemIds.push(id);}
        add({id:base,component:'List',children:itemIds});
        rootChildren.push(base); break;
      }
      case 'form': {
        const field=base+'_field',btn=base+'_button',btnText=base+'_button_text';
        const button={id:btn,component:'Button',child:btnText,variant:'primary'};
        if(action(block))button.action=action(block);
        add({id:base,component:'Column',children:[field,btn]});
        add({id:field,component:'TextField',label:block.label||'Поле',placeholder:block.placeholder||''});
        add(button);
        add({id:btnText,component:'Text',text:block.buttonLabel||'Отправить'});
        rootChildren.push(base); break;
      }
      case 'button': {
        const btnText=base+'_label';
        const button={id:base,component:'Button',child:btnText};
        if(action(block))button.action=action(block);
        add(button);
        add({id:btnText,component:'Text',text:block.label||'Кнопка'});
        rootChildren.push(base); break;
      }
      case 'progress':
        add({id:base,component:'Progress',label:block.label||'',value:Number(block.value)||0,max:Number(block.max)||100});
        rootChildren.push(base); break;
      case 'image':
        add({id:base,component:'Image',src:block.src||'',alt:block.alt||''});
        rootChildren.push(base); break;
      case 'divider':
        add({id:base,component:'Divider'});
        rootChildren.push(base); break;
    }
  }
  add({id:rootId,component:'Column',children:rootChildren});
  return [
    {version:'1.0',createSurface:{surfaceId,catalogId:APP_BUILDER_CATALOG}},
    {version:'1.0',updateComponents:{surfaceId,components:comps}}
  ];
}
function builderSetStatus(message,isError){
  const status=$('appBuilderStatus'); if(!status)return;
  status.textContent=message||'';
  status.classList.toggle('err',!!isError);
}
function builderBlockLabel(type){
  const found=APP_BUILDER_PALETTE.find(item=>item[0]===type);
  return found?I18N.t(found[1]):type;
}
function builderBlockSnippet(block){
  switch(block.type){
    case 'heading': case 'text': return String(block.text||'').slice(0,60);
    case 'metric': return (block.label||'')+' · '+(block.value||'');
    case 'table': return (block.columns||[]).join(', ');
    case 'list': return (block.items||[]).join(', ');
    case 'form': return (block.label||'')+' → '+(block.action||'');
    case 'button': return (block.label||'')+' → '+(block.action||'');
    case 'progress': return (block.label||'')+' '+(block.value||0)+'/'+(block.max||100);
    case 'image': return block.src||'';
    default: return '';
  }
}
function builderCurrentBlocks(){
  if(!appBuilderState)return [];
  if(appBuilderState.region==='sidebar')return appBuilderState.blueprint.sidebar||[];
  if(appBuilderState.region==='widget')return appBuilderState.blueprint.widget||[];
  return appBuilderState.blueprint.blocks||[];
}
function builderSelectedBlock(){
  if(!appBuilderState) return null;
  return builderCurrentBlocks().find(block=>block.id===appBuilderState.selectedId)||null;
}
function builderField(label,value,onInput,multiline){
  const wrap=el('label');
  wrap.append(el('span',null,I18N.t(label)));
  const input=multiline?el('textarea'):el('input');
  if(multiline)input.rows=3;
  input.value=value==null?'':String(value);
  input.addEventListener('input',()=>onInput(input.value));
  wrap.append(input); return wrap;
}
function builderChoice(label,value,options,onChange){
  const wrap=el('label');
  wrap.append(el('span',null,I18N.t(label)));
  const select=el('select');
  for(const option of options){
    const item=el('option',null,option); item.value=option; select.append(item);
  }
  if(value&&!options.includes(value)){const item=el('option',null,value);item.value=value;select.append(item);}
  select.value=value||options[0];
  select.addEventListener('change',()=>onChange(select.value));
  wrap.append(select); return wrap;
}
function builderCheck(label,value,onChange){
  const wrap=el('label','check');
  const box=el('input'); box.type='checkbox'; box.checked=!!value;
  box.addEventListener('change',()=>onChange(box.checked));
  wrap.append(box,el('span',null,I18N.t(label)));
  return wrap;
}
function builderAfterEdit(){
  builderSyncActions(appBuilderState.blueprint);
  builderRenderBlockList();
  builderRenderPreview();
  builderRenderSummary();
}
function builderRenderPalette(){
  const box=$('appBuilderPalette'); if(!box)return;
  box.replaceChildren();
  for(const [type,label] of APP_BUILDER_PALETTE){
    const btn=el('button','mini',I18N.t(label)); btn.type='button';
    btn.addEventListener('click',()=>{
      const bp=appBuilderState.blueprint;
      const block=Object.assign({id:builderNextBlockId(bp)},builderNewBlock(type));
      if(appBuilderState.region==='sidebar'){if(!Array.isArray(bp.sidebar))bp.sidebar=[];bp.sidebar.push(block);}
      else if(appBuilderState.region==='widget'){if(!Array.isArray(bp.widget))bp.widget=[];bp.widget.push(block);}
      else bp.blocks.push(block);
      appBuilderState.selectedId=block.id;
      builderRenderAll();
    });
    box.append(btn);
  }
}
function builderRenderBlockList(){
  const box=$('appBuilderBlocks'); if(!box||!appBuilderState)return;
  box.replaceChildren();
  const blocks=builderCurrentBlocks();
  if(!blocks.length){box.append(el('div','muted small',I18N.t('Блоков пока нет — добавьте из палитры')));return;}
  blocks.forEach((block,index)=>{
    const row=el('div','builder-block'+(block.id===appBuilderState.selectedId?' is-selected':''));
    const main=el('button','builder-block-main'); main.type='button';
    main.append(el('span','builder-block-type',builderBlockLabel(block.type)),
      el('span','builder-block-snippet',builderBlockSnippet(block)));
    main.addEventListener('click',()=>{appBuilderState.selectedId=block.id;builderRenderAll();});
    const acts=el('div','builder-block-actions');
    const mk=(label,title,fn,disabled)=>{const b=el('button','mini',label);b.type='button';b.title=title;b.disabled=!!disabled;b.addEventListener('click',ev=>{ev.stopPropagation();fn();});acts.append(b);};
    mk('↑',I18N.t('выше'),()=>{if(index>0){const list=blocks;[list[index-1],list[index]]=[list[index],list[index-1]];builderAfterEdit();builderRenderInspector();}},index===0);
    mk('↓',I18N.t('ниже'),()=>{if(index<blocks.length-1){const list=blocks;[list[index+1],list[index]]=[list[index],list[index+1]];builderAfterEdit();builderRenderInspector();}},index===blocks.length-1);
    mk('✕',I18N.t('удалить'),()=>{blocks.splice(index,1);if(appBuilderState.selectedId===block.id)appBuilderState.selectedId=blocks[0]?.id||null;builderRenderAll();});
    row.append(main,acts); box.append(row);
  });
}
function builderUpdateField(block,key,value){block[key]=value;builderAfterEdit();}
function builderRenderInspector(){
  const box=$('appBuilderInspector'); if(!box||!appBuilderState)return;
  box.replaceChildren();
  const block=builderSelectedBlock();
  if(!block){box.append(el('div','muted small',I18N.t('Выберите блок для настройки')));return;}
  const add=(field)=>box.append(field);
  if(block.type==='heading'||block.type==='text'){
    add(builderField('Текст',block.text||'',v=>builderUpdateField(block,'text',v),true));
  }else if(block.type==='metric'){
    add(builderField('Подпись',block.label||'',v=>builderUpdateField(block,'label',v)));
    add(builderField('Значение',block.value||'',v=>builderUpdateField(block,'value',v)));
  }else if(block.type==='table'){
    add(builderField('Заголовок',block.caption||'',v=>builderUpdateField(block,'caption',v)));
    add(builderField('Колонки (через запятую)',(block.columns||[]).join(', '),v=>builderUpdateField(block,'columns',v.split(',').map(s=>s.trim()).filter(Boolean))));
    add(builderField('Строки (по одной в строке, ячейки через запятую)',(block.rows||[]).map(row=>row.join(', ')).join('\n'),v=>builderUpdateField(block,'rows',v.split('\n').filter(line=>line.trim()).map(line=>line.split(',').map(cell=>cell.trim()))),true));
  }else if(block.type==='list'){
    add(builderField('Пункты (по одному в строке)',(block.items||[]).join('\n'),v=>builderUpdateField(block,'items',v.split('\n').filter(line=>line.trim())),true));
  }else if(block.type==='form'||block.type==='button'){
    if(block.type==='form'){
      add(builderField('Подпись поля',block.label||'',v=>builderUpdateField(block,'label',v)));
      add(builderField('Placeholder поля',block.placeholder||'',v=>builderUpdateField(block,'placeholder',v)));
      add(builderField('Текст кнопки',block.buttonLabel||'',v=>builderUpdateField(block,'buttonLabel',v)));
    }else{
      add(builderField('Текст кнопки',block.label||'',v=>builderUpdateField(block,'label',v)));
    }
    add(builderField('Действие (action)',block.action||'',v=>builderUpdateField(block,'action',v)));
    add(builderChoice('Инструмент',block.tool||'http.fetch',APP_BUILDER_TOOLS,v=>builderUpdateField(block,'tool',v)));
    add(builderCheck('Требует подтверждения',block.requires_approval,v=>builderUpdateField(block,'requires_approval',v)));
  }else if(block.type==='progress'){
    add(builderField('Подпись',block.label||'',v=>builderUpdateField(block,'label',v)));
    add(builderField('Значение',block.value??0,v=>builderUpdateField(block,'value',Number(v)||0)));
    add(builderField('Максимум',block.max??100,v=>builderUpdateField(block,'max',Number(v)||100)));
  }else if(block.type==='image'){
    add(builderField('URL (https:// или data:image/)',block.src||'',v=>builderUpdateField(block,'src',v)));
    add(builderField('Альтернативный текст',block.alt||'',v=>builderUpdateField(block,'alt',v)));
  }else if(block.type==='divider'){
    box.append(el('div','muted small',I18N.t('Разделитель не имеет свойств'))); 
  }
}
let appBuilderA2uiPromise=null;
function builderEnsureA2UI(){
  if(window.A2UI)return Promise.resolve(window.A2UI);
  if(appBuilderA2uiPromise)return appBuilderA2uiPromise;
  appBuilderA2uiPromise=new Promise((resolve,reject)=>{
    const script=document.createElement('script');
    script.src='/a2ui.js';
    script.onload=()=>window.A2UI?resolve(window.A2UI):reject(new Error('A2UI not loaded'));
    script.onerror=()=>reject(new Error('a2ui.js load failed'));
    document.head.append(script);
  }).catch(error=>{appBuilderA2uiPromise=null;throw error;});
  return appBuilderA2uiPromise;
}
function builderRenderPreview(){
  const box=$('appBuilderPreview'); if(!box||!appBuilderState)return;
  if(!window.A2UI){
    box.replaceChildren(el('div','muted small',I18N.t('Загрузка превью…')));
    builderEnsureA2UI().then(()=>{if(appBuilderState)builderRenderPreview();})
      .catch(error=>{box.replaceChildren(el('div','a2ui-missing','preview: '+error.message));});
    return;
  }
  const bp=appBuilderState.blueprint;
  const title=$('appBuilderPreviewTitle'); if(title)title.textContent=($('appBuilderName')?.value||'').trim()||I18N.t('Приложение');
  const sidebarPane=$('appBuilderPreviewSidebar');
  const chatPane=$('appBuilderPreviewChat');
  if(sidebarPane)sidebarPane.hidden=!bp.window.sidebar;
  if(chatPane)chatPane.hidden=!bp.window.chat;
  const widgetPane=$('appBuilderPreviewWidget');
  const widgetBody=$('appBuilderPreviewWidgetBody');
  if(widgetPane)widgetPane.hidden=!(bp.widget||[]).length;
  if(widgetBody){
    if(!(bp.widget||[]).length)widgetBody.replaceChildren(el('div','muted small',I18N.t('Пустой виджет')));
    else{
      try{A2UI.mount(widgetBody,{messages:builderCompile(bp,'widget'),agentId:'app-builder-preview-widget',onAction:()=>{}});}
      catch(error){widgetBody.replaceChildren(el('div','a2ui-missing','preview: '+error.message));}
    }
  }
  const sidebarBody=$('appBuilderPreviewSidebarBody');
  if(sidebarBody){
    if(!(bp.sidebar||[]).length){sidebarBody.replaceChildren(el('div','muted small',I18N.t('Пустая боковая панель')));}
    else{
      try{A2UI.mount(sidebarBody,{messages:builderCompile(bp,'sidebar'),agentId:'app-builder-preview-sidebar',onAction:()=>{}});}
      catch(error){sidebarBody.replaceChildren(el('div','a2ui-missing','preview: '+error.message));}
    }
  }
  try{
    A2UI.mount(box,{messages:builderCompile(bp,'app'),agentId:'app-builder-preview',onAction:()=>{}});
  }catch(error){
    box.replaceChildren(el('div','a2ui-missing','preview: '+error.message));
  }
}

function builderRenderSummary(){
  const box=$('appBuilderSummary'); if(!box||!appBuilderState)return;
  const bp=appBuilderState.blueprint;
  const flags=[]; flags.push('titlebar: on'); flags.push('appSlot: on');
  flags.push('chat: '+(bp.window.chat?'on':'off')); flags.push('sidebar: '+(bp.window.sidebar?'on':'off'));
  const tools=[...new Set(Object.values(bp.actions||{}).map(action=>action.tool).filter(Boolean))];
  box.textContent=I18N.t('Окно')+': '+flags.join(' · ')+'\n'+I18N.t('Инструменты')+': '+(tools.length?tools.join(', '):I18N.t('не требуются'));
}
function builderRenderAll(){
  if(!appBuilderState)return;
  builderSyncActions(appBuilderState.blueprint);
  for(const [id,region] of [['appBuilderTargetApp','app'],['appBuilderTargetSidebar','sidebar'],['appBuilderTargetWidget','widget']]){
    const button=$(id); if(button)button.classList.toggle('is-active',appBuilderState.region===region);
  }
  builderRenderPalette(); builderRenderBlockList(); builderRenderInspector(); builderRenderPreview(); builderRenderSummary();
}
function appBuilderReset(){
  appBuilderState={blueprint:builderDefaultBlueprint(),selectedId:'block1',existingId:'',loading:false,region:'app'};
  const name=$('appBuilderName'); if(name)name.value='';
  const goal=$('appBuilderGoal'); if(goal)goal.value='';
  const description=$('appBuilderDescription'); if(description)description.value='';
  const access=$('appBuilderAccess'); if(access)access.value='workspace';
  appBuilderFillModels(agentDefaultModel('a-app-manager')||statusModels().active||'local');
  const chat=$('appBuilderChat'); if(chat)chat.checked=false;
  const sidebar=$('appBuilderSidebar'); if(sidebar)sidebar.checked=false;
  const create=$('appBuilderCreate'); if(create)create.textContent=I18N.t('Создать через app-manager');
  builderSetStatus('');
  builderRenderAll();
}
function appBuilderFillApps(selected){
  const select=$('appBuilderApp'); if(!select)return;
  select.replaceChildren();
  const fresh=el('option',null,I18N.t('Новое приложение')); fresh.value=''; select.append(fresh);
  for(const agent of lastDesktopIcons||[]){
    if(!agent||!agent.id||agent.id==='a-app-manager')continue;
    const option=el('option',null,(agent.name||agent.id)+' · '+agent.id); option.value=agent.id; select.append(option);
  }
  select.value=selected||'';
}
async function appBuilderLoadExisting(id){
  if(!appBuilderState)return;
  appBuilderState.existingId=id;
  const create=$('appBuilderCreate'); if(create)create.textContent=I18N.t('Обновить через app-manager');
  if(!id){appBuilderReset();return;}
  appBuilderState.loading=true; builderSetStatus(I18N.t('загрузка…'));
  try{
    const response=await fetch('/api/agents/settings?id='+encodeURIComponent(id),{cache:'no-store'});
    if(!appBuilderState)return;
    const data=await response.json();
    if(!appBuilderState)return;
    if(!response.ok)throw new Error(data.error||('http '+response.status));
    const manifest=data.manifest||{}; const spec=manifest.spec||{};
    const name=$('appBuilderName'); if(name)name.value=(manifest.metadata&&manifest.metadata.name)||'';
    const goal=$('appBuilderGoal'); if(goal)goal.value=spec.goal||'';
    const ui=spec.ui||{};
    const description=$('appBuilderDescription');
    if(description)description.value='';
    const access=$('appBuilderAccess'); if(access)access.value=spec.access||'workspace';
    appBuilderFillModels((spec.model&&spec.model.profile)||agentDefaultModel('a-app-manager')||'local');
    const windowSpec=spec.window||{};
    const chat=$('appBuilderChat'); if(chat)chat.checked=!!windowSpec.chat;
    const sidebarEl=$('appBuilderSidebar'); if(sidebarEl)sidebarEl.checked=!!windowSpec.sidebar;
    if(ui.protocol==='a2ui/1.0'&&ui.blueprint){
      appBuilderState.blueprint=builderNormalizeBlueprint(ui.blueprint);
      const bp=appBuilderState.blueprint;
      bp.window=Object.assign({chat:!!windowSpec.chat,sidebar:!!windowSpec.sidebar},bp.window||{});
    }else{
      appBuilderState.blueprint=Object.assign(builderDefaultBlueprint(),{blocks:[],sidebar:[]});
      builderSetStatus(I18N.t('У приложения нет blueprint — можно изменить окно и описание, UI-блоки появятся после обновления через app-manager'),true);
    }
    appBuilderState.region='app';
    appBuilderState.selectedId=builderCurrentBlocks()[0]?.id||null;
    builderRenderAll();
    if(!appBuilderState.blueprint.blocks.length)builderSetStatus(I18N.t('У приложения нет blueprint — можно изменить окно и описание, UI-блоки появятся после обновления через app-manager'),true);
  }catch(error){
    builderSetStatus(I18N.t('Не удалось загрузить приложение: ')+error,true);
  }finally{appBuilderState.loading=false;}
}
function openAppBuilder(entry,existingId){
  const overlay=$('appBuilderOverlay'); if(!overlay)return;
  appBuilderEntry=entry||desktopWindows.get('a-app-manager')||null;
  overlay.hidden=false;
  appBuilderFillApps('');
  appBuilderReset();
  if(existingId){const select=$('appBuilderApp'); if(select)select.value=existingId; appBuilderLoadExisting(existingId);}
  $('appBuilderClose')?.focus();
}
function closeAppBuilder(){
  const overlay=$('appBuilderOverlay'); if(!overlay)return;
  overlay.hidden=true; appBuilderState=null; appBuilderEntry=null;
}
function appBuilderBuildPrompt(){
  const bp=builderClone(appBuilderState.blueprint);
  bp.window={chat:!!$('appBuilderChat')?.checked,sidebar:!!$('appBuilderSidebar')?.checked};
  builderSyncActions(bp);
  const name=($('appBuilderName')?.value||'').trim();
  const goal=($('appBuilderGoal')?.value||'').trim();
  const description=($('appBuilderDescription')?.value||'').trim();
  const access=($('appBuilderAccess')?.value||'workspace');
  const modelProfile=($('appBuilderModel')?.value||'').trim();
  const existing=appBuilderState.existingId;
  const messages=builderCompile(bp,'app');
  const payload={
    app: existing?{id:existing,name,goal,access,operation:'update'}:{name,goal,access,operation:'create'},
    ...(modelProfile?{model:{profile:modelProfile}}:{}),
    app_manager_context:description,
    window:{chat:!!$('appBuilderChat')?.checked,sidebar:!!$('appBuilderSidebar')?.checked},
    ui:{protocol:'a2ui/1.0',catalog:APP_BUILDER_CATALOG,messages,
        sidebar_messages:(bp.sidebar||[]).length?builderCompile(bp,'sidebar'):[],
        widget_messages:(bp.widget||[]).length?builderCompile(bp,'widget'):[],
        actions:bp.actions||{},blueprint:bp}
  };
  const intro=existing
    ?'Обнови приложение '+existing+' по визуальному blueprint ниже. Сохрани его id и подписанный манифест; при необходимости обнови spec.model, spec.window и spec.ui, выполни app.verify и покажи изменение оператору.'
    :'Создай новое приложение HarnessOS по визуальному blueprint ниже. Собери манифест с указанными spec.model, spec.window, spec.access и spec.ui (blueprint + messages), затем создай приложение через agent.define и проверь результат через app.verify. Не используй app.install для создания нового приложения: он предназначен только для установки уже готового bundle/OCI-пакета и требует подтверждения оператора.';
  const context = description
    ? '\n\nДополнительный контекст для app-manager (не для модели приложения):\n'+description+'\n'
    : '';
  return intro+'\n\nВизуальный черновик (A2UI 1.0, catalog '+APP_BUILDER_CATALOG+'):\n```json\n'+JSON.stringify(payload,null,2)+'\n```'+context+'\n'
    +'Используй blocks/blueprint как источник истины для UI, messages — как готовую A2UI-поверхность, sidebar_messages — для боковой панели, widget_messages — для правого дока «Виджеты». Дополнительный контекст для app-manager передан в app_manager_context — учитывай его только при создании/редактировании приложения; не записывай его в манифест, spec.ui, blueprint или промпт модели самого приложения. Требуемые инструменты: '+((Object.values(bp.actions||{}).map(action=>action.tool).filter(Boolean).join(', '))||'нет')+'. '
    +'Не меняй критические права и не подменяй app-manager; опасные шаги требуют approval.';
}
async function appBuilderCreate(){
  if(!appBuilderState||appBuilderState.loading)return;
  const name=($('appBuilderName')?.value||'').trim();
  const goal=($('appBuilderGoal')?.value||'').trim();
  if(!appBuilderState.blueprint.blocks.length){builderSetStatus(I18N.t('Добавьте хотя бы один блок'),true);return;}
  if(!appBuilderState.existingId){
    if(!/^[a-z][a-z0-9-]{1,30}$/.test(name)){builderSetStatus(I18N.t('Имя приложения должно быть lowercase латиницей: notes-board'),true);return;}
  }
  if(goal.length<8){builderSetStatus(I18N.t('Опишите цель приложения (минимум 8 символов)'),true);return;}
  const entry=appBuilderEntry||desktopWindows.get('a-app-manager');
  if(!entry||!entry.chatInput){builderSetStatus(I18N.t('Окно app-manager не найдено'),true);return;}
  if(entry.chat.busy){builderSetStatus(I18N.t('app-manager занят — дождитесь завершения текущего хода'),true);return;}
  const prompt=appBuilderBuildPrompt();
  closeAppBuilder();
  entry.chatInput.value=prompt;
  entry.chatInput.dispatchEvent(new Event('input'));
  sendWindowMessage(entry);
}
if($('appBuilderClose'))$('appBuilderClose').addEventListener('click',closeAppBuilder);
if($('appBuilderCancel'))$('appBuilderCancel').addEventListener('click',closeAppBuilder);
if($('appBuilderOverlay'))$('appBuilderOverlay').addEventListener('click',ev=>{if(ev.target===$('appBuilderOverlay'))closeAppBuilder()});
if($('appBuilderCreate'))$('appBuilderCreate').addEventListener('click',appBuilderCreate);
if($('appBuilderApp'))$('appBuilderApp').addEventListener('change',ev=>{const id=ev.target.value;if(id)appBuilderLoadExisting(id);else{appBuilderFillApps('');appBuilderReset();}});
if($('appBuilderTargetApp'))$('appBuilderTargetApp').addEventListener('click',()=>{if(appBuilderState){appBuilderState.region='app';appBuilderState.selectedId=(appBuilderState.blueprint.blocks[0]||{}).id||null;builderRenderAll();}});
if($('appBuilderTargetSidebar'))$('appBuilderTargetSidebar').addEventListener('click',()=>{if(appBuilderState){appBuilderState.region='sidebar';appBuilderState.selectedId=(appBuilderState.blueprint.sidebar[0]||{}).id||null;builderRenderAll();}});
if($('appBuilderTargetWidget'))$('appBuilderTargetWidget').addEventListener('click',()=>{if(appBuilderState){appBuilderState.region='widget';appBuilderState.selectedId=(appBuilderState.blueprint.widget[0]||{}).id||null;builderRenderAll();}});
if($('appBuilderChat'))$('appBuilderChat').addEventListener('change',ev=>{if(appBuilderState){appBuilderState.blueprint.window.chat=!!ev.target.checked;builderRenderPreview();builderRenderSummary();}});
if($('appBuilderSidebar'))$('appBuilderSidebar').addEventListener('change',ev=>{if(appBuilderState){appBuilderState.blueprint.window.sidebar=!!ev.target.checked;builderRenderPreview();builderRenderSummary();}});
if($('appBuilderName'))$('appBuilderName').addEventListener('input',()=>builderRenderPreview());
if($('appBuilderGoal'))$('appBuilderGoal').addEventListener('input',()=>builderRenderPreview());
document.addEventListener('keydown',ev=>{if(ev.key==='Escape'&&$('appBuilderOverlay')&&!$('appBuilderOverlay').hidden)closeAppBuilder()});

if($('agentEditForm'))$('agentEditForm').addEventListener('submit',async ev=>{
  ev.preventDefault();
  const status=$('agentEditStatus'); status.textContent=I18N.t('сохранение…');
  const save=$('agentEditSave'); if(save)save.disabled=true;
  try{
    const tools=[...$('agentEditToolList').querySelectorAll('.tool-group-grid input[type=checkbox]:checked')].map(box=>box.value);
    for(const grant of collectMcpGrants()){
      if(!tools.includes(grant))tools.push(grant);
    }
    const pinnedSelected=[...$('agentEditPinnedList').querySelectorAll('.tool-group-grid input[type=checkbox]:checked')].filter(box=>!box.disabled).map(box=>box.value);
    const pinned=agentEditPinnedTouched?[...new Set([...pinnedSelected,...agentEditPinnedMcpPatterns])]:agentEditPinnedOriginal;
    const paths=($('agentEditPaths').value||'').split(',').map(p=>p.trim()).filter(Boolean).map(path=>{
      const old=agentEditPathsRights.get(path);
      const rights=old&&old.rights?old.rights:{read:true,write:true,execute:false};
      return {path,read:!!rights.read,write:!!rights.write,execute:!!rights.execute};
    });
    const think=$('agentEditThinking').value;
    let editModelProfile=$('agentEditModel').value;
    if(editModelProfile&&editModelProfile.startsWith('local-file:')){
      editModelProfile=await resolveModelChoice(editModelProfile);
    }
    const settings={
      goal:$('agentEditGoal').value.trim(),
      access:$('agentEditAccess').value||null,
      window:{chat:!!$('agentEditChat')?.checked,sidebar:!!$('agentEditSidebar')?.checked},
      exposure:$('agentEditExposure').value,
      lifecycle:$('agentEditLifecycle').value,
      thinking:think==='default'?null:think==='enabled',
      model:{profile:editModelProfile,max_tokens:Number($('agentEditMaxTokens').value)||8192},
      tools,
      pinned,
      paths,
      limits:{
        cpu_ms:Number($('agentEditCpu').value)||120000,
        mem_mb:Number($('agentEditMem').value)||512,
        pids:Number($('agentEditPids').value)||64,
        tokens_in:Number($('agentEditTokensIn').value)||200000,
        tokens_out:Number($('agentEditTokensOut').value)||20000,
        wall_ms:Number($('agentEditWall').value)||600000,
        tool_calls:Number($('agentEditToolCalls').value)||50
      }
    };
    const r=await fetch('/api/agents/update',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({id:currentAgentEditId,settings})});
    const text=await r.text(); let data={}; try{data=JSON.parse(text)}catch(_){}
    if(!r.ok)throw new Error(data.error||text);
    status.textContent=I18N.t('сохранено')+(data.restarted?I18N.t(' · агент перезапущен'):'');
    banner('info',I18N.t('Настройки сохранены: ')+currentAgentEditId);
    closeAgentEdit(); load();
  }catch(e){
    status.textContent=I18N.t('Не удалось сохранить: ')+e;
  }finally{if(save)save.disabled=false;}
});
if($('agentCreateOpen'))$('agentCreateOpen').addEventListener('click',openAgentCreate);
if($('agentsRefresh'))$('agentsRefresh').addEventListener('click',load);
if($('agentCreateClose'))$('agentCreateClose').addEventListener('click',closeAgentCreate);
if($('agentCreateOverlay'))$('agentCreateOverlay').addEventListener('click',ev=>{if(ev.target===$('agentCreateOverlay'))closeAgentCreate()});
document.addEventListener('keydown',ev=>{if(ev.key==='Escape'&&$('agentCreateOverlay')&&!$('agentCreateOverlay').hidden)closeAgentCreate()});
if($('agentUiMode'))$('agentUiMode').addEventListener('change',applyAgentUiTemplate);
if($('agentUiTemplate'))$('agentUiTemplate').addEventListener('change',()=>{const e=$('agentUiJson'); if(e){e.value='';applyAgentUiTemplate()}});
if($('agentUiValidate'))$('agentUiValidate').addEventListener('click',validateAgentUi);
if($('agentCreateForm'))$('agentCreateForm').addEventListener('submit',async ev=>{
  ev.preventDefault();
  const status=$('agentCreateStatus');
  const name=($('agentName').value||'').trim().toLowerCase();
  const goal=($('agentGoal').value||'').trim();
  const tools=[...$('agentToolList').querySelectorAll('input[type=checkbox]:checked')].map(box=>box.value);
  const paths=($('agentPaths').value||'').split(',').map(p=>p.trim()).filter(Boolean);
  if(!name||!goal){status.textContent=I18N.t('Имя и цель обязательны.');return}
  if(!tools.length){status.textContent=I18N.t('Выберите хотя бы один инструмент.');return}
  let ui=null;
  if($('agentUiMode').value==='a2ui'){
    if(!(await validateAgentUi())){status.textContent=$('agentUiStatus').textContent;return}
    try{ui=JSON.parse($('agentUiJson').value)}catch(e){status.textContent=I18N.t('JSON: ')+e.message;return}
    if(!tools.includes('ui.update'))tools.push('ui.update');
  }
  const chosen=await resolveModelChoice($('agentModel').value||'local');
  const draft={name,goal,tools,paths,exposure:$('agentExposure').value,lifecycle:$('agentLifecycle').value,model:{mode:'auto',profile:chosen}};
  if(ui)draft.ui=ui;
  status.textContent=I18N.t('создание и подпись…');
  try{
    const result=await agentAction('/api/agents/create',{draft});
    if($('agentExposure').value==='user'&&result&&result.id){
      await agentAction('/api/agents/use',{id:result.id},I18N.t('Основной агент: ')+result.id);
    }
    closeAgentCreate();
    banner('info',I18N.t('Агент создан: ')+(result.id||name)+I18N.t('. Манифест подписан локальным T3-ключом.'));
  }catch(e){status.textContent=I18N.t('Ошибка: ')+e}
});
if($('modelAddOpen'))$('modelAddOpen').addEventListener('click',openModelAdd);
if($('modelAddClose'))$('modelAddClose').addEventListener('click',closeModelAdd);
if($('modelAddOverlay'))$('modelAddOverlay').addEventListener('click',ev=>{if(ev.target===$('modelAddOverlay'))closeModelAdd();});
document.querySelectorAll('[data-model-kind]').forEach(tab=>tab.addEventListener('click',()=>setModelKind(tab.dataset.modelKind)));
if($('localModelForm'))$('localModelForm').addEventListener('submit',async ev=>{
  ev.preventDefault();
  const file=$('localModelSelect').value; if(!file)return;
  const status=$('modelAddStatus'); status.textContent=I18N.t('активация…');
  try{
    await postModel({kind:'local',file});
    closeModelAdd(); banner('info',I18N.t('Локальная модель активирована: ')+file+I18N.t('. Проверьте Runtime/Models.'));
    load();
  }catch(e){status.textContent=I18N.t('Ошибка: ')+e;}
});
if($('dmrModelForm'))$('dmrModelForm').addEventListener('submit',async ev=>{
  ev.preventDefault();
  const status=$('modelAddStatus');
  const payload={kind:'dmr',name:$('dmrName').value.trim(),provider:'Docker Model Runner',base_url:$('dmrUrl').value.trim(),model:$('dmrModelId').value.trim(),use:$('dmrUse').checked};
  if(!payload.name||!payload.base_url||!payload.model){status.textContent=I18N.t('Заполните имя, URL DMR и Model ID');return;}
  status.textContent=I18N.t('добавление…');
  try{
    await postModel(payload);
    closeModelAdd();
    banner('info',I18N.t('DMR-модель ')+payload.name+I18N.t(' добавлена'));
    load();
  }catch(e){status.textContent=I18N.t('Ошибка: ')+e;}
});
if($('providerModelForm'))$('providerModelForm').addEventListener('submit',async ev=>{
  ev.preventDefault();
  const status=$('modelAddStatus');
  const payload={
    kind:'profile',
    name:$('modelName').value.trim(),
    protocol:$('modelProtocol').value,
    provider:$('modelProvider').value.trim(),
    base_url:$('modelBaseUrl').value.trim(),
    model:$('modelId').value.trim(),
    api_key:$('modelApiKey').value,
    egress:$('modelEgress').checked,
    use:$('modelUse').checked,
  };
  if(!payload.name||!payload.base_url||!payload.model){status.textContent=I18N.t('Заполните имя, base URL и model.');return;}
  if(!payload.api_key)status.textContent=I18N.t('Ключ не указан — профиль будет добавлен, но не станет installed.');
  status.textContent=I18N.t('добавление…');
  try{
    await postModel(payload);
    $('modelApiKey').value='';
    closeModelAdd();
    banner('info',I18N.t('Профиль ')+payload.name+I18N.t(' добавлен')+(payload.egress?I18N.t(' (egress разрешён)'):I18N.t(' (egress не разрешён)'))+I18N.t('. Перезапустите агента, чтобы применить профиль.'));
    load();
  }catch(e){status.textContent=I18N.t('Ошибка: ')+e;}
});
const composerMore=$('composerMore'), composerMenu=$('composerMenu');
const closeComposerMenu=()=>{ if(!composerMenu||!composerMore)return; composerMenu.hidden=true; composerMore.setAttribute('aria-expanded','false'); };
if(composerMore&&composerMenu){
  composerMore.addEventListener('click',ev=>{
    ev.stopPropagation();
    composerMenu.hidden=!composerMenu.hidden;
    composerMore.setAttribute('aria-expanded',composerMenu.hidden?'false':'true');
  });
  composerMenu.addEventListener('click',ev=>{
    const btn=ev.target.closest('[data-composer-action]'); if(!btn)return;
    const action=btn.dataset.composerAction; closeComposerMenu();
    if(action==='new'){ newAssistantChat(); }
    else if(action==='system'){ setView('system'); }
    else if(action==='settings'){ openSettings(); }
    else if(action==='tools'){ setView('system'); document.getElementById('toolName')?.scrollIntoView({block:'center'}); }
  });
  document.addEventListener('click',ev=>{ if(!composerMenu.hidden&&!composerMenu.contains(ev.target)&&!composerMore.contains(ev.target))closeComposerMenu(); });
  document.addEventListener('keydown',ev=>{ if(ev.key==='Escape')closeComposerMenu(); });
}
const composerMode=$('composerMode');
if(composerMode)composerMode.addEventListener('click',(ev)=>{ev.stopPropagation();const menu=$('accessMenu');if(menu)closeAccessMenu();else openAccessMenu();});
document.addEventListener('click',(ev)=>{const menu=$('accessMenu');if(menu&&!menu.contains(ev.target)&&ev.target!==composerMode)closeAccessMenu();});
document.addEventListener('keydown',(ev)=>{if(ev.key==='Escape')closeAccessMenu();});
window.addEventListener('resize',()=>closeAccessMenu());
const composerGrants=$('composerGrants');
if(composerGrants)composerGrants.addEventListener('click',()=>{ loadGrants().then(grantsPanel); });
const composerModel=$('composerModel');
if(composerModel)composerModel.addEventListener('change',()=>{
  if(!composerModel.value)return;
  setChatSessionModel(composerModel.value);
});
setView('desktop');
loadGrants();
const terminalHistory=[]; let terminalHistoryIndex=0; let terminalBusy=false;
function terminalAppend(text){
  const out=$('terminalOutput'); if(!out)return;
  out.textContent+=text; out.scrollTop=out.scrollHeight;
}
function terminalClear(){
  const out=$('terminalOutput'); if(out)out.textContent='';
}
async function runTerminalCommand(command){
  if(terminalBusy)return;
  terminalBusy=true; $('terminalInput').disabled=true;
  terminalAppend('$ '+command+'\n');
  try{
    const r=await fetch('/api/shell',{method:'POST',headers:{'Content-Type':'application/json','X-Harness-UI-Action':'1'},body:JSON.stringify({command})});
    const text=await r.text();
    if(!r.ok)throw new Error(text);
    let data={}; try{data=JSON.parse(text)}catch(_){}
    terminalAppend((data.output||'')+'\n');
  }catch(e){
    terminalAppend('error: '+e+'\n');
  }finally{
    terminalBusy=false; const input=$('terminalInput'); if(input){input.disabled=false;input.focus();}
  }
}
const terminalForm=$('terminalForm');
if(terminalForm)terminalForm.addEventListener('submit',ev=>{
  ev.preventDefault();
  const input=$('terminalInput'); const command=input.value.trim();
  if(!command)return;
  if(command==='clear'){ terminalClear(); input.value=''; return; }
  terminalHistory.push(command); terminalHistoryIndex=terminalHistory.length;
  input.value=''; runTerminalCommand(command);
});
const terminalInput=$('terminalInput');
if(terminalInput)terminalInput.addEventListener('keydown',ev=>{
  if(ev.key==='ArrowUp'){
    if(!terminalHistory.length)return;
    terminalHistoryIndex=Math.max(0,terminalHistoryIndex-1);
    terminalInput.value=terminalHistory[terminalHistoryIndex]||''; ev.preventDefault();
  }else if(ev.key==='ArrowDown'){
    if(!terminalHistory.length)return;
    terminalHistoryIndex=Math.min(terminalHistory.length,terminalHistoryIndex+1);
    terminalInput.value=terminalHistory[terminalHistoryIndex]||''; ev.preventDefault();
  }else if(ev.key==='l'&&(ev.ctrlKey||ev.metaKey)){ terminalClear(); ev.preventDefault(); }
});
const terminalClearButton=$('terminalClear');
if(terminalClearButton)terminalClearButton.addEventListener('click',()=>terminalClear());
if (window.EventSource) {
  const es = new EventSource('/api/events');
  es.addEventListener('status', ev => { try { scheduleRender(JSON.parse(ev.data)); } catch (e) { $('health').textContent='health: error'; } });
  es.onerror = () => { $('health').textContent='health: reconnect'; };
} else { setInterval(load,1000); }
// Keep the read-only system agents panel warm while it is visible; the broker
// answers from cached supervisor/health data with short socket timeouts.
setInterval(()=>{ if(document.body.dataset.view==='system' && !document.hidden) loadSystemStatus(); },5000);
