// Rustream Player — prototipo visual en Tauri (sin funcionalidad real).

const movies = [
  { name: "Horizonte Rojo", year: "2026", genre: "Aventura", rating: "8.1", runtime: "2h 14m", c1: "#f03e3e", c2: "#3b0a0a", description: "Una expedición a los confines del desierto descubre una señal que nadie debía escuchar. Ahora la carrera es por volver a casa antes de que sea demasiado tarde." },
  { name: "La Última Frontera", year: "2025", genre: "Ciencia ficción", rating: "7.8", runtime: "2h 02m", c1: "#4263eb", c2: "#0c1440", description: "La tripulación de una nave colonia despierta siglos antes de lo previsto." },
  { name: "Código Ferris", year: "2026", genre: "Thriller", rating: "8.3", runtime: "2h 05m", c1: "#e8590c", c2: "#5c1a03", description: "Una programadora descubre que el sistema que ayudó a crear guarda un secreto capaz de cambiarlo todo." },
  { name: "El Faro", year: "2024", genre: "Misterio", rating: "7.2", runtime: "1h 47m", c1: "#0ca678", c2: "#03291d", description: "Dos fareros, una isla aislada y una tormenta que no termina." },
  { name: "Cielo de Óxido", year: "2025", genre: "Acción", rating: "7.6", runtime: "1h 55m", c1: "#d9480f", c2: "#2b1205", description: "En una ciudad industrial abandonada, un grupo de rebeldes enfrenta al último imperio." },
  { name: "Velocidad Crítica", year: "2026", genre: "Acción", rating: "6.9", runtime: "1h 49m", c1: "#fab005", c2: "#4a3300", description: "Un piloto retirado vuelve a la pista para una última carrera ilegal." },
  { name: "Ciudad Sumergida", year: "2024", genre: "Fantasía", rating: "7.7", runtime: "2h 08m", c1: "#1098ad", c2: "#032a31", description: "Bajo el océano existe una ciudad que nunca aparece en los mapas." },
  { name: "Tormenta Silenciosa", year: "2025", genre: "Drama", rating: "8.0", runtime: "1h 59m", c1: "#5f3dc4", c2: "#160b33", description: "Una familia separada por la guerra intenta reencontrarse." },
];

const series = [
  { name: "Los Cartógrafos", year: "2025", genre: "Aventura", rating: "8.6", runtime: "3 temporadas", c1: "#c2255c", c2: "#3a0a1c", description: "Un grupo de exploradores dibuja el mapa de un continente que cambia cada noche." },
  { name: "Noches de Neón", year: "2025", genre: "Ciencia ficción", rating: "7.4", runtime: "2 temporadas", c1: "#ae3ec9", c2: "#2a0b3a", description: "Detectives en una metrópolis donde los recuerdos se compran y se venden." },
  { name: "Marea Alta", year: "2025", genre: "Drama", rating: "7.9", runtime: "1 temporada", c1: "#1d4e89", c2: "#0b1d3a", description: "Un pueblo costero guarda un secreto que la marea está por revelar." },
  { name: "Ecos del Sur", year: "2024", genre: "Documental", rating: "8.0", runtime: "Miniserie", c1: "#2b8a3e", c2: "#0b2b14", description: "Un viaje por la Patagonia y las historias de quienes la habitan." },
  { name: "Paralelo 42", year: "2026", genre: "Thriller", rating: "8.2", runtime: "2 temporadas", c1: "#495057", c2: "#121416", description: "Una frontera, dos países y un crimen que nadie quiere investigar." },
  { name: "Jardín de Vidrio", year: "2024", genre: "Comedia", rating: "7.1", runtime: "4 temporadas", c1: "#74b816", c2: "#1d2e05", description: "Cuatro amigos heredan un invernadero en ruinas y un montón de problemas." },
  { name: "Señal Perdida", year: "2025", genre: "Terror", rating: "7.5", runtime: "1 temporada", c1: "#343a40", c2: "#050506", description: "Una radio que capta transmisiones de hace cincuenta años." },
];

const continueWatching = [
  { ...series[2], progress: 0.62 },
  { ...movies[2], progress: 0.25 },
  { ...series[3], progress: 0.81 },
  { ...series[1], progress: 0.4 },
];

const streams = [
  { addon: "Torrentio", quality: "4K", info: "HDR · HEVC · 18.4 GB · 👤 412" },
  { addon: "Torrentio", quality: "1080p", info: "BluRay · x264 · 2.9 GB · 👤 1.2k" },
  { addon: "Comet", quality: "1080p", info: "Debrid · WEB-DL · 3.1 GB" },
  { addon: "TorrentsDB", quality: "720p", info: "WEB-DL · 1.4 GB · 👤 380" },
  { addon: "NoTorrent", quality: "1080p", info: "HTTP directo" },
];

const content = document.getElementById("content");
const player = document.getElementById("player");
let selected = movies[0];

const grad = (t, deg = 155) => `background: linear-gradient(${deg}deg, ${t.c1}, ${t.c2})`;
const meta = (t) => `${t.year}  ·  ${t.genre}  ·  ${t.runtime}  ·  ★ ${t.rating}`;

function posterHTML(t, i, list) {
  return `<div class="poster" style="${grad(t)}" data-list="${list}" data-i="${i}">
    <div class="info"><div class="name">${t.name}</div><div class="sub">${t.year} · ★ ${t.rating}</div></div>
  </div>`;
}

function renderHome() {
  const hero = movies[0];
  content.innerHTML = `
    <section class="hero" style="${grad(hero, 120)}">
      <div class="tag">DESTACADO</div>
      <h1>${hero.name}</h1>
      <div class="meta">${meta(hero)}</div>
      <p class="desc">${hero.description}</p>
      <div class="buttons">
        <button class="btn primary" data-open="hero">▶&nbsp; Reproducir</button>
        <button class="btn secondary" data-open="hero">ⓘ&nbsp; Más info</button>
      </div>
    </section>
    <section class="section"><h2>Seguir viendo</h2><div class="row">
      ${continueWatching.map((t, i) => `
        <div class="cw" style="${grad(t, 120)}" data-list="cw" data-i="${i}">
          <div class="play">▶</div>
          <div class="info"><div class="name">${t.name}</div><div class="sub">Quedan ${Math.round((1 - t.progress) * 110)} min</div></div>
          <div class="bar"><span style="width:${t.progress * 100}%"></span></div>
        </div>`).join("")}
    </div></section>
    <section class="section"><h2>Películas populares</h2><div class="row">${movies.map((t, i) => posterHTML(t, i, "movies")).join("")}</div></section>
    <section class="section"><h2>Series populares</h2><div class="row">${series.map((t, i) => posterHTML(t, i, "series")).join("")}</div></section>
  `;
  content.scrollTop = 0;
}

function renderDetail() {
  const t = selected;
  content.innerHTML = `
    <section class="detail-hero" style="${grad(t, 120)}">
      <div class="shade"></div>
      ${posterHTML(t, 0, "none")}
      <div class="detail-info">
        <div class="back" id="back">← Volver</div>
        <div class="grow"></div>
        <h1>${t.name}</h1>
        <div class="meta">${meta(t)}</div>
        <p class="desc">${t.description}</p>
        <div class="buttons">
          <button class="btn primary" id="play">▶&nbsp; Reproducir</button>
          <button class="btn secondary">＋&nbsp; Mi biblioteca</button>
        </div>
      </div>
    </section>
    <section class="section"><h2>Fuentes disponibles (addons)</h2><div class="streams">
      ${streams.map((s) => `
        <div class="stream">
          <div class="quality">${s.quality}</div>
          <div><div class="addon">${s.addon}</div><div class="sinfo">${s.info}</div></div>
          <div class="go">▶</div>
        </div>`).join("")}
    </div></section>
  `;
  content.scrollTop = 0;
  document.getElementById("back").onclick = renderHome;
  document.getElementById("play").onclick = openPlayer;
  content.querySelectorAll(".stream").forEach((el) => (el.onclick = openPlayer));
}

// Clicks en tarjetas de la pantalla de inicio
content.addEventListener("click", (e) => {
  const openBtn = e.target.closest("[data-open]");
  if (openBtn) { selected = movies[0]; return renderDetail(); }
  const card = e.target.closest("[data-list]");
  if (!card || card.dataset.list === "none") return;
  const lists = { movies, series, cw: continueWatching };
  selected = lists[card.dataset.list][Number(card.dataset.i)];
  renderDetail();
});

// Barra lateral
document.querySelectorAll(".nav-item").forEach((el) => {
  el.onclick = () => {
    document.querySelectorAll(".nav-item").forEach((n) => n.classList.remove("active"));
    el.classList.add("active");
  };
});

// Reproductor simulado
const TOTAL_MIN = 112;
let position = 0.18;
let playing = true;
let timer = null;

const fmt = (m) => `${Math.floor(m / 60)}:${String(m % 60).padStart(2, "0")}`;

function openPlayer() {
  const t = selected;
  player.innerHTML = `
    <div class="video" style="background: radial-gradient(circle, ${t.c1} 0%, ${t.c2} 60%, #000 100%)"></div>
    <div class="hint">Aquí se dibuja el video de mpv</div>
    <div class="top">
      <button class="icon-btn" id="p-back">←</button>
      <div><div class="ptitle">${t.name}</div><div class="psub">${t.year} · ${t.genre}</div></div>
    </div>
    <div class="bottom">
      <div class="seek" id="seek">
        <div class="track"></div><div class="buffer"></div><div class="fill" id="fill"></div><div class="knob" id="knob"></div>
      </div>
      <div class="controls">
        <button class="icon-btn" id="p-play">⏸</button>
        <button class="icon-btn" id="p-rew">↺</button>
        <button class="icon-btn" id="p-fwd">↻</button>
        <button class="icon-btn" style="font-size:16px">🔊</button>
        <span class="time" id="time"></span>
        <span class="grow"></span>
        <button class="icon-btn small">CC</button>
        <button class="icon-btn">♪</button>
        <button class="icon-btn">⚙</button>
        <button class="icon-btn">⛶</button>
      </div>
    </div>`;
  player.classList.remove("hidden");

  const update = () => {
    document.getElementById("fill").style.width = `${position * 100}%`;
    document.getElementById("knob").style.left = `${position * 100}%`;
    document.getElementById("time").textContent = `${fmt(Math.floor(position * TOTAL_MIN))}  /  ${fmt(TOTAL_MIN)}`;
    document.getElementById("p-play").textContent = playing ? "⏸" : "▶";
  };
  const togglePlay = () => { playing = !playing; update(); };

  player.querySelector(".video").onclick = togglePlay;
  player.querySelector(".hint").onclick = togglePlay;
  document.getElementById("p-play").onclick = togglePlay;
  document.getElementById("p-rew").onclick = () => { position = Math.max(0, position - 0.01); update(); };
  document.getElementById("p-fwd").onclick = () => { position = Math.min(1, position + 0.01); update(); };
  document.getElementById("p-back").onclick = closePlayer;

  const seek = document.getElementById("seek");
  const seekTo = (e) => {
    const r = seek.getBoundingClientRect();
    position = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
    update();
  };
  seek.onmousedown = (e) => {
    seekTo(e);
    const move = (ev) => seekTo(ev);
    const up = () => { window.removeEventListener("mousemove", move); window.removeEventListener("mouseup", up); };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  clearInterval(timer);
  timer = setInterval(() => { if (playing) { position = Math.min(1, position + 0.0008); update(); } }, 250);
  update();
}

function closePlayer() {
  clearInterval(timer);
  player.classList.add("hidden");
}

renderHome();
