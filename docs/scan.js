// Mapa skanu z ekranu programu: jeden przebieg po wczytaniu strony.
(async () => {
  const cv = document.querySelector("canvas"), ctx = cv.getContext("2d");
  const out = id => document.getElementById(id);
  const fmt = n => String(n).replace(/\B(?=(\d{3})+$)/g, " ");
  const CW = 9, CH = 16, SECTORS = 8388608;
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  await document.fonts.load('16px "ScanDisk VGA"', "B").catch(() => {});
  let cols, rows, done = 0;

  // stały „los” na komórkę: dysk wygląda tak samo przy każdym wejściu
  const rnd = i => { const x = Math.sin(i * 127.1 + 3) * 43758.5453; return x - Math.floor(x); };
  const slow = i => rnd(i) < 0.012;
  const isBad = i => { const p = i / (cols * rows); return p > 0.55 && p < 0.72 && rnd(i + 9000) < 0.02; };
  const used = i => { const p = i / (cols * rows); return p < 0.42 || (p > 0.5 && p < 0.78) || p > 0.93; };

  function cell(i, tested) {
    const x = i % cols * CW, y = Math.floor(i / cols) * CH, bad = tested && isBad(i);
    ctx.fillStyle = bad ? "#aa0000" : tested ? (slow(i) ? "#ff55ff" : used(i) ? "#ffff55" : "#6b6b1e") : used(i) ? "#55ffff" : "#1f4a4a";
    ctx.fillRect(x, y, CW - 1, CH - 1);
    ctx.fillStyle = bad ? "#fff" : "#000";
    if (bad) ctx.fillText("B", x, y + 12);
    else if (used(i)) ctx.fillRect(x + 3, y + 6, 3, 4);
  }
  function stats() {
    const n = cols * rows, p = done / n;
    let bad = 0;
    for (let i = 0; i < done; i++) bad += isBad(i);
    out("tested").textContent = fmt(Math.round(SECTORS * p));
    out("bad").textContent = fmt(bad * 3);
    out("percent").textContent = Math.floor(p * 100) + "%";
    out("fill").style.transform = `scaleX(${p})`;
  }
  function layout() {
    const p = cols ? done / (cols * rows) : 0, dpr = devicePixelRatio || 1;
    cols = Math.floor(cv.clientWidth / CW); rows = Math.floor(cv.clientHeight / CH);
    cv.width = cv.clientWidth * dpr; cv.height = cv.clientHeight * dpr;
    ctx.scale(dpr, dpr);
    ctx.font = '16px "ScanDisk VGA"';
    done = Math.round(p * cols * rows);
    for (let i = 0; i < cols * rows; i++) cell(i, i < done);
    stats();
  }
  layout();
  let width = cv.clientWidth;
  addEventListener("resize", () => { if (cv.clientWidth !== width) { width = cv.clientWidth; layout(); } });

  if (still) { done = cols * rows; layout(); return; }
  let last;
  requestAnimationFrame(function step(t) {
    const n = cols * rows, dt = Math.min(t - (last ?? t), 100);
    last = t;
    const to = Math.min(n, done + Math.max(1, Math.round(n * dt / 7000)));
    while (done < to) cell(done++, true);
    stats();
    if (done < n) requestAnimationFrame(step);
  });
})();
