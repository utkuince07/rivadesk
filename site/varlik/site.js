const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];
const root = document.documentElement;
const store = (k, v) => { try { localStorage.setItem(k, v); } catch {} };

// Menü, ilerleme çizgisi, başa dön
const nav = $('.nav'), links = $$('.links a[href^="#"], .doc aside a'), up = $('.top');
const parts = links.map(a => $(a.getAttribute('href')));
const onScroll = () => {
  const y = scrollY, max = root.scrollHeight - innerHeight;
  nav.classList.toggle('stuck', y > 12);
  up.classList.toggle('on', y > innerHeight);
  $('.prog').style.transform = `scaleX(${max > 0 ? y / max : 0})`;
  let at = -1;
  parts.forEach((p, i) => { if (p.getBoundingClientRect().top < innerHeight * .4) at = i; });
  links.forEach((a, i) => { a.classList.toggle('on', i === at); });
};
addEventListener('scroll', onScroll, { passive: true });
addEventListener('resize', onScroll);
onScroll();
const burger = $('.burger');
const menu = open => { nav.classList.toggle('open', open); burger.setAttribute('aria-expanded', open); };
burger.onclick = () => menu(!nav.classList.contains('open'));
$('.links').onclick = () => menu(false);
addEventListener('click', e => { if (!nav.contains(e.target)) menu(false); });
addEventListener('keydown', e => {
  if (e.key === 'Escape' && nav.classList.contains('open')) { menu(false); burger.focus(); }
});
$('.tema').onclick = () => {
  const light = root.dataset.theme !== 'light';
  if (light) root.dataset.theme = 'light'; else delete root.dataset.theme;
  store('riva.tema', light ? 'light' : 'dark');
};

// Sekmeler: ok tuşlarıyla da gezilir
function pick(list, i) {
  const all = $$('[role=tab]', list);
  all.forEach((b, k) => {
    b.setAttribute('aria-selected', k === i);
    b.tabIndex = k === i ? 0 : -1;
    const panel = document.getElementById(b.getAttribute('aria-controls'));
    if (panel) panel.hidden = k !== i;
  });
  slide(list);
  list.dispatchEvent(new CustomEvent('sec', { detail: i }));
}
function slide(list) {
  const mark = $(':scope > i', list), b = $('[aria-selected=true]', list);
  if (mark && b) mark.style.cssText = `width:${b.offsetWidth}px;height:${b.offsetHeight}px;transform:translate(${b.offsetLeft}px,${b.offsetTop}px)`;
}
for (const list of $$('[role=tablist]')) {
  const all = $$('[role=tab]', list);
  all.forEach((b, i) => { b.onclick = () => pick(list, i); });
  list.onkeydown = e => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const i = (all.indexOf(document.activeElement) + step + all.length) % all.length;
    pick(list, i);
    all[i].focus();
  };
  new ResizeObserver(() => slide(list)).observe(list);
  pick(list, 0);
}

// Kopyalama
const copy = async (b, text) => {
  const label = $('span', b), old = label.textContent;
  try { await navigator.clipboard.writeText(text); label.textContent = 'Kopyalandı'; } catch { label.textContent = 'Kopyalanamadı'; }
  setTimeout(() => { label.textContent = old; }, 1600);
};
$$('.code button').forEach(b => { b.onclick = () => copy(b, $('code', b.parentElement).textContent); });

// Arama: sayfadaki başlıklar ve yardım konuları
const box = $('dialog'), q = $('input', box), out = $('#son-ara');
const low = s => s.toLocaleLowerCase('tr');
const help = [['Windows kurulumu', 'kurulum'], ['macOS kurulumu ve izinler', 'kurulum'], ['Linux kurulumu', 'kurulum'], ['Android kurulumu', 'kurulum'], ['Aynı ağda ilk bağlantı', 'baglanti'], ['İnternet üzerinden bağlanma', 'internet'], ['Kendi aktarıcı sunucunuz', 'internet'], ['Onaysız bağlanma, sabit parola', 'onaysiz'], ['Kısayollar, tam ekran', 'kisayol'], ['Kimlik numarası çıkmıyor, site açılmıyor', 'sorun'], ['Bağlanamıyorum, port 7420, güvenlik duvarı', 'sorun'], ['Fare çalışmıyor', 'sorun'], ['Görüntü takılıyor, yavaş', 'sorun']];
let index;
const build = () => {
  const here = $$('main section[id]').flatMap(s => $$('h2, .card h3, .big h3, summary', s).map(h => {
    const next = h.nextElementSibling;
    return { t: h.textContent.trim(), d: (next?.matches('p') && next.textContent) || $('.eb', s)?.textContent.replace(/^\s*\d+/, '') || '', to: '#' + s.id, h };
  }));
  const page = location.pathname.includes('yardim') ? '' : 'yardim.html';
  return here.concat(help.map(([t, id]) => ({ t, d: 'Yardım', to: page + '#' + id })));
};
const show = () => {
  index ??= build();
  const words = low(q.value).split(/\s+/).filter(Boolean);
  const hits = index.filter(x => words.every(w => low(x.t + ' ' + x.d).includes(w))).slice(0, 9);
  out.replaceChildren(...hits.map((x, i) => {
    const a = document.createElement('a'), b = document.createElement('b'), s = document.createElement('small');
    a.href = x.to; b.textContent = x.t; s.textContent = x.d.trim().slice(0, 90);
    a.className = i ? '' : 'sec';
    a.append(b, s);
    a.onclick = () => {
      box.close();
      if (x.h?.matches('summary')) x.h.parentElement.open = true;
      const panel = x.h?.closest('[role=tabpanel]');
      if (panel) $(`[aria-controls="${panel.id}"]`).click();
    };
    return a;
  }));
  if (!hits.length) out.innerHTML = '<p>Sonuç yok. Başka bir kelime deneyin.</p>';
};
const search = () => { if (!box.open) { q.value = ''; show(); box.showModal(); } };
$('.ara').onclick = search;
q.oninput = show;
q.onkeydown = e => {
  const all = $$('a', out), i = all.findIndex(a => a.classList.contains('sec'));
  if (e.key === 'Enter') { e.preventDefault(); all[i]?.click(); return; }
  const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (!step || !all.length) return;
  e.preventDefault();
  all[i].classList.remove('sec');
  const n = all[(i + step + all.length) % all.length];
  n.classList.add('sec');
  n.scrollIntoView({ block: 'nearest' });
};
box.onclick = e => { if (e.target === box) box.close(); };
addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') { e.preventDefault(); search(); }
});

// Ana sayfa
const app = $('.app');
if (app) {
  // Ziyaretçinin sistemi: ana düğme ve kurulum sekmesi
  const ua = navigator.userAgent, ios = /iPhone|iPad/.test(ua) || (/Mac/.test(ua) && navigator.maxTouchPoints > 1);
  const os = ios ? null : /Android/.test(ua) ? 'android' : /Windows/.test(ua) ? 'windows' : /Mac OS X/.test(ua) ? 'macos' : /Linux/.test(ua) ? 'linux' : null;
  const mine = os && $(`.dl [data-os=${os}]`);
  if (mine) {
    $('.dl').prepend(mine);
    $('span:last-child', mine).textContent += ' için indir';
  }
  $$('.dl .btn').forEach((b, i) => b.classList.toggle('g', i > 0));
  const tabs = $('#platform');
  const go = name => pick(tabs, $$('[role=tab]', tabs).findIndex(b => b.dataset.os === name));
  if (os) go(os);
  $$('[data-git]').forEach(a => a.addEventListener('click', () => go(a.dataset.git)));

  // Bağlantı yolu
  const ways = [
    ['kure', 'İnternet', 'arada kimse yok', 'Kimlik numarası karşı cihazı bulur, sonra iki cihaz doğrudan konuşur. Çoğu ev ve iş ağında yol budur, görüntü bağlantınızın izin verdiği kadar hızlıdır.'],
    ['sunucu', 'Ortak aktarıcı', 'şifreli veriyi taşır, açamaz', 'Ağ doğrudan bağlantıya izin vermezse şifreli veri ortak bir aktarıcıdan geçer. Aktarıcı içeriği göremez ama hızı düşüktür. Program bunu ekranda bildirir.'],
    ['ev', 'Ev ya da iş ağı', 'internete çıkmaz', 'İki cihaz aynı ağdaysa kimlik yerine yerel ağ adresini yazabilirsiniz. Görüntü ve tuşlar ağınızdan dışarı çıkmaz.'],
  ];
  $('#yol').addEventListener('sec', e => {
    const [icon, name, note, text] = ways[e.detail];
    $('.mid use').setAttribute('href', 'varlik/ikon.svg#' + icon);
    $('.mid b').textContent = name;
    $('.mid small').textContent = note;
    $('#yol-not').textContent = text;
  });
  pick($('#yol'), 0);

  // Örnek uygulama penceresi
  const main = $('.bd', app), wait = $('.wait', app), ses = $('.ses', app);
  let timer, clock;
  const view = v => { [main, wait, ses].forEach(x => { x.hidden = x !== v; }); };
  const end = () => { clearTimeout(timer); clearInterval(clock); view(main); };
  const start = name => {
    view(wait);
    $('b', wait).textContent = name;
    $('button', wait).focus({ preventScroll: true });
    timer = setTimeout(() => {
      let t = 0;
      view(ses);
      $('b', ses).textContent = name;
      const tick = () => { $('small', ses).textContent = `${String(t / 60 | 0).padStart(2, '0')}:${String(t++ % 60).padStart(2, '0')} · 60 kare/sn`; };
      tick();
      clock = setInterval(tick, 1000);
      $('button', ses).focus({ preventScroll: true });
    }, 1700);
  };
  $('form', app).onsubmit = e => { e.preventDefault(); start('Ofis'); };
  $$('.pcs button', app).forEach(b => { b.onclick = () => start($('b', b).textContent); });
  $('button', wait).onclick = $('button', ses).onclick = () => { end(); $('form button', app).focus({ preventScroll: true }); };
  $$('.sw', app).forEach(b => { b.onclick = () => {
    const on = b.getAttribute('aria-checked') !== 'true';
    b.setAttribute('aria-checked', on);
    if (b.dataset.acik !== undefined) app.classList.toggle('lt', on);
  }; });
  $$('.accs button', app).forEach(b => { b.onclick = () => {
    $$('.accs button', app).forEach(x => x.setAttribute('aria-checked', x === b));
    app.style.setProperty('--p', b.style.getPropertyValue('--c'));
  }; });
  $('.me button', app).onclick = e => copy(e.currentTarget, 'Riva Desk örnek daveti. Kimlik: 482 913 650, parola: k7mw3xqa');
}
