// The language: `?lang=es` in the address (handy for sharing), or the one chosen with the button on
// the top right, or the first one of the visitor's browser that we have, or English.
// No cookies: the browser tells the page its languages, and the choice stays on the device.
import {spanish} from '/es.js';

const english = {
  getFor: system => `Download for ${system}`, see: 'See the downloads', noteMac: 'Apple Silicon, macOS 15 or later. Also for Windows, Linux and Android TV.',
  count: n => `${n} ${n === 1 ? 'stream' : 'streams'}`, version: number => `Version ${number}, free for every screen you have.`,
};
// data-t is the content of an element; data-t-alt, data-t-aria-label… are its attributes.
const texts = [...document.querySelectorAll('[data-t]')];
const names = ['alt', 'aria-label', 'content'];
for (const node of texts) english[node.dataset.t] = node.innerHTML.trim();
for (const name of names) for (const node of document.querySelectorAll(`[data-t-${name}]`)) english[node.getAttribute(`data-t-${name}`)] = node.getAttribute(name);

const buttons = [...document.querySelectorAll('#language button')];
const listeners = [];
let now = 'en';

export const t = (key, ...values) => {
  const text = (now === 'es' ? spanish : english)[key];
  return typeof text === 'function' ? text(...values) : text;
};
/** Runs now and every time the language changes. */
export const onLanguage = run => { listeners.push(run); run(); };

function use(language) {
  now = language;
  document.documentElement.lang = language;
  for (const node of texts) node.innerHTML = t(node.dataset.t);
  for (const name of names) for (const node of document.querySelectorAll(`[data-t-${name}]`)) node.setAttribute(name, t(node.getAttribute(`data-t-${name}`)));
  for (const button of buttons) button.setAttribute('aria-pressed', String(button.value === language));
  for (const run of listeners) run();
}

const remembered = () => { try { return localStorage.getItem('language'); } catch { return null; } };
for (const button of buttons) button.onclick = () => {
  use(button.value);
  try { localStorage.setItem('language', button.value); } catch { /* it just isn't remembered */ }
  const url = new URL(location.href);
  if (url.searchParams.has('lang')) { url.searchParams.delete('lang'); history.replaceState(null, '', url); }
};
const ours = code => ['en', 'es'].find(language => (code || '').toLowerCase().split('-')[0] === language);
const wanted = [new URLSearchParams(location.search).get('lang'), remembered(), ...navigator.languages || []];
if (wanted.map(ours).find(Boolean) === 'es') use('es');
