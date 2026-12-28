'use strict';
const TAURI=window.__TAURI__;
const invoke=(cmd,args)=>TAURI?TAURI.core.invoke(cmd,args):Promise.reject('Launched is not running');
const ART='http://art.localhost/';
const $=s=>document.querySelector(s), $$=s=>[...document.querySelectorAll(s)];
const esc=s=>String(s??'').replace(/[&<>"]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));
const sysCalm=matchMedia('(prefers-reduced-motion:reduce)').matches;
let calm=sysCalm;
const OUT='cubic-bezier(.16,1,.3,1)';
const SPRING=CSS.supports('animation-timing-function','linear(0,1)')?getComputedStyle(document.documentElement).getPropertyValue('--spring').trim():OUT;
// run an entrance or swap animation; skipped when the system or the user asks for less motion
function motion(el,from,opts){
  if(!el||calm)return;
  const to={opacity:1,transform:'none'};if('filter' in from)to.filter='none';
  el.animate([{...to,...from},to],{duration:700,easing:SPRING,fill:'backwards',...opts});
}

const I=p=>`<svg viewBox="0 0 24 24">${p}</svg>`;
const arrow=d=>I(`<path d="${d}"/>`);
const IC={search:I('<circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/>'),set:I('<path d="M4 7h10M18 7h2M4 17h2M10 17h10"/><circle cx="16" cy="7" r="2"/><circle cx="8" cy="17" r="2"/>'),
play:I('<path d="M7 4v16l13-8z"/>'),
heart:I('<path d="M12 20s-8-4.6-8-10.5C4 6.5 6 5 8.2 5c1.6 0 3 .9 3.8 2.3C12.8 5.9 14.2 5 15.8 5 18 5 20 6.5 20 9.5 20 15.4 12 20 12 20z"/>'),
more:I('<path d="M5 12h.01M12 12h.01M19 12h.01" stroke-width="3"/>'),clock:I('<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>'),lib:I('<path d="M5 4v16M10 4v16M15 5l4 15"/>'),
folder:I('<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>'),
trash:I('<path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"/>'),info:I('<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7.5h.01"/>'),
hide:I('<path d="M3 3l18 18M10.6 6.1A9.8 9.8 0 0 1 12 6c5 0 9 6 9 6a17 17 0 0 1-2.6 3.1M6.3 7.8C4.1 9.4 3 12 3 12s4 6 9 6c1.4 0 2.7-.4 3.8-1"/><path d="M9.9 10a3 3 0 0 0 4.2 4.2"/>'),
back:I('<path d="M15 5l-7 7 7 7"/>'),down:I('<path d="M6 9l6 6 6-6"/>'),plus:I('<path d="M12 5v14M5 12h14"/>'),
grid:I('<rect x="4" y="4" width="7" height="7" rx="1.5"/><rect x="13" y="4" width="7" height="7" rx="1.5"/><rect x="4" y="13" width="7" height="7" rx="1.5"/><rect x="13" y="13" width="7" height="7" rx="1.5"/>'),
list:I('<rect x="4" y="5" width="4" height="4" rx="1"/><rect x="4" y="15" width="4" height="4" rx="1"/><path d="M11 7h9M11 17h9"/>'),
rows:I('<path d="M4 6h16M4 10h16M4 14h16M4 18h16"/>'),
  disk:I('<ellipse cx="12" cy="6" rx="8" ry="3"/><path d="M4 6v12c0 1.7 3.6 3 8 3s8-1.3 8-3V6"/>'),up:I('<path d="M12 19V5M6 11l6-6 6 6"/>'),
  min:I('<path d="M5 12h14"/>'),max:I('<rect x="5" y="5" width="14" height="14"/>'),x:I('<path d="m5 5 14 14M19 5 5 19"/>')};
const MARK='<svg viewBox="30 40 200 175"><path d="M105 144h108q8 0 2 7l-34 44q-3 4-10 4H87z" fill="#6ea8ff"/><path d="M105 57h43q8 0 4 8L87 199H44q-8 0-4-8l58-127q3-7 7-7z" fill="#f3f5fb"/></svg>';

/* ---------- library ---------- */
let LIB={name:'',games:[]}, GAMES=[], HIDDEN=[], NAME='', ARTV='';
const byId=new Map();
const now=()=>Date.now()/1000;
const days=g=>g.last?(now()-g.last)/86400:Infinity;
const SHELVES={
  recent:['Jump back in',()=>GAMES.filter(g=>g.secs||g.last).sort((a,b)=>(b.last||0)-(a.last||0))],
  dust:['Dust one off',()=>GAMES.filter(g=>g.secs>=3600&&g.last&&days(g)>30).sort((a,b)=>b.secs-a.secs)],
  fresh:['Never played',()=>GAMES.filter(g=>!g.secs&&!g.last)],
  most:['Most played',()=>GAMES.filter(g=>g.secs).sort((a,b)=>b.secs-a.secs)],
  updates:['Updates',()=>UPD?UPD.pending.map(p=>byId.get(p.game)).filter(g=>g&&GAMES.includes(g)):[]]
};
// updates waiting, as last read from the launchers' own records
let UPD=null;
const shelfKeys=()=>Object.keys(SHELVES).filter(k=>k!=='updates'||SHELVES.updates[1]().length);
let shelf='recent', items=[], sel=0, spinning=false, view='home';

const hours=s=>Math.floor(s/3600).toLocaleString('en-US');
const hrs=s=>s<3600?(s?Math.round(s/60)+' m':'Not played yet'):hours(s)+' h '+Math.floor(s%3600/60)+' m';
const short=s=>s<3600?(s?Math.max(1,Math.round(s/60))+' m':'–'):(s<36000?(s/3600).toFixed(1).replace(/\.0$/,''):hours(s))+' h';
const ago=g=>{const d=Math.floor(days(g));return !g.last?'':d<1?'Played today':d<2?'Played yesterday':d<30?`Played ${d} days ago`:d<60?'Played last month':`Played ${Math.round(d/30)} months ago`};
const date=t=>t?new Date(t*1000).toLocaleDateString('en-GB',{day:'numeric',month:'short',year:'numeric'}):'';
const PLATFORMS={steam:'Steam',epic:'Epic Games',xbox:'Xbox',msstore:'Microsoft Store',battlenet:'Battle.net',ubisoft:'Ubisoft Connect',ea:'EA app',rockstar:'Rockstar',gog:'GOG',amazon:'Amazon Games',riot:'Riot',itch:'itch.io',standalone:'Standalone',emulator:'Emulator',manual:'Added manually'};
const plat=g=>PLATFORMS[g.platform]||g.platform;
const platName=p=>PLATFORMS[p]||p;
const bytes=n=>n>=1099511627776?(n/1099511627776).toFixed(1)+' TB':n>=1073741824?Math.round(n/1073741824)+' GB':Math.max(1,Math.round(n/1048576))+' MB';
const split=s=>(s||'').split('|').map(x=>x.trim()).filter(Boolean);
const plural=(n,w)=>`${n.toLocaleString('en-US')} ${w}${n===1?'':'s'}`;

/* ---------- artwork: resized and cached by the app, never full size in a tile ---------- */
const TINT=['rgba(110,168,255,.38)','rgba(183,139,255,.36)','rgba(94,234,212,.3)'];
// the user's own artwork adds its stamp, so a new picture is never served from the cache
const art=(k,g)=>ART+k+'/'+g.id+'?v='+ARTV+(g.av?'.'+g.av:'');
const fall=(g,label=true)=>`<span class="fall" style="--fc:${TINT[g.id%3]}">${label?`<em>${esc(g.title)}</em>`:''}</span>`;
const cover=(g,lazy,label)=>g.cover?`<img src="${art('c',g)}" alt="" decoding="async"${lazy?' loading="lazy"':''} data-g="${g.id}"${lazy&&!label?' data-mini':''}>`:fall(g,label??!lazy);
const haze=g=>`radial-gradient(90% 80% at 72% 18%,${TINT[g.id%3]},transparent 70%),var(--ink)`;
// artwork that turns out to be missing falls back quietly
document.addEventListener('error',e=>{
  const img=e.target;if(img.tagName!=='IMG')return;
  if(img.classList.contains('wide')){img.removeAttribute('src');return}
  const g=byId.get(+img.dataset.g);
  if(g){g.cover=false;img.outerHTML=fall(g,!('mini' in img.dataset));return}
  const t=img.closest('.title,.dtitle');
  if(t){const h=document.createElement('h2');h.textContent=img.alt;img.replaceWith(h)}
},true);

// Greeting lines carried over from the current app.
function greeting(h){
  if(h<5)return ['Still up, ','?','The house is quiet. Pick up where you left off.'];
  if(h<8)return ['Early start, ','.','The world is asleep. Your save file is not.'];
  if(h<12)return ['Good morning, ','.','Coffee first, then back into it.'];
  if(h<17)return ['Afternoon, ','.','A good window for a long session.'];
  if(h<21)return ['Evening, ','.','Golden hour. Time to disappear into a world.'];
  return ['Night shift, ','.','The day is done. The game is not.'];
}
// What the launcher says about whichever game is highlighted.
function remark(g){
  const h=g.secs/3600, d=days(g), any=a=>a[g.id%a.length];
  if(!g.secs&&!g.last)return any([`${g.title} has never been launched. Tonight could be the night.`,`Still shrink-wrapped. Give ${g.title} a shot?`,`You own it. Might as well meet it.`]);
  if(h>1000)return `${hours(g.secs)} hours. At this point you don't play ${g.title}, you live there.`;
  if(g.last&&d>120)return `It's been ${Math.round(d/30)} months. ${g.title} misses you.`;
  if(g.last&&d>30)return any([`${g.title} has been gathering dust. One more round?`,`Been a while. Do you still remember the controls?`]);
  if(h>100)return `${hours(g.secs)} hours in. An old friend.`;
  if(d<2)return `Right where you left off.`;
  if(h<2)return `You barely scratched it. Give it a real go.`;
  return any([`Good pick.`,`This one again? No complaints here.`,`Solid choice for tonight.`]);
}

/* ---------- ambient motion rests when the window is not being looked at ---------- */
const quiet=new Set();
function hush(reason,on){
  on?quiet.add(reason):quiet.delete(reason);
  document.documentElement.classList.toggle('still',quiet.size>0);
}
addEventListener('blur',()=>hush('blur',true));
addEventListener('focus',()=>hush('blur',false));
document.addEventListener('visibilitychange',()=>hush('hidden',document.hidden));
if(TAURI){
  TAURI.event.listen('focus',e=>hush('blur',!e.payload));
  TAURI.event.listen('minimized',e=>hush('min',!!e.payload));
  // started hidden in the tray before this page was listening
  TAURI.core.invoke('in_tray').then(h=>{if(h)hush('min',true)}).catch(()=>{});
}
// and after a while without any input, so an idle launcher costs nothing even in front
let idle;
function awake(){if(quiet.has('idle'))hush('idle',false);clearTimeout(idle);idle=setTimeout(()=>hush('idle',true),15000)}
for(const t of ['pointermove','pointerdown','keydown','wheel'])addEventListener(t,awake,{passive:true,capture:true});
awake();

/* ---------- liquid underline: stretches to the new tab, then lets go of the old one ---------- */
function ink(group,animate){
  if(!group)return;
  const line=group.querySelector(':scope>.ink'),on=group.querySelector(':scope>.on');
  if(!line||!on)return;
  const a=parseFloat(line.style.left)||on.offsetLeft,w=parseFloat(line.style.width)||on.offsetWidth;
  const b=on.offsetLeft,v=on.offsetWidth;
  line.style.left=b+'px';line.style.width=v+'px';
  if(!animate||calm)return;
  const lo=Math.min(a,b),hi=Math.max(a+w,b+v);
  line.animate([{left:a+'px',width:w+'px'},{left:lo+'px',width:hi-lo+'px',height:'2px',offset:.4},{left:b+'px',width:v+'px'}],{duration:540,easing:OUT});
}
const tabsHTML=(list,cur,attr)=>`<div class="tabs">${list.map(([k,l])=>`<button class="chip${k===cur?' on':''}" data-${attr}="${k}">${esc(l)}</button>`).join('')}<i class="ink"></i></div>`;
function pickTab(group,attr,k){
  group.querySelectorAll(':scope>.chip').forEach(c=>c.classList.toggle('on',c.dataset[attr]===k));ink(group,true);
}

/* ---------- backdrop ---------- */
let wanted,loading=null;
// How a picture covers the window. Wide art close to the window's shape fills it. Other wide
// art spans the width and fades out below; anything taller is shown whole at the right.
// Nothing is blurred.
function fit(img){
  const w=img.naturalWidth,h=img.naturalHeight;
  if(!w||!h)return 'fill';
  const vw=innerWidth,vh=innerHeight,ar=w/h,va=vw/vh;
  // filling the window may crop at most a fifth and enlarge at most a third
  const crop=1-Math.min(ar,va)/Math.max(ar,va),grow=Math.max(vw/w,vh/h);
  return crop<=.2&&grow<=1.34?'fill':'whole';
}
async function backdrop(g){
  if(wanted===g.id)return;wanted=g.id;
  // a picture still loading for a game already passed is dropped
  if(loading){loading.src='';loading=null}
  const layer=document.createElement('div');
  let shown=false;
  if(g.bg||g.cover){
    const src=art('b',g),img=new Image();img.decoding='async';img.src=src;loading=img;
    try{await img.decode();shown=true}catch{}
    if(loading===img)loading=null;
    if(wanted!==g.id)return;
    if(shown){
      if(fit(img)==='fill')layer.style.backgroundImage=`url(${src})`;
      else{
        const ar=img.naturalWidth/img.naturalHeight;
        // never a small picture stretched into a smear: those get the plain colour glow below
        const k=Math.min(1,innerHeight/img.naturalHeight),w=Math.round(img.naturalWidth*k),h=Math.round(img.naturalHeight*k);
        if(ar>=1.6?img.naturalWidth<900:h<innerHeight*.4)shown=false;
        else{
          layer.className='whole';
          // wide art spans the window, never under three quarters of its height, and fades into
          // the dark below (sized by CSS, so it follows the window); taller art sits at the right
          layer.innerHTML=ar>=1.6
            ?`<i class="sharp full" style="background-image:url(${src});width:max(100%,${(75*ar).toFixed(1)}vh);aspect-ratio:${ar.toFixed(4)}"></i>`
            :`<i class="sharp" style="background-image:url(${src});width:${w}px;height:${h}px;top:calc(50% - ${h/2}px)"></i>`;
        }
      }
    }
  }
  if(!shown)layer.style.background=haze(g);
  const world=$('#world'),first=!world.children.length;
  // never more than the picture going and the one arriving: older ones are let go at once
  while(world.children.length>1){world.firstChild.getAnimations().forEach(a=>a.cancel());world.firstChild.remove()}
  world.append(layer);
  const tidy=()=>{while(layer.isConnected&&world.firstChild!==layer)world.firstChild.remove()};
  if(calm)return tidy();
  if(first){motion(layer,{opacity:0,transform:'scale(1.08)'},{duration:1300,easing:OUT});return}
  // the new picture opens out of the selected cover: opacity and transform only, so the
  // compositor does the work
  const tile=view==='home'?$('.tile.on')?.getBoundingClientRect():null;
  const x=tile?tile.left+tile.width/2:innerWidth/2,y=tile?tile.top+tile.height/2:innerHeight/2;
  layer.style.transformOrigin=`${x}px ${y}px`;
  layer.animate([{opacity:0,transform:'scale(1.06)'},{opacity:1,transform:'none'}],
    {duration:650,easing:'cubic-bezier(.33,0,.2,1)'}).finished.then(tidy,()=>{});
}

/* ---------- the row of covers: only the tiles near the view exist in the page ---------- */
const R={lo:0,hi:-1,nodes:new Map(),x:-1,prune:0};
let G=null;
function measure(){
  const track=$('.track'),cs=getComputedStyle(track),h=$('.rail .probe').offsetHeight,gap=parseFloat(cs.columnGap)||13;
  G={h,gap,side:parseFloat(cs.paddingLeft)||0,narrow:h*.6667,wide:h*1.7778,step:h*.6667+gap,view:$('.rail').clientWidth};
}
function tile(i){
  const g=items[i],b=document.createElement('button');
  b.className='tile'+(i===sel?' on':'');b.dataset.i=i;b.setAttribute('aria-label',g.title);
  b.innerHTML=`<span class="face">${cover(g)}<img class="wide" alt="" decoding="async"${i===sel&&g.bg&&!spinning&&!rush?` src="${art('w',g)}"`:''}><b>${esc(g.title)}</b></span>`;
  return b;
}
function sync(lo,hi){
  const track=$('.track');
  for(const [i,el] of R.nodes)if(i<lo||i>hi){el.remove();R.nodes.delete(i)}
  let pad=track.querySelector('.pad');
  if(lo>0){
    if(!pad){pad=document.createElement('i');pad.className='pad';track.prepend(pad)}
    pad.style.width=lo*G.step-G.gap+'px';
  }else if(pad){pad.remove();pad=null}
  let prev=pad;
  for(let i=lo;i<=hi;i++){
    let el=R.nodes.get(i);
    if(!el){el=tile(i);R.nodes.set(i,el);prev?prev.after(el):track.prepend(el)}
    prev=el;
  }
  R.lo=lo;R.hi=hi;
}
function place(instant){
  if(!items.length||!G)return;
  // keep one cover to the left of the selection, but never scroll past the last cover
  const width=G.side*2+items.length*G.step-G.gap+G.wide-G.narrow;
  const x=Math.min(Math.max(0,sel-1)*G.step,Math.max(0,width-G.view));
  const jump=instant||R.x<0||Math.abs(x-R.x)>G.step*6;
  const first=Math.max(0,Math.floor((x-G.side)/G.step)-2),last=Math.min(items.length-1,Math.ceil((x+G.view-G.side)/G.step)+2);
  // while sliding, keep what is already on screen until the slide has finished
  jump||R.hi<0?sync(first,last):sync(Math.min(first,R.lo),Math.max(last,R.hi));
  const track=$('.track');
  if(jump){track.style.transition='none';track.style.transform=`translate3d(${-x}px,0,0)`;track.offsetWidth;track.style.transition=''}
  else track.style.transform=`translate3d(${-x}px,0,0)`;
  R.x=x;
  clearTimeout(R.prune);R.prune=setTimeout(()=>sync(first,last),900);
}

/* ---------- selected game ---------- */
let lastLine,typing;
function say(t,delay=0){
  if(t===lastLine)return;lastLine=t;
  const p=$('.sub');clearInterval(typing);clearTimeout(say.wait);
  if(calm){p.textContent=t;return}
  p.textContent='';
  say.wait=setTimeout(()=>{let n=0;typing=setInterval(()=>{n+=2;p.textContent=t.slice(0,n);if(n>=t.length)clearInterval(typing)},22)},delay);
}
function metaHTML(g){return `<span>${IC.lib}${esc(plat(g))}</span><span>${IC.clock}${hrs(g.secs)}</span>${ago(g)?`<span>${ago(g)}</span>`:''}`}
function titleHTML(g){return g.logo?`<img src="${art('l',g)}" alt="${esc(g.title)}" decoding="async">`:`<h2>${esc(g.title)}</h2>`}
// Moving the selection only moves the row; the artwork, title and figures follow once the
// selection has stayed put for a moment, so holding an arrow key stays smooth.
const SETTLE=120;
let settling=0,rush=false,lastMove=0;
function show(first){
  const g=items[sel];
  if(!g)return;
  const t0=performance.now();
  // a quick run of moves: the covers jump to their sizes instead of animating each step
  const quick=!first&&t0-lastMove<SETTLE+60;lastMove=t0;
  if(quick!==rush){rush=quick;$('.track').classList.toggle('rush',rush)}
  place();
  for(const [i,t] of R.nodes){
    const on=i===sel;t.classList.toggle('on',on);
    // a wide picture still loading for a cover already passed is dropped
    if(!on){const w=t.querySelector('.wide[src]');if(w&&!w.complete)w.removeAttribute('src')}
  }
  clearTimeout(settling);
  if(first)return settle(true);
  // while the dice roll, the name keeps up with the covers but no artwork is fetched
  if(spinning){const t=$('.title');t.dataset.g='';t.innerHTML=titleHTML(g);$('.meta').innerHTML=metaHTML(g);return}
  settling=setTimeout(settle,SETTLE);
}
function settle(first){
  const g=items[sel];
  if(!g)return;
  if(rush){rush=false;$('.track').classList.remove('rush')}
  if(!spinning&&g.bg){const w=R.nodes.get(sel)?.querySelector('.wide');if(w&&!w.getAttribute('src'))w.src=art('w',g)}
  // an open Play together room owns the background; a refresh here must not paint over it
  if(!spinning&&!document.body.classList.contains('tg-inroom'))backdrop(g);
  $('.play').innerHTML=IC.play+(g.secs?'Play':'Start playing');
  $('.heart').classList.toggle('on',g.fav);
  const title=$('.title');
  // the same game again (a refresh): the figures update without replaying the entrance
  if(title.dataset.g===String(g.id)&&!first){$('.meta').innerHTML=metaHTML(g);return}
  title.dataset.g=g.id;
  title.innerHTML=titleHTML(g);
  $('.meta').innerHTML=metaHTML(g);
  motion($('.title').firstElementChild,{opacity:0,transform:'perspective(800px) translateX(-34px) rotateY(48deg)'},{delay:first?560:0,duration:first?900:550});
  $$('.meta span').forEach((s,i)=>motion(s,{opacity:0,transform:'translateY(16px) scale(.7)'},{delay:(first?660:40)+i*45}));
  if(!spinning&&!first)say(shelf==='updates'&&pendingOf(g)?updateLine(g):remark(g));
}
function select(i){
  i=Math.max(0,Math.min(items.length-1,i));
  if(i===sel)return;sel=i;show();
}

/* ---------- shelves and covers ---------- */
function deal(delay){
  const track=$('.track');
  track.textContent='';R.nodes.clear();R.lo=0;R.hi=-1;R.x=-1;
  if(!items.length)return;
  measure();place(true);
  [...R.nodes.values()].slice(0,14).forEach((t,i)=>motion(t,{opacity:0,transform:'perspective(700px) translate3d(60px,90px,-120px) rotateY(-58deg) rotateZ(5deg)'},{delay:delay+i*48,duration:850}));
}
// swap the row without sliding back across the old one
function redeal(next){items=next;sel=0;deal(0)}
function shelfBar(){
  $('.shelves').innerHTML=`${tabsHTML(shelfKeys().map(k=>[k,SHELVES[k][0]]),shelf,'shelf')}${shelf==='updates'?'<button class="pill" data-act="updates">All updates</button>':''}<span class="grow"></span><button class="dice" data-act="random"><i class="die">${'<i></i>'.repeat(9)}</i><span>Surprise me</span></button>`;
  ink($('.shelves .tabs'));
}
function setShelf(k){
  if(k===shelf||spinning)return;
  const next=SHELVES[k][1]();
  if(!next.length){toast('Nothing in there right now');return}
  const bar=(k==='updates')!==(shelf==='updates');
  shelf=k;
  if(bar)shelfBar();else pickTab($('.shelves .tabs'),'shelf',k);
  redeal(next);show();
}

/* ---------- surprise me ---------- */
function surprise(){
  if(spinning||view!=='home')return;
  const pool=SHELVES[shelf][1]();
  if(!pool.length){toast('Nothing in there right now');return}
  const win=pool[Math.floor(Math.random()*pool.length)],target=pool.indexOf(win);
  spinning=true;$('.dice').classList.add('rolling');redeal(pool);
  const done=()=>{spinning=false;$('.dice').classList.remove('rolling');
    const at=items.indexOf(win);sel=at<0?Math.min(sel,items.length-1):at;show();clearTimeout(settling);settle();say(`Fate says ${win.title}. No takebacks. (Fine, some takebacks.)`);
    motion($('.tile.on .face'),{transform:'rotateY(14deg)'},{duration:850,fill:'none'})};
  if(calm)return done();
  let i=Math.max(0,target-14);sel=i;show();say('Rolling the dice…');
  // run up to the winner, slowing down as it gets close
  const step=()=>{
    if(i>=target||i>=items.length-1)return done();
    sel=++i;show();
    setTimeout(step,70+Math.pow(1-(target-i)/14,3)*250);
  };
  setTimeout(step,200);
}

/* ---------- where the hours went ---------- */
function stats(){
  const secs=GAMES.reduce((a,g)=>a+g.secs,0);
  const top=GAMES.filter(g=>g.secs).sort((a,b)=>b.secs-a.secs).slice(0,4).map(g=>[g.title,g.secs]);
  return {secs,top,installed:GAMES.length,platforms:new Set(GAMES.map(g=>g.platform)).size,size:GAMES.reduce((a,g)=>a+(g.size||0),0)};
}
const COLORS=['#6ea8ff','#b78bff','#5eead4','#f2a93b','#fb7185','#c6f432','#ff8a4c','#8c94aa'];
const rowHTML=(label,value,pct,color,extra='')=>`<div class="row"><span>${esc(label)}</span><b>${value}</b><em>${extra||Math.round(pct)+'%'}</em><i><u style="width:${pct}%;background:${color}"></u></i></div>`;
function hoursList(still){
  const el=$('.hoursbox');
  el.hidden=!GAMES.length;
  if(!GAMES.length)return;
  const S=stats();
  const rest=S.secs-S.top.reduce((a,t)=>a+t[1],0);
  const rows=S.secs?[...S.top,...(rest>0?[['All other games',rest]]:[])]:[];
  const pct=v=>S.secs?v/S.secs*100:0;
  el.innerHTML=`<div class="sum">${[[hours(S.secs),'Hours played'],[S.installed,'Games'],[S.platforms,'Platforms'],[bytes(S.size),'On disk']].map(([v,l])=>`<div><b>${v}</b><small>${l}</small></div>`).join('')}</div>
  ${rows.map((t,i)=>rowHTML(t[0],hours(t[1])+' h',pct(t[1]),COLORS[i===rows.length-1&&t[0]==='All other games'?7:i])).join('')}`;
  if(still)return;
  el.querySelectorAll('.sum div,.row').forEach((r,i)=>motion(r,{opacity:0,transform:'translateX(40px)'},{delay:480+i*70}));
  el.querySelectorAll('u').forEach((u,i)=>motion(u,{transform:'scaleX(0)'},{delay:700+i*90,duration:900,easing:OUT}));
}

/* ---------- actions ---------- */
let timer,launching=false;
function toast(t,ms=1700){const el=$('#toast');el.textContent=t;el.classList.add('show');clearTimeout(timer);timer=setTimeout(()=>el.classList.remove('show'),ms)}
// the game the buttons on screen refer to
const current=()=>view==='details'?DT.g:view==='home'?items[sel]:null;
function act(a,from){
  if(a==='random'){surprise();return}
  if(a==='updates'){openUpdates();return}
  if(a==='addgame'){addGame();return}
  if(a==='search'){if(!spinning)openSearch();return}
  if(a==='settings'){go('settings');return}
  if(a==='bigpicture'){if(bpOn()&&typeof BigPicture!=='undefined')BigPicture.open();return}
  if(a==='back'){goBack();return}
  if(spinning&&['play','fav','more'].includes(a))return;
  const g=current();
  if(!g)return;
  if(a==='fav')favorite(g);
  else if(a==='play')play(g);
  else if(a==='more'){const r=(from||$('.actions [data-act=more]')).getBoundingClientRect();openMenu(g,r.left,r.bottom+8,r)}
}
function favorite(g){
  const on=!g.fav,here=()=>items[sel]===g&&view==='home';g.fav=on;
  const mark=v=>{if(here())$('#home .heart').classList.toggle('on',v);if(view==='details'&&DT.g===g)$$('#page .heart').forEach(h=>h.classList.toggle('on',v))};
  mark(on);
  if(here())say(on?`${g.title} is a favorite now. Good taste.`:'Removed from favorites.');
  else toast(on?`${g.title} is a favorite now.`:`${g.title} was removed from favorites.`);
  if(view==='library')libResults();
  invoke('favorite',{id:g.id,on}).catch(e=>{g.fav=!on;mark(!on);toast(String(e),4000)});
}
function play(g,copy){
  if(launching)return;launching=true;
  toast('Launching '+g.title+'…');
  invoke('play',{id:g.id,copy:copy??null}).then(r=>{g.last=r.at;if(r.note)toast(r.note,6000);if(items[sel]===g&&view==='home')$('.meta').innerHTML=metaHTML(g)})
    .catch(e=>toast(String(e),5000)).finally(()=>setTimeout(()=>{launching=false},1500));
}

/* ---------- pop-up menus: the game menu and drop-down lists share one surface ---------- */
const M={g:null,back:null,pick:null};
const launchedOnly=g=>g.platform==='manual'||g.platform==='emulator';
function popup(html,label,x,y,from){
  closeMenu();M.back=document.activeElement;
  const el=$('#menu');
  el.innerHTML=html;el.setAttribute('aria-label',label);el.hidden=false;
  // stay on screen: shift in from the right edge, open upwards when there is no room below
  const w=el.offsetWidth,h=el.offsetHeight,m=8;
  const left=Math.max(m,Math.min(x,innerWidth-w-m));
  let top=y;
  if(top+h>innerHeight-m)top=Math.max(m,(from?from.top-8:y)-h);
  el.style.left=left+'px';el.style.top=top+'px';
  el.style.transformOrigin=`${Math.max(0,Math.min(w,x-left))}px ${top<y?h:0}px`;
  motion(el,{opacity:0,transform:'scale(.94)'},{duration:220,easing:OUT});
  (el.querySelector('button.on')||el.querySelector('button')).focus({preventScroll:true});
}
function openMenu(g,x,y,from){
  if(!g)return;
  const hidden=HIDDEN.includes(g);
  const list=[['play',IC.play,g.secs?'Play':'Start playing'],['fav',IC.heart,g.fav?'Unfavorite':'Favorite'],...(view!=='details'?[['details',IC.info,'Details']]:[]),
    ...(g.folder?[['folder',IC.folder,'Open install folder']]:[]),'-',
    launchedOnly(g)?['remove',IC.x,'Remove from Launched']:['uninstall',IC.trash,'Uninstall'],hidden?['unhide',IC.hide,'Show game again']:['hide',IC.hide,'Hide game']];
  popup(list.map(i=>i==='-'?'<hr>':`<button role="menuitem" data-m="${i[0]}">${i[1]}<span>${i[2]}</span></button>`).join(''),g.title,x,y,from);
  M.g=g;
}
// a drop-down list of choices; `pick` receives the chosen value
function openList(anchor,options,cur,pick){
  const r=anchor.getBoundingClientRect();
  popup(options.map(([v,l])=>`<button role="menuitemradio" aria-checked="${v===cur}" class="${v===cur?'on':''}" data-o="${esc(v)}"><span>${esc(l)}</span></button>`).join(''),'Choose',r.left,r.bottom+6,r);
  M.pick=pick;$('#menu').classList.add('list');
}
function closeMenu(restore){
  const el=$('#menu');if(el.hidden)return;
  el.hidden=true;el.textContent='';el.classList.remove('list');M.g=null;M.pick=null;
  // focus goes back where it was, except to a cover: the selection ring already marks it
  if(restore&&M.back?.isConnected&&!M.back.classList?.contains('tile'))M.back.focus?.({preventScroll:true});else document.activeElement?.blur?.();
}
function menuKeys(e){
  const all=$$('#menu button'),i=all.indexOf(document.activeElement);
  const to=n=>{e.preventDefault();all[(n+all.length)%all.length].focus({preventScroll:true})};
  if(e.key==='ArrowDown')to(i+1);
  else if(e.key==='ArrowUp')to(i<0?all.length-1:i-1);
  else if(e.key==='Home')to(0);
  else if(e.key==='End')to(all.length-1);
  else if(e.key==='Escape'||e.key==='Tab'||(e.shiftKey&&e.key==='F10')||e.key==='ContextMenu'){e.preventDefault();closeMenu(true)}
}
function menuAct(a){
  const g=M.g;closeMenu();if(!g)return;
  if(a==='play')play(g);
  else if(a==='fav')favorite(g);
  else if(a==='details')openDetails(g);
  else if(a==='folder')invoke('open_folder',{id:g.id}).catch(e=>toast(String(e),4000));
  else if(a==='uninstall')uninstall(g);
  else if(a==='remove')confirmRemove(g);
  else if(a==='hide')hideGame(g,true);
  else if(a==='unhide')hideGame(g,false);
}
// uninstalling always starts with what will happen, worked out by Launched, and a choice
function sheet(html,label){
  const el=$('#sheet');
  el.innerHTML=`<div class="panel" role="dialog" aria-label="${esc(label)}">${html}</div>`;
  el.hidden=false;
  motion(el.firstElementChild,{opacity:0,transform:'translateY(-18px) scale(.97)'},{duration:420});
  return el.firstElementChild;
}
const GO={run:'Uninstall',link:'Continue',apps:'Open Installed apps',remove:'Remove from Launched'};
function uninstall(g,install){
  invoke('uninstall_plan',{id:g.id,install:install??null}).then(p=>{
    const el=sheet(`<h3>Uninstall ${esc(p.title)}?</h3><p class="ask-text">${esc(p.text)}</p>
      <div class="ask"><button class="pill" data-act="close">Cancel</button><button class="pill go" data-uninstall="${g.id}" data-inst="${p.install}" data-kind="${p.kind}">${GO[p.kind]}</button></div>`,'Uninstall '+p.title);
    el.querySelector('.pill').focus();
  }).catch(e=>toast(String(e),4500));
}
function doUninstall(id,install,kind){
  closeSheet();
  invoke('uninstall',{id,install,kind}).then(t=>toast(t,5000)).catch(e=>toast(String(e),5000));
}
function hideGame(g,on){
  invoke('hide',{id:g.id,on}).then(()=>{
    if(on){GAMES=GAMES.filter(x=>x!==g);HIDDEN.push(g);toast(`${g.title} is hidden. Show it again from Settings.`,3500)}
    else{HIDDEN=HIDDEN.filter(x=>x!==g);GAMES.push(g);toast(`${g.title} is back in your library.`,2500)}
    refresh();
  }).catch(e=>toast(String(e),4000));
}
function confirmRemove(g){
  const el=$('#sheet');
  el.innerHTML=`<div class="panel" role="alertdialog" aria-label="Remove ${esc(g.title)}"><h3>Remove ${esc(g.title)}?</h3>
    <p class="ask-text">Launched will stop listing it and will not add it again. Its files stay exactly where they are. Add it back with Add game.</p>
    <div class="ask"><button class="pill" data-act="close">Cancel</button><button class="pill go" data-remove="${g.id}">Remove</button></div></div>`;
  el.hidden=false;
  motion(el.firstElementChild,{opacity:0,transform:'translateY(-18px) scale(.97)'},{duration:420});
  el.querySelector('.pill').focus();
}
function removeGame(id){
  const g=byId.get(id);closeSheet();if(!g)return;
  invoke('remove',{id}).then(()=>{byId.delete(id);GAMES=GAMES.filter(x=>x!==g);HIDDEN=HIDDEN.filter(x=>x!==g);if(view==='details'&&DT.g===g)goBack();refresh();toast(`${g.title} was removed from Launched.`,3000)})
    .catch(e=>toast(String(e),4500));
}
// the library changed in the background (games found, a session recorded, an uninstall)
let reloading=null;
function reload(){
  if(reloading)return;
  reloading=setTimeout(()=>{reloading=null;relib().catch(()=>{})},400);
}
// reads the library again now, and redraws whatever shows it
let libSeq=0;
function relib(force){
  const seq=++libSeq;
  return invoke('library').then(lib=>{
    if(seq!==libSeq)return;
    LIB=lib;GAMES=lib.games||[];HIDDEN=lib.hidden||[];ARTV=lib.artv||'';byId.clear();
    [...GAMES,...HIDDEN].forEach(g=>{byId.set(g.id,g);g.n=norm(g.title);g.t=g.n.replace(/ /g,'')});
    if(DT.g)DT.g=byId.get(DT.g.id)||null;
    if(view==='details'&&!DT.g){goBack();return}
    DAILY=null;WEEK=null;
    refresh();
    if(typeof BigPicture!=='undefined')BigPicture.refresh();
    if(typeof Setup!=='undefined')Setup.refresh();
    if(view==='details'&&(force||!filling())){DT.info=null;renderDetails()}
  });
}
// a field on the page is being filled in: a background reload leaves it alone
const filling=()=>{const a=document.activeElement;return !!a&&a.matches?.('#page input,#page textarea')&&!!a.value};
function addGame(){
  invoke('add_game').then(id=>{
    if(id==null)return;
    relib().then(()=>{const g=byId.get(id);if(g){toast(`${g.title} was added.`,2500);openDetails(g)}});
  }).catch(e=>toast(String(e),5000));
}
// the library changed under the row: rebuild it in place, keeping the selection where possible
function refresh(){
  const cur=items[sel]&&byId.get(items[sel].id);
  if(!SHELVES[shelf][1]().length){
    const k=Object.keys(SHELVES).find(k=>SHELVES[k][1]().length);
    if(k)shelf=k;
  }
  shelfBar();
  items=SHELVES[shelf][1]();
  const i=items.indexOf(cur);sel=Math.max(0,i<0?Math.min(sel,items.length-1):i);
  const track=$('.track');track.textContent='';R.nodes.clear();R.lo=0;R.hi=-1;R.x=-1;
  hoursList(true);
  if(view!=='home'&&view!=='details')renderPage(view);
  if(!items.length){emptyState();return}
  $('.actions').hidden=false;
  if(view==='home'){measure();place(true);wanted=null;show()}
  else homeStale=true;
}
let homeStale=false;
function emptyState(){
  $('.actions').hidden=true;
  if(LIB.searching){
    $('.track').innerHTML='<p class="none finding"><i></i>Finding your games</p>';
    $('.title').innerHTML='<h2>One moment</h2>';
    $('.meta').innerHTML=`<span>${IC.lib}Your games will appear here as they are found</span>`;
    return;
  }
  $('.track').innerHTML=`<p class="none">No games were found on this PC. <button class="link" data-act="addgame">${IC.plus}Add a game</button></p>`;
  $('.title').innerHTML='<h2>Nothing here yet</h2>';
  $('.meta').innerHTML=`<span>${IC.lib}Add a game you have installed and it will be listed here</span>`;
}

/* ---------- updates waiting ---------- */
const dayText=t=>t?new Date(t*1000).toLocaleDateString('en-GB',{day:'numeric',month:'short'}):'';
const timeText=t=>t?new Date(t*1000).toLocaleString('en-GB',{day:'numeric',month:'short',hour:'2-digit',minute:'2-digit'}):'';
function loadUpdates(fresh){
  return invoke('updates',{fresh:!!fresh}).then(u=>{
    const had=!!UPD?.pending.length;UPD=u;
    if(had!==!!u.pending.length||shelf==='updates'){if(shelf==='updates'&&!SHELVES.updates[1]().length)shelf='recent';refresh()}
    return u;
  },()=>UPD);
}
const pendingOf=g=>UPD?.pending.find(p=>p.game===g?.id);
function updateLine(g){
  const p=pendingOf(g);if(!p)return '';
  return p.held_since?`Steam has held this update back since ${dayText(p.held_since)}.`:`An update is waiting${p.bytes?`, ${bytes(p.bytes)} to download`:''}.`;
}
function openUpdates(){
  loadUpdates(true).then(u=>{
    if(!u)return;
    const fresh=u.steam_running?'Steam is running, so these records are live.':u.as_of?`Steam's records as of ${timeText(u.as_of)}.`:'';
    const steam=u.steam==='checked'?(u.pending.length?u.pending.map(p=>`<div class="uprow"><div><b>${esc(p.title)}</b><small>${[p.bytes?bytes(p.bytes)+' to download':'',p.held_since?`held since ${dayText(p.held_since)}`:p.scheduled?`planned for ${timeText(p.scheduled)}`:'',p.game?'':'not in your library'].filter(Boolean).join(' · ')}</small></div>
        <div class="btns"><button class="pill" data-upd="${p.appid}">Open in Steam</button><button class="pill go" data-updplay="${p.appid}">Update and play</button></div></div>`).join(''):`<p class="note">No Steam updates are waiting.</p>`)
      :`<p class="note">${u.steam==='cannot'?esc(u.steam_reason):'Steam is not installed.'}</p>`;
    sheet(`<h3>Updates</h3><h5>Steam</h5>${steam}${u.steam==='checked'&&fresh?`<p class="faint">${fresh}</p>`:''}
      ${u.others.length?`<h5>Other launchers</h5>${u.others.map(o=>`<div class="uprow"><div><b>${esc(o.name)}</b><small>Can't be checked: ${esc(o.reason)}</small></div></div>`).join('')}`:''}
      <div class="ask"><button class="pill" data-act="close">Close</button></div>`,'Updates');
  });
}

/* ---------- settings: Launched 2's own, plus Launched 1's shown for reference ---------- */
const ACCENTS=[['Signal','#f2a93b'],['Ember','#ff8a4c'],['Mint','#5eead4'],['Tide','#6ea8ff'],['Orchid','#c084fc'],['Lime','#c6f432'],['Rose','#fb7185']];
let SET={}, V1={};
const DEFAULTS={name:'',accent:'#6ea8ff',reduce_motion:false,track_play:true,recs_on:false,recs_tags:false,ui_scale:1,card_size:1,minimize_on_launch:true,lib_view:'grid',lib_sort:'az',lib_rev:false,lib_platform_order:null,
  theme:'Dark',glass_clarity:.5,start_with_windows:false,start_minimized:false,close_to_tray:false,check_updates_on_start:true,auto_backup:true,backups_to_keep:7,online_metadata:true,import_launcher_playtime:true,
  bp_start:false,bp_pad:true,bp_guide:false,big_picture:true,auto_install_updates:true,together_on:true};
const set=k=>SET[k]??DEFAULTS[k];
let saving;
// saved straight away, for switches the backend acts on
function saveNow(k,v){SET[k]=v;clearTimeout(saving);return invoke('save_settings',{settings:SET})}
function save(k,v){
  SET[k]=v;clearTimeout(saving);
  saving=setTimeout(()=>invoke('save_settings',{settings:SET}).catch(e=>toast(String(e),4000)),350);
}
let glassOn=null;
function applyLook(){
  const hex=/^#[0-9a-f]{6}$/i.test(set('accent'))?set('accent'):DEFAULTS.accent;
  document.documentElement.style.setProperty('--blue',hex);
  calm=sysCalm||!!set('reduce_motion');
  const root=document.documentElement,th=pref('theme');
  root.classList.toggle('calm',calm);
  root.classList.toggle('light',th==='Light');root.classList.toggle('glass',th==='Glass');
  root.style.setProperty('--clarity',Math.min(1,Math.max(0,+pref('glass_clarity')||0)));
  if(TAURI&&glassOn!==(th==='Glass')){glassOn=th==='Glass';invoke('see_through',{on:glassOn}).catch(()=>{})}
}

/* ---------- pages ---------- */
const DT={g:null,from:'home',info:null};
function go(v){
  // the For you page is there only while suggestions are switched on
  if(v==='foryou'&&!set('recs_on'))v='home';
  if(v===view&&v!=='details')return;
  remember();
  closeSearch();closeSheet();closeMenu();
  const was=view;view=v;
  $('#home').hidden=v!=='home';$('#page').hidden=v==='home';
  hush('page',v!=='home');
  $('#bg').classList.toggle('dim',v!=='home'&&v!=='details');
  $$('nav button').forEach(b=>b.classList.toggle('on',b.dataset.nav===v));
  $('nav').classList.toggle('none',v==='settings'||v==='details');
  ink($('nav'),true);
  if(v==='home'){
    if(homeStale){homeStale=false;refresh()}
    if(items.length){measure();place(true);wanted=null;backdrop(items[sel])}
    ink($('.shelves .tabs'));return;
  }
  if(was==='details'&&v!=='details'&&items.length)backdrop(items[sel]);
  $('#page').scrollTop=0;
  renderPage(v,true,was);
}
// the Back link and Esc go up a level; when that is also where the user came from, it is
// the same step as the mouse's back button
function goBack(){
  closeMenu();closeSearch();closeSheet();
  const to=view==='details'?(DT.from==='details'?'home':DT.from):'home';
  if(NAV.back.at(-1)?.v===to&&usable(NAV.back.at(-1))&&navigate(-1))return;
  go(to);
}
function openDetails(g){if(!g)return;remember();DT.g=g;DT.info=null;DT.from=view==='details'?DT.from:view;go('details')}
function renderPage(v,enter){
  if(view!==v)return;
  const page=$('#page');
  page.className='page '+v;
  if(v==='library')renderLibrary();
  else if(v==='stats')renderStats();
  else if(v==='settings')renderSettings();
  else if(v==='foryou')renderForYou();
  else if(v==='details')renderDetails();
  if(enter)[...page.children].forEach((el,i)=>motion(el,{opacity:0,transform:'translateY(24px)'},{delay:i*55,duration:600}));
  $$('#page .tabs').forEach(t=>ink(t));
}
const head=(title,lede)=>`<div class="phead"><h2>${esc(title)}</h2>${lede?`<p class="lede">${lede}</p>`:''}</div>`;

/* ---------- back and forward: pages, their tabs and game details ---------- */
const NAV={back:[],fwd:[],moving:false};
const here=()=>({v:view,g:DT.g?.id,from:DT.from,lt:LT,st:ST,sr:SR});
const same=(a,b)=>a.v===b.v&&(a.v!=='details'||a.g===b.g)&&(a.v!=='library'||a.lt===b.lt)&&(a.v!=='settings'||a.st===b.st)&&(a.v!=='stats'||a.sr===b.sr);
// a place can be gone back to unless it is the details of a game no longer in the library
const usable=st=>st.v!=='details'||byId.has(st.g);
// called just before the page or a page's tab changes
function remember(){
  if(NAV.moving)return;
  const cur=here();
  if(NAV.back.length&&same(NAV.back.at(-1),cur))return;
  NAV.back.push(cur);if(NAV.back.length>50)NAV.back.shift();
  NAV.fwd=[];
}
function restore(st){
  NAV.moving=true;
  try{
    if(st.v==='library')LT=st.lt;else if(st.v==='settings')ST=st.st;else if(st.v==='stats')SR=st.sr;
    if(st.v==='details'){DT.g=byId.get(st.g);DT.info=null;DT.from=st.from;go('details')}
    else if(st.v===view){renderPage(view,true)}
    else go(st.v);
  }finally{NAV.moving=false}
}
// one step back (-1) or forward (1). An open menu, search or dialog is closed first, and
// that is the whole step.
function navigate(dir){
  if(!$('#menu').hidden){closeMenu(true);return}
  if(S.open){closeSearch();return}
  if(!$('#sheet').hidden){closeSheet();return}
  if(spinning)return;
  const from=dir<0?NAV.back:NAV.fwd,to=dir<0?NAV.fwd:NAV.back;
  const cur=here();
  while(from.length){
    const st=from.pop();
    if(!usable(st)||same(st,cur))continue;
    if(usable(cur))to.push(cur);
    restore(st);
    return true;
  }
  return false;
}

/* ---------- library page ---------- */
const LS={sort:'az',rev:false,view:'grid',plat:'',genre:'',avail:'',fav:false,hidden:false,tag:'',col:'',q:'',more:false};
// The Library's sorts, as in Launched 1. Each has a natural direction (A to Z and Platform
// go up, the rest show the largest or newest first); the arrow button turns it around.
const SORTS=[['platform','Platform'],['az','A to Z'],['most','Most played'],['last','Last played'],['added','Recently added'],['inst','Installed'],['size','Size']];
const OLD_SORT={recent:'last'};
const sortName=k=>(SORTS.find(s=>s[0]===k)||SORTS[0])[1];
// the order platforms are grouped in: the user's own, then Steam, Epic Games, Xbox and
// Standalone, then the rest by name (Launched 1's default)
const PLAT_FIRST=['steam','epic','xbox','standalone'];
function platOrder(){
  const own=Array.isArray(set('lib_platform_order'))?set('lib_platform_order'):
    // carried over from Launched 1 the first time
    Array.isArray(V1.library_platform_order)?V1.library_platform_order.map(p=>String(p).toLowerCase()):[];
  const rest=Object.keys(PLATFORMS).sort((a,b)=>platName(a).localeCompare(platName(b)));
  const seen=new Set(GAMES.concat(HIDDEN).map(g=>g.platform));
  return [...new Set([...own,...PLAT_FIRST,...rest,...[...seen].sort()])];
}
const alpha=g=>{const t=g.title.toLowerCase();return t.startsWith('the ')?t.slice(4):t};
const AVAIL=[['','Any availability'],['yes','Installed'],['no','Unavailable']];
const filtering=()=>!!(LS.genre||LS.avail||LS.fav||LS.hidden||LS.tag||LS.col||LS.q);
function libList(){
  const q=norm(LS.q);
  let list=(LS.hidden?HIDDEN:GAMES).filter(g=>
    (!LS.plat||g.platform===LS.plat)&&(!LS.genre||split(g.genres).includes(LS.genre))&&
    (!LS.avail||(LS.avail==='yes')===!!g.avail)&&(!LS.fav||g.fav)&&
    (!LS.tag||split(g.tags).includes(LS.tag))&&(!LS.col||split(g.cols).includes(LS.col))&&(!q||g.n.includes(q)));
  return sortGames(list,LS.sort,LS.rev);
}
// sorts like Launched 1: by the key, ties by name; Platform groups in the chosen order,
// A to Z inside each
function sortGames(list,sort,rev){
  const order=sort==='platform'?platOrder():null,rank=p=>{const i=order.indexOf(p);return i<0?order.length:i};
  const name=new Map(list.map(g=>[g,alpha(g)]));
  const az=(a,b)=>name.get(a).localeCompare(name.get(b));
  const key={most:g=>g.secs,last:g=>g.last||0,added:g=>g.added||0,inst:g=>g.inst||g.added||0,size:g=>g.size||0}[sort];
  const up=sort==='az'||sort==='platform';
  const out=list.slice().sort(sort==='platform'?(a,b)=>rank(a.platform)-rank(b.platform)||az(a,b):up?az:(a,b)=>key(b)-key(a)||az(a,b));
  return rev?out.reverse():out;
}
const counted=(list,key)=>{const m=new Map();list.forEach(g=>split(key(g)).forEach(v=>m.set(v,(m.get(v)||0)+1)));return [...m].sort((a,b)=>b[1]-a[1]||a[0].localeCompare(b[0]))};
let LT='games', SPACE=null;
function renderLibrary(){
  LS.view=set('lib_view');LS.sort=OLD_SORT[set('lib_sort')]||set('lib_sort');if(!SORTS.some(s=>s[0]===LS.sort))LS.sort='az';LS.rev=!!set('lib_rev');
  const n=GAMES.length,S=stats();
  const top=head('Library',`${plural(n,'game')} · ${hours(S.secs)} hours · ${plural(S.platforms,'platform')}`)+tabsHTML([['games','Games'],['space','Free up space']],LT,'ltab');
  if(LT==='space'){$('#page').innerHTML=top+'<div class="spc"></div>';spaceBody(true);return}
  $('#page').innerHTML=top+
  `<div class="libbar"><div class="sortbar">
      <span class="faint">Sort</span><button class="drop on" data-act="libsort" aria-haspopup="listbox">${esc(sortName(LS.sort))}${IC.down}</button>
      <button class="round small" data-act="librev" aria-label="${LS.rev?'Natural order':'Reverse order'}" title="Reverse order">${LS.rev!==(LS.sort==='az'||LS.sort==='platform')?IC.up:IC.down}</button>
      <button class="drop${LS.plat?' on':''}" data-act="libplat" aria-haspopup="listbox">${esc(LS.plat?platName(LS.plat):'All platforms')}${IC.down}</button>
      ${LS.sort==='platform'?'<button class="link" data-act="platorder">Platform order</button>':''}
    </div>
    <div class="tools2">
      <label class="find filt">${IC.search}<input data-field="libq" placeholder="Filter" value="${esc(LS.q)}" spellcheck="false" aria-label="Filter the library"></label>
      <div class="seg" role="group" aria-label="View">${[['grid',IC.grid,'Grid'],['list',IC.list,'List'],['compact',IC.rows,'Compact list']].map(([k,ic,l])=>`<button class="${LS.view===k?'on':''}" data-libview="${k}" aria-label="${l}" title="${l}">${ic}</button>`).join('')}</div>
      <button class="pill${LS.more?' on':''}" data-act="libmore">${LS.more?'Less':'More'}</button>
      <button class="pill go" data-act="addgame">${IC.plus}Add game</button>
    </div></div>
  <div class="libfilters"></div><div class="libres"></div>`;
  libFilters();libResults();
}
function libFilters(){
  const el=$('.libfilters');if(!el)return;
  el.hidden=!(LS.more||filtering());
  const plats=counted(GAMES,g=>g.platform),genres=counted(GAMES,g=>g.genres),tags=counted(GAMES,g=>g.tags).slice(0,12),cols=counted(GAMES,g=>g.cols);
  const drop=(k,label,cur)=>`<button class="drop${cur?' on':''}" data-drop="${k}">${esc(label)}${IC.down}</button>`;
  el.innerHTML=`<div class="frow">
    ${drop('genre',LS.genre||'All genres',LS.genre)}
    ${drop('avail',AVAIL.find(a=>a[0]===LS.avail)[1],LS.avail)}
    <button class="opt${LS.fav?' on':''}" data-filter="fav">Favorites</button>
    <button class="opt${LS.hidden?' on':''}" data-filter="hidden">Hidden${HIDDEN.length?` <small>${HIDDEN.length}</small>`:''}</button>
    ${filtering()?'<button class="link" data-act="libreset">Reset</button>':''}
  </div>
  <div class="frow">${cols.map(([c,k])=>`<button class="opt${LS.col===c?' on':''}" data-col="${esc(c)}">${esc(c)} <small>${k}</small></button>`).join('')}
    ${tags.map(([t,k])=>`<button class="opt tag${LS.tag===t?' on':''}" data-tagf="${esc(t)}">#${esc(t)} <small>${k}</small></button>`).join('')}
    ${LS.col?`<button class="link" data-act="coldelete">Delete the collection ${esc(LS.col)}</button>`:''}</div>`;
  el._opts={plat:[['','All platforms'],...plats.map(([p,k])=>[p,`${platName(p)}  ·  ${k}`])],genre:[['','All genres'],...genres.map(([g,k])=>[g,`${g}  ·  ${k}`])],avail:AVAIL};
}
function libResults(){
  const el=$('.libres');if(!el)return;
  const list=libList();
  el.className='libres v-'+LS.view;
  el.style.setProperty('--card',set('card_size'));
  if(!list.length){
    el.innerHTML=GAMES.length||HIDDEN.length?`<div class="empty2"><b>Nothing matches</b><button class="pill" data-act="libreset">Clear search and filters</button></div>`
      :`<div class="empty2"><b>${LIB.searching?'Finding your games':'No games yet'}</b><span>${LIB.searching?'They will appear here as they are found.':'Add a game you have installed.'}</span>${LIB.searching?'':`<button class="pill" data-act="addgame">${IC.plus}Add game</button>`}</div>`;
    return;
  }
  // with the Platform sort, each platform's games come under its own heading
  const groups=LS.sort==='platform'?list.reduce((a,g)=>{const l=a.at(-1);if(l&&l[0]===g.platform)l[1].push(g);else a.push([g.platform,[g]]);return a},[]):[[null,list]];
  const heading=(p,n)=>p?`<h4 class="lgroup">${esc(platName(p))} <small>${n}</small></h4>`:'';
  if(LS.view==='grid'){
    const card=g=>`<button class="gcard" data-open="${g.id}"><span class="cv">${cover(g,true,true)}${g.fav?`<i class="fv">${IC.heart}</i>`:''}${g.avail?'':'<i class="off">Unavailable</i>'}</span><b>${esc(g.title)}</b><small>${esc(plat(g))} · ${short(g.secs)}</small></button>`;
    el.innerHTML=`<div class="gsize"><span>Card size</span><input type="range" class="range" min="0.7" max="1.5" step="0.05" value="${set('card_size')}" data-range="card_size" aria-label="Card size"></div>`+
      groups.map(([p,gs])=>`${heading(p,gs.length)}<div class="grid">${gs.map(card).join('')}</div>`).join('');
  }else{
    const mini=LS.view==='list';
    const lrow=g=>`<button class="lrow" data-open="${g.id}"><span class="mini">${mini?cover(g,true):''}</span><b>${esc(g.title)}${g.fav?IC.heart:''}</b><span>${esc(plat(g))}</span><span>${short(g.secs)}</span><span>${g.last?date(g.last):g.secs?'–':'Never'}</span><span>${g.size?bytes(g.size):'–'}</span></button>`;
    el.innerHTML=`<div class="lhead"><span></span><span>Title</span><span>Platform</span><span>Played</span><span>Last played</span><span>Size</span></div>`+
      groups.map(([p,gs])=>heading(p,gs.length)+gs.map(lrow).join('')).join('');
  }
  setRange(el.querySelector('.range'));
}

function spaceBody(load){
  const el=$('.spc');if(!el)return;
  if(load||!SPACE){
    if(!SPACE)el.innerHTML='<p class="note">Working out what takes up room…</p>';
    invoke('space').then(v=>{SPACE=v;if(view==='library'&&LT==='space')spaceBody()}).catch(e=>{el.innerHTML=`<p class="note">${esc(e)}</p>`});
    if(!SPACE)return;
  }
  const v=SPACE;
  const gline=x=>{const g=byId.get(x.game);const why=x.never_played?'Never played':x.idle_days!=null?`Last played ${x.idle_days<60?x.idle_days+' days':Math.round(x.idle_days/30)+' months'} ago`:'';
    return `<div class="sprow"><button class="sto"${g?` data-open="${g.id}"`:''}><span class="mini">${g?cover(g,true):''}</span><span class="st"><b>${esc(x.title)}</b><small>${[platName(x.platform),why].filter(Boolean).join(' · ')}</small></span></button><strong>${bytes(x.bytes)}${x.partial?'+':''}</strong>${x.uninstallable&&g?`<button class="pill" data-spun="${g.id}" data-inst="${x.install}">Uninstall</button>`:'<span></span>'}</div>`};
  const drives=v.drives.map(d=>{const sug=v.suggestions.filter(x=>x.drive===d.letter);const used=d.total&&d.free!=null?d.total-d.free:null;
    return `<section class="drive"><div class="dhead"><h4>${IC.disk}${d.letter}:</h4><span>${d.free!=null?`${bytes(d.free)} free${d.total?` of ${bytes(d.total)}`:''}`:''}</span><span class="faint">Games use ${bytes(d.games_bytes)}${d.partial?'+':''}</span></div>
      ${d.total&&used!=null?`<i class="dbar"><u style="width:${used/d.total*100}%"></u><s style="width:${d.games_bytes/d.total*100}%"></s></i>`:''}
      ${sug.length?`<h5>Could go: ${plural(sug.length,'game')} · ${bytes(d.suggested_bytes)}</h5>${sug.map(gline).join('')}`:'<p class="faint">Nothing on this drive looks unused.</p>'}</section>`}).join('');
  const dup=v.duplicates.length?`<section><h4>Installed more than once</h4>${v.duplicates.map(d=>`<div class="dup"><b>${esc(d.title)}</b>${d.copies.map(c=>`<div class="sprow"><span class="sto"><span></span><span class="st"><b>${esc(platName(c.platform))}${c.drive?` on ${c.drive}:`:''}</b><small>${c.last_played?'Last played '+date(c.last_played):'Not played from here'}</small></span></span><strong>${c.bytes?bytes(c.bytes):'–'}</strong><button class="pill" data-spun="${c.game}" data-inst="${c.install}">Uninstall this copy</button></div>`).join('')}</div>`).join('')}</section>`:'';
  const busy=v.measuring?`<p class="note">Measuring folders: ${v.measuring[0]} of ${v.measuring[1]}. Sizes fill in as they are measured.</p>`:v.unmeasured?`<p class="faint">${plural(v.unmeasured,'game')} could not be measured (the drive is not connected, or the folder is not known).</p>`:'';
  el.innerHTML=`${busy}${v.drives.length?drives:'<p class="note">No measured games yet.</p>'}${dup}
    ${v.largest.length?`<section><h4>Largest games</h4>${v.largest.slice(0,15).map(gline).join('')}</section>`:''}`;
}

/* ---------- for you ---------- */
let FY=null;
function renderForYou(){
  fyShown=FY_PAGE;
  $('#page').innerHTML=head('For you')+'<div class="fy"></div>';
  fyBody();
  invoke('for_you',{refresh:false}).then(v=>{FY=v;fyBody();if(fyDue(v))fyRefresh()}).catch(e=>toast(String(e),4000));
}
// worked out more than a day ago, or by an older version or with other choices
const fyDue=v=>v.on&&(!v.at||v.stale||now()-v.at>=86400);
// suggestions shown at first, and added each time "Show more" is pressed
const FY_PAGE=18;
let fyShown=FY_PAGE;
function fyRefresh(){
  if(FY)FY.busy=true;fyBody();
  invoke('for_you',{refresh:true}).then(v=>{FY=v;fyShown=FY_PAGE;fyBody()}).catch(e=>{if(FY){FY.busy=false;FY.note=String(e)}fyBody()});
}
const STORES={Steam:'Steam',Gog:'GOG',Epic:'Epic Games Store'};
// a suggestion: its cover, its name, why in a few words, and where to get it for how much
function fyCard(x){
  const why=x.reason?.because_of?`Because you play ${x.reason.because_of}`:(x.reason?.text||'');
  return `<div class="fycard"><div class="fyart">${x.cover_wide||x.cover_tall?`<img src="${esc(x.cover_wide||x.cover_tall)}" alt="" loading="lazy" decoding="async" referrerpolicy="no-referrer"${x.cover_wide?'':' class="tall"'}>`:'<span class="fall"></span>'}
    ${x.description?`<p class="fydesc">${esc(x.description)}</p>`:''}</div>
    <b>${esc(x.title)}</b><small title="${esc(x.reason?.text||'')}">${esc(why)}</small>
    <div class="fyoffers">${x.offers.map(o=>`<button class="pill" data-offer="${esc(o.url)}">${esc(STORES[o.store]||o.store)}${o.price?.final_text?` · ${esc(o.price.final_text)}`:''}${o.price?.discount_percent?` <small>−${o.price.discount_percent}%</small>`:''}</button>`).join('')}</div></div>`;
}
function fyBody(){
  const el=$('.fy');if(!el||!FY)return;
  const v=FY,all=v.recs?.suggestions||[],shown=all.slice(0,fyShown);
  el.innerHTML=all.length?`<div class="fygrid">${shown.map(fyCard).join('')}</div>${all.length>shown.length?`<div class="fymore"><button class="pill" data-act="fymore">Show more</button></div>`:''}`
    :`<p class="note">${v.busy?'Looking for games you might like…':esc(v.note||'No suggestions yet. Check back after you have played a few games.')}</p>`;
  fyWatch();
}
// more suggestions are added as the end of the list comes into view
let fyObs=null;
function fyWatch(){
  fyObs?.disconnect();
  const more=$('.fymore');if(!more||!('IntersectionObserver' in window))return;
  fyObs=new IntersectionObserver(es=>{if(es.some(e=>e.isIntersecting))fyMore()},{root:$('#page'),rootMargin:'0px 0px 400px 0px'});
  fyObs.observe(more);
}

// the next suggestions are added below the ones already shown, keeping the place on the page
function fyMore(){
  const grid=$('.fy .fygrid'),all=FY?.recs?.suggestions||[];if(!grid)return;
  if(fyShown>=all.length)return;
  const from=fyShown,top=$('#page').scrollTop;fyShown=Math.min(all.length,fyShown+FY_PAGE);
  fyBody();$('#page').scrollTop=top;
  $$('.fy .fycard').slice(from).forEach((c,i)=>motion(c,{opacity:0,transform:'translateY(18px)'},{delay:i*30,duration:500}));
}

/* ---------- statistics page ---------- */
const RANGES=[['week','Your week'],['7','7 days'],['30','30 days'],['90','90 days'],['365','Year'],['all','All time']];
let SR='30', DAILY=null, WEEK=null;
const today=()=>Math.floor((now()-new Date().getTimezoneOffset()*60)/86400);
function loadDaily(){
  if(DAILY)return Promise.resolve(DAILY);
  return invoke('daily',{offsetMinutes:-new Date().getTimezoneOffset()}).then(d=>DAILY=d,()=>DAILY=[]);
}
function renderStats(){
  const page=$('#page');
  page.innerHTML=head('Statistics','Where your time went.')+tabsHTML(RANGES,SR,'range')+'<div class="sbody"></div>';
  loadDaily().then(()=>{if(view==='stats')statsBody()});
}
function weekBody(){
  const el=$('.sbody');if(!el)return;
  if(!WEEK){invoke('week',{offsetMinutes:-new Date().getTimezoneOffset()}).then(w=>{WEEK=w;if(view==='stats'&&SR==='week')weekBody()},e=>{el.innerHTML=`<p class="note">${esc(e)}</p>`});return}
  const w=WEEK,peak=Math.max(...w.per_day,1),gp=w.games[0]?.secs||1;
  const day=k=>new Date((w.first_day+k)*86400000).toLocaleDateString('en-GB',{weekday:'short',timeZone:'UTC'});
  const since=w.recorded_since?`Launched has recorded play time since ${date(w.recorded_since)}.`:'';
  if(!w.tracking&&!w.has_history){el.innerHTML=`<p class="note">Recording play time is switched off in Settings, so there is no week to show.</p>`;return}
  el.innerHTML=`<p class="lede big">${esc(w.headline)}</p>
  <div class="kpis"><div><b class="hot">${short(w.total)}</b><small>This week${w.partial?' so far':''}</small></div><div><b>${w.days_played}</b><small>Days you played</small></div>
    <div><b>${w.sessions}</b><small>Sessions</small></div><div><b>${w.previous==null?'–':short(w.previous)}</b><small>Last week${w.previous_partial?' (partly recorded)':''}</small></div></div>
  <div class="scols"><section class="chart"><h4>Day by day</h4><div class="bars week" style="--n:7">${w.per_day.map((v,k)=>`<i style="--v:${(v/peak).toFixed(3)}" data-tip="${day(k)} · ${short(v)}"></i>`).join('')}</div>
    <div class="axis days">${w.per_day.map((_,k)=>`<span>${day(k)}</span>`).join('')}</div>
    ${w.highlights.length?`<h4 class="gap">Highlights</h4><ul class="hl">${w.highlights.map(h=>`<li>${esc(h)}</li>`).join('')}</ul>`:''}</section>
  <section><h4>What you played</h4>${w.games.map((x,i)=>{const g=byId.get(x.id);return `<button class="rank"${g?` data-open="${g.id}"`:''}><em>${i+1}</em><span class="mini">${g?cover(g,true):''}</span><span class="rt"><b>${esc(x.title)}</b><i><u style="width:${x.secs/gp*100}%"></u></i></span><strong>${short(x.secs)}</strong></button>`}).join('')||'<p class="note">Nothing played this week yet.</p>'}</section></div>
  ${since?`<p class="faint">${since}</p>`:''}`;
  el.querySelectorAll('.bars i').forEach((b,i)=>motion(b,{transform:'scaleY(0)'},{delay:i*40,duration:700,easing:OUT}));
}
function statsBody(){
  if(SR==='week')return weekBody();
  const el=$('.sbody');if(!el)return;
  const all=SR==='all',span=all?0:+SR,t=today(),from=t-span+1;
  const rows=(DAILY||[]).filter(r=>all||r[0]>=from);
  const recorded=rows.reduce((a,r)=>a+r[2],0);
  // per game in range; without recordings, fall back to all-time totals
  const per=new Map();rows.forEach(r=>per.set(r[1],(per.get(r[1])||0)+r[2]));
  const fallback=!recorded;
  const gameSecs=fallback?GAMES.filter(g=>g.secs).map(g=>[g,g.secs]):[...per].map(([id,s])=>[byId.get(id),s]).filter(x=>x[0]&&!HIDDEN.includes(x[0]));
  gameSecs.sort((a,b)=>b[1]-a[1]);
  const total=gameSecs.reduce((a,x)=>a+x[1],0);
  const dayset=new Set(rows.map(r=>r[0]));
  const spanDays=all?Math.max(1,(rows.length?t-rows[0][0]+1:1)):span;
  const kpis=[[hours(total),fallback?'Hours played, all time':'Hours played'],[gameSecs.length,'Games played'],
    [fallback?'–':dayset.size,'Days you played'],[fallback?'–':short(Math.round(recorded/spanDays)),'Average a day']];
  // daily bars, grouped into weeks or months for long ranges
  const unit=all?30:span>90?7:1, n=all?Math.min(36,Math.ceil(spanDays/30)):Math.ceil(span/unit);
  const bins=Array.from({length:n},()=>0);
  rows.forEach(r=>{const k=n-1-Math.floor((t-r[0])/unit);if(k>=0&&k<n)bins[k]+=r[2]});
  const peak=Math.max(...bins,1);
  const label=k=>{const d=new Date((t-(n-1-k)*unit)*86400*1000);return unit===30?d.toLocaleDateString('en-GB',{month:'short',year:'2-digit',timeZone:'UTC'}):d.toLocaleDateString('en-GB',{day:'numeric',month:'short',timeZone:'UTC'})};
  const top=gameSecs.slice(0,10),topPeak=top[0]?.[1]||1;
  // platforms: hours in range, and how many games each one has
  const pm=new Map();
  gameSecs.forEach(([g,s])=>pm.set(g.platform,(pm.get(g.platform)||0)+s));
  const pc=counted(GAMES,g=>g.platform);
  const prow=pc.map(([p,k])=>[p,k,pm.get(p)||0]).sort((a,b)=>b[2]-a[2]||b[1]-a[1]);
  const pPeak=Math.max(...prow.map(p=>p[2]),1);
  el.innerHTML=`${fallback?`<p class="note">${all?'Launched has not recorded any sessions yet':'Nothing recorded in this range yet'}, so hours show all-time totals.</p>`:''}
  <div class="kpis">${kpis.map(([v,l],i)=>`<div><b${i?'':' class="hot"'}>${v}</b><small>${l}</small></div>`).join('')}</div>
  ${fallback?'':`<section class="chart"><h4>Recorded playtime per ${unit===1?'day':unit===7?'week':'month'}</h4>
    <div class="bars" style="--n:${n}">${bins.map((v,k)=>`<i style="--v:${(v/peak).toFixed(3)}" data-tip="${label(k)} · ${short(v)}"></i>`).join('')}</div>
    <div class="axis"><span>${label(0)}</span><span>${label(Math.floor(n/2))}</span><span>${label(n-1)}</span></div></section>`}
  <div class="scols">
    <section><h4>Most played</h4>${top.map(([g,s],i)=>`<button class="rank" data-open="${g.id}"><em>${i+1}</em><span class="mini">${cover(g,true)}</span><span class="rt"><b>${esc(g.title)}</b><i><u style="width:${s/topPeak*100}%"></u></i></span><strong>${short(s)}</strong></button>`).join('')||'<p class="note">Nothing played yet.</p>'}</section>
    <section><h4>Platforms</h4>${prow.map(([p,k,s],i)=>rowHTML(platName(p),short(s),s/pPeak*100,COLORS[i%7],plural(k,'game'))).join('')}
      <h4 class="gap">Your games</h4><div class="stack">${pc.map(([p,k],i)=>`<i style="flex:${k};background:${COLORS[i%7]}" title="${esc(platName(p))}"></i>`).join('')}</div>
      <div class="legend">${pc.map(([p,k],i)=>`<span><i style="background:${COLORS[i%7]}"></i>${esc(platName(p))} <b>${k}</b></span>`).join('')}</div></section>
  </div>`;
  el.querySelectorAll('.bars i').forEach((b,i)=>motion(b,{transform:'scaleY(0)'},{delay:i*(240/n),duration:700,easing:OUT}));
}

/* ---------- details page ---------- */
// Launched passes launch options only to a game started from its own program
const takesOptions=d=>d&&d.kind==='exe'&&/\.exe$/i.test(d.target||'');
const ARTS=[['cover','Cover'],['background','Background'],['logo','Logo']];
// each launcher and imported file apart; the total is the larger of them, never the sum
function sourcesHTML(g,d){
  if(!d)return '';
  const list=d.history?.sources||[];
  if(!list.length)return `<dt>Reported by the launcher</dt><dd>${hrs(Math.max(0,g.secs-d.recorded))}</dd>`;
  return list.map(s=>`<dt>${esc(s.label)}${s.origin==='file'?' (imported file)':''}</dt><dd>${s.seconds!=null?hrs(s.seconds):'No hours'}${s.last_played?` · last played ${date(s.last_played)}`:''}</dd>`).join('')+
    `<dt></dt><dd class="faint">The total is the largest of these, never their sum.</dd>`;
}
function renderDetails(){
  const g=DT.g;if(!g)return goBack();
  backdrop(g);
  const hidden=HIDDEN.includes(g),genres=split(g.genres),d=DT.info,cu=d?.custom||{};
  const tags=split(g.tags),cols=split(g.cols);
  const others=counted([...GAMES,...HIDDEN],x=>x.cols).map(([c])=>c).filter(c=>!cols.includes(c)).slice(0,8);
  const launch=!d?'':takesOptions(d)?`<div class="form"><label><span>Arguments</span><input class="field" data-field="largs" value="${esc(d.args||'')}" placeholder="e.g. -windowed -novid" spellcheck="false" maxlength="2000"></label>
          <label><span>Start in</span><input class="field" data-field="lwd" value="${esc(d.wd||'')}" placeholder="The game's own folder" spellcheck="false"></label>
          <button class="pill" data-act="launchsave">Save</button>${cu.launch?'<button class="link" data-act="launchreset">Use the original options</button>':''}</div>`
    :`<p class="faint">${esc(plat(g))} starts this game, so its launch options are set there.</p>`;
  $('#page').innerHTML=`<div class="dhero">
    <button class="link back" data-act="back">${IC.back}Back</button>
    <div class="dtitle">${titleHTML(g)}</div>
    <div class="meta">${metaHTML(g)}${g.dev&&g.dev!==plat(g)?`<span>${esc(g.dev)}</span>`:''}${genres.length?`<span>${esc(genres.slice(0,3).join(', '))}</span>`:''}<span class="${g.avail?'ok':'bad'}">${g.avail?'Installed':'Unavailable'}</span>${hidden?'<span>Hidden</span>':''}</div>
    <div class="actions"><button class="play" data-act="play">${IC.play}${g.secs?'Play':'Start playing'}</button><button class="round heart${g.fav?' on':''}" data-act="fav" aria-label="Favorite">${IC.heart}</button><button class="round" data-act="more" aria-label="More" aria-haspopup="menu">${IC.more}</button></div>
  </div>
  <div class="dcols">
    <div>
      <section><h4>About</h4><p class="desc">${d?.desc?esc(d.desc):d?'No description available for this game yet.':''}</p>
        <dl>${g.dev?`<dt>Developer</dt><dd>${esc(g.dev)}</dd>`:''}${genres.length?`<dt>Genres</dt><dd>${esc(genres.join(', '))}</dd>`:''}</dl>
        <button class="link" data-act="detlook">${d?.desc?'Refresh artwork and details':'Look up artwork and details'}</button></section>
      <section><h4>Playtime</h4><div class="kpis small">
        <div><b class="hot">${hours(g.secs)}<small> h</small></b><small>Total</small></div>
        <div><b>${d?d.sessions:'–'}</b><small>Sessions recorded</small></div>
        <div><b>${g.last?date(g.last):'Never'}</b><small>Last played</small></div>
        <div><b>${d?.first?date(d.first):'–'}</b><small>First session</small></div></div>
        <dl><dt>Recorded by Launched</dt><dd>${d?hrs(d.recorded):''}</dd>${sourcesHTML(g,d)}</dl>
        ${d?row('Record play time',d.track==null&&!d.track_default?'Off by default: this looks like a utility that runs all the time.':set('track_play')?'':'Recording is switched off in Settings.',`<button class="sw${(d.track??d.track_default)?' on':''}" role="switch" aria-checked="${!!(d.track??d.track_default)}" data-track="${g.id}"></button>`):''}</section>
    </div>
    <div>
      <section><h4>Install</h4><dl>
        <dt>Platform</dt><dd>${esc(plat(g))}</dd>
        <dt>Folder</dt><dd>${g.dir?`<span class="path">${esc(g.dir)}</span>`:'Not known'}${g.folder?` <button class="link" data-act="folder">${IC.folder}Open</button>`:''}</dd>
        <dt>On disk</dt><dd>${g.size?bytes(g.size):'Not known'}</dd>
        <dt>Added</dt><dd>${g.added?date(g.added):'Not known'}</dd>
        <dt>Starts with</dt><dd class="path">${d?esc(d.target):''}</dd></dl>
        ${d?.copies?.length?`<h5>Installed copies</h5><div class="copies">${d.copies.map(c=>`<div class="copy"><div><b>${esc(platName(c.platform))}</b>${c.main?' <small class="faint">Play starts this one</small>':''}${!c.available?' <small class="bad">Unavailable</small>':''}${c.dir?`<span class="path">${esc(c.dir)}</span>`:''}</div>
          <button class="link" data-act="copyplay" data-copy="${c.id}">${IC.play}Play this one</button>${c.main?'':`<button class="link" data-act="copydefault" data-copy="${c.id}">Make default</button>`}</div>`).join('')}</div>`:''}
        <h5>Launch options</h5>${launch}</section>
      <section><h4>Organise</h4>
        <h5>Tags</h5>
        <div class="frow">${tags.map(t=>`<button class="opt tag" data-tagdel="${esc(t)}" aria-label="Remove the tag ${esc(t)}">#${esc(t)} ×</button>`).join('')||'<span class="faint">No tags</span>'}</div>
        <div class="form inline"><input class="field" data-field="tagadd" placeholder="Add a tag" spellcheck="false" maxlength="40"><button class="pill" data-act="tagadd">Add</button></div>
        <h5>Collections</h5>
        <div class="frow">${cols.map(c=>`<button class="opt on" data-coldel="${esc(c)}" title="Take it out of ${esc(c)}">${esc(c)} ×</button>`).join('')||'<span class="faint">In no collection</span>'}${others.map(c=>`<button class="opt ghost" data-coladd="${esc(c)}">${IC.plus}${esc(c)}</button>`).join('')}</div>
        <div class="form inline"><input class="field" data-field="coladd" placeholder="New collection" spellcheck="false" maxlength="40"><button class="pill" data-act="coladd">Add</button></div></section>
      <section><h4>Customise</h4>
        <div class="arts">${ARTS.map(([k,l])=>`<div><button class="pill" data-art="${k}">Set ${l.toLowerCase()}</button>${cu[k]?`<button class="link" data-artreset="${k}">Use the original ${l.toLowerCase()}</button>`:''}</div>`).join('')}</div>
        <div class="btns"><button class="pill" data-act="rename">Rename</button><button class="pill" data-act="shortcut">Desktop shortcut</button>
        <button class="pill" data-act="${hidden?'unhide':'hide'}">${hidden?'Unhide':'Hide'}</button>
        ${launchedOnly(g)?'':'<button class="pill" data-act="uninstall">Uninstall</button>'}<button class="pill" data-act="removeg">Remove from Launched</button>
      </div></section>
    </div>
  </div>`;
  if(!d)invoke('details',{id:g.id}).then(x=>{if(DT.g===g&&view==='details'){DT.info=x;renderDetails()}}).catch(()=>{});
}
// after a change to a game: read the library again and redraw, keeping the page's place
function changed(msg){
  const top=$('#page').scrollTop;
  wanted=null;
  return relib(true).then(()=>{if(view==='details')$('#page').scrollTop=top;if(msg)toast(msg,2600)});
}
function setArt(g,kind){
  invoke('set_art',{id:g.id,kind}).then(done=>{if(done)changed(`The new ${kind} is set.`)}).catch(e=>toast(String(e),4500));
}
function resetArt(g,kind){
  invoke('reset_art',{id:g.id,kind}).then(()=>changed(`Back to the original ${kind}.`)).catch(e=>toast(String(e),4500));
}
function openRename(g){
  const d=DT.info,custom=d?.custom?.title;
  const el=sheet(`<h3>Rename</h3><p class="ask-text">The new name is used everywhere in Launched, and stays when your library is read again.</p>
    <input class="field wide" data-field="newname" value="${esc(g.title)}" maxlength="200" spellcheck="false" aria-label="New name">
    <div class="ask">${custom?`<button class="pill" data-act="renamereset">Use “${esc(d.source_title)}”</button>`:''}<button class="pill" data-act="close">Cancel</button><button class="pill go" data-act="renamesave">Save</button></div>`,'Rename '+g.title);
  const f=el.querySelector('input');f.focus();f.select();
}
function rename(g,title){
  closeSheet();
  invoke('rename',{id:g.id,title}).then(()=>changed(title?'Renamed.':'The original name is back.')).catch(e=>toast(String(e),4500));
}
function setLabels(g,collections,list){
  // the saved list is kept at once, so a second quick change builds on this one
  g[collections?'cols':'tags']=list.join('|');
  invoke('set_labels',{id:g.id,collections,labels:list}).then(saved=>{g[collections?'cols':'tags']=saved.join('|');return changed()}).catch(e=>{toast(String(e),4500);changed()});
}
function addLabel(g,collections){
  const f=$(`#page [data-field=${collections?'coladd':'tagadd'}]`),v=(f?.value||'').trim();
  if(!v){f?.focus();return}
  const list=split(collections?g.cols:g.tags);
  if(list.some(x=>x.toLowerCase()===v.toLowerCase())){toast(collections?`Already in ${v}.`:`Already tagged #${v}.`);return}
  setLabels(g,collections,[...list,v]);
}
function saveLaunch(g){
  const args=$('#page [data-field=largs]')?.value??'',wd=$('#page [data-field=lwd]')?.value??'';
  invoke('set_launch',{id:g.id,args,wd}).then(()=>changed('Launch options saved.')).catch(e=>toast(String(e),5000));
}
function shortcut(g){
  invoke('desktop_shortcut',{id:g.id}).then(name=>toast(`“${name}” is on your Desktop.`,3500)).catch(e=>toast(String(e),5000));
}

/* ---------- settings page ---------- */
const STABS=[['appearance','Appearance'],['general','General'],['bigpicture','Big Picture'],['artwork','Artwork'],['launchers','Launchers'],['data','Data'],['about','About']];
let ST='appearance';
const sw=(k,on)=>`<button class="sw${on?' on':''}" role="switch" aria-checked="${!!on}" data-sw="${k}"></button>`;
const row=(label,help,ctl,id)=>`<div class="set"${id?` id="${id}"`:''}><div class="lab"><b>${label}</b>${help?`<small>${help}</small>`:''}</div><div class="ctl">${ctl}</div></div>`;
const opts=(k,list,cur)=>`<div class="opts">${list.map(([v,l])=>`<button class="opt${v===cur?' on':''}" data-set="${k}" data-v="${esc(v)}">${esc(l)}</button>`).join('')}</div>`;
const range=(k,min,max,step,val,unit)=>`<div class="rng"><input type="range" class="range" min="${min}" max="${max}" step="${step}" value="${val}" data-range="${k}" data-unit="${unit}"><output>${fmtRange(val,unit)}</output></div>`;
const fmtRange=(v,unit)=>unit==='%'?Math.round(v*100)+'%':unit==='x'?(+v).toFixed(2)+'×':String(Math.round(v));
const btn=(l,a,cls='',extra='')=>`<button class="pill ${cls}" data-act="${a}"${extra}>${l}</button>`;
// a setting as the app reads it: Launched 2's own choice, then Launched 1's, then the default
const pref=k=>SET[k]??V1[k]??DEFAULTS[k];
function renderSettings(){
  $('#page').innerHTML=head('Settings','Make Launched yours.')+tabsHTML(STABS,ST,'stab')+`<div class="sets">${settingsBody()}</div>`;
  $$('#page .range').forEach(setRange);
  settingsLoad();
}
// what some tabs read from the app when they open
function settingsLoad(){
  if(ST==='general'&&!FY)recsInfo();
  if(ST==='general'||ST==='about')selfInfo();
  if(ST==='data')loadBackups();
  if(ST==='artwork')artInfo();
  if(ST==='launchers'){histInfo();emuInfo()}
}
function settingsBody(){
  const theme=pref('theme'),acc=String(set('accent')).toLowerCase();
  const sec=(t,rows)=>`<section><h4>${t}</h4>${rows}</section>`;
  switch(ST){
  case 'appearance':return sec('You',row('Your name','Used in the greeting on Home. Leave it empty to use the name from Launched 1, or your Windows name.',`<input class="field" data-field="name" value="${esc(set('name'))}" placeholder="${esc(V1.display_name||LIB.account||'')}" spellcheck="false" maxlength="40">`))+
    sec('Look',row('Theme','',opts('theme',[['Dark','Dark'],['Light','Light'],['Glass','Glass']],theme,true))+
      (theme==='Glass'?row('Clarity','How see-through Glass is.',range('glass_clarity',0,1,.01,pref('glass_clarity'),'%',true)):'')+
      row('Accent colour','Buttons, highlights and underlines.',`<div class="sws">${ACCENTS.map(([n,c])=>`<button class="swc${acc===c?' on':''}" style="--c:${c}" data-accent="${c}" aria-label="${n}" title="${n}"></button>`).join('')}</div>`)+
      row('Custom colour','Any colour as a hex code.',`<input class="field short" data-field="accent" value="${esc(ACCENTS.some(a=>a[1]===acc)?'':set('accent'))}" placeholder="#8754F5" spellcheck="false" maxlength="7">`))+
    sec('Interface',row('Reduce motion','Calmer transitions and no ambient animation.',sw('reduce_motion',set('reduce_motion'),true))+
      row('Interface scale','Makes everything larger or smaller.',range('ui_scale',.8,1.6,.05,set('ui_scale'),'x',true))+
      row('Card size','Size of covers in the Library grid.',range('card_size',.7,1.5,.05,set('card_size'),'x',true)))+
    sec('Setup',row('Run setup again','Walk through the first-run setup once more.',btn('Run setup','setup')));
  case 'general':return sec('Startup and window',row('Start with Windows','Only for your Windows account.',sw('start_with_windows',pref('start_with_windows'),true))+
      row('Start minimised to tray','Only applies when the close button hides to the tray.',sw('start_minimized',pref('start_minimized'),true))+
      row('Close button hides to tray','Launched keeps running in the notification area. Right-click its icon to play a recent game or quit.',sw('close_to_tray',pref('close_to_tray'),true))+
      row('When a game starts','What Launched does when you press Play. Out of the way, it uses almost nothing while you play.',opts('on_game_start',[['tray','Close to tray'],['minimise','Minimise'],['stay','Stay open']],gameStart())))+
    sec('Play time',row('Record play time','Launched notices when a game is running and keeps the time, even for games started elsewhere. Utilities that run all the time are left out; you can change that per game.',sw('track_play',set('track_play'),true)))+
    sec('Games you might like',row('Show games you might like','Adds a For you page. Suggestions are worked out on this PC from the games you play.',sw('recs_on',set('recs_on'),true))+
      row('Ask Steam for tags','Sends the Steam app ids of up to 30 of your most played Steam games, for closer suggestions. Only with suggestions on.',sw('recs_tags',set('recs_on')&&set('recs_tags'),true).replace('<button','<button'+(set('recs_on')?'':' disabled')))+
      `<div class="recsinfo">${recsHTML()}</div>`)+
    (TG?sec('Friends',row('Play together','Join friends with a code and pick a game you all have. Off: nothing connects.',sw('together_on',pref('together_on'),true))):'')+
    sec('Updates',row('Check for updates on startup','A newer Launched downloads in the background.',sw('check_updates_on_start',pref('check_updates_on_start'),true))+
      row('Install updates automatically','A downloaded update installs when you close Launched.',sw('auto_install_updates',pref('auto_install_updates'),true))+
      `<div class="selfupd">${selfHTML()}</div>`)+
    sec('Hidden games',HIDDEN.length?HIDDEN.slice().sort((a,b)=>a.n.localeCompare(b.n)).map(g=>row(esc(g.title),esc(plat(g)),`<button class="pill" data-unhide="${g.id}">Show again</button>`)).join('')
      :row('No hidden games','Hide a game from its menu to keep it out of sight. It will be listed here.',''));
  case 'bigpicture':return sec('Big Picture',row('Use Big Picture','Turn off to remove it completely.',sw('big_picture',bpOn(),true))+(!bpOn()?'':row('Big Picture mode','A full-screen view made for the couch and a controller.',btn('Open Big Picture','bigpicture','go'))+
      row('Start in Big Picture','Open straight into Big Picture.',sw('bp_start',pref('bp_start'),true))+
      row('Shortcut','Switch to Big Picture from anywhere in Launched.','<kbd class="big">F10</kbd>')))+(!bpOn()?'':
    sec('Controller',row('Use a controller','Navigate with a gamepad when one is connected. Start opens Big Picture while Launched is in front.',sw('bp_pad',pref('bp_pad'),true))+
      row('Open with the Guide button','Press the controller\'s Guide button to bring Launched forward in Big Picture, even from another program.',sw('bp_guide',pref('bp_guide'),true))));
  case 'artwork':return sec('Online lookup',row('Fetch artwork and details','Covers, backgrounds, logos and descriptions from the Steam, Microsoft and GOG stores, by the ids your games already have. Off: only pictures already on this PC are used.',sw('online_metadata',pref('online_metadata'),true))+
      row('SteamGridDB API key','Optional, your own, for pictures the stores do not have. Kept on this PC only, never exported.',`<input class="field" type="password" data-field="sgdb" placeholder="${ART_STATE?.has_key?'A key is saved. Paste a new one, or clear it':'Paste your key'}" spellcheck="false" autocomplete="off" maxlength="100"><button class="pill" data-act="sgdbsave">Save</button>`))+
    `<div class="artinfo">${artHTML()}</div>`;
  case 'launchers':return sec('Recorded launcher hours',row('Import hours when Launched opens','Reads the hours and dates your launchers saved on this PC. Nothing is sent anywhere, and nothing is ever added twice.',sw('import_launcher_playtime',pref('import_launcher_playtime'),true))+
      `<div class="histinfo">${histHTML()}</div>`+
      row('Sync recorded hours',HIST?.at?`Last read ${timeText(HIST.at)}`:'',btn(HIST_BUSY?'Reading…':'Sync now','histsync','',HIST_BUSY?' disabled':'')))+
    sec('Emulators',`<div class="emus">${emusHTML()}</div>`)+
    sec('History from other launchers',row('Import playtime file','A JSON or CSV file with titles and hours, exported from another launcher or written by hand.',btn('Import playtime file…','histfile')));
  case 'data':return sec('Backups',row('Automatic backups','Once a day, while Launched is open.',sw('auto_backup',pref('auto_backup'),true))+
      row('Backups to keep','',range('backups_to_keep',1,30,1,pref('backups_to_keep'),'',true))+
      row('Back up now',BK?.last?`Last backup ${timeText(BK.last)}`:'',btn('Back up now','bknow')+btn('Open backup folder','bkopen'))+
      `<div class="bklist">${bkHTML()}</div>`)+
    sec('Import and export',row('Export library data','Favourites, hidden games, names, tags, collections, launcher hours and settings. Never your API key.',btn('Export…','export'))+
      row('Import library data','A file exported from Launched 1 or 2. It only adds: favourites, tags and collections are added, nothing is taken away.',btn('Import…','import')))+
    sec('Storage',row('Launched data',`<span class="path">${esc(LIB.data||'')}</span>`,'<button class="pill" data-act="opendata">Open data folder</button>')+
      row('Launched 1 library',LIB.source?`<span class="path">${esc(LIB.source)}</span>`:'Not found on this PC',`<span class="faint">${LIB.source?'Imported, read-only':''}</span>`));
  case 'about':return sec('Launched',row(`Launched ${esc(LIB.version||'')}`,'A fast, quiet game launcher for Windows.',btn('Open project page','project'))+`<div class="selfupd">${selfHTML()}</div>`)+
    sec('Keyboard shortcuts',[['Ctrl K','Search'],['Ctrl 1, 2, 3, 4','Play, Library, Statistics, For you'],['← →','Browse covers'],['↑ ↓','Change shelf'],['Enter','Play'],['F','Favorite'],['R','Surprise me'],['Shift F10','Game menu'],['F10','Big Picture'],['F11','Full screen'],['Ctrl F','Search'],['Alt ← →','Back and forward'],['Esc','Close or go back']]
      .filter(([k])=>k!=='F10'||bpOn()).map(([k,l])=>row(l,'',`<kbd class="big">${k}</kbd>`)).join(''));
  }
  return '';
}
/* updating Launched itself */
let SELF=null;
function selfInfo(){invoke('app_update').then(v=>{SELF=v;selfShow()}).catch(()=>{})}
function selfShow(){$$('.selfupd').forEach(el=>el.innerHTML=selfHTML())}
function selfHTML(){
  const u=SELF;
  if(!u)return row('Installed version',`Launched ${esc(LIB.version||'')}`,'');
  const pct=u.progress&&u.progress[1]?Math.round(u.progress[0]/u.progress[1]*100):null;
  const busy=u.checking||u.downloading;
  const ctl=u.ready?btn('Restart to update','updrestart','go')
    :u.available&&!u.can_self_update?btn('Get the installer','updinstaller','go')
    :btn(u.checking?'Checking…':u.downloading?`Downloading${pct!=null?' '+pct+'%':'…'}`:'Check now','updcheck','',busy?' disabled':'');
  const notes=u.available?'<button class="link" data-act="updnotes">What\'s new</button>':'';
  return row('Installed version',`Launched ${esc(u.version)}${u.portable?' (portable)':''}${u.message?`<br>${esc(u.message)}`:''}`,ctl+notes);
}
/* backups */
let BK=null;
function loadBackups(){invoke('backups').then(v=>{BK=v;if(view==='settings'&&ST==='data'){$('.sets').innerHTML=settingsBody();$$('.sets .range').forEach(setRange)}}).catch(e=>{const el=$('.bklist');if(el)el.innerHTML=`<p class="faint">${esc(String(e))}</p>`})}
function bkHTML(){
  if(!BK)return '<p class="faint">Reading backups…</p>';
  if(!BK.list.length)return '<p class="faint">No backups yet.</p>';
  return `<div class="bks">${BK.list.slice(0,10).map(b=>row(esc(b.made)+(b.before_restore?' · kept before a restore':''),bytes(b.bytes),btn('Restore…','bkrestore','',` data-name="${esc(b.name)}"`))).join('')}</div>`;
}
function askRestore(name){
  const b=BK?.list.find(x=>x.name===name);if(!b)return;
  sheet(`<h3>Restore the backup from ${esc(b.made)}?</h3><p class="ask-text">Your library goes back to how it was then: games, favourites, names, tags, collections, recorded play time and settings. The library as it is now is saved as a backup first, so you can come back to it.</p>
    <div class="ask"><button class="pill" data-act="close">Cancel</button><button class="pill go" data-act="bkdo" data-name="${esc(name)}">Restore</button></div>`,'Restore a backup');
}
/* artwork */
let ART_STATE=null;
function artInfo(){invoke('art_state').then(v=>{ART_STATE=v;const el=$('.artinfo');if(el)el.innerHTML=artHTML();const f=$('[data-field=sgdb]');if(f&&v.has_key)f.placeholder='A key is saved. Paste a new one, or clear it'}).catch(()=>{})}
function artHTML(){
  const a=ART_STATE,l=a?.last;
  const last=!a?'':a.running?'Looking for artwork now. Covers fill in as they arrive.':l?`Last look ${timeText(l.at)}: ${plural(l.files||0,'picture')} and ${plural(l.details||0,'description')} found for ${plural(l.games||0,'game')}.${l.offline?' Offline at the time.':''}${l.warning?' '+esc(l.warning):''}`:'Not run yet.';
  return `<section><h4>Cache</h4>${row('Look for missing artwork',last,btn(a?.running?'Looking…':'Look now','artnow','',a?.running?' disabled':''))+
    row('Refresh all artwork','Asks again for every game, also where nothing is missing. Your own pictures stay.',btn('Refresh covers','artforce'))+
    row('Clear artwork cache',a?`${bytes(a.bytes||0)} downloaded. Fetched again when needed; your own pictures and Launched 1's stay.`:'',btn('Clear artwork cache','artclear'))}</section>`;
}
/* launcher history */
let HIST=null,HIST_BUSY=false;
const LAUNCHERS=[['steam','Steam'],['epic','Epic Games'],['xbox','Xbox'],['gog','GOG Galaxy']];
function histInfo(){invoke('history_state').then(v=>{if(v)HIST=v;if(view==='settings'&&ST==='launchers'){const el=$('.histinfo');if(el)el.innerHTML=histHTML()}}).catch(()=>{})}
function histHTML(){
  const st=p=>HIST?.launchers?.find(l=>l.platform===p);
  const said=s=>!s?'Not read yet.':s.status.state==='read'?`${plural(s.status.with_time,'game')} with hours`+(s.status.with_last_played?`, ${s.status.with_last_played} with dates`:''):s.status.state==='not_found'?'Not installed, or not signed in on this account.':s.status.state==='no_data'?esc(s.hint):'Could not be read: '+esc(s.status.reason||'');
  return LAUNCHERS.map(([p,l])=>{const s=st(p),mine=GAMES.filter(g=>g.platform===p);return row(l,`${said(s)}${mine.length?` · ${plural(mine.length,'game')} in your library`:''}`,`<button class="pill" data-act="histopen" data-p="${p}">Open launcher</button>`)}).join('');
}
function histSync(){
  if(HIST_BUSY)return;HIST_BUSY=true;if(ST==='launchers')$('.sets').innerHTML=settingsBody();
  invoke('history_sync').then(r=>{HIST=r;toast(r.games?`Hours read for ${plural(r.games,'game')}.`:'No launcher had hours for games in your library.',4000)})
    .catch(e=>toast(String(e),5000)).finally(()=>{HIST_BUSY=false;if(view==='settings'&&ST==='launchers')$('.sets').innerHTML=settingsBody()});
}
/* ---------- emulators ---------- */
let EMUS=null;
function emuInfo(){invoke('emulators').then(v=>{EMUS=v||[];const el=$('.emus');if(el)el.innerHTML=emusHTML()}).catch(()=>{})}
function emusHTML(){
  return (EMUS||[]).map((e,i)=>row(esc(e.name),`<span class="path">${esc(e.rom_dir)}</span>`,btn('Edit','emuedit','',` data-i="${i}"`)+btn('Remove','emudel','',` data-i="${i}"`))).join('')
    +row('Add an emulator','Every ROM with a matching extension in the folder becomes a game.',btn('Add emulator…','emuadd'));
}
let EMU=-1;
function emuSheet(i){
  EMU=i;
  const e=EMUS?.[i]||{name:'',exe:'',rom_dir:'',extensions:'',args:'{rom}'};
  const field=(k,label,help,ph,browse)=>row(label,help,`<input class="field" data-field="emu_${k}" value="${esc(e[k])}" placeholder="${ph}" aria-label="${label}" spellcheck="false" autocomplete="off">${browse?btn('Browse…','emupick','',` data-k="${k}"`):''}`);
  sheet(`<h3>${i<0?'Add an emulator':'Edit emulator'}</h3><div class="setup">${field('name','Name','','PlayStation 2')}${field('exe','Emulator program','','C:\\Emulators\\emulator.exe',true)}${field('rom_dir','ROM folder','','D:\\ROMs',true)}${field('extensions','Extensions','Separated by spaces.','iso cue chd')}${field('args','Arguments','{rom} is replaced by the ROM.','{rom}')}</div>
    <div class="ask"><button class="pill" data-act="close">Cancel</button><button class="pill go" data-act="emusave">Save</button></div>`,'Emulator');
}
function emuStore(list){
  return invoke('save_emulators',{list}).then(()=>{emuInfo();reload()});
}
/* ---------- the first-run setup, and again from Settings ---------- */
let TG=false;
const bpOn=()=>pref('big_picture')!==false;
const gameStart=()=>['tray','minimise','stay'].includes(SET.on_game_start)?SET.on_game_start:SET.minimize_on_launch===false?'stay':'tray';
// settings the app reads with `set`, which never takes Launched 1's value
const OWN=['name','accent','ui_scale','card_size','reduce_motion','track_play','recs_on','recs_tags'];
const setupGet=k=>k==='on_game_start'?gameStart():OWN.includes(k)?set(k):pref(k);
function setupSet(k,v){
  if(k==='name'){save(k,v);NAME=v||V1.display_name||LIB.account||'Player';greet(greeting(new Date().getHours()));return}
  const done=saveNow(k,v).then(()=>{
    if(k==='start_with_windows'||k==='start_minimized')return invoke('set_startup',{on:!!pref('start_with_windows'),minimized:!!pref('start_minimized')});
    if(k==='online_metadata'&&v)invoke('art_refresh',{id:null,force:false}).catch(()=>{});
  });
  if(['theme','accent','reduce_motion'].includes(k))applyLook();
  if(k==='ui_scale')invoke('zoom',{scale:v}).catch(()=>{});
  if(['big_picture','bp_pad','bp_guide'].includes(k))padSync();
  if(['track_play','recs_on','recs_tags'].includes(k)){if(k==='recs_on'&&!v)SET.recs_tags=false;FY=null;WEEK=null;navBar()}
  if(k==='together_on'&&TG)Together.set(v);
  return done;
}
function openSetup(){
  if(typeof Setup==='undefined'||Setup.isOpen())return;
  closeSearch();closeSheet();closeMenu();
  if(TG)Together.close();
  artInfo();
  Setup.open({
    get:setupGet,set:setupSet,
    games:()=>GAMES.map(g=>({id:g.id,title:g.title,platform:g.platform,size:g.size,cover:g.cover?art('c',g):null})),
    searching:()=>!!LIB.searching,
    displayName:()=>V1.display_name||LIB.account||'',
    together:()=>TG,
    hasKey:()=>!!(ART_STATE?.has_key||V1.has_artwork_key),
    artKey:key=>invoke('art_key',{key}).then(artInfo),
    windowOp:op=>invoke('window_op',{op}).catch(()=>{}),
    finish:()=>{
      saveNow('setup_done',true).catch(e=>toast(String(e),4000));
      if(view==='settings'){$('.sets').innerHTML=settingsBody();$$('.sets .range').forEach(setRange)}
    },
  });
}
// switches the app acts on as soon as they change
function switched(k,on,b){
  const back=()=>{SET[k]=!on;b.classList.toggle('on',!on);b.setAttribute('aria-checked',!on)};
  if(k==='start_with_windows'||k==='start_minimized'){
    saveNow(k,on).then(()=>invoke('set_startup',{on:!!pref('start_with_windows'),minimized:!!pref('start_minimized')})).catch(e=>{back();saveNow(k,!on).catch(()=>{});toast(String(e),5000)});
    return true;
  }
  if(k==='big_picture'){saveNow(k,on).then(()=>{padSync();if(view==='settings'){$('.sets').innerHTML=settingsBody()}}).catch(e=>{back();toast(String(e),4000)});return true}
  if(k==='together_on'){saveNow(k,on).then(()=>Together.set(on)).catch(e=>{back();toast(String(e),4000)});return true}
  if(['close_to_tray','auto_backup','online_metadata','import_launcher_playtime','check_updates_on_start','auto_install_updates','bp_start'].includes(k)){
    saveNow(k,on).then(()=>{if(k==='online_metadata'&&on)invoke('art_refresh',{id:null,force:false}).then(artInfo).catch(()=>{})}).catch(e=>{back();toast(String(e),4000)});
    return true;
  }
  if(k==='bp_pad'||k==='bp_guide'){saveNow(k,on).then(padSync).catch(e=>{back();toast(String(e),4000)});return true}
  return false;
}
// the controller watch runs only while Big Picture wants it
function padSync(){invoke('pad_watch',{on:bpOn()&&!!(pref('bp_pad')||pref('bp_guide'))}).catch(()=>{})}
// the page tabs; For you is one only while suggestions are switched on
const navHTML=()=>[['home','Play'],['library','Library'],['stats','Statistics'],...(set('recs_on')?[['foryou','For you']]:[])].map(([k,l])=>`<button${view===k?' class="on"':''} data-nav="${k}">${l}</button>`).join('')+'<i class="ink"></i>';
function navBar(){const n=$('nav');if(!n)return;n.innerHTML=navHTML();ink(n)}
// what the suggestions send, and to whom, read from the app; shown in Settings
function recsHTML(){
  const v=FY;
  if(!v)return '<p class="faint">Reading what suggestions send…</p>';
  return `${v.hint&&v.on&&!v.tag_lookup?`<p class="note">${esc(v.hint)}</p>`:''}<div class="disc"><p class="faint">Nothing leaves this PC until suggestions are switched on. Then Launched asks these stores, at most once a day:</p>
    <div class="dl">${v.disclosure.map(d=>`<div><b>${esc(d.store)}</b><small>${esc(d.host)}</small><p>${esc(d.purpose)}</p><p class="faint">Sent: ${esc(d.sent)}</p></div>`).join('')}</div>
    <p class="faint">Prices are for ${esc(v.region)}, from your Windows region setting.${v.at?` Suggestions as of ${timeText(v.at)}.`:''}</p></div>`;
}
function recsInfo(){
  invoke('for_you',{refresh:false}).then(v=>{FY=v;const el=$('.recsinfo');if(el)el.innerHTML=recsHTML();if(fyDue(v))fyRefresh()}).catch(()=>{});
}
// the platform order for the Platform sort: moved up and down, saved, or set back
function openPlatOrder(){sheet('<div class="porder"></div>','Platform order');platSheet()}
function platSheet(){
  const el=$('#sheet .porder');if(!el)return;
  const present=new Set([...GAMES,...HIDDEN].map(g=>g.platform));
  const list=platOrder().filter(p=>present.has(p));
  el.innerHTML=`<h3>Platform order</h3><p class="ask-text">Games are grouped by platform in this order, A to Z inside each.</p>
    <ol>${list.map((p,i)=>`<li><span>${esc(platName(p))}</span><button class="round small" data-act="platup" data-p="${esc(p)}" aria-label="Move ${esc(platName(p))} up"${i?'':' disabled'}>${IC.up}</button><button class="round small" data-act="platdown" data-p="${esc(p)}" aria-label="Move ${esc(platName(p))} down"${i<list.length-1?'':' disabled'}>${IC.down}</button></li>`).join('')}</ol>
    <div class="ask"><button class="pill" data-act="platreset">Restore default</button><button class="pill go" data-act="close">Done</button></div>`;
}
function movePlat(p,d){
  const present=new Set([...GAMES,...HIDDEN].map(g=>g.platform));
  const list=platOrder().filter(x=>present.has(x)),i=list.indexOf(p),j=i+d;
  if(i<0||j<0||j>=list.length)return;
  [list[i],list[j]]=[list[j],list[i]];
  SET.lib_platform_order=list;save('lib_platform_order',list);
  platSheet();$(`#sheet [data-act=${d<0?'platup':'platdown'}][data-p="${CSS.escape(p)}"]`)?.focus();
  if(view==='library')libResults();
}
function setRange(r){if(!r)return;const p=(r.value-r.min)/(r.max-r.min)*100;r.style.setProperty('--p',p+'%');const o=r.nextElementSibling;if(o?.tagName==='OUTPUT')o.textContent=fmtRange(r.value,r.dataset.unit)}

/* ---------- search ---------- */
const S={open:false,hits:[],at:0,shown:0};
const norm=s=>s.normalize('NFKD').replace(/[̀-ͯ]/g,'').toLowerCase().replace(/[^a-z0-9]+/g,' ').trim();
function openSearch(){
  if(S.open)return;
  closeSheet();closeMenu();S.open=true;
  const box=$('#search'),q=box.querySelector('input');
  box.hidden=false;q.value='';find('');q.focus();
  motion(box.querySelector('.panel'),{opacity:0,transform:'translateY(-18px) scale(.97)'},{duration:420});
}
function closeSearch(){if(!S.open)return;S.open=false;$('#search').hidden=true;document.activeElement?.blur?.()}
const PAGE=40;
const hitHTML=(g,i)=>`<button class="hit${i===S.at?' on':''}" data-hit="${i}" role="option"><span class="mini">${cover(g,true)}</span><span>${esc(g.title)}</span><small>${esc(plat(g))}</small></button>`;
// results are drawn a page at a time; more appear as the list is scrolled
function moreHits(){
  const box=$('#search .hits'),next=S.hits.slice(S.shown,S.shown+PAGE);
  box.insertAdjacentHTML('beforeend',next.map((g,k)=>hitHTML(g,S.shown+k)).join(''));
  S.shown+=next.length;
}
function find(q){
  const n=norm(q),tight=n.replace(/ /g,'');
  let list=GAMES;
  if(n)list=list.filter(g=>g.n.includes(n)||g.t.includes(tight));
  S.hits=[...list].sort((a,b)=>n&&(b.n.startsWith(n)-a.n.startsWith(n))||(b.last||0)-(a.last||0)||a.n.localeCompare(b.n));
  S.at=0;S.shown=0;
  const box=$('#search .hits');box.scrollTop=0;
  if(!S.hits.length){box.innerHTML=`<p class="empty">${GAMES.length?'No game matches that.':'Your library is empty.'}</p>`;return}
  box.textContent='';moreHits();
}
let findQ=null;
function findSoon(q){if(findQ===null)requestAnimationFrame(()=>{const v=findQ;findQ=null;find(v)});findQ=q}
function hitMove(d){
  if(!S.hits.length)return;
  const box=$('#search .hits');box.querySelector('.hit.on')?.classList.remove('on');
  S.at=(S.at+d+S.hits.length)%S.hits.length;
  while(S.at>=S.shown)moreHits();
  const el=box.querySelector(`[data-hit="${S.at}"]`);el.classList.add('on');el.scrollIntoView({block:'nearest'});
}
function pick(g){
  closeSearch();if(!g||spinning)return;
  if(view!=='home')go('home');
  let k=shelf;
  if(!SHELVES[k][1]().includes(g))k=shelfKeys().find(s=>SHELVES[s][1]().includes(g));
  if(!k){openDetails(g);return}
  if(k!==shelf){shelf=k;shelfBar();redeal(SHELVES[k][1]())}
  let i=items.indexOf(g);
  if(i<0){redeal(SHELVES[k][1]());i=items.indexOf(g)}
  if(i===sel&&R.hi>=0){show();return}
  sel=i;show();
}
function closeSheet(){const el=$('#sheet');if(!el.hidden){el.hidden=true;el.textContent=''}}

/* ---------- build the page ---------- */
function start(lib){
  LIB=lib;NAME=lib.name||'Player';GAMES=lib.games||[];HIDDEN=lib.hidden||[];ARTV=lib.artv||'';
  SET=lib.settings&&typeof lib.settings==='object'?lib.settings:{};V1=lib.v1&&typeof lib.v1==='object'?lib.v1:{};
  applyLook();
  [...GAMES,...HIDDEN].forEach(g=>{byId.set(g.id,g);g.n=norm(g.title);g.t=g.n.replace(/ /g,'')});
  $('header').innerHTML=`<div class="brand" data-tauri-drag-region>${MARK}<em>Launched</em></div><nav>${navHTML()}</nav>
  <div class="tools" data-tauri-drag-region><button class="search" data-act="search">${IC.search}<span>Search</span><kbd>Ctrl K</kbd></button><button class="round" id="gear" data-act="settings" aria-label="Settings">${IC.set}</button>
  <div class="win">${[['min','Minimise'],['max','Maximise'],['close','Close']].map(([n,l])=>`<button data-win="${n}" aria-label="${l}">${IC[n==='close'?'x':n]}</button>`).join('')}</div></div>`;
  const hello=greeting(new Date().getHours());
  greet(hello);
  $('.actions').innerHTML=`<button class="play" data-act="play"></button><button class="round heart" data-act="fav" aria-label="Favorite">${IC.heart}</button><button class="round" data-act="more" aria-label="More" aria-haspopup="menu">${IC.more}</button>`;
  if(!SHELVES[shelf][1]().length)shelf=Object.keys(SHELVES).find(k=>SHELVES[k][1]().length)||'recent';
  items=SHELVES[shelf][1]();
  shelfBar();
  $('.hints').innerHTML=`<span><kbd data-key="ArrowLeft">${arrow('M15 5l-7 7 7 7')}</kbd><kbd data-key="ArrowRight">${arrow('M9 5l7 7-7 7')}</kbd><label>Browse</label></span><span><kbd data-key="ArrowUp">${arrow('M5 15l7-7 7 7')}</kbd><kbd data-key="ArrowDown">${arrow('M5 9l7 7 7-7')}</kbd><label>Shelf</label></span><span><kbd data-key="Enter">Enter</kbd><label>Play</label></span><span><kbd data-key="f">F</kbd><label>Favorite</label></span><span><kbd data-key="r">R</kbd><label>Surprise me</label></span>`;
  $('#search .find').innerHTML=`${IC.search}<input placeholder="Search your library" autocomplete="off" spellcheck="false" aria-label="Search your library"><kbd>Esc</kbd>`;
  $('#search .hits').addEventListener('scroll',e=>{const b=e.target;if(S.shown<S.hits.length&&b.scrollTop+b.clientHeight>b.scrollHeight-200)moreHits()},{passive:true});

  // opening sequence: top to bottom, then the covers are dealt in
  $$('.brand,nav button,.tools>*').forEach((el,i)=>motion(el,{opacity:0,transform:'translateY(-30px) scale(.8)'},{delay:60+i*55}));
  const real=$$('h1>i'),shade=$$('h1 .shade i');
  real.forEach((el,i)=>{const f={opacity:0,transform:'translateX(-.6em) scale(1.5)'},o={delay:200+i*28,duration:480};motion(el,f,o);motion(shade[i],f,o)});
  $$('.chip,.dice,.hints span').forEach((el,i)=>motion(el,{opacity:0,transform:'translateY(22px)'},{delay:620+i*50}));
  deal(720);hoursList();say(hello[2],620);
  if(items.length){
    $$('.actions>*').forEach((el,i)=>motion(el,{opacity:0,transform:'translateY(36px) scale(.5)'},{delay:740+i*70}));
    show(true);
  }else{
    emptyState();
    motion($('.title').firstElementChild,{opacity:0,transform:'perspective(800px) translateX(-34px) rotateY(48deg)',filter:'blur(10px)'},{delay:560,duration:900});
  }
  ink($('nav'));ink($('.shelves .tabs'));
  $$('.ink').forEach(l=>motion(l,{opacity:0},{delay:800}));
  if(lib.note)setTimeout(()=>toast(lib.note,6000),900);
  setTimeout(()=>loadUpdates(false),2500);
  if(TAURI){
    for(const ev of ['library-changed','played','searching'])TAURI.event.listen(ev,reload);
    // artwork arriving in the background: tiles fill in, a few at a time
    let arts;TAURI.event.listen('art',()=>{if(!arts)arts=setTimeout(()=>{arts=null;relib().catch(()=>{})},1800)});
    // pictures that arrived while the page was still loading sent their news to nobody
    setTimeout(()=>{if(GAMES.some(g=>!g.cover))relib().catch(()=>{})},5000);
    TAURI.event.listen('art-done',()=>{if(view==='settings'&&ST==='artwork')artInfo()});
    TAURI.event.listen('app_update',e=>{SELF=e.payload;selfShow()});
    TAURI.event.listen('notice',e=>toast(String(e.payload),5000));
    TAURI.event.listen('pad',e=>{if(typeof BigPicture==='undefined'||!bpOn()||(typeof Setup!=='undefined'&&Setup.isOpen()))return;if(e.payload==='guide'&&!pref('bp_guide'))return;BigPicture.pad(e.payload)});
    TAURI.event.listen('uninstalled',e=>{SPACE=null;toast(`${e.payload?.title||'The game'} was uninstalled.`,4000);reload()});
    let sizing;
    TAURI.event.listen('sizes',()=>{if(view==='library'&&LT==='space'&&!sizing)sizing=setTimeout(()=>{sizing=null;spaceBody(true)},1500)});
  }
  bpInit();padSync();togetherInit();
  if(!SET.setup_done&&!(V1.setup_done??!!lib.source))setTimeout(openSetup,1400);
  else if(bpOn()&&pref('bp_start')&&typeof BigPicture!=='undefined')setTimeout(()=>BigPicture.open(),300);
  requestAnimationFrame(()=>invoke('ready').catch(()=>{}));
}
/* ---------- Play together ---------- */
// nothing of it shows unless the app has a group server
function togetherInit(){
  invoke('together_enabled').then(async on=>{
    if(!on||typeof Together==='undefined')return;
    TG=true;
    await Together.init({invoke,listen:(name,fn)=>TAURI.event.listen(name,fn),games:()=>GAMES,play,
      name:()=>NAME,motion,backdrop:g=>{if(g)backdrop(g);else{wanted=null;const b=view==='details'?DT.g:items[sel];if(b)backdrop(b)}},cover:g=>cover(g,true,true),coverUrl:g=>g.cover?art('c',g)+'&cors=1':null,
      on:()=>pref('together_on')!==false,
      onOpen:()=>{closeSearch();closeSheet();closeMenu()}});
    if(view==='settings'){$('.sets').innerHTML=settingsBody();$$('.sets .range').forEach(setRange)}
  }).catch(()=>{});
}
/* ---------- Big Picture ---------- */
function bpInit(){
  if(typeof BigPicture==='undefined')return;
  BigPicture.init({games:()=>GAMES,art,play,favorite,plat,hush,setting:k=>pref(k),calm:()=>calm,
    onOpen:()=>{closeSearch();closeSheet();closeMenu()},
    fullscreen:on=>TAURI?.window?.getCurrentWindow?TAURI.window.getCurrentWindow().setFullscreen(on):undefined});
}
// The greeting. Its shadow is drawn once, on a still copy of the words underneath, so the
// flowing name does not make the whole heading's shadow be recomputed many times a second.
function greet(hello){
  const letters=(t,c)=>[...t].map(ch=>`<i${c?` class="${c}"`:''}>${esc(ch)}</i>`).join('');
  const h1=$('h1');
  h1.innerHTML=`<span class="shade" aria-hidden="true">${letters(hello[0])+letters(NAME)+letters(hello[1])}</span>`+letters(hello[0])+letters(NAME,'name')+letters(hello[1]);
  h1.setAttribute('aria-label',hello[0]+NAME+hello[1]);
}

/* ---------- input ---------- */
document.addEventListener('click',e=>{
  const b=e.target.closest('button');
  if(!b){if(e.target.classList?.contains('veil')){closeSearch();closeSheet()}return}
  const d=b.dataset;
  if(d.m)menuAct(d.m);
  else if(d.o!==undefined){const f=M.pick;closeMenu(true);f?.(d.o)}
  else if(d.unhide){const g=byId.get(+d.unhide);if(g)hideGame(g,false)}
  else if(d.remove)removeGame(+d.remove);
  else if(d.win)invoke('window_op',{op:d.win}).catch(()=>{});
  else if(d.nav)go(d.nav);
  else if(d.hit!==undefined)pick(S.hits[+d.hit]);
  else if(d.uninstall)doUninstall(+d.uninstall,+d.inst,d.kind);
  else if(d.spun){const g=byId.get(+d.spun);if(g)uninstall(g,+d.inst)}
  else if(d.upd||d.updplay){const play=!!d.updplay;invoke('open_update',{appid:+(d.upd||d.updplay),play}).then(()=>{closeSheet();toast(play?'Steam will update the game, then start it.':'Opened the game in Steam.',3500)}).catch(e=>toast(String(e),4500))}
  else if(d.ltab){if(d.ltab!==LT){remember();LT=d.ltab}renderPage('library',true)}
  else if(d.offer)invoke('open_offer',{url:d.offer}).catch(e=>toast(String(e),4000));
  else if(d.art&&DT.g)setArt(DT.g,d.art);
  else if(d.artreset&&DT.g)resetArt(DT.g,d.artreset);
  else if(d.tagdel!==undefined&&DT.g)setLabels(DT.g,false,split(DT.g.tags).filter(t=>t!==d.tagdel));
  else if(d.coldel!==undefined&&DT.g)setLabels(DT.g,true,split(DT.g.cols).filter(c=>c!==d.coldel));
  else if(d.coladd!==undefined&&DT.g)setLabels(DT.g,true,[...split(DT.g.cols),d.coladd]);
  else if(d.track){const on=!b.classList.contains('on');b.classList.toggle('on',on);b.setAttribute('aria-checked',on);
    invoke('set_track',{id:+d.track,on}).then(()=>{if(DT.info)DT.info.track=on}).catch(e=>toast(String(e),4000))}
  else if(d.act==='close')closeSheet();
  else if(d.act)pageAct(d.act,b)||act(d.act,b);
  else if(d.shelf)setShelf(d.shelf);
  else if(d.i!==undefined&&!spinning)select(+d.i);
  else if(d.open)openDetails(byId.get(+d.open));
  else if(d.sort){LS.sort=d.sort;save('lib_sort',d.sort);pickTab(b.parentElement,'sort',d.sort);libResults()}
  else if(d.libview){save('lib_view',d.libview);LS.view=d.libview;b.parentElement.querySelectorAll('button').forEach(x=>x.classList.toggle('on',x===b));libResults()}
  else if(d.drop){const el=$('.libfilters');openList(b,el._opts[d.drop],LS[d.drop],v=>{LS[d.drop]=v;libFilters();libResults()})}
  else if(d.filter){LS[d.filter]=!LS[d.filter];libFilters();libResults()}
  else if(d.col!==undefined){LS.col=LS.col===d.col?'':d.col;libFilters();libResults()}
  else if(d.tagf!==undefined){LS.tag=LS.tag===d.tagf?'':d.tagf;libFilters();libResults()}
  else if(d.range){if(d.range!==SR)remember();SR=d.range;pickTab(b.parentElement,'range',d.range);statsBody()}
  else if(d.stab){if(d.stab!==ST)remember();ST=d.stab;pickTab(b.parentElement,'stab',d.stab);$('.sets').innerHTML=settingsBody();$$('.sets .range').forEach(setRange);settingsLoad();motion($('.sets'),{opacity:0,transform:'translateY(12px)'},{duration:450})}
  else if(d.sw){if(b.disabled)return;const on=!b.classList.contains('on');b.classList.toggle('on',on);b.setAttribute('aria-checked',on);
    if(switched(d.sw,on,b)){}
    else if(['track_play','recs_on','recs_tags'].includes(d.sw)){if(d.sw==='recs_on'&&!on)SET.recs_tags=false;FY=null;WEEK=null;saveNow(d.sw,on).then(()=>{if(d.sw.startsWith('recs'))recsInfo()}).catch(e=>toast(String(e),4000));if(d.sw==='recs_on'){navBar();$('.sets').innerHTML=settingsBody()}}
    else save(d.sw,on);
    if(d.sw==='reduce_motion')applyLook()}
  else if(d.set){save(d.set,d.v);b.parentElement.querySelectorAll('.opt').forEach(x=>x.classList.toggle('on',x===b));if(d.set==='theme'){applyLook();if(view==='settings'&&$('#sheet').hidden){$('.sets').innerHTML=settingsBody();$$('.sets .range').forEach(setRange)}}}
  else if(d.accent){save('accent',d.accent);applyLook();$$('.swc').forEach(x=>x.classList.toggle('on',x===b));const f=$('[data-field=accent]');if(f)f.value=''}
});
function pageAct(a,b){
  const g=view==='details'?DT.g:null;
  if(a==='libmore'){LS.more=!LS.more;b.textContent=LS.more?'Less':'More';b.classList.toggle('on',LS.more);libFilters();return true}
  if(a==='libreset'){Object.assign(LS,{plat:'',genre:'',avail:'',fav:false,hidden:false,tag:'',col:'',q:''});renderLibrary();return true}
  if(a==='opendata'){invoke('open_data').catch(e=>toast(String(e),4000));return true}
  if(a==='fymore'){fyMore();return true}
  if(a==='libsort'){openList(b,SORTS,LS.sort,v=>{LS.sort=v;save('lib_sort',v);renderLibrary()});return true}
  if(a==='librev'){LS.rev=!LS.rev;save('lib_rev',LS.rev);renderLibrary();return true}
  if(a==='libplat'){const plats=counted(GAMES,g=>g.platform);openList(b,[['','All platforms'],...plats.map(([p,k])=>[p,`${platName(p)}  ·  ${k}`])],LS.plat,v=>{LS.plat=v;renderLibrary()});return true}
  if(a==='platorder'){openPlatOrder();return true}
  if(a==='coldelete'){const c=LS.col;if(!c)return true;sheet(`<h3>Delete ${esc(c)}?</h3><p class="ask-text">The games stay in your library; only the collection goes.</p>
    <div class="ask"><button class="pill" data-act="close">Cancel</button><button class="pill go" data-act="coldo">Delete</button></div>`,'Delete a collection');return true}
  if(a==='coldo'){const c=LS.col;closeSheet();const list=[...GAMES,...HIDDEN].filter(x=>split(x.cols).includes(c));
    Promise.all(list.map(x=>invoke('set_labels',{id:x.id,collections:true,labels:split(x.cols).filter(y=>y!==c)}))).then(()=>{LS.col='';toast(`Deleted the collection ${c}.`,3000);relib().then(()=>{if(view==='library')renderLibrary()})}).catch(e=>toast(String(e),5000));return true}
  const fail=e=>toast(String(e),5000);
  if(a==='setup'){openSetup();return true}
  if(a==='emuadd'){emuSheet(-1);return true}
  if(a==='emuedit'){emuSheet(+b.dataset.i);return true}
  if(a==='emudel'){const i=+b.dataset.i,e=EMUS?.[i];if(!e)return true;sheet(`<h3>Remove ${esc(e.name)}?</h3><p class="ask-text">Games it found leave the library; ones brought over from Launched 1 stay. Your files stay where they are.</p>
    <div class="ask"><button class="pill" data-act="close">Cancel</button><button class="pill go" data-act="emudo" data-i="${i}">Remove</button></div>`,'Remove an emulator');return true}
  if(a==='emudo'){const i=+b.dataset.i;closeSheet();emuStore(EMUS.filter((_,n)=>n!==i)).catch(e=>toast(String(e),5000));return true}
  if(a==='emupick'){const k=b.dataset.k;invoke('pick_path',{folder:k==='rom_dir'}).then(p=>{const f=$(`[data-field=emu_${k}]`);if(p&&f)f.value=p}).catch(e=>toast(String(e),5000));return true}
  if(a==='emusave'){
    const val=k=>$(`[data-field=emu_${k}]`).value.trim();
    const e={name:val('name'),exe:val('exe').replace(/^"|"$/g,''),rom_dir:val('rom_dir').replace(/^"|"$/g,''),extensions:val('extensions'),args:val('args')};
    const list=[...(EMUS||[])];EMU<0?list.push(e):list[EMU]=e;
    b.disabled=true;
    emuStore(list).then(()=>{closeSheet();toast('Saved. Looking for its games…',3000)}).catch(x=>{b.disabled=false;toast(String(x),5000)});
    return true}
  if(a==='updcheck'){invoke('app_update_check').then(v=>{SELF=v;selfShow()}).catch(fail);return true}
  if(a==='updrestart'){invoke('app_update_restart').catch(fail);return true}
  if(a==='updinstaller'||a==='updnotes'){invoke('open_project',{which:'releases'}).catch(fail);return true}
  if(a==='project'){invoke('open_project',{which:'project'}).catch(fail);return true}
  if(a==='bknow'){b.disabled=true;invoke('backup_now').then(()=>{toast('Backed up.',3000);loadBackups()}).catch(fail).finally(()=>{b.disabled=false});return true}
  if(a==='bkopen'){invoke('open_backups').catch(fail);return true}
  if(a==='bkrestore'){askRestore(b.dataset.name);return true}
  if(a==='bkdo'){closeSheet();invoke('restore_backup',{name:b.dataset.name}).then(()=>{toast('Restored. Reading the library again…',3000);setTimeout(()=>location.reload(),900)}).catch(fail);return true}
  if(a==='export'){invoke('export_library').then(p=>{if(p)toast(`Saved to ${p}`,5000)}).catch(fail);return true}
  if(a==='import'){invoke('import_library').then(r=>{if(!r)return;toast(`${plural(r.matched,'game')} matched, ${plural(r.changed,'game')} changed${r.unmatched?`, ${r.unmatched} not in your library`:''}.`,6000);if(r.settings)setTimeout(()=>location.reload(),1500)}).catch(fail);return true}
  if(a==='artnow'||a==='artforce'){invoke('art_refresh',{id:null,force:a==='artforce'}).then(()=>{toast('Looking for artwork. Covers fill in as they arrive.',3500);setTimeout(artInfo,300)}).catch(fail);return true}
  if(a==='artclear'){invoke('art_clear').then(n=>{toast(`Cleared ${bytes(n||0)} of artwork.`,3500);artInfo()}).catch(fail);return true}
  if(a==='sgdbsave'){const f=$('[data-field=sgdb]'),v=(f?.value||'').trim();invoke('art_key',{key:v}).then(()=>{toast(v?'Key saved. It is used for pictures the stores do not have.':'Key removed.',4000);if(f)f.value='';artInfo()}).catch(fail);return true}
  if(a==='histsync'){histSync();return true}
  if(a==='histfile'){invoke('history_import').then(r=>{if(r)toast(`Hours read for ${plural(r[0],'game')}${r[1]?`; ${r[1]} entries matched no game here`:''}.`,5000)}).catch(fail);return true}
  if(a==='histopen'){invoke('open_launcher',{platform:b.dataset.p}).catch(fail);return true}
  if(a==='detlook'&&g){invoke('art_refresh',{id:g.id,force:true}).then(()=>toast(`Looking for artwork and details for ${g.title}…`,3500)).catch(fail);return true}
  if(a==='platup'||a==='platdown'){movePlat(b.dataset.p,a==='platup'?-1:1);return true}
  if(a==='platreset'){save('lib_platform_order',[]);SET.lib_platform_order=[];platSheet();if(view==='library')libResults();return true}
  if(!g)return false;
  if(a==='folder')invoke('open_folder',{id:g.id}).catch(e=>toast(String(e),4000));
  else if(a==='hide'||a==='unhide'){hideGame(g,a==='hide');setTimeout(()=>{if(view==='details')renderDetails()},400)}
  else if(a==='removeg')confirmRemove(g);
  else if(a==='rename')openRename(g);
  else if(a==='renamesave'){const v=$('#sheet [data-field=newname]')?.value.trim();if(v)rename(g,v)}
  else if(a==='renamereset')rename(g,null);
  else if(a==='shortcut')shortcut(g);
  else if(a==='launchsave')saveLaunch(g);
  else if(a==='copyplay')play(g,+b.dataset.copy);
  else if(a==='copydefault')invoke('default_copy',{id:g.id,copy:+b.dataset.copy}).then(()=>{DT.info=null;return changed('Play now starts that copy.')}).catch(e=>toast(String(e),4500));
  else if(a==='launchreset')invoke('set_launch',{id:g.id,args:null,wd:null}).then(()=>changed('Back to the original launch options.')).catch(e=>toast(String(e),4500));
  else if(a==='tagadd')addLabel(g,false);
  else if(a==='coladd')addLabel(g,true);
  else if(a==='uninstall')uninstall(g);
  else return false;
  return true;
}
document.addEventListener('input',e=>{
  const t=e.target;
  if(t.closest('#search')){findSoon(t.value);return}
  if(t.dataset.range){setRange(t);const v=+t.value;if(t.dataset.range==='card_size'){$('.libres')?.style.setProperty('--card',v);$$('.range[data-range=card_size]').forEach(r=>{if(r!==t){r.value=v;setRange(r)}})}save(t.dataset.range,v);if(t.dataset.range==='glass_clarity')applyLook()}
  else if(t.dataset.field==='libq'){LS.q=t.value;libResults()}
  else if(t.dataset.field==='name'){save('name',t.value.trim())}
  else if(t.dataset.field==='accent'){const v=t.value.trim();if(/^#[0-9a-f]{6}$/i.test(v)){save('accent',v);applyLook();$$('.swc').forEach(x=>x.classList.remove('on'))}}
});
document.addEventListener('change',e=>{
  const t=e.target;
  if(t.dataset.range==='ui_scale')invoke('zoom',{scale:+t.value}).catch(()=>{});
  if(t.dataset.field==='name'){NAME=t.value.trim()||V1.display_name||LIB.account||'Player';greet(greeting(new Date().getHours()))}
});
// the browser's own menu never shows; games get Launched's menu instead
let keyMenu=0;
document.addEventListener('contextmenu',e=>{
  e.preventDefault();
  if(performance.now()-keyMenu<600||spinning||S.open||!$('#sheet').hidden)return;
  const c=e.target.closest('[data-open]');
  if(c){openMenu(byId.get(+c.dataset.open),e.clientX,e.clientY);return}
  if(view==='details'&&e.target.closest('.dhero')){openMenu(DT.g,e.clientX,e.clientY);return}
  if(view!=='home')return;
  const t=e.target.closest('.tile');
  if(t){openMenu(items[+t.dataset.i],e.clientX,e.clientY);return}
  if(e.target.closest('#home')&&!e.target.closest('.hoursbox,.shelves,.hints,.rail'))openMenu(items[sel],e.clientX,e.clientY);
});
document.addEventListener('pointerdown',e=>{if(e.button>2)return;if(!$('#menu').hidden&&!e.target.closest('#menu'))closeMenu()},true);
// the mouse's back and forward buttons move through Launched's own history; the browser's
// own navigation never runs, so the window can never go blank
const SIDE={3:-1,4:1};
document.addEventListener('mousedown',e=>{const dir=SIDE[e.button];if(!dir)return;e.preventDefault();e.stopPropagation();navigate(dir)},true);
for(const t of ['mouseup','auxclick','pointerup'])document.addEventListener(t,e=>{if(SIDE[e.button]){e.preventDefault();e.stopPropagation()}},true);
addEventListener('blur',()=>closeMenu());
document.addEventListener('keydown',e=>{
  // this is an app, not a web page: no reloads, printing or find-in-page
  if(e.key==='F5'||e.key==='F7'||(e.ctrlKey&&'rpgju'.includes(e.key.toLowerCase())&&e.key.length===1)){e.preventDefault();return}
  // Alt+Left and Alt+Right (and keyboards' own back and forward keys) work like the mouse buttons
  const nav=e.altKey&&!e.ctrlKey&&!e.shiftKey?{ArrowLeft:-1,ArrowRight:1}[e.key]:{BrowserBack:-1,BrowserForward:1}[e.key];
  if(nav){e.preventDefault();navigate(nav);return}
  if(e.key==='F10'&&!e.shiftKey&&!e.ctrlKey&&!e.altKey){e.preventDefault();closeMenu();act('bigpicture');return}
  if(!$('#menu').hidden){menuKeys(e);return}
  if(e.key==='F11'){e.preventDefault();const w=TAURI?.window?.getCurrentWindow?.();if(w)w.isFullscreen().then(f=>w.setFullscreen(!f)).catch(()=>{});return}
  if(e.ctrlKey&&(e.key.toLowerCase()==='k'||e.key.toLowerCase()==='f')){e.preventDefault();S.open?closeSearch():act('search');return}
  if(S.open){
    if(e.key==='Escape'){e.preventDefault();closeSearch()}
    else if(e.key==='ArrowDown'){e.preventDefault();hitMove(1)}
    else if(e.key==='ArrowUp'){e.preventDefault();hitMove(-1)}
    else if(e.key==='Enter'){e.preventDefault();pick(S.hits[S.at])}
    return;
  }
  if(!$('#sheet').hidden){
    if(e.key==='Escape')closeSheet();
    else if(e.key==='Enter'&&e.target.dataset?.field==='newname'){e.preventDefault();pageAct('renamesave')}
    return;
  }
  if(e.ctrlKey&&!e.altKey&&!spinning&&['1','2','3','4'].includes(e.key)){e.preventDefault();const to=['home','library','stats','foryou'][+e.key-1];if(to!=='foryou'||set('recs_on'))go(to);return}
  if(e.ctrlKey||e.metaKey||e.altKey)return;
  const typingIn=e.target.matches?.('input,textarea');
  if(view==='details'&&e.key==='Enter'&&typingIn){
    const f=e.target.dataset.field,act={tagadd:'tagadd',coladd:'coladd',largs:'launchsave',lwd:'launchsave'}[f];
    if(act){e.preventDefault();pageAct(act);return}
  }
  if(view!=='home'){
    if(e.key==='Escape'){if(typingIn)e.target.blur();else goBack()}
    else if(view==='details'&&!typingIn&&((e.shiftKey&&e.key==='F10')||e.key==='ContextMenu')){e.preventDefault();keyMenu=performance.now();const r=$('.dhero .actions [data-act=more]').getBoundingClientRect();openMenu(DT.g,r.left,r.bottom+8,r)}
    else if(!typingIn&&(e.shiftKey&&e.key==='F10'||e.key==='ContextMenu')&&e.target.dataset?.open){e.preventDefault();keyMenu=performance.now();const r=e.target.getBoundingClientRect();openMenu(byId.get(+e.target.dataset.open),r.left+12,r.top+12,r)}
    return;
  }
  if((e.shiftKey&&e.key==='F10')||e.key==='ContextMenu'){
    e.preventDefault();keyMenu=performance.now();
    if(spinning||!items.length)return;
    const t=R.nodes.get(sel)?.getBoundingClientRect()||$('.title').getBoundingClientRect();
    openMenu(items[sel],t.left+12,t.top+12,t);return;
  }
  const key=e.key.length===1?e.key.toLowerCase():e.key;
  const cap=$(`.hints kbd[data-key="${CSS.escape(key)}"]`);if(cap){cap.classList.add('hit');setTimeout(()=>cap.classList.remove('hit'),110)}
  if(spinning||!items.length)return;
  const k=shelfKeys();
  if(key==='ArrowRight'){e.preventDefault();select(sel+1)}
  else if(key==='ArrowLeft'){e.preventDefault();select(sel-1)}
  else if(key==='ArrowDown'){e.preventDefault();setShelf(k[(k.indexOf(shelf)+1)%k.length])}
  else if(key==='ArrowUp'){e.preventDefault();setShelf(k[(k.indexOf(shelf)+k.length-1)%k.length])}
  else if(key==='Enter'&&e.target===document.body){e.preventDefault();act('play')}
  else if(key==='f')act('fav');
  else if(key==='r')surprise();
});
// covers and the ring lean toward the pointer; the artwork drifts the other way
addEventListener('pointermove',e=>{
  if(calm||e.pointerType==='touch')return;
  const root=$('#world').style;
  root.setProperty('--px',(.5-e.clientX/innerWidth)*22+'px');root.setProperty('--py',(.5-e.clientY/innerHeight)*16+'px');
  const play=e.target.closest?.('.play');
  if(play){const r=play.getBoundingClientRect();play.style.setProperty('--mx',e.clientX-r.left+'px');play.style.setProperty('--my',e.clientY-r.top+'px')}
  const el=e.target.closest?.('.tile');
  if(!el)return;
  const r=el.getBoundingClientRect(),x=(e.clientX-r.left)/r.width,y=(e.clientY-r.top)/r.height;
  const t=el.querySelector('.face'),on=el.classList.contains('on');
  t.style.setProperty('--ry',(x-.5)*(on?6:18)+'deg');t.style.setProperty('--rx',(.5-y)*(on?6:12)+'deg');
  t.style.setProperty('--gx',x*100+'%');t.style.setProperty('--gy',y*100+'%');
});
document.addEventListener('pointerout',e=>{
  const el=e.target.closest?.('.tile');
  if(!el||el.contains(e.relatedTarget))return;
  const t=el.querySelector('.face');
  t.style.removeProperty('--rx');t.style.removeProperty('--ry');
});
// the wheel browses the row
// Every notch of the wheel counts, however fast it spins: they are added up and the row moves
// once a frame, by all of them. A touchpad sends many small amounts, a hundred making a step.
let wheelSteps=0,wheelFrame=0,wheelAt=0;
function wheelRow(e){
  let d=e.deltaY||e.deltaX;
  if(!d)return;
  if(e.deltaMode===1)d*=33;
  const t=performance.now(),step=Math.abs(d)>=50?Math.sign(d):d/100;
  // a part of a step left over from earlier, or from the other direction, is dropped
  if(t-wheelAt>200||step*wheelSteps<0)wheelSteps=0;
  wheelAt=t;wheelSteps+=step;
  wheelFrame||=requestAnimationFrame(()=>{
    wheelFrame=0;
    const n=Math.trunc(wheelSteps);
    wheelSteps-=n;
    if(n&&!spinning&&view==='home')select(sel+n);
  });
}
addEventListener('wheel',e=>{if(!$('#menu').hidden&&!e.target.closest('#menu'))closeMenu();if(spinning||view!=='home'||!e.target.closest('.rail'))return;wheelRow(e)},{passive:true});
addEventListener('resize',()=>{closeMenu();ink($('nav'));if(view!=='home'){$$('#page .tabs').forEach(t=>ink(t));return}measure();place(true);ink($('.shelves .tabs'))});

Promise.all([
  invoke('library'),
  ...['italic 900 40px Barlow','italic 800 20px Barlow','italic 600 20px Barlow','600 14px Manrope','800 14px Manrope'].map(f=>document.fonts.load(f).catch(()=>{}))
]).then(([lib])=>{
  const scale=+(lib?.settings?.ui_scale||1);
  if(scale!==1)invoke('zoom',{scale}).catch(()=>{});
  start(lib);
},e=>start({name:'',games:[],note:String(e)}));
