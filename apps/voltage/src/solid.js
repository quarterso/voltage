// Draws the triangles of `bodies` with a depth for every pixel, so that what is in front hides what is behind.
function scene(bodies, view, w, h) {
  const image = new Uint8ClampedArray(w * h * 4).fill(255), deep = new Float64Array(w * h).fill(-Infinity), who = new Int32Array(w * h).fill(-1);
  const ca = Math.cos(view.turn), sa = Math.sin(view.turn), cb = Math.cos(view.tilt), sb = Math.sin(view.tilt);
  // x to the right, y up on the screen, z towards the eye.
  const see = (x, y, z) => {
    x -= view.mid[0]; y -= view.mid[1]; z -= view.mid[2];
    const a = ca * x - sa * y, b = sa * x + ca * y;
    return [w / 2 + view.scale * a, h / 2 - view.scale * (sb * b + cb * z), sb * z - cb * b];
  };
  const draw = (body, k) => {
    const t = body.body;
    for (let i = 0; i < t.length; i += 9) {
      const a = see(t[i], t[i + 1], t[i + 2]), b = see(t[i + 3], t[i + 4], t[i + 5]), c = see(t[i + 6], t[i + 7], t[i + 8]);
      const area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
      if (Math.abs(area) < 1e-9) continue;
      const u = [b[0] - a[0], b[1] - a[1], (b[2] - a[2]) * view.scale], v = [c[0] - a[0], c[1] - a[1], (c[2] - a[2]) * view.scale];
      const n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
      const light = 0.45 + 0.55 * Math.abs(0.3 * n[0] + 0.4 * n[1] + 0.866 * n[2]) / Math.hypot(n[0], n[1], n[2]);
      const x0 = Math.max(0, Math.floor(Math.min(a[0], b[0], c[0]))), x1 = Math.min(w - 1, Math.ceil(Math.max(a[0], b[0], c[0])));
      const y0 = Math.max(0, Math.floor(Math.min(a[1], b[1], c[1]))), y1 = Math.min(h - 1, Math.ceil(Math.max(a[1], b[1], c[1])));
      for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) {
        const p = x + 0.5, q = y + 0.5;
        const s = ((p - a[0]) * (c[1] - a[1]) - (q - a[1]) * (c[0] - a[0])) / area, r = ((b[0] - a[0]) * (q - a[1]) - (b[1] - a[1]) * (p - a[0])) / area;
        if (s < 0 || r < 0 || s + r > 1) continue;
        const z = a[2] + s * (b[2] - a[2]) + r * (c[2] - a[2]), at = y * w + x;
        if (z <= deep[at]) continue;
        const part = body.clear ? 0.18 : 1;
        for (let j = 0; j < 3; j++) image[4 * at + j] = (1 - part) * image[4 * at + j] + part * light * body.colour[j];
        if (!body.clear) { deep[at] = z; who[at] = k; }
      }
    }
  };
  bodies.forEach((b, k) => { if (!b.clear) draw(b, k); });
  bodies.forEach((b, k) => { if (b.clear && view.shell) draw(b, k); });
  return { image, who };
}

function start(bodies) {
  const low = [Infinity, Infinity, Infinity], high = [-Infinity, -Infinity, -Infinity];
  for (const b of bodies) for (let i = 0; i < b.body.length; i++) {
    low[i % 3] = Math.min(low[i % 3], b.body[i]);
    high[i % 3] = Math.max(high[i % 3], b.body[i]);
  }
  return { mid: low.map((l, i) => (l + high[i]) / 2), size: Math.hypot(high[0] - low[0], high[1] - low[1], high[2] - low[2]), turn: -0.5, tilt: 0.7, scale: 1, shell: true };
}

if (typeof document !== "undefined") {
  const canvas = document.getElementById("view"), name = document.getElementById("name"), shell = document.getElementById("case");
  const view = start(bodies);
  let near = 1, last = null, held = null;
  const paint = () => {
    canvas.width = canvas.clientWidth; canvas.height = canvas.clientHeight;
    view.scale = near * 0.9 * Math.min(canvas.width, canvas.height) / view.size;
    last = scene(bodies, view, canvas.width, canvas.height);
    canvas.getContext("2d").putImageData(new ImageData(last.image, canvas.width, canvas.height), 0, 0);
  };
  canvas.addEventListener("pointerdown", e => { held = [e.clientX, e.clientY]; canvas.setPointerCapture(e.pointerId); });
  canvas.addEventListener("pointerup", () => { held = null; });
  canvas.addEventListener("pointermove", e => {
    if (held) {
      view.turn += (e.clientX - held[0]) * 0.01;
      view.tilt = Math.max(-1.57, Math.min(1.57, view.tilt + (e.clientY - held[1]) * 0.01));
      held = [e.clientX, e.clientY];
      requestAnimationFrame(paint);
    } else {
      const box = canvas.getBoundingClientRect(), k = last.who[Math.floor(e.clientY - box.top) * canvas.width + Math.floor(e.clientX - box.left)];
      name.textContent = k >= 0 ? bodies[k].name : "";
    }
  });
  canvas.addEventListener("wheel", e => { e.preventDefault(); near = Math.max(0.2, Math.min(40, near * Math.exp(-e.deltaY * 0.001))); requestAnimationFrame(paint); }, { passive: false });
  shell.addEventListener("change", () => { view.shell = shell.checked; paint(); });
  addEventListener("resize", paint);
  paint();
}
