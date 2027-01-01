// Las partículas del fondo: Rust las mueve (site-wasm/) y acá solo se dibujan con WebGL.

const VERTEX = `
attribute vec4 a;
uniform vec2 scale;
uniform float pixel;
varying vec3 color;
vec3 ramp(float h) {
  vec3 aqua = vec3(.03, .93, .9), blue = vec3(.05, .42, 1.), violet = vec3(.55, .25, 1.), pink = vec3(1., .3, .85), white = vec3(1., .96, 1.);
  if (h < .45) return mix(aqua, blue, h / .45);
  if (h < .7) return mix(blue, violet, (h - .45) / .25);
  if (h < .92) return mix(violet, pink, (h - .7) / .22);
  return mix(pink, white, clamp((h - .92) / .06, 0., 1.));
}
void main() {
  gl_Position = vec4(a.xy * scale, 0., 1.);
  gl_PointSize = a.z * pixel;
  color = ramp(a.w);
}`;
const FRAGMENT = `
precision mediump float;
varying vec3 color;
void main() {
  float d = length(gl_PointCoord - .5) * 2.;
  float light = smoothstep(1., .1, d);
  // The color can't be brighter than its opacity: Safari draws wrong colors where it is.
  gl_FragColor = vec4(color * light, light);
}`;

async function load() {
  const answer = await fetch('/stream.wasm');
  if (!answer.ok) throw new Error('stream.wasm');
  const {instance} = await WebAssembly.instantiate(await answer.arrayBuffer());
  return instance.exports;
}

/** `scene()` dice, en cada cuadro, qué formas mostrar y dónde. */
export async function stream(canvas, scene) {
  const gl = canvas.getContext('webgl', {alpha: true, antialias: false, powerPreference: 'low-power'});
  if (!gl) return null;
  const rust = await load();

  const program = gl.createProgram();
  for (const [kind, code] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
    const shader = gl.createShader(kind);
    gl.shaderSource(shader, code);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  const place = gl.getAttribLocation(program, 'a');
  gl.enableVertexAttribArray(place);
  gl.vertexAttribPointer(place, 4, gl.FLOAT, false, 0, 0);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  const [scale, pixel] = ['scale', 'pixel'].map(name => gl.getUniformLocation(program, name));

  const count = innerWidth < 860 ? 9000 : 24000;
  const start = rust.start(count);
  let aspect = 1;
  const resize = () => {
    const ratio = Math.min(devicePixelRatio || 1, 2);
    canvas.width = canvas.clientWidth * ratio;
    canvas.height = canvas.clientHeight * ratio;
    aspect = canvas.width / canvas.height;
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.uniform2f(scale, 1 / aspect, 1);
    gl.uniform1f(pixel, Math.max(3, canvas.height / 210));
  };
  addEventListener('resize', resize);
  resize();

  const pointer = {x: 99, y: 99};
  addEventListener('pointermove', event => {
    if (event.pointerType !== 'mouse') return;
    pointer.x = (event.clientX / innerWidth * 2 - 1) * aspect;
    pointer.y = 1 - event.clientY / innerHeight * 2;
  });
  document.documentElement.addEventListener('pointerleave', () => { pointer.x = pointer.y = 99; });

  let clock = 0, before = 0, moving = false, asked = 0;
  const advance = step => {
    clock += step;
    const {from, to, mix, x, y, size} = scene(aspect);
    rust.frame(clock, step, aspect, from, to, mix, x, y, size, pointer.x, pointer.y);
  };
  const draw = () => {
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(rust.memory.buffer, start, count * 4), gl.DYNAMIC_DRAW);
    gl.drawArrays(gl.POINTS, 0, count);
  };
  const tick = now => {
    asked = 0;
    if (!moving) return;
    // Detrás de una escena que tapa todo no hace falta calcular nada.
    if (scene(aspect).visible) {
      advance(Math.min(0.05, (now - before) / 1000));
      draw();
    }
    before = now;
    asked = requestAnimationFrame(tick);
  };
  return {
    play() { moving = true; before = performance.now(); asked ||= requestAnimationFrame(tick); },
    /** Quieto: solo cambia de forma al bajar por la página. */
    pause() { moving = false; this.settle(); },
    settle() {
      if (moving || !scene(aspect).visible) return;
      const time = clock;
      for (let i = 0; i < 40; i++) { advance(0.03); clock = time; }
      draw();
    },
  };
}
