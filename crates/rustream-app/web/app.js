'use strict';

const TEXTS = {
  en: {
    columns: ['Size', 'Seeders', 'Source'], quality: 'Quality', any: 'Any', others: 'Other', sort: 'Sort', sorts: ['Recommended', 'Most seeders', 'Smallest', 'Largest'], full: 'Full screen', skips: {intro: 'Skip intro', recap: 'Skip recap', credits: 'Skip credits'},
    toTv: 'Watch on the TV', tv: 'TV', whichTv: 'Which TV?', searchingTv: 'Looking for Chromecasts on your network…', stillSearching: 'Looking for more…',
    noTv: 'No Chromecast was found. Check that the TV is on and on the same network as the computer.',
    sending: name => `Opening on ${name}…`, onTv: name => `On ${name}`, warned: 'It may not play well', anyway: 'Send it anyway',
    sendFailed: 'It couldn’t be opened on the TV.', sendFormat: 'That video couldn’t be opened. Try another source.', position: 'Position', playPause: 'Play or pause',
    volume: 'Volume', here: 'Keep watching here', stopTv: 'Stop casting', nextEpisode: 'Next episode', loadingTv: 'Loading on the TV…', over: 'It ended.', tvGone: 'The TV stopped casting.',
    'subtitle-wait': 'The file’s subtitles will appear when it finishes downloading.', 'subtitle-failed': 'That subtitle couldn’t be sent to the TV.',
    'next-failed': 'No similar source was found for the next episode. Tap “Next episode” to choose one.',
    pin: 'Type the PIN shown in Rustream, in Settings', enter: 'Enter', wrong: 'That PIN isn’t right.',
    wait: s => `Too many tries. Wait ${s} s.`, leave: 'Sign out', retry: 'Try again', back: 'Back', audio: 'Audio',
    lost: 'Rustream can’t be reached. Check that it’s open on your computer and that both are on the same Wi-Fi.',
    home: 'Home', search: 'Search', library: 'Library', watching: 'Continue watching', movie: 'Movies', series: 'Series',
    searchFor: 'Movies and series', nothing: 'Nothing found.', emptyLibrary: 'Your library is empty.',
    emptyHome: 'There’s nothing to show. Check the addons in Rustream, on your computer.',
    failed: 'This couldn’t be loaded.', loading: 'Loading…', season: n => n ? `Season ${n}` : 'Specials',
    episode: n => `Episode ${n}`, sources: 'Sources', searching: 'Looking for sources…',
    noSources: 'No sources were found.', noAddons: 'No addon has sources for this title. You can add one in Rustream, on your computer.',
    noneWorks: 'None of these sources can be played in this browser.',
    more: n => `Show ${n} that this browser can’t play`, compatible: 'Compatible', instant: 'Instant', downloaded: 'Downloaded', partly: n => `${n}% downloaded`, last: 'Keep watching with', best: 'Recommended', strays: n => `Show ${n} from other episodes`, resumeAt: name => `Continue with ${name}`, choosing: 'Choosing the best one for this device…', latin: 'Latin American Spanish', dual: 'Dual audio', multi: 'Multi audio', unsaid: 'Language not stated', seen: n => `${n}% watched`,
    people: n => `${n} seeds`, watched: 'Watched', cast: 'Cast', directors: 'Director', all: 'All episodes', soon: 'Coming soon',
    opening: 'Opening…', openingLong: 'Still opening. It depends on how many people share it…',
    next: 'That source can’t be played here. Trying a similar one…', noMore: 'It couldn’t be played. Go back and choose another source.',
    track: n => `Audio ${n}`, subtitles: 'Subtitles', noSubtitles: 'No subtitles', fromFile: 'In the file', subtitle: n => `Subtitle ${n}`,
    forced: 'forced', subtitleFailed: 'That subtitle couldn’t be loaded.', resuming: t => `Resuming from ${t}`,
    following: 'Next', now: 'Watch now', cancel: 'Cancel', nextIn: (name, s) => `${name} starts in ${s} s`, nextTitle: name => `Next: ${name}`,
    choose: 'Choose a source for the next episode.', add: 'Add to my library', added: '✓ In my library',
  },
  es: {
    columns: ['Tamaño', 'Semillas', 'Origen'], quality: 'Calidad', any: 'Todas', others: 'Otras', sort: 'Ordenar', sorts: ['Recomendado', 'Más semillas', 'Menor tamaño', 'Mayor tamaño'], full: 'Pantalla completa', skips: {intro: 'Saltar intro', recap: 'Saltar resumen', credits: 'Saltar créditos'},
    toTv: 'Ver en la TV', tv: 'TV', whichTv: '¿En qué TV?', searchingTv: 'Buscando Chromecast en tu red…', stillSearching: 'Buscando más…',
    noTv: 'No se encontró ningún Chromecast. Fijate que la TV esté prendida y en la misma red que la computadora.',
    sending: name => `Abriendo en ${name}…`, onTv: name => `En ${name}`, warned: 'Puede que no se vea bien', anyway: 'Enviar igual',
    sendFailed: 'No se pudo abrir en la TV.', sendFormat: 'Ese video no se pudo abrir. Probá con otra fuente.', position: 'Posición', playPause: 'Reproducir o pausar',
    volume: 'Volumen', here: 'Seguir viendo acá', stopTv: 'Dejar de transmitir', nextEpisode: 'Siguiente episodio', loadingTv: 'Cargando en la TV…', over: 'Terminó.', tvGone: 'La TV dejó de transmitir.',
    'subtitle-wait': 'Los subtítulos del archivo van a aparecer cuando termine de bajar.', 'subtitle-failed': 'Ese subtítulo no se pudo mandar a la TV.',
    'next-failed': 'No se encontró una fuente parecida para el episodio siguiente. Tocá “Siguiente episodio” para elegir una.',
    pin: 'Escribí el PIN que muestra Rustream en Ajustes', enter: 'Entrar', wrong: 'Ese PIN no es correcto.',
    wait: s => `Demasiados intentos. Esperá ${s} s.`, leave: 'Cerrar sesión', retry: 'Reintentar', back: 'Volver', audio: 'Audio',
    lost: 'No se puede llegar a Rustream. Fijate que esté abierto en tu computadora y que los dos estén en el mismo wifi.',
    home: 'Inicio', search: 'Buscar', library: 'Biblioteca', watching: 'Seguir viendo', movie: 'Películas', series: 'Series',
    searchFor: 'Películas y series', nothing: 'No se encontró nada.', emptyLibrary: 'Tu biblioteca está vacía.',
    emptyHome: 'No hay nada para mostrar. Revisá los complementos en Rustream, en tu computadora.',
    failed: 'No se pudo cargar.', loading: 'Cargando…', season: n => n ? `Temporada ${n}` : 'Especiales',
    episode: n => `Episodio ${n}`, sources: 'Fuentes', searching: 'Buscando fuentes…',
    noSources: 'No se encontraron fuentes.', noAddons: 'Ningún complemento tiene fuentes para este título. Podés agregar uno en Rustream, en tu computadora.',
    noneWorks: 'Este navegador no puede reproducir ninguna de estas fuentes.',
    more: n => `Mostrar ${n} que este navegador no puede reproducir`, compatible: 'Compatible', instant: 'Al instante', downloaded: 'Descargado', partly: n => `${n} % descargado`, last: 'Seguí con la última que usaste', best: 'Recomendada', strays: n => `Mostrar ${n} de otros episodios`, resumeAt: name => `Seguir con ${name}`, choosing: 'Eligiendo la mejor para este dispositivo…', latin: 'Latino', dual: 'Audio dual', multi: 'Varios audios', unsaid: 'No dice el idioma', seen: n => `${n} % visto`,
    people: n => `${n} semillas`, watched: 'Vista', cast: 'Reparto', directors: 'Dirección', all: 'Todos los episodios', soon: 'Próximamente',
    opening: 'Abriendo…', openingLong: 'Sigue abriendo. Depende de cuánta gente lo comparta…',
    next: 'Esa fuente no se puede reproducir acá. Probando una parecida…', noMore: 'No se pudo reproducir. Volvé y elegí otra fuente.',
    track: n => `Audio ${n}`, subtitles: 'Subtítulos', noSubtitles: 'Sin subtítulos', fromFile: 'Del archivo', subtitle: n => `Subtítulo ${n}`,
    forced: 'forzados', subtitleFailed: 'No se pudo cargar ese subtítulo.', resuming: t => `Retomando desde ${t}`,
    following: 'Siguiente', now: 'Ver ahora', cancel: 'Cancelar', nextIn: (name, s) => `${name} empieza en ${s} s`, nextTitle: name => `Sigue: ${name}`,
    choose: 'Elegí una fuente para el episodio siguiente.', add: 'Agregar a mi biblioteca', added: '✓ En mi biblioteca',
  },
};
const language = navigator.language.startsWith('es') ? 'es' : 'en';
const text = TEXTS[language];
document.documentElement.lang = language;
for (const node of document.querySelectorAll('[data-text]')) node.textContent = text[node.dataset.text];
for (const node of document.querySelectorAll('[data-label]')) node.setAttribute('aria-label', text[node.dataset.label]);

/** Bandera y código de cada idioma. */
const LANGUAGES = {
  English: ['🇬🇧', 'en'], Spanish: ['🇪🇸', 'es'], 'Spanish (Latin America)': ['🇲🇽', 'es-419'], French: ['🇫🇷', 'fr'], German: ['🇩🇪', 'de'], Italian: ['🇮🇹', 'it'],
  Portuguese: ['🇵🇹', 'pt'], 'Portuguese (Brazil)': ['🇧🇷', 'pt-BR'], Russian: ['🇷🇺', 'ru'], Ukrainian: ['🇺🇦', 'uk'], Polish: ['🇵🇱', 'pl'], Dutch: ['🇳🇱', 'nl'],
  Japanese: ['🇯🇵', 'ja'], Korean: ['🇰🇷', 'ko'], Chinese: ['🇨🇳', 'zh'], Hindi: ['🇮🇳', 'hi'], Turkish: ['🇹🇷', 'tr'], Swedish: ['🇸🇪', 'sv'], Norwegian: ['🇳🇴', 'no'],
  Danish: ['🇩🇰', 'da'], Finnish: ['🇫🇮', 'fi'], Greek: ['🇬🇷', 'el'], Hungarian: ['🇭🇺', 'hu'], Czech: ['🇨🇿', 'cs'], Romanian: ['🇷🇴', 'ro'], Hebrew: ['🇮🇱', 'he'],
  Arabic: ['🇸🇦', 'ar'], Thai: ['🇹🇭', 'th'], Vietnamese: ['🇻🇳', 'vi'], Indonesian: ['🇮🇩', 'id'],
};

const $ = id => document.getElementById(id);
const sleep = ms => new Promise(done => setTimeout(done, ms));

/** Arma un elemento. Los textos van siempre como texto, nunca como HTML: vienen de los complementos. */
function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (name.startsWith('on')) node[name] = value;
    else if (name === 'class') node.className = value;
    else node.setAttribute(name, value === true ? '' : value);
  }
  node.append(...children.flat().filter(child => child !== null && child !== undefined && child !== false));
  return node;
}

function showScreen(name) {
  for (const id of ['enter', 'lost', 'app']) $(id).hidden = id !== name;
  if (name !== 'app') tv.forget();
}

/** Un pedido a la computadora. Devuelve `null` si no contesta o si hay que volver a entrar. */
async function call(path, options) {
  let answer;
  try {
    answer = await fetch('api/' + path, options);
  } catch (error) {
    if (error.name !== 'AbortError') { closePlayer(); showScreen('lost'); }
    return null;
  }
  if (answer.status === 401 && path !== 'session') { closePlayer(); start(); return null; }
  return answer;
}

// --- Entrar ---------------------------------------------------------------------------------

let countdown = 0;
function waitFor(seconds) {
  clearInterval(countdown);
  const end = Date.now() + seconds * 1000;
  const button = $('form').querySelector('button');
  const tick = () => {
    const left = Math.ceil((end - Date.now()) / 1000);
    button.disabled = left > 0;
    $('message').textContent = left > 0 ? text.wait(left) : '';
    if (left <= 0) clearInterval(countdown);
  };
  tick();
  countdown = setInterval(tick, 500);
}

async function enter(pin) {
  const answer = await call('enter', {
    method: 'POST',
    headers: {'Content-Type': 'application/json'},
    body: JSON.stringify({pin: pin.replace(/\s/g, '')}),
  });
  if (!answer) return;
  if (answer.ok) return start();
  showScreen('enter');
  $('pin').value = '';
  $('pin').focus();
  if (answer.status === 429) waitFor((await answer.json()).wait);
  else $('message').textContent = text.wrong;
}

async function start() {
  // El código QR trae el PIN después del `#`. Se saca de la dirección, para que no quede a la vista.
  const pin = /^#\d+$/.test(location.hash) ? location.hash.slice(1) : '';
  if (pin) history.replaceState(null, '', location.pathname);
  const session = await call('session');
  if (!session) return;
  if (session.ok) { showScreen('app'); tv.refresh(); return route(); }
  if (pin) return enter(pin);
  showScreen('enter');
  $('pin').focus();
}

$('form').onsubmit = event => {
  event.preventDefault();
  $('message').textContent = '';
  enter($('pin').value);
};
$('leave').onclick = async () => { if (await call('leave', {method: 'POST'})) start(); };
$('retry').onclick = start;

// --- Pantallas ------------------------------------------------------------------------------

const link = (...parts) => '#/' + parts.map(encodeURIComponent).join('/');
/** Cambia en cada navegación: lo que llegue tarde de la pantalla anterior no se muestra. */
let visit = 0;
const scrolls = new Map();
let shown = '';

async function route() {
  const hash = location.hash || '#/';
  if (shown) scrolls.set(shown, scrollY);
  shown = hash;
  const mine = ++visit;
  const [page = '', ...rest] = hash.slice(2).split('/').map(decodeURIComponent);
  const name = PAGES[page] ? page : '';
  if (name !== 'title') picked = {};
  for (const tab of document.querySelectorAll('nav a')) {
    if (tab.dataset.page === (name || 'home')) tab.setAttribute('aria-current', 'page');
    else tab.removeAttribute('aria-current');
  }
  const content = await PAGES[name](() => mine === visit, ...rest);
  if (mine !== visit || !content) return;
  $('page').replaceChildren(...[content].flat());
  scrollTo(0, scrolls.get(hash) || 0);
}
addEventListener('hashchange', () => { closePlayer(); $('remote').hidden = true; if (!$('app').hidden) route(); });

const note = message => el('p', {}, message);

async function load(path) {
  const slow = setTimeout(() => $('page').replaceChildren(note(text.loading)), 300);
  const answer = await call(path);
  clearTimeout(slow);
  if (!answer) return null;
  return answer.ok ? answer.json() : undefined;
}

function picture(url) {
  return url ? el('img', {src: url, alt: '', loading: 'lazy', decoding: 'async', onerror: event => event.target.remove()}) : null;
}

const part = value => value > 0.01 ? (() => {
  const fill = el('i');
  fill.style.width = `${Math.min(100, value * 100)}%`;
  return el('div', {class: 'part'}, fill);
})() : null;

function poster(item) {
  return el('a', {class: 'poster', href: link('title', item.kind, item.id)},
    el('div', {class: 'art'}, picture(item.poster), part(item.progress), item.watched && el('span', {class: 'seen', title: text.watched}, '✓')),
    el('div', {}, el('div', {class: 'name'}, item.name), item.year && el('small', {}, item.year)));
}

const strip = (title, items) => el('section', {class: 'row'}, el('h2', {}, title), el('div', {class: 'strip'}, items));

let query = '';
/** La temporada elegida, mientras no se salga de esa serie. */
let picked = {};
const PAGES = {
  async ''(current) {
    for (let tries = 0; ; tries++) {
      const home = await load('home');
      if (!home || !current()) return home === undefined ? note(text.failed) : null;
      const rows = home.rows.map(row => strip(row.title, row.items.map(item => poster(item))));
      if (home.watching.length) rows.unshift(strip(text.watching, home.watching.map(item => poster(item))));
      // Con la app recién abierta los catálogos todavía están llegando.
      if (rows.length || !home.loading || tries > 20) return rows.length ? rows : note(text.emptyHome);
      await sleep(700);
    }
  },

  async library() {
    const items = await load('library');
    if (!items) return items === undefined ? note(text.failed) : null;
    if (!items.length) return note(text.emptyLibrary);
    return el('div', {class: 'grid'}, items.map(item => poster(item)));
  },

  async search(current) {
    const results = el('div', {class: 'row'});
    const input = el('input', {type: 'search', placeholder: text.searchFor, 'aria-label': text.searchFor, autocomplete: 'off', enterkeyhint: 'search'});
    input.value = query;
    let turn = 0, timer = 0;
    const find = async () => {
      const mine = ++turn;
      query = input.value.trim();
      if (query.length < 2) return results.replaceChildren();
      const answer = await call('search?q=' + encodeURIComponent(query));
      if (!answer || mine !== turn || !current()) return;
      const lists = (await answer.json()).filter(list => list.items.length);
      results.replaceChildren(...(lists.length ? lists.map(list => strip(text[list.kind], list.items.map(item => poster(item)))) : [note(text.nothing)]));
    };
    input.oninput = () => { clearTimeout(timer); timer = setTimeout(find, 350); };
    if (query) find(); else setTimeout(() => input.focus());
    return [input, results];
  },

  async title(current, kind, id, video) {
    const title = await load(`title/${encodeURIComponent(kind)}/${encodeURIComponent(id)}`);
    if (!title) return title === undefined ? note(text.failed) : null;
    const facts = [title.year, title.runtime].filter(Boolean).join(' · ');
    const people = (label, names) => names.length ? el('p', {class: 'facts'}, `${label}: ${names.join(', ')}`) : null;
    const chosen = title.episodes.find(episode => episode.id === video);
    // Una serie empezada abre la lista, con el episodio que sigue a mano.
    const going = title.episodes.find(episode => episode.id === title.next && !episode.watched);
    if (chosen) picked = {id, season: chosen.season};
    else if (picked.id !== id) picked = {};
    const hero = el('section', {class: 'hero'}, el('div', {},
      el('h1', {}, title.name),
      facts && el('p', {class: 'facts'}, facts),
      chosen ? el('p', {}, chosen.overview || '') : title.description && el('p', {}, title.description),
      !chosen && people(text.directors, title.directors),
      !chosen && people(text.cast, title.cast),
      !chosen && el('div', {class: 'buttons'}, going && el('a', {href: link('title', kind, id, going.id)}, el('button', {class: 'main', tabindex: -1}, text.resumeAt(named(going)))), saved(title))));
    if (title.background) hero.style.backgroundImage = `url(${JSON.stringify(title.background)})`;
    if (title.episodes.length && !chosen) return [hero, episodes(title)];
    const heading = chosen ? named(chosen) : '';
    const about = {name: chosen ? `${title.name} · ${heading}` : title.name, title: title.name, kind, id, video: chosen ? chosen.id : id};
    return [hero, el('section', {class: 'row'},
      chosen && el('div', {class: 'bar'}, el('h2', {}, heading), el('a', {href: link('title', kind, id)}, el('button', {tabindex: -1}, text.all))),
      sources(title, about, current))];
  },
};

/** "2×05 · El nombre" */
const named = episode => `${episode.season}×${String(episode.episode).padStart(2, '0')} · ${episode.title || text.episode(episode.episode)}`;

function saved(title) {
  const button = el('button', {onclick: async () => {
    const answer = await call(`library/${encodeURIComponent(title.kind)}/${encodeURIComponent(title.id)}`, {method: 'POST'});
    if (answer && answer.ok) { title.inLibrary = (await answer.json()).inLibrary; draw(); }
  }});
  const draw = () => { button.textContent = title.inLibrary ? text.added : text.add; };
  draw();
  return button;
}

function episodes(title) {
  const seasons = [...new Set(title.episodes.map(episode => episode.season))];
  const going = title.episodes.find(episode => episode.id === title.next);
  const list = el('div', {class: 'list'});
  const pick = el('select', {'aria-label': text.season(1)}, seasons.map(season => el('option', {value: season}, text.season(season))));
  const fill = () => {
    picked = {id: title.id, season: pick.value};
    list.replaceChildren(...title.episodes.filter(episode => episode.season === Number(pick.value)).map(episode => {
      const date = episode.released && new Date(episode.released).toLocaleDateString(language);
      return el('a', {class: 'item episode' + (episode.upcoming ? ' later' : ''), href: link('title', title.kind, title.id, episode.id)},
        el('div', {class: 'art'}, picture(episode.thumbnail), part(episode.progress), episode.watched && el('span', {class: 'seen', title: text.watched}, '✓')),
        el('div', {}, el('b', {}, `${episode.episode}. ${episode.title || text.episode(episode.episode)}`),
          el('small', {}, episode.upcoming ? [text.soon, date].filter(Boolean).join(' · ') : date || ''),
          episode.overview && el('p', {}, episode.overview)));
    }));
  };
  pick.value = picked.season ?? (going ? going.season : seasons[0]);
  if (pick.selectedIndex < 0) pick.selectedIndex = 0;
  pick.onchange = fill;
  fill();
  return el('section', {class: 'row'}, el('div', {class: 'bar'}, pick), list);
}

// --- Fuentes --------------------------------------------------------------------------------

const video = $('video');
for (const name of ['play', 'pause', 'ended']) video.addEventListener(name, () => awake());
const Media = window.MediaSource || window.ManagedMediaSource;
const supports = codecs => {
  const type = `video/mp4; codecs="${codecs}"`;
  return Boolean(Media && Media.isTypeSupported(type)) || (!Media || apple) && video.canPlayType(type) !== '';
};
const apple = navigator.vendor.startsWith('Apple');
const can = {
  hevc: supports('hvc1.1.6.L120.90'),
  hevc10: supports('hvc1.2.4.L120.90'),
  ac3: supports('ac-3'),
  eac3: supports('ec-3'),
};

/** Lo que se adivina por el nombre: 'yes', 'maybe' o 'no'. Lo seguro se sabe al abrirla. */
function guess(source) {
  const has = name => source.formats.includes(name);
  if (has('av1') || has('old') || has('hevc') && !can.hevc) return 'no';
  if (has('aac') || has('eac3') && can.eac3 || has('ac3') && can.ac3) return 'yes';
  if (has('dts') || has('truehd') || has('eac3') || has('ac3')) return 'no';
  return 'maybe';
}

/** Qué tan cerca está un idioma del elegido en Ajustes o, si no, del de este equipo: 0 es el mismo. */
function distance(name, wanted) {
  const code = (LANGUAGES[name] || [])[1];
  const own = (wanted || navigator.language).toLowerCase();
  if (!code) return 9;
  // Fuera de España, el español que se busca es el latino.
  const exact = own.startsWith('es') && own !== 'es' && own !== 'es-es' ? 'es-419' : own;
  if (code.toLowerCase() === exact) return 0;
  return sameLanguage(code, own) ? 1 : 9;
}

/** Los idiomas de una fuente, con nombre. Ya vienen ordenados: inglés, español, latino y el resto. */
function spokenIn(source) {
  const mixed = {'Dual audio': text.dual, 'Multi audio': text.multi};
  const extra = source.languages.filter(name => mixed[name]).map(name => mixed[name]);
  const known = source.languages.filter(name => LANGUAGES[name]);
  const named = known.slice(0, 3).map(name => `${LANGUAGES[name][0]} ${name === 'Spanish (Latin America)' ? text.latin : spoken(LANGUAGES[name][1]) || name}`);
  if (known.length > 3) named.push(`+${known.length - 3}`);
  return [...extra, ...named].join(' · ');
}

/** Cuánto le falta a una fuente para ser la ideal en este equipo (menos es mejor). */
function lacks(source, wanted) {
  const near = Math.min(9, ...source.languages.map(name => distance(name, wanted)));
  const mixed = source.languages.some(name => name === 'Dual audio' || name === 'Multi audio');
  const {seeders} = source;
  const has = tag => source.tags.includes(tag);
  return (source.guess === 'yes' ? 0 : 30)
    + (near < 9 ? near * 3 : mixed || !source.languages.length ? 15 : 25)
    + (source.instant || source.downloaded >= 0.995 ? -10 : seeders === null ? 5 : seeders >= 20 ? 0 : seeders >= 5 ? 10 : 40)
    // Dolby Vision solo no se ve en cualquier equipo; con HDR al lado, casi siempre.
    + (has('Dolby Vision') ? has('HDR') ? 12 : 35 : has('HDR') ? 4 : 0) + (has('CAM') ? 60 : 0)
    + ({'1080p': 0, '720p': 6, '4K': 8, SD: 20}[source.quality] ?? 25)
    // Con los demás datos iguales, la que comparte más gente.
    - Math.min(seeders || 0, 500) / 1000;
}

/** El filtro y el orden elegidos: siguen al pasar a otro título, hasta cerrar la página. */
const sift = {quality: 'any', sort: 0};
const QUALITIES = ['4K', '1080p', '720p', 'SD', 'others'];
const qualityOf = source => QUALITIES.includes(source.quality) ? source.quality : 'others';

/** En cada complemento, como en la computadora. El recomendado es el orden en que llegan. */
const SORTS = [
  null,
  (a, b) => (b.seeders ?? -1) - (a.seeders ?? -1),
  // Las que no dicen su tamaño, al final.
  (a, b) => (a.bytes || Number.MAX_VALUE) - (b.bytes || Number.MAX_VALUE),
  (a, b) => b.bytes - a.bytes,
];

/** Una fila de opciones de las que se elige una. */
function choices(label, options, chosen, pick) {
  const buttons = options.map(([value, name]) => el('button', {'aria-pressed': String(value === chosen), onclick: event => {
    for (const button of buttons) button.setAttribute('aria-pressed', String(button === event.currentTarget));
    pick(value);
  }}, name));
  return el('div', {class: 'choices', role: 'group', 'aria-label': label}, el('span', {'aria-hidden': 'true'}, label), buttons);
}

function sources(title, about, current) {
  const box = el('div', {class: 'row'});
  const status = note(title.sources.length ? text.searching : text.noAddons);
  const all = [];
  const wanted = title.audioLanguage;
  const groups = title.sources.map(addon => ({addon, node: el('div', {class: 'row'})}));
  // El lugar de la recomendada se guarda desde el principio, así la lista no salta al tocarla.
  const best = el('div', {class: 'row best', hidden: true}, el('h2', {}, text.best), note(text.choosing));
  const controls = el('div', {class: 'sift', hidden: true});
  // La calidad elegida en otro título puede no estar en este: ahí se muestran todas.
  let present = [];
  const quality = () => present.includes(sift.quality) ? sift.quality : 'any';
  const redraw = () => { for (const group of groups) if (group.draw) group.draw(); };
  const showControls = () => {
    const now = QUALITIES.filter(name => groups.some(group => (group.found || []).some(source => qualityOf(source) === name)));
    if (!now.length || String(now) === String(present)) return;
    present = now;
    const names = [['any', text.any], ...present.map(name => [name, name === 'others' ? text.others : name])];
    controls.replaceChildren(...[
      present.length > 1 && choices(text.quality, names, quality(), value => { sift.quality = value; redraw(); }),
      choices(text.sort, text.sorts.map((name, i) => [i, name]), sift.sort, value => { sift.sort = value; redraw(); }),
    ].filter(Boolean));
    controls.hidden = false;
  };
  box.append(...groups.filter(({addon}) => addon.id === 'last').map(group => group.node), best, controls,
    ...groups.filter(({addon}) => addon.id !== 'last').map(group => group.node), status);
  const recommend = () => {
    if (best.hidden || best.done || !current()) return;
    const found = all.filter(source => source.guess !== 'no' && !source.other).sort((a, b) => lacks(a, wanted) - lacks(b, wanted))[0];
    if (!found) return;
    best.done = true;
    best.lastChild.replaceWith(row(found, about, all));
  };
  // La última usada la sabe la computadora: aparece enseguida, y no se repite más abajo.
  let done;
  const last = title.sources.some(addon => addon.id === 'last') ? new Promise(next => { done = next; }) : null;
  Promise.resolve(last).then(used => { best.hidden = Boolean(used) || !groups.length; });
  // Algunos complementos tardan mucho: se elige entre lo que haya.
  setTimeout(recommend, 6000);
  Promise.all(groups.map(async group => {
    const {addon, node} = group;
    const path = [addon.id, about.kind, about.id, about.video].map(encodeURIComponent).join('/');
    const answer = await call('streams/' + path);
    let found = answer && answer.ok ? (await answer.json()).map(source => ({...source, guess: guess(source)})) : [];
    if (addon.id === 'last') {
      found = found.filter(source => source.guess !== 'no');
      done(found[0] && found[0].id);
    } else {
      const used = await last;
      found = found.filter(source => source.id !== used);
    }
    if (!found.length || !current()) return;
    // Los de otros episodios se apartan, salvo que no haya ninguno del pedido.
    const strays = found.some(source => !source.other) ? found.filter(source => source.other) : [];
    found = found.filter(source => !strays.includes(source));
    all.push(...found);
    const name = {downloaded: text.downloaded, last: text.last}[addon.id] || addon.name;
    // Lo que ya se pidió mostrar sigue a la vista al filtrar u ordenar.
    const shown = {bad: false, strays: false};
    group.draw = () => {
      const own = addon.id === 'last';
      const pick = list => {
        const kept = own || quality() === 'any' ? [...list] : list.filter(source => qualityOf(source) === quality());
        return own || !sift.sort ? kept : kept.sort(SORTS[sift.sort]);
      };
      const chosen = pick(found), away = pick(strays);
      const good = chosen.filter(source => source.guess !== 'no');
      const bad = chosen.filter(source => source.guess === 'no');
      const rows = [...good, ...shown.bad ? bad : [], ...shown.strays ? away : []];
      const reveal = (what, list, label) => list.length && !shown[what] && el('button', {onclick: () => { shown[what] = true; group.draw(); }}, label(list.length));
      node.replaceChildren(...(chosen.length || away.length ? [
        name && el('h2', {}, name), !good.length && chosen.length && note(text.noneWorks),
        rows.length && el('div', {class: 'list'}, columns(), rows.map(source => row(source, about, all))),
        reveal('bad', bad, text.more), reveal('strays', away, text.strays),
      ] : []).filter(Boolean));
    };
    if (addon.id !== 'last') {
      group.found = [...found, ...strays];
      const before = quality();
      showControls();
      // Recién ahora apareció la calidad elegida: los demás también se filtran.
      if (quality() !== before) redraw();
    }
    group.draw();
  })).then(() => {
    if (!groups.length) return;
    recommend();
    if (!best.done) best.hidden = true;
    if (all.length) status.remove(); else status.textContent = text.noSources;
  });
  return box;
}

/** Tamaño, semillas y origen, con los colores de la computadora. */
function figures(source) {
  const {size, seeders, origin} = source;
  const shared = seeders === null ? el('span') : el('span', {class: 'seeds' + (seeders >= 50 ? ' many' : seeders >= 10 ? ' some' : ''), title: text.people(seeders), 'aria-label': text.people(seeders)}, person(), String(seeders));
  return el('span', {class: 'figures'}, el('span', {class: source.huge && 'huge'}, size || ''), shared, el('span', {class: 'origin'}, origin || ''));
}

function person() {
  const icon = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const shape = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  icon.setAttribute('viewBox', '0 0 24 24');
  shape.setAttribute('d', 'M12 12a4.5 4.5 0 1 0 0-9 4.5 4.5 0 0 0 0 9zM4.5 21c0-4.5 3-7 7.5-7s7.5 2.5 7.5 7');
  icon.append(shape);
  return icon;
}

const columns = () => el('div', {class: 'columns', 'aria-hidden': 'true'}, text.columns.map(name => el('span', {}, name)));

function row(source, about, all) {
  const tags = [
    source.guess === 'yes' && el('span', {class: 'good'}, text.compatible),
    source.watched > 0.01 && el('span', {class: 'on'}, text.seen(Math.round(source.watched * 100))),
    source.downloaded >= 0.995 && el('span', {class: 'good'}, text.downloaded),
    source.downloaded > 0.005 && source.downloaded < 0.995 && el('span', {class: 'some'}, text.partly(Math.floor(source.downloaded * 100))),
    source.instant && el('span', {class: 'good'}, text.instant),
    source.other && el('span', {class: 'some'}, source.other),
    ...source.tags.map(tag => el('span', {}, tag)),
  ];
  const heard = spokenIn(source);
  return el('button', {class: `item source ${source.guess}${source.watched === undefined ? '' : ' last'}`, onclick: () => play(source, about, all)},
    el('span', {class: 'quality'}, source.quality || '—'),
    el('span', {}, el('b', {}, source.title || about.name),
      el('span', {class: heard ? 'heard' : 'heard unsaid'}, heard || text.unsaid),
      el('span', {class: 'tags'}, tags)),
    figures(source),
    part(source.watched));
}

// --- Reproductor ----------------------------------------------------------------------------

let session = null;

function notice(message) { $('notice').textContent = message; }

/** Avisa a la computadora por dónde va, para guardarlo en la biblioteca. */
function report(mine, event, last = false) {
  if (!mine.source) return;
  const body = JSON.stringify({event, time: video.currentTime || 0, duration: Number.isFinite(video.duration) ? video.duration : 0});
  const path = `api/watch/${mine.source.id}`;
  // Al cerrar la página, un pedido común se cancela.
  if (last) navigator.sendBeacon(path, new Blob([body], {type: 'application/json'}));
  else fetch(path, {method: 'POST', headers: {'Content-Type': 'application/json'}, body}).catch(() => {});
}

/** Termina lo que se está viendo, sin cerrar el reproductor. */
function endSession() {
  if (!session) return;
  const mine = session;
  if (video.currentTime > 0) report(mine, 'time');
  report(mine, 'stop');
  mine.events.abort();
  mine.stop();
  session = null;
  subtitles.off();
  for (const id of ['audio', 'subtitles', 'skip', 'next', 'cast', 'jump']) $(id).hidden = true;
}

function closePlayer() {
  if ($('player').hidden) return;
  endSession();
  video.removeAttribute('src');
  video.load();
  $('player').hidden = true;
  document.body.style.overflow = '';
  if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
  // El avance cambió: un momento después, así la computadora ya lo guardó.
  const mine = visit;
  setTimeout(() => { if (mine === visit && !session && !$('app').hidden) route(); }, 600);
}
$('close').onclick = closePlayer;

/** Si se está en la intro, el resumen o los créditos, un botón para saltarlos. */
function offerJump(button, skips, time, go) {
  const range = (skips || []).find(({start, end}) => time >= start - 0.25 && end - time > 1);
  button.hidden = !range;
  if (!range) return;
  button.textContent = text.skips[range.kind];
  button.onclick = () => { button.hidden = true; go(range.end); };
}

// La pantalla completa del navegador muestra solo el video: esta deja también los botones.
const standing = matchMedia('(max-width: 600px) and (orientation: portrait)');
const layout = () => $('player').classList.toggle('over', !standing.matches || document.fullscreenElement === $('player'));
standing.addEventListener('change', layout);
document.addEventListener('fullscreenchange', layout);
layout();
const whole = document.fullscreenEnabled && $('player').requestFullscreen;
// El iPhone solo sabe agrandar el video, con sus propios controles.
$('full').hidden = !whole && !video.webkitEnterFullscreen;
$('full').onclick = async () => {
  if (document.fullscreenElement) return document.exitFullscreen();
  if (!whole) return video.webkitEnterFullscreen();
  try {
    await $('player').requestFullscreen({navigationUI: 'hide'});
    // En el celular, además, lo acuesta. En los que no se puede, no pasa nada.
    await screen.orientation.lock('landscape');
  } catch { /* sigue como estaba */ }
};

const clock = seconds => {
  const [h, m, s] = [seconds / 3600, seconds / 60 % 60, seconds % 60].map(Math.floor);
  return (h ? [h, String(m).padStart(2, '0')] : [m]).concat(String(s).padStart(2, '0')).join(':');
};

// Los controles son propios: los del navegador, en pantalla completa, taparían "Saltar intro".
const step = seconds => { if (video.duration) video.currentTime = Math.min(video.duration - 0.5, Math.max(0, video.currentTime + seconds)); };
const toggle = () => { if (video.paused) video.play().catch(() => {}); else video.pause(); };
$('toggle').onclick = toggle;
$('less').onclick = () => step(-10);
$('more').onclick = () => step(10);
const seek = $('seek');
const showTime = () => {
  const known = Number.isFinite(video.duration) && video.duration > 0;
  seek.max = known ? Math.floor(video.duration) : 1;
  seek.disabled = !known;
  if (!seek.held) { seek.value = video.currentTime; $('at').textContent = clock(video.currentTime); }
  $('length').textContent = known ? clock(video.duration) : '';
};
seek.oninput = () => { seek.held = true; $('at').textContent = clock(Number(seek.value)); awake(); };
seek.onchange = () => { seek.held = false; video.currentTime = Number(seek.value); seek.blur(); };
const showPlaying = () => $('toggle-icon').setAttribute('d', video.paused ? 'M8 5v14l11-7z' : 'M7 5h4v14H7zM13 5h4v14h-4z');
const showVolume = () => {
  $('volume').value = video.muted ? 0 : video.volume;
  $('mute-icon').setAttribute('d', video.muted || !video.volume ? 'M16 9.5l5 5M21 9.5l-5 5' : 'M15.5 9a4.2 4.2 0 0 1 0 6M18 6.5a7.8 7.8 0 0 1 0 11');
};
$('volume').oninput = () => { video.muted = false; video.volume = Number($('volume').value); };
$('volume').onchange = () => { localStorage.setItem('volume', video.volume); $('volume').blur(); };
$('mute').onclick = () => { video.muted = !video.muted; };
video.volume = Number(localStorage.getItem('volume') ?? 1);
for (const name of ['timeupdate', 'durationchange', 'emptied', 'seeking']) video.addEventListener(name, showTime);
for (const name of ['play', 'pause', 'ended', 'emptied']) video.addEventListener(name, showPlaying);
video.addEventListener('volumechange', showVolume);
for (const name of ['waiting', 'seeking']) video.addEventListener(name, () => { $('spinner').hidden = false; });
for (const name of ['playing', 'canplay', 'seeked', 'emptied', 'error', 'ended']) video.addEventListener(name, () => { $('spinner').hidden = true; });
showTime(); showPlaying(); showVolume();
if (video.webkitShowPlaybackTargetPicker) {
  video.addEventListener('webkitplaybacktargetavailabilitychanged', event => { $('airplay').hidden = event.availability !== 'available'; });
  $('airplay').onclick = () => video.webkitShowPlaybackTargetPicker();
}
// Con el dedo, tocar el video muestra o esconde los controles; con el mouse, pausa.
let tap = {};
$('player').addEventListener('pointerdown', event => { tap = {finger: event.pointerType !== 'mouse', hidden: $('player').matches('.over.idle')}; }, true);
video.onclick = () => {
  if (!tap.finger || !$('player').classList.contains('over')) return toggle();
  if (!tap.hidden && !video.paused) { clearTimeout(resting); $('player').classList.add('idle'); }
};
video.ondblclick = () => { if (!tap.finger) $('full').click(); };
addEventListener('keydown', event => {
  if ($('player').hidden || $('devices').open || event.metaKey || event.ctrlKey || event.altKey || event.target.matches('select, input')) return;
  const run = {' ': toggle, k: toggle, ArrowLeft: () => step(-10), ArrowRight: () => step(10), f: () => $('full').click(), m: () => $('mute').click(), i: () => { if (!$('jump').hidden) $('jump').click(); }}[event.key];
  // La barra espaciadora ya aprieta el botón que tenga el foco.
  if (!run || event.key === ' ' && event.target.matches('button')) return;
  event.preventDefault();
  awake();
  run();
});

/** Las barras que van sobre el video se esconden a los 3 segundos; vuelven al tocar o al pausar. */
let resting = 0;
function awake() {
  clearTimeout(resting);
  $('player').classList.remove('idle');
  if (!video.paused) resting = setTimeout(() => $('player').classList.add('idle'), 3000);
}
for (const name of ['pointerdown', 'pointermove', 'change']) $('player').addEventListener(name, awake);
for (const id of ['audio', 'subtitles']) $(id).addEventListener('change', event => event.target.blur());
addEventListener('keydown', event => { if (event.key === 'Escape' && !document.fullscreenElement) closePlayer(); });

/** Las fuentes parecidas a una que no anduvo: mismo idioma y después la calidad más cercana. */
function similar(source, all, tried) {
  const level = item => ['4K', '1080p', '720p', 'SD'].indexOf(item.quality);
  const shares = item => !source.languages.length || item.languages.some(name => source.languages.includes(name));
  const score = item => (shares(item) ? 0 : 100) + Math.abs(level(item) - level(source)) * 10 + (item.guess === 'yes' ? 0 : 5);
  return all.filter(item => item.guess !== 'no' && !tried.has(item.id)).sort((a, b) => score(a) - score(b))[0];
}

async function play(source, about, all, at) {
  if (tv.on) return tv.send({id: tv.state.deviceId, name: tv.state.device}, source, all, {});
  endSession();
  const mine = session = {at, stop() {}, tried: new Set(), about, all, events: new AbortController()};
  $('player').hidden = false;
  document.body.style.overflow = 'hidden';
  $('playing').textContent = about.name;
  // Mientras dura el toque, así el navegador deja que el video arranque con sonido.
  video.play().catch(() => {});
  for (let left = 4; source && left > 0; left--) {
    mine.tried.add(source.id);
    if (await attempt(source, mine)) return;
    if (session !== mine) return;
    source = similar(source, all, mine.tried);
    if (source && left > 1) { notice(text.next); await sleep(1200); }
    if (session !== mine) return;
  }
  notice(text.noMore);
}

/** Abre una fuente. Devuelve si empezó a verse. */
async function attempt(source, mine) {
  $('audio').hidden = true;
  notice(text.opening);
  const late = setTimeout(() => notice(text.openingLong), 8000);
  try {
    const answer = await call('open/' + source.id, {method: 'POST'});
    if (!answer || session !== mine || !answer.ok) return false;
    const info = await answer.json();
    if (session !== mine) return false;
    const base = `v/${source.id}/`;
    info.resume = mine.at ?? info.resume;
    if (info.direct) {
      if (!await begin(mine, () => { video.src = base + 'direct'; }, info.resume)) return false;
      started(mine, source, info);
      return true;
    }
    const tracks = info.audio.map((track, index) => ({...track, index})).filter(track => usable(track.codecs));
    if (info.audio.length ? !tracks.length : !usable(info.codecs)) return false;
    const first = tracks.find(track => sameLanguage(track.language, info.audioLanguage)) || tracks.find(track => track.default) || tracks[0];
    const show = track => () => stream(mine, `${base}${track ? track.index : 0}/`, track ? track.codecs : info.codecs, info.durations);
    if (!await begin(mine, show(first), info.resume)) return false;
    mine.audio = first && first.language;
    started(mine, source, info);
    if (tracks.length > 1) {
      const label = (track, n) => [spoken(track.language) || text.track(n + 1), track.name, track.channels > 2 && `${track.channels - 1}.1`].filter(Boolean).join(' · ');
      $('audio').replaceChildren(...tracks.map((track, n) => el('option', {value: track.index}, label(track, n))));
      $('audio').value = first.index;
      $('audio').hidden = false;
      $('audio').onchange = async () => {
        const track = tracks.find(item => item.index === Number($('audio').value));
        mine.audio = track.language;
        await begin(mine, show(track), video.currentTime);
      };
    }
    return true;
  } finally {
    clearTimeout(late);
    if (session === mine && !mine.source) notice('');
  }
}

const usable = codecs => codecs.split(',').every(codec => supports(codec));

/** Pone el video y espera a que se vea la primera imagen o falle. */
function begin(mine, set, time = 0) {
  mine.stop();
  mine.stop = () => {};
  return new Promise(done => {
    const events = new AbortController();
    const finish = ok => { events.abort(); done(ok); };
    const on = (name, run) => video.addEventListener(name, run, {signal: events.signal});
    on('loadedmetadata', () => { if (time) video.currentTime = time; });
    on('loadeddata', () => finish(true));
    on('error', () => finish(false));
    on('failed', () => finish(false));
    // Al cerrar el reproductor se vacía el video.
    on('emptied', () => { if (session !== mine) finish(false); });
    set();
    video.play().catch(() => {});
  });
}

const languages = new Intl.DisplayNames([language], {type: 'language', fallback: 'none'});
function spoken(code) {
  try { return languages.of(code); } catch { return undefined; }
}
const sameLanguage = (a, b) => Boolean(a && b) && a.split('-')[0] === b.split('-')[0];


/** Ya se ve: desde acá se guarda el avance, y se ofrecen subtítulos y el episodio siguiente. */
function started(mine, source, info) {
  mine.source = source;
  mine.info = info;
  notice(info.resume ? text.resuming(clock(info.resume)) : '');
  setTimeout(() => { if (session === mine && $('next').hidden) notice(''); }, 3000);
  const on = (target, name, run) => target.addEventListener(name, run, {signal: mine.events.signal});
  report(mine, 'time');
  const timer = setInterval(() => { if (!video.paused) report(mine, 'time'); }, 5000);
  mine.events.signal.addEventListener('abort', () => clearInterval(timer));
  on(video, 'pause', () => { if (!video.ended) report(mine, 'pause'); });
  on(video, 'play', () => report(mine, 'play'));
  on(video, 'seeked', () => report(mine, 'seek'));
  on(video, 'ended', () => { report(mine, 'end'); offerNext(mine); });
  // Safari puede guardar la página y volver a mostrarla: ahí se sigue avisando.
  on(window, 'pagehide', () => { report(mine, 'time', true); report(mine, 'stop', true); });
  $('skip').hidden = !info.next;
  $('cast').hidden = false;
  on(video, 'timeupdate', () => offerJump($('jump'), info.skips, video.currentTime, end => { video.currentTime = end; }));
  subtitles.offer(mine, source, info);
}

// --- Subtítulos -----------------------------------------------------------------------------

function fileSubtitles(info) {
  const label = (item, n) => [spoken(item.language) || item.language, item.name, item.forced && text.forced].filter(Boolean).join(' · ') || text.subtitle(n + 1);
  return (info.subtitles || []).map((item, n) => ({...item, value: `file:${n}`, label: label(item, n)}));
}

/** Los de los complementos, por idioma: primero el elegido y los de este equipo. */
function addonSubtitles(list, wanted) {
  const groups = new Map();
  for (const item of list) {
    if (!groups.has(item.language)) groups.set(item.language, []);
    const items = groups.get(item.language);
    // Algunos complementos mandan decenas del mismo idioma.
    if (items.length < 8) items.push({...item, value: `addon:${item.id}`, label: `${spoken(item.language) || item.language} ${items.length + 1}`});
  }
  const own = navigator.language.toLowerCase();
  const rank = code => [wanted, own, own.split('-')[0], 'en'].findIndex(other => sameLanguage(code, other) || code === other) >>> 0;
  const sorted = [...groups].sort(([a], [b]) => rank(a) - rank(b) || a.localeCompare(b));
  return sorted.map(([code, items]) => [spoken(code) || code, items]);
}

function drawSubtitles(select, groups) {
  const {value} = select;
  select.replaceChildren(el('option', {value: 'off'}, text.noSubtitles), ...groups.filter(([, items]) => items.length).map(([label, items]) =>
    el('optgroup', {label}, items.map(item => el('option', {value: item.value}, item.label)))));
  select.value = value || 'off';
  select.hidden = select.options.length < 2;
}

const subtitles = {
  /** Los del archivo llegan de a poco, a una pista propia. */
  own: null,
  loaded: null,
  /** El que se ve. */
  item: null,

  off() {
    this.loaded = this.item = null;
    if (this.own) {
      this.own.mode = 'showing';
      for (const cue of [...this.own.cues || []]) this.own.removeCue(cue);
      this.own.mode = 'disabled';
    }
    for (const track of video.querySelectorAll('track')) track.remove();
  },

  async offer(mine, source, info) {
    const select = $('subtitles');
    const wanted = localStorage.getItem('subtitles') || info.subtitleLanguage;
    const file = fileSubtitles(info);
    let chosen = null;
    const pick = list => wanted === 'off' ? null : list.find(item => !item.forced && item.language === wanted) || list.find(item => !item.forced && sameLanguage(item.language, wanted));
    const draw = groups => drawSubtitles(select, groups);
    const all = [...file];
    select.onchange = () => {
      const item = all.find(other => other.value === select.value);
      chosen = item || 'off';
      localStorage.setItem('subtitles', item ? item.language : 'off');
      this.show(mine, source, item);
    };
    select.replaceChildren();
    draw([[text.fromFile, file]]);
    const choose = item => { if (item && !chosen) { chosen = item; select.value = item.value; this.show(mine, source, item); } };
    choose(pick(file));

    const answer = await call('subtitles/' + source.id);
    if (!answer || !answer.ok || session !== mine) return;
    const groups = addonSubtitles(await answer.json(), wanted);
    const items = groups.flatMap(([, items]) => items);
    all.push(...items);
    draw([[text.fromFile, file], ...groups]);
    choose(pick(items));
  },

  show(mine, source, item) {
    this.off();
    if (!item) return;
    this.item = item;
    if (item.value.startsWith('addon:')) {
      const track = el('track', {kind: 'subtitles', src: 'v/subtitles/' + item.id, srclang: item.language, label: item.label});
      track.onerror = () => { notice(text.subtitleFailed); setTimeout(() => notice(''), 3000); };
      video.append(track);
      track.track.mode = 'showing';
      return;
    }
    this.own ||= video.addTextTrack('subtitles', 'Rustream');
    this.own.mode = 'showing';
    this.feed(mine, source, item.value.slice(5));
  },

  /** Pide los subtítulos de los segmentos que se están por ver. */
  async feed(mine, source, number) {
    const loaded = this.loaded = new Set();
    const starts = [];
    let total = 0;
    for (const length of mine.info.durations) { starts.push(total); total += length; }
    const current = () => session === mine && this.loaded === loaded;
    while (current()) {
      const now = video.currentTime;
      const at = Math.max(0, starts.findLastIndex(start => start <= now + 0.05));
      let next = -1;
      // También el anterior: una línea puede empezar justo antes. Solo de lo que ya bajó, para
      // no pedirle otra cosa al torrent.
      for (let n = Math.max(0, at - 1); n < starts.length && starts[n] < now + 20; n++) {
        if (!loaded.has(n) && (n <= at || ready(starts[n] + 0.1))) { next = n; break; }
      }
      if (next < 0) { await sleep(500); continue; }
      loaded.add(next);
      const answer = await fetch(`v/${source.id}/lines/${number}/${next}`).catch(() => null);
      if (!current()) return;
      if (!answer || !answer.ok) { await sleep(2000); loaded.delete(next); continue; }
      for (const [start, end, line] of await answer.json()) {
        if (line && end > start && current()) this.own.addCue(new VTTCue(start, end, line));
      }
    }
  },
};

function ready(time) {
  for (let i = 0; i < video.buffered.length; i++) if (video.buffered.start(i) <= time && time < video.buffered.end(i)) return true;
  return false;
}

// --- Episodio siguiente ---------------------------------------------------------------------

function following(mine) {
  const audio = mine.audio ? '?audio=' + encodeURIComponent(mine.audio) : '';
  return mine.following ||= call(`next/${mine.source.id}${audio}`).then(answer => answer && answer.ok ? answer.json() : null);
}

async function goNext(mine) {
  $('next').hidden = true;
  // Mientras dura el toque, así el video siguiente arranca con sonido.
  notice(text.opening);
  const next = await following(mine);
  if (session !== mine) return;
  if (!next) return notice(text.noMore);
  const {about} = mine;
  const page = link('title', about.kind, about.id, next.episode.id);
  if (!next.source) {
    // Ninguna fuente se parece: se elige a mano.
    closePlayer();
    location.hash = page;
    return;
  }
  history.replaceState(null, '', page);
  shown = page;
  const all = next.all.map(source => ({...source, guess: guess(source)}));
  play({...next.source, guess: guess(next.source)}, {...about, name: `${about.title} · ${named(next.episode)}`, video: next.episode.id}, all);
}

async function offerNext(mine) {
  if (!mine.info.next) return;
  const name = named(mine.info.next);
  $('next').hidden = false;
  $('next-now').onclick = () => goNext(mine);
  let cancelled = !mine.info.autoNext;
  $('next-cancel').onclick = () => { cancelled = true; $('next').hidden = true; };
  $('next-title').textContent = text.nextTitle(name);
  following(mine);
  for (let left = 10; left > 0 && !cancelled; left--) {
    $('next-title').textContent = text.nextIn(name, left);
    await sleep(1000);
    // También se corta si se volvió para atrás o se pasó a mano.
    if (session !== mine || $('next').hidden) return;
    if (!video.ended) { $('next').hidden = true; return; }
  }
  if (!cancelled) goNext(mine);
}
$('skip').onclick = () => { if (session) goNext(session); };

/** Un video pasado a HLS. Safari lo abre solo; a los demás se les van dando los segmentos. */
function stream(mine, base, codecs, durations) {
  const type = `video/mp4; codecs="${codecs}"`;
  if (apple || !window.MediaSource || !MediaSource.isTypeSupported(type)) {
    video.src = base + 'master.m3u8';
    return;
  }
  const starts = [];
  let total = 0;
  for (const length of durations) { starts.push(total); total += length; }
  const media = new MediaSource();
  let alive = true, request = new AbortController();
  const jump = () => { request.abort(); request = new AbortController(); };
  video.addEventListener('seeking', jump);
  mine.stop = () => { alive = false; request.abort(); video.removeEventListener('seeking', jump); };
  const url = URL.createObjectURL(media);
  media.addEventListener('sourceopen', async () => {
    URL.revokeObjectURL(url);
    try {
      media.duration = total;
      const buffer = media.addSourceBuffer(type);
      const idle = () => buffer.updating ? new Promise(done => buffer.addEventListener('updateend', done, {once: true})) : undefined;
      const get = async name => {
        const answer = await fetch(base + name, {signal: request.signal});
        if (!answer.ok) throw new Error(name);
        return answer.arrayBuffer();
      };
      const has = index => {
        const middle = starts[index] + durations[index] / 2;
        for (let i = 0; i < buffer.buffered.length; i++) if (buffer.buffered.start(i) <= middle && middle < buffer.buffered.end(i)) return true;
        return false;
      };
      buffer.appendBuffer(await get('init.mp4'));
      let errors = 0;
      while (alive) {
        await idle();
        const now = video.currentTime;
        let next = starts.findLastIndex(start => start <= now + 0.05);
        next = Math.max(0, next);
        while (next < starts.length && starts[next] < now + 30 && has(next)) next++;
        if (next >= starts.length && media.readyState === 'open' && has(starts.length - 1)) media.endOfStream();
        if (next >= starts.length || starts[next] >= now + 30) { await sleep(300); continue; }
        try {
          const data = await get(`${next}.m4s`);
          if (!alive) return;
          await idle();
          // Se guarda lo de los últimos segundos y lo que viene; el resto se suelta.
          if (now > 40) { buffer.remove(0, now - 30); await idle(); }
          buffer.appendBuffer(data);
          errors = 0;
        } catch (error) {
          if (error.name === 'AbortError') continue;
          if (++errors > 4) throw error;
          await sleep(1000 * errors);
        }
      }
    } catch {
      if (alive) video.dispatchEvent(new Event('failed'));
    }
  }, {once: true});
  video.src = url;
}

// --- En la TV -------------------------------------------------------------------------------

/** La computadora lleva la transmisión: acá se muestra cómo va y se le mandan las órdenes. */
const tv = {
  on: false, state: null, timer: 0, misses: 0,
  /** De qué video son los subtítulos que se ofrecen. */
  offered: '',
  /** Las fuentes de la lista de donde salió, por si después no anda en este navegador. */
  all: [],

  forget() {
    clearTimeout(this.timer);
    this.on = false;
    this.state = null;
    this.offered = '';
    $('remote').hidden = $('on-tv').hidden = true;
  },

  async refresh() {
    clearTimeout(this.timer);
    const answer = await fetch('api/cast').catch(() => null);
    if (answer && answer.status === 401) return this.on ? start() : undefined;
    if (!answer || !answer.ok) {
      if (!this.on) return;
      if (++this.misses > 4) { closePlayer(); return showScreen('lost'); }
    } else {
      this.misses = 0;
      this.show(await answer.json());
    }
    this.again();
  },

  again() {
    clearTimeout(this.timer);
    if (this.on) this.timer = setTimeout(() => this.refresh(), $('remote').hidden ? 4000 : 1000);
  },

  async order(action, more = {}) {
    clearTimeout(this.timer);
    const answer = await call('cast', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({action, ...more})});
    if (answer && answer.ok) this.show(await answer.json());
    this.again();
  },

  open() {
    $('remote').hidden = false;
    this.refresh();
  },

  show(state) {
    if (state.state === 'gone') {
      const was = this.on;
      this.on = false;
      $('on-tv').hidden = true;
      if (!was || $('remote').hidden) return;
      if (!state.error) { $('remote').hidden = true; return route(); }
      // Se cortó: queda la pantalla, para poder seguir acá.
      this.message(state.error, true);
      $('remote-live').classList.add('off');
      $('remote-next').hidden = $('remote-skip').hidden = $('remote-stop').hidden = true;
      return;
    }
    this.on = true;
    this.state = state;
    const {about} = state;
    const over = state.state === 'over';
    const name = about.episode ? named(about.episode) : '';
    $('on-tv').hidden = false;
    $('on-tv').textContent = [text.onTv(state.device), about.title, name].filter(Boolean).join(' · ');
    $('remote-device').textContent = text.onTv(state.device);
    $('remote-title').textContent = about.title;
    $('remote-episode').textContent = name;
    const poster = $('remote-poster');
    poster.hidden = !about.poster;
    if (about.poster && poster.getAttribute('src') !== about.poster) poster.src = about.poster;
    const counting = state.nextIn !== null && !state.busy;
    if (state.error) this.message(state.error, true);
    else if (state.busy) this.message(text.opening);
    else if (counting) this.message(text.nextIn(named(about.next), state.nextIn));
    else if (state.note) this.message(text[state.note]);
    else this.message(over ? text.over : state.state === 'loading' ? text.loadingTv : '');
    $('remote-next').hidden = !counting;
    $('remote-skip').hidden = !about.next || counting || state.busy;
    $('remote-stop').hidden = false;
    $('remote-live').classList.toggle('off', over || state.busy || !state.duration);
    const time = $('remote-time');
    time.max = Math.max(1, Math.floor(state.duration));
    if (!time.held) { time.value = state.time; $('remote-at').textContent = clock(state.time); }
    offerJump($('remote-jump'), over || !state.duration ? [] : about.skips, state.time, end => this.order('seek', {value: end}));
    $('remote-length').textContent = state.duration ? clock(state.duration) : '';
    if (!$('remote-volume').held) $('remote-volume').value = state.volume;
    $('remote-icon').setAttribute('d', state.state === 'paused' ? 'M8 5v14l11-7z' : 'M7 5h4v14H7zM13 5h4v14h-4z');
    if (this.offered !== state.source && !$('remote').hidden) this.offer(state);
    if (document.activeElement !== $('remote-subtitles')) $('remote-subtitles').value = state.subtitle || 'off';
  },

  message(message, error = false) {
    $('remote-message').textContent = message.charAt(0).toUpperCase() + message.slice(1);
    $('remote-message').classList.toggle('error', error);
  },

  async offer({source, about}) {
    this.offered = source;
    const select = $('remote-subtitles');
    const file = fileSubtitles(about);
    let all = [...file];
    const draw = groups => { drawSubtitles(select, groups); select.value = this.state && this.state.subtitle || 'off'; };
    draw([[text.fromFile, file]]);
    select.onchange = () => {
      const item = all.find(other => other.value === select.value);
      localStorage.setItem('subtitles', item ? item.language : 'off');
      select.blur();
      this.order('subtitle', {value: select.value, language: item ? item.language : 'off'});
    };
    const answer = await call('subtitles/' + source);
    if (!answer || !answer.ok || this.offered !== source) return;
    const groups = addonSubtitles(await answer.json(), localStorage.getItem('subtitles') || about.subtitleLanguage);
    all = [...file, ...groups.flatMap(([, items]) => items)];
    draw([[text.fromFile, file], ...groups]);
  },

  /** Manda una fuente a la TV. Devuelve si se pudo. */
  async send(device, source, all, more, force = false) {
    const dialog = $('devices');
    $('devices-title').textContent = text.sending(device.name);
    $('devices-list').replaceChildren();
    $('devices-status').textContent = '';
    $('devices-force').hidden = true;
    if (!dialog.open) dialog.showModal();
    const turn = this.turn = {};
    // Si se dejó en pausa o se cambió algo, se manda lo de ahora.
    const answer = await call('cast/' + source.id, {
      method: 'POST', headers: {'Content-Type': 'application/json'},
      body: JSON.stringify({device: device.id, language: localStorage.getItem('subtitles') || undefined, ...more, force}),
    });
    if (!answer) { dialog.close(); return false; }
    if (this.turn !== turn) {
      // Se canceló mientras abría.
      if (answer.ok) this.order('stop');
      return false;
    }
    if (answer.ok) {
      this.all = all;
      this.offered = '';
      $('remote').hidden = false;
      dialog.close();
      if (session) { session.source = null; closePlayer(); }
      this.show(await answer.json());
      this.again();
      return true;
    }
    const problem = await answer.json().catch(() => ({}));
    if (answer.status === 409) {
      $('devices-title').textContent = text.warned;
      $('devices-status').textContent = problem.warnings.join(' ');
      $('devices-force').hidden = false;
      return new Promise(done => { $('devices-force').onclick = () => done(this.send(device, source, all, more, true)); });
    }
    $('devices-title').textContent = text.sendFailed;
    $('devices-status').textContent = problem.error === 'format' || problem.error === 'slow' ? text.sendFormat : '';
    return false;
  },

  /** Muestra las TV a medida que aparecen. */
  async choose(mine) {
    const dialog = $('devices');
    const list = $('devices-list');
    $('devices-title').textContent = text.whichTv;
    $('devices-force').hidden = true;
    list.replaceChildren();
    $('devices-status').textContent = text.searchingTv;
    dialog.showModal();
    const turn = this.turn = {};
    for (let tries = 0; dialog.open && this.turn === turn; tries++) {
      const answer = await call('cast/devices');
      if (!answer || !answer.ok || this.turn !== turn || !dialog.open) return;
      const found = await answer.json();
      const key = JSON.stringify(found);
      if (list.key !== key || !list.children.length) {
        list.key = key;
        list.replaceChildren(...found.map(device => el('button', {onclick: () => {
          const {item} = subtitles;
          this.send(device, mine.source, mine.all, {time: video.currentTime, subtitle: item ? item.value : 'off', language: item ? item.language : 'off'});
        }}, device.name)));
      }
      const late = tries > 9;
      $('devices-status').textContent = found.length ? (late ? '' : text.stillSearching) : late ? text.noTv : text.searchingTv;
      await sleep(late ? 3000 : 700);
    }
  },

  async here() {
    const {source, about, time, state} = this.state;
    const {all} = this;
    const episode = about.episode ? ` · ${named(about.episode)}` : '';
    const known = all.find(item => item.id === source) || {id: source, languages: [], formats: [], quality: null, guess: 'maybe'};
    // Mientras dura el toque, así el video arranca con sonido.
    video.play().catch(() => {});
    if (this.on) await this.order('stop');
    this.forget();
    play(known, {name: about.title + episode, title: about.title, kind: about.kind, id: about.id, video: about.video}, all, state === 'over' ? 0 : time);
  },
};

$('cast').onclick = () => {
  if (!session || !session.source) return;
  video.pause();
  tv.choose(session);
};
$('devices').onclose = () => { tv.turn = null; };
$('devices-cancel').onclick = () => $('devices').close();
$('on-tv').onclick = () => tv.open();
$('remote-close').onclick = () => { $('remote').hidden = true; route(); };
$('remote-play').onclick = () => tv.order(tv.state.state === 'paused' ? 'play' : 'pause');
$('remote-less').onclick = () => tv.order('seek', {value: Math.max(0, tv.state.time - 10)});
$('remote-more').onclick = () => tv.order('seek', {value: tv.state.time + 10});
$('remote-stop').onclick = () => tv.order('stop');
$('remote-here').onclick = () => tv.here();
$('remote-now').onclick = () => tv.order('next');
$('remote-cancel').onclick = () => tv.order('cancel');
$('remote-skip').onclick = () => {
  const {about, note} = tv.state;
  if (note !== 'next-failed') return tv.order('next');
  // Ninguna fuente se parece: se elige a mano, y lo que se elija va a la TV.
  $('remote').hidden = true;
  location.hash = link('title', about.kind, about.id, about.next.id);
};
for (const [id, action] of [['remote-time', 'seek'], ['remote-volume', 'volume']]) {
  const input = $(id);
  input.oninput = () => { input.held = true; if (action === 'seek') $('remote-at').textContent = clock(Number(input.value)); };
  input.onchange = async () => { await tv.order(action, {value: Number(input.value)}); input.held = false; };
}
document.addEventListener('visibilitychange', () => { if (!document.hidden && !$('app').hidden) tv.refresh(); });

start();
