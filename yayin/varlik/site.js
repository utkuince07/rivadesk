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
