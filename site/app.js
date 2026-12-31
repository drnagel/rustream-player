import {stream} from '/stream.js';
import {onLanguage, t} from '/language.js';

// --- Download buttons -----------------------------------------------------------------------
// Without this script (or if GitHub doesn't answer) every link opens the releases page.

function system() {
  const {userAgent: ua, maxTouchPoints} = navigator;
  if (/Android/.test(ua)) return /TV|BRAVIA|AFT/.test(ua) ? ['.apk', 'Android TV'] : null;
  // An iPad says it's a Mac, but no Mac has a touch screen.
  if (/iPhone|iPad/.test(ua) || /Macintosh/.test(ua) && maxTouchPoints > 1) return null;
  if (/Macintosh/.test(ua)) return ['macos-arm64.dmg', 'macOS'];
  if (/Windows/.test(ua)) return ['windows-x64-setup.exe', 'Windows'];
  if (/Linux/.test(ua)) return [/aarch64|arm64/.test(ua) ? 'linux-aarch64.AppImage' : 'linux-x86_64.AppImage', 'Linux'];
  return null;
}

const get = document.getElementById('get');
const mine = system();
let version = '';
onLanguage(() => {
  get.textContent = mine ? t('getFor', mine[1]) : t('see');
  if (mine && mine[1] === 'macOS') document.getElementById('get-note').textContent = t('noteMac');
  if (version) document.getElementById('version').textContent = t('version', version);
});
if (mine) {
  document.querySelector(`[data-file="${mine[0]}"]`).classList.add('yours');
} else {
  get.href = '#download';
}

(async () => {
  const answer = await fetch('https://api.github.com/repos/drnagel/rustream-player/releases/latest');
  if (!answer.ok) return;
  const {tag_name: tag, assets} = await answer.json();
  for (const link of document.querySelectorAll('[data-file]')) {
    const file = assets.find(asset => asset.name.endsWith(link.dataset.file));
    if (!file) continue;
    link.href = file.browser_download_url;
    if (mine && link.dataset.file === mine[0]) get.href = link.href;
  }
  version = tag.replace(/^v/, '');
  document.getElementById('version').textContent = t('version', version);
})().catch(() => {});

// --- The stream list ------------------------------------------------------------------------

const list = document.getElementById('streams');
const rows = [...list.children];
const chosen = {quality: 'any', sort: 'none'};

const showCount = () => { document.getElementById('count').textContent = t('count', rows.filter(row => !row.hidden).length); };
onLanguage(showCount);

document.getElementById('demo').addEventListener('click', event => {
  const picked = event.target.closest('button');
  if (!picked) return;
  const group = picked.parentElement;
  chosen[group.dataset.kind] = picked.dataset.value;
  for (const other of group.querySelectorAll('button')) other.setAttribute('aria-pressed', String(other === picked));
  const way = {none: 0, small: 1, large: -1}[chosen.sort];
  list.append(...[...rows].sort((a, b) => way * (a.dataset.size - b.dataset.size)));
  for (const row of rows) row.hidden = chosen.quality !== 'any' && row.dataset.quality !== chosen.quality;
  showCount();
});

// --- Scenes ---------------------------------------------------------------------------------

const $ = selector => document.querySelector(selector);
const clamp = (value, low = 0, high = 1) => Math.min(high, Math.max(low, value));
const calm = matchMedia('(prefers-reduced-motion: reduce)');
const land = $('.land'), film = $('.film'), devices = $('.devices'), last = $('.download');
const box = node => node.getBoundingClientRect();

function follow() {
  // From when it peeks in at the bottom to when it's well in view. It never holds the scroll.
  const seen = clamp((innerHeight - box(land).top) / (innerHeight * 0.75));
  land.style.setProperty('--p', calm.matches ? 1 : (1 - (1 - seen) ** 2).toFixed(4));
  const couch = box(devices);
  if (!calm.matches) devices.style.setProperty('--drift', clamp((couch.top + couch.height / 2 - innerHeight / 2) / innerHeight, -1, 1).toFixed(4));
}
addEventListener('scroll', follow, {passive: true});
addEventListener('resize', follow);
follow();

/** The logo on the hero, streams behind the next two scenes, and a tunnel at the end. */
function scene(aspect) {
  const low = box(last);
  if (low.top < innerHeight) return {from: 2, to: 2, mix: 0, x: aspect > 1 ? aspect * 0.35 : 0, y: 0.3, size: 1, visible: low.bottom > 0};
  const mix = clamp(scrollY / innerHeight * 1.1);
  const wide = aspect > 1;
  const away = 1 - mix;
  return {from: 0, to: 1, mix, x: away * (wide ? aspect * 0.42 : 0.02), y: away * (wide ? 0.3 : 0.36), size: 1 - away * (wide ? 0.3 : 0.62), visible: box(film).top > 0};
}

const button = $('#motion');
stream($('#stage'), scene).then(stage => {
  if (!stage) return;
  let still = calm.matches;
  const apply = () => {
    button.setAttribute('aria-pressed', String(still));
    if (still) stage.pause(); else stage.play();
  };
  button.onclick = () => { still = !still; apply(); };
  addEventListener('scroll', () => stage.settle(), {passive: true});
  addEventListener('resize', () => stage.settle());
  apply();
}).catch(() => { button.hidden = true; });

// --- The film -------------------------------------------------------------------------------

const video = $('#video'), seek = $('#seek'), caption = $('#caption'), play = $('#play');
const lines = [...document.querySelectorAll('.film .sr li')];
let stopped = calm.matches;
let subtitles = true;

const showTime = () => {
  const length = video.duration || 20;
  seek.max = length;
  seek.value = video.currentTime;
  caption.textContent = subtitles ? lines[Math.min(lines.length - 1, Math.floor(video.currentTime / length * lines.length))].textContent : '';
};
const showPlaying = () => play.querySelector('path').setAttribute('d', video.paused ? 'M8 5v14l11-7z' : 'M7 5h4v14H7zM13 5h4v14h-4z');
for (const name of ['timeupdate', 'loadedmetadata', 'seeking']) video.addEventListener(name, showTime);
for (const name of ['play', 'pause']) video.addEventListener(name, showPlaying);
// Cloudflare Pages always answers with the whole file, and Safari on iPhone asks for videos in
// parts. So it's downloaded once, when the scene is near, and played from memory.
let file;
const load = () => file ||= fetch('/img/sintel.mp4').then(answer => answer.blob()).then(blob => { video.src = URL.createObjectURL(blob); }).catch(() => { file = null; });
let onscreen = false;
const start = async () => { await load(); if (onscreen && !stopped) video.play().catch(() => {}); };
const toggle = () => { stopped = !video.paused; if (stopped) video.pause(); else start(); };
play.onclick = toggle;
video.onclick = toggle;
seek.oninput = () => { video.currentTime = Number(seek.value); };
$('#cc').onclick = event => { subtitles = !subtitles; event.currentTarget.setAttribute('aria-pressed', String(subtitles)); showTime(); };
const cycle = (name, values) => { let at = 0; return () => { at = (at + 1) % values.length; caption.style.setProperty(name, values[at]); }; };
$('#color').onclick = cycle('--color', ['#fff', '#ffe14d', '#0be6e6', '#ff9be8']);
$('#size').onclick = cycle('--size', ['1', '1.35', '.75']);
onLanguage(showTime);
new IntersectionObserver(([entry], near) => { if (entry.isIntersecting && !calm.matches) { near.disconnect(); load(); } }, {rootMargin: '100% 0px'}).observe(film);
// It only plays while it's on screen.
new IntersectionObserver(([entry]) => {
  onscreen = entry.isIntersecting;
  if (!onscreen) video.pause();
  else if (!stopped) start();
}, {threshold: 0.3}).observe(film);
