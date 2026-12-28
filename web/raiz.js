// La planta de la portada. Es el mismo dibujo que hace el programa (crates/raiz-gui/src/garden.rs y
// rootmap.rs): cintas de ancho variable que salen siempre de la misma semilla.
(() => {
  'use strict';
  const uno = (q, de = document) => de.querySelector(q);
  const todos = (q, de = document) => [...de.querySelectorAll(q)];
  const corte = uno('.corte'), suelo = uno('#suelo'), lienzo = uno('#planta');
  const quieto = matchMedia('(prefers-reduced-motion: reduce)');
  const oscuro = matchMedia('(prefers-color-scheme: dark)');

  const entre = (v, a, b) => Math.min(b, Math.max(a, v));
  const mezcla = (a, b, t) => a + (b - a) * t;
  const suave = t => (t = entre(t, 0, 1)) * t * (3 - 2 * t);
  const frena = t => 1 - (1 - entre(t, 0, 1)) ** 3;
  const rgb = h => [h >> 16, (h >> 8) & 255, h & 255];
  const tinte = (a, b, t) => rgb(a).map((v, i) => Math.round(mezcla(v, rgb(b)[i], t))).reduce((s, v) => s * 256 + v, 0);
  const color = (h, a = 1) => `rgba(${rgb(h)},${a})`;

  const TIERRA = {
    claro: { capas: [0x7A5B42, 0x684B35, 0x553C2A, 0x422E20], linea: 0x8D6E54, piedra: 0x9A7F69, mota: 0xA68A72, raiz: 0xDCC29D, punta: 0xFBF0D9, hierba: 0x6A9A3A, tallo: 0x4B8424, semilla: 0x5865B0 },
    oscuro: { capas: [0x57402E, 0x483324, 0x39281C, 0x2A1D14], linea: 0x6B5140, piedra: 0x7A6350, mota: 0x8A705A, raiz: 0xC9AE88, punta: 0xF4E7CC, hierba: 0x6E8F3E, tallo: 0x5C8F33, semilla: 0x7B86C4 },
  };
  const tierra = () => TIERRA[oscuro.matches ? 'oscuro' : 'claro'];

  // Números repetibles: la misma semilla da siempre la misma planta.
  const azar = semilla => {
    let s = semilla >>> 0;
    const u = () => {
      s = (s + 0x6D2B79F5) >>> 0;
      let t = Math.imul(s ^ (s >>> 15), s | 1);
      t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
    return { u, de: (a, b) => a + (b - a) * u(), lado: () => (u() < 0.5 ? -1 : 1) };
  };

  // Una cinta: `medio(i)` es la mitad de su ancho en cada punto.
  const cinta = (c, pts, medio, relleno) => {
    const n = pts.length, der = [];
    if (n < 2) return;
    c.beginPath();
    for (let i = 0; i < n; i++) {
      const [ax, ay] = pts[Math.max(i - 1, 0)], [bx, by] = pts[Math.min(i + 1, n - 1)];
      const l = Math.hypot(bx - ax, by - ay) || 1, h = medio(i), nx = (-(by - ay) / l) * h, ny = ((bx - ax) / l) * h;
      const [x, y] = pts[i];
      if (i) c.lineTo(x + nx, y + ny); else c.moveTo(x + nx, y + ny);
      der.push([x - nx, y - ny]);
    }
    for (let i = n - 1; i >= 0; i--) c.lineTo(der[i][0], der[i][1]);
    c.closePath();
    c.fillStyle = relleno;
    c.fill();
  };

  // ---------------------------------------------------------------- Raíces

  // Una hebra nace de otra (`madre`) a una distancia `s0` de su principio.
  class Hebra {
    constructor(pts, w0, w1, t0, t1, nivel, madre = null, s0 = 0) {
      Object.assign(this, { pts, w0, w1, t0, t1, nivel, madre, s0, acc: [0] });
      for (let i = 1; i < pts.length; i++) this.acc.push(this.acc[i - 1] + Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]));
      this.largo = this.acc[this.acc.length - 1];
      this.antes = madre ? madre.antes + s0 : 0;
      this.mayor = madre ? madre.mayor : this;
      this.abre = 0;
    }

    en(s) {
      const { pts, acc } = this;
      if (s <= 0) return pts[0];
      if (s >= this.largo) return pts[pts.length - 1];
      let a = 0, b = acc.length - 1;
      while (b - a > 1) { const m = (a + b) >> 1; if (acc[m] <= s) a = m; else b = m; }
      const t = (s - acc[a]) / (acc[b] - acc[a] || 1);
      return [mezcla(pts[a][0], pts[b][0], t), mezcla(pts[a][1], pts[b][1], t)];
    }

    angulo(s) {
      const a = this.en(s - 4), b = this.en(s + 4);
      return Math.atan2(b[0] - a[0], b[1] - a[1]);
    }

    // Dónde está el punto `s` cuando la planta ha subido `d`. La raíz sale por el hueco que ella
    // misma ocupaba y, ya fuera, cuelga del pie de la planta.
    sale(s, d) {
      let t = s - d, h = this;
      while (t < 0 && h.madre) { t += h.s0; h = h.madre; }
      if (t >= 0) return h.en(t);
      const total = this.antes + s, aire = suave((-t - HONDO) / 120);
      return [(this.abre * 62 * (1 - Math.exp(-total / 190)) + Math.sin(total * 0.035 + this.abre * 9) * 4) * aire, t];
    }
  }

  // Lo que mide la semilla bajo tierra: de su base salen las raíces.
  const HONDO = 58;

  const camina = (r, de, ang, largo, pasos, ancho, fondo) => {
    const pts = [de];
    let [x, y] = de;
    for (let i = 0; i < pasos; i++) {
      ang = ang * 0.92 + r.de(-0.2, 0.2);
      if (Math.abs(x) > ancho * 0.46 && ang * x > 0) ang *= 0.5;
      x = entre(x + Math.sin(ang) * largo / pasos, -ancho * 0.5, ancho * 0.5);
      y = entre(y + Math.cos(ang) * largo / pasos, 2, fondo);
      pts.push([x, y]);
    }
    return pts;
  };

  // Una raíz por cada grupo de restos, como en el programa: las carpetas, en el centro y más hondas.
  const raices = (semilla, ancho, alto) => {
    // En estrecho, más escalonadas: así caben los nombres.
    const hebras = [], N = 7, k = alto / 430, [baja, curva] = ancho < 520 ? [0.56, 1] : [0.46, 1.25];
    for (let i = 0; i < N; i++) {
      const r = azar(semilla + i * 7919), f = (i / (N - 1)) * 2 - 1;
      const fin = [f * ancho * 0.42 + r.de(-6, 6), alto * (0.90 - baja * Math.abs(f) ** curva) + r.de(-8, 8)];
      const dobla = [fin[0] * r.de(0.14, 0.32), fin[1] * r.de(0.42, 0.56)];
      const [a, b] = [r.de(0, 6), r.de(0, 6)], pts = [];
      for (let j = 0; j <= 48; j++) {
        const u = j / 48, v = 1 - u;
        const onda = (Math.sin(u * 9 + a) * 3.6 + Math.sin(u * 17 + b) * 1.8) * Math.sqrt(u * v * 4) * k;
        pts.push([2 * u * v * dobla[0] + u * u * fin[0] + onda, 2 * u * v * dobla[1] + u * u * fin[1] + onda * 0.25]);
      }
      const mayor = new Hebra(pts, (i === 3 ? 13 : 8.6) * Math.sqrt(k), 1.7, 0, 0.78, 0);
      mayor.abre = f; mayor.grupo = i;
      const n = Math.round(mayor.largo / 46);
      let lado = r.lado();
      for (let j = 0; j < n; j++) {
        const u = 0.1 + 0.86 * (j + r.de(0.15, 0.85)) / n, s0 = u * mayor.largo;
        lado = r.u() < 0.16 ? lado : -lado;
        const largo = Math.min(ancho, alto) * r.de(0.12, 0.25) * (1.12 - 0.5 * u);
        const t0 = 0.72 * u, w = mezcla(5.4, 2.3, u) * r.de(0.75, 1.05) * Math.sqrt(k);
        const lat = new Hebra(camina(r, mayor.en(s0), mayor.angulo(s0) + lado * r.de(0.7, 1.2), largo, 11, ancho, alto), w, 0.9, t0, t0 + 0.2, 1, mayor, s0);
        lat.abre = f + lado * 0.22;
        let otro = r.lado();
        for (let m = 0; m < 3; m++) {
          const v = 0.2 + 0.7 * (m + r.u()) / 3, s1 = v * lat.largo;
          otro = -otro;
          const sub = new Hebra(camina(r, lat.en(s1), lat.angulo(s1) + otro * r.de(0.5, 0.95), largo * r.de(0.24, 0.46), 6, ancho * 1.03, alto + 6), w * 0.5, 0.5, t0 + 0.2 * v, t0 + 0.2 * v + 0.13, 2, lat, s1);
          sub.abre = lat.abre + otro * 0.1;
          hebras.push(sub);
        }
        hebras.push(lat);
      }
      // Pelillos: textura.
      for (let j = 0, m = Math.round(mayor.largo / 12); j < m; j++) {
        const s0 = mayor.largo * (0.05 + 0.93 * (j + r.u()) / m), l = r.de(9, 30) * (1.15 - s0 / mayor.largo) * k;
        const pelo = new Hebra(camina(r, mayor.en(s0), mayor.angulo(s0) + r.lado() * r.de(0.8, 1.35), l, 4, ancho, alto), 1.2, 0.5, 0.78 * s0 / mayor.largo, 0.78 * s0 / mayor.largo + 0.1, 3, mayor, s0);
        pelo.abre = f;
        hebras.push(pelo);
      }
      hebras.push(mayor);
    }
    return hebras.sort((a, b) => b.nivel - a.nivel);
  };

  const FUERZA = [1, 0.95, 0.8, 0.42];
  // Lo tuyo no se marca nunca: su raíz se dibuja más apagada y es la que se queda.
  const TUYO = 6;

  const pintaRaices = (c, hebras, crece, d, t, techo, sola) => {
    for (const h of hebras) {
      const g = frena((crece - h.t0) / (h.t1 - h.t0)), hasta = h.largo * g;
      if (hasta < 1) continue;
      const tuya = h.mayor.grupo === TUYO, sube = tuya ? 0 : d;
      if (sube > h.antes + h.largo + techo) continue;
      const pts = [], en = [];
      for (let i = 0; i < h.pts.length && h.acc[i] < hasta; i++) { pts.push(h.sale(h.acc[i], sube)); en.push(h.acc[i]); }
      pts.push(h.sale(hasta, sube)); en.push(hasta);
      const medio = i => 0.5 * Math.min(mezcla(h.w0, h.w1, (en[i] / h.largo) ** 0.8), h.w1 + (hasta - en[i]) * 0.16);
      c.globalAlpha = FUERZA[h.nivel] * (tuya ? mezcla(0.5, 0.95, sola) : 1);
      let relleno = color(tinte(t.raiz, t.punta, 0.35));
      if (h.nivel < 2) {
        const [a, b] = [pts[0], pts[pts.length - 1]], l = c.createLinearGradient(a[0], a[1], b[0], b[1] + 0.01);
        l.addColorStop(0, color(t.raiz)); l.addColorStop(1, color(t.punta));
        relleno = l;
      }
      cinta(c, pts, medio, relleno);
      if (h.nivel === 1 && g > 0.98 && !tuya) {
        const [x, y] = pts[pts.length - 1];
        c.beginPath(); c.arc(x, y, 2.5, 0, 7); c.fillStyle = color(t.punta); c.fill();
      }
    }
    c.globalAlpha = 1;
  };

  // ---------------------------------------------------------------- Planta: el brote del icono, ya crecido

  const hoja = (c, [x0, y0], [x1, y1], curva, gordo, derecha) => {
    const dx = x1 - x0, dy = y1 - y0, l = Math.hypot(dx, dy), px = -dy / l, py = dx / l, medio = [], a = [], b = [];
    for (let i = 0; i <= 44; i++) {
      const u = i / 44, s = Math.sin(Math.PI * u), x = x0 + dx * u + px * curva * l * s, y = y0 + dy * u + py * curva * l * s;
      const h = gordo * l * Math.sin(Math.PI * u ** 0.72) ** 0.92 || 0;
      medio.push([x, y]); a.push([x - px * h, y - py * h]); b.push([x + px * h, y + py * h]);
    }
    const mitad = (borde, de, hasta) => {
      const g = c.createLinearGradient(x0, y0, x1, y1);
      g.addColorStop(0, de); g.addColorStop(1, hasta);
      c.beginPath();
      [...borde, ...medio.slice().reverse()].forEach(([x, y], i) => (i ? c.lineTo(x, y) : c.moveTo(x, y)));
      c.closePath(); c.fillStyle = g; c.fill();
    };
    mitad(derecha ? b : a, '#2f6a1b', '#4f9029');
    mitad(derecha ? a : b, '#5e9e2c', '#93cc4b');
    c.beginPath();
    medio.slice(2, 37).forEach(([x, y], i) => (i ? c.lineTo(x, y) : c.moveTo(x, y)));
    c.strokeStyle = 'rgba(234,245,198,.5)'; c.lineWidth = Math.max(1.2, l * 0.014); c.lineCap = 'round'; c.stroke();
  };

  const HOJAS = [
    // altura en el tallo, hacia dónde y cuánto, curva, anchura
    [0.30, 0.44, -0.16, 0.10, 0.23], [0.36, -0.47, -0.13, -0.10, 0.23],
    [0.62, 0.58, -0.30, 0.10, 0.24], [0.67, -0.60, -0.24, -0.10, 0.24],
    [0.99, 0.55, -0.50, 0.10, 0.265], [1.00, -0.55, -0.42, -0.10, 0.27],
  ];

  const pintaPlanta = (c, alto, crece, t) => {
    const h = alto * (0.3 + 0.7 * frena(crece)) * 0.66, tallo = u => [Math.sin(u * 2.6) * h * 0.045, -h * u];
    const pts = Array.from({ length: 25 }, (_, i) => tallo(i / 24));
    cinta(c, [[0, 8], ...pts], i => mezcla(alto * 0.024, alto * 0.013, i / 25), color(t.tallo));
    for (const [u, x, y, curva, gordo] of HOJAS) {
      const g = frena((crece - 0.5 * u) / 0.5), de = tallo(u);
      if (g > 0.04) hoja(c, de, [de[0] + x * h * 1.1 * g, de[1] + y * h * 1.1 * g], curva, gordo, x > 0);
    }
  };

  const PROGRAMA = uno('#i-programa path');
  const pintaSemilla = (c, t) => {
    const l = 60, x = -l / 2, y = HONDO - l;
    c.beginPath(); c.roundRect(x, y, l, l, 15); c.fillStyle = color(t.semilla); c.fill();
    c.save(); c.translate(x + 10, y + 10); c.scale(40 / 256, 40 / 256); c.fillStyle = '#fff'; c.fill(new Path2D(PROGRAMA.getAttribute('d'))); c.restore();
  };

  // Un puñado de tierra que salta al arrancarla.
  const migas = (c, seg, t) => {
    if (seg < 0 || seg > 1.3) return;
    const r = azar(0xC2B);
    for (let i = 0; i < 46; i++) {
      const vx = r.de(-130, 130), vy = r.de(-290, -60), sale = r.de(0, 0.35), rad = r.de(1.8, 5), x = r.de(-26, 26), capa = t.capas[Math.floor(r.u() * 3)], u = seg - sale;
      const y = vy * u + 640 * u * u;
      if (u <= 0 || y > 16) continue;
      c.beginPath(); c.arc(x + vx * u, y, rad, 0, 7); c.fillStyle = color(capa); c.fill();
    }
  };

  // ---------------------------------------------------------------- Tierra

  const onda = (k, x) => {
    const s = 5 + k * 13.7;
    return (k ? 4.2 : 1.8) * (Math.sin(x * 0.013 + s) + 0.55 * Math.sin(x * 0.031 + s * 1.7) + 0.25 * Math.sin(x * 0.083 + s * 0.6));
  };
  const AIRE = 34;
  let montes = [];
  const cima = x => AIRE + onda(0, x) - montes.reduce((s, m) => s + 8 * Math.exp(-(((x - m) / 34) ** 2)), 0);

  const prepara = (l, w, h) => {
    const k = Math.min(devicePixelRatio || 1, 2);
    l.width = Math.round(w * k); l.height = Math.round(h * k);
    l.style.width = `${w}px`; l.style.height = `${h}px`;
    const c = l.getContext('2d');
    c.setTransform(k, 0, 0, k, 0, 0);
    return c;
  };

  const pintaSuelo = (w, h) => {
    const c = prepara(suelo, w, h), t = tierra(), r = azar(41), fondo = h - AIRE;
    const tono = u => { const x = entre(u, 0, 1) * 3, i = Math.min(Math.floor(x), 2); return tinte(t.capas[i], t.capas[i + 1], x - i); };
    const borde = k => (k === 0 ? cima : x => AIRE + fondo * [0, 0.34, 0.7][k] + onda(k, x));
    for (let k = 0; k < 3; k++) {
      const y = borde(k), g = c.createLinearGradient(0, AIRE + fondo * [0, 0.34, 0.7][k], 0, AIRE + fondo * [0.34, 0.7, 1][k]);
      // Cada capa arranca un poco más clara que donde acabó la anterior: se ve el corte.
      g.addColorStop(0, color(tinte(tono([0, 0.34, 0.7][k]), t.piedra, k ? 0.1 : 0)));
      g.addColorStop(1, color(tono([0.34, 0.7, 1][k])));
      c.beginPath(); c.moveTo(0, y(0));
      for (let x = 0; x <= w + 7; x += 7) c.lineTo(x, y(x));
      c.lineTo(w, h); c.lineTo(0, h); c.closePath(); c.fillStyle = g; c.fill();
      c.beginPath();
      for (let x = 0; x <= w + 7; x += 7) x ? c.lineTo(x, y(x)) : c.moveTo(x, y(x));
      c.strokeStyle = k ? color(t.linea, 0.75) : color(t.capas[2]); c.lineWidth = k ? 1.2 : 3; c.stroke();
    }
    const area = w * fondo;
    for (let i = 0; i < Math.min(area / 1500, 900); i++) {
      c.beginPath(); c.arc(r.de(0, w), AIRE + r.de(12, fondo), r.de(0.6, 1.7), 0, 7);
      c.fillStyle = color(r.u() < 0.5 ? t.mota : t.capas[3], 0.42); c.fill();
    }
    for (let i = 0; i < Math.min(area / 26000, 50); i++) {
      const y = r.de(40, fondo), rad = r.de(4, 11), base = tinte(tono(y / fondo), t.piedra, r.de(0.25, 0.5));
      c.beginPath(); c.ellipse(r.de(0, w), AIRE + y, rad, rad * r.de(0.55, 0.8), r.de(-0.5, 0.5), 0, 7); c.fillStyle = color(base); c.fill();
    }
    // Hierba baja, dejando libre el pie de la planta.
    for (let x = 3; x < w; x += r.de(6, 20)) {
      if (montes.some(m => Math.abs(m - x) < 24)) continue;
      for (let i = 0, n = 1 + Math.floor(r.u() * 3); i < n; i++) {
        const px = x + r.de(-3, 3), py = cima(x) + 1, l = r.de(6, 15), a = r.de(-0.5, 0.5), b = r.de(-0.4, 0.4);
        c.beginPath(); c.moveTo(px - 1.6, py);
        c.quadraticCurveTo(px + Math.sin(a) * l * 0.5, py - l * 0.6, px + Math.sin(a + b) * l, py - Math.cos(a) * l);
        c.quadraticCurveTo(px + Math.sin(a) * l * 0.5 + 2, py - l * 0.5, px + 1.6, py);
        c.fillStyle = color(t.hierba); c.fill();
      }
    }
  };

  // ---------------------------------------------------------------- La escena

  const restos = todos('.restos li'), boton = uno('#tirar'), agarre = uno('#agarre'), antes = uno('#antes'), despues = uno('#despues');
  let c, hebras = [], medidas = null, crece = 0, d = 0, tope = 0, hueco = 0, empezo = 0, miga = -1, gesto = null, cuadro = 0, fuera = false;

  const coloca = () => {
    const aire = uno('.aire').getBoundingClientRect(), t = uno('.tierra').getBoundingClientRect(), sitio = uno('.sitio').getBoundingClientRect(), todo = corte.getBoundingClientRect();
    const borde = Math.min(90, sitio.left - aire.left, aire.right - sitio.right), w = Math.round(sitio.width + 2 * borde), alto = Math.round(sitio.height), cielo = Math.round(aire.height), hondo = Math.round(t.height);
    if (medidas && medidas.w === w && medidas.alto === alto && medidas.cielo === cielo && medidas.hondo === hondo && medidas.total === todo.width) return;
    // Con el texto al lado, la planta se aparta un poco hacia fuera.
    const alLado = sitio.left - aire.left > w / 3;
    medidas = { w, alto, cielo, hondo, total: todo.width, izq: sitio.left - todo.left - borde, planta: entre(sitio.width * 0.57, 215, alLado ? 385 : 255), pie: borde + sitio.width * (alLado ? 0.6 : 0.5), tope: alLado ? borde : 8 };
    montes = [medidas.izq + medidas.pie];
    pintaSuelo(Math.round(todo.width), hondo + AIRE);
    c = prepara(lienzo, w, cielo + alto);
    // Cada letrero, justo del ancho de sus palabras: al partirse en dos líneas le sobra caja.
    for (const { firstElementChild: s } of restos) { const r = document.createRange(); s.style.width = ''; r.selectNodeContents(s); s.style.width = `${Math.ceil(r.getBoundingClientRect().width + 2 * parseFloat(getComputedStyle(s).paddingLeft)) + 1}px`; }
    lienzo.style.left = `${medidas.izq}px`;
    // Debajo de la raíz más larga cabe su letrero, sea cual sea la letra.
    hebras = raices(20260, sitio.width, alto - HONDO - Math.max(78, 4.3 * parseFloat(getComputedStyle(document.documentElement).fontSize)));
    tope = Math.max(...hebras.map(h => (h.mayor.grupo === TUYO ? 0 : h.antes + h.largo))) + cielo + 90;
    if (fuera) d = tope;
    separa();
    Object.assign(agarre.style, { left: `${montes[0] - medidas.planta * 0.42}px`, top: `${cielo - medidas.planta * 0.98}px`, width: `${medidas.planta * 0.84}px`, height: `${medidas.planta * 0.98 + HONDO}px` });
    dibuja();
  };

  // Dónde cuelga cada letrero: de la punta de su raíz, sin salirse de la página.
  const punta = (li, sube) => {
    const h = hebras.find(x => x.nivel === 0 && x.grupo === +li.dataset.raiz), [x, y] = h.sale(h.largo, sube), mitad = parseFloat(li.firstElementChild.style.width) / 2;
    return { h, mitad, x: entre(medidas.pie + x, medidas.tope + mitad, medidas.w - 8 - mitad), y: cima(montes[0]) - AIRE + 2 + HONDO + y + 7 };
  };

  // Si dos letreros se tocan, el de más abajo cede.
  const separa = () => {
    const cajas = [];
    for (const li of [...restos].sort((a, b) => punta(a, 0).y - punta(b, 0).y)) {
      const { x, y, mitad } = punta(li, 0), alto = li.firstElementChild.offsetHeight, choca = z => cajas.find(o => Math.abs(o.x - x) < o.mitad + mitad + 5 && z < o.y + o.alto + 5 && o.y < z + alto + 5);
      let z = y;
      for (let o; (o = choca(z));) z = o.y + o.alto + 5;
      cajas.push({ x, y: z, mitad, alto });
      li.cede = z - y;
    }
  };

  const dibuja = (temblor = 0) => {
    const { w, alto, cielo } = medidas, t = tierra(), pie = [medidas.pie, cielo + cima(montes[0]) - AIRE + 2];
    c.clearRect(0, 0, w, cielo + alto);
    c.save(); c.translate(...pie);
    if (hueco > 0) { c.beginPath(); c.ellipse(0, 7, 34 * hueco, 9 * hueco, 0, 0, 7); c.fillStyle = color(tinte(t.capas[3], 0, 0.35)); c.fill(); }
    c.save(); c.translate(0, HONDO); pintaRaices(c, hebras, crece, d, t, cielo + HONDO, suave(d / tope)); c.restore();
    c.save(); c.translate(0, -d); c.rotate(temblor); pintaPlanta(c, medidas.planta, crece, t); pintaSemilla(c, t); c.restore();
    if (miga >= 0) migas(c, miga, t);
    c.restore();
    for (const li of restos) {
      const sube = +li.dataset.raiz === TUYO ? 0 : d, { h, x, y } = punta(li, sube);
      li.style.transform = `translate(${(medidas.izq + x).toFixed(1)}px,${(y + li.cede).toFixed(1)}px) translateX(-50%)`;
      li.style.opacity = suave((crece - 0.62) / 0.2) * (1 - suave(sube / (h.largo * 0.75)));
    }
  };

  // Mueve algo durante `ms` y al acabar deja de gastar.
  const anima = (ms, paso, fin) => {
    cancelAnimationFrame(cuadro);
    empezo = performance.now();
    const sigue = ahora => {
      const seg = (ahora - empezo) / 1000;
      paso(seg);
      if (seg * 1000 < ms) cuadro = requestAnimationFrame(sigue); else fin?.();
    };
    cuadro = requestAnimationFrame(sigue);
  };

  const cuenta = si => {
    fuera = si; miga = -1;
    antes.inert = si; despues.inert = !si;
    corte.classList.toggle('arrancada', si);
  };

  const arranca = () => {
    if (fuera) return;
    crece = 1; cuenta(true);
    if (quieto.matches) { d = tope; dibuja(); return; }
    // Tiembla, sale por su hueco y se va hacia arriba con todas sus raíces.
    const de = d, espera = de > 4 ? 0 : 0.35;
    anima((espera + 1.75) * 1000, seg => {
      const u = entre((seg - espera) / 1.45, 0, 1);
      d = mezcla(de, tope, u ** 2.3); hueco = suave(u * 4); miga = seg - espera;
      dibuja(seg < espera + 0.12 ? Math.sin(seg * 46) * 0.05 : 0);
    }, () => { miga = -1; anima(900, seg => { hueco = 1 - suave(seg / 0.9); dibuja(); }, () => { hueco = 0; dibuja(); }); });
  };

  const devuelve = () => {
    if (!fuera) return;
    cuenta(false);
    if (quieto.matches) { d = 0; hueco = 0; dibuja(); return; }
    const de = d;
    anima(1500, seg => { const u = seg / 1.35; d = de * (1 - frena(u)) ** 1.4; hueco = suave(u * 5) * (1 - suave((u - 0.7) / 0.3)); dibuja(); }, () => { d = 0; hueco = 0; dibuja(); });
  };

  const brota = () => {
    if (quieto.matches || crece) { crece = 1; dibuja(); return; }
    anima(2000, seg => { crece = Math.min(1, seg / 1.9); dibuja(); }, () => { crece = 1; dibuja(); });
  };

  if (corte && lienzo.getContext) {
    corte.classList.add('viva');
    despues.hidden = false; despues.inert = true;
    const lista = () => {
      coloca();
      new ResizeObserver(coloca).observe(corte);
      oscuro.addEventListener('change', () => { medidas = null; coloca(); });
      // Crece en cuanto asoma: en un teléfono, al pie de la primera pantalla.
      const mira = new IntersectionObserver(([e]) => { if (e.isIntersecting) { mira.disconnect(); brota(); } }, { threshold: 0.2 });
      mira.observe(agarre);
    };
    (document.fonts?.ready ?? Promise.resolve()).then(lista);
    boton.addEventListener('click', () => { arranca(); uno('button', despues).focus({ preventScroll: true }); });
    uno('button', despues).addEventListener('click', () => { devuelve(); boton.focus({ preventScroll: true }); });
    agarre.addEventListener('click', () => { if (!gesto) arranca(); });
    // Con el ratón también se puede tirar de ella.
    agarre.addEventListener('pointerdown', e => {
      if (e.pointerType !== 'mouse' || fuera || quieto.matches) return;
      const y0 = e.clientY;
      agarre.setPointerCapture(e.pointerId);
      const tira = m => {
        const sube = Math.max(0, y0 - m.clientY);
        if (sube > 5) gesto = true;
        d = sube ** 0.86; crece = 1; hueco = suave(sube / 90); dibuja(Math.sin(sube * 0.35) * 0.018);
        if (sube > 120) { suelta(); arranca(); }
      };
      const suelta = () => {
        agarre.removeEventListener('pointermove', tira); agarre.removeEventListener('pointerup', suelta); agarre.removeEventListener('pointercancel', suelta);
        setTimeout(() => { gesto = null; }, 0);
        const de = d;
        if (!fuera && de > 0) anima(420, seg => { const u = seg / 0.42; d = de * Math.max(0, 1 - frena(u)) * Math.cos(u * 5); d = Math.max(0, d); hueco = suave(d / 60); dibuja(); }, () => { d = 0; hueco = 0; dibuja(); });
      };
      agarre.addEventListener('pointermove', tira); agarre.addEventListener('pointerup', suelta); agarre.addEventListener('pointercancel', suelta);
    });
  }

  // ---------------------------------------------------------------- Por dentro: una página del programa cada vez

  const pestañas = todos('[role=tab]');
  const elige = (p, enfoca) => {
    for (const q of pestañas) {
      const si = q === p;
      q.setAttribute('aria-selected', si); q.tabIndex = si ? 0 : -1;
      uno(`#${q.getAttribute('aria-controls')}`).hidden = !si;
    }
    if (enfoca) p.focus({ preventScroll: true });
    // En un teléfono las pestañas no caben todas: la elegida, siempre entera.
    const tira = p.parentElement; tira.scrollTo({ left: p.offsetLeft - (tira.clientWidth - p.offsetWidth) / 2, behavior: quieto.matches ? 'auto' : 'smooth' });
  };
  pestañas.forEach((p, i) => {
    p.addEventListener('click', () => elige(p));
    p.addEventListener('keydown', e => {
      const paso = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
      const otra = e.key === 'Home' ? 0 : e.key === 'End' ? pestañas.length - 1 : paso && (i + paso + pestañas.length) % pestañas.length;
      if (otra === undefined) return;
      e.preventDefault(); elige(pestañas[otra], true);
    });
  });
  if (pestañas.length) {
    uno('.dentro').classList.add('viva'); elige(pestañas[0]);
    // Quien se acerca a las pestañas va a querer ver las demás: que ya estén cargadas.
    const trae = () => { for (const i of todos('.foto img')) i.loading = 'eager'; };
    for (const cuando of ['pointerenter', 'focusin']) pestañas[0].parentElement.addEventListener(cuando, trae, { once: true });
  }
  // Al pulsar una captura se abre entera, en el mismo tema que se está viendo.
  const fotos = () => { for (const a of todos('.foto')) a.href = a.href.replace(/-(light|dark)\.webp$/, oscuro.matches ? '-dark.webp' : '-light.webp'); };
  fotos(); oscuro.addEventListener('change', fotos);

  // ---------------------------------------------------------------- Descargar

  const enWindows = /Windows NT/.test(navigator.userAgent), movil = /Android|iPhone|iPad|Mobile/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);
  if (movil && !enWindows) {
    document.documentElement.classList.add('movil');
    for (const b of todos('.mandar')) {
      b.hidden = false;
      b.addEventListener('click', async () => {
        const datos = { title: document.title, url: uno('link[rel=canonical]').href };
        try {
          if (navigator.share) return await navigator.share(datos);
          await navigator.clipboard.writeText(datos.url);
          uno('span', b).textContent = b.dataset.copiado;
        } catch { /* Cerró el menú de compartir: no hay nada que decir. */ }
      });
    }
  }
  for (const a of todos('a[data-baja]')) {
    a.addEventListener('click', () => {
      if (!enWindows) return;
      setTimeout(() => {
        document.documentElement.classList.add('bajando');
        uno('#instalar').scrollIntoView({ behavior: quieto.matches ? 'auto' : 'smooth' });
      }, 700);
    });
  }
})();
