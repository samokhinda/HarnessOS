/* A2UI 1.0 host renderer for HarnessOS.
 * Data-only: every string reaches the DOM through textContent/value.
 * Unknown components or malformed messages are rejected, never executed. */
(function(global){
  'use strict';
  const CATALOG_URL='/api/a2ui/catalog';
  const VERSION='1.0';
  let catalogPromise=null;

  function el(tag,cls,text){const n=document.createElement(tag); if(cls)n.className=cls; if(text!=null)n.textContent=String(text); return n;}
  function isObj(v){return v&&typeof v==='object'&&!Array.isArray(v);}
  function getPath(data,path){
    if(!path)return undefined;
    const parts=String(path).replace(/^\//,'').split('/').filter(Boolean);
    let cur=data;
    for(const part of parts){
      if(cur==null)return undefined;
      cur=cur[part];
    }
    return cur;
  }
  function setPath(data,path,value){
    if(!path)return;
    const parts=String(path).replace(/^\//,'').split('/').filter(Boolean);
    let cur=data;
    for(let i=0;i<parts.length-1;i++){
      if(!isObj(cur[parts[i]]))cur[parts[i]]={};
      cur=cur[parts[i]];
    }
    if(parts.length)cur[parts[parts.length-1]]=value;
  }
  function formatDate(value){
    const d=value==null?new Date():new Date(value);
    if(isNaN(d.getTime()))return String(value==null?'':value);
    return d.toLocaleDateString(global.I18N&&I18N.getLang&&I18N.getLang()==='en'?'en-US':'ru-RU');
  }
  function formatBytes(value){
    const n=Number(value); if(!isFinite(n))return String(value==null?'':value);
    if(n<1024)return n+' B';
    const units=['KiB','MiB','GiB','TiB']; let v=n; let i=-1;
    do{v/=1024;i++;}while(v>=1024&&i<units.length-1);
    return v.toFixed(v>=10?0:1)+' '+units[i];
  }
  function formatCurrency(value,currency){
    const n=Number(value); if(!isFinite(n))return String(value==null?'':value);
    try{return new Intl.NumberFormat(global.I18N&&I18N.getLang&&I18N.getLang()==='en'?'en-US':'ru-RU',{style:'currency',currency:currency||'USD'}).format(n)}catch(_){return n+' '+(currency||'')}
  }
  function openUrl(url){
    try{
      const u=new URL(String(url),global.location.origin);
      if(u.protocol!=='http:'&&u.protocol!=='https:')throw new Error('scheme');
      global.open(u.href,'_blank','noopener,noreferrer');
    }catch(_){/* ignore unsafe URL */}
  }
  const FUNCTIONS={formatDate,formatBytes,formatCurrency,openUrl};
  const PURE_FUNCTIONS={formatDate,formatBytes,formatCurrency};

  function resolve(value,ctx){
    if(Array.isArray(value))return value.map(v=>resolve(v,ctx));
    if(isObj(value)){
      if(Object.prototype.hasOwnProperty.call(value,'@path')){
        return getPath(ctx.data,value['@path']);
      }
      if(Object.prototype.hasOwnProperty.call(value,'@call')){
        const fn=PURE_FUNCTIONS[value['@call']];
        if(!fn)return undefined;
        const args=resolve(value.args||{},ctx);
        if(!isObj(args))return undefined;
        return fn(...Object.values(args));
      }
      const out={};
      for(const key of Object.keys(value))out[key]=resolve(value[key],ctx);
      return out;
    }
    return value;
  }

  function applyMessages(surface,messages){
    for(const msg of messages||[]){
      if(!isObj(msg)||msg.version!==VERSION)throw new Error('unsupported A2UI message');
      if(isObj(msg.createSurface)){
        const id=String(msg.createSurface.surfaceId||'');
        if(!id)throw new Error('surfaceId required');
        const s=surface.get(id)||{components:new Map(),data:{}};
        const c=msg.createSurface.components;
        if(Array.isArray(c))for(const comp of c)s.components.set(String(comp.id),comp);
        if(isObj(msg.createSurface.dataModel))s.data=deepMerge(s.data,msg.createSurface.dataModel);
        surface.set(id,s);
      }else if(isObj(msg.updateComponents)){
        const id=String(msg.updateComponents.surfaceId||'');
        const s=surface.get(id); if(!s)throw new Error('unknown surface '+id);
        for(const comp of msg.updateComponents.components||[])s.components.set(String(comp.id),comp);
      }else if(isObj(msg.updateDataModel)){
        const id=String(msg.updateDataModel.surfaceId||'');
        const s=surface.get(id); if(!s)throw new Error('unknown surface '+id);
        s.data=deepMerge(s.data,msg.updateDataModel.data||{});
      }else if(isObj(msg.deleteSurface)){
        surface.delete(String(msg.deleteSurface.surfaceId||''));
      }else{
        throw new Error('unknown A2UI message');
      }
    }
  }
  function deepMerge(a,b){
    if(!isObj(a)||!isObj(b))return b;
    const out={...a};
    for(const [k,v] of Object.entries(b))out[k]=isObj(v)&&isObj(out[k])?deepMerge(out[k],v):v;
    return out;
  }

  function renderSurface(root,surface,onAction,agentId){
    root.replaceChildren();
    if(!surface){root.append(el('div','a2ui-missing','surface missing'));return;}
    const referenced=new Set();
    for(const comp of surface.components.values()){
      if(typeof comp.child==='string')referenced.add(comp.child);
      if(Array.isArray(comp.children))for(const c of comp.children)referenced.add(String(c));
    }
    const roots=[...surface.components.keys()].filter(id=>!referenced.has(id));
    const ctx={data:surface.data,onAction,agentId,surface};
    if(!roots.length){root.append(el('div','a2ui-missing','surface has no root'));return;}
    for(const id of roots)root.append(renderNode(id,ctx,new Set(),0));
  }

  function renderNode(id,ctx,stack,depth){
    const comp=ctx.surface.components.get(id);
    if(!comp)return el('div','a2ui-missing','missing '+id);
    if(depth>16||stack.has(id))return el('div','a2ui-missing','cycle '+id);
    stack.add(id);
    const c=comp.component;
    const render=COMPONENTS[c];
    let node;
    try{node=render?render(comp,ctx,stack,depth+1):el('div','a2ui-missing','unknown '+c);}
    catch(e){node=el('div','a2ui-missing','ui error: '+e.message);}
    stack.delete(id);
    return node;
  }
  function childNode(comp,ctx,stack,depth){
    const id=typeof comp.child==='string'?comp.child:'';
    return id?renderNode(id,ctx,stack,depth):null;
  }
  function childrenNodes(comp,ctx,stack,depth){
    return (Array.isArray(comp.children)?comp.children:[]).map(id=>renderNode(String(id),ctx,stack,depth));
  }
  function actionOf(comp,ctx){
    const action=comp.action;
    if(!isObj(action))return null;
    if(isObj(action.event)){
      return {kind:'event',name:String(action.event.name||''),context:resolve(action.event.context||{},ctx)};
    }
    if(isObj(action.functionCall)){
      return {kind:'call',name:String(action.functionCall['@call']||''),args:resolve(action.functionCall.args||{},ctx)};
    }
    return null;
  }
  function attachAction(node,comp,ctx){
    const action=actionOf(comp,ctx);
    if(!action)return;
    node.addEventListener('click',ev=>{
      ev.preventDefault();
      if(action.kind==='event'&&ctx.onAction)ctx.onAction({name:action.name,context:isObj(action.context)?action.context:{},componentId:String(comp.id),agentId:ctx.agentId});
      if(action.kind==='call'){
        const fn=FUNCTIONS[action.name];
        if(fn&&isObj(action.args))fn(...Object.values(action.args));
      }
    });
  }

  const COMPONENTS={
    Text(comp,ctx){
      const text=resolve(comp.text,ctx);
      const cls='a2ui-text'+(comp.variant==='h2'?' h2':comp.variant==='muted'?' muted':'');
      return el('div',cls,text==null?'':text);
    },
    Card(comp,ctx,stack,depth){
      const card=el('div','a2ui-card');
      const child=childNode(comp,ctx,stack,depth); if(child)card.append(child);
      return card;
    },
    Row(comp,ctx,stack,depth){
      const row=el('div','a2ui-row');
      for(const child of childrenNodes(comp,ctx,stack,depth))row.append(child);
      return row;
    },
    Column(comp,ctx,stack,depth){
      const col=el('div','a2ui-col');
      for(const child of childrenNodes(comp,ctx,stack,depth))col.append(child);
      return col;
    },
    List(comp,ctx,stack,depth){
      const list=el(comp.ordered?'ol':'ul','a2ui-list'+(comp.ordered?'':' plain'));
      for(const child of childrenNodes(comp,ctx,stack,depth)){
        const li=el('li'); li.append(child); list.append(li);
      }
      return list;
    },
    Table(comp,ctx){
      const table=el('table','a2ui-table');
      if(comp.caption){const cap=el('caption',null,resolve(comp.caption,ctx));table.append(cap);}
      const columns=Array.isArray(comp.columns)?comp.columns:[];
      const thead=el('thead'), tr=el('tr');
      for(const col of columns)tr.append(el('th',null,resolve(col,ctx)));
      thead.append(tr); table.append(thead);
      const tbody=el('tbody');
      for(const row of Array.isArray(comp.rows)?comp.rows:[]){
        const tr=el('tr');
        const cells=Array.isArray(row)?row:columns.map(c=>row&&row[c]);
        for(const cell of cells)tr.append(el('td',null,resolve(cell,ctx)));
        tbody.append(tr);
      }
      table.append(tbody); return table;
    },
    Button(comp,ctx,stack,depth){
      const btn=el('button','mini');
      btn.type='button';
      if(comp.variant==='primary')btn.classList.add('accent-fill');
      if(resolve(comp.disabled,ctx)===true)btn.disabled=true;
      const child=childNode(comp,ctx,stack,depth);
      if(child)btn.append(child); else btn.textContent=' ';
      attachAction(btn,comp,ctx);
      return btn;
    },
    TextField(comp,ctx){
      const wrap=el('label','a2ui-col');
      wrap.append(el('span','muted small',resolve(comp.label,ctx)||''));
      const input=el('input'); input.type=comp.type||'text';
      const binding=isObj(comp.value)&&comp.value['@path'];
      input.value=resolve(comp.value,ctx)??'';
      if(comp.placeholder)input.placeholder=String(resolve(comp.placeholder,ctx)||'');
      if(binding)input.addEventListener('input',()=>setPath(ctx.data,binding,input.value));
      wrap.append(input); return wrap;
    },
    Select(comp,ctx){
      const wrap=el('label','a2ui-col');
      wrap.append(el('span','muted small',resolve(comp.label,ctx)||''));
      const select=el('select');
      const binding=isObj(comp.value)&&comp.value['@path'];
      for(const opt of Array.isArray(comp.options)?comp.options:[]){
        const value=isObj(opt)?opt.value:opt;
        const label=isObj(opt)?opt.label:opt;
        const o=el('option',null,resolve(label,ctx)??String(value)); o.value=String(value); select.append(o);
      }
      select.value=String(resolve(comp.value,ctx)??'');
      if(binding)select.addEventListener('change',()=>setPath(ctx.data,binding,select.value));
      wrap.append(select); return wrap;
    },
    Checkbox(comp,ctx){
      const label=el('label','check');
      const box=el('input'); box.type='checkbox';
      const binding=isObj(comp.checked)&&comp.checked['@path'];
      box.checked=resolve(comp.checked,ctx)===true;
      if(binding)box.addEventListener('change',()=>setPath(ctx.data,binding,box.checked));
      label.append(box,el('span',null,resolve(comp.label,ctx)||''));
      return label;
    },
    Badge(comp,ctx){
      const badge=el('span','a2ui-badge'+(comp.tone==='accent'?' accent':''),resolve(comp.text,ctx)??'');
      return badge;
    },
    Progress(comp,ctx){
      const wrap=el('div','a2ui-col');
      if(comp.label)wrap.append(el('span','muted small',resolve(comp.label,ctx)||''));
      const bar=el('progress','a2ui-progress');
      bar.max=Number(resolve(comp.max,ctx)??100)||100;
      bar.value=Number(resolve(comp.value,ctx)??0)||0;
      wrap.append(bar); return wrap;
    },
    Divider(){return el('hr');},
    Image(comp,ctx){
      const src=String(resolve(comp.src,ctx)||'');
      const img=el('img','a2ui-image');
      if(/^data:image\//i.test(src)||/^https:\/\//i.test(src))img.src=src;
      else img.className='a2ui-missing';
      if(comp.alt)img.alt=String(resolve(comp.alt,ctx)||'');
      img.loading='lazy'; img.referrerPolicy='no-referrer';
      return img;
    }
  };

  async function loadCatalog(){
    if(!catalogPromise){
      catalogPromise=fetch(CATALOG_URL,{cache:'no-store'}).then(r=>r.ok?r.json():Promise.reject(new Error('catalog http '+r.status))).catch(e=>{catalogPromise=null;throw e});
    }
    return catalogPromise;
  }

  function mount(root,opts){
    const surface=new Map();
    const state={surface,root,onAction:opts.onAction,agentId:opts.agentId};
    try{applyMessages(surface,opts.messages||[]);}catch(e){root.replaceChildren(el('div','a2ui-missing','ui error: '+e.message));return state;}
    const redraw=()=>{
      const first=surface.values().next();
      renderSurface(root,first.done?null:first.value,opts.onAction,opts.agentId);
    };
    state.apply=(messages)=>{applyMessages(surface,messages||[]);redraw();};
    state.redraw=redraw;
    redraw();
    return state;
  }

  global.A2UI={mount,applyMessages,loadCatalog,resolve};
})(window);
