const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];

// Telefonda menü
const head = $('header'), mn = $('.mn');
const menu = open => { head.classList.toggle('open', open); mn.setAttribute('aria-expanded', open); };
mn.onclick = () => menu(!head.classList.contains('open'));
$('header nav').onclick = () => menu(false);
addEventListener('click', e => { if (!head.contains(e.target)) menu(false); });
addEventListener('keydown', e => { if (e.key === 'Escape' && head.classList.contains('open')) { menu(false); mn.focus(); } });

// Ziyaretçinin sistemine uygun dosya; tanınmazsa düğme indirme bölümüne iner
const ua = navigator.userAgent, ios = /iPhone|iPad/.test(ua) || (/Mac/.test(ua) && navigator.maxTouchPoints > 1);
const os = ios ? '' : /Android/.test(ua) ? 'Android' : /Windows/.test(ua) ? 'Windows' : /Mac OS X/.test(ua) ? 'macOS' : /Linux/.test(ua) ? 'Linux' : '';
const card = os && $(`.get [data-os=${os}]`);
if (card) {
  card.classList.add('me');
  const main = $('#ana-indir');
  $('span', main).textContent = `${os} için indir`;
  if (os !== 'Linux') { main.href = $('a', card).href; main.download = ''; }
}

// Yardım: komut kopyalama ve bulunulan bölüm
$$('.code button').forEach(b => { b.onclick = async () => {
  try { await navigator.clipboard.writeText($('code', b.parentElement).textContent); b.textContent = 'Kopyalandı'; } catch { b.textContent = 'Kopyalanamadı'; }
  setTimeout(() => { b.textContent = 'Kopyala'; }, 1600);
}; });
const side = $$('.doc aside a');
if (side.length) {
  const mark = () => {
    let at = 0;
    side.forEach((a, i) => { if ($(a.getAttribute('href')).getBoundingClientRect().top < innerHeight * .4) at = i; });
    side.forEach((a, i) => a.classList.toggle('on', i === at));
  };
  addEventListener('scroll', mark, { passive: true });
  mark();
}

// Hareketler LocalDNS sitesindekilerle aynı çalışır
const root = document.documentElement;
const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
const fine = matchMedia('(hover: hover) and (pointer: fine)').matches;
const timeline = CSS.supports('animation-timeline: view()');
root.classList.add('js');

// Tema: düğmeden yayılan daireyle açılır
const night = matchMedia('(prefers-color-scheme: dark)');
const seg = $('.seg'), opts = $$('.seg button'), toggle = $('.tema');
let choice = 'light';
try { choice = localStorage.getItem('riva.tema') || choice; } catch {}
const isDark = () => choice === 'dark' || (choice === 'system' && night.matches);
let last;
const place = move => {
  const b = $('[aria-checked=true]', seg), drop = $('.lqd', seg);
  const to = { x: b.offsetLeft, y: b.offsetTop, w: b.offsetWidth, h: b.offsetHeight };
  drop.style.cssText = `width:${to.w}px;height:${to.h}px;transform:translate(${to.x}px,${to.y}px)`;
  if (move && last && last.x !== to.x && !calm) liquid(drop, last, to, $('.ic', b));
  last = to;
};
// Seçim damla gibi uzayıp yerine oturur
function liquid(el, a, b, icon) {
  const dx = b.x - a.x, k = Math.min(1, Math.abs(dx) / 140), t = (x, sx, sy) => `translate(${x}px,${b.y}px) scale(${sx},${sy})`;
  const duration = 340 + k * 90;
  el.getAnimations({ subtree: true }).forEach(x => x.cancel());
  el.animate([
    { transform: t(a.x + (a.w - b.w) / 2, a.w / b.w, 1), easing: 'cubic-bezier(.45,0,.55,1)' },
    { offset: .4, transform: t(a.x + dx * .64, 1 + .28 * k, 1 - .12 * k), easing: 'cubic-bezier(.2,.7,.3,1)' },
    { offset: .7, transform: t(b.x + dx * .03, 1 - .07 * k, 1 + .045 * k), easing: 'ease-in-out' },
    { offset: .87, transform: t(b.x - dx * .008, 1 + .02 * k, 1), easing: 'ease-out' },
    { transform: t(b.x, 1, 1) }], { duration });
  $('i', el).animate([{ opacity: 1 }, { opacity: .22, offset: .3 }, { opacity: .22, offset: .58 }, { opacity: 1 }], { duration, easing: 'ease-in-out' });
  $('b', el).animate([{ opacity: 0 }, { opacity: 1, offset: .26 }, { opacity: 1, offset: .6 }, { opacity: 0 }], { duration, easing: 'ease-in-out' });
  icon.animate([{ transform: 'scale(1)' }, { transform: 'scale(1.2) rotate(-6deg)', offset: .45 }, { transform: 'scale(.96)', offset: .75 }, { transform: 'scale(1)' }], { duration: 420, delay: duration * .45, easing: 'cubic-bezier(.3,.7,.4,1)' });
}
const paint = () => {
  if (isDark()) root.dataset.theme = 'dark'; else delete root.dataset.theme;
  $('meta[name=theme-color]').content = isDark() ? '#0f1524' : '#ffffff';
  toggle.setAttribute('aria-label', isDark() ? 'Açık temaya geç' : 'Koyu temaya geç');
  opts.forEach(b => { b.setAttribute('aria-checked', b.dataset.t === choice); b.tabIndex = b.dataset.t === choice ? 0 : -1; });
};
const setTheme = (value, from) => {
  const before = isDark();
  choice = value;
  try { localStorage.setItem('riva.tema', value); } catch {}
  if (before === isDark() || !document.startViewTransition || calm) { paint(); place(true); return; }
  const r = from.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2;
  root.style.setProperty('--vx', `${x}px`);
  root.style.setProperty('--vy', `${y}px`);
  root.style.setProperty('--vr', `${Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y))}px`);
  root.classList.add('vt');
  document.startViewTransition(() => { paint(); place(true); }).finished.finally(() => root.classList.remove('vt'));
};
paint();
new ResizeObserver(() => place()).observe(seg);
night.addEventListener('change', paint);
toggle.onclick = () => setTheme(isDark() ? 'light' : 'dark', toggle);
opts.forEach((b, i) => {
  b.onclick = () => setTheme(b.dataset.t, b);
  b.onkeydown = e => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const n = opts[(i + step + opts.length) % opts.length];
    n.focus();
    n.click();
  };
});

// Üst menü: kayan zemin, bulunulan bölüm çizgisi, ilerleme
const nav = $('header nav'), items = $$('a', nav), up = $('.top');
const enter = a => {
  nav.style.setProperty('--hx', `${a.offsetLeft}px`);
  nav.style.setProperty('--hw', `${a.offsetWidth}px`);
  const hov = $('.hov', nav);
  hov.replaceWith(hov.cloneNode());
  nav.classList.add('has-h');
};
items.forEach(a => { a.onpointerenter = () => enter(a); a.onfocus = () => enter(a); });
nav.onpointerleave = () => nav.classList.remove('has-h');
nav.addEventListener('focusout', e => { if (!nav.contains(e.relatedTarget)) nav.classList.remove('has-h'); });
const here = items.map(a => { const [page, id] = a.getAttribute('href').split('#'); return id && !page ? document.getElementById(id) : null; });
const inHelp = !!$('.doc');
let queued = 0;
const onScroll = () => {
  queued = 0;
  const y = scrollY, max = root.scrollHeight - innerHeight;
  head.classList.toggle('stuck', y > 8);
  const show = y > innerHeight * 1.5;
  up.classList.toggle('on', show);
  up.tabIndex = show ? 0 : -1;
  if (!timeline || calm) $('.prog').style.transform = `scaleX(${max > 0 ? y / max : 0})`;
  const at = inHelp ? items.length - 1 : here.findIndex(p => { const r = p?.getBoundingClientRect(); return r && r.top < innerHeight * .5 && r.bottom > innerHeight * .5; });
  nav.classList.toggle('has-a', at >= 0);
  if (at >= 0) nav.style.setProperty('--ax', `${items[at].offsetLeft + items[at].offsetWidth / 2}px`);
};
const ask = () => { queued ||= requestAnimationFrame(onScroll); };
addEventListener('scroll', ask, { passive: true });
addEventListener('resize', ask);
document.fonts?.ready.then(onScroll);
onScroll();
up.onclick = () => scrollTo({ top: 0, behavior: calm ? 'auto' : 'smooth' });

// Sorular yumuşak açılır, aynı anda biri açık kalır
const qa = $$('details');
const fold = (d, open) => {
  d.classList.toggle('acik', open);
  d.classList.toggle('kap', !open);
  if (open) return;
  const done = () => { if (!d.classList.contains('acik')) d.open = false; };
  if (calm) done(); else setTimeout(done, 300);
};
qa.forEach(d => {
  d.removeAttribute('name');
  if (d.open) d.classList.add('acik');
  $('summary', d).onclick = e => {
    e.preventDefault();
    const open = !d.classList.contains('acik');
    qa.forEach(x => { if (x !== d && x.classList.contains('acik')) fold(x, false); });
    if (open) { d.open = true; d.offsetHeight; }
    fold(d, open);
  };
});

// Düğmeye basınca dalga
if (!calm) document.addEventListener('pointerdown', e => {
  const b = e.target.closest?.('.btn');
  if (!b) return;
  const r = b.getBoundingClientRect(), size = Math.hypot(r.width, r.height) * 2, s = document.createElement('i');
  s.className = 'rip';
  s.style.cssText = `width:${size}px;height:${size}px;left:${e.clientX - r.left - size / 2}px;top:${e.clientY - r.top - size / 2}px`;
  s.onanimationend = () => s.remove();
  b.append(s);
}, { passive: true });

// Fareyi izleyen ışık, eğilen kartlar ve düğmeyi çeken mıknatıs
$$('.pic, .get section, .os a').forEach(x => x.classList.add('lit'));
if (fine && !calm) {
  const hero = $('.hero'), spot = $('.spot');
  let x = 0, y = 0, target = null, frame = 0, tilt = null, pull = null, lit = null, box, pbox;
  const move = () => {
    frame = 0;
    head.style.setProperty('--nx', `${x}px`);
    if (hero) {
      const r = hero.getBoundingClientRect(), inside = y > r.top && y < r.bottom;
      hero.classList.toggle('spot-on', inside);
      if (inside) spot.style.transform = `translate3d(${x - r.left}px,${y - r.top}px,0)`;
    }
    const l = target?.closest('.btn, .lit');
    if (l !== lit) { lit?.classList.remove('lit-on'); lit = l; l?.classList.add('lit-on'); }
    if (l) { const r = l.getBoundingClientRect(); l.style.setProperty('--mx', `${x - r.left}px`); l.style.setProperty('--my', `${y - r.top}px`); }
    const t = target?.closest('.tilt');
    if (t !== tilt) { tilt?.style.removeProperty('--tx'); tilt?.style.removeProperty('--ty'); tilt = t; box = t?.getBoundingClientRect(); }
    if (t) { t.style.setProperty('--tx', `${((x - box.left) / box.width - .5) * 8}deg`); t.style.setProperty('--ty', `${(.5 - (y - box.top) / box.height) * 8}deg`); }
    const p = target?.closest('header .btn, .hero .btn');
    if (p !== pull) { if (pull) pull.style.translate = ''; pull = p; pbox = p?.getBoundingClientRect(); }
    if (p) p.style.translate = `${((x - pbox.left - pbox.width / 2) * .18 * Math.min(1, 160 / pbox.width)).toFixed(1)}px ${((y - pbox.top - pbox.height / 2) * .3).toFixed(1)}px`;
  };
  document.addEventListener('pointermove', e => { x = e.clientX; y = e.clientY; target = e.target instanceof Element ? e.target : null; frame ||= requestAnimationFrame(move); }, { passive: true });
  root.addEventListener('pointerleave', () => { target = null; y = -1; frame ||= requestAnimationFrame(move); });
}

// Kaydırınca belirme: tarayıcı kaydırma zaman çizgisini bilmiyorsa
if (!calm && !timeline) {
  const seen = new IntersectionObserver(list => list.forEach(e => { if (e.isIntersecting) { e.target.classList.add('in'); seen.unobserve(e.target); } }), { rootMargin: '0px 0px -8% 0px' });
  $$('.band :is(h2,.lead,.nums>div,.fe>div,.safe dl>div,.yol,.row>*,.get section,details)').forEach(x => {
    if (x.getBoundingClientRect().top < innerHeight) return;
    x.style.setProperty('--rd', `${[...x.parentNode.children].indexOf(x) % 4 * 70}ms`);
    x.classList.add('rv');
    seen.observe(x);
  });
}
const way = $('.yol');
if (way) new IntersectionObserver(([e]) => way.classList.toggle('off', !e.isIntersecting), { rootMargin: '120px 0px' }).observe(way);
