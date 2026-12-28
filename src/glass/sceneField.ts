import { settingsStore } from "../data/settingsStore";

/**
 * The scene backdrops (Settings → Visuals → Designs), one fragment shader each:
 * - borealis: green, blue and violet northern lights (the Aurora design)
 * - embers:   a warm glow from below with soft, out-of-focus sparks rising
 * - ow1-blue, ow1-violet: Overwatch 1's login screen, a still surface of large dark crystals that
 *   light up one at a time
 *
 * Soft light only: the rows fill the window and are see-through, so lines, grids and hard points
 * run through the names and ranks (Contour, Hex and Smoke were tried and rejected for it). The
 * crystals are the one exception, by request: large, with faint, blurred edges.
 *
 * One WebGL2 draw per update, capped at UPDATES a second like the ambient field: every redraw makes
 * the glass above re-blur. Nothing runs through React.
 */
export type SceneId = "borealis" | "embers" | "ow1-blue" | "ow1-violet";

const UPDATES = 30;
/** Canvas heights grow in steps of this, so dragging the window taller uncovers drawn pixels (see ambientField.ts). */
const HEIGHT_STEP = 256;
/** Share of the device pixels drawn: light this soft doesn't need them all. */
const RESOLUTION = 0.5;

const VERTEX = `#version 300 es
in vec2 position;
void main() { gl_Position = vec4(position, 0.0, 1.0); }`;

/** `point` is in window pixels from the top left, `view` the window's size in them. */
const HEAD = `#version 300 es
precision highp float;
uniform vec2 u_canvas;
uniform float u_scale;
uniform vec2 u_view;
uniform float u_time;
uniform vec3 u_base;
out vec4 fragColor;

float hash21(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}

float valueNoise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  vec2 u = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash21(i), hash21(i + vec2(1.0, 0.0)), u.x), mix(hash21(i + vec2(0.0, 1.0)), hash21(i + vec2(1.0, 1.0)), u.x), u.y);
}

vec3 scene(vec2 point, vec2 view, float t);

void main() {
  vec2 point = vec2(gl_FragCoord.x, u_canvas.y - gl_FragCoord.y) / u_scale;
  vec3 colour = scene(point, u_view, u_time);
  // A faint static grain against banding.
  colour += (hash21(gl_FragCoord.xy) - 0.5) * 3.0 / 255.0;
  fragColor = vec4(colour, 1.0);
}
`;

/**
 * Measured on a recording of the login screen: the crystals never move, and each lights up for about
 * a second every 7 to 10. They are a grid with its corners moved, two triangles to a cell.
 */
const crystals = (tint: string) => `
const vec3 TINT = ${tint};

float side(vec2 p, vec2 a, vec2 b) {
  vec2 e = b - a;
  return (e.x * (p.y - a.y) - e.y * (p.x - a.x)) / length(e);
}

vec2 corner(vec2 g) { return g + (vec2(hash21(g + 3.1), hash21(g + 17.7)) - 0.5) * 0.72; }

vec3 crystal(vec2 id, vec2 middle, vec2 p, vec2 span, float t) {
  float shade = hash21(id + 0.37);
  float turn = hash21(id + 9.1);
  float pace = hash21(id + 21.7);
  vec2 q = middle / span;
  // The tint at the top left, the base colour towards the bottom right, darker at the edges.
  vec3 c = mix(TINT * 0.18, u_base * 2.35, smoothstep(0.05, 0.75, q.x * 0.6 + q.y * 0.4 + 0.25 * (turn - 0.5)));
  c *= 1.18 - 0.62 * smoothstep(0.25, 1.05, length((q - vec2(0.36, 0.40)) * vec2(1.0, 0.95)));
  float lean = dot(p - middle, vec2(cos(6.2832 * turn), sin(6.2832 * turn)));
  c *= 0.62 + 0.8 * shade + lean * 0.5;
  float period = 7.0 + 3.0 * pace;
  float beat = (fract(t / period + hash21(id + 40.3)) - 0.5) * period;
  // About a quarter of them never light up.
  float flash = exp(-beat * beat / 0.75) * step(0.28, pace);
  // Darker than the login screen, which was too bright behind the rows (by request), with more
  // contrast between the crystals so they still show.
  return c * 0.62 + TINT * flash * (0.04 + 0.036 * shade) * (1.0 + lean * 1.4);
}

vec3 scene(vec2 point, vec2 view, float t) {
  float size = clamp(view.x * 0.37, 100.0, 260.0);
  vec2 p = point / size;
  vec2 span = view / size;
  // Blurred by request: each edge fades over this far to both sides, so no blur filter is needed.
  float edge = 0.045;
  vec3 sum = vec3(0.0);
  float weight = 0.0;
  // A moved corner reaches at most into the next cell, its blur included. Weighing the crystals by
  // how far a pixel is inside them blends them at their edges.
  for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
    vec2 g = floor(p) + vec2(x, y);
    vec2 a = corner(g), b = corner(g + vec2(1.0, 0.0)), c = corner(g + vec2(1.0, 1.0)), d = corner(g + vec2(0.0, 1.0));
    // Cut along the shorter diagonal, or the moved corners make slivers.
    bool across = dot(a - c, a - c) > dot(b - d, b - d);
    for (int k = 0; k < 2; k++) {
      vec2 u = k == 1 && across ? b : a;
      vec2 v = k == 0 ? b : c;
      vec2 w = k == 0 && !across ? c : d;
      float inside = smoothstep(-edge, edge, min(side(p, u, v), min(side(p, v, w), side(p, w, u))));
      if (inside <= 0.0) continue;
      sum += crystal(g * 2.0 + float(k), (u + v + w) / 3.0, p, span, t) * inside;
      weight += inside;
    }
  }
  return sum / max(weight, 1e-4);
}`;

const SCENES: Record<SceneId, string> = {
  "ow1-blue": crystals("vec3(0.44, 0.62, 1.0)"),
  "ow1-violet": crystals("vec3(0.66, 0.50, 1.0)"),

  borealis: `
float curtain(vec2 p, float t, float at, float seed) {
  float x = p.x * 2.4 + seed;
  float foot = at + 0.07 * sin(x * 1.3 + t * 0.35) + 0.05 * sin(x * 2.9 - t * 0.27) + 0.05 * (valueNoise(vec2(x * 1.7, t * 0.12)) - 0.5);
  float up = foot - p.y;
  // Soft foot, long fade upwards, folded into vertical rays.
  float shape = smoothstep(-0.035, 0.03, up) * exp(-max(up, 0.0) * (5.0 + 2.5 * valueNoise(vec2(x * 3.0, t * 0.2 + seed))));
  float rays = 0.2 + 0.8 * smoothstep(0.15, 0.9, valueNoise(vec2(x * 9.0 + sin(t * 0.2) * 1.5, t * 0.3))) + 0.35 * valueNoise(vec2(x * 30.0, t * 0.45));
  return shape * rays;
}

vec3 scene(vec2 point, vec2 view, float t) {
  vec2 p = point / view;
  vec3 c = vec3(0.10, 0.80, 0.56) * curtain(p, t, 0.40, 0.0) * 0.27;
  c += vec3(0.16, 0.50, 0.92) * curtain(p, t * 0.9, 0.62, 3.7) * 0.25;
  c += vec3(0.50, 0.30, 0.95) * curtain(p, t * 0.8, 0.88, 8.1) * 0.26;
  return u_base + c;
}`,

  embers: `
vec3 scene(vec2 point, vec2 view, float t) {
  vec2 p = point / view;
  // The fire's glow, breathing slowly, from below the window.
  float breath = 0.9 + 0.1 * sin(t * 0.7) * sin(t * 0.43 + 1.0);
  vec2 g = (p - vec2(0.5 + 0.06 * sin(t * 0.21), 1.1)) / vec2(0.85, 0.5);
  vec3 c = vec3(0.90, 0.30, 0.10) * exp(-dot(g, g) * 2.2) * 0.34 * breath;
  // Three depths of blurred sparks: one per cell, wandering inside it as the grid rises.
  for (int i = 0; i < 3; i++) {
    float depth = float(i);
    float cell = 210.0 - depth * 45.0;
    vec2 q = point / cell + vec2(depth * 3.7, t * (0.16 + depth * 0.05));
    vec2 id = floor(q);
    float seed = hash21(id + depth * 57.0);
    float phase = seed * 6.2832;
    vec2 at = 0.5 + vec2(0.22 * sin(t * (0.5 + seed) + phase), 0.2 * (hash21(id + 13.0) - 0.5));
    float away = length(fract(q) - at) * cell;
    float size = (15.0 - depth * 3.0) * (0.7 + 0.6 * hash21(id + 71.0));
    float flicker = 0.6 + 0.4 * sin(t * (0.6 + 0.8 * seed) + phase);
    // Half the cells are empty; sparks cool and fade as they climb.
    float life = step(0.5, hash21(id + 29.0)) * flicker * smoothstep(-0.1, 0.65, p.y);
    c += life * vec3(1.0, 0.45, 0.16) * exp(-away * away / (size * size)) * 0.17;
  }
  return u_base + c;
}`,
};

type Rgb = [number, number, number];
const rgb = (hex: string): Rgb => [1, 3, 5].map((start) => parseInt(hex.slice(start, start + 2), 16) / 255) as Rgb;

const UNIFORMS = ["u_canvas", "u_scale", "u_view", "u_time", "u_base"] as const;

interface View {
  readonly width: number;
  readonly height: number;
  /** Canvas pixels per window pixel. */
  readonly scale: number;
}

/** Compiles a scene on a context; `draw` paints it at a time, `free` drops what it made. */
function compileScene(gl: WebGL2RenderingContext, scene: SceneId) {
  const compile = (type: number, source: string) => {
    const shader = gl.createShader(type)!;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(`${scene}: ${gl.getShaderInfoLog(shader) ?? "shader"}`);
    return shader;
  };
  const program = gl.createProgram()!;
  gl.attachShader(program, compile(gl.VERTEX_SHADER, VERTEX));
  gl.attachShader(program, compile(gl.FRAGMENT_SHADER, HEAD + SCENES[scene]));
  gl.bindAttribLocation(program, 0, "position");
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program) ?? "program");
  const at = Object.fromEntries(UNIFORMS.map((name) => [name, gl.getUniformLocation(program, name)])) as Record<
    (typeof UNIFORMS)[number],
    WebGLUniformLocation | null
  >;
  const quad = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, quad);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  return {
    draw(view: View, time: number, base: string) {
      const { width, height } = gl.canvas;
      gl.viewport(0, 0, width, height);
      gl.useProgram(program);
      gl.uniform2f(at.u_canvas, width, height);
      gl.uniform1f(at.u_scale, view.scale);
      gl.uniform2f(at.u_view, view.width, view.height);
      gl.uniform1f(at.u_time, time);
      gl.uniform3fv(at.u_base, rgb(base));
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    },
    free() {
      gl.deleteBuffer(quad);
      gl.deleteProgram(program);
    },
  };
}

const CONTEXT: WebGLContextAttributes = { antialias: false, alpha: false, depth: false, stencil: false };

export interface SceneField {
  /** A new base colour. */
  set(background: string): void;
  destroy(): void;
}

const NO_FIELD: SceneField = { set() {}, destroy() {} };

/** Starts a scene; without WebGL2 (or if it fails) the backdrop's base colour shows instead. */
export function startSceneField(canvas: HTMLCanvasElement, scene: SceneId, background: string): SceneField {
  const gl = canvas.getContext("webgl2", CONTEXT);
  if (!gl || gl.isContextLost()) return NO_FIELD;
  try {
    return runSceneField(canvas, gl, scene, background);
  } catch (error) {
    console.error(error);
    return NO_FIELD;
  }
}

/** Where in its motion a scene starts (and the previews stand): well mixed, not all in step. */
const START_TIME = 40;

function runSceneField(canvas: HTMLCanvasElement, gl: WebGL2RenderingContext, scene: SceneId, initialBackground: string): SceneField {
  const compiled = compileScene(gl, scene);
  let background = initialBackground;
  let time = START_TIME;

  const draw = () => {
    const scale = canvas.width / window.innerWidth;
    compiled.draw({ width: window.innerWidth, height: window.innerHeight, scale }, time, background);
  };

  /** Sizes the canvas to the window, its height rounded up a step. Returns whether that cleared it. */
  const resize = () => {
    const pixels = (window.devicePixelRatio || 1) * RESOLUTION;
    const cover = Math.ceil(window.innerHeight / HEIGHT_STEP) * HEIGHT_STEP;
    // The backdrop sits inside the zoomed app: its CSS pixels are window pixels ÷ the UI scale.
    canvas.style.height = `${cover / settingsStore.get().uiScale}px`;
    const width = Math.max(1, Math.round(window.innerWidth * pixels));
    const height = Math.max(1, Math.round(cover * pixels));
    if (canvas.width === width && canvas.height === height) return false;
    canvas.width = width;
    canvas.height = height;
    return true;
  };

  let frame = 0;
  let timer = 0;
  let last = performance.now();
  const tick = (now: number) => {
    // A long gap (hidden window) resumes where it was instead of jumping ahead.
    time += Math.min((now - last) / 1000, 0.25);
    last = now;
    draw();
    // On whole periods of the page clock, shared with the rank effects (see ambientField.ts).
    const period = 1000 / UPDATES;
    const wait = (Math.round(now / period) + 1) * period - performance.now();
    timer = window.setTimeout(() => (frame = requestAnimationFrame(tick)), Math.max(0, wait));
  };

  const onResize = () => {
    if (resize()) draw();
  };
  window.addEventListener("resize", onResize);
  // The UI scale sets the canvas's CSS height.
  const stopSettings = settingsStore.subscribe(onResize);
  resize();
  draw();
  frame = requestAnimationFrame(tick);

  return {
    set(next) {
      background = next;
    },
    destroy() {
      cancelAnimationFrame(frame);
      window.clearTimeout(timer);
      window.removeEventListener("resize", onResize);
      stopSettings();
      compiled.free();
    },
  };
}

/** Previews are drawn at this size (window pixels) and shown at about half of it. */
const PREVIEW = { width: 360, height: 128 } as const;

const snapshots = new Map<SceneId, { background: string; image: string | null }>();

/**
 * A scene standing still, as an image for its preview in Settings. Drawn once on a context that is
 * let go of at once, and kept until the base colour changes (see ambientSnapshot). Null without WebGL2.
 */
export function sceneSnapshot(scene: SceneId, background: string): string | null {
  const kept = snapshots.get(scene);
  if (kept?.background === background) return kept.image;
  const canvas = document.createElement("canvas");
  canvas.width = PREVIEW.width;
  canvas.height = PREVIEW.height;
  const gl = canvas.getContext("webgl2", CONTEXT);
  let image: string | null = null;
  if (gl && !gl.isContextLost()) {
    try {
      compileScene(gl, scene).draw({ ...PREVIEW, scale: 1 }, START_TIME, background);
      image = canvas.toDataURL();
    } catch (error) {
      console.error(error);
    }
    gl.getExtension("WEBGL_lose_context")?.loseContext();
  }
  snapshots.set(scene, { background, image });
  return image;
}
