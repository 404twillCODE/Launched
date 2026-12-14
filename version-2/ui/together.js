'use strict';
/* Play together: join friends by code, tick games, and get one random pick you all have.
   It adds its button and builds its own layer, only when a group server is set up
   (the app's together_enabled answers). Nothing runs while you are not in a group.

   Together.init(deps) once the header exists, then open(), close(), isOpen(), state().
   deps:
     invoke(cmd,args)  call the app
     listen(name,fn)   app events; returns a promise of the function that stops listening
     games()           the visible games
     play(g)           start a game
     name()            suggested name in a group
   optional:
     on()              whether the player has Play together switched on; set(on) changes it
     cover(g)          HTML for a game's cover
     coverUrl(g)       a picture URL for the table's card, readable by a canvas
     onOpen()          called first on open (close menus, search, sheets)

   state() is the group as plain data, or null: {code, you, host, phase, round,
   players:[{id,name,look,ready,here,host}], shared:[{key,title,mine,secs:{id:seconds}}],
   pick:{index,total,game}|null}. A 'together:state' event on window carries each change. */
window.Together=(()=>{
  const MAX=300;
  const esc=s=>String(s??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
  const svg=p=>`<svg viewBox="0 0 24 24" aria-hidden="true">${p}</svg>`;
  const PEOPLE=svg('<circle cx="9" cy="8" r="3.2"/><path d="M3 20c0-3.6 2.7-5.5 6-5.5s6 1.9 6 5.5"/><path d="M16 5.2a3 3 0 0 1 0 5.6M17.5 14.8c2.1.6 3.5 2.3 3.5 5.2"/>');
  const X=svg('<path d="m5 5 14 14M19 5 5 19"/>');
  const MANY=/multi[- ]?player|co[- ]?op|\bmmo|\bpvp\b|online|split[- ]?screen|party game|battle royale/i;
  const ONE=/single[- ]?player/i;
  const store={get:k=>{try{return localStorage.getItem('together.'+k)}catch{return null}},set:(k,v)=>{try{localStorage.setItem('together.'+k,v)}catch{}}};

  let D=null, button=null, el=null, V=null, unlisten=null, busy=false, note='';
  let ticked=new Set(), ready=false, filter='', all=false, sending=0, launched='', drawn='';

  async function init(deps){
    if(D)return;
    let on=false;
    try{on=await deps.invoke('together_enabled')}catch{}
    if(!on)return;
    D=deps;
    button=document.createElement('button');
    button.className='round tg-button';button.setAttribute('aria-label','Play together');button.title='Play together';
    button.innerHTML=PEOPLE;
    button.addEventListener('click',e=>{e.stopPropagation();open()});
    const gear=document.getElementById('gear');
    if(gear)gear.before(button);
    if(D.on&&!D.on()){button.hidden=true;return}
    // a reloaded window finds the group it was in
    try{const v=await D.invoke('together_state');if(v&&v.open){await listen();ready=!!v.players.find(p=>p.id===v.you)?.ready;take(v)}}catch{}
  }
  async function listen(){
    if(!unlisten)unlisten=await D.listen('together',e=>take(e.payload));
  }

  /* ---------- the group ---------- */
  function take(v){
    if(!v.open){ended(v.why);return}
    note=v.error||'';
    V=v;
    tell();render();
    autoLaunch();
  }
  // "Lock it in" starts the chosen game once, for those who asked for that
  function autoLaunch(){
    const round=V.code+':'+V.round;
    if(V.phase!=='locked'||launched===round)return;
    launched=round;
    if(store.get('auto')==='1')play();
  }
  function ended(why){
    stop();
    note=why||'';
    tell();render();
  }
  // switched off: the button goes and any group is left
  function set(on){
    if(!button)return;
    button.hidden=!on;
    if(!on){close();if(V||busy)leave()}
  }
  function stop(){
    tableOff();
    clearTimeout(looking);looking=0;
    clearTimeout(sending);sending=0;
    V=null;ready=false;ticked=new Set();filter='';
    unlisten?.();unlisten=null;
  }
  function tell(){
    button?.classList.toggle('on',!!V);
    dispatchEvent(new CustomEvent('together:state',{detail:V}));
  }
  async function enter(code){
    if(busy)return;
    const name=el.querySelector('[data-tg-name]').value.trim()||'Player';
    store.set('name',name);
    busy=true;note='';render();
    try{
      await listen();
      await D.invoke('together_open',{code,name,look:myLook()??{}});
    }catch(e){stop();note=String(e)}
    busy=false;render();
  }
  async function leave(){
    // for the host this ends the group for everyone
    if(V?.host){try{await D.invoke('together_action',{action:'close'})}catch{}await new Promise(r=>setTimeout(r,300))}
    try{await D.invoke('together_leave')}catch{}
    ended('');
  }
  const act=action=>D.invoke('together_action',{action}).catch(e=>{note=String(e);render()});
  function send(){
    clearTimeout(sending);
    sending=setTimeout(()=>{
      sending=0;
      const games=D.games().filter(g=>ticked.has(g.id)).map(g=>({id:g.id,title:g.title,secs:Math.max(0,Math.round(g.secs||0))}));
      D.invoke('together_games',{games,ready:ready&&games.length>0}).catch(e=>{note=String(e);render()});
    },350);
  }
  function play(){
    const id=V?.pick?.game.mine;
    const g=id!=null&&D.games().find(x=>x.id===id);
    if(!g)return;
    D.play(g);
    if(V.phase==='locked')finish();
  }
  // the game is chosen and running: leave quietly, so nothing stays connected. Not leave():
  // a host who plays first must not close the group on those still to press Play
  function finish(){
    close();
    D.invoke('together_leave').catch(()=>{});
    ended('');
  }

  /* ---------- the table ---------- */
  // loaded only once there is a group to draw
  let loading=null, tableAt=null, custom=null, looking=0;
  function loadTable(){
    if(window.Table)return Promise.resolve();
    return loading??=new Promise((ok,no)=>{
      const css=document.createElement('link'),js=document.createElement('script');
      css.rel='stylesheet';css.href='table.css';
      js.src='table.js';js.onload=ok;js.onerror=()=>{loading=null;js.remove();css.remove();no()};
      document.head.append(css,js);
    });
  }
  const myLook=()=>{try{const l=JSON.parse(store.get('look'));return l&&typeof l==='object'?l:null}catch{return null}};
  function tableState(){
    const g=V.pick?.game;
    const card=x=>{const mine=x.mine!=null&&D.games().find(y=>y.id===x.mine);return{id:x.key,name:x.title,cover:mine&&D.coverUrl?D.coverUrl(mine):null}};
    return{selfId:V.you,canReroll:V.host&&V.phase==='picked',pick:g?card(g):null,
      players:V.players.filter(p=>p.here).map(p=>({id:p.id,name:p.name,ready:p.ready,look:p.id===V.you&&myLook()||p.look}))};
  }
  function tableSync(){
    loadTable().then(()=>{
      const slot=el?.querySelector('.tg-table');
      if(!V||!slot)return;
      if(tableAt!==slot){
        tableOff();
        window.Table.mount(slot,{selfId:V.you,onReroll:()=>act('reroll'),cover:g=>g.cover});
        tableAt=slot;
      }
      window.Table.update(tableState());
    }).catch(()=>{});
  }
  function tableOff(){
    custom?.close();custom=null;
    if(tableAt){window.Table.unmount();tableAt=null}
  }
  function customise(){
    if(custom){custom.close();custom=null;return}
    if(!tableAt)return;
    const me=V.players.find(p=>p.id===V.you);
    custom=window.Table.customise(myLook()??me?.look,look=>{
      store.set('look',JSON.stringify(look));
      clearTimeout(looking);
      looking=setTimeout(()=>{looking=0;D.invoke('together_look',{look}).catch(()=>{})},400);
    },{seed:String(V.you)});
    tableAt.parentElement.append(custom.el);
  }

  /* ---------- the window ---------- */
  const isOpen=()=>!!el;
  function open(){
    if(!D||el)return;
    D.onOpen?.();
    el=document.createElement('div');
    el.id='tg';el.className='veil';
    el.innerHTML='<div class="panel tg-panel" role="dialog" aria-modal="true" aria-label="Play together"></div>';
    el.addEventListener('click',click);
    el.addEventListener('input',input);
    for(const t of ['wheel','contextmenu','dblclick','mousedown','pointerdown'])el.addEventListener(t,e=>e.stopPropagation());
    addEventListener('keydown',key,true);
    document.body.append(el);
    drawn='';render();
    el.querySelector('input,button')?.focus();
  }
  function close(){
    if(!el)return;
    removeEventListener('keydown',key,true);
    tableOff();
    el.remove();el=null;
    button?.focus();
  }
  // the app's own shortcuts stay quiet while this is open
  function key(e){
    e.stopImmediatePropagation();
    if(e.key==='Escape'){e.preventDefault();close()}
    else if(e.key==='Enter'&&e.target.matches?.('[data-tg-code]')){e.preventDefault();enter(e.target.value)}
    else if(e.key==='F5'||(e.ctrlKey&&e.key.toLowerCase()==='r'))e.preventDefault();
  }
  function click(e){
    e.stopPropagation();
    if(e.target===el){close();return}
    const b=e.target.closest('[data-tg]');
    if(!b)return;
    const a=b.dataset.tg;
    if(a==='close')close();
    else if(a==='create')enter(null);
    else if(a==='join')enter(el.querySelector('[data-tg-code]').value);
    else if(a==='leave')leave();
    else if(a==='copy')navigator.clipboard?.writeText(V.code).then(()=>{note='Code copied.';render()},()=>{});
    else if(a==='ready'){ready=!ready&&ticked.size>0;send();render()}
    else if(a==='all'){all=!all;render();games()}
    else if(a==='auto'){store.set('auto',store.get('auto')==='1'?'0':'1');render()}
    else if(a==='play')play();
    else if(a==='custom')customise();
    else act(a);
  }
  function input(e){
    const t=e.target;
    if(t.matches('[data-tg-filter]')){filter=t.value.toLowerCase();games()}
    else if(t.matches('[data-tg-game]')){
      const id=+t.dataset.tgGame;
      if(t.checked&&ticked.size>=MAX){t.checked=false;note=`${MAX} games is the most that can be ticked.`;render();return}
      t.checked?ticked.add(id):ticked.delete(id);
      if(!ticked.size)ready=false;
      send();render();
    }
  }

  const hrs=s=>!s?'none':s<3600?Math.max(1,Math.round(s/60))+' m':(s<36000?(s/3600).toFixed(1):Math.round(s/3600).toLocaleString('en-US'))+' h';
  const who=id=>V.players.find(p=>p.id===id);
  // hours side by side, most first
  function versus(g){
    const rows=Object.entries(g.secs).map(([id,s])=>({id:+id,s})).sort((a,b)=>b.s-a.s);
    const top=rows[0]?.s||0;
    return `<ul class="tg-versus">${rows.map(r=>`<li class="${top&&r.s===top?'top':''}"><span>${esc(who(r.id)?.name)}${r.id===V.you?' (you)':''}</span><i style="--w:${top?Math.round(r.s/top*100):0}%"></i><b>${hrs(r.s)}</b></li>`).join('')}</ul>`;
  }
  const sw=(a,on,label)=>`<div class="tg-switch"><span>${label}</span><button class="sw${on?' on':''}" role="switch" aria-checked="${on}" aria-label="${label}" data-tg="${a}"></button></div>`;

  // the frame is redrawn only when the screen changes, so typing and scrolling are kept
  function render(){
    if(!el)return;
    const panel=el.firstElementChild, screen=V?'group':'start';
    if(drawn!==screen){
      drawn=screen;
      tableOff();
      panel.innerHTML=`<div class="tg-head"><h3>Play together</h3><button class="round small" data-tg="close" aria-label="Close">${X}</button></div>`+(V
        ?`<div class="tg-bar"></div><div class="tg-stage"><div class="tg-table"></div><button class="pill tg-cust" data-tg="custom">Customise</button></div><div class="tg-cols"><section class="tg-mine"><h4>Your games</h4><input class="tg-input" data-tg-filter placeholder="Filter" aria-label="Filter your games" spellcheck="false" value="${esc(filter)}"><div class="tg-all"></div><div class="tg-list"></div><div class="tg-ready"></div></section><section class="tg-group"></section></div><p class="tg-note" role="status"></p><div class="tg-foot"></div>`
        :`<p class="tg-lead">Friends join with a code. Everyone ticks games, and one you all have is picked at random. Others see your name, the games you tick and your hours in them.</p>
          <label class="tg-label">Your name<input class="tg-input" data-tg-name maxlength="24" spellcheck="false" value="${esc(store.get('name')??D.name())}"></label>
          <div class="tg-enter"><button class="pill go" data-tg="create">Create group</button><span>or</span><input class="tg-input tg-code" data-tg-code maxlength="12" placeholder="Code" aria-label="Group code" autocomplete="off" spellcheck="false"><button class="pill" data-tg="join">Join</button></div><p class="tg-note" role="status"></p>`);
      if(V)games();
    }
    panel.querySelector('.tg-note').textContent=busy?'Connecting…':note;
    if(!V){panel.querySelectorAll('[data-tg=create],[data-tg=join]').forEach(b=>b.disabled=busy);return}
    const lobby=V.phase==='lobby', code=V.code.slice(0,4)+'-'+V.code.slice(4);
    panel.querySelector('.tg-bar').innerHTML=`<button class="tg-codeshow" data-tg="copy" title="Copy the code">${esc(code)}</button><ul class="tg-players">${V.players.map(p=>`<li class="${p.ready?'ready':''}${p.here?'':' gone'}"><b>${esc(p.name)}</b><small>${[p.id===V.you?'you':'',p.host?'host':'',!p.here?'left':p.ready?'ready':'choosing'].filter(Boolean).join(' · ')}</small></li>`).join('')}</ul>`;
    panel.querySelector('.tg-all').innerHTML=sw('all',all,'Show all games');
    panel.querySelector('.tg-ready').innerHTML=`<span>${ticked.size} ticked</span><button class="pill${ready?' on':''}" data-tg="ready" ${!lobby||!ticked.size?'disabled':''}>${ready?'Ready ✓':'I’m ready'}</button>`;
    panel.querySelectorAll('[data-tg-game]').forEach(c=>c.disabled=!lobby);
    panel.querySelector('.tg-group').innerHTML=(V.pick?pickHTML():'')+sharedHTML(lobby);
    panel.querySelector('.tg-foot').innerHTML=sw('auto',store.get('auto')==='1','Automatically launch chosen game')+`<button class="pill" data-tg="leave">${V.host?'Close group':'Leave group'}</button>`;
    tableSync();
  }
  function games(){
    const box=el?.querySelector('.tg-list');
    if(!box)return;
    const list=D.games().filter(g=>g.avail!==false).map(g=>{
      const about=`${g.genres||''}|${g.tags||''}|${g.cols||''}`;
      return{g,many:MANY.test(about)?1:ONE.test(about)?-1:0};
    }).filter(x=>(all||x.many>=0||ticked.has(x.g.id))&&x.g.title.toLowerCase().includes(filter))
      .sort((a,b)=>b.many-a.many||a.g.title.localeCompare(b.g.title));
    const lobby=V.phase==='lobby';
    box.innerHTML=list.map(({g,many})=>`<label><input type="checkbox" data-tg-game="${g.id}"${ticked.has(g.id)?' checked':''}${lobby?'':' disabled'}><span>${esc(g.title)}<small>${many>0?'multiplayer':many<0?'single player':'multiplayer not known'}</small></span><em>${hrs(g.secs)}</em></label>`).join('')
      ||'<p class="note">No games match.</p>';
  }
  function pickHTML(){
    const p=V.pick, mine=p.game.mine!=null&&D.games().find(x=>x.id===p.game.mine);
    const host=V.host?(V.phase==='picked'?'<button class="pill" data-tg="reroll">Reroll</button><button class="pill" data-tg="lock">Lock it in</button>':'')+'<button class="pill" data-tg="back">Choose again</button>':'';
    return `<article class="tg-pick ${V.phase}">${mine&&D.cover?`<div class="tg-cover">${D.cover(mine)}</div>`:''}<div><small>${V.phase==='locked'?'Chosen':`Pick ${p.index} of ${p.total}`}</small><h4>${esc(p.game.title)}</h4>${versus(p.game)}<div class="tg-acts">${mine?'<button class="pill go" data-tg="play">Play</button>':''}${host}</div></div></article>`;
  }
  function sharedHTML(lobby){
    const n=V.shared.length, waiting=V.players.filter(p=>p.here&&!p.ready).length;
    const head=`<h4>${n?`${n} game${n===1?'':'s'} you all ticked`:'Games you all ticked'}</h4>`;
    const start=!lobby?'':V.host
      ?`<div class="tg-acts"><button class="pill go" data-tg="start"${n?'':' disabled'}>Pick a game</button>${waiting?`<span>${waiting} still choosing, left out if you start now</span>`:''}</div>`
      :'<p class="note">The host starts the pick.</p>';
    const body=n?`<ul class="tg-shared">${V.shared.map(g=>`<li><b>${esc(g.title)}</b>${versus(g)}</li>`).join('')}</ul>`
      :`<p class="note">${V.players.some(p=>p.ready)?'Nothing in common yet.':'Tick games and say when you are ready.'}</p>`;
    return head+start+body;
  }

  return{init,set,open,close,isOpen,state:()=>V};
})();
