/* First-run setup: six screens over the app. Every control changes the real setting at once.

   Setup.open(D)   D is the app's side:
     get(k)         the effective value of a setting
     set(k,v)       change it for real; may return a promise (rejected: the control goes back)
     games()        [{id,title,platform,size,cover}], cover a picture URL or null
     together()     true when Play together is available
     searching()    true while games are still being found
     displayName()  the name used when none was typed
     hasKey()       whether an artwork key is saved
     artKey(v)      save the artwork key; returns a promise
     windowOp(op)   'min', 'max' or 'close'
     finish(how)    'done' or 'skip'
   Setup.refresh()  the games or the search state changed
   Setup.isOpen()   the app keeps its own shortcuts and controller quiet meanwhile
*/
const Setup=(()=>{
  let D=null,root=null,step=1,held=[],sig='';
  // the same colours as Settings
  const ACCENTS=[['#f2a93b','Signal'],['#ff8a4c','Ember'],['#5eead4','Mint'],['#6ea8ff','Tide'],['#c084fc','Orchid'],['#c6f432','Lime'],['#fb7185','Rose']];
  const THEMES=[['Dark','Calm and easy on the eyes'],['Light','Bright and clean'],['Glass','The artwork shows through']];
  const TINTS=[['#2b6cff','#7a2cd8'],['#0f8f8a','#0b3b5c'],['#d2551f','#4a1430'],['#8a8f3a','#26330f'],['#c2477f','#3b1d63'],['#1d7fb0','#101a3c'],['#b0832a','#3a2408'],['#5a48c8','#141033']];
  const esc=s=>String(s??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
  const tint=i=>`linear-gradient(160deg,${TINTS[i%8][0]},${TINTS[i%8][1]})`;
  const size=n=>!n?'–':n>=1099511627776?(n/1099511627776).toFixed(1)+' TB':n>=1073741824?Math.round(n/1073741824)+' GB':Math.max(1,Math.round(n/1048576))+' MB';
  const who=()=>String(D.get('name')||'').trim()||D.displayName()||'Player';
  const q=s=>root.querySelector(s);

  const label=t=>`<h2 class="fr-lbl">${t}</h2>`;
  const text=(t,d)=>`<span class="fr-txt"><b>${t}</b>${d?`<small>${d}</small>`:''}</span>`;
  const row=(k,t,d)=>`<div class="fr-row">${text(t,d)}<button class="fr-sw" role="switch" data-fr-sw="${k}" aria-label="${t}"></button></div>`;
  const pick=(k,t,d,list)=>`<div class="fr-row fr-col">${text(t,d)}<div class="fr-seg" data-fr-seg="${k}" role="group" aria-label="${t}">${list.map(([v,l])=>`<button data-fr-v="${v}">${l}</button>`).join('')}</div></div>`;
  const head=(t,s)=>`<h1>${t}</h1><p class="fr-sub">${s}</p>`;

  const SCREENS=[
    ()=>`<div class="fr-hello">${head('Welcome to <em>Launched.</em>','Every game you own, in one place.')}
      <label class="fr-name">${'<span class="fr-lbl">What should we call you?</span>'}<input class="fr-field" data-fr-name maxlength="40" spellcheck="false" autocomplete="off" value="${esc(D.get('name')||'')}" placeholder="${esc(D.displayName()||'Your name')}"></label></div>`,
    ()=>`${head('Pick a look','You can change it any time in Settings.')}
      <div class="fr-themes">${THEMES.map(([n,d])=>`<button class="fr-th" data-fr-theme="${n}"><span class="fr-pv fr-pv-${n.toLowerCase()}"><b></b><u></u><span>${[0,1,2,3,4].map(i=>`<i style="background:${tint(i)}"></i>`).join('')}</span></span><strong>${n}</strong><small>${d}</small></button>`).join('')}</div>
      <div class="fr-accents"><span class="fr-lbl">Accent</span>${ACCENTS.map(([c,n])=>`<button class="fr-ac" data-fr-accent="${c}" style="background:${c}" aria-label="${n}" title="${n}"></button>`).join('')}</div>`,
    ()=>`${head('Make it yours','How Launched behaves. All of these can be changed later.')}<div class="fr-cols">
      <section>${label('Startup and window')}${row('start_with_windows','Start with Windows','Ready when you sit down.')}${row('start_minimized','Start minimised','Opens quietly by the clock.')}${row('close_to_tray','Close button hides to tray','Keeps running instead of quitting.')}${pick('on_game_start','When a game starts','What Launched does when you press Play.',[['tray','Close to tray'],['minimise','Minimise'],['stay','Stay open']])}</section>
      <section>${label('Big Picture')}${row('big_picture','Big Picture mode','Turn off to remove it completely.')}${row('bp_start','Start in Big Picture','Full screen, for the couch.')}${row('bp_pad','Use a controller','Browse and play with a gamepad.')}${row('bp_guide','Open with the Guide button','The middle button on your controller.')}</section>
      <section>${label('Comfort')}${row('reduce_motion','Reduce motion','Calmer, with no ambient animation.')}${pick('ui_scale','Interface size','',[[.9,'Small'],[1,'Normal'],[1.2,'Large']])}${pick('card_size','Cover size','Covers in your Library.',[[.85,'Small'],[1,'Normal'],[1.25,'Large']])}</section></div>`,
    ()=>`${head('Your library','What Launched keeps, fetches and updates.')}<div class="fr-cols">
      <section>${label('Your games')}${row('track_play','Record play time','Keeps your hours, on this PC.')}${row('import_launcher_playtime','Import hours from launchers','Reads what Steam, Epic and others saved.')}${row('online_metadata','Download artwork','Covers, backgrounds and descriptions.')}
        <label class="fr-row fr-col">${text('SteamGridDB key','Optional. Your own key, for missing pictures.')}<input class="fr-field fr-key" type="password" data-fr-key maxlength="100" spellcheck="false" autocomplete="off" placeholder="${D.hasKey&&D.hasKey()?'A key is saved':'Paste a key'}"><small class="fr-note" role="status"></small></label></section>
      <section>${label('Updates and backups')}${row('check_updates_on_start','Check for updates','Looks for a new version at startup.')}${row('auto_install_updates','Install updates automatically','Installs when you close Launched.')}${row('auto_backup','Back up automatically','Once a day, while Launched is open.')}${pick('backups_to_keep','Backups to keep','',[[3,'3'],[5,'5'],[10,'10']])}</section>
      <section>${label('Discover')}${row('recs_on','Games you might like','Goes online to suggest new games.')}${row('recs_tags','Ask Steam for tags','Sends some game ids for closer picks.')}
        ${D.together?.()?`<div class="fr-gap"></div>${label('Friends')}${row('together_on','Play together','Pick a game with your friends.')}`:''}</section></div>`,
    ()=>`${head('<span data-fr-title></span>','<span data-fr-say></span>')}<div class="fr-count"><span data-fr-n></span><small data-fr-unit></small></div><div class="fr-bar"><i></i></div><div class="fr-covers"></div>`,
    ()=>`${head(`You're <em>ready, <span data-fr-who></span>.</em>`,'<span data-fr-say></span>')}<div class="fr-stats"><div><b data-fr-games></b><span>Games</span></div><div><b data-fr-platforms></b><span>Platforms</span></div><div><b data-fr-disk></b><span>On disk</span></div></div><div class="fr-covers"></div>`
  ];

  // a control shows what the setting is now; writing happens only on the user's own action
  function sync(){
    if(!root)return;
    const bp=D.get('big_picture')!==false,recs=!!D.get('recs_on');
    for(const b of root.querySelectorAll('[data-fr-sw]')){
      const k=b.dataset.frSw,off=(!bp&&['bp_start','bp_pad','bp_guide'].includes(k))||(!recs&&k==='recs_tags');
      const on=!off&&!!D.get(k);
      b.classList.toggle('on',on);b.setAttribute('aria-checked',on);b.disabled=off;
      b.closest('.fr-row').classList.toggle('off',off);
    }
    const mark=(b,on)=>{b.classList.toggle('on',on);b.setAttribute('aria-pressed',on)};
    for(const g of root.querySelectorAll('[data-fr-seg]')){
      const cur=D.get(g.dataset.frSeg);
      for(const b of g.children)mark(b,String(cur)===b.dataset.frV);
    }
    for(const b of root.querySelectorAll('[data-fr-theme]'))mark(b,D.get('theme')===b.dataset.frTheme);
    for(const b of root.querySelectorAll('[data-fr-accent]'))mark(b,String(D.get('accent')).toLowerCase()===b.dataset.frAccent);
  }
  function change(k,v){
    const old=D.get(k),api=D;
    let r;
    try{r=api.set(k,v)}catch(e){r=Promise.reject(e)}
    sync();
    if(r&&r.then)r.then(sync,()=>{
      // the app could not do it: put the setting back
      Promise.resolve(api.set(k,old)).catch(()=>{}).then(sync);
      sync();
    });
  }

  function covers(){
    const box=q('.fr-covers');if(!box)return;
    const all=D.games();
    const list=[...all.filter(g=>g.cover),...all.filter(g=>!g.cover)].slice(0,8);
    const next=list.map(g=>g.id+' '+g.cover).join('|');
    if(next===sig&&box.childElementCount===list.length)return;
    sig=next;
    const old=new Map([...box.children].map(c=>[c.dataset.key,c]));
    box.replaceChildren(...list.map((g,i)=>{
      const key=g.id+' '+g.cover;
      if(old.has(key))return old.get(key);
      const c=document.createElement('div');
      c.className='fr-c';c.dataset.key=key;c.style.background=tint(i);c.title=g.title;
      const name=()=>{c.innerHTML=`<em>${esc(g.title)}</em>`};
      if(g.cover){
        const img=new Image();img.alt=g.title;img.decoding='async';
        img.onerror=name;img.src=g.cover;c.append(img);
      }else name();
      return c;
    }));
  }
  function refresh(){
    if(!root||step<5)return;
    const all=D.games(),busy=D.searching(),n=all.length;
    if(step===5){
      q('[data-fr-title]').textContent=busy?'Finding your games':n?'Your games':'No games yet';
      q('[data-fr-say]').textContent=busy?"You don't have to do anything. Keep going if you like.":n?'Everything found so far is in your library.':'You can add a game yourself at any time.';
      q('[data-fr-n]').textContent=n.toLocaleString('en-US');
      q('[data-fr-unit]').textContent=(n===1?'game':'games')+(busy?' so far':'');
      q('.fr-bar').classList.toggle('busy',busy);
    }else{
      q('[data-fr-who]').textContent=who();
      q('[data-fr-say]').textContent=busy?'Still looking. New games appear as they are found.':n?'Your library is in.':'Add a game whenever you like.';
      q('[data-fr-games]').textContent=n.toLocaleString('en-US');
      q('[data-fr-platforms]').textContent=new Set(all.map(g=>g.platform).filter(Boolean)).size;
      q('[data-fr-disk]').textContent=size(all.reduce((s,g)=>s+(+g.size||0),0));
    }
    covers();
  }

  function show(n){
    step=n;sig='';
    const body=q('.fr-body');
    body.innerHTML=`<div class="fr-page fr-p${n}">${SCREENS[n-1]()}</div>`;
    body.scrollTop=0;
    q('.fr-foot').innerHTML=`<button class="fr-btn" data-fr="next">${['Get started','Next','Next','Next','Continue','Open Launched'][n-1]}</button>${n>1&&n<6?'<button class="fr-ghost" data-fr="back">Back</button>':''}${n===1?'<button class="fr-ghost" data-fr="skip">Skip setup</button>':''}<div class="fr-steps" role="img" aria-label="Step ${n} of 6">${[1,2,3,4,5,6].map(i=>`<i${i<=n?' class="on"':''}></i>`).join('')}</div>`;
    sync();refresh();
    (q('[data-fr-name]')||q('[data-fr=next]')).focus({preventScroll:true});
  }

  function saveKey(input){
    const v=input.value.trim(),note=input.parentElement.querySelector('.fr-note');
    if(!v)return;
    input.value='';
    Promise.resolve(D.artKey(v)).then(()=>{input.placeholder='A key is saved';note.textContent='Key saved.'},e=>{note.textContent=String(e)});
  }

  function click(e){
    e.stopPropagation();
    const b=e.target.closest('button');if(!b||b.disabled)return;
    const d=b.dataset;
    if(d.fr==='next'){if(step<6)show(step+1);else finish('done')}
    else if(d.fr==='back')show(step-1);
    else if(d.fr==='skip')finish('skip');
    else if(d.frWin)D.windowOp(d.frWin);
    else if(d.frSw)change(d.frSw,!D.get(d.frSw));
    else if(d.frTheme)change('theme',d.frTheme);
    else if(d.frAccent)change('accent',d.frAccent);
    else if(d.frV!==undefined){
      const k=b.parentElement.dataset.frSeg;
      change(k,k==='on_game_start'?d.frV:+d.frV);
    }
  }
  // the app's own shortcuts never hear a key while the setup is up
  function keys(e){
    e.stopPropagation();
    const t=e.target;
    if(e.key==='Enter'&&t.matches?.('[data-fr-name]')&&!e.isComposing){e.preventDefault();show(2)}
    else if(e.key==='Enter'&&t.matches?.('[data-fr-key]')){e.preventDefault();saveKey(t)}
    else if(e.key==='Tab'){
      const list=[...root.querySelectorAll('button:not(:disabled),input')];
      const i=list.indexOf(document.activeElement),to=e.shiftKey?i-1:i+1;
      if(i<0||to<0||to>=list.length){e.preventDefault();list[e.shiftKey?list.length-1:0].focus()}
    }
    else if(/^F\d+$/.test(e.key)&&e.key!=='F4')e.preventDefault();
  }

  function open(api){
    if(root)return;
    D=api;
    root=document.createElement('div');
    root.id='fr';root.setAttribute('role','dialog');root.setAttribute('aria-modal','true');root.setAttribute('aria-label','Setup');
    const win=(op,l,p)=>`<button data-fr-win="${op}" aria-label="${l}"><svg viewBox="0 0 24 24">${p}</svg></button>`;
    root.innerHTML=`<header class="fr-top" data-tauri-drag-region><span class="fr-logo"><i></i>Launched</span><span class="fr-win">${win('min','Minimise','<path d="M5 12h14"/>')}${win('max','Maximise','<rect x="5" y="5" width="14" height="14"/>')}${win('close','Close','<path d="m5 5 14 14M19 5 5 19"/>')}</span></header><div class="fr-body"></div><footer class="fr-foot"></footer>`;
    root.addEventListener('click',click);
    root.addEventListener('input',e=>{
      e.stopPropagation();
      if(e.target.matches('[data-fr-name]'))change('name',e.target.value.trim());
    });
    root.addEventListener('change',e=>{
      e.stopPropagation();
      if(e.target.matches('[data-fr-key]'))saveKey(e.target);
    });
    // the page underneath takes no focus or clicks meanwhile
    held=[...document.querySelectorAll('body>main,#search,#sheet,#menu')].filter(el=>!el.inert);
    held.forEach(el=>el.inert=true);
    document.body.append(root);
    document.documentElement.classList.add('fr-open');
    addEventListener('keydown',keys,true);
    show(1);
  }
  function close(){
    if(!root)return;
    removeEventListener('keydown',keys,true);
    held.forEach(el=>el.inert=false);held=[];
    root.remove();root=null;D=null;
    document.documentElement.classList.remove('fr-open');
  }
  function finish(how){const api=D;close();api.finish(how)}

  return{open,refresh,close,isOpen:()=>!!root};
})();
window.Setup=Setup;
