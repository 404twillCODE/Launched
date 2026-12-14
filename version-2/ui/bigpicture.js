'use strict';
/* Big Picture: a full-screen view for the couch, driven by a controller or the keyboard.
   It builds its own layer over the app when it opens and takes all of it away when it
   closes: while shut it has no elements, no listeners, no timers and reads no controller.

   BigPicture.init(deps) once, then open(), close(), toggle(), isOpen(), refresh(), pad(name).
   deps (all functions):
     games()        the visible games (the same objects Home uses)
     art(kind,g)    artwork URL: 'c' cover, 'b' backdrop, 'l' logo
     play(g)        start a game
     favorite(g)    flip g.fav (the app saves it and says so)
     fullscreen(on) make the window full screen or not; may return a promise
     setting(k)     read a setting ('bp_pad')
     calm()         true when motion should be kept to a minimum
   optional:
     plat(g)        platform name for a game
     hush(r,on)     pause the app's ambient motion while Big Picture covers it
     onOpen()       called first when Big Picture opens (close menus, search, sheets)
     onClose()      called after Big Picture has closed
*/
const BigPicture=(()=>{
  // standard Gamepad API layout
  const B={A:0,B:1,X:2,Y:3,LB:4,RB:5,LT:6,RT:7,BACK:8,START:9,UP:12,DOWN:13,LEFT:14,RIGHT:15};
  const REPEAT_FIRST=380,REPEAT_NEXT=110,JUMP=6;
  const esc=s=>String(s??'').replace(/[&<>"]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));
  const svg=p=>`<svg viewBox="0 0 24 24" aria-hidden="true">${p}</svg>`;
  const IC={
    play:svg('<path d="M7 4v16l13-8z"/>'),
    heart:svg('<path d="M12 20s-8-4.6-8-10.5C4 6.5 6 5 8.2 5c1.6 0 3 .9 3.8 2.3C12.8 5.9 14.2 5 15.8 5 18 5 20 6.5 20 9.5 20 15.4 12 20 12 20z"/>'),
    x:svg('<path d="m5 5 14 14M19 5 5 19"/>'),
    pad:svg('<path d="M7 8h10a4 4 0 0 1 3.9 3.1l.9 4.3a2.4 2.4 0 0 1-4.1 2.1L15.5 15h-7l-2.2 2.5a2.4 2.4 0 0 1-4.1-2.1l.9-4.3A4 4 0 0 1 7 8z"/><path d="M8 10.5v3M6.5 12h3"/><circle cx="15.5" cy="11" r=".6"/><circle cx="17" cy="13" r=".6"/>'),
    lr:svg('<path d="M9 7l-5 5 5 5M15 7l5 5-5 5"/>'),
    ud:svg('<path d="M7 9l5-5 5 5M7 15l5 5 5-5"/>')
  };
  const MARK='<svg viewBox="30 40 200 175" aria-hidden="true"><path d="M105 144h108q8 0 2 7l-34 44q-3 4-10 4H87z" fill="#6ea8ff"/><path d="M105 57h43q8 0 4 8L87 199H44q-8 0-4-8l58-127q3-7 7-7z" fill="#f3f5fb"/></svg>';
  const TINT=['rgba(110,168,255,.38)','rgba(183,139,255,.36)','rgba(94,234,212,.3)'];

  const byTitle=(a,b)=>a.title.localeCompare(b.title,undefined,{sensitivity:'base'});
  // what can be started: hidden games never reach here; games whose files are missing are left out
  const playable=()=>(D.games()||[]).filter(g=>g&&g.avail!==false);
  const SHELVES=[
    ['recent','Recent',l=>l.slice().sort((a,b)=>(b.last||0)-(a.last||0)||byTitle(a,b))],
    ['fav','Favorites',l=>l.filter(g=>g.fav).sort(byTitle)],
    ['most','Most played',l=>l.filter(g=>g.secs>0).sort((a,b)=>b.secs-a.secs)],
    ['fresh','Never played',l=>l.filter(g=>!g.secs&&!g.last).sort(byTitle)],
    ['az','A to Z',l=>l.slice().sort(byTitle)]
  ];

  /* ---------- words and numbers ---------- */
  const hours=s=>Math.floor(s/3600).toLocaleString('en-US');
  const played=s=>!s?'Not played yet':s<3600?Math.max(1,Math.round(s/60))+' m':hours(s)+' h '+Math.floor(s%3600/60)+' m';
  const lastPlayed=g=>{
    if(!g.last)return 'Never';
    const d=Math.floor((Date.now()/1000-g.last)/86400);
    return d<1?'Today':d<2?'Yesterday':d<30?d+' days ago':d<60?'Last month':d<365?Math.round(d/30)+' months ago':new Date(g.last*1000).toLocaleDateString('en-GB',{month:'short',year:'numeric'});
  };
  const size=n=>!n?'–':n>=1099511627776?(n/1099511627776).toFixed(1)+' TB':n>=1073741824?Math.round(n/1073741824)+' GB':Math.max(1,Math.round(n/1048576))+' MB';
  const plat=g=>(D.plat&&D.plat(g))||g.platform||'';

  /* ---------- state: everything below exists only while open ---------- */
  let D=null, el=null, S=null;
  const q=s=>el.querySelector(s);
  const motion=(node,from,opts)=>{if(node&&!D.calm())node.animate([{opacity:1,transform:'none',...from},{opacity:1,transform:'none'}],{duration:520,easing:'cubic-bezier(.16,1,.3,1)',fill:'backwards',...opts})};

  function init(deps){D=deps}
  const isOpen=()=>!!S;
  const toggle=()=>S?close():open();

  function open(){
    if(S||!D)return;
    D.onOpen?.();
    S={shelves:[],shelf:0,sel:0,nodes:new Map(),lo:0,hi:-1,geo:null,timers:new Set(),slow:0,
       prev:null,held:{},pads:0,padMode:false,bgWant:null,launching:0,back:document.activeElement};
    shelves();
    const first=S.shelves.findIndex(s=>s[2].length);S.shelf=Math.max(0,first);
    el=document.createElement('div');
    el.id='bp';el.tabIndex=-1;el.setAttribute('role','dialog');el.setAttribute('aria-modal','true');el.setAttribute('aria-label','Big Picture');
    el.innerHTML=`<div class="bp-bg"></div><div class="bp-veil"></div>
<div class="bp-top"><div class="bp-brand">${MARK}<em>Launched</em><span>Big Picture</span></div><i class="bp-grow"></i><span class="bp-padon" hidden title="Controller connected">${IC.pad}</span><time class="bp-clock"></time><button class="bp-round" data-bp="exit" aria-label="Exit Big Picture">${IC.x}</button></div>
<section class="bp-hero"><div class="bp-title"></div><div class="bp-meta"></div><div class="bp-acts"><button class="bp-play" data-bp="play"></button><button class="bp-round bp-heart" data-bp="fav" aria-label="Favorite">${IC.heart}</button></div><dl class="bp-facts"></dl></section>
<div class="bp-shelves"><div class="bp-tabs" role="tablist"></div></div>
<div class="bp-rail"><div class="bp-track"></div><p class="bp-none" hidden></p></div>
<div class="bp-hints">${hints()}</div>`;
    document.body.append(el);
    document.documentElement.classList.add('bp-on');
    D.hush?.('bp',true);
    try{Promise.resolve(D.fullscreen(true)).catch(()=>{})}catch{}
    for(const [t,f,o] of LISTEN)(t==='keydown'||t==='resize'||t==='blur'||t==='focus'||t.startsWith('gamepad')?window:t==='visibilitychange'?document:el).addEventListener(t,f,o);
    el.focus({preventScroll:true});
    measure();tabs();show(true);clock();
    if(!D.calm()){
      el.animate([{opacity:0},{opacity:1}],{duration:360,easing:'ease-out'});
      [...el.querySelectorAll('.bp-top>*,.bp-hero>*,.bp-tabs>button,.bp-hints>span')].forEach((n,i)=>motion(n,{opacity:0,transform:'translateY(26px)'},{delay:80+i*28}));
      [...S.nodes.values()].slice(0,12).forEach((n,i)=>motion(n.firstElementChild,{opacity:0,transform:'translateY(80px) scale(.9)'},{delay:200+i*40,duration:700}));
    }
    listenPads();
  }

  function close(){
    if(!S)return;
    const node=el,back=S.back;
    for(const [t,f,o] of LISTEN)(t==='keydown'||t==='resize'||t==='blur'||t==='focus'||t.startsWith('gamepad')?window:t==='visibilitychange'?document:el).removeEventListener(t,f,o);
    stopPoll();
    for(const t of S.timers)clearTimeout(t);
    S=null;el=null;
    document.documentElement.classList.remove('bp-on');
    D.hush?.('bp',false);
    try{Promise.resolve(D.fullscreen(false)).catch(()=>{})}catch{}
    const gone=()=>{node.remove();D.onClose?.()};
    if(D.calm())gone();
    else{node.style.pointerEvents='none';node.animate([{opacity:1},{opacity:0}],{duration:220,easing:'ease-in',fill:'forwards'}).finished.then(gone,gone)}
    if(back&&back.isConnected&&back!==document.body)back.focus?.({preventScroll:true});
  }
  // a timer that dies with the view
  function later(f,ms){const t=setTimeout(()=>{S?.timers.delete(t);if(S)f()},ms);S.timers.add(t);return t}

  /* ---------- shelves ---------- */
  function shelves(){const all=playable();S.shelves=SHELVES.map(([k,l,f])=>[k,l,f(all)])}
  const items=()=>S.shelves[S.shelf][2];
  const cur=()=>items()[S.sel];
  function tabs(){
    const box=q('.bp-tabs');
    box.innerHTML=S.shelves.map(([k,l,list],i)=>`<button class="bp-tab${i===S.shelf?' on':''}" role="tab" aria-selected="${i===S.shelf}" data-bp-shelf="${i}"${list.length?'':' disabled'}>${esc(l)}<small>${list.length}</small></button>`).join('')+'<i class="bp-ink"></i>';
    ink(true);
  }
  function ink(instant){
    const on=q('.bp-tab.on'),line=q('.bp-ink');
    if(!on||!line)return;
    if(instant)line.style.transition='none';
    line.style.transform=`translateX(${on.offsetLeft}px) scaleX(${on.offsetWidth/100})`;
    if(instant){line.offsetWidth;line.style.transition=''}
  }
  function setShelf(i,dir){
    const n=S.shelves.length;
    if(dir){for(let k=1;k<=n;k++){const j=(S.shelf+dir*k+n*k)%n;if(S.shelves[j][2].length){i=j;break}}}
    if(i===S.shelf||!S.shelves[i]?.[2].length)return;
    const keep=cur();
    S.shelf=i;
    q('.bp-tabs').querySelectorAll('.bp-tab').forEach((t,j)=>{t.classList.toggle('on',j===i);t.setAttribute('aria-selected',j===i)});
    ink();
    // stay on the same game when the new shelf has it
    const at=keep?items().indexOf(keep):-1;S.sel=Math.max(0,at);
    deal();show();
  }

  /* ---------- the row of covers: only cards near the view exist ---------- */
  function measure(){
    const h=Math.round(Math.max(150,Math.min(innerHeight*.3,340))),w=Math.round(h*2/3),gap=Math.round(w*.13);
    S.geo={w,h,gap,step:w+gap,view:innerWidth};
    el.style.setProperty('--bp-w',w+'px');el.style.setProperty('--bp-h',h+'px');
  }
  function card(i){
    const g=items()[i],b=document.createElement('button');
    b.className='bp-card';b.dataset.bpI=i;b.setAttribute('aria-label',g.title);b.tabIndex=-1;
    // a fixed place on the track; only the track itself moves
    b.style.left=i*S.geo.step+'px';
    b.innerHTML=`<span class="bp-face">${g.cover?`<img src="${esc(D.art('c',g))}" alt="" decoding="async" draggable="false">`:''}<span class="bp-fall" style="--fc:${TINT[g.id%3]}"><em>${esc(g.title)}</em></span><i class="bp-ring"></i><b class="bp-fav"${g.fav?'':' hidden'}>${IC.heart}</b></span>`;
    return b;
  }
  function sync(lo,hi){
    const track=q('.bp-track');
    for(const [i,n] of S.nodes)if(i<lo||i>hi){n.remove();S.nodes.delete(i)}
    for(let i=lo;i<=hi;i++)if(!S.nodes.has(i)){const n=card(i);S.nodes.set(i,n);track.append(n)}
    S.lo=lo;S.hi=hi;
  }
  function place(instant){
    const list=items(),G=S.geo;
    if(!list.length)return;
    // the selected cover sits a little left of centre, leaving room to see what is coming
    const anchor=Math.round(G.view*.38-G.w/2);
    const x=anchor-S.sel*G.step;
    const span=Math.ceil(G.view/G.step)+2;
    const lo=Math.max(0,S.sel-span),hi=Math.min(list.length-1,S.sel+span);
    const track=q('.bp-track');
    if(instant){sync(lo,hi);track.style.transition='none';track.style.transform=`translate3d(${x}px,0,0)`;track.offsetWidth;track.style.transition=''}
    else{sync(Math.min(lo,S.lo),Math.max(hi,S.hi));track.style.transform=`translate3d(${x}px,0,0)`}
    clearTimeout(S.prune);S.prune=later(()=>sync(lo,hi),800);
  }
  function deal(){
    const track=q('.bp-track');
    track.textContent='';S.nodes.clear();S.lo=0;S.hi=-1;
    place(true);
    if(!D.calm())[...S.nodes.values()].filter(n=>+n.dataset.bpI>=S.sel).slice(0,9).forEach((n,i)=>motion(n.firstElementChild,{opacity:0,transform:'translateX(90px) scale(.92)'},{delay:i*35,duration:560}));
  }

  /* ---------- the selected game ---------- */
  function show(first){
    const list=items(),g=list[S.sel];
    q('.bp-none').hidden=!!g;q('.bp-hero').style.visibility=g?'':'hidden';
    if(!g){
      q('.bp-none').textContent=playable().length?'Nothing on this shelf.':'No games to play yet. Press B or Esc to go back.';
      q('.bp-track').textContent='';S.nodes.clear();backdrop(null);return;
    }
    if(first)place(true);else place();
    for(const [i,n] of S.nodes){const on=i===S.sel;n.classList.toggle('on',on);on?n.setAttribute('aria-current','true'):n.removeAttribute('aria-current')}
    const t=q('.bp-title');
    t.innerHTML=g.logo?`<img src="${esc(D.art('l',g))}" alt="${esc(g.title)}" draggable="false">`:`<h2>${esc(g.title)}</h2>`;
    q('.bp-meta').innerHTML=[plat(g),g.fav?'Favorite':'',(g.genres||'').split('|')[0]].filter(Boolean).map(s=>`<span>${esc(s)}</span>`).join('');
    heart(g);playLabel(g);
    q('.bp-facts').innerHTML=[['Play time',played(g.secs)],['Last played',lastPlayed(g)],['Install size',size(g.size)],['Platform',plat(g)||'–']]
      .map(([k,v])=>`<div><dt>${k}</dt><dd>${esc(v)}</dd></div>`).join('');
    if(!first){
      motion(t.firstElementChild,{opacity:0,transform:'translateX(-28px)'},{duration:420});
      [...q('.bp-meta').children,...q('.bp-facts').children].forEach((n,i)=>motion(n,{opacity:0,transform:'translateY(10px)'},{delay:30+i*25,duration:380}));
    }
    backdrop(g);
  }
  function heart(g){q('.bp-heart').classList.toggle('on',!!g.fav);const f=S.nodes.get(S.sel)?.querySelector('.bp-fav');if(f)f.hidden=!g.fav}
  function playLabel(g){const b=q('.bp-play');b.innerHTML=IC.play+(S.launching?'Starting…':g.secs?'Play':'Start playing');b.classList.toggle('busy',!!S.launching)}
  function select(i){
    const n=items().length;if(!n)return;
    i=Math.max(0,Math.min(n-1,i));
    if(i===S.sel){bump(i<=0?-1:1);return}
    S.sel=i;show();
  }
  // a small nudge at either end of the row instead of nothing at all
  function bump(d){const n=S.nodes.get(S.sel)?.firstElementChild;if(n)motion(n,{transform:`translateX(${d*14}px) scale(1.12)`},{duration:380})}

  /* ---------- backdrop: cross-fades, and waits until browsing pauses ---------- */
  function backdrop(g){
    clearTimeout(S.bgT);
    S.bgWant=g?g.id:null;
    if(!g)return;
    S.bgT=later(()=>paintBg(g),q('.bp-bg').children.length?170:0);
  }
  async function paintBg(g){
    const want=g.id,box=q('.bp-bg'),layer=document.createElement('div');
    let ok=false;
    if(g.bg||g.cover){const src=D.art('b',g),img=new Image();img.src=src;try{await img.decode();ok=true}catch{}
      if(!S||S.bgWant!==want)return;
      if(ok)layer.style.backgroundImage=`url("${src.replace(/"/g,'%22')}")`;}
    if(!ok)layer.style.background=`radial-gradient(90% 80% at 72% 18%,${TINT[g.id%3]},transparent 70%),#0a0c12`;
    box.append(layer);
    const tidy=()=>{while(layer.isConnected&&box.firstChild!==layer)box.firstChild.remove()};
    if(D.calm())return tidy();
    layer.animate([{opacity:0,transform:'scale(1.06)'},{opacity:1,transform:'scale(1)'}],{duration:700,easing:'cubic-bezier(.16,1,.3,1)'}).finished.then(tidy,tidy);
  }

  /* ---------- actions ---------- */
  function doPlay(){
    const g=cur();if(!g||S.launching)return;
    S.launching=1;playLabel(g);
    const b=q('.bp-play');if(!D.calm())b.animate([{transform:'scale(.92)'},{transform:'scale(1)'}],{duration:420,easing:'cubic-bezier(.16,1,.3,1)'});
    D.play(g);
    later(()=>{S.launching=0;const c=cur();if(c)playLabel(c)},2000);
  }
  function doFav(){
    const g=cur();if(!g)return;
    D.favorite(g);
    heart(g);
    q('.bp-meta').innerHTML=[plat(g),g.fav?'Favorite':'',(g.genres||'').split('|')[0]].filter(Boolean).map(s=>`<span>${esc(s)}</span>`).join('');
    // the favorites shelf only changes when it is next opened, so the row never jumps away
    const fav=S.shelves.findIndex(s=>s[0]==='fav');
    if(fav!==S.shelf){S.shelves[fav][2]=SHELVES[fav][2](playable());const t=q(`[data-bp-shelf="${fav}"]`);if(t){t.disabled=!S.shelves[fav][2].length;t.querySelector('small').textContent=S.shelves[fav][2].length}}
  }
  function surprise(){
    const n=items().length;if(n<2)return;
    let i;do{i=Math.floor(Math.random()*n)}while(i===S.sel);
    S.sel=i;deal();show();
  }
  function act(a){
    if(!S)return;
    flash(a);
    if(a==='exit'){close();return}
    if(a==='left')select(S.sel-1);
    else if(a==='right')select(S.sel+1);
    else if(a==='jumpl')select(S.sel-JUMP);
    else if(a==='jumpr')select(S.sel+JUMP);
    else if(a==='first')select(0);
    else if(a==='last')select(items().length-1);
    else if(a==='up')setShelf(0,-1);
    else if(a==='down')setShelf(0,1);
    else if(a==='play')doPlay();
    else if(a==='fav')doFav();
    else if(a==='random')surprise();
  }

  /* ---------- hints: controller glyphs once a controller is used, keys otherwise ---------- */
  const HINTS=[['lr',`<i class="bp-dpad">${IC.lr}</i>`,'<kbd>←</kbd><kbd>→</kbd>','Browse'],['ud',`<i class="bp-dpad">${IC.ud}</i>`,'<kbd>↑</kbd><kbd>↓</kbd>','Shelf'],
    ['jump','<i class="bp-bump">LB</i><i class="bp-bump">RB</i>','<kbd>PgUp</kbd><kbd>PgDn</kbd>','Jump'],['play','<i class="bp-btn a">A</i>','<kbd>Enter</kbd>','Play'],
    ['fav','<i class="bp-btn x">X</i>','<kbd>F</kbd>','Favorite'],['random','<i class="bp-btn y">Y</i>','<kbd>R</kbd>','Surprise me'],['exit','<i class="bp-btn b">B</i>','<kbd>Esc</kbd>','Back']];
  const hints=()=>HINTS.map(([k,pad,key,l])=>`<span data-bp-hint="${k}"><span class="bp-g">${pad}</span><span class="bp-k">${key}</span><label>${l}</label></span>`).join('');
  const HINT_OF={left:'lr',right:'lr',up:'ud',down:'ud',jumpl:'jump',jumpr:'jump',play:'play',fav:'fav',random:'random'};
  function flash(a){
    const h=el.querySelector(`[data-bp-hint="${HINT_OF[a]}"]`);
    if(!h||D.calm())return;
    h.animate([{transform:'translateY(2px) scale(.9)',opacity:.6},{transform:'none',opacity:1}],{duration:260,easing:'cubic-bezier(.16,1,.3,1)'});
  }
  function padMode(on){if(S.padMode===on)return;S.padMode=on;el.classList.toggle('bp-padmode',on)}

  /* ---------- keyboard and pointer ---------- */
  const KEYS={ArrowLeft:'left',ArrowRight:'right',ArrowUp:'up',ArrowDown:'down',PageUp:'jumpl',PageDown:'jumpr',Home:'first',End:'last',
    Enter:'play',' ':'play',f:'fav',F:'fav',r:'random',R:'random',Escape:'exit',Backspace:'exit',F10:'exit'};
  function onKey(e){
    // Big Picture owns the keyboard while it is open; the app underneath hears nothing
    e.stopImmediatePropagation();
    if(e.altKey||e.metaKey)return;
    e.preventDefault();
    if(e.ctrlKey||(e.shiftKey&&e.key==='F10'))return;
    const a=KEYS[e.key];if(!a)return;
    if(e.repeat&&['play','fav','random','exit'].includes(a))return;
    padMode(false);act(a);
  }
  function onClick(e){
    e.stopPropagation();
    const b=e.target.closest('button');if(!b||!el.contains(b))return;
    padMode(false);
    if(b.dataset.bp)act(b.dataset.bp);
    else if(b.dataset.bpShelf)setShelf(+b.dataset.bpShelf);
    else if(b.dataset.bpI!==undefined){const i=+b.dataset.bpI;i===S.sel?doPlay():select(i)}
  }
  let wheeled=0;
  function onWheel(e){
    e.stopPropagation();e.preventDefault();
    const t=performance.now();if(t-wheeled<90)return;wheeled=t;
    const d=Math.abs(e.deltaX)>Math.abs(e.deltaY)?e.deltaX:e.deltaY;
    if(d)select(S.sel+(d>0?1:-1));
  }
  const swallow=e=>{e.stopPropagation();if(e.type==='contextmenu')e.preventDefault()};
  function onResize(){if(!S)return;measure();ink(true);if(items().length)place(true)}
  function clock(){
    const c=q('.bp-clock'),d=new Date();
    c.textContent=d.toLocaleTimeString([], {hour:'2-digit',minute:'2-digit'});
    later(clock,60000-d.getSeconds()*1000-d.getMilliseconds()+50);
  }

  /* ---------- controllers: read only while open, in front and visible ---------- */
  function canPoll(){return S&&D.setting('bp_pad')!==false&&!document.hidden&&document.hasFocus()}
  function listenPads(){if(canPoll())startPoll()}
  function startPoll(){if(!S||S.slow)return;S.prev=null;tick()}
  function stopPoll(){if(!S)return;clearTimeout(S.slow);S.slow=0;S.held={}}
  function onFocusChange(){if(!S)return;canPoll()?startPoll():stopPoll()}
  function onPadChange(){if(!S)return;const n=pads().length;q('.bp-padon').hidden=!n;if(canPoll())startPoll()}
  function pads(){try{return [...(navigator.getGamepads?.()||[])].filter(p=>p&&p.connected)}catch{return []}}
  function tick(){
    S.slow=0;
    if(!canPoll())return;
    const list=pads();
    if(!!list.length!==!!S.pads){S.pads=list.length;q('.bp-padon').hidden=!list.length}
    const now={};
    for(const p of list){
      p.buttons.forEach((b,i)=>{if(b&&(b.pressed||b.value>.5))now[i]=1});
      const [x=0,y=0]=p.axes;
      if(x<-.55)now[B.LEFT]=1;else if(x>.55)now[B.RIGHT]=1;
      if(y<-.6)now[B.UP]=1;else if(y>.6)now[B.DOWN]=1;
    }
    // after coming back (from a game, say) buttons already held are not new presses
    const prev=S.prev;S.prev=now;
    if(prev)for(const k in now)if(!prev[k]){press(+k);if(!S)return}
    repeat(now);
    // a connected controller is read about 60 times a second; without one, four times is plenty
    if(!S||S.slow)return;
    S.slow=setTimeout(tick,list.length?16:250);
  }
  const PRESS={[B.LEFT]:'left',[B.RIGHT]:'right',[B.UP]:'up',[B.DOWN]:'down',[B.LB]:'jumpl',[B.RB]:'jumpr',[B.LT]:'up',[B.RT]:'down',
    [B.A]:'play',[B.X]:'fav',[B.Y]:'random',[B.B]:'exit',[B.START]:'exit',[B.BACK]:'exit'};
  const REPEATS=new Set([B.LEFT,B.RIGHT,B.UP,B.DOWN,B.LB,B.RB]);
  function press(i){
    const a=PRESS[i];if(!a||!S)return;
    padMode(true);
    if(REPEATS.has(i))S.held[i]=performance.now()+REPEAT_FIRST;
    act(a);
  }
  function repeat(now){
    if(!S)return;
    const t=performance.now();
    for(const k in S.held){
      if(!now[k]){delete S.held[k];continue}
      // up and down change shelves: one step per press
      if(+k===B.UP||+k===B.DOWN)continue;
      if(t>=S.held[k]){S.held[k]=t+REPEAT_NEXT;act(PRESS[k]);if(!S)return}
    }
  }

  const LISTEN=[['keydown',onKey,true],['click',onClick],['wheel',onWheel,{passive:false}],['contextmenu',swallow],['pointermove',swallow],['pointerout',swallow],
    ['resize',onResize],['blur',onFocusChange],['focus',onFocusChange],['visibilitychange',onFocusChange],['gamepadconnected',onPadChange],['gamepaddisconnected',onPadChange]];

  // the library changed underneath: rebuild, staying on the same shelf and game
  function refresh(){
    if(!S)return;
    const keep=cur();
    shelves();
    if(!items().length){const i=S.shelves.findIndex(s=>s[2].length);if(i>=0)S.shelf=i}
    const at=keep?items().findIndex(g=>g.id===keep.id):-1;
    S.sel=at>=0?at:Math.min(S.sel,Math.max(0,items().length-1));
    tabs();S.nodes.clear();q('.bp-track').textContent='';S.lo=0;S.hi=-1;show(true);
  }
  // presses reported by the app's own controller watch (the Guide and Start buttons)
  function pad(name){
    if(name==='guide'&&!S)open();
    // Start only counts while Launched is in front, never from inside a game
    else if(name==='start'&&!S&&D&&D.setting('bp_pad')!==false&&!document.hidden&&document.hasFocus())open();
  }
  return {init,open,close,toggle,isOpen,refresh,pad};
})();
