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
     motion(el,from,o) the app's own entrance animation
     backdrop(g)       the launcher's background art; null gives it back to the launcher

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
  let ticked=new Set(), ready=false, filter='', tab='many', sending=0, launched='', started='', rowKey='', peek=null, leaving=false;

  async function init(deps){
    if(D)return;
    let on=false;
    try{on=await deps.invoke('together_enabled')}catch{}
    if(!on)return;
    D=deps;
    button=document.createElement('button');
    button.className='round tg-button';button.setAttribute('aria-label','Play together');button.title='Play together';
    button.innerHTML=PEOPLE;
    button.addEventListener('click',e=>{e.stopPropagation();el?close():open()});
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
    if(V.phase!=='locked')return;
    // Play was pressed before the pick was locked: now there is nothing left to wait for
    if(started===pickKey())return finish();
    if(launched===pickKey())return;
    launched=pickKey();
    if(store.get('auto')==='1')play();
  }
  // one pick: a reroll or another round is a new one
  const pickKey=()=>V.code+':'+V.round+':'+V.n;
  function ended(why){
    const inRoom=mode()==='room';
    stop();
    note=leaving?'':why||'';
    tell();
    // the room has nothing left to show: back to the launcher, or to the menu to say why
    if(inRoom){close();if(note)open()}
    else render();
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
    V=null;ready=false;started='';ticked=new Set();filter='';tab='many';peek=null;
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
    // leaving on purpose needs no message
    leaving=true;
    // for the host this ends the group for everyone
    if(V?.host){try{await D.invoke('together_action',{action:'close'})}catch{}await new Promise(r=>setTimeout(r,300))}
    try{await D.invoke('together_leave')}catch{}
    ended('');
    leaving=false;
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
  async function play(){
    const id=V?.pick?.game.mine;
    const g=id!=null&&D.games().find(x=>x.id===id);
    if(!g)return;
    D.play(g);
    launched=pickKey(); // a lock that follows must not start it a second time
    // everyone who starts leaves, so the group closes with the last of them. The host's Play
    // locks the pick for the others; a guest waits for that, as the host may still reroll
    if(V.phase==='picked'&&!V.host){started=pickKey();return}
    if(V.phase==='picked'){try{await D.invoke('together_action',{action:'lock'})}catch{}}
    if(V)finish();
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
        window.Table.mount(slot,{selfId:V.you,onReroll:()=>act('reroll'),cover:g=>g.cover,get fov(){return innerHeight<850?18:15.8}});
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

  /* ---------- the drop-down and the room ---------- */
  // no group: a small menu under the button. In a group: the whole page is the table.
  const isOpen=()=>!!el;
  const mode=()=>el?.dataset.mode||'';
  function open(){
    if(!D||el)return;
    D.onOpen?.();
    el=document.createElement('div');
    el.id='tg';
    el.addEventListener('click',click);
    el.addEventListener('input',input);
    for(const t of ['wheel','contextmenu','dblclick','mousedown','pointerdown'])el.addEventListener(t,e=>e.stopPropagation());
    addEventListener('keydown',key,true);
    addEventListener('click',away,true);
    document.body.append(el);
    render();
    (el.querySelector('[data-tg-code]')||el.querySelector('button'))?.focus({preventScroll:true});
  }
  function close(){
    if(!el)return;
    removeEventListener('keydown',key,true);
    removeEventListener('click',away,true);
    tableOff();
    scene(false);
    el.remove();el=null;rowKey='';
    button?.focus({preventScroll:true});
  }
  // using the launcher's own header leaves the room (the window buttons just do their job)
  function away(e){
    if(el&&!el.contains(e.target)&&e.target.closest?.('header')&&!e.target.closest('.win,.tg-button'))close();
  }
  // the app's own shortcuts stay quiet while this is open
  function key(e){
    e.stopImmediatePropagation();
    if(e.key==='Escape'){e.preventDefault();if(custom){custom.close();custom=null}else close()}
    else if(e.key==='Enter'&&e.target.matches?.('[data-tg-code]')){e.preventDefault();enter(e.target.value)}
    else if((e.key==='ArrowLeft'||e.key==='ArrowRight')&&e.target.matches?.('.tg-tile')){
      e.preventDefault();
      (e.key==='ArrowLeft'?e.target.previousElementSibling:e.target.nextElementSibling)?.focus();
    }
    else if(e.key==='F5'||(e.ctrlKey&&e.key.toLowerCase()==='r'))e.preventDefault();
  }
  function click(e){
    e.stopPropagation();
    if(e.target===el&&mode()==='menu'){close();return}
    const t=e.target.closest('[data-tg-tile]');
    if(t){tick(+t.dataset.tgTile);return}
    const b=e.target.closest('[data-tg]');
    if(!b)return;
    const a=b.dataset.tg;
    if(a==='close')close();
    else if(a==='create')enter(null);
    else if(a==='join')enter(el.querySelector('[data-tg-code]').value);
    else if(a==='leave')leave();
    else if(a==='copy')navigator.clipboard?.writeText(V.code).then(()=>{note='Code copied.';render()},()=>{});
    else if(a==='ready'){ready=!ready&&ticked.size>0;send();render()}
    else if(a==='tab'){tab=b.dataset.tab;peek=null;render()}
    else if(a==='auto'){store.set('auto',store.get('auto')==='1'?'0':'1');render()}
    else if(a==='play')play();
    else if(a==='custom')customise();
    else act(a);
  }
  function input(e){
    if(e.target.matches('[data-tg-filter]')){filter=e.target.value.toLowerCase();row()}
  }
  function tick(id){
    if(V.phase!=='lobby')return;
    if(!ticked.has(id)&&ticked.size>=MAX){note=`${MAX} games is the most that can be ticked.`;render();return}
    ticked.has(id)?ticked.delete(id):ticked.add(id);
    if(!ticked.size)ready=false;
    note='';send();render();
  }

  const hrs=s=>!s?'none':s<3600?Math.max(1,Math.round(s/60))+' m':(s<36000?(s/3600).toFixed(1):Math.round(s/3600).toLocaleString('en-US'))+' h';
  const who=id=>V.players.find(p=>p.id===id);
  // hours side by side, most first
  function versus(g){
    const rows=Object.entries(g.secs).map(([id,s])=>({id:+id,s})).sort((a,b)=>b.s-a.s);
    const top=rows[0]?.s||0;
    return `<ul class="tg-versus">${rows.map(r=>`<li class="${top&&r.s===top?'lead':''}"><span>${esc(who(r.id)?.name)}${r.id===V.you?' (you)':''}</span><i style="--w:${top?Math.round(r.s/top*100):0}%"></i><b>${hrs(r.s)}</b></li>`).join('')}</ul>`;
  }
  const sw=(a,on,label)=>`<div class="tg-switch"><span>${label}</span><button class="sw${on?' on':''}" role="switch" aria-checked="${on}" aria-label="${label}" data-tg="${a}"></button></div>`;

  // each screen's frame is built once, so typing and scrolling are kept
  function render(){
    if(!el)return;
    const screen=V?'room':'menu';
    if(mode()!==screen){
      tableOff();rowKey='';
      el.dataset.mode=screen;
      scene(!!V);
      el.innerHTML=V
        ?`<div class="tg-top" data-tauri-drag-region><h2>Play together</h2><div class="tg-bar"></div><div class="tg-end"><button class="pill" data-tg="custom">Customise</button><button class="pill" data-tg="leave"></button><button class="round" data-tg="close" aria-label="Back to the launcher" title="Back to the launcher">${X}</button></div></div>
          <div class="tg-stage"><div class="tg-table"></div><aside class="tg-invite"></aside><aside class="tg-side"></aside></div>
          <div class="tg-shelfbar"><div class="tg-tabs" role="tablist"></div><input class="tg-input" data-tg-filter placeholder="Filter" aria-label="Filter your games" spellcheck="false" value="${esc(filter)}"><p class="tg-note" role="status"></p><div class="tg-go"></div></div>
          <div class="tg-row"></div>
          <div class="tg-foot"></div>`
        :`<div class="tg-menu" role="dialog" aria-label="Play together"><h4>Play together</h4><p>Friends join with a code, everyone ticks games, and one you all have is picked. They see your name, ticked games and hours in them.</p>
          <label class="tg-label">Your name<input class="tg-input" data-tg-name maxlength="24" spellcheck="false" value="${esc(store.get('name')??D.name())}"></label>
          <button class="pill go" data-tg="create">Create group</button>
          <div class="tg-enter"><input class="tg-input tg-code" data-tg-code maxlength="12" placeholder="Code" aria-label="Group code" autocomplete="off" spellcheck="false"><button class="pill" data-tg="join">Join</button></div><p class="tg-note" role="status"></p></div>`;
      if(V){
        const list=el.querySelector('.tg-row');
        list.addEventListener('wheel',e=>{e.preventDefault();list.scrollLeft+=e.deltaY+e.deltaX},{passive:false});
        const look=e=>{const t=e.target.closest('[data-tg-tile]');if(t&&peek!==+t.dataset.tgTile){peek=+t.dataset.tgTile;side();art()}};
        list.addEventListener('pointerover',look);list.addEventListener('focusin',look);
        list.addEventListener('pointerleave',()=>{peek=null;side();art()});
        D.motion?.(el,{opacity:0,transform:'translateY(18px)'},{duration:600});
      }else{
        // hung under the button, growing out of it
        const menu=el.firstElementChild,r=button.getBoundingClientRect();
        menu.style.top=r.bottom+10+'px';menu.style.right=Math.max(12,innerWidth-r.right-40)+'px';
        D.motion?.(menu,{opacity:0,transform:'translateY(-10px) scale(.94)'},{duration:520});
      }
    }
    el.querySelector('.tg-note').textContent=busy?'Connecting…':note;
    if(!V){el.querySelectorAll('[data-tg=create],[data-tg=join]').forEach(b=>b.disabled=busy);return}
    const lobby=V.phase==='lobby', code=V.code.slice(0,4)+'-'+V.code.slice(4);
    el.querySelector('.tg-bar').innerHTML=`<button class="tg-codeshow" data-tg="copy" title="Copy the code">${esc(code)}</button><ul class="tg-players">${V.players.map(p=>`<li class="${p.ready?'ready':''}${p.here?'':' gone'}"><b>${esc(p.name)}</b><small>${[p.id===V.you?'you':'',p.host?'host':'',!p.here?'left':p.ready?'ready':'choosing'].filter(Boolean).join(' · ')}</small></li>`).join('')}</ul>`;
    el.querySelector('[data-tg=leave]').textContent=V.host?'Close group':'Leave group';
    el.querySelector('.tg-tabs').innerHTML=[['many','Multiplayer'],['all','All games'],['shared',`You all have (${V.shared.length})`]].map(([id,label])=>`<button class="tg-tab${tab===id?' on':''}" role="tab" aria-selected="${tab===id}" data-tg="tab" data-tab="${id}">${label}</button>`).join('');
    const waiting=V.players.filter(p=>p.here&&!p.ready).length;
    el.querySelector('.tg-go').innerHTML=`<span>${ticked.size} ticked</span><button class="pill${ready?' on':' go'}" data-tg="ready" ${!lobby||!ticked.size?'disabled':''}>${ready?'Ready ✓':'I’m ready'}</button>`
      +(V.host&&lobby?`<button class="pill${ready?' go':''}" data-tg="start"${V.shared.length?'':' disabled'}>Pick a game</button>`:'');
    el.querySelector('.tg-foot').innerHTML=sw('auto',store.get('auto')==='1','Automatically launch chosen game')
      +`<span>${!lobby?'':!V.host?'The host starts the pick.':waiting&&V.shared.length?`${waiting} still choosing, left out if you pick now`:''}</span>`;
    row();side();invite();art();tableSync();
  }
  // in the room the launcher's pages step aside and its artwork shows the game in question
  function scene(on){
    const was=document.body.classList.contains('tg-inroom');
    document.body.classList.toggle('tg-inroom',on);
    if(was&&!on)D.backdrop?.(null);
  }
  function art(){
    if(!V)return;
    const id=peek??V.pick?.game.mine??V.shared.find(g=>g.mine!=null)?.mine??[...ticked].pop();
    const g=D.games().find(x=>x.id===id)??D.games().filter(x=>x.bg).sort((a,b)=>(b.secs||0)-(a.secs||0))[0];
    if(g)D.backdrop?.(g);
  }
  // alone at the table: the code, large, where the empty half of the screen was
  function invite(){
    const box=el?.querySelector('.tg-invite');
    if(!box||!V)return;
    box.hidden=V.players.filter(p=>p.here).length>1;
    const html=`<small>Invite your friends</small><b>${esc(V.code.slice(0,4)+'-'+V.code.slice(4))}</b><p>Send them this code. They click the people button next to Search and type it in.</p><button class="pill go" data-tg="copy">Copy the code</button>`;
    if(box.innerHTML!==html)box.innerHTML=html;
  }
  function mine(){
    return D.games().filter(g=>g.avail!==false).map(g=>{
      const about=`${g.genres||''}|${g.tags||''}|${g.cols||''}`;
      return{g,many:MANY.test(about)?1:ONE.test(about)?-1:0};
    });
  }
  // the row of covers, rebuilt only when what it lists changes; ticking just marks a cover
  function row(){
    const box=el?.querySelector('.tg-row');
    if(!box||!V)return;
    const shared=new Set(V.shared.map(g=>g.mine).filter(id=>id!=null));
    const key=[tab,filter,tab==='shared'?[...shared].join():D.games().length].join('|');
    if(key!==rowKey){
      rowKey=key;
      const list=mine().filter(x=>(tab==='shared'?shared.has(x.g.id):tab==='all'||x.many>=0||ticked.has(x.g.id))&&x.g.title.toLowerCase().includes(filter))
        .sort((a,b)=>b.many-a.many||(b.g.secs||0)-(a.g.secs||0)||a.g.title.localeCompare(b.g.title));
      box.innerHTML=list.map(({g})=>`<button class="tg-tile" data-tg-tile="${g.id}" aria-label="${esc(g.title)}" title="${esc(g.title)}"><span class="face">${D.cover?D.cover(g):`<b>${esc(g.title)}</b>`}</span><i></i></button>`).join('')
        ||`<p class="note">${tab!=='shared'?'No games match.':V.players.some(p=>p.ready)?'Nothing in common yet.':'Tick games and say when you are ready.'}</p>`;
      box.scrollLeft=0;
    }
    box.classList.toggle('locked',V.phase!=='lobby');
    box.querySelectorAll('[data-tg-tile]').forEach(t=>{const on=ticked.has(+t.dataset.tgTile);t.classList.toggle('on',on);t.setAttribute('aria-pressed',on)});
  }
  // beside the table: the pick, or the hours for the cover being looked at
  function side(){
    const box=el?.querySelector('.tg-side');
    if(!box||!V)return;
    let html='';
    if(peek!=null&&V.phase==='lobby'){
      const g=D.games().find(x=>x.id===peek), both=V.shared.find(x=>x.mine===peek);
      if(g)html=`<small>${both?'You all have it':ticked.has(g.id)?'Ticked':'Click to tick'}</small><h4>${esc(g.title)}</h4>${both?versus(both):`<p class="note">Your hours: ${hrs(g.secs)}</p>`}`;
    }
    if(!html&&V.pick){
      const p=V.pick, has=p.game.mine!=null&&D.games().some(x=>x.id===p.game.mine);
      const host=V.host?(V.phase==='picked'?'<button class="pill" data-tg="reroll">Reroll</button><button class="pill" data-tg="lock">Lock it in</button>':'')+'<button class="pill" data-tg="back">Choose again</button>':'';
      html=`<small>${V.phase==='locked'?'Chosen':`Pick ${p.index} of ${p.total}`}</small><h4>${esc(p.game.title)}</h4>${versus(p.game)}<div class="tg-acts">${has?'<button class="pill go" data-tg="play">Play</button>':''}${host}</div>`;
    }
    box.hidden=!html;
    if(box.innerHTML!==html)box.innerHTML=html;
  }

  return{init,set,open,close,isOpen,state:()=>V};
})();
