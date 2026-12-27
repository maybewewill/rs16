// ReStrike website, first page. No libraries, nothing loaded from elsewhere.
'use strict';
const $ = (q, from = document) => from.querySelector(q);
const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;

/* ---- The film ---- */
{
  const menu = $('.menu'), film = $('video', menu);
  const start = () => { menu.classList.add('on'); film.play().catch(() => { /* the browser wants a click: the player shows its own button */ }); film.focus(); };
  $('.play').addEventListener('click', start);
  film.addEventListener('ended', () => { if (document.fullscreenElement) document.exitFullscreen(); menu.classList.remove('on'); });
  if (location.hash === '#film') start();
}

/* ---- The console ---- */
{
  // line typed, clip, what the console answers. `from`: the clip that shows it switched off.
  const CMDS = [
    ['r_rtx 3', 'light-on', 'Real light from the sun, lamps, shots and explosions, with shadows. The maps and models stay the original ones.', 'light-off'],
    ['cl_radar_custom 1', 'radar', 'Radar in the style of CS2. It draws every map by itself, also custom ones.'],
    ['cl_buymenu_style 1', 'buymenu', 'Buy menu in the style of CS2. The original one stays the default.'],
    ['say /portal', 'portal', 'A plugin: two holes in the walls. Players, bullets and grenades go through.'],
    ['say /gravity', 'gravity', 'A plugin: the gravity gun pulls, carries and throws.'],
    ['weapon_physics 1', 'drops', 'A plugin: dropped weapons tumble, bounce and pile up. A grenade sends them flying.'],
    ['say /tower 14', 'tower', 'A plugin: a tower of crates with real physics. Then a grenade.'],
    ['say /rewind 4', 'rewind', 'A plugin: the last seconds run backwards for everybody, then the game goes on.'],
    ['battle_royale 1', 'royale', 'A plugin: a plane, crates from the air and a ring that closes in.'],
    ['say /commander', 'commander', 'A plugin: lead the bots of your team from above.'],
  ];
  const box = $('#tryit'), view = $('.view', box), log = $('.log', box), line = $('input', box), bar = $('.cmds', box);
  const clips = new Map();
  const clip = (name) => {
    if (!clips.has(name)) {
      const v = document.createElement('video');
      Object.assign(v, { muted: true, loop: true, playsInline: true, preload: 'auto', poster: `media/${name}.jpg`, src: `media/${name}.mp4` });
      v.setAttribute('aria-hidden', 'true');
      view.append(v); clips.set(name, v);
    }
    return clips.get(name);
  };
  let shown = null;
  const show = (name, at = 0, asked = true) => {
    const v = clip(name);
    if (at) v.currentTime = at;
    if (asked || !calm) v.play().catch(() => {});
    v.classList.add('on');
    if (shown && shown !== v) { const old = shown; old.classList.remove('on'); old.pause(); }
    shown = v;
  };
  const say = (text, cls = '') => {
    const p = document.createElement('p'); p.className = cls; p.textContent = text; log.append(p); log.scrollTop = log.scrollHeight;
  };
  const press = (cmd) => { for (const b of bar.children) b.setAttribute('aria-pressed', String(b.textContent === cmd)); };
  const run = (text) => {
    const typed = text.trim().replace(/\s+/g, ' ');
    if (!typed) return;
    say(typed, 'cmd');
    const low = typed.toLowerCase();
    if (low === 'clear') { log.textContent = ''; return; }
    if (low === 'help' || low === 'cmdlist') { CMDS.forEach((c) => say(c[0])); return; }
    if (low === 'r_rtx 0') { press(''); show('light-off', shown && shown === clips.get('light-on') ? shown.currentTime : 0); say('Original light.'); return; }
    // "say /portal", "/portal" and "portal" all mean the same
    const word = (s) => s.toLowerCase().replace(/^say(_team)? /, '').replace(/^\//, '').split(' ')[0];
    const hit = CMDS.find((c) => c[0] === low) || (/^(say(_team)? )?\//.test(low) || !/ /.test(low) ? CMDS.find((c) => word(c[0]) === word(low)) : null);
    if (!hit) { say(`Unknown command: ${typed.split(' ')[0]}`); say('Type help to see what there is.'); return; }
    // The light switches in the middle of the running picture, like in the game.
    const same = hit[3] && shown && shown === clips.get(hit[3]);
    show(hit[1], same ? shown.currentTime : 0);
    press(hit[0]); say(hit[2]);
  };
  for (const [cmd] of CMDS) {
    const b = document.createElement('button');
    b.type = 'button'; b.className = 'btn'; b.textContent = cmd; b.setAttribute('aria-pressed', 'false');
    b.addEventListener('click', () => run(cmd));
    bar.append(b);
  }
  const past = []; let back = 0;
  $('form', box).addEventListener('submit', (e) => { e.preventDefault(); if (line.value.trim()) past.push(line.value); back = past.length; run(line.value); line.value = ''; });
  line.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
    e.preventDefault(); back = Math.max(0, Math.min(past.length, back + (e.key === 'ArrowUp' ? -1 : 1))); line.value = past[back] || '';
  });
  say('ReStrike 1.0.3');
  // When it comes into view: the scene in its original light, then the first command types itself, once.
  const once = new IntersectionObserver((seen) => {
    if (!seen.some((s) => s.isIntersecting)) return;
    once.disconnect(); if (shown) return; show('light-off', 0, false); clip('light-on');
    if (calm) return;
    let i = 0; const text = CMDS[0][0];
    const key = () => {
      if (document.activeElement === line || shown !== clips.get('light-off')) { if (line.value === text.slice(0, i)) line.value = ''; return; }
      line.value = text.slice(0, ++i);
      if (i < text.length) setTimeout(key, 95); else setTimeout(() => { if (line.value === text) { line.value = ''; run(text); } }, 420);
    };
    setTimeout(key, 1300);
  }, { threshold: 0.45 });
  once.observe(view);
}

/* ---- Two games, one picture ---- */
{
  const box = $('#slide'), [a, b] = box.querySelectorAll('video');
  const both = () => { a.play().catch(() => {}); b.play().catch(() => {}); };
  $('input', box).addEventListener('input', (e) => { box.style.setProperty('--at', `${e.target.value}%`); if (a.paused) both(); });
  // Both run from the same picture on; when one drifts, it is put back.
  a.loop = b.loop = false;
  a.addEventListener('ended', () => { a.currentTime = b.currentTime = 0; both(); });
  a.addEventListener('timeupdate', () => { if (Math.abs(a.currentTime - b.currentTime) > 0.05 && !b.seeking) b.currentTime = a.currentTime; });
  new IntersectionObserver((seen) => {
    const on = seen[0].isIntersecting;
    if (!on) { a.pause(); b.pause(); } else if (!calm) both();
  }, { threshold: 0.25 }).observe(box);
}

/* ---- Clips that run while they are in view ---- */
{
  const eye = new IntersectionObserver((seen) => { for (const s of seen) { if (s.isIntersecting && !calm) s.target.play().catch(() => {}); else s.target.pause(); } }, { threshold: 0.3 });
  // Who wants less motion gets a play button instead.
  document.querySelectorAll('video.lazy').forEach((v) => { v.controls = calm; eye.observe(v); });
}

/* ---- The AI prompt ---- */
{
  const form = $('#ask'), said = $('.said', form);
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      const answer = await fetch('docs/ai-prompt.txt');
      if (!answer.ok) throw new Error(String(answer.status));
      const wish = $('textarea', form).value.trim() || $('textarea', form).placeholder;
      await navigator.clipboard.writeText(`${(await answer.text()).trimEnd()}\n\nWhat I want: ${wish}\n`);
      said.textContent = 'Copied. Paste it into Claude, ChatGPT, Gemini or any other AI.';
    } catch {
      said.innerHTML = 'Copying did not work here. <a href="docs/ai.html">Open the prompt</a> and copy it there.';
    }
  });
}
