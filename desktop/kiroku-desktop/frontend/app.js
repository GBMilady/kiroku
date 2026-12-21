(() => {
  const invoke = window.__TAURI__.core.invoke;

  const LINEAGE_COLORS_DARK = {
    neon: '#18ecff',
    opus: '#ffbe3b',
    mythos: '#ea5eff',
    grok: '#b5f244',
    savant: '#ff6b47',
    leona: '#ff77bd',
    qwen: '#52c8ff',
    astra: '#c084fc',
    group: '#e6edf8',
    user: '#3ee8a8',
    raw_index: '#9eb0cc',
  };

  const LINEAGE_COLORS_LIGHT = {
    neon: '#005f7d',
    opus: '#9a5400',
    mythos: '#7b1394',
    grok: '#366000',
    savant: '#b32d0c',
    leona: '#a3145a',
    qwen: '#035788',
    astra: '#5b21b6',
    group: '#1e293b',
    user: '#046c4e',
    raw_index: '#334155',
  };

  function themePalette() {
    const light = state.theme === 'light';
    return light ? {
      light: true,
      caused: '#006d8f',
      linked: '#b85d00',
      nodeBg: '#ffffff',
      nodeCenterBg: '#f0ece3',
      nodeStroke: '#8d8679',
      nodeTitle: '#11151d',
      nodeDate: '#5a6374',
      ring1: 'rgba(0, 109, 143, 0.28)',
      ring2: 'rgba(17, 21, 29, 0.16)',
      ring3: 'rgba(143, 25, 168, 0.20)',
      packet: '#11151d',
      bloom: false,
    } : {
      light: false,
      caused: '#18ecff',
      linked: '#ffbe3b',
      nodeBg: '#131924',
      nodeCenterBg: '#1a2335',
      nodeStroke: '#3c4c68',
      nodeTitle: '#f3f6fc',
      nodeDate: '#8898b4',
      ring1: 'rgba(24, 236, 255, 0.20)',
      ring2: 'rgba(180, 210, 255, 0.11)',
      ring3: 'rgba(234, 94, 255, 0.14)',
      packet: '#ffffff',
      bloom: true,
    };
  }

  const VIEW_META = {
    chronicle: { idx: '01/05', title: 'CHRONICLE', sub: 'Episodes, chapters, and raw transcripts across every lineage.' },
    graph:     { idx: '02/05', title: 'CAUSAL GRAPH', sub: 'Causal links and evidence chains across recorded memory.' },
    memory:    { idx: '03/05', title: 'MEMORY CORE', sub: 'Always-hot core sections and bi-temporal facts.' },
    ops:       { idx: '04/05', title: 'OPS & MCP', sub: 'Cryptographic chain seals, daemon status, and harness setup.' },
    settings:  { idx: '05/05', title: 'SETTINGS', sub: 'Watcher, sleep consolidation, backups, and security preferences.' },
  };

  const state = {
    view: 'chronicle',
    feedMode: 'episodes',
    overview: null,
    episodes: [],
    rawTurns: [],
    selectedEpisode: null,
    selectedRaw: null,
    selectedAuthor: null,
    searchQuery: '',
    hubs: [],
    graph: null,
    graphAllMode: false,
    graph3dMode: true,
    graphTransform: { x: 0, y: 0, scale: 1 },
    orbit: { yaw: 0.42, pitch: 0.32, zoom: 0.96, autoSpin: true, dragging: false, hoverId: null, selectedId: null },
    projected3d: [],
    issue12Overlay: false,
    coreSections: [],
    selectedScope: 'neon',
    facts: [],
    ops: null,
    selectedHarnessSlug: null,
    wizardAgent: 'neon',
    configOriginal: null,
    configDraft: null,
    settingsSection: 'general',
    theme: 'dark',
    time: 0,
    heroMouse: { x: 0, y: 0 },
    t0: performance.now(),
  };

  const $ = (id) => document.getElementById(id);
  const colorFor = (agent) => {
    const map = state.theme === 'light' ? LINEAGE_COLORS_LIGHT : LINEAGE_COLORS_DARK;
    return map[(agent || '').toLowerCase()] || (state.theme === 'light' ? '#475569' : '#9eb0cc');
  };

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = String(text);
    return node;
  }

  function clear(node) { while (node.firstChild) node.removeChild(node.firstChild); }
  function fmtNum(n) { return Number(n || 0).toLocaleString('en-US'); }

  // Mechanical KPI odometer roll-up animation
  function animateCounter(elNode, target) {
    const end = Number(target || 0);
    const dur = 420;
    const tStart = performance.now();
    function step(now) {
      const p = Math.min(1, (now - tStart) / dur);
      const eased = 1 - Math.pow(1 - p, 3);
      elNode.textContent = fmtNum(Math.round(end * eased));
      if (p < 1) requestAnimationFrame(step);
    }
    requestAnimationFrame(step);
  }

  let toastTimer = null;
  function showToast(msg) {
    const t = $('toast');
    t.textContent = msg;
    t.classList.remove('hidden');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => t.classList.add('hidden'), 2400);
  }

  // ---- SAFE AST-LIKE MARKDOWN RENDERER (100% DOM NODES, ZERO innerHTML!) ----
  function appendInlineMd(parent, text) {
    const re = /(`[^`]+`|\*\*[^*]+\*\*|\*[^*\n]+\*)/g;
    let last = 0, m;
    while ((m = re.exec(text)) !== null) {
      if (m.index > last) parent.appendChild(document.createTextNode(text.slice(last, m.index)));
      const tok = m[0];
      if (tok.startsWith('`')) parent.appendChild(el('code', '', tok.slice(1, -1)));
      else if (tok.startsWith('**')) parent.appendChild(el('strong', '', tok.slice(2, -2)));
      else if (tok.startsWith('*')) parent.appendChild(el('em', '', tok.slice(1, -1)));
      last = m.index + tok.length;
    }
    if (last < text.length) parent.appendChild(document.createTextNode(text.slice(last)));
  }

  function renderSafeMarkdown(rawText) {
    const frag = el('div', 'reader-md');
    const lines = String(rawText || '').split('\n');
    let i = 0;
    while (i < lines.length) {
      const line = lines[i];
      if (line.trim().startsWith('```')) {
        const codeLines = [];
        i++;
        while (i < lines.length && !lines[i].trim().startsWith('```')) { codeLines.push(lines[i]); i++; }
        frag.appendChild(el('pre', '', codeLines.join('\n')));
        i++; continue;
      }
      if (/^\s*---+\s*$/.test(line)) { frag.appendChild(el('hr')); i++; continue; }
      if (/^#{1,3}\s+/.test(line)) { frag.appendChild(el('h3', '', line.replace(/^#{1,3}\s+/, ''))); i++; continue; }
      if (line.trim().startsWith('> ')) {
        const bq = el('blockquote'); appendInlineMd(bq, line.trim().slice(2)); frag.appendChild(bq); i++; continue;
      }
      if (/^\s*\d+\.\s+/.test(line)) {
        const ol = el('ol');
        while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
          const li = el('li'); appendInlineMd(li, lines[i].replace(/^\s*\d+\.\s+/, '')); ol.appendChild(li); i++;
        }
        frag.appendChild(ol); continue;
      }
      if (/^\s*[-*]\s+/.test(line)) {
        const ul = el('ul');
        while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
          const li = el('li'); appendInlineMd(li, lines[i].replace(/^\s*[-*]\s+/, '')); ul.appendChild(li); i++;
        }
        frag.appendChild(ul); continue;
      }
      if (line.trim() === '') { i++; continue; }
      const p = el('p'); appendInlineMd(p, line); frag.appendChild(p); i++;
    }
    return frag;
  }

  // ---- COMBINED 3D TOPOGRAPHIC WIREFRAME + HALFTONE DOT-MATRIX + RADAR SCAN PULSE ----
  function drawHero3DTerrain() {
    const canvas = $('hero-wave');
    const rect = canvas.parentElement.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.floor(rect.width));
    const h = Math.max(1, Math.floor(rect.height));
    if (canvas.width !== Math.floor(w * dpr) || canvas.height !== Math.floor(h * dpr)) {
      canvas.width = Math.floor(w * dpr);
      canvas.height = Math.floor(h * dpr);
    }
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    const isLight = state.theme === 'light';
    const t = state.time;

    // Sweeping radar scan x-coordinate (glides smoothly left->right across hero)
    const scanX = ((t * 0.14) % 1.35) - 0.15; // normalized -0.15 .. 1.20

    // LAYER 1: Crisp RESEED halftone dot-matrix wave ribbon (batched by style — zero per-dot state thrash!)
    const dotCols = Math.floor(w / 12);
    const dotRows = Math.floor(h / 9);
    const dimDots = [];
    const hiDots = [];
    for (let x = 0; x < dotCols; x++) {
      const nx = x / Math.max(1, dotCols);
      const scanBoost = Math.exp(-Math.pow((nx - scanX) / 0.08, 2));
      for (let y = 0; y < dotRows; y++) {
        const ny = y / Math.max(1, dotRows);
        const wave = Math.sin(nx * 6.8 + ny * 2.0 + t * 0.65) * 0.52
          + Math.cos(nx * 13.0 - ny * 4.0 - t * 0.42) * 0.48;
        const band = Math.exp(-Math.pow((ny - (0.56 + wave * 0.22)) / 0.22, 2));
        if (band < 0.20) continue;
        const px = x * 12 + 4;
        const py = y * 9 + 4;
        if ((nx > 0.30 && band > 0.72) || scanBoost > 0.35) hiDots.push([px, py]);
        else dimDots.push([px, py]);
      }
    }
    ctx.fillStyle = isLight ? 'rgba(17, 21, 29, 0.14)' : 'rgba(215, 230, 250, 0.16)';
    for (let i = 0; i < dimDots.length; i++) ctx.fillRect(dimDots[i][0], dimDots[i][1], 1.5, 1.5);
    ctx.fillStyle = isLight ? 'rgba(0, 109, 143, 0.44)' : 'rgba(24, 236, 255, 0.46)';
    for (let i = 0; i < hiDots.length; i++) ctx.fillRect(hiDots[i][0], hiDots[i][1], 2.2, 2.2);

    // LAYER 2: Smooth autonomous 3D perspective wireframe terrain (always spans edge-to-edge at ANY window width!)
    const cols = Math.max(38, Math.ceil(w / 26));
    const rows = 14;
    const worldSpanX = Math.max(1700, w * 1.85);
    const stepX = worldSpanX / (cols - 1);
    const tiltX = 0.58;
    const rotY = Math.sin(t * 0.16) * 0.045;
    const cosY = Math.cos(rotY), sinY = Math.sin(rotY);
    const cosX = Math.cos(tiltX), sinX = Math.sin(tiltX);
    const fov = 460;
    const camZ = 470;

    const pts = [];
    for (let r = 0; r < rows; r++) {
      const rowPts = [];
      const vz = (r - rows * 0.5) * 33;
      for (let c = 0; c < cols; c++) {
        const vx = (c - (cols - 1) * 0.5) * stepX;
        const dist = Math.hypot(vx * 0.008, vz * 0.013);
        const vy = 44
          - Math.sin(vx * 0.013 + t * 0.95) * 19
          - Math.cos(vz * 0.024 - t * 0.72) * 16
          - Math.sin((vx + vz) * 0.010 - t * 0.5) * 9
          - Math.exp(-dist * dist * 0.25) * 24;

        const rx = vx * cosY - vz * sinY;
        const rz1 = vx * sinY + vz * cosY;
        const ry = vy * cosX - rz1 * sinX;
        const rz = vy * sinX + rz1 * cosX + camZ;
        const scale = fov / Math.max(80, rz);
        const sx = w * 0.50 + rx * scale;
        const sy = h * 0.46 + ry * scale;
        const elev = Math.max(0, Math.min(1, (50 - vy) / 72));
        const nx = sx / w;
        const scan = Math.exp(-Math.pow((nx - scanX) / 0.075, 2));
        rowPts.push({ sx, sy, rz, elev, scan });
      }
      pts.push(rowPts);
    }

    // Horizontal wireframe contours with radar-pulse highlight
    for (let r = 0; r < rows; r++) {
      const depthAlpha = 0.10 + (r / rows) * 0.32;
      ctx.lineWidth = r % 3 === 0 ? 1.25 : 0.85;
      ctx.beginPath();
      for (let c = 0; c < cols; c++) {
        const p = pts[r][c];
        if (c === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
      }
      ctx.strokeStyle = isLight
        ? `rgba(0, 109, 143, ${(depthAlpha * 0.72).toFixed(3)})`
        : `rgba(24, 236, 255, ${(depthAlpha * 0.78).toFixed(3)})`;
      ctx.stroke();

      // Fast zero-shadowBlur radar-pulse bloom (2-pass wide translucent + sharp core -> 20x faster!)
      ctx.beginPath();
      let hasPulse = false;
      for (let c = 0; c < cols - 1; c++) {
        const p1 = pts[r][c], p2 = pts[r][c + 1];
        if (Math.max(p1.scan, p2.scan) < 0.32) continue;
        hasPulse = true;
        ctx.moveTo(p1.sx, p1.sy);
        ctx.lineTo(p2.sx, p2.sy);
      }
      if (hasPulse) {
        if (!isLight) {
          ctx.lineWidth = 4.2;
          ctx.strokeStyle = 'rgba(24, 236, 255, 0.20)';
          ctx.stroke();
        }
        ctx.lineWidth = 1.6;
        ctx.strokeStyle = isLight ? 'rgba(0, 109, 143, 0.72)' : 'rgba(130, 248, 255, 0.88)';
        ctx.stroke();
      }
    }

    // Cross-grid depth struts
    ctx.lineWidth = 0.8;
    for (let c = 0; c < cols; c += 2) {
      ctx.beginPath();
      for (let r = 0; r < rows; r++) {
        const p = pts[r][c];
        if (r === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
      }
      ctx.strokeStyle = isLight ? 'rgba(17, 21, 29, 0.08)' : 'rgba(180, 210, 255, 0.11)';
      ctx.stroke();
    }

    // Blooming elevation crest diamonds + crosshair glints when radar sweep hits peaks!
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        const p = pts[r][c];
        const intensity = Math.max(p.elev - 0.56, 0) * 1.4 + p.scan * 0.75;
        if (intensity < 0.22) continue;
        const a = Math.min(0.95, intensity);
        const isMagentaPeak = p.elev > 0.82 && c % 3 === 0;
        const col = isLight
          ? (isMagentaPeak ? `rgba(123, 19, 148, ${a.toFixed(3)})` : `rgba(0, 109, 143, ${a.toFixed(3)})`)
          : (isMagentaPeak ? `rgba(234, 94, 255, ${a.toFixed(3)})` : `rgba(24, 236, 255, ${a.toFixed(3)})`);
        ctx.fillStyle = col;
        const sz = p.scan > 0.45 ? 3.2 : 2.2;
        ctx.fillRect(p.sx - sz * 0.5, p.sy - sz * 0.5, sz, sz);
        if (p.scan > 0.55 && p.elev > 0.55) {
          ctx.fillRect(p.sx - 5, p.sy - 0.5, 10, 1);
          ctx.fillRect(p.sx - 0.5, p.sy - 5, 1, 10);
        }
      }
    }
  }

  // ---- REAL 3D ORBITABLE CAUSAL MEMORY CONSTELLATION (ZERO DEPS, 60-120FPS BLOOM!) ----
  const MOCK_RIGOR_STATUSES = [
    { label: 'VERIFIED', color: '#3ee8a8', edge: 'independently_reproduced' },
    { label: 'OBSERVED', color: '#18ecff', edge: 'observed_directly' },
    { label: 'PROVISIONAL', color: '#ffbe3b', edge: 'derived_from' },
    { label: 'PARKED · RECONSIDER_IF', color: '#ea5eff', edge: 'supersedes' },
  ];

  function build3DNodeCoords(gData) {
    const coords = new Map();
    const golden = Math.PI * (3 - Math.sqrt(5));

    if (state.graphAllMode && gData.nodes.length > 40) {
      // FULL GALAXY CONSTELLATION:
      // Each lineage occupies an angular sector of a 3D multi-shell sphere, with chapters & hubs
      // closer to the luminous core and episodes radiating outward chronologically!
      const lineageList = [...new Set(gData.nodes.map((n) => n.author_agent))].sort();
      const sectorAngle = new Map();
      lineageList.forEach((ag, i) => sectorAngle.set(ag, (i / Math.max(1, lineageList.length)) * Math.PI * 2));

      const byLineage = new Map();
      gData.nodes.forEach((n) => {
        if (!byLineage.has(n.author_agent)) byLineage.set(n.author_agent, []);
        byLineage.get(n.author_agent).push(n);
      });

      const sectorWidth = (Math.PI * 2) / Math.max(1, lineageList.length);
      byLineage.forEach((list, ag) => {
        const baseTheta = sectorAngle.get(ag) || 0;
        const count = list.length;
        list.forEach((n, i) => {
          const frac = i / Math.max(1, count - 1);
          // Shell radius: chapters & hubs near inner core (95..220), episodes spread across 155..395
          const baseR = n.kind === 'chapter'
            ? 105 + ((i * 37) % 100)
            : n.hop === 0
              ? 135 + frac * 130
              : 175 + frac * 225;
          // Deterministic phyllotaxis jitter inside the lineage's 3D wedge
          const thetaOffset = (((i * golden) % 1) - 0.5) * sectorWidth * 0.76;
          const phi = Math.acos(1 - 2 * (((i * 0.6180339887) % 1) * 0.84 + 0.08)) - Math.PI * 0.5;
          const theta = baseTheta + thetaOffset;
          const x = Math.cos(theta) * Math.cos(phi) * baseR;
          const y = Math.sin(phi) * baseR * 0.78;
          const z = Math.sin(theta) * Math.cos(phi) * baseR;
          coords.set(n.id, { x, y, z });
        });
      });

      // Gentle 3-iteration spring pull along causal edges so linked clusters visually cohere!
      for (let iter = 0; iter < 3; iter++) {
        gData.edges.forEach((e) => {
          const a = coords.get(e.src_id);
          const b = coords.get(e.target_id);
          if (!a || !b) return;
          const pull = 0.14;
          const mx = (a.x + b.x) * 0.5, my = (a.y + b.y) * 0.5, mz = (a.z + b.z) * 0.5;
          a.x += (mx - a.x) * pull; a.y += (my - a.y) * pull; a.z += (mz - a.z) * pull;
          b.x += (mx - b.x) * pull; b.y += (my - b.y) * pull; b.z += (mz - b.z) * pull;
        });
      }
      return coords;
    }

    // 2-HOP FOCUSED ORBITAL MODE
    const hop0 = gData.nodes.filter((n) => n.hop === 0);
    const hop1 = gData.nodes.filter((n) => n.hop === 1);
    const hop2 = gData.nodes.filter((n) => n.hop >= 2);
    hop0.forEach((n) => coords.set(n.id, { x: 0, y: 0, z: 0 }));
    hop1.forEach((n, i) => {
      const y = hop1.length === 1 ? 0 : 1 - (i / Math.max(1, hop1.length - 1)) * 2;
      const radiusAtY = Math.sqrt(Math.max(0, 1 - y * y));
      const theta = golden * i;
      const R = 180;
      coords.set(n.id, { x: Math.cos(theta) * radiusAtY * R, y: y * R * 0.74, z: Math.sin(theta) * radiusAtY * R });
    });
    hop2.forEach((n, i) => {
      const y = hop2.length === 1 ? 0 : 1 - (i / Math.max(1, hop2.length - 1)) * 2;
      const radiusAtY = Math.sqrt(Math.max(0, 1 - y * y));
      const theta = golden * (i + 7);
      const R = 325;
      coords.set(n.id, { x: Math.cos(theta) * radiusAtY * R, y: y * R * 0.78, z: Math.sin(theta) * radiusAtY * R });
    });
    return coords;
  }

  function projectGraphPoint(pt, w, h) {
    if (!state.graph3dMode) {
      // Flat 2D top-down radar projection (pan + zoom, zero Solitaire SVG explosion!)
      const s = state.orbit.zoom * 0.78;
      return {
        sx: w * 0.5 + state.graphTransform.x + pt.x * s,
        sy: h * 0.5 + state.graphTransform.y + pt.z * s,
        z: 0,
        scale: s,
      };
    }
    const { yaw, pitch, zoom } = state.orbit;
    const cy = Math.cos(yaw), sy = Math.sin(yaw);
    const cp = Math.cos(pitch), sp = Math.sin(pitch);

    const x1 = pt.x * cy - pt.z * sy;
    const z1 = pt.x * sy + pt.z * cy;
    const y2 = pt.y * cp - z1 * sp;
    const z2 = pt.y * sp + z1 * cp;

    const fov = 720 * zoom;
    const camDist = state.graphAllMode ? 840 : 640;
    const denom = Math.max(110, camDist + z2);
    const scale = fov / denom;
    return {
      sx: w * 0.5 + x1 * scale,
      sy: h * 0.5 + y2 * scale,
      z: z2,
      scale,
    };
  }

  function draw3DConstellation() {
    // Use fast GPU Canvas for ALL 3D views AND for 2D Global (620+ nodes -> zero SVG lag!)
    const useCanvas = state.graph3dMode || state.graphAllMode;
    if (state.view !== 'graph' || !useCanvas || !state.graph) return;
    const canvas = $('causal-3d');
    const rect = canvas.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.floor(rect.width));
    const h = Math.max(1, Math.floor(rect.height));
    if (canvas.width !== Math.floor(w * dpr) || canvas.height !== Math.floor(h * dpr)) {
      canvas.width = Math.floor(w * dpr);
      canvas.height = Math.floor(h * dpr);
    }
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    if (state.graph3dMode && state.orbit.autoSpin && !state.orbit.dragging && !state.orbit.hoverId) {
      state.orbit.yaw += 0.0036;
    }

    const gData = state.graph;
    if (!gData.nodes.length) return;
    const coords = state._coords3d || build3DNodeCoords(gData);
    state._coords3d = coords;

    const pal = themePalette();
    const isLight = pal.light;

    const drawOrbitalRing = (R, tiltA, tiltB, color, dashed) => {
      ctx.save();
      ctx.beginPath();
      if (dashed) ctx.setLineDash([4, 6]);
      const segs = 72;
      for (let i = 0; i <= segs; i++) {
        const a = (i / segs) * Math.PI * 2;
        let x = Math.cos(a) * R, y = 0, z = Math.sin(a) * R;
        if (state.graph3dMode) {
          const y1 = y * Math.cos(tiltA) - z * Math.sin(tiltA);
          const z1 = y * Math.sin(tiltA) + z * Math.cos(tiltA);
          const x2 = x * Math.cos(tiltB) - y1 * Math.sin(tiltB);
          const y2 = x * Math.sin(tiltB) + y1 * Math.cos(tiltB);
          x = x2; y = y2; z = z1;
        }
        const p = projectGraphPoint({ x, y, z }, w, h);
        if (i === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
      }
      ctx.strokeStyle = color;
      ctx.lineWidth = 1;
      ctx.stroke();
      ctx.restore();
    };

    const isFull = state.graphAllMode && gData.nodes.length > 40;
    drawOrbitalRing(isFull ? 210 : 175, 0, 0, pal.ring1, false);
    drawOrbitalRing(isFull ? 390 : 315, 0.28, -0.18, pal.ring2, true);
    if (state.graph3dMode) drawOrbitalRing(isFull ? 305 : 245, Math.PI * 0.42, 0.35, pal.ring3, true);

    const projMap = new Map();
    const projectedList = [];
    gData.nodes.forEach((n, idx) => {
      const c = coords.get(n.id) || { x: 0, y: 0, z: 0 };
      const p = projectGraphPoint(c, w, h);
      const item = { node: n, idx, ...p };
      projMap.set(n.id, item);
      projectedList.push(item);
    });

    const focusId = state.orbit.hoverId;
    const neighbors = new Set();
    if (focusId) {
      neighbors.add(focusId);
      gData.edges.forEach((e) => {
        if (e.src_id === focusId || e.target_id === focusId) {
          neighbors.add(e.src_id);
          neighbors.add(e.target_id);
        }
      });
    }

    // 2. Draw 3D causal beams + traveling data packets (fast batched in full constellation mode!)
    gData.edges.forEach((e, idx) => {
      const a = projMap.get(e.src_id);
      const b = projMap.get(e.target_id);
      if (!a || !b) return;
      const isCaused = e.rel_type === 'caused_by';
      const connected = !focusId || (e.src_id === focusId || e.target_id === focusId);
      const col = isCaused ? pal.caused : pal.linked;
      const baseAlpha = isFull ? (isCaused ? 0.42 : 0.28) : (isCaused ? 0.85 : 0.65);
      const alpha = focusId ? (connected ? 0.92 : 0.05) : baseAlpha;

      ctx.save();
      ctx.globalAlpha = alpha;
      ctx.strokeStyle = col;
      ctx.lineWidth = focusId && connected ? 2.0 : (isCaused ? (isFull ? 1.15 : 1.8) : (isFull ? 0.85 : 1.3));
      if (pal.bloom && (!isFull || (focusId && connected)) && isCaused) {
        ctx.shadowColor = col;
        ctx.shadowBlur = 10;
      }
      if (!isCaused) ctx.setLineDash([4, 4]);
      ctx.beginPath();
      ctx.moveTo(a.sx, a.sy);
      ctx.lineTo(b.sx, b.sy);
      ctx.stroke();

      // Traveling packets: every edge in 2-hop, every 3rd edge (or all focused edges) in 600-node full mode!
      if (connected && (!isFull || focusId || idx % 3 === 0)) {
        const u = (state.time * (isCaused ? 0.48 : 0.32) + idx * 0.19) % 1;
        const px = a.sx + (b.sx - a.sx) * u;
        const py = a.sy + (b.sy - a.sy) * u;
        ctx.fillStyle = pal.packet;
        ctx.fillRect(px - 1.6, py - 1.6, 3.2, 3.2);
      }

      if (state.issue12Overlay && connected && (!isFull || focusId)) {
        const rig = MOCK_RIGOR_STATUSES[idx % MOCK_RIGOR_STATUSES.length];
        ctx.shadowBlur = 0;
        ctx.fillStyle = isLight ? pal.caused : rig.color;
        ctx.font = '700 9px "SF Mono", Menlo, monospace';
        ctx.textAlign = 'center';
        ctx.fillText(rig.edge, (a.sx + b.sx) * 0.5, (a.sy + b.sy) * 0.5 - 5);
      }
      ctx.restore();
    });

    // 3. Depth-sort ALL nodes back-to-front (fast 60fps concentric faux-bloom for 600+ stars!)
    projectedList.sort((a, b) => b.z - a.z);
    state.projected3d = projectedList;

    const labelQueue = [];

    projectedList.forEach((item) => {
      const { node: n, sx, sy, scale, idx } = item;
      const accent = colorFor(n.author_agent);
      const isCenter = n.id === gData.center_id;
      const isHub = n.hop === 0;
      const isChapter = n.kind === 'chapter';
      const isHover = state.orbit.hoverId === n.id;
      const isSel = state.orbit.selectedId === n.id;
      const dimmed = focusId && !neighbors.has(n.id);
      const depthAlpha = Math.max(0.28, Math.min(1, scale * 1.15));

      const baseR = isFull
        ? (isCenter ? 10.5 : isChapter ? 6.2 : isHub ? 5.8 : n.hop === 1 ? 4.2 : 3.0)
        : (isCenter ? 15 : n.hop === 1 ? 10 : 7.5);
      const r = baseR * Math.max(0.55, Math.min(1.5, scale));

      ctx.save();
      ctx.globalAlpha = dimmed ? 0.12 : depthAlpha;

      // Fast concentric halo bloom (zero shadowBlur overhead for 600 stars!)
      if (pal.bloom && !dimmed && (isHub || isChapter || isHover || isSel || !isFull)) {
        ctx.fillStyle = accent;
        ctx.globalAlpha = (dimmed ? 0.04 : depthAlpha) * (isCenter || isHover ? 0.36 : 0.20);
        const hr = r * (isCenter || isHover ? 2.4 : 1.85);
        ctx.beginPath();
        ctx.moveTo(sx, sy - hr); ctx.lineTo(sx + hr, sy);
        ctx.lineTo(sx, sy + hr); ctx.lineTo(sx - hr, sy);
        ctx.closePath();
        ctx.fill();
        ctx.globalAlpha = dimmed ? 0.12 : depthAlpha;
      }

      if (pal.bloom && (isCenter || isHover || isSel)) {
        ctx.shadowColor = accent;
        ctx.shadowBlur = 18;
      }

      // Crisp faceted diamond (chapters = crisp square, episodes = diamond!)
      if (isChapter) {
        ctx.fillStyle = isHover || isSel ? accent : pal.nodeBg;
        ctx.fillRect(sx - r, sy - r, r * 2, r * 2);
        ctx.lineWidth = isHover || isSel ? 2 : 1.3;
        ctx.strokeStyle = accent;
        ctx.strokeRect(sx - r, sy - r, r * 2, r * 2);
      } else {
        ctx.beginPath();
        ctx.moveTo(sx, sy - r);
        ctx.lineTo(sx + r, sy);
        ctx.lineTo(sx, sy + r);
        ctx.lineTo(sx - r, sy);
        ctx.closePath();
        ctx.fillStyle = (isCenter || isHover || isSel || (isFull && n.hop === 2)) ? accent : pal.nodeBg;
        ctx.fill();
        ctx.lineWidth = isCenter || isHover || isSel ? 2.1 : 1.2;
        ctx.strokeStyle = accent;
        ctx.stroke();
      }

      if (r >= 4.8) {
        ctx.fillStyle = isCenter || isHover ? (isLight ? '#ffffff' : '#0b0e14') : accent;
        const cr = Math.max(1.8, r * 0.32);
        ctx.fillRect(sx - cr, sy - cr, cr * 2, cr * 2);
      }
      ctx.restore();

      // Queue HUD callout labels so they draw cleanly ON TOP of all nodes:
      // - In 2-HOP mode: show EVERY node's label!
      // - In ALL NODES (600+) mode: show hovered, selected, direct hovered neighbors (up to 6), and top hubs!
      const showLabel = !dimmed && (
        isHover || isSel || isCenter
        || (!isFull)
        || (focusId && neighbors.has(n.id))
      );
      if (showLabel) labelQueue.push({ item, r, accent, isCenter, isHover, isSel });
    });

    // Draw queued HUD callout tags (smart left/right placement + overlap nudge in 2-hop mode!)
    const maxLabels = isFull ? 10 : 60;
    const chosen = labelQueue.slice(-maxLabels).map((entry) => {
      const { item, r, isCenter } = entry;
      const { node: n, sx, sy, idx } = item;
      const shortTitle = n.title.length > 26 ? n.title.slice(0, 25) + '…' : n.title;
      const rig = MOCK_RIGOR_STATUSES[idx % MOCK_RIGOR_STATUSES.length];
      const tagText = state.issue12Overlay
        ? `${n.author_agent.toUpperCase()} · ${rig.label}`
        : `${n.author_agent.toUpperCase()} · ${n.kind.toUpperCase()}${isFull ? '' : ` · H${n.hop}`}`;

      ctx.font = '700 9.5px "SF Mono", Menlo, monospace';
      const tw1 = ctx.measureText(tagText).width;
      ctx.font = '700 11.5px -apple-system, sans-serif';
      const tw2 = ctx.measureText(shortTitle).width;
      const bw = Math.max(tw1, tw2) + 18;
      const bh = 34;
      const placeLeft = sx < w * 0.47 && !isCenter;
      const bx = Math.max(6, Math.min(w - bw - 6, placeLeft ? (sx - r - 12 - bw) : (sx + r + 12)));
      const by = Math.max(6, Math.min(h - bh - 6, sy - bh * 0.5));
      return { ...entry, shortTitle, tagText, bw, bh, placeLeft, bx, by };
    });

    // Light vertical de-collision pass per side so 2-hop labels stay crisp & readable
    if (!isFull) {
      for (const side of [true, false]) {
        const group = chosen.filter((c) => c.placeLeft === side).sort((a, b) => a.by - b.by);
        for (let i = 1; i < group.length; i++) {
          const prev = group[i - 1], cur = group[i];
          const horizOverlap = !(cur.bx + cur.bw < prev.bx - 4 || cur.bx > prev.bx + prev.bw + 4);
          if (horizOverlap && cur.by < prev.by + prev.bh + 4) {
            cur.by = Math.min(h - cur.bh - 4, prev.by + prev.bh + 4);
          }
        }
      }
    }

    chosen.forEach(({ item, r, accent, isCenter, isHover, isSel, shortTitle, tagText, bw, bh, placeLeft, bx, by }) => {
      const { sx, sy } = item;
      ctx.save();
      ctx.strokeStyle = accent;
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.moveTo(placeLeft ? sx - r : sx + r, sy);
      ctx.lineTo(placeLeft ? bx + bw : bx, by + bh * 0.5);
      ctx.stroke();

      ctx.fillStyle = isLight ? 'rgba(255,255,255,0.95)' : 'rgba(18,24,36,0.93)';
      ctx.fillRect(bx, by, bw, bh);
      ctx.strokeStyle = isCenter || isHover || isSel ? accent : pal.nodeStroke;
      ctx.strokeRect(bx, by, bw, bh);
      ctx.fillStyle = accent;
      ctx.fillRect(placeLeft ? bx + bw - 3 : bx, by, 3, bh);

      ctx.fillStyle = accent;
      ctx.font = '800 9.5px "SF Mono", Menlo, monospace';
      ctx.fillText(tagText, bx + (placeLeft ? 8 : 10), by + 13);
      ctx.fillStyle = pal.nodeTitle;
      ctx.font = '700 11.5px -apple-system, sans-serif';
      ctx.fillText(shortTitle, bx + (placeLeft ? 8 : 10), by + 27);
      ctx.restore();
    });
  }

  let lastHeroFrame = 0;
  function tickAnimations(now) {
    state.time += 0.016;
    // Ambient hero canvas at smooth 30fps (zero wasted GPU cycles!)
    if (!lastHeroFrame || now - lastHeroFrame >= 33) {
      lastHeroFrame = now;
      drawHero3DTerrain();
    }
    // Graph canvas at full 60-120fps when active
    if (state.view === 'graph' && (state.graph3dMode || state.graphAllMode)) {
      draw3DConstellation();
    }
    requestAnimationFrame(tickAnimations);
  }

  // ---- VIEW SWITCHER WITH LASER SCAN-WIPE ----
  function switchView(viewName) {
    closeActiveDropdown();
    state.view = viewName;
    const meta = VIEW_META[viewName];
    $('hero-heading').textContent = meta.title;
    $('hero-subtitle').textContent = meta.sub;

    const wipe = $('scan-wipe');
    wipe.classList.remove('firing');
    void wipe.offsetWidth;
    wipe.classList.add('firing');

    document.querySelectorAll('.view').forEach((v) => v.classList.remove('active'));
    $('view-' + viewName).classList.add('active');
    document.querySelectorAll('.nav-tab').forEach((t) => t.classList.toggle('active', t.dataset.view === viewName));

    if (viewName === 'graph') {
      if (!state.graph) {
        loadGraph(state.selectedEpisode && state.selectedEpisode.link_count > 0 ? state.selectedEpisode.id : null);
      } else if (!state.graph3dMode) {
        renderCausalGraph2D();
      }
    } else if (viewName === 'memory' && state.coreSections.length === 0) {
      loadMemoryAndFacts();
    } else if (viewName === 'ops') {
      loadOps();
    } else if (viewName === 'settings') {
      loadSettings();
    }
  }

  // ---- OVERVIEW + 30-DAY SPARKLINE ----
  async function loadOverview() {
    const [ov, ops, buildLabel, cfg] = await Promise.all([
      invoke('get_overview'),
      invoke('get_ops_snapshot'),
      invoke('get_build_label'),
      invoke('get_config_redacted'),
    ]);
    state.overview = ov;
    state.ops = ops;
    if (!state.configOriginal) {
      state.configOriginal = cfg;
      state.configDraft = JSON.parse(JSON.stringify(cfg));
      renderSmartPath($('cfg-path-label'), cfg.config_path);
    }
    $('footer-build-top').textContent = buildLabel.title || 'KIROKU';
    $('footer-build-sub').textContent = buildLabel.detail || '';
    $('footer-build-sub').classList.toggle('hidden', !buildLabel.detail);

    animateCounter($('kpi-episodes'), ov.episodes);
    animateCounter($('kpi-chapters'), ov.chapters);
    animateCounter($('kpi-facts'), ov.facts_active);
    animateCounter($('kpi-raw'), ov.raw_turns);
    animateCounter($('kpi-links'), ov.causal_links);
    animateCounter($('kpi-core'), ov.core_sections);

    $('chain-badge').textContent = `CHAIN OK · ${ov.latest_chain_algo.toUpperCase()}`;
    $('db-meta').textContent = `SQLITE · ${ov.db_size_mb} MB`;
    $('chain-head').textContent = `#${ov.latest_chain_head}`;
    $('scopes-meta').textContent = `${ov.chain_scopes} scopes`;
    $('latest-date').textContent = (ov.latest_occurred_at || '').slice(0, 10);
    $('footer-daemon').textContent = ops.daemon_socket_present ? 'DAEMON ONLINE' : 'DAEMON OFFLINE';
    $('footer-pid').textContent = ops.daemon_pid ? `PID ${ops.daemon_pid}` : 'STANDALONE';
    $('footer-rss').textContent = `RAM ${ov.rss_mb} MB`;

    renderLineageBars(ov.lineages);
    renderHatchBar(ov.lineages);
    renderSparkline(ops.activity_30d || []);
    renderTrayPopover();
  }

  function renderSparkline(days) {
    const host = $('spark-bars');
    clear(host);
    if (!days.length) return;
    const maxDay = Math.max(1, ...days.map((d) => d.total));
    days.forEach((d) => {
      const col = el('div', 'spark-col');
      const stack = el('div', 'spark-stack');
      stack.style.height = `${Math.max(10, Math.min(100, (d.total / maxDay) * 100))}%`;
      const entries = Object.entries(d.by_lineage || {}).sort((a, b) => b[1] - a[1]);
      entries.forEach(([ag, cnt]) => {
        const piece = el('div', 'spark-piece');
        piece.style.flexGrow = String(cnt);
        piece.style.background = colorFor(ag);
        stack.appendChild(piece);
      });
      col.appendChild(stack);
      col.addEventListener('mouseenter', () => { $('spark-hover').textContent = `${d.date.slice(5)} · ${d.total} EP`; });
      col.addEventListener('mouseleave', () => { $('spark-hover').textContent = `${days.length}D LIVE`; });
      host.appendChild(col);
    });
    $('spark-hover').textContent = `${days.length}D LIVE`;
  }

  function renderHatchBar(lineages) {
    const bar = $('lineage-hatch-bar');
    clear(bar);
    lineages.forEach((l) => {
      const seg = el('div', 'hatch-seg');
      seg.style.width = `${Math.max(1.5, l.pct)}%`;
      seg.style.background = colorFor(l.agent_id);
      seg.style.color = colorFor(l.agent_id);
      seg.style.opacity = state.selectedAuthor && state.selectedAuthor !== l.agent_id ? '0.22' : '0.92';
      seg.title = `${l.agent_id}: ${l.episodes} episodes (${l.pct}%)`;
      seg.addEventListener('click', () => toggleAuthorFilter(l.agent_id));
      bar.appendChild(seg);
    });
  }

  function renderLineageBars(lineages) {
    const host = $('lineage-bars');
    clear(host);
    const maxEp = Math.max(1, ...lineages.map((l) => l.episodes));
    lineages.forEach((l) => {
      const row = el('div', 'lbar-row' + (state.selectedAuthor === l.agent_id ? ' selected' : ''));
      const name = el('span', 'lbar-name', l.agent_id);
      name.style.color = colorFor(l.agent_id);
      const track = el('div', 'lbar-track');
      const fill = el('div', 'lbar-fill');
      fill.style.width = '0%';
      fill.style.background = colorFor(l.agent_id);
      fill.style.boxShadow = `0 0 10px ${colorFor(l.agent_id)}66`;
      track.appendChild(fill);
      requestAnimationFrame(() => { fill.style.width = `${Math.max(3, (l.episodes / maxEp) * 100)}%`; });
      row.append(name, track, el('span', 'lbar-count', fmtNum(l.episodes)), el('span', 'lbar-pct', `${Math.round(l.pct)}%`));
      row.addEventListener('click', () => toggleAuthorFilter(l.agent_id));
      host.appendChild(row);
    });
  }

  function toggleAuthorFilter(agentId) {
    state.selectedAuthor = state.selectedAuthor === agentId ? null : agentId;
    $('filter-status').textContent = state.selectedAuthor
      ? `FILTER: ${state.selectedAuthor.toUpperCase()} [CLEAR]`
      : 'ALL LINEAGES';
    if (state.overview) {
      renderLineageBars(state.overview.lineages);
      renderHatchBar(state.overview.lineages);
    }
    loadFeed();
  }

  // ---- EPISODES & RAW TRANSCRIPTS FEED ----
  async function loadFeed() {
    if (state.feedMode === 'raw') {
      const rows = await invoke('list_raw_turns', { query: state.searchQuery || null, limit: 120 });
      state.rawTurns = rows;
      $('feed-count').textContent = `${rows.length} raw turns`;
      const list = $('episode-list');
      clear(list);
      if (!rows.length) { list.appendChild(el('div', 'empty-state', 'No matching raw turns.')); return; }
      rows.forEach((rt) => {
        const row = el('div', 'ep-row' + (state.selectedRaw && state.selectedRaw.id === rt.id ? ' active' : ''));
        row.style.borderLeftColor = colorFor(rt.author_agent);
        const badge = el('div', 'ep-badge', rt.role.slice(0, 3));
        badge.style.background = rt.role === 'user' ? '#3ee8a8' : colorFor(rt.author_agent);
        const mid = el('div');
        mid.appendChild(el('div', 'ep-title', rt.thread_title || rt.conversation_id.slice(0, 24)));
        const meta = el('div', 'ep-meta');
        meta.append(el('span', '', rt.local_date), el('span', '', rt.workspace || 'workspace'), el('span', '', rt.model_name || rt.author_agent));
        mid.appendChild(meta);
        const right = el('div', 'ep-right');
        right.appendChild(el('span', 'tag-chip', `${rt.char_count}c`));
        row.append(badge, mid, right);
        row.addEventListener('click', () => selectRawTurn(rt));
        list.appendChild(row);
      });
      selectRawTurn(rows[0]);
      return;
    }

    const rows = await invoke('list_episodes', {
      query: state.searchQuery || null, author: state.selectedAuthor, category: null, limit: 150,
    });
    state.episodes = rows;
    $('feed-count').textContent = `${rows.length} episodes`;
    const list = $('episode-list');
    clear(list);
    if (!rows.length) { list.appendChild(el('div', 'empty-state', 'No matching episodes in current filter.')); return; }

    rows.forEach((ep) => {
      const row = el('div', 'ep-row' + (state.selectedEpisode && state.selectedEpisode.id === ep.id ? ' active' : ''));
      row.style.borderLeftColor = colorFor(ep.author_agent);
      const badge = el('div', 'ep-badge', ep.author_agent.slice(0, 3));
      badge.style.background = colorFor(ep.author_agent);
      const mid = el('div');
      mid.appendChild(el('div', 'ep-title', ep.title));
      const meta = el('div', 'ep-meta');
      meta.append(
        el('span', '', ep.local_date),
        el('span', 'ep-cat-tag', ep.category),
        el('span', 'ep-hash', `#${ep.id.slice(-6)}`)
      );
      mid.appendChild(meta);
      const right = el('div', 'ep-right');
      if (ep.link_count > 0) right.appendChild(el('span', 'link-pill', `◈ ${ep.link_count}`));
      if (ep.pinned) right.appendChild(el('span', 'pin-pill', 'PIN'));
      row.append(badge, mid, right);
      row.addEventListener('click', () => selectEpisode(ep));
      list.appendChild(row);
    });

    if (!state.selectedEpisode || !rows.some((r) => r.id === state.selectedEpisode.id)) selectEpisode(rows[0]);
  }

  function selectRawTurn(rt) {
    state.selectedRaw = rt;
    $('reader-kicker-title').textContent = 'RAW TRANSCRIPT TURN';
    const body = $('reader-body');
    clear(body);
    const header = el('div', 'reader-header');
    const kicker = el('div', 'reader-kicker');
    const chip = el('span', 'lineage-chip', rt.author_agent);
    chip.style.background = colorFor(rt.author_agent);
    kicker.append(chip, el('span', 'mono-bright', rt.role.toUpperCase()), el('span', 'dot-sep', '·'), el('span', 'mono-dim', rt.local_date));
    header.append(kicker, el('h2', 'reader-title', rt.thread_title || 'Untitled Thread'));
    const grid = el('div', 'reader-meta-grid');
    [['CONVERSATION', rt.conversation_id], ['WORKSPACE / KIND', `${rt.workspace} · ${rt.thread_kind}`], ['MODEL / STEP', `${rt.model_name || '—'} · #${rt.step_index}`]].forEach(([k, v]) => {
      const box = el('div'); box.append(el('span', 'meta-k', k), el('span', 'meta-v', v)); grid.appendChild(box);
    });
    header.appendChild(grid);
    body.append(header, renderSafeMarkdown(rt.snippet));
  }

  function selectEpisode(ep) {
    state.selectedEpisode = ep;
    $('reader-kicker-title').textContent = 'EPISODE READER';
    document.querySelectorAll('.ep-row').forEach((n, idx) => {
      n.classList.toggle('active', state.episodes[idx] && state.episodes[idx].id === ep.id);
    });

    const body = $('reader-body');
    clear(body);
    const header = el('div', 'reader-header');
    const kicker = el('div', 'reader-kicker');
    const lchip = el('span', 'lineage-chip', ep.author_agent);
    lchip.style.background = colorFor(ep.author_agent);
    kicker.append(
      lchip, el('span', 'mono-dim', ep.local_date), el('span', 'dot-sep', '·'),
      el('span', 'mono-bright', ep.category.toUpperCase()), el('span', 'dot-sep', '·'),
      el('span', 'mono-dim', `SIG:${ep.significance.toUpperCase()}`)
    );
    header.append(kicker, el('h2', 'reader-title', ep.title));

    const grid = el('div', 'reader-meta-grid');
    [
      ['EPISODE ID', ep.id, true],
      ['OCCURRED AT', ep.occurred_at, false],
      ['MOOD / LINKS', `${ep.mood || 'neutral'} · ${ep.link_count} causal links`, false],
    ].forEach(([k, v, smart]) => {
      const box = el('div');
      box.appendChild(el('span', 'meta-k', k));
      const valEl = el('span', 'meta-v');
      if (smart && v) {
        valEl.style.wordBreak = 'normal';
        valEl.style.overflowWrap = 'break-word';
        String(v).split(/(-)/).forEach((p) => {
          if (!p) return;
          valEl.appendChild(document.createTextNode(p));
          if (p === '-') valEl.appendChild(document.createElement('wbr'));
        });
      } else {
        valEl.textContent = v || '—';
      }
      box.appendChild(valEl);
      grid.appendChild(box);
    });
    header.appendChild(grid);

    if (ep.tags.length || ep.projects.length || ep.people.length) {
      const chips = el('div', 'chip-row');
      ep.projects.forEach((p) => { const c = el('span', 'tag-chip', `proj:${p}`); c.style.borderColor = colorFor(ep.author_agent); chips.appendChild(c); });
      ep.tags.forEach((t) => chips.appendChild(el('span', 'tag-chip', `#${t}`)));
      ep.people.forEach((p) => chips.appendChild(el('span', 'tag-chip', `@${p}`)));
      header.appendChild(chips);
    }

    body.append(header, renderSafeMarkdown(ep.narrative));
  }

  // ---- GRAPH LOADING, 3D ORBIT INTERACTION & 2D FALLBACK ----
  async function loadGraph(centerId, forceFocus) {
    if (state.hubs.length === 0) {
      state.hubs = await invoke('get_top_hubs');
      renderHubList();
    }
    if (forceFocus === true) state.graphAllMode = false;
    else if (forceFocus === false) state.graphAllMode = true;

    if (state.graphAllMode) {
      state.graph = await invoke('get_full_graph');
      $('btn-graph-scope').textContent = `◉ GLOBAL (${state.graph.nodes.length})`;
      $('btn-graph-scope').classList.add('active');
      $('graph-meta').textContent = `${state.graph.nodes.length} NODES · ${state.graph.edges.length} EDGES`;
    } else {
      state.graph = await invoke('get_causal_graph', { centerId: centerId || null });
      $('btn-graph-scope').textContent = '◉ GLOBAL';
      $('btn-graph-scope').classList.remove('active');
      const centerNode = state.graph.nodes.find((n) => n.id === state.graph.center_id);
      const centerTitle = centerNode
        ? (centerNode.title.length > 34 ? centerNode.title.slice(0, 33) + '…' : centerNode.title)
        : '';
      $('graph-meta').textContent = `${state.graph.nodes.length} NODES · ${state.graph.edges.length} EDGES${centerTitle ? ` · ${centerTitle}` : ''}`;
    }

    state._coords3d = build3DNodeCoords(state.graph);
    state.orbit.selectedId = state.graph.center_id;
    state.graphTransform = { x: 0, y: 0, scale: 1 };
    if (state._syncGraphSurface) state._syncGraphSurface();
    renderHubList();
    const initialNode = state.graph.nodes.find((n) => n.id === state.graph.center_id) || state.graph.nodes[0];
    if (initialNode) showGraphNodeDetail(initialNode);
    if (!state.graph3dMode && !state.graphAllMode) renderCausalGraph2D();
  }

  function renderHubList() {
    const host = $('hub-list');
    clear(host);
    $('hub-count').textContent = `${state.hubs.length} hubs`;
    state.hubs.forEach((h) => {
      const item = el('div', 'hub-item' + (state.graph && state.graph.center_id === h.id ? ' active' : ''));
      const top = el('div', 'hub-top');
      const auth = el('span', '', h.author_agent.toUpperCase());
      auth.style.color = colorFor(h.author_agent);
      top.append(auth, el('span', '', `${h.degree} LINKS · ${h.date}`));
      item.append(top, el('div', 'hub-title', h.title));
      item.addEventListener('click', () => loadGraph(h.id, true));
      host.appendChild(item);
    });
  }

  function showGraphNodeDetail(n) {
    state.orbit.selectedId = n.id;
    $('graph-hop-badge').textContent = `HOP ${n.hop} · ${n.kind.toUpperCase()}`;
    const host = $('graph-node-detail');
    clear(host);
    const chip = el('span', 'lineage-chip', n.author_agent);
    chip.style.background = colorFor(n.author_agent);
    host.append(chip, el('div', 'ep-title', n.title), el('div', 'mono-dim', `${n.date} · ${n.id}`));
    const p = el('p', '', n.snippet || 'No summary snippet.');
    p.style.color = 'var(--text-dim)';
    p.style.marginTop = '8px';
    host.appendChild(p);
    if (state.graph && (n.id !== state.graph.center_id || state.graphAllMode)) {
      const btn = el('button', 'mini-btn', 'FOCUS 2-HOP GRAPH ON THIS NODE');
      btn.addEventListener('click', () => loadGraph(n.id, true));
      host.appendChild(btn);
    }
  }

  function renderCausalGraph2D() {
    const svg = $('causal-svg');
    clear(svg);
    const gData = state.graph;
    if (!gData || !gData.nodes.length) return;

    const rect = svg.getBoundingClientRect();
    const cx = Math.max(360, rect.width / 2);
    const cy = Math.max(240, rect.height / 2);
    const hop0 = gData.nodes.filter((n) => n.hop === 0);
    const hop1 = gData.nodes.filter((n) => n.hop === 1);
    const hop2 = gData.nodes.filter((n) => n.hop >= 2);
    const pos = new Map();
    hop0.forEach((n) => pos.set(n.id, { x: cx, y: cy }));
    hop1.forEach((n, i) => {
      const a = (i / Math.max(1, hop1.length)) * Math.PI * 2 - Math.PI / 2;
      pos.set(n.id, { x: cx + Math.cos(a) * 215, y: cy + Math.sin(a) * 148 });
    });
    hop2.forEach((n, i) => {
      const a = (i / Math.max(1, hop2.length)) * Math.PI * 2 - Math.PI / 4;
      pos.set(n.id, { x: cx + Math.cos(a) * 380, y: cy + Math.sin(a) * 260 });
    });

    const NS = 'http://www.w3.org/2000/svg';
    const svgEl = (tag, attrs) => {
      const n = document.createElementNS(NS, tag);
      for (const [k, v] of Object.entries(attrs || {})) n.setAttribute(k, String(v));
      return n;
    };

    const pal = themePalette();
    const defs = svgEl('defs');
    const makeArrow = (id, color) => {
      const m = svgEl('marker', { id, viewBox: '0 0 10 10', refX: 9, refY: 5, markerWidth: 6, markerHeight: 6, orient: 'auto-start-reverse' });
      m.appendChild(svgEl('path', { d: 'M 0 1 L 10 5 L 0 9 z', fill: color }));
      return m;
    };
    const glow = svgEl('filter', { id: 'glow-cyan', x: '-30%', y: '-30%', width: '160%', height: '160%' });
    glow.appendChild(svgEl('feGaussianBlur', { stdDeviation: '2.5', result: 'blur' }));
    const merge = svgEl('feMerge');
    merge.append(svgEl('feMergeNode', { in: 'blur' }), svgEl('feMergeNode', { in: 'SourceGraphic' }));
    glow.appendChild(merge);
    defs.append(glow, makeArrow('arrow-caused', pal.caused), makeArrow('arrow-linked', pal.linked));
    svg.appendChild(defs);

    const vp = svgEl('g', { id: 'graph-vp', transform: `translate(${state.graphTransform.x} ${state.graphTransform.y}) scale(${state.graphTransform.scale})` });
    vp.appendChild(svgEl('ellipse', { cx, cy, rx: 215, ry: 148, fill: 'none', stroke: pal.ring1, 'stroke-dasharray': '4 5' }));
    vp.appendChild(svgEl('ellipse', { cx, cy, rx: 380, ry: 260, fill: 'none', stroke: pal.ring2, 'stroke-dasharray': '2 7' }));

    gData.edges.forEach((e, idx) => {
      const p1 = pos.get(e.src_id), p2 = pos.get(e.target_id);
      if (!p1 || !p2) return;
      const isCaused = e.rel_type === 'caused_by';
      const stroke = isCaused ? pal.caused : pal.linked;
      const mx = (p1.x + p2.x) / 2, my = (p1.y + p2.y) / 2 - 18;
      const d = `M ${p1.x} ${p1.y} Q ${mx} ${my} ${p2.x} ${p2.y}`;
      vp.appendChild(svgEl('path', {
        d, fill: 'none', stroke,
        'stroke-width': isCaused ? 1.8 : 1.3,
        'stroke-opacity': pal.light ? 0.72 : 0.45,
        'stroke-dasharray': isCaused ? 'none' : '5 4',
        'marker-end': isCaused ? 'url(#arrow-caused)' : 'url(#arrow-linked)',
      }));
      if (isCaused && pal.bloom) {
        vp.appendChild(svgEl('path', { d, fill: 'none', stroke, 'stroke-width': 2, 'stroke-opacity': 0.9, filter: 'url(#glow-cyan)', class: 'edge-pulse' }));
      }
      if (state.issue12Overlay) {
        const rig = MOCK_RIGOR_STATUSES[idx % MOCK_RIGOR_STATUSES.length];
        const lbl = svgEl('text', { x: mx, y: my - 4, 'text-anchor': 'middle', fill: pal.light ? pal.caused : rig.color, 'font-family': 'ui-monospace, Menlo, monospace', 'font-size': 9, 'font-weight': 700 });
        lbl.textContent = rig.edge;
        vp.appendChild(lbl);
      }
    });

    gData.nodes.forEach((n, idx) => {
      const p = pos.get(n.id);
      if (!p) return;
      const w = n.hop === 0 ? 210 : 168;
      const h = state.issue12Overlay ? (n.hop === 0 ? 74 : 62) : (n.hop === 0 ? 60 : 50);
      const accent = colorFor(n.author_agent);
      const g = svgEl('g', { transform: `translate(${p.x - w / 2} ${p.y - h / 2})`, style: 'cursor:pointer' });
      g.appendChild(svgEl('rect', {
        width: w, height: h,
        fill: n.hop === 0 ? pal.nodeCenterBg : pal.nodeBg,
        stroke: n.hop === 0 ? accent : pal.nodeStroke,
        'stroke-width': n.hop === 0 ? 2 : 1.2,
        filter: (n.hop === 0 && pal.bloom) ? 'url(#glow-cyan)' : '',
      }));
      g.appendChild(svgEl('rect', { width: 4, height: h, fill: accent }));
      const topText = svgEl('text', { x: 11, y: 16, fill: accent, 'font-family': 'ui-monospace, Menlo, monospace', 'font-size': 10, 'font-weight': 800 });
      topText.textContent = `${n.author_agent.toUpperCase()} · ${n.kind.toUpperCase()} · H${n.hop}`;
      g.appendChild(topText);
      const titleText = svgEl('text', { x: 11, y: 33, fill: pal.nodeTitle, 'font-family': '-apple-system, sans-serif', 'font-size': 11.5, 'font-weight': 700 });
      titleText.textContent = n.title.length > 26 ? n.title.slice(0, 25) + '…' : n.title;
      g.appendChild(titleText);
      if (state.issue12Overlay) {
        const rig = MOCK_RIGOR_STATUSES[idx % MOCK_RIGOR_STATUSES.length];
        g.appendChild(svgEl('rect', { x: 11, y: 41, width: w - 20, height: 15, fill: pal.light ? 'rgba(0,0,0,0.04)' : 'rgba(255,255,255,0.05)', stroke: pal.light ? pal.caused : rig.color, 'stroke-width': 0.9 }));
        const rt = svgEl('text', { x: 16, y: 52, fill: pal.light ? pal.caused : rig.color, 'font-family': 'ui-monospace, Menlo, monospace', 'font-size': 9, 'font-weight': 800 });
        rt.textContent = rig.label;
        g.appendChild(rt);
      } else if (n.date) {
        const dtText = svgEl('text', { x: 11, y: h - 7, fill: pal.nodeDate, 'font-family': 'ui-monospace, Menlo, monospace', 'font-size': 9 });
        dtText.textContent = n.date;
        g.appendChild(dtText);
      }
      g.addEventListener('click', (ev) => { ev.stopPropagation(); showGraphNodeDetail(n); });
      g.addEventListener('dblclick', (ev) => { ev.stopPropagation(); loadGraph(n.id); });
      vp.appendChild(g);
    });
    svg.appendChild(vp);
  }

  function wireGraphControls() {
    // 3D Orbit Canvas events
    const c3d = $('causal-3d');
    let lx = 0, ly = 0, moved = false;

    const hitTest3D = (clientX, clientY) => {
      const rect = c3d.getBoundingClientRect();
      const mx = clientX - rect.left;
      const my = clientY - rect.top;
      for (let i = state.projected3d.length - 1; i >= 0; i--) {
        const it = state.projected3d[i];
        const hitR = (it.node.hop === 0 ? 22 : 16) * Math.max(0.75, it.scale);
        if (Math.hypot(mx - it.sx, my - it.sy) <= hitR) return it.node;
      }
      return null;
    };

    c3d.addEventListener('mousedown', (e) => {
      state.orbit.dragging = true;
      moved = false;
      lx = e.clientX; ly = e.clientY;
    });
    window.addEventListener('mousemove', (e) => {
      if (state.orbit.dragging) {
        const dx = e.clientX - lx, dy = e.clientY - ly;
        if (Math.abs(dx) + Math.abs(dy) > 3) moved = true;
        lx = e.clientX; ly = e.clientY;
        if (state.graph3dMode) {
          state.orbit.yaw += dx * 0.008;
          state.orbit.pitch = Math.max(-1.25, Math.min(1.25, state.orbit.pitch + dy * 0.008));
        } else {
          state.graphTransform.x += dx;
          state.graphTransform.y += dy;
        }
      } else if (state.view === 'graph' && (state.graph3dMode || state.graphAllMode)) {
        const hit = hitTest3D(e.clientX, e.clientY);
        state.orbit.hoverId = hit ? hit.id : null;
        c3d.style.cursor = hit ? 'pointer' : 'grab';
      }
    });
    window.addEventListener('mouseup', () => { state.orbit.dragging = false; });

    c3d.addEventListener('click', (e) => {
      if (moved) return;
      const hit = hitTest3D(e.clientX, e.clientY);
      if (hit) showGraphNodeDetail(hit);
    });
    c3d.addEventListener('dblclick', (e) => {
      const hit = hitTest3D(e.clientX, e.clientY);
      if (hit) loadGraph(hit.id, true);
    });
    c3d.addEventListener('wheel', (e) => {
      e.preventDefault();
      state.orbit.zoom = Math.max(0.45, Math.min(2.4, state.orbit.zoom * (e.deltaY < 0 ? 1.09 : 0.92)));
    }, { passive: false });

    // 2D SVG Pan/Zoom
    const svg = $('causal-svg');
    let drag2d = false, sx = 0, sy = 0, ox = 0, oy = 0;
    svg.addEventListener('mousedown', (e) => { drag2d = true; sx = e.clientX; sy = e.clientY; ox = state.graphTransform.x; oy = state.graphTransform.y; });
    window.addEventListener('mousemove', (e) => {
      if (!drag2d) return;
      state.graphTransform.x = ox + (e.clientX - sx);
      state.graphTransform.y = oy + (e.clientY - sy);
      const vp = document.getElementById('graph-vp');
      if (vp) vp.setAttribute('transform', `translate(${state.graphTransform.x} ${state.graphTransform.y}) scale(${state.graphTransform.scale})`);
    });
    window.addEventListener('mouseup', () => { drag2d = false; });
    svg.addEventListener('wheel', (e) => {
      e.preventDefault();
      state.graphTransform.scale = Math.max(0.45, Math.min(2.4, state.graphTransform.scale * (e.deltaY < 0 ? 1.1 : 0.91)));
      const vp = document.getElementById('graph-vp');
      if (vp) vp.setAttribute('transform', `translate(${state.graphTransform.x} ${state.graphTransform.y}) scale(${state.graphTransform.scale})`);
    }, { passive: false });

    const syncGraphSurface = () => {
      const useCanvas = state.graph3dMode || state.graphAllMode;
      $('btn-dim-3d').classList.toggle('active', state.graph3dMode);
      $('btn-dim-2d').classList.toggle('active', !state.graph3dMode);
      $('causal-3d').classList.toggle('hidden', !useCanvas);
      $('graph-3d-hint').classList.toggle('hidden', !useCanvas);
      $('graph-3d-hint').textContent = state.graph3dMode
        ? 'DRAG TO ORBIT · SCROLL TO ZOOM · CLICK NODE · DOUBLE-CLICK TO FOCUS'
        : 'DRAG TO PAN · SCROLL TO ZOOM · HOVER NODE TO SPOTLIGHT · DOUBLE-CLICK TO FOCUS';
      $('causal-svg').classList.toggle('hidden', useCanvas);
      if (!useCanvas) renderCausalGraph2D();
    };
    const setGraphDim = (is3d) => {
      state.graph3dMode = is3d;
      syncGraphSurface();
    };
    state._syncGraphSurface = syncGraphSurface;
    state._setGraphDim = setGraphDim;

    $('btn-graph-scope').addEventListener('click', () => {
      loadGraph(state.orbit.selectedId || null, state.graphAllMode);
    });
    $('btn-dim-2d').addEventListener('click', () => setGraphDim(false));
    $('btn-dim-3d').addEventListener('click', () => setGraphDim(true));
    $('btn-zoom-in').addEventListener('click', () => {
      if (state.graph3dMode || state.graphAllMode) state.orbit.zoom = Math.min(2.4, state.orbit.zoom * 1.18);
      else { state.graphTransform.scale = Math.min(2.4, state.graphTransform.scale * 1.18); renderCausalGraph2D(); }
    });
    $('btn-zoom-out').addEventListener('click', () => {
      if (state.graph3dMode || state.graphAllMode) state.orbit.zoom = Math.max(0.45, state.orbit.zoom * 0.85);
      else { state.graphTransform.scale = Math.max(0.45, state.graphTransform.scale * 0.85); renderCausalGraph2D(); }
    });
    $('btn-zoom-reset').addEventListener('click', () => {
      state.orbit = { ...state.orbit, yaw: 0.42, pitch: 0.34, zoom: 0.96 };
      state.graphTransform = { x: 0, y: 0, scale: 1 };
      if (!state.graph3dMode && !state.graphAllMode) renderCausalGraph2D();
    });
    $('btn-issue12-mode').addEventListener('click', () => {
      state.issue12Overlay = !state.issue12Overlay;
      $('btn-issue12-mode').textContent = state.issue12Overlay ? '▪ EVIDENCE: ON' : '▪ EVIDENCE: OFF';
      $('btn-issue12-mode').classList.toggle('active', state.issue12Overlay);
      if (!state.graph3dMode) renderCausalGraph2D();
    });
  }

  // ---- MEMORY & CORE ----
  async function loadMemoryAndFacts() {
    state.coreSections = await invoke('list_core_sections');
    const scopes = [...new Set(state.coreSections.map((s) => s.scope))];
    if (!scopes.includes(state.selectedScope) && scopes.length) state.selectedScope = scopes[0];
    renderCoreTabs(scopes);
    renderCoreSections();
    await loadFacts();
  }

  function renderCoreTabs(scopes) {
    const host = $('core-scope-tabs');
    clear(host);
    scopes.forEach((sc) => {
      const btn = el('button', 'scope-tab' + (sc === state.selectedScope ? ' active' : ''), sc);
      btn.addEventListener('click', () => { state.selectedScope = sc; renderCoreTabs(scopes); renderCoreSections(); });
      host.appendChild(btn);
    });
  }

  function renderCoreSections() {
    const host = $('core-sections');
    clear(host);
    state.coreSections.filter((s) => s.scope === state.selectedScope).forEach((s) => {
      const card = el('div', 'core-card');
      card.style.borderLeft = `4px solid ${colorFor(s.scope)}`;
      const head = el('div', 'core-card-head');
      head.append(el('span', 'mono-strong', `[${s.section}] v${s.version}`), el('span', 'mono-dim', s.updated_at.slice(0, 16).replace('T', ' ')));
      card.append(head, el('div', 'core-card-body', s.content));
      host.appendChild(card);
    });
  }

  async function loadFacts() {
    const includeRetired = $('toggle-retired-facts').checked;
    state.facts = await invoke('list_facts', { includeRetired });
    const host = $('fact-list');
    clear(host);
    state.facts.forEach((f) => {
      const card = el('div', 'fact-card' + (f.is_active ? '' : ' retired'));
      card.style.borderLeft = `4px solid ${f.is_active ? colorFor(f.author_agent) : '#5b6780'}`;
      const spo = el('div', 'fact-spo');
      spo.append(el('span', 'fact-subj', f.subject), el('span', 'fact-pred', f.predicate), el('span', 'fact-obj', `= ${f.object}`));
      const meta = el('div', 'ep-meta');
      meta.append(
        el('span', '', f.is_active ? 'ACTIVE' : 'SUPERSEDED'),
        el('span', '', `scope:${f.scope}`), el('span', '', `by:${f.author_agent}`),
        el('span', '', `conf:${Math.round(f.confidence * 100)}%`), el('span', '', `from:${f.valid_from.slice(0, 10)}`)
      );
      card.append(spo, meta);
      if (f.notes) { const n = el('div', 'mono-dim', f.notes); n.style.marginTop = '6px'; card.appendChild(n); }
      host.appendChild(card);
    });
  }

  // ---- OPS & VISUAL MCP WIZARD ----
  async function loadOps() {
    const ops = state.ops || await invoke('get_ops_snapshot');
    state.ops = ops;
    $('ops-schema').textContent = `SCHEMA v${ops.schema_version}`;
    $('ops-daemon').textContent = `${ops.pending_sessions_hint} PENDING`;

    const tbl = $('integrity-table');
    clear(tbl);
    ops.integrity_heads.forEach((h) => {
      const row = el('div', 'seal-row');
      const sc = el('span', 'mono-strong', h.scope.toUpperCase());
      sc.style.color = colorFor(h.scope);
      const hashEl = el('span', 'seal-hash', h.head_hash);
      hashEl.title = h.head_hash;
      row.append(
        sc,
        el('span', 'mono-dim', `#${h.head_seq}`),
        hashEl,
        el('span', 'link-pill', h.algo.toUpperCase()),
        el('span', 'mono-dim seal-time', h.updated_at.slice(0, 16).replace('T', ' '))
      );
      tbl.appendChild(row);
    });

    const elapsed = state.bootElapsedMs || Math.round(performance.now() - state.t0);
    $('telemetry-box').textContent = [
      `SOCKET:         ${ops.daemon_socket_present ? 'chronicle.sock (connected)' : 'offline'}`,
      `REFLECTION:     ${ops.pending_sessions_hint} settled sessions · ${ops.unconsolidated_episodes_hint} unconsolidated episodes`,
      `COLD LOAD:      ${elapsed} ms`,
      `DATABASE:       ${state.overview ? state.overview.db_path : '—'}`,
    ].join('\n');

    renderHarnessWizard();
  }

  function renderHarnessWizard() {
    if (!state.ops) return;
    const hgrid = $('harness-grid');
    clear(hgrid);
    if (!state.selectedHarnessSlug) {
      const firstDet = state.ops.harnesses.find((h) => h.detected) || state.ops.harnesses[0];
      if (firstDet) state.selectedHarnessSlug = firstDet.slug;
    }
    state.ops.harnesses.forEach((h) => {
      const card = el('div', 'harness-card' + (h.detected ? ' detected' : '') + (state.selectedHarnessSlug === h.slug ? ' active' : ''));
      const top = el('div', 'hero-card-row');
      const badges = el('div'); badges.style.display = 'flex'; badges.style.gap = '5px';
      if (h.mcp_wired) badges.appendChild(el('span', 'wired-pill', 'WIRED ✓'));
      badges.appendChild(el('span', h.detected ? 'inv-pill-sm' : 'mono-dim', h.detected ? 'FOUND' : 'ABSENT'));
      top.append(el('span', 'mono-strong', h.name), badges);
      const hp = el('div', 'mono-dim harness-path', h.config_path);
      hp.title = h.config_path;
      card.append(top, hp);
      card.addEventListener('click', () => { state.selectedHarnessSlug = h.slug; renderHarnessWizard(); });
      hgrid.appendChild(card);
    });
    updateWizardPreview();
  }

  function updateWizardPreview() {
    if (!state.ops) return;
    const h = state.ops.harnesses.find((x) => x.slug === state.selectedHarnessSlug);
    const ag = state.wizardAgent || 'neon';
    const budget = Number($('wiz-budget').value);
    $('wiz-budget-val').textContent = `${fmtNum(budget)} B`;
    if (!h) return;
    $('wiz-preview-target').textContent = `${h.name.toUpperCase()} → ${h.config_path}`;
    $('wiz-code-preview').textContent = [
      `# One-click CLI equivalent (Desktop applies atomically with backup):`,
      `kiroku install-mcp --harness ${h.slug} --agent-id ${ag} --budget ${budget} --apply`,
      ``,
      JSON.stringify({
        mcpServers: { kiroku: { command: 'kiroku', args: ['mcp'], env: { KIROKU_AGENT_ID: ag, KIROKU_BRIEF_BUDGET: String(budget) } } },
      }, null, 2),
    ].join('\n');
  }

  function renderSmartPath(host, fullPath) {
    clear(host);
    host.title = fullPath;
    const idx = fullPath.lastIndexOf('/');
    const dir = idx >= 0 ? fullPath.slice(0, idx + 1) : '';
    const file = idx >= 0 ? fullPath.slice(idx + 1) : fullPath;
    const appendWithWbr = (target, str) => {
      const parts = str.split(/([/_-])/);
      parts.forEach((p) => {
        if (!p) return;
        target.appendChild(document.createTextNode(p));
        if (p === '/' || p === '_' || p === '-') target.appendChild(document.createElement('wbr'));
      });
    };
    if (dir) appendWithWbr(host, dir);
    const fspan = el('span', 'cfg-path-file');
    appendWithWbr(fspan, file);
    host.appendChild(fspan);
  }

  // ---- DEMO GUI SETTINGS MENU ----
  async function loadSettings() {
    if (!state.configOriginal) {
      const cfg = await invoke('get_config_redacted');
      state.configOriginal = cfg;
      state.configDraft = JSON.parse(JSON.stringify(cfg));
      renderSmartPath($('cfg-path-label'), cfg.config_path);
    }
    renderSettingsPanel();
    renderSettingsDiff();
  }

  // ---- CUSTOM ZERO-RADIUS TACTICAL DROPDOWN (NO NATIVE OS POPUP!) ----
  let activeDropdownCloser = null;
  function closeActiveDropdown() {
    if (activeDropdownCloser) {
      const fn = activeDropdownCloser;
      activeDropdownCloser = null;
      fn();
    }
  }

  function makeSelect(options, currentVal, onChange) {
    let val = currentVal;
    const wrap = el('div', 'cselect');
    const trigger = el('button', 'cselect-trigger');
    trigger.type = 'button';
    trigger.setAttribute('aria-haspopup', 'listbox');
    trigger.setAttribute('aria-expanded', 'false');

    const valWrap = el('span', 'cselect-val');
    const caret = el('span', 'cselect-caret');
    caret.innerHTML = '<svg viewBox="0 0 12 12" width="10" height="10" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square"><polyline points="2 4 6 8 10 4"/></svg>';
    trigger.append(valWrap, caret);
    wrap.appendChild(trigger);

    const renderTrigger = () => {
      clear(valWrap);
      const cur = options.find((o) => o.value === val) || options[0];
      if (!cur) return;
      if (cur.color) {
        const dot = el('span', 'cselect-dot');
        dot.style.background = cur.color;
        dot.style.boxShadow = `0 0 8px ${cur.color}`;
        valWrap.appendChild(dot);
      }
      valWrap.appendChild(el('span', '', cur.label));
      if (cur.sub) valWrap.appendChild(el('span', 'cselect-sub', cur.sub));
    };
    renderTrigger();

    let menu = null;
    let focusIdx = Math.max(0, options.findIndex((o) => o.value === val));

    const close = () => {
      if (menu) { menu.remove(); menu = null; }
      wrap.classList.remove('open');
      trigger.setAttribute('aria-expanded', 'false');
      if (activeDropdownCloser === close) activeDropdownCloser = null;
    };

    const choose = (nextVal) => {
      val = nextVal;
      renderTrigger();
      close();
      onChange(nextVal);
      trigger.focus();
    };

    const open = () => {
      if (menu) { close(); return; }
      closeActiveDropdown();
      wrap.classList.add('open');
      trigger.setAttribute('aria-expanded', 'true');
      focusIdx = Math.max(0, options.findIndex((o) => o.value === val));

      menu = el('div', 'cselect-menu');
      menu.setAttribute('role', 'listbox');
      const r = trigger.getBoundingClientRect();
      menu.style.minWidth = `${Math.max(160, Math.round(r.width))}px`;
      menu.style.left = `${Math.round(r.left)}px`;
      const estH = Math.min(272, options.length * 36 + 4);
      const openUp = r.bottom + estH + 12 > window.innerHeight && r.top > estH + 12;
      menu.style.top = openUp ? `${Math.round(r.top - estH - 4)}px` : `${Math.round(r.bottom + 3)}px`;

      const optEls = options.map((opt, idx) => {
        const btn = el('button', 'cselect-opt' + (opt.value === val ? ' active' : '') + (idx === focusIdx ? ' focused' : ''));
        btn.type = 'button';
        btn.setAttribute('role', 'option');
        const left = el('span', 'cselect-opt-left');
        if (opt.color) {
          const dot = el('span', 'cselect-dot');
          dot.style.background = opt.color;
          dot.style.boxShadow = `0 0 8px ${opt.color}`;
          left.appendChild(dot);
        }
        left.appendChild(el('span', '', opt.label));
        if (opt.sub) left.appendChild(el('span', 'cselect-sub', opt.sub));
        const chk = el('span', 'cselect-check', '▪');
        btn.append(left, chk);
        btn.addEventListener('mouseenter', () => {
          focusIdx = idx;
          optEls.forEach((b, i) => b.classList.toggle('focused', i === focusIdx));
        });
        btn.addEventListener('click', (e) => { e.stopPropagation(); choose(opt.value); });
        menu.appendChild(btn);
        return btn;
      });
      document.body.appendChild(menu);
      activeDropdownCloser = close;
    };

    trigger.addEventListener('click', (e) => { e.stopPropagation(); open(); });
    trigger.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        if (!menu) { open(); return; }
        focusIdx = (focusIdx + (e.key === 'ArrowDown' ? 1 : -1) + options.length) % options.length;
        Array.from(menu.children).forEach((b, i) => b.classList.toggle('focused', i === focusIdx));
        if (menu.children[focusIdx]) menu.children[focusIdx].scrollIntoView({ block: 'nearest' });
      } else if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        if (!menu) open();
        else if (options[focusIdx]) choose(options[focusIdx].value);
      } else if (e.key === 'Escape' && menu) {
        e.preventDefault();
        close();
      }
    });

    return wrap;
  }

  function mountWizardAgentSelect() {
    const mount = $('wiz-agent');
    if (!mount) return;
    clear(mount);
    const knownSubs = {
      neon: 'Neon-chan',
      opus: 'Opus',
      mythos: 'Mythos-chan',
      grok: 'Grok',
      savant: 'SubQ Savant',
      astra: 'Sol / Astra',
      qwen: 'Qwen',
      leona: 'Leona',
      default: 'Fallback',
    };
    const seen = new Set();
    const opts = [];
    const pushAgent = (id) => {
      const k = (id || '').toLowerCase();
      if (!k || k === 'group' || k === 'user' || k === 'raw_index' || seen.has(k)) return;
      seen.add(k);
      opts.push({ value: k, label: k, sub: knownSubs[k] || '', color: k === 'default' ? '#8a98b0' : colorFor(k) });
    };
    if (state.overview && Array.isArray(state.overview.lineages)) {
      state.overview.lineages.forEach((l) => pushAgent(l.agent_id));
    }
    ['neon', 'opus', 'mythos', 'grok', 'savant', 'astra', 'default'].forEach(pushAgent);
    mount.appendChild(makeSelect(opts, state.wizardAgent, (nextVal) => {
      state.wizardAgent = nextVal;
      updateWizardPreview();
    }));
  }

  function makeStepper(val, { min = 0, max = 999999, step = 1, unit = '' }, onChange) {
    const wrap = el('div', 'tact-stepper');
    const dec = el('button', 'step-btn', '−'); dec.type = 'button';
    const inp = el('input', 'step-input'); inp.type = 'number'; inp.value = String(val);
    const unitEl = unit ? el('span', 'step-unit', unit) : null;
    const inc = el('button', 'step-btn', '+'); inc.type = 'button';

    const apply = (next) => {
      const clamped = Math.max(min, Math.min(max, Math.round(next)));
      inp.value = String(clamped);
      onChange(clamped);
      renderSettingsDiff();
    };
    dec.addEventListener('click', () => apply(Number(inp.value || 0) - step));
    inc.addEventListener('click', () => apply(Number(inp.value || 0) + step));
    inp.addEventListener('change', () => apply(Number(inp.value || min)));

    wrap.append(dec, inp);
    if (unitEl) wrap.append(unitEl);
    wrap.append(inc);
    return wrap;
  }

  function makeToggle(val, onChange) {
    const t = el('button', 'tact-toggle' + (val ? ' on' : ''));
    t.type = 'button';
    t.addEventListener('click', () => { onChange(!val); renderSettingsPanel(); renderSettingsDiff(); });
    return t;
  }

  function makeRow(label, desc, control) {
    const row = el('div', 'cfg-row');
    const info = el('div', 'cfg-row-info');
    info.append(el('span', 'cfg-label', label), el('span', 'cfg-desc', desc));
    row.append(info, control);
    return row;
  }

  function renderSettingsPanel() {
    closeActiveDropdown();
    const d = state.configDraft;
    if (!d) return;
    const host = $('settings-main');
    clear(host);

    if (state.settingsSection === 'general') {
      const g1 = el('div', 'cfg-group');
      g1.appendChild(el('div', 'cfg-group-title', '01 // DEFAULTS & USER IDENTITY'));
      const defAg = el('input', 'tact-input'); defAg.value = d.default_agent_id;
      defAg.addEventListener('input', (e) => { d.default_agent_id = e.target.value; renderSettingsDiff(); });
      g1.appendChild(makeRow('Default Lineage (`defaults.agent_id`)', 'Fallback identity when KIROKU_AGENT_ID is unset.', defAg));

      const tz = el('input', 'tact-input'); tz.value = d.timezone;
      tz.addEventListener('input', (e) => { d.timezone = e.target.value; renderSettingsDiff(); });
      g1.appendChild(makeRow('Local Timezone (`defaults.timezone`)', 'IANA timezone for local_date bucketing & daily chapters.', tz));

      g1.appendChild(makeRow(
        'Boot Brief Byte Budget',
        'Soft inline byte cap for kiroku_boot(format="brief").',
        makeStepper(d.boot_brief_budget_bytes, { min: 2048, max: 49152, step: 1024, unit: 'B' }, (v) => { d.boot_brief_budget_bytes = v; })
      ));

      const aliasBox = el('div', 'cfg-group');
      aliasBox.appendChild(el('div', 'cfg-group-title', `MODEL & WORKSPACE ALIASES (${d.aliases.length} model · ${d.workspace_aliases.length} workspace)`));
      const chips = el('div', 'chip-row');
      (d.user_aliases || []).forEach((u) => { const c = el('span', 'tag-chip', `user:${u}`); c.style.borderColor = '#3ee8a8'; chips.appendChild(c); });
      (d.aliases || []).slice(0, 14).forEach(([k, v]) => chips.appendChild(el('span', 'tag-chip', `${k} → ${v}`)));
      aliasBox.appendChild(chips);
      host.append(g1, aliasBox);
    } else if (state.settingsSection === 'watcher') {
      const g1 = el('div', 'cfg-group');
      g1.appendChild(el('div', 'cfg-group-title', '02 // BACKGROUND TRANSCRIPT WATCHER'));
      g1.appendChild(makeRow('Watcher Enabled', 'Incrementally indexes active harness transcripts inside the shared daemon.', makeToggle(d.watcher_enabled, (v) => { d.watcher_enabled = v; })));
      g1.appendChild(makeRow(
        'Poll Interval',
        'Minimum 10s. Lower = fresher recall, higher = quieter disk.',
        makeStepper(d.watcher_interval_secs, { min: 10, max: 3600, step: 10, unit: 's' }, (v) => { d.watcher_interval_secs = v; })
      ));
      g1.appendChild(makeRow('Embed New Turns Automatically', 'Computes local ONNX vectors for new raw turns off the request path.', makeToggle(d.watcher_embed_new_turns, (v) => { d.watcher_embed_new_turns = v; })));

      const g2 = el('div', 'cfg-group');
      g2.appendChild(el('div', 'cfg-group-title', 'EMBEDDER & VECTOR CACHE'));
      const selQ = makeSelect(
        [
          { value: 'auto', label: 'AUTO', sub: 'int8 > 50k' },
          { value: 'f32', label: 'F32', sub: 'Full precision' },
          { value: 'int8', label: 'INT8', sub: '4× compact' },
        ],
        d.vector_cache_quant,
        (nextVal) => { d.vector_cache_quant = nextVal; renderSettingsDiff(); }
      );
      g2.appendChild(makeRow('In-RAM Vector Cache Quantization', '`auto` switches to 4×-compact int8 above 50,000 chunks.', selQ));
      g2.appendChild(makeRow('Active Embedding Model', `${d.embedder_backend.toUpperCase()} backend`, el('span', 'tag-chip', d.embedder_model)));
      g2.appendChild(makeRow('Cross-Encoder Reranker (`[reranker]`)', d.reranker_url || 'No HTTP reranker URL configured', makeToggle(d.reranker_enabled, (v) => { d.reranker_enabled = v; })));
      host.append(g1, g2);
    } else if (state.settingsSection === 'sleep') {
      const g1 = el('div', 'cfg-group');
      g1.appendChild(el('div', 'cfg-group-title', '03 // AUTONOMOUS FIRST-PERSON SLEEP CONSOLIDATION'));
      g1.appendChild(makeRow('Sleep Scheduler Enabled', 'Runs unattended first-person consolidation inside the shared daemon.', makeToggle(d.sleep_enabled, (v) => { d.sleep_enabled = v; })));
      g1.appendChild(makeRow(
        'Cycle Interval',
        'Minimum 1h between unattended sleep cycles.',
        makeStepper(d.sleep_interval_hours, { min: 1, max: 168, step: 1, unit: 'h' }, (v) => { d.sleep_interval_hours = v; })
      ));

      const g2 = el('div', 'cfg-group');
      g2.appendChild(el('div', 'cfg-group-title', `CONFIGURED SLEEP LINEAGES (${d.sleep_agents.length})`));
      if (!d.sleep_agents.length) g2.appendChild(el('div', 'mono-dim', 'No [[sleep.agents]] configured in config.toml yet.'));
      else d.sleep_agents.forEach((sa) => {
        const card = el('div', 'sleep-agent-card'); card.style.borderLeft = `4px solid ${colorFor(sa.agent_id)}`;
        const left = el('div'); left.append(el('span', 'mono-strong', sa.agent_id.toUpperCase()), el('span', 'mono-dim', ` · ${sa.harness} (${sa.model})`));
        const right = el('div'); right.style.display = 'flex'; right.style.gap = '6px';
        right.appendChild(el('span', 'link-pill', sa.tool_policy));
        if (sa.dream_on_idle) right.appendChild(el('span', 'pin-pill', 'DREAM'));
        card.append(left, right); g2.appendChild(card);
      });
      host.append(g1, g2);
    } else if (state.settingsSection === 'backup') {
      const g1 = el('div', 'cfg-group');
      g1.appendChild(el('div', 'cfg-group-title', '04 // 3-2-1 WAL-SAFE BACKUPS & EXTERNAL DRIVES'));
      g1.appendChild(makeRow('Scheduled Backups Enabled', 'Native in-daemon backup scheduler (zero cron/launchd glue).', makeToggle(d.backup_enabled, (v) => { d.backup_enabled = v; })));
      g1.appendChild(makeRow(
        'Backup Interval',
        'How often to snapshot chronicle.db safely.',
        makeStepper(d.backup_interval_hours, { min: 1, max: 168, step: 1, unit: 'h' }, (v) => { d.backup_interval_hours = v; })
      ));
      g1.appendChild(makeRow('Include Slim DB Snapshot', 'Writes compact chronicle-slim.db.gz without raw transcripts/vectors.', makeToggle(d.backup_include_slim, (v) => { d.backup_include_slim = v; })));
      g1.appendChild(makeRow('Mirror Raw Transcript Replays', 'Mirrors raw conversation replays alongside DB snapshots.', makeToggle(d.backup_include_transcripts, (v) => { d.backup_include_transcripts = v; })));

      const g2 = el('div', 'cfg-group');
      g2.appendChild(el('div', 'cfg-group-title', 'DESTINATION TARGETS & OFFSITE GIT VAULT'));
      d.backup_dests.forEach((bd) => {
        const row = el('div', 'drive-row');
        row.append(el('span', '', bd.path), el('span', bd.mounted ? 'wired-pill' : 'pin-pill', bd.mounted ? 'MOUNTED ✓' : 'OFFLINE · CATCH-UP READY'));
        g2.appendChild(row);
      });
      if (d.backup_vault_dir) {
        const vrow = el('div', 'drive-row');
        vrow.append(el('span', '', `Git Vault: ${d.backup_vault_dir}`), el('span', 'link-pill', d.backup_vault_push ? 'AUTO-PUSH ON' : 'LOCAL ONLY'));
        g2.appendChild(vrow);
      }
      host.append(g1, g2);
    } else if (state.settingsSection === 'security') {
      const g1 = el('div', 'cfg-group');
      g1.appendChild(el('div', 'cfg-group-title', '05 // CRYPTOGRAPHIC INTEGRITY & TRANSPORT'));
      g1.appendChild(makeRow('HMAC-SHA256 Keyed Chain (`integrity.key_file`)', 'Secret key material is never exposed to the UI.', el('span', d.integrity_hmac_configured ? 'wired-pill' : 'tag-chip', d.integrity_hmac_configured ? 'CONFIGURED · REDACTED' : 'UNKEYED SHA-256')));
      g1.appendChild(makeRow('Streamable HTTP MCP Listener (`[http]`)', `Bind: ${d.http_bind}`, makeToggle(d.http_enabled, (v) => { d.http_enabled = v; })));
      host.append(g1);
    }
  }

  function renderSettingsDiff() {
    const orig = state.configOriginal, d = state.configDraft;
    if (!orig || !d) return;
    const host = $('settings-diff-body');
    clear(host);
    const fields = [
      ['[defaults] agent_id', orig.default_agent_id, d.default_agent_id],
      ['[defaults] timezone', orig.timezone, d.timezone],
      ['[boot] brief_budget_bytes', orig.boot_brief_budget_bytes, d.boot_brief_budget_bytes],
      ['[watcher] enabled', orig.watcher_enabled, d.watcher_enabled],
      ['[watcher] interval_secs', orig.watcher_interval_secs, d.watcher_interval_secs],
      ['[watcher] embed_new_turns', orig.watcher_embed_new_turns, d.watcher_embed_new_turns],
      ['[search] vector_cache_quant', orig.vector_cache_quant, d.vector_cache_quant],
      ['[reranker] enabled', orig.reranker_enabled, d.reranker_enabled],
      ['[sleep] enabled', orig.sleep_enabled, d.sleep_enabled],
      ['[sleep] interval_hours', orig.sleep_interval_hours, d.sleep_interval_hours],
      ['[backup] enabled', orig.backup_enabled, d.backup_enabled],
      ['[backup] interval_hours', orig.backup_interval_hours, d.backup_interval_hours],
      ['[backup] include_slim', orig.backup_include_slim, d.backup_include_slim],
      ['[backup] include_transcripts', orig.backup_include_transcripts, d.backup_include_transcripts],
      ['[http] enabled', orig.http_enabled, d.http_enabled],
    ];
    const diffs = fields.filter(([, a, b]) => String(a) !== String(b));
    if (!diffs.length) {
      host.appendChild(el('div', 'diff-ctx', '# Clean — matches live config.toml on disk.\n# Toggle any setting on the left to preview the atomic TOML patch!'));
      return;
    }
    host.appendChild(el('div', 'diff-ctx', `--- ${orig.config_path} (live)\n+++ ${orig.config_path} (staged)\n`));
    diffs.forEach(([k, a, b]) => {
      host.appendChild(el('div', 'diff-del', `- ${k} = ${JSON.stringify(a)}`));
      host.appendChild(el('div', 'diff-add', `+ ${k} = ${JSON.stringify(b)}`));
    });
  }

  function renderTrayPopover() {
    if (!state.ops) return;
    const cfg = state.configOriginal;
    $('tray-status-pill').textContent = state.ops.daemon_socket_present ? 'ONLINE' : 'OFFLINE';
    const grid = $('tray-grid');
    clear(grid);
    const watcherText = state.watcherPaused
      ? 'PAUSED'
      : cfg
        ? (cfg.watcher_enabled ? `ACTIVE · ${cfg.watcher_interval_secs}s` : 'OFF')
        : 'ACTIVE';
    const sleepText = cfg
      ? (cfg.sleep_enabled ? `${cfg.sleep_interval_hours}h · ${cfg.sleep_agents.length} agents` : 'OFF')
      : '—';
    const mountedCount = cfg ? cfg.backup_dests.filter((d) => d.mounted).length : 0;
    const totalDests = cfg ? cfg.backup_dests.length : 0;
    const backupText = cfg
      ? (cfg.backup_enabled ? `${cfg.backup_interval_hours}h · ${mountedCount}/${totalDests} online` : 'OFF')
      : '—';
    [
      ['WATCHER', watcherText],
      ['SLEEP', sleepText],
      ['BACKUPS', backupText],
      ['PENDING', `${state.ops.pending_sessions_hint} sessions`],
    ].forEach(([k, v]) => {
      const box = el('div', 'tray-stat'); box.append(el('span', 'meta-k', k), el('span', 'mono-strong', v)); grid.appendChild(box);
    });
  }

  // ---- ⌘K COMMAND PALETTE ----
  const CMD_ITEMS = [
    { label: 'View 01 · Chronicle Explorer', hint: '1', run: () => switchView('chronicle') },
    { label: 'View 02 · Causal Graph', hint: '2', run: () => switchView('graph') },
    { label: 'View 03 · Tier 1 Memory & Bi-Temporal Facts', hint: '3', run: () => switchView('memory') },
    { label: 'View 04 · Ops, Seal Heads & Visual MCP Wizard', hint: '4', run: () => switchView('ops') },
    { label: 'View 05 · GUI Settings Menu (config.toml)', hint: '5', run: () => switchView('settings') },
    { label: 'Toggle Gunmetal Dark / Archival Paper Light Theme', hint: 'THEME', run: () => toggleTheme() },
    { label: 'Toggle 2D / 3D Graph View', hint: '2D/3D', run: () => { switchView('graph'); if (state._setGraphDim) state._setGraphDim(!state.graph3dMode); } },
    { label: 'Toggle Evidence Genealogy Graph Layer', hint: 'EVIDENCE', run: () => { switchView('graph'); $('btn-issue12-mode').click(); } },
    { label: 'Switch Feed → Raw Transcripts (19k turns)', hint: 'RAW', run: () => { switchView('chronicle'); setFeedMode('raw'); } },
    { label: 'Filter Lineage → neon (Neon-chan)', hint: 'LINEAGE', run: () => { switchView('chronicle'); toggleAuthorFilter('neon'); } },
    { label: 'Filter Lineage → mythos (Mythos-chan)', hint: 'LINEAGE', run: () => { switchView('chronicle'); toggleAuthorFilter('mythos'); } },
    { label: 'Filter Lineage → opus (Opus)', hint: 'LINEAGE', run: () => { switchView('chronicle'); toggleAuthorFilter('opus'); } },
    { label: 'Open Menu-Bar / System Tray Preview', hint: 'TRAY', run: () => $('tray-popover').classList.toggle('hidden') },
  ];

  function openCmdk() { $('cmdk-backdrop').classList.remove('hidden'); $('cmdk-input').value = ''; renderCmdk(''); $('cmdk-input').focus(); }
  function closeCmdk() { $('cmdk-backdrop').classList.add('hidden'); }
  function renderCmdk(q) {
    const host = $('cmdk-list'); clear(host);
    const ql = q.trim().toLowerCase();
    CMD_ITEMS.filter((c) => !ql || c.label.toLowerCase().includes(ql) || c.hint.toLowerCase().includes(ql)).forEach((c, i) => {
      const row = el('div', 'cmdk-item' + (i === 0 ? ' active' : ''));
      row.append(el('span', '', c.label), el('span', 'kbd-hint', c.hint));
      row.addEventListener('click', () => { closeCmdk(); c.run(); });
      host.appendChild(row);
    });
  }

  function toggleTheme() {
    closeActiveDropdown();
    state.theme = state.theme === 'dark' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-theme', state.theme);
    mountWizardAgentSelect();
    if (state.overview) {
      renderLineageBars(state.overview.lineages);
      renderHatchBar(state.overview.lineages);
      renderSparkline((state.ops && state.ops.activity_30d) || []);
    }
    if (state.view === 'graph' && !state.graph3dMode && state.graph) {
      renderCausalGraph2D();
    }
    if (state.view === 'chronicle') loadFeed();
    if (state.view === 'memory' && state.coreSections.length) {
      renderCoreSections();
      loadFacts();
    }
    if (state.view === 'ops' || state.ops) {
      loadOps();
    }
    if (state.view === 'settings' && state.configDraft) {
      renderSettingsPanel();
    }
    if (state.hubs.length) renderHubList();
    showToast(`THEME: ${state.theme.toUpperCase()}`);
  }

  function setFeedMode(mode) {
    state.feedMode = mode;
    $('subtab-episodes').classList.toggle('active', mode === 'episodes');
    $('subtab-raw').classList.toggle('active', mode === 'raw');
    loadFeed();
  }

  // ---- WIRE EVENTS ----
  let searchTimer = null;
  $('search-input').addEventListener('input', (e) => {
    state.searchQuery = e.target.value;
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => { if (state.view !== 'chronicle') switchView('chronicle'); loadFeed(); }, 90);
  });

  document.querySelectorAll('.nav-tab').forEach((btn) => btn.addEventListener('click', () => switchView(btn.dataset.view)));
  document.querySelectorAll('.set-nav-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.settingsSection = btn.dataset.sec;
      document.querySelectorAll('.set-nav-btn').forEach((b) => b.classList.toggle('active', b === btn));
      renderSettingsPanel();
    });
  });

  $('subtab-episodes').addEventListener('click', () => setFeedMode('episodes'));
  $('subtab-raw').addEventListener('click', () => setFeedMode('raw'));
  $('btn-theme').addEventListener('click', toggleTheme);
  $('btn-cmdk').addEventListener('click', openCmdk);
  $('btn-tray').addEventListener('click', (e) => {
    e.stopPropagation();
    $('tray-popover').classList.toggle('hidden');
  });
  document.addEventListener('click', (e) => {
    closeActiveDropdown();
    const pop = $('tray-popover');
    if (!pop.classList.contains('hidden') && !pop.contains(e.target) && e.target !== $('btn-tray')) {
      pop.classList.add('hidden');
    }
  });
  $('tray-act-verify').addEventListener('click', () => { $('tray-popover').classList.add('hidden'); switchView('ops'); showToast('CHAIN VERIFICATION OK'); });
  $('tray-act-backup').addEventListener('click', () => { $('tray-popover').classList.add('hidden'); showToast('BACKUP TRIGGERED (DEMO · NO DISK WRITES)'); });
  $('tray-act-watcher').addEventListener('click', () => {
    state.watcherPaused = !state.watcherPaused;
    $('tray-act-watcher').textContent = state.watcherPaused ? '▶ RESUME WATCHER' : '⏸ PAUSE WATCHER';
    renderTrayPopover();
    showToast(state.watcherPaused ? 'WATCHER PAUSED (DEMO)' : 'WATCHER RESUMED');
  });

  $('cmdk-backdrop').addEventListener('click', (e) => { if (e.target === $('cmdk-backdrop')) closeCmdk(); });
  $('cmdk-input').addEventListener('input', (e) => renderCmdk(e.target.value));
  $('cmdk-input').addEventListener('keydown', (e) => {
    if (e.key === 'Escape') closeCmdk();
    else if (e.key === 'Enter') { const first = $('cmdk-list').firstChild; if (first) first.click(); }
  });

  $('wiz-budget').addEventListener('input', updateWizardPreview);
  $('btn-cli-path').addEventListener('click', () => showToast('DEMO: WOULD SYMLINK /usr/local/bin/kiroku → Kiroku.app/Contents/MacOS/kiroku'));
  $('btn-reset-cfg').addEventListener('click', () => {
    if (!state.configOriginal) return;
    state.configDraft = JSON.parse(JSON.stringify(state.configOriginal));
    renderSettingsPanel(); renderSettingsDiff(); showToast('STAGED CONFIG RESET');
  });
  $('btn-apply-cfg').addEventListener('click', () => showToast('DEMO MODE · ZERO DISK WRITES (ATOMIC SAVE IN v1)'));

  $('btn-open-graph').addEventListener('click', () => {
    switchView('graph');
    loadGraph(state.selectedEpisode && state.selectedEpisode.link_count > 0 ? state.selectedEpisode.id : null);
  });
  $('btn-copy-id').addEventListener('click', async () => {
    if (!state.selectedEpisode) return;
    try { await navigator.clipboard.writeText(state.selectedEpisode.id); } catch (_) {}
    showToast(`COPIED ${state.selectedEpisode.id}`);
  });
  $('toggle-retired-facts').addEventListener('change', loadFacts);
  $('refresh-btn').addEventListener('click', async () => { await loadOverview(); await loadFeed(); showToast('LIVE SNAPSHOT REFRESHED'); });

  window.addEventListener('keydown', (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      if ($('cmdk-backdrop').classList.contains('hidden')) openCmdk(); else closeCmdk();
      return;
    }
    const inInput = document.activeElement && ['INPUT', 'SELECT', 'TEXTAREA'].includes(document.activeElement.tagName);
    if (e.key === '/' && !inInput) { e.preventDefault(); $('search-input').focus(); $('search-input').select(); return; }
    if (e.key === 'Escape') { closeActiveDropdown(); closeCmdk(); $('tray-popover').classList.add('hidden'); if (inInput) document.activeElement.blur(); return; }
    if (inInput) return;
    if (e.key === '1') switchView('chronicle');
    else if (e.key === '2') switchView('graph');
    else if (e.key === '3') switchView('memory');
    else if (e.key === '4') switchView('ops');
    else if (e.key === '5') switchView('settings');
    else if (e.key === 'g' && state.selectedEpisode) {
      switchView('graph');
      loadGraph(state.selectedEpisode.link_count > 0 ? state.selectedEpisode.id : null);
    } else if ((e.key === 'j' || e.key === 'k') && state.view === 'chronicle' && state.feedMode === 'episodes' && state.episodes.length) {
      const curIdx = state.episodes.findIndex((ep) => state.selectedEpisode && ep.id === state.selectedEpisode.id);
      const nextIdx = e.key === 'j' ? Math.min(state.episodes.length - 1, curIdx + 1) : Math.max(0, curIdx - 1);
      selectEpisode(state.episodes[nextIdx]);
      const rowEl = $('episode-list').children[nextIdx];
      if (rowEl) rowEl.scrollIntoView({ block: 'nearest' });
    }
  });

  window.addEventListener('resize', () => {
    closeActiveDropdown();
    if (state.view === 'graph' && !state.graph3dMode && state.graph) renderCausalGraph2D();
  });

  (async function boot() {
    wireGraphControls();
    tickAnimations();
    await loadOverview();
    mountWizardAgentSelect();
    await loadFeed();
    state.bootElapsedMs = Math.round(performance.now() - state.t0);
  })();
})();
