import { call } from './lib.js';
/* Кружок. Движение задают числа: скорость, хаос, громкость. Они меняются плавно, поэтому состояния перетекают друг в друга.
   on — светится; flow — скорость течения; chaos — случайное вращение; warm — тёплый оттенок, когда нужен ответ. */
const LOOK = {
  off: { on: 0, flow: 0, chaos: 0, warm: 0 },
  idle: { on: .86, flow: .055, chaos: 0, warm: 0 },
  listen: { on: 1, flow: .3, chaos: 0, warm: 0 },
  think: { on: 1, flow: .8, chaos: 1, warm: 0 },
  speak: { on: 1, flow: .42, chaos: 0, warm: 0 },
  ask: { on: 1, flow: .16, chaos: 0, warm: 1 },
};
const VERT = 'attribute vec2 p;varying vec2 v;void main(){v=p;gl_Position=vec4(p,0.,1.);}';
const FRAG = `precision highp float;varying vec2 v;
uniform float t,on,chaos,warm,px;uniform vec4 l;uniform vec3 a;
mat2 rot(float x){float s=sin(x),c=cos(x);return mat2(c,-s,s,c);}
void main(){
  float ang=atan(v.y,v.x),live=l.x;
  // край дышит голосом: крупные волны от низких звуков, мелкие от высоких
  float w=sin(ang*2.+t*1.7)*l.y*.6+sin(ang*3.-t*2.3+1.)*l.z*.8+sin(ang*5.+t*3.1)*l.w*.6;
  float R=.70+.085*live+.035*w+.012*chaos*sin(ang*3.+a.x*2.);
  float r=length(v),d=r/R,edge=px*1.5/R;
  float body=1.-smoothstep(1.-edge,1.+edge,d);
  vec2 q=v/R;float z=sqrt(max(0.,1.-min(d,1.)*min(d,1.)));
  q*=1.-.28*z; // выпуклое стекло
  vec3 c1=mix(vec3(.16,.42,1.),vec3(1.,.45,.12),warm),c2=mix(vec3(.93,.23,.72),vec3(1.,.70,.25),warm),c3=mix(vec3(.15,.85,.92),vec3(1.,.32,.38),warm),c4=mix(vec3(.48,.27,1.),vec3(1.,.55,.2),warm);
  vec3 sum=vec3(0.);
  float bend=.34+.22*chaos+.30*live;
  for(int i=0;i<4;i++){
    float k=float(i),an=i==0?a.x:i==1?a.y:i==2?a.z:-.6*a.x+.5*a.y;
    vec2 s=rot(an+k*1.57)*q;
    s.y+=bend*sin(s.x*(1.9+.35*k)+t*(1.+.27*k)+k*2.1)+.12*(1.+chaos)*sin(s.x*4.3-t*1.6+k);
    s.x+=.22*sin(s.y*2.7+t*.8+k);
    float ribbon=exp(-abs(s.y)*(4.6-1.7*live-.7*chaos))*(.55+.45*cos(s.x*1.5+k));
    sum+=(i==0?c1:i==1?c2:i==2?c3:c4)*ribbon;
  }
  float core=exp(-dot(q,q)*5.)*(.34+.75*live+.22*chaos);
  vec3 deep=mix(vec3(.035,.04,.12),vec3(.12,.045,.03),warm);
  vec3 lit=deep+sum*(1.02+.55*live)+vec3(1.,.97,1.)*core;
  lit=1.-exp(-lit*1.35);
  float rim=pow(1.-z,2.6);
  lit+=mix(c3,c2,.5+.5*sin(ang+a.y))*rim*.42;
  // погасший: тёмное стекло без движения
  vec3 dead=vec3(.115,.12,.14)+vec3(.20,.21,.24)*rim+vec3(.05)*max(0.,v.y);
  vec3 col=mix(dead,lit,on);
  vec2 h=(v/R-vec2(-.30,.52))*rot(.5)*vec2(1.,2.3);
  col+=exp(-dot(h,h)*9.)*mix(.10,.34,on);
  float alpha=body*mix(.80,.97,on);
  float glow=exp(-max(0.,d-1.)*mix(11.,6.5,live))*(1.-body)*on*(.16+.42*live+.14*chaos)*smoothstep(1.,.86,r);
  vec3 halo=mix(c4,c1,.5+.5*sin(ang*2.+a.z));
  gl_FragColor=vec4(clamp(col,0.,1.)*alpha+halo*glow,alpha+glow*.75);
}`;
function painter(canvas) {
  const gl = canvas.getContext('webgl', { alpha: true, premultipliedAlpha: true, antialias: false, powerPreference: 'low-power' });
  if (!gl) return null;
  const pr = gl.createProgram();
  for (const [kind, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, FRAG]]) { const s = gl.createShader(kind); gl.shaderSource(s, src); gl.compileShader(s); gl.attachShader(pr, s); }
  gl.linkProgram(pr);
  if (!gl.getProgramParameter(pr, gl.LINK_STATUS)) { if (!gl.isContextLost()) console.warn('кружок:', gl.getProgramInfoLog(pr)); return null; }
  gl.useProgram(pr); gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0); gl.bindAttribLocation(pr, 0, 'p'); gl.vertexAttribPointer(gl.getAttribLocation(pr, 'p'), 2, gl.FLOAT, false, 0, 0);
  const u = Object.fromEntries(['t', 'on', 'chaos', 'warm', 'px', 'l', 'a'].map(n => [n, gl.getUniformLocation(pr, n)]));
  return x => { gl.viewport(0, 0, canvas.width, canvas.height); gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT);
    for (const n of ['t', 'on', 'chaos', 'warm']) gl.uniform1f(u[n], x[n]); gl.uniform1f(u.px, 2 / canvas.width); gl.uniform4fv(u.l, x.l); gl.uniform3fv(u.a, x.a); gl.drawArrays(gl.TRIANGLES, 0, 3); };
}
/** Без видеоускорения: те же числа, картинка проще. */
function plain(canvas) {
  const c = canvas.getContext('2d'); if (!c) return () => {};
  return x => { const n = canvas.width, m = n / 2, R = m * (.70 + .085 * x.l[0]);
    c.clearRect(0, 0, n, n); c.save(); c.beginPath(); c.arc(m, m, R, 0, 7); c.clip(); c.fillStyle = x.on > .5 ? '#0a0b1e' : '#1e1f25'; c.fillRect(0, 0, n, n); c.globalCompositeOperation = 'lighter'; c.globalAlpha = x.on;
    (x.warm > .5 ? ['#ff7a1f', '#ffb340', '#ff5261'] : ['#296bff', '#ed3bb8', '#26d9eb']).forEach((f, i) => { const at = x.a[i] + i * 2.1, k = R * (.42 + .12 * Math.sin(x.t + i)), X = m + Math.cos(at) * k, Y = m + Math.sin(at) * k, g = c.createRadialGradient(X, Y, 0, X, Y, R * (.85 + .3 * x.l[0])); g.addColorStop(0, f); g.addColorStop(1, 'transparent'); c.fillStyle = g; c.fillRect(0, 0, n, n); });
    c.restore(); };
}
const near = (now, want, dt, s) => want + (now - want) * Math.exp(-dt / s);

/** Рисует состояние на canvas. set(режим, громкость) — что показывать; run(да/нет) — рисовать ли вообще. */
export function orb(canvas) {
  let paint = painter(canvas) ?? plain(canvas), mode = 'off', goal = [0, 0, 0, 0], live = false, frame = 0, last = 0, drawn = 0;
  const x = { t: Math.random() * 40, on: 0, chaos: 0, warm: 0, flow: 0, l: [0, 0, 0, 0], a: [.4, 2.2, 4.4] };
  const spin = [0, 1, 2].map(() => ({ now: 0, want: 0, until: 0 })), calm = [.11, -.08, .06]; // спокойный оборот — около минуты
  const fit = () => { const n = Math.max(2, Math.round(canvas.clientWidth * devicePixelRatio)); if (canvas.width !== n) canvas.width = canvas.height = n; };
  const step = now => {
    frame = 0; if (!live) return;
    const look = LOOK[mode] ?? LOOK.idle, slow = mode === 'idle' && x.chaos < .02 && x.l[0] < .02;
    if (slow && now - drawn < 38) { frame = requestAnimationFrame(step); return; } // в покое хватает 25 кадров
    const dt = Math.min(.1, (now - last) / 1000 || .016); last = drawn = now;
    x.on = near(x.on, look.on, dt, look.on < x.on ? .55 : .35); x.warm = near(x.warm, look.warm, dt, .3); x.flow = near(x.flow, look.flow, dt, .4); x.chaos = near(x.chaos, look.chaos, dt, look.chaos ? .25 : .5);
    x.l = x.l.map((v, i) => near(v, goal[i], dt, goal[i] > v ? .035 : .11)); // вслед за слогом быстро, назад мягче
    x.t += dt * (x.flow * 2.2 + x.l[0] * 2.4) ;
    spin.forEach((s, i) => { // думает: у каждого слоя своя скорость и сторона, и они то и дело меняются
      if (now > s.until) { s.want = (Math.random() < .5 ? -1 : 1) * (1.6 + Math.random() * 6.4); s.until = now + 220 + Math.random() * 620; }
      s.now = near(s.now, s.want, dt, .16); x.a[i] += dt * (s.now * x.chaos + calm[i] * x.flow / LOOK.idle.flow * .5 * (1 - x.chaos) + x.l[0] * calm[i] * 9); });
    fit(); paint(x);
    if (mode === 'off' && x.on < .004) { x.on = 0; paint(x); return; } // погас: больше не рисуем
    frame = requestAnimationFrame(step);
  };
  const wake = () => { if (live && !frame) { last = performance.now(); frame = requestAnimationFrame(step); } };
  canvas.addEventListener('webglcontextlost', e => { e.preventDefault(); cancelAnimationFrame(frame); frame = 0; });
  canvas.addEventListener('webglcontextrestored', () => { paint = painter(canvas) ?? paint; wake(); });
  const ro = new ResizeObserver(wake); ro.observe(canvas);
  return { set(m, l) { mode = m; goal = l; wake(); }, run(on) { live = on; if (on) wake(); else { cancelAnimationFrame(frame); frame = 0; } }, close() { this.run(false); ro.disconnect(); } };
}

/** Кружок, который сам спрашивает у ядра, чем занята Кира. told получает новое состояние, когда меняется не только громкость. */
export function live(canvas, told = () => {}) {
  const o = orb(canvas); let on = false, timer = 0, was = '';
  const ask = async () => {
    clearTimeout(timer); let s;
    try { s = await call('orb'); } catch { s = { mode: 'off', level: [0, 0, 0, 0], status: '' }; }
    if (!on) return;
    o.set(s.mode, s.level);
    const key = s.mode + s.status + (s.ask ?? ''); if (key !== was) { was = key; told(s); }
    timer = setTimeout(ask, s.mode === 'speak' ? 25 : s.mode === 'listen' || s.mode === 'ask' ? 50 : 110);
  };
  return { run(x) { if (x === on) return; on = x; o.run(x); if (x) ask(); else clearTimeout(timer); }, close() { this.run(false); o.close(); } };
}
